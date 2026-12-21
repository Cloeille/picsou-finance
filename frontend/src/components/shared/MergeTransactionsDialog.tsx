import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Dialog } from '@astryxdesign/core/Dialog'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { DialogForm } from '@/components/shared/DialogForm'
import { formatApiError } from '@/lib/errors'
import { duplicateTransactionGroups, transactionDescription } from '@/lib/transactions'
import { formatLocalDate, localeFromLanguage } from '@/lib/utils'
import { useMoney } from '@/hooks/use-money'
import type { MergeTransactionsRequest, Transaction } from '@/types/api'

interface MergeTransactionsDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  transactions: Transaction[]
  accountProvider?: string | null
  onMerge: (data: MergeTransactionsRequest) => Promise<void>
}

function groupKey(group: Transaction[]): string {
  const first = group[0]
  return first ? `${first.accountId ?? ''}|${first.date}|${first.amount}|${first.nativeCurrency || 'EUR'}` : ''
}

/**
 * Manual duplicate cleanup: lists synced rows of the account that share the same date, amount
 * and currency, lets the member choose which row stays and folds the other into it. The backend
 * transfers aliases and references and deletes only after the kept row is updated.
 */
export function MergeTransactionsDialog({ open, onOpenChange, ...rest }: MergeTransactionsDialogProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={560} padding={6} purpose="form">
      {/* Mounted per opening, so the selection starts from the current duplicate groups. */}
      {open && <MergeTransactionsFields onOpenChange={onOpenChange} {...rest} />}
    </Dialog>
  )
}

function MergeTransactionsFields({
  onOpenChange,
  transactions,
  accountProvider,
  onMerge,
}: Omit<MergeTransactionsDialogProps, 'open'>) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const money = useMoney()
  const groups = useMemo(() => duplicateTransactionGroups(transactions), [transactions])
  const [selectedGroupKey, setSelectedGroupKey] = useState(() => (groups[0] ? groupKey(groups[0]) : ''))
  const group = useMemo(
    () => groups.find((candidate) => groupKey(candidate) === selectedGroupKey) ?? null,
    [groups, selectedGroupKey],
  )
  const [keepId, setKeepId] = useState<number | null>(() => groups[0]?.[0]?.id ?? null)
  const [removeId, setRemoveId] = useState<number | null>(() => groups[0]?.[1]?.id ?? null)
  const [error, setError] = useState<string | null>(null)
  const [submitting, setSubmitting] = useState(false)

  // A list refresh can remove the group or one of the two selected rows. Never fall back to
  // another candidate: clear the derived selection until the member explicitly picks again.
  const keepTx = group?.find((tx) => tx.id === keepId) ?? null
  const removeTx = group?.find((tx) => tx.id === removeId && tx.id !== keepTx?.id) ?? null
  const staleSelection = groups.length > 0 && (!keepTx || !removeTx)

  const optionLabel = (tx: Transaction) =>
    `${transactionDescription(tx, t, accountProvider)} · ${tx.categoryName || t('budget.transactions.toReview')} · #${tx.id}`
  const groupLabel = (candidate: Transaction[]) => {
    const first = candidate[0]
    if (!first) return ''
    return `${formatLocalDate(first.date, locale)} · ${money.amount(first.amount, first.nativeCurrency || 'EUR')}`
  }

  function chooseGroup(key: string) {
    const next = groups.find((candidate) => groupKey(candidate) === key)
    setSelectedGroupKey(key)
    setKeepId(next?.[0]?.id ?? null)
    setRemoveId(next?.[1]?.id ?? null)
    setError(null)
  }

  function chooseKeep(value: string | null | undefined) {
    const nextKeepId = value == null ? null : Number(value)
    setKeepId(nextKeepId)
    if (nextKeepId != null && nextKeepId === removeTx?.id) {
      setRemoveId(keepTx?.id ?? group?.find((tx) => tx.id !== nextKeepId)?.id ?? null)
    }
    setError(null)
  }

  async function submit() {
    if (!keepTx || !removeTx || keepTx.id === removeTx.id) {
      setError(t('transactions.merge.selectTwo'))
      return
    }
    setError(null)
    setSubmitting(true)
    try {
      await onMerge({ keepId: keepTx.id, removeId: removeTx.id })
    } catch (err) {
      setError(formatApiError(err, t))
    } finally {
      setSubmitting(false)
    }
  }

  return (
    <DialogForm
      title={t('transactions.merge.title')}
      subtitle={t('transactions.merge.description')}
      onClose={() => onOpenChange(false)}
      onSubmit={submit}
      submitLabel={t('transactions.merge.submit')}
      submitting={submitting}
      canSubmit={!!keepTx && !!removeTx}
      error={error}
    >
      {groups.length === 0 ? (
        <Text color="secondary">{t('transactions.merge.empty')}</Text>
      ) : (
        <>
          {(groups.length > 1 || group == null) && (
            <Selector
              label={t('transactions.merge.group')}
              width="100%"
              presentation="adaptive"
              options={groups.map((candidate) => ({
                value: groupKey(candidate),
                label: groupLabel(candidate),
              }))}
              value={group ? groupKey(group) : undefined}
              onChange={(value) => { if (value != null) chooseGroup(value) }}
            />
          )}
          <Selector
            label={t('transactions.merge.keep')}
            width="100%"
            presentation="adaptive"
            options={(group ?? []).map((tx) => ({ value: String(tx.id), label: optionLabel(tx) }))}
            value={keepTx ? String(keepTx.id) : undefined}
            onChange={chooseKeep}
          />
          <Selector
            label={t('transactions.merge.remove')}
            width="100%"
            presentation="adaptive"
            options={(group ?? [])
              .filter((tx) => tx.id !== keepTx?.id)
              .map((tx) => ({ value: String(tx.id), label: optionLabel(tx) }))}
            value={removeTx ? String(removeTx.id) : undefined}
            onChange={(value) => {
              setRemoveId(value == null ? null : Number(value))
              setError(null)
            }}
          />
          {keepTx && removeTx && (
            <div className="flex flex-col gap-1 rounded-xl bg-muted/30 p-3">
              <Text type="supporting" color="secondary">{t('transactions.merge.keep')}</Text>
              <Text weight="medium">{optionLabel(keepTx)}</Text>
              <Text type="supporting" color="secondary" className="mt-2">
                {t('transactions.merge.remove')}
              </Text>
              <Text>{optionLabel(removeTx)}</Text>
            </div>
          )}
          {staleSelection && <Text type="supporting" color="secondary">{t('transactions.merge.selectTwo')}</Text>}
          <Text type="supporting" color="secondary">{t('transactions.merge.hint')}</Text>
        </>
      )}
    </DialogForm>
  )
}
