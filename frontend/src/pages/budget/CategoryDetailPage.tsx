import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'
import { Card } from '@astryxdesign/core/Card'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { BackLink } from '@/components/shared/BackLink'
import { CardTitleRow } from '@/components/shared/CardTitleRow'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ErrorState } from '@/components/shared/ErrorState'
import { TransactionsList } from '@/components/shared/TransactionsList'
import { useCategoryDetail, useCategories, useMerchantLogoUrl } from '@/features/budget/hooks'
import type { CashflowPeriod, SpendingDetailResponse, Transaction } from '@/types/api'
import { PeriodToggle } from './budget-utils'
import { PeriodNavigator } from './PeriodNavigator'
import { ShareRow } from './ShareRow'
import { useBudgetPeriod } from './BudgetPeriodContext'
import { useFileOperations } from './useFileOperations'

/**
 * `/budget/spending/:categoryId` — one category's transactions over the period. Keyed by
 * id (not slug) because user-created categories have no slug. When the category is a parent,
 * `total`/`count`/`transactions` span its whole subtree and a per-sub-category rollup is shown
 * above the (subtree-wide) transaction list; each sub-category drills one level deeper.
 *
 * The list this page is reached from ("Où part votre argent", the envelopes) shows spending as a
 * positive amount, so the page does too: the server's total is a signed sum, negated here.
 */

const round2 = (n: number): number => Math.round(n * 100) / 100

/**
 * The category's amount and what it is. The server nets refunds into the total; when there are
 * any, the line says so, since the list the member came from counts only what went out. A
 * category that took in more than it spent is shown as received, signed and green.
 */
function CategorySummary({ data, periodToggle }: { data: SpendingDetailResponse; periodToggle: ReactNode }) {
  const { t } = useTranslation()
  const spent = round2(-data.total)
  const hasRefunds = data.transactions.some((tx) => tx.amount > 0)
  const caption =
    data.count === 0
      ? t('budget.detail.empty')
      : spent < 0
        ? t('budget.detail.received', { count: data.count })
        : t(hasRefunds ? 'budget.detail.spentNet' : 'budget.detail.spent', { count: data.count })

  return (
    <Card padding={5}>
      {/* The cycle or year choice sits on the title row, as on the month's spending card: beside
          the month navigator it took a line of its own on a phone. */}
      <CardTitleRow title={data.name} action={periodToggle} isActionGhost={false} />
      <div className="flex min-w-0 flex-col gap-1.5">
        <Text type="display-2" weight="semibold" hasTabularNumbers>
          {spent < 0 ? (
            <CurrencyDisplay value={-spent} showSign colorBySign="inflow" className="whitespace-nowrap" />
          ) : (
            <CurrencyDisplay value={spent} className="whitespace-nowrap" />
          )}
        </Text>
        <Text color="secondary">{caption}</Text>
      </div>
    </Card>
  )
}

/**
 * A parent's spending shared out between its sub-categories, biggest first, as on the month's
 * list. Operations filed on the parent itself get a grey row of their own, without a link, so the
 * rows add up to the total above.
 */
function SubcategoryCard({ data }: { data: SpendingDetailResponse }) {
  const { t } = useTranslation()
  const spent = Math.max(-data.total, 0)
  const rows = data.children
    .map((child) => ({
      key: String(child.categoryId),
      label: child.name,
      count: child.count,
      amount: round2(-child.total),
      to: `/budget/spending/${child.categoryId}` as string | undefined,
    }))
  const ownCount = data.count - data.children.reduce((sum, child) => sum + child.count, 0)
  if (ownCount > 0) {
    const ownTotal = data.total - data.children.reduce((sum, child) => sum + child.total, 0)
    rows.push({
      key: 'own',
      label: t('budget.detail.own', { name: data.name }),
      count: ownCount,
      amount: round2(-ownTotal),
      to: undefined,
    })
  }
  rows.sort((a, b) => b.amount - a.amount)

  return (
    <Card padding={5}>
      <CardTitleRow title={t('budget.detail.subcategories')} />
      <div className="-mx-3 flex flex-col gap-0.5">
        {rows.map((row) => (
          <ShareRow
            key={row.key}
            label={row.label}
            detail={t('budget.flow.transactionsCount', { count: row.count })}
            amount={row.amount}
            share={spent > 0 ? Math.max(row.amount, 0) / spent : 0}
            to={row.to}
            isRemainder={row.to == null}
          />
        ))}
      </div>
    </Card>
  )
}

export function CategoryDetailPage() {
  const { t } = useTranslation()
  const { categoryId } = useParams()
  const [period, setPeriod] = useState<CashflowPeriod>('CYCLE')
  const { anchor, setAnchor } = useBudgetPeriod()
  const id = Number(categoryId)
  const { data, isLoading, isError, refetch } = useCategoryDetail(id, period, anchor)
  const logoUrlFor = useMerchantLogoUrl()
  const { data: categories } = useCategories()
  // As on the operations: filed at once, with Undo in the notice.
  const { fileById } = useFileOperations(categories)
  const handleCategorize = (tx: Transaction, categoryId: number) => fileById([tx], String(categoryId))

  const backLink = <BackLink to="/budget" />

  if (!Number.isSafeInteger(id) || id <= 0) {
    return (
      <div className="flex flex-col gap-4">
        {backLink}
        <ErrorState message={t('budget.detail.notFound')} />
      </div>
    )
  }

  return (
    <div className="flex flex-col gap-4">
      {/* The way back keeps the start of the line; the month navigator keeps to the end, where it
          sits on the month's page, and drops under it on a phone. */}
      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        {backLink}
        <div className="ms-auto">
          <PeriodNavigator
            period={period}
            from={data?.from}
            to={data?.to}
            onAnchorChange={setAnchor}
          />
        </div>
      </div>

      {isError && (
        <ErrorState message={t('budget.detail.error')} onRetry={() => void refetch()} />
      )}

      {isLoading && !isError && (
        <>
          <Skeleton height={136} />
          <Skeleton height={256} />
        </>
      )}

      {!isLoading && !isError && data && (
        <>
          <CategorySummary
            data={data}
            periodToggle={<PeriodToggle value={period} onChange={(p) => { setPeriod(p); setAnchor(undefined) }} />}
          />
          {data.children.length > 0 && data.count > 0 && <SubcategoryCard data={data} />}
          {data.count > 0 && (
            <TransactionsList
              transactions={data.transactions}
              logoUrlFor={logoUrlFor}
              categories={categories}
              onCategorize={handleCategorize}
            />
          )}
        </>
      )}
    </div>
  )
}
