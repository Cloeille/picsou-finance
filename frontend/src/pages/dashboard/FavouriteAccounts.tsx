import { useTranslation } from 'react-i18next'
import { ClickableCard } from '@astryxdesign/core/ClickableCard'
import { Text } from '@astryxdesign/core/Text'
import { TrendDown, TrendUp } from '@phosphor-icons/react'
import { useAccounts } from '@/features/accounts/hooks'
import { usePnl } from '@/features/dashboard/hooks'
import { orderAccountsForList } from '@/features/accounts/display'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { ErrorState } from '@/components/shared/ErrorState'
import { RefreshFailed } from '@/components/shared/RefreshFailed'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { signedAmountClass } from '@/lib/money'
import { cn, formatPercent } from '@/lib/utils'
import type { Account } from '@/types/api'
import type { Period } from '@/lib/periods'

interface Props {
  /** Accounts the dashboard knows carry holdings: only these get a performance line. */
  holdingAccountIds: ReadonlySet<number>
  /** Start of the selected range, `yyyy-MM-dd`; undefined for ALL (live PnL). */
  pnlFromDate?: string
  /** The page's period, which names the performance line as the wealth card names its change. */
  range: Period
}

/** The viewer's pinned accounts (issue #805), one compact card each. Renders nothing when none is pinned. */
export function FavouriteAccounts({ holdingAccountIds, pnlFromDate, range }: Props) {
  const { t } = useTranslation()
  const { data: accounts, isError, refetch } = useAccounts()

  if (isError && !accounts) {
    return <ErrorState title={t('common.error')} onRetry={() => void refetch()} />
  }

  const pinned = orderAccountsForList(accounts?.filter(a => a.dashboardPinned && !a.hidden) ?? [])
  if (pinned.length === 0) return null

  return (
    // The columns follow the page's width, like the cards above, not the window's: the menu
    // takes 15rem of it from 1024 px.
    <section aria-label={t('dashboard.favouriteAccounts')} className="flex flex-col gap-4">
      {isError && <RefreshFailed onRetry={() => refetch()} />}
      <div className="grid grid-cols-1 gap-4 @2xl:grid-cols-2 @min-[65rem]:grid-cols-3">
      {pinned.map(account => (
        <FavouriteAccountCard
          key={account.id}
          account={account}
          withPerformance={holdingAccountIds.has(account.id)}
          pnlFromDate={pnlFromDate}
          range={range}
        />
      ))}
      </div>
    </section>
  )
}

function FavouriteAccountCard({
  account,
  withPerformance,
  pnlFromDate,
  range,
}: {
  account: Account
  withPerformance: boolean
  pnlFromDate?: string
  range: Period
}) {
  const { t } = useTranslation()
  const { data: pnlData, isLoading: isPnlLoading, isError: pnlFailed } = usePnl(withPerformance ? [account.id] : [], pnlFromDate)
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
    <ClickableCard label={account.name} href={`/accounts/${account.id}`} padding={5} height="100%">
      <div className="flex min-w-0 flex-col gap-1">
        <div className="flex min-w-0 items-center justify-between gap-2">
          <Text color="secondary" maxLines={1}>{account.name}</Text>
          {account.sharePercent != null && (
            <span className="shrink-0 rounded bg-muted px-1.5 py-0.5 text-xs text-muted-foreground">
              {formatPercent(Number(account.sharePercent), { fractionDigits: 0 })}
            </span>
          )}
        </div>
        {/* Neutral ink for a loan too, as on the rest of the page: the minus sign says it is
            owed, and a mortgage being repaid is not an alarm. */}
        <CurrencyDisplay value={displayBalance} className="block text-2xl font-semibold text-foreground" />
        {withPerformance && (
          <div className="flex flex-wrap items-center gap-x-1.5 gap-y-0.5 text-sm" data-testid={`favourite-performance-${account.id}`}>
            <span className="sr-only">{t('dashboard.portfolioPerformance')}</span>
            {isPnlLoading ? (
              <Skeleton height={16} width={96} />
            ) : pnl != null && !pnlFailed ? (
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
                <span className="text-muted-foreground">{t(`dashboard.periodChange.${range}`)}</span>
              </>
            ) : (
              <span className="font-medium text-muted-foreground">{t(pnlFailed ? 'common.error' : 'goals.noData')}</span>
            )}
          </div>
        )}
      </div>
    </ClickableCard>
  )
}
