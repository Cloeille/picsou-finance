import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Heading } from '@astryxdesign/core/Heading'
import { Icon } from '@astryxdesign/core/Icon'
import { MetadataList, MetadataListItem } from '@astryxdesign/core/MetadataList'
import { Text } from '@astryxdesign/core/Text'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { DialogForm } from '@/components/shared/DialogForm'
import { useIgnoreScpiFund, useUpdateScpiPosition } from '@/features/accounts/hooks'
import { useMoney } from '@/hooks/use-money'
import { useWidthTier } from '@/hooks/use-width-tier'
import { PencilSimple, Plus } from '@phosphor-icons/react'
import { formatApiError } from '@/lib/errors'
import { formatDate, formatQuantity, localeFromLanguage } from '@/lib/utils'
import type { Account, DistributionFrequency, ScpiPosition, ScpiProvider } from '@/types/api'
import { ScpiPositionFields } from './ScpiPositionFields'
import {
  FUND_CODE_FIELDS,
  draftFromPosition,
  scpiPositionRequest,
  validateScpiDraft,
  type ScpiDraftErrors,
  type ScpiPositionDraft,
} from './scpi-position-draft'

function distributionFrequencyKey(frequency: DistributionFrequency | null | undefined): string {
  if (frequency === 'MONTHLY') return 'scpi.frequencyMonthly'
  if (frequency === 'QUARTERLY') return 'scpi.frequencyQuarterly'
  return 'scpi.frequencyNone'
}

/**
 * The share, the two prices, and nothing that belongs to a house.
 * The value at the head of the page is the withdrawal value, never the subscription price.
 */
export function ScpiDetailSection({ account }: { account: Account }) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const money = useMoney()
  // Two columns on a phone, three wider, as a property's characteristics.
  const [measure, tier] = useWidthTier<HTMLDivElement>()
  const ignoreFund = useIgnoreScpiFund()
  const [fundToIgnore, setFundToIgnore] = useState<{ provider: ScpiProvider; fundCode: string } | null>(null)
  const position = account.scpi
  const canEdit = account.isOwner !== false
  const [editing, setEditing] = useState(false)

  return (
    <Card padding={5}>
      <div className="flex items-center justify-between gap-3">
        <Heading level={2}>{t('scpi.position')}</Heading>
        {canEdit && position && (
          // "Modifier" as the page header's is: the accessible name says which one this is.
          <Button
            label={t('scpi.editPosition')}
            variant="ghost"
            size="sm"
            icon={<Icon icon={PencilSimple} />}
            onClick={() => setEditing(true)}
          >
            {t('common.edit')}
          </Button>
        )}
      </div>
      <div className="mt-4 space-y-4">
        {position?.valuationStatus === 'PRICE_INCOMPLETE' && (
          <Text type="supporting" color="secondary">{t('scpi.incomplete')}</Text>
        )}

        {/* The shares times the withdrawal price is the value at the head of the page: it is
            not repeated here. A provider's fund code is shown only once a sync has set one. */}
        {/* An account a sync or the add dialog did not complete has no position yet: one button
            asks for it, rather than an empty list of characteristics. */}
        {!position && canEdit && (
          <div className="flex flex-col items-start gap-3">
            <Text type="supporting" color="secondary">{t('scpi.noPosition')}</Text>
            <Button label={t('scpi.addPosition')} variant="primary" icon={<Icon icon={Plus} />} onClick={() => setEditing(true)} />
          </div>
        )}

        {position && (
          <MetadataList ref={measure} columns={tier === 'narrow' ? 2 : 3}>
            <MetadataListItem label={t('scpi.shareCount')}>{money.quantity(formatQuantity(position.shareCount))}</MetadataListItem>
            <MetadataListItem label={t('scpi.withdrawalPrice')}>
              {position.withdrawalPriceEur != null ? <CurrencyDisplay value={position.withdrawalPriceEur} /> : '—'}
            </MetadataListItem>
            {position.subscriptionPriceEur != null && (
              <MetadataListItem label={t('scpi.subscriptionPrice')}>
                <CurrencyDisplay value={position.subscriptionPriceEur} />
              </MetadataListItem>
            )}
            <MetadataListItem label={t('scpi.dividendPolicy')}>
              {t(position.dividendPolicy === 'REINVEST' ? 'scpi.reinvest' : 'scpi.cash')}
            </MetadataListItem>
            {position.annualDistributionPerShareEur != null && (
              // The form's label carries "(€)" for its input; here the amount says it.
              <MetadataListItem label={t('scpi.annualDistributionPerShare')}>
                <CurrencyDisplay value={position.annualDistributionPerShareEur} />
              </MetadataListItem>
            )}
            <MetadataListItem label={t('scpi.distributionFrequency')}>
              {t(distributionFrequencyKey(position.distributionFrequency))}
            </MetadataListItem>
            {position.jouissanceDate && (
              <MetadataListItem label={t('scpi.jouissanceDate')}>{formatDate(position.jouissanceDate, locale)}</MetadataListItem>
            )}
            {([
              ['CORUM', 'scpi.corumFundCode', position.corumFundCode],
              ['SOFIDY', 'scpi.sofidyFundCode', position.sofidyFundCode],
              ['LOUVE', 'scpi.louveFundCode', position.louveFundCode],
            ] as const).filter(([, , code]) => code).map(([provider, label, code]) => (
              <MetadataListItem key={provider} label={t(label)}>
                <span className="flex flex-wrap items-center gap-2">
                  <span>{code}</span>
                  {canEdit && (
                    <Button
                      label={t('scpi.ignoreFund')}
                      variant="secondary"
                      size="sm"
                      isDisabled={ignoreFund.isPending}
                      onClick={() => setFundToIgnore({ provider, fundCode: code! })}
                    />
                  )}
                </span>
              </MetadataListItem>
            ))}
          </MetadataList>
        )}

      </div>
      {/* Read-only once shared: an open form closes with the right to edit. */}
      <Dialog isOpen={canEdit && editing} onOpenChange={setEditing} width={640} padding={6} purpose="form">
        {canEdit && editing && (
          <EditPositionForm account={account} position={position} onClose={() => setEditing(false)} />
        )}
      </Dialog>
      <ConfirmDialog
        open={fundToIgnore != null}
        onOpenChange={(open) => { if (!open) setFundToIgnore(null) }}
        title={t('scpi.ignoreFund')}
        description={t('scpi.ignoreFundConfirm')}
        confirmLabel={t('scpi.ignoreFund')}
        loading={ignoreFund.isPending}
        error={ignoreFund.error ? formatApiError(ignoreFund.error, t, 'common.error') : undefined}
        onConfirm={() => {
          if (!fundToIgnore) return
          ignoreFund.mutate(fundToIgnore, { onSuccess: () => setFundToIgnore(null) })
        }}
      />
    </Card>
  )
}

