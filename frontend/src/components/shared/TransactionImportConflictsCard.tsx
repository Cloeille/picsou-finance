import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { toast } from 'sonner'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Selector } from '@astryxdesign/core/Selector'
import { Text } from '@astryxdesign/core/Text'
import { useResolveTransactionConflict } from '@/features/accounts/hooks'
import { useMoney } from '@/hooks/use-money'
import { formatApiError } from '@/lib/errors'
import { transactionDescription } from '@/lib/transactions'
import { formatLocalDate, localeFromLanguage } from '@/lib/utils'
import type {
  ResolveTransactionImportConflictRequest,
  Transaction,
  TransactionImportConflict,
} from '@/types/api'

interface TransactionImportConflictsCardProps {
  accountId: number
  conflicts: TransactionImportConflict[]
  transactions: Transaction[]
  accountProvider?: string | null
}

/**
 * Incoming La Banque Postale lines that share a date/amount with an imported row, or reuse a
 * known identifier. They are kept out of the ledger until the member says whether each one is
 * the existing movement relabelled or a distinct movement, so a sync never fuses silently.
 */
export function TransactionImportConflictsCard({
  accountId,
  conflicts,
  transactions,
  accountProvider,
}: TransactionImportConflictsCardProps) {
  const { t } = useTranslation()
  const resolve = useResolveTransactionConflict(accountId)
  if (conflicts.length === 0) return null
  return (
    <Card padding={5}>
      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-1">
          <Text weight="medium">{t('transactions.conflicts.title')}</Text>
          <Text type="supporting" color="secondary">{t('transactions.conflicts.description')}</Text>
        </div>
        {conflicts.map((conflict) => (
          <ConflictRow
            key={conflict.id}
            conflict={conflict}
            transactions={transactions}
            accountProvider={accountProvider}
            onResolve={async (data) => {
              await resolve.mutateAsync({ conflictId: conflict.id, data })
              toast.success(t('transactions.conflicts.success'))
            }}
          />
        ))}
      </div>
    </Card>
  )
}

interface ConflictRowProps {
  conflict: TransactionImportConflict
  transactions: Transaction[]
  accountProvider?: string | null
  onResolve: (data: ResolveTransactionImportConflictRequest) => Promise<void>
}

function ConflictRow({ conflict, transactions, accountProvider, onResolve }: ConflictRowProps) {
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const money = useMoney()
  const candidateIds = conflict.candidateTransactionIds
  // Start on the only candidate; a later refresh must not silently substitute another row.
  const [selectedId, setSelectedId] = useState<number | null>(() =>
    candidateIds.length === 1 ? candidateIds[0] : null,
  )
  const selected = selectedId != null && candidateIds.includes(selectedId) ? selectedId : null
  const selectedLoaded = selected != null && transactions.some((row) => row.id === selected)
  const [pending, setPending] = useState<'MERGE' | 'DISTINCT' | null>(null)
  const [resolved, setResolved] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const candidateLabel = (id: number) => {
    const tx = transactions.find((row) => row.id === id)
    if (!tx) return `#${id}`
    const description = transactionDescription(tx, t, accountProvider)
    const category = tx.categoryName || t('budget.transactions.toReview')
    return `${description} · ${category} · #${tx.id}`
  }

  async function submit(data: ResolveTransactionImportConflictRequest) {
    setError(null)
    setPending(data.resolution)
    try {
      await onResolve(data)
      setResolved(true)
    } catch (err) {
      setError(formatApiError(err, t))
    } finally {
      setPending(null)
    }
  }

  return (
    <div className="flex flex-col gap-3 rounded-xl border border-border p-3">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <Text weight="medium">{conflict.description}</Text>
        <Text type="supporting" color="secondary">
          {formatLocalDate(conflict.date, locale)} · {money.amount(conflict.amount, conflict.nativeCurrency || 'EUR')}
        </Text>
      </div>
      {candidateIds.length > 0 ? (
        <Selector
          label={t('transactions.conflicts.candidate')}
          width="100%"
          presentation="adaptive"
          options={candidateIds.map((id) => ({ value: String(id), label: candidateLabel(id) }))}
          value={selected != null ? String(selected) : undefined}
          onChange={(value) => {
            setSelectedId(value == null ? null : Number(value))
            setError(null)
          }}
        />
      ) : (
        <Text type="supporting" color="secondary">{t('transactions.conflicts.noCandidate')}</Text>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          label={t('transactions.conflicts.same')}
          variant="secondary"
          isDisabled={!selectedLoaded || pending != null || resolved}
          isLoading={pending === 'MERGE'}
          onClick={() => {
            if (selectedLoaded && selected != null) void submit({ resolution: 'MERGE', keepId: selected })
          }}
        />
        <Button
          label={t('transactions.conflicts.distinct')}
          variant="secondary"
          isDisabled={pending != null || resolved}
          isLoading={pending === 'DISTINCT'}
          onClick={() => void submit({ resolution: 'DISTINCT' })}
        />
      </div>
      {error && <Text type="supporting" className="text-destructive">{error}</Text>}
    </div>
  )
}
