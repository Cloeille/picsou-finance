import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'
import { TrendDown, TrendUp } from '@phosphor-icons/react'
import { useAccounts } from '@/features/accounts/hooks'
import { usePnl } from '@/features/dashboard/hooks'
import { orderAccountsForList } from '@/features/accounts/display'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ErrorState } from '@/components/shared/ErrorState'
import { Card, CardContent } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { NEGATIVE_AMOUNT_CLASS, signedAmountClass } from '@/lib/money'
import { cn, formatPercent } from '@/lib/utils'
import type { Account } from '@/types/api'

interface Props {
  /** Accounts the dashboard knows carry holdings: only these get a performance line. */
  holdingAccountIds: ReadonlySet<number>
  /** Start of the selected range, `yyyy-MM-dd`; undefined for ALL (live PnL). */
  pnlFromDate?: string
}

/** The viewer's pinned accounts (issue #805), one compact card each. Renders nothing when none is pinned. */
export function FavouriteAccounts({ holdingAccountIds, pnlFromDate }: Props) {
  const { t } = useTranslation()
  const { data: accounts, isError, refetch } = useAccounts()

  if (isError && !accounts) {
    return <ErrorState title={t('common.error')} onRetry={() => void refetch()} />
  }

  const pinned = orderAccountsForList(accounts?.filter(a => a.dashboardPinned && !a.hidden) ?? [])
  if (pinned.length === 0) return null

  return (
    <section aria-label={t('dashboard.favouriteAccounts')} className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
      {pinned.map(account => (
        <FavouriteAccountCard
          key={account.id}
          account={account}
          withPerformance={holdingAccountIds.has(account.id)}
          pnlFromDate={pnlFromDate}
        />
      ))}
    </section>
  )
}

function FavouriteAccountCard({
  account,
  withPerformance,
  pnlFromDate,
}: {
  account: Account
  withPerformance: boolean
  pnlFromDate?: string
}) {
  const { t } = useTranslation()
  const { data: pnlData, isLoading: isPnlLoading } = usePnl(withPerformance ? [account.id] : [], pnlFromDate)
  const allTime = pnlFromDate === undefined
  const pnl = allTime ? (pnlData?.pnl ?? null) : (pnlData?.rangePnl ?? null)
  const pnlPct = allTime ? (pnlData?.pnlPercent ?? null) : (pnlData?.rangePnlPercent ?? null)
  const pnlColor = signedAmountClass(pnl)
  const isLoan = account.type === 'LOAN'
  // The dashboard weights every figure by the viewer's share, matching the PnL line below.
  const shareRatio = account.sharePercent != null ? Number(account.sharePercent) / 100 : 1
  const weightedBalance = account.currentBalanceEur * shareRatio
  const displayBalance = isLoan ? -weightedBalance : weightedBalance

  return (
    <Link to={`/accounts/${account.id}`} className="block min-w-0 rounded-xl">
      <Card size="sm" className="h-full transition-colors hover:bg-muted/40">
        <CardContent className="min-w-0 space-y-1">
          <div className="flex min-w-0 items-center justify-between gap-2">
            <p className="truncate text-sm font-medium text-muted-foreground">{account.name}</p>
            {account.sharePercent != null && (
              <span className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-xs text-muted-foreground">
                {formatPercent(Number(account.sharePercent), { fractionDigits: 0 })}
              </span>
            )}
          </div>
          <CurrencyDisplay
            value={displayBalance}
            className={cn('block text-2xl font-semibold', isLoan ? NEGATIVE_AMOUNT_CLASS : 'text-foreground')}
          />
          {withPerformance && (
            <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-sm" data-testid={`favourite-performance-${account.id}`}>
              <span className="sr-only">{t('dashboard.portfolioPerformance')}</span>
              {isPnlLoading ? (
                <Skeleton className="h-4 w-24" />
              ) : pnl != null ? (
                <>
                  {pnl >= 0
                    ? <TrendUp className={cn('shrink-0', pnlColor || 'text-muted-foreground')} size={16} />
                    : <TrendDown className={cn('shrink-0', pnlColor)} size={16} />}
                  <span className={cn('font-medium', pnlColor)}>
                    <CurrencyDisplay value={pnl} showSign />
                    {pnlPct !== null && (
                      <span className="ml-1 font-normal text-muted-foreground">
                        ({formatPercent(pnlPct, { signed: true })})
                      </span>
                    )}
                  </span>
                </>
              ) : (
                <span className="font-medium text-muted-foreground">{t('goals.noData')}</span>
              )}
            </div>
          )}
        </CardContent>
      </Card>
    </Link>
  )
}
