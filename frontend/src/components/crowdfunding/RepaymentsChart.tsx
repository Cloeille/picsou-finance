import { Bar, BarChart, CartesianGrid, XAxis, YAxis } from 'recharts'
import { useTranslation } from 'react-i18next'
import { ChartContainer, ChartTooltip, type ChartConfig } from '@/components/ui/chart'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { EmptyChartState } from '@/components/shared/EmptyChartState'
import { MoneyChartTooltip } from '@/components/shared/MoneyChartTooltip'
import { useMoney } from '@/hooks/use-money'
import { AXIS_PROPS } from '@/lib/chart-axis'
import { MONEY_AXIS_WIDTH } from '@/lib/money'
import { capitalizeFirst, localeFromLanguage } from '@/lib/utils'
import type { RepaymentBar } from './repayment-series'

/**
 * What the loans paid back each month, capital (deep) under gross gains (light), on the same chart
 * primitives as the account's other charts: container, axes, money tooltip, palette.
 */
export function RepaymentsChart({ bars, lastPaidMonth }: {
  bars: RepaymentBar[]
  /** `YYYY-MM` of the last month anything was paid back, over the whole life; null when never. */
  lastPaidMonth: string | null
}) {
  const { t, i18n } = useTranslation()
  const money = useMoney()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const monthLabel = (key: string, style: 'short' | 'long') => {
    const [year, month] = key.split('-').map(Number)
    return capitalizeFirst(new Date(year, month - 1, 1).toLocaleDateString(locale, { month: style, year: style === 'short' ? '2-digit' : 'numeric' }), locale)
  }

  const chartConfig = {
    capital: { label: t('crowdfunding.history.capital'), color: 'var(--chart-1)' },
    gain: { label: t('crowdfunding.history.gain'), color: 'var(--chart-4)' },
  } satisfies ChartConfig

  if (!bars.some(bar => bar.capital !== 0 || bar.gain !== 0)) {
    // Nothing yet at all, or nothing in this period: then say when the last payment was.
    return (
      <EmptyChartState
        title={lastPaidMonth
          ? t('crowdfunding.history.emptySince', { month: monthLabel(lastPaidMonth, 'long') })
          : t('crowdfunding.history.none')}
      />
    )
  }

  return (
    <ChartContainer config={chartConfig} className="h-[250px] w-full">
      <BarChart data={bars} margin={{ top: 10, right: 10, left: 0, bottom: 0 }}>
        <CartesianGrid strokeDasharray="3 3" vertical={false} />
        <XAxis dataKey="month" {...AXIS_PROPS} tickFormatter={(value) => monthLabel(String(value), 'short')} />
        <YAxis {...AXIS_PROPS} tickFormatter={money.tick} width={MONEY_AXIS_WIDTH} />
        <ChartTooltip
          content={
            <MoneyChartTooltip
              config={chartConfig}
              labelFormatter={(value, payload) => {
                const bar = payload?.[0]?.payload as RepaymentBar | undefined
                return (
                  <span>
                    {monthLabel(String(value), 'long')}
                    {bar && (
                      <>
                        {' · '}{t('crowdfunding.history.total')}{' '}
                        <CurrencyDisplay value={bar.capital + bar.gain} />
                      </>
                    )}
                  </span>
                )
              }}
            />
          }
        />
        <Bar dataKey="capital" stackId="repaid" fill="var(--color-capital)" />
        <Bar dataKey="gain" stackId="repaid" fill="var(--color-gain)" radius={[3, 3, 0, 0]} />
      </BarChart>
    </ChartContainer>
  )
}
