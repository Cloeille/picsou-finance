import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { CardTitleRow } from '@/components/shared/CardTitleRow'
import { ErrorState } from '@/components/shared/ErrorState'
import { useAllocation } from '@/features/budget/hooks'
import { useMoney } from '@/hooks/use-money'
import type { CashflowPeriod } from '@/types/api'
import { PeriodToggle } from './budget-utils'
import { useBudgetPeriod } from './BudgetPeriodContext'
import { ShareRow } from './ShareRow'

/**
 * What went into each savings and investment account over the period, the cycle on screen or the
 * year to date up to it. It used to sit on the Envelopes tab, beside a donut of the savings stock
 * by asset class; the stock is on the home page and in Analysis, and the payments in belong with
 * the month's money.
 *
 * Payments in only, as the server counts them: what was taken back out is not subtracted, which is
 * why the cycle shows no total here. The amount left above already says what was set aside, net.
 */
export function SavingsCard() {
  const { t } = useTranslation()
  const money = useMoney()
  const [period, setPeriod] = useState<CashflowPeriod>('CYCLE')
  const { anchor } = useBudgetPeriod()
  const { data, isLoading, isError, refetch } = useAllocation(period, anchor)

  let body
  if (isError && !data) {
    body = <ErrorState message={t('budget.savings.error')} onRetry={() => void refetch()} />
  } else if (isLoading || !data) {
    body = <Skeleton height={120} />
  } else if (data.contributions.length === 0) {
    body = <Text color="secondary" className="py-6 text-center">{t('budget.savings.empty')}</Text>
  } else {
    const rows = [...data.contributions].sort((a, b) => b.amount - a.amount)
    body = (
      <div className="flex flex-col gap-2">
        {/* The year's total only: the cycle's is the amount set aside above, net. Under the card's
            title the rows need no sentence to say what they are. */}
        {period === 'YTD' && (
          <Text type="supporting" color="secondary">
            {t('budget.savings.totalYtd', { amount: money.amount(data.totalContributions) })}
          </Text>
        )}
        <div className="-mx-3 flex flex-col gap-0.5">
          {rows.map((row) => (
            <ShareRow
              key={row.accountId}
              label={row.accountName}
              amount={row.amount}
              share={data.totalContributions > 0 ? row.amount / data.totalContributions : 0}
              to={`/accounts/${row.accountId}`}
            />
          ))}
        </div>
      </div>
    )
  }

  return (
    <Card padding={5}>
      <CardTitleRow
        title={t('budget.savings.title')}
        action={<PeriodToggle value={period} onChange={setPeriod} />}
        isActionGhost={false}
      />
      {body}
    </Card>
  )
}
