import { useMemo } from 'react'
import { Area, AreaChart, CartesianGrid, XAxis, YAxis } from 'recharts'
import { useTranslation } from 'react-i18next'
import { type ChartConfig, ChartContainer, ChartTooltip, ChartTooltipContent } from '@/components/ui/chart'
import { localeFromLanguage, toDate } from '@/lib/utils'
import { useMoney } from '@/hooks/use-money'
import { AXIS_PROPS, fittedTickFormatter, fittedYTicks, ticksWidth } from '@/lib/chart-axis'

interface BalanceHistoryChartProps {
  data: { date: string; balance: number }[]
}

const chartConfig = {
  balance: {
    label: 'Balance',
    color: 'var(--chart-2)',
  },
} satisfies ChartConfig

export function BalanceHistoryChart({ data }: BalanceHistoryChartProps) {
  const money = useMoney()
  const { i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const yTicks = useMemo(() => fittedYTicks(data.map((d) => d.balance)), [data])
  const yFormat = useMemo(() => fittedTickFormatter(yTicks, money), [yTicks, money])
  const yWidth = useMemo(() => ticksWidth(yTicks, yFormat), [yTicks, yFormat])

  if (data.length === 0) return null
  return (
    <ChartContainer config={chartConfig} className="h-[200px] w-full">
      <AreaChart data={data} margin={{ top: 10, right: 10, left: 0, bottom: 0 }}>
        <defs>
          <linearGradient id="fillBalance" x1="0" y1="0" x2="0" y2="1">
            <stop offset="5%" stopColor="var(--color-balance)" stopOpacity={0.3} />
            <stop offset="95%" stopColor="var(--color-balance)" stopOpacity={0.05} />
          </linearGradient>
        </defs>
        <CartesianGrid strokeDasharray="3 3" vertical={false} />
        <XAxis
          dataKey="date"
          {...AXIS_PROPS}
          tickFormatter={(value) => toDate(value).toLocaleDateString(locale, { month: 'short', day: 'numeric' })}
        />
        <YAxis
          {...AXIS_PROPS}
          domain={[yTicks[0], yTicks[yTicks.length - 1]]}
          ticks={yTicks}
          tickFormatter={yFormat}
          width={yWidth}
        />
        <ChartTooltip
          content={<ChartTooltipContent formatter={(value) => money.amount(value as number)} />}
        />
        <Area
          dataKey="balance"
          type="monotone"
          fill="url(#fillBalance)"
          stroke="var(--color-balance)"
          strokeWidth={2}
          dot={false}
        />
      </AreaChart>
    </ChartContainer>
  )
}