/** Starts from the position as it is now, so a cancelled edit leaves nothing behind for the next. */
function EditPositionForm({ account, position, onClose }: {
  account: Account
  position: ScpiPosition | null | undefined
  onClose: () => void
}) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const updatePosition = useUpdateScpiPosition()
  const [draft, setDraft] = useState<ScpiPositionDraft>(() => draftFromPosition(position, locale))
  const [errors, setErrors] = useState<ScpiDraftErrors>({})
  const [advancedOpen, setAdvancedOpen] = useState(false)
  const [error, setError] = useState<string | null>(null)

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

  async function submit() {
    const found = validateScpiDraft(draft, t)
    setErrors(found)
    if (FUND_CODE_FIELDS.some((field) => found[field])) setAdvancedOpen(true)
    if (Object.values(found).some(Boolean)) return
    setError(null)
    try {
      // An emptied fund code is sent as '' to detach it; null would keep the stored one.
      await updatePosition.mutateAsync({ id: account.id, data: scpiPositionRequest(draft, '') })
      onClose()
    } catch (err) {
      setError(formatApiError(err, t, 'common.error'))
    }
  }

  return (
    <DialogForm
      title={t(position ? 'scpi.editPosition' : 'scpi.addPosition')}
      subtitle={account.name}
      onClose={onClose}
      onSubmit={submit}
      submitLabel={t('scpi.save')}
      submitting={updatePosition.isPending}
      error={error}
    >
      <ScpiPositionFields
        draft={draft}
        onChange={change}
        errors={errors}
        advancedOpen={advancedOpen}
        onAdvancedOpenChange={setAdvancedOpen}
        idPrefix={`scpi-edit-${account.id}`}
      />
    </DialogForm>
  )
}
