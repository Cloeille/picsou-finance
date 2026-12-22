import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Selector } from '@astryxdesign/core/Selector'
import { TextInput } from '@astryxdesign/core/TextInput'
import { DialogForm } from '@/components/shared/DialogForm'
import { useCreateAccount, useScpiFunds, useUpdateScpiPosition } from '@/features/accounts/hooks'
import { formatApiError } from '@/lib/errors'
import type { ScpiProvider } from '@/types/api'
import { ScpiPositionFields } from './ScpiPositionFields'
import {
  EMPTY_SCPI_DRAFT,
  FUND_CODE_FIELDS,
  scpiPositionRequest,
  validateScpiDraft,
  type ScpiDraftErrors,
  type ScpiPositionDraft,
} from './scpi-position-draft'

interface AddScpiModalProps {
  open: boolean
  onOpenChange: (open: boolean) => void
}

const NAME_MAX = 100

const PROVIDER_LABEL: Record<ScpiProvider, string> = { CORUM: 'CORUM', SOFIDY: 'Sofidy', LOUVE: 'Louve Invest' }

/**
 * One SCPI vehicle, in full ownership. There is no address and no floor area:
 * the open-data estimator cannot price a share, and must not be asked to.
 */
export function AddScpiModal({ open, onOpenChange }: AddScpiModalProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={640} padding={6} purpose="form">
      {/* Mounted only while open: each opening starts from empty fields, with no reset to forget. */}
      {open && <AddScpiForm onClose={() => onOpenChange(false)} />}
    </Dialog>
  )
}

function AddScpiForm({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const createAccount = useCreateAccount()
  const updatePosition = useUpdateScpiPosition()
  // Funds a sync already saw with no account yet: picking one fills the name and the code,
  // so nobody has to find a provider's internal fund code by hand.
  const funds = useScpiFunds(true)
  // An ignored fund is listed too: picking it is how a member takes it back, since
  // setting its code lifts the tombstone.
  const pickable = (funds.data ?? []).filter((fund) => fund.accountId == null && fund.lastOutcome !== 'MISSING_AT_PROVIDER')

  const [seenFund, setSeenFund] = useState('')
  const [name, setName] = useState('')
  const [draft, setDraft] = useState<ScpiPositionDraft>(EMPTY_SCPI_DRAFT)
  const [errors, setErrors] = useState<ScpiDraftErrors & { name?: string }>({})
  const [advancedOpen, setAdvancedOpen] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // The account outlives a refused position: a retry completes it rather than creating a twin.
  const [createdAccountId, setCreatedAccountId] = useState<number | null>(null)

  function change(patch: Partial<ScpiPositionDraft>) {
    setDraft((prev) => ({ ...prev, ...patch }))
    setErrors((prev) => {
      const next = { ...prev }
      for (const key of Object.keys(patch) as (keyof ScpiPositionDraft)[]) delete next[key]
      // The pair is checked together: fixing either side settles the other's message too.
      if ('annualDistribution' in patch || 'distributionFrequency' in patch) {
        delete next.annualDistribution
        delete next.distributionFrequency
      }
      return next
    })
  }

  function pickFund(value: string | undefined) {
    setSeenFund(value ?? '')
    const fund = pickable.find((f) => `${f.provider}:${f.fundCode}` === value)
    if (!fund) return
    if (name.trim() === '' && fund.label) {
      setName(fund.label)
      setErrors((prev) => ({ ...prev, name: undefined }))
    }
    const patch: Partial<ScpiPositionDraft> =
      fund.provider === 'CORUM' ? { corumFundCode: fund.fundCode }
        : fund.provider === 'LOUVE' ? { louveFundCode: fund.fundCode }
          : { sofidyFundCode: fund.fundCode }
    // Louve Invest distributes funds of other management companies: the next sync fills it in.
    if (draft.managementCompany.trim() === '' && fund.provider !== 'LOUVE') {
      patch.managementCompany = fund.provider === 'CORUM' ? 'CORUM' : 'Sofidy'
    }
    change(patch)
    // The code it filled is shown, so the member sees what links the account to the sync.
    setAdvancedOpen(true)
  }

  async function submit() {
    const found: ScpiDraftErrors & { name?: string } = validateScpiDraft(draft, t)
    const trimmed = name.trim()
    if (trimmed === '') found.name = t('accounts.form.nameRequired')
    else if (trimmed.length > NAME_MAX) found.name = t('accounts.form.nameTooLong')
    setErrors(found)
    if (FUND_CODE_FIELDS.some((field) => found[field])) setAdvancedOpen(true)
    if (Object.values(found).some(Boolean)) return

    setError(null)
    try {
      let accountId = createdAccountId
      if (accountId == null) {
        const created = await createAccount.mutateAsync({
          name: trimmed,
          type: 'SCPI',
          provider: draft.managementCompany.trim() || undefined,
          currency: 'EUR',
          isManual: true,
        })
        accountId = created.id
        setCreatedAccountId(accountId)
      }
      await updatePosition.mutateAsync({ id: accountId, data: scpiPositionRequest(draft, null) })
      onClose()
      navigate(`/accounts/${accountId}`)
    } catch (err) {
      setError(formatApiError(err, t, 'common.error'))
    }
  }

  return (
    <DialogForm
      title={t('scpi.add.title')}
      subtitle={t('scpi.add.description')}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('scpi.save')}
      submitting={createAccount.isPending || updatePosition.isPending}
      error={error}
    >
      {pickable.length > 0 && (
        <Selector
          label={t('scpi.seenFund')}
          description={t('scpi.seenFundHint')}
          placeholder={t('scpi.seenFundNone')}
          options={pickable.map((fund) => ({
            value: `${fund.provider}:${fund.fundCode}`,
            label: fund.label ?? fund.fundCode,
            description: `${PROVIDER_LABEL[fund.provider]} ${fund.fundCode}`
              + (fund.ignored ? ` · ${t('scpi.seenFundIgnored')}` : ''),
          }))}
          value={seenFund || undefined}
          onChange={pickFund}
          presentation="adaptive"
          width="100%"
          isOptional
        />
      )}
      <TextInput
        label={t('scpi.name')}
        value={name}
        onChange={(value) => { setName(value); setErrors((prev) => ({ ...prev, name: undefined })) }}
        status={errors.name ? { type: 'error', message: errors.name } : undefined}
        autoComplete="off"
      />
      <ScpiPositionFields
        draft={draft}
        onChange={change}
        errors={errors}
        advancedOpen={advancedOpen}
        onAdvancedOpenChange={setAdvancedOpen}
        idPrefix="scpi-add"
      />
    </DialogForm>
  )
}
