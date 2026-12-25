import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { FieldStatus } from '@astryxdesign/core/FieldStatus'
import { Text } from '@astryxdesign/core/Text'
import { useCicSelection, useSaveCicSelection } from '@/features/sync/hooks'
import { useMoney } from '@/hooks/use-money'
import { getErrorStatus } from '@/lib/errors'
import type { CicSelection, CicSelectionInput } from '@/types/api'
import { ConnectorNote, ConnectorSection } from './ConnectorControls'

export function CicAccountSelection({ attempt }: { attempt: string }) {
  const { t } = useTranslation()
  const { data, isLoading, isError, isFetching, refetch } = useCicSelection(attempt)
  const save = useSaveCicSelection()
  const stale = getErrorStatus(save.error) === 409
  if (isLoading) return <ConnectorNote>{t('common.loading')}</ConnectorNote>
  if (isError || stale) {
    return (
      <ConnectorSection>
        <FieldStatus type="error" variant="detached"
          message={stale ? t('sync.cic.selection.changed') : t('sync.cic.selection.loadError')} />
        <Button type="button" variant="secondary" label={t('common.retry')} isLoading={isFetching}
          onClick={() => void refetch().then(() => save.reset())} />
      </ConnectorSection>
    )
  }
  if (!data) return null
  if (!data.accounts.length && data.revision != null) {
    return <ConnectorNote>{t('sync.cic.selection.empty')}</ConnectorNote>
  }

  return (
    <Choices
      key={JSON.stringify([data.bank, data.revision])}
      data={data}
      busy={save.isPending}
      failed={save.isError}
      onSave={accounts => save.mutate({ bank: data.bank, revision: data.revision, accounts }, {
        onSuccess: () => toast.success(t('sync.cic.selection.saved')),
      })}
    />
  )
}

interface ChoicesProps {
  data: CicSelection
  busy: boolean
  failed: boolean
  onSave: (accounts: CicSelectionInput['accounts']) => void
}

function Choices({ data, busy, failed, onSave }: ChoicesProps) {
  const { t } = useTranslation()
  const money = useMoney()
  const [edits, setEdits] = useState<Record<string, boolean>>({})
  // Preview expiry removes proposals without changing the revision. Keep edits
  // to the remaining accounts, but never reuse a removed proposal's approval.
  const ids = new Set(data.accounts.map(a => a.id))
  const pending = Object.entries(edits)
  const retained = pending.filter(([id]) => ids.has(id))
  if (retained.length !== pending.length) setEdits(Object.fromEntries(retained))
  const choices = data.accounts.map(({ id, selected }) => ({ id, selected: edits[id] ?? selected }))
  // A pre-upgrade connection can opt in while keeping all of its current accounts.
  const firstSave = data.revision == null
  const beforeFirstImport = !data.accounts.length
  const changed = firstSave || data.accounts.some(a => (edits[a.id] ?? a.selected) !== a.selected)
  const proposed = data.accounts.some(a => a.isNew)

  return (
    <ConnectorSection>
      <div className="flex flex-col gap-1">
        <Text as="h3" weight="semibold">
          {t('sync.cic.selection.title')} · {data.bank === 'CREDIT_MUTUEL' ? 'Crédit Mutuel' : 'CIC'}
        </Text>
        <ConnectorNote>
          {beforeFirstImport ? t('sync.cic.selection.beforeFirstImport') : t('sync.cic.selection.hint')}
        </ConnectorNote>
        {firstSave && !beforeFirstImport && <ConnectorNote>{t('sync.cic.selection.firstSave')}</ConnectorNote>}
        {proposed && <ConnectorNote>{t('sync.cic.selection.preview')}</ConnectorNote>}
      </div>
      {!beforeFirstImport && (
        <ul className="flex flex-col divide-y divide-border">
          {data.accounts.map(account => {
            const suffix = account.lastFour && !money.hidden ? `••••\u00a0${account.lastFour}` : ''
            const status = account.isNew
              ? t('sync.cic.selection.new')
              : !account.selected ? t('sync.cic.selection.paused') : ''
            const details = [suffix, status].filter(Boolean).join(' · ')
            return (
              <li key={account.id} className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 py-3">
                <div className="min-w-0 flex-1 basis-32 wrap-anywhere">
                  <CheckboxInput
                    label={account.name}
                    description={details || undefined}
                    value={edits[account.id] ?? account.selected}
                    isDisabled={busy}
                    onChange={value => setEdits(previous => ({ ...previous, [account.id]: value }))}
                  />
                </div>
                <Text weight="semibold" hasTabularNumbers className="ml-auto shrink-0">
                  {money.amount(account.balanceEur, 'EUR')}
                </Text>
              </li>
            )
          })}
        </ul>
      )}
      {failed && <FieldStatus type="error" variant="detached" message={t('sync.cic.selection.saveError')} />}
      <Button type="button" variant="primary"
        label={beforeFirstImport ? t('sync.cic.selection.enable') : t('sync.cic.selection.save')}
        isDisabled={!changed || busy} isLoading={busy} onClick={() => onSave(choices)} />
    </ConnectorSection>
  )
}
