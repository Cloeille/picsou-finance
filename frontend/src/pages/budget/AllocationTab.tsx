import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Cell, Label, Pie, PieChart } from 'recharts'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import {
  type ChartConfig,
  ChartContainer,
  ChartTooltip,
} from '@/components/ui/chart'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { MoneyChartTooltip } from '@/components/shared/MoneyChartTooltip'
import { formatPercent } from '@/lib/utils'
import { useMoney } from '@/hooks/use-money'
import { EmptyState } from '@/components/shared/EmptyState'
import { ErrorState } from '@/components/shared/ErrorState'
import { Skeleton } from '@/components/ui/skeleton'
import { PiggyBank } from '@phosphor-icons/react'
import { useAllocation } from '@/features/budget/hooks'
import type { CashflowPeriod } from '@/types/api'
import { ColorDot, PeriodToggle } from './budget-utils'
import { PeriodNavigator } from './PeriodNavigator'
import { ASSET_CLASS_COLOR, ASSET_CLASS_LABEL_KEY } from './budget-meta'
import { useBudgetPeriod } from './BudgetPeriodContext'

const chartConfig = { amount: { label: 'Amount' } } satisfies ChartConfig

export function AllocationTab() {
  const { t } = useTranslation()
  const money = useMoney()
  const [period, setPeriod] = useState<CashflowPeriod>('CYCLE')
  const { anchor, setAnchor } = useBudgetPeriod()
  const { data, isLoading, isError, refetch } = useAllocation(period, anchor)

  const stockData = (data?.stock ?? []).map((s) => ({
    ...s,
    name: t(ASSET_CLASS_LABEL_KEY[s.assetClass]),
    color: ASSET_CLASS_COLOR[s.assetClass],
  }))

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-end gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <PeriodNavigator
            period={period}
            from={data?.from}
            to={data?.to}
            onAnchorChange={setAnchor}
          />
          <PeriodToggle value={period} onChange={(p) => { setPeriod(p); setAnchor(undefined) }} />
        </div>
      </div>

      {isError && <ErrorState message={t('budget.allocation.error')} onRetry={() => refetch()} />}

      {isLoading && (
        <div className="grid gap-4 md:grid-cols-2">
          <Skeleton className="h-72 w-full rounded-xl" />
          <Skeleton className="h-72 w-full rounded-xl" />
        </div>
      )}

      {data && (
        <div className="grid gap-4 md:grid-cols-2">
          {/* Stock donut */}
          <Card>
            <CardHeader>
              <CardTitle className="text-base">{t('budget.allocation.stock')}</CardTitle>
            </CardHeader>
            <CardContent>
              {stockData.length === 0 ? (
                <EmptyState icon={<PiggyBank className="size-10" />}
                  title={t('budget.allocation.noStock')} />
              ) : (
                <>
                  <ChartContainer config={chartConfig} className="@container mx-auto h-[220px] w-full">
                    <PieChart>
                      <ChartTooltip content={<MoneyChartTooltip config={chartConfig} hideLabel />} />
                      {/* Radii in % of the largest circle that fits (105px in the 220px-high box,
                          once the 5px chart margins are off): 81% and 52% are the former 85px and
                          55px wherever the card is wide, and the ring shrinks instead of being cut
                          on a card narrower than the circle (two columns at 768px). */}
                      <Pie data={stockData} dataKey="amount" nameKey="name"
                        cx="50%" cy="50%" innerRadius="52%" outerRadius="81%" paddingAngle={2}
                        strokeWidth={0}>
                        {stockData.map((entry) => (
                          <Cell key={entry.assetClass} fill={entry.color} />
                        ))}
                        <Label content={({ viewBox }) => {
                          if (viewBox && 'cx' in viewBox && 'cy' in viewBox) {
                            return (
                              <text x={viewBox.cx} y={viewBox.cy} textAnchor="middle"
                                dominantBaseline="middle">
                                {/* The hole is 81px across on a 166px chart (two columns
                                    at 768px): the 18px total would touch the ring there. */}
                                <tspan x={viewBox.cx} y={viewBox.cy}
                                  className="fill-foreground text-sm font-bold @[12rem]:text-lg">
                                  {money.compact(data.totalStock, { maximumFractionDigits: 1 })}
                                </tspan>
                              </text>
                            )
                          }
                        }} />
                      </Pie>
                    </PieChart>
                  </ChartContainer>
                  {/* The share and the amount take about 160px. On a card narrower than 20rem
                      (two columns at 768px and 1024px) that left the class name a few pixels, or
                      none, so every row puts the figures under the name there; wider cards keep
                      one line per class. */}
                  <div className="@container mt-2 space-y-1.5">
                    {stockData.map((s) => (
                      <div key={s.assetClass} className="flex items-start gap-2 text-sm">
                        <ColorDot
                          color={s.color}
                          className="mt-[5px] inline-block size-2.5 shrink-0 rounded-full"
                        />
                        <div className="flex min-w-0 flex-1 flex-col @[20rem]:flex-row @[20rem]:items-baseline @[20rem]:gap-2">
                          <span className="line-clamp-2 min-w-0 break-words @[20rem]:flex-1">{s.name}</span>
                          <span className="flex items-baseline gap-2 self-end @[20rem]:self-auto">
                            <span className="tabular-nums text-muted-foreground">
                              {formatPercent(s.percent, { fractionDigits: 2 })}
                            </span>
                            <span className="w-24 text-right tabular-nums">
                              <CurrencyDisplay value={s.amount} />
                            </span>
                          </span>
                        </div>
                      </div>
                    ))}
                  </div>
                </>
              )}
            </CardContent>
          </Card>

          {/* Contributions (flux) */}
          <Card>
            <CardHeader>
              <CardTitle className="text-base">{t('budget.allocation.contributions')}</CardTitle>
            </CardHeader>
            <CardContent>
              {data.contributions.length === 0 ? (
                <EmptyState icon={<PiggyBank className="size-10" />}
                  title={t('budget.allocation.noContributions')}
                  description={t('budget.allocation.noContributionsHint')} />
              ) : (
                <div className="space-y-3">
                  <p className="text-sm text-muted-foreground">
                    {t('budget.allocation.totalContributed')}{' '}
                    <span className="font-semibold text-foreground">
                      <CurrencyDisplay value={data.totalContributions} />
                    </span>
                  </p>
                  {data.contributions.map((c) => {
                    const pct = data.totalContributions > 0
                      ? (c.amount / data.totalContributions) * 100 : 0
                    return (
                      <div key={c.accountId} className="space-y-1">
                        <div className="flex items-center gap-2 text-sm">
                          <ColorDot color={c.color} />
                          <span className="truncate">{c.accountName}</span>
                          <span className="ml-auto tabular-nums">
                            <CurrencyDisplay value={c.amount} />
                          </span>
                        </div>
                        <div className="h-2 w-full overflow-hidden rounded-full bg-muted">
                          <div className="h-full rounded-full"
                            style={{ width: `${pct}%`, backgroundColor: c.color || ASSET_CLASS_COLOR[c.assetClass] }} />
                        </div>
                      </div>
                    )
                  })}
                </div>
              )}
            </CardContent>
          </Card>
        </div>
      )}
    </div>
  )
}
