import { useCallback, useDeferredValue, useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Receipt } from '@phosphor-icons/react'
import type { Category, Transaction } from '@/types/api'
import { EmptyState } from '@/components/shared/EmptyState'
import { TransactionRow } from '@/components/shared/TransactionRow'
import { TransactionDetailSheet } from '@/components/shared/TransactionDetailSheet'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Input } from '@/components/ui/input'
import { Separator } from '@/components/ui/separator'
import { getCachedDateTimeFormat, localeFromLanguage } from '@/lib/utils'
import { transactionDescription } from '@/lib/transactions'

interface TransactionsListProps {
  transactions: Transaction[]
  onDelete?: (txId: number) => void | Promise<unknown>
  onEdit?: (tx: Transaction) => void
  logoUrlFor?: (brandId: number | null | undefined) => string | null
  categories?: Category[]
  onCategorize?: (txId: number, categoryId: number) => void
  /** Turns an outgoing transaction into a peer loan. Absent where the action has no route. */
  onCreatePeerLoan?: (tx: Transaction) => void
  /** Whether this row can start a loan; defaults to "any outgoing movement". */
  canCreatePeerLoan?: (tx: Transaction) => boolean
  onAssignRepayment?: (tx: Transaction) => void
  /** Whether this row can repay a loan; defaults to "any incoming movement". */
  canAssignRepayment?: (tx: Transaction) => boolean
  /** Buttons rendered in the card header (add, import). The card stays visible when empty if set. */
  actions?: ReactNode
  /** The provider of the one account the list shows; left out on lists spanning accounts. */
  accountProvider?: string | null
}

/**
 * A card of transactions grouped by day. The search matches the label a row displays as well as
 * the raw description and the merchant label, so what the user reads is what they can find. A row
 * opens its detail sheet.
 */
export function TransactionsList({
  transactions,
  onDelete,
  onEdit,
  logoUrlFor,
  categories,
  onCategorize,
  onCreatePeerLoan,
  canCreatePeerLoan,
  onAssignRepayment,
  canAssignRepayment,
  actions,
  accountProvider,
}: TransactionsListProps) {
  const { t, i18n } = useTranslation()
  const [search, setSearch] = useState('')
  const deferredSearch = useDeferredValue(search)
  const [selectedTx, setSelectedTx] = useState<Transaction | null>(null)
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const handleCloseSheet = useCallback(() => setSelectedTx(null), [])

  const { filtered, showYear, grouped, sortedDates } = useMemo(() => {
    const normalizedSearch = deferredSearch ? deferredSearch.toLocaleLowerCase(locale) : ''
    const nextFiltered = normalizedSearch
      ? transactions.filter(tr => {
          // Most synced rows display their raw description. Avoid folding it twice.
          const label = transactionDescription(tr, t, accountProvider)
          return label.toLocaleLowerCase(locale).includes(normalizedSearch) ||
            (label !== tr.description && tr.description.toLocaleLowerCase(locale).includes(normalizedSearch)) ||
            tr.merchantLabel?.toLocaleLowerCase(locale).includes(normalizedSearch)
        })
      : transactions

    const years = new Set<string>()
    const nextGrouped: Record<string, Transaction[]> = {}
    for (const tr of nextFiltered) {
      years.add(tr.date.slice(0, 4))
      let bucket = nextGrouped[tr.date]
      if (!bucket) {
        bucket = []
        nextGrouped[tr.date] = bucket
      }
      bucket.push(tr)
    }

    return {
      filtered: nextFiltered,
      showYear: years.size > 1,
      grouped: nextGrouped,
      sortedDates: Object.keys(nextGrouped).sort((a, b) => b.localeCompare(a)),
    }
  }, [transactions, deferredSearch, locale, t, accountProvider])

  // Keep the mounted rows for the urgent input update and sheet changes. The
  // deferred search still renders every match for keyboard and browser search.
  const days = useMemo(() => sortedDates.map((date, dateIdx) => (
    <div
      key={date}
      className="-mx-1.5 px-1.5 pb-1.5 last:-mb-1.5 [content-visibility:auto] [contain-intrinsic-size:auto_180px]"
    >
      {dateIdx > 0 && <Separator className="mt-1.5 mb-3" />}
      <p className="mb-2 text-xs font-medium text-muted-foreground">
        {formatTransactionDate(date, locale, showYear)}
      </p>
      <div className="space-y-0.5">
        {grouped[date].map((tr, rowIdx) => (
          <TransactionRow
            key={tr.id}
            transaction={tr}
            logoUrlFor={logoUrlFor}
            index={rowIdx}
            onClick={setSelectedTx}
            accountProvider={accountProvider}
          />
        ))}
      </div>
    </div>
  )), [sortedDates, grouped, locale, showYear, logoUrlFor, accountProvider])

  if (transactions.length === 0 && !actions) return null

  return (
    <>
      <Card>
        <CardHeader className="flex flex-row flex-wrap items-center justify-between gap-2 space-y-0">
          <CardTitle className="text-base">{t('accounts.transactions')}</CardTitle>
          {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
        </CardHeader>
        <CardContent className="space-y-0">
          {transactions.length > 0 && <Input
            placeholder={t('common.search')}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            className="mb-4"
          />}
          {filtered.length === 0 && (
            <EmptyState
              className="py-8"
              icon={<Receipt className="size-10" />}
              title={transactions.length === 0 ? t('accounts.noTransactions') : t('common.noResults')}
            />
          )}
          {days}
        </CardContent>
      </Card>

      <TransactionDetailSheet
        transaction={selectedTx}
        open={selectedTx != null}
        onClose={handleCloseSheet}
        logoUrlFor={logoUrlFor}
        categories={categories}
        onCategorize={onCategorize}
        onCreatePeerLoan={onCreatePeerLoan}
        canCreatePeerLoan={canCreatePeerLoan}
        onAssignRepayment={onAssignRepayment}
        canAssignRepayment={canAssignRepayment}
        onEdit={onEdit}
        onDelete={onDelete}
        accountProvider={accountProvider}
      />
    </>
  )
}

function formatTransactionDate(date: string, locale: string, showYear: boolean): string {
  const transactionDate = new Date(`${date}T00:00:00`)
  const label = getCachedDateTimeFormat(locale, showYear ? 'tx-day-y' : 'tx-day', {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
    ...(showYear ? { year: 'numeric' } : {}),
  }).format(transactionDate)
  return label.charAt(0).toLocaleUpperCase(locale) + label.slice(1)
}
