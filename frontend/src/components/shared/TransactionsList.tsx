import { useCallback, useDeferredValue, useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Divider } from '@astryxdesign/core/Divider'
import { Heading } from '@astryxdesign/core/Heading'
import { Text } from '@astryxdesign/core/Text'
import { TextInput } from '@astryxdesign/core/TextInput'
import { MagnifyingGlass, Receipt } from '@phosphor-icons/react'
import type { Category, Transaction } from '@/types/api'
import { EmptyState } from '@/components/shared/EmptyState'
import { TransactionRow } from '@/components/shared/TransactionRow'
import { TransactionDetailSheet } from '@/components/shared/TransactionDetailSheet'
import { capitalizeFirst, cn, getCachedDateTimeFormat, localeFromLanguage, toDate } from '@/lib/utils'
import { transactionDescription } from '@/lib/transactions'

interface TransactionsListProps {
  transactions: Transaction[]
  onDelete?: (txId: number) => void | Promise<unknown>
  onEdit?: (tx: Transaction) => void
  logoUrlFor?: (brandId: number | null | undefined) => string | null
  categories?: Category[]
  onCategorize?: (tx: Transaction, categoryId: number) => void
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
  /**
   * One account's own ledger: its name is left off every row, and the list opens on its latest
   * month, a button showing one more month at a time. A current account's whole history ran past
   * 8,000px. A search still looks through every month.
   */
  singleAccount?: boolean
  /** Inside a tab that already reads "Transactions", the card does not say it again. */
  hidesTitle?: boolean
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
  singleAccount = false,
  hidesTitle = false,
}: TransactionsListProps) {
  const { t, i18n } = useTranslation()
  const [search, setSearch] = useState('')
  const deferredSearch = useDeferredValue(search)
  const [selectedTx, setSelectedTx] = useState<Transaction | null>(null)
  // How many months an account's ledger shows, from its latest. The page keys the list on the
  // account, so another account starts again on one month.
  const [monthsShown, setMonthsShown] = useState(1)
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const handleCloseSheet = useCallback(() => setSelectedTx(null), [])

  const { filtered, showYear, grouped, sortedDates, months } = useMemo(() => {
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
    const dates = Object.keys(nextGrouped).sort((a, b) => b.localeCompare(a))

    return {
      filtered: nextFiltered,
      showYear: years.size > 1,
      grouped: nextGrouped,
      sortedDates: dates,
      // `yyyy-MM`, latest first: the months that hold at least one row.
      months: [...new Set(dates.map((date) => date.slice(0, 7)))],
    }
  }, [transactions, deferredSearch, locale, t, accountProvider])

  const paged = singleAccount && !deferredSearch
  const visibleMonths = paged ? months.slice(0, monthsShown) : months
  const nextMonth = paged ? months[monthsShown] : undefined

  // Keep the mounted rows for the urgent input update and sheet changes. The
  // deferred search still renders every match for keyboard and browser search.
  const days = useMemo(() => {
    const shown = new Set(visibleMonths)
    return sortedDates
      .filter((date) => shown.has(date.slice(0, 7)))
      .map((date, dateIdx, list) => {
        const month = date.slice(0, 7)
        // An account's ledger names each month once, above its first day; its days then need
        // neither month nor year.
        const opensMonth = singleAccount && (dateIdx === 0 || list[dateIdx - 1].slice(0, 7) !== month)
        return (
          <div
            key={date}
            className="-mx-1.5 px-1.5 pb-1.5 last:-mb-1.5 [content-visibility:auto] [contain-intrinsic-size:auto_180px]"
          >
            {opensMonth ? (
              // Under the card's own title a month is a level 3; with that title left to the tab,
              // a level 2, so a screen reader's outline never jumps from the page's 1 to a 3.
              <Heading level={hidesTitle ? 2 : 3} className={cn(dateIdx > 0 && 'mt-5', 'mb-3')}>
                {formatMonth(month, locale)}
              </Heading>
            ) : (
              dateIdx > 0 && <Divider className="mt-1.5 mb-3" />
            )}
            <Text type="supporting" color="secondary" weight="medium" display="block" className="mb-2">
              {formatTransactionDate(date, locale, showYear && !singleAccount)}
            </Text>
            <div className="space-y-0.5">
              {grouped[date].map((tr, rowIdx) => (
                <TransactionRow
                  key={tr.id}
                  transaction={tr}
                  logoUrlFor={logoUrlFor}
                  index={rowIdx}
                  onClick={setSelectedTx}
                  accountProvider={accountProvider}
                  hideAccount={singleAccount}
                />
              ))}
            </div>
          </div>
        )
      })
  }, [visibleMonths, sortedDates, grouped, locale, showYear, logoUrlFor, accountProvider, singleAccount, hidesTitle])

  if (transactions.length === 0 && !actions) return null

  return (
    <>
      <Card padding={5}>
        <div className="flex flex-col gap-4">
          {(!hidesTitle || actions) && (
            <div className="flex flex-wrap items-center justify-between gap-2">
              {!hidesTitle && <Heading level={2}>{t('accounts.transactions')}</Heading>}
              {/* Beside the title, at the end of its line; on a line of their own under it, they
                  start where it does. Without a title they keep to the end. */}
              {actions && <div className={cn('flex flex-wrap items-center gap-2', hidesTitle && 'ms-auto')}>{actions}</div>}
            </div>
          )}
          {transactions.length > 0 && (
            <TextInput
              type="search"
              label={t('common.search')}
              isLabelHidden
              placeholder={t('common.search')}
              startIcon={MagnifyingGlass}
              value={search}
              onChange={setSearch}
              hasClear
            />
          )}
          {filtered.length === 0 && (
            <EmptyState
              className="py-8"
              icon={<Receipt className="size-10" />}
              title={transactions.length === 0 ? t('accounts.noTransactions') : t('common.noResults')}
            />
          )}
          {days.length > 0 && <div>{days}</div>}
          {nextMonth && (
            <div>
              <Button
                label={t('accounts.showMonth', { month: formatMonth(nextMonth, locale, false) })}
                variant="secondary"
                onClick={() => setMonthsShown((n) => n + 1)}
              />
            </div>
          )}
        </div>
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

/** "Décembre 2026" as a heading; inside a sentence ("Voir novembre 2026") as the language writes it. */
function formatMonth(month: string, locale: string, capitalized = true): string {
  const label = getCachedDateTimeFormat(locale, 'tx-month', { month: 'long', year: 'numeric' })
    .format(toDate(`${month}-01`))
  return capitalized ? capitalizeFirst(label, locale) : label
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
