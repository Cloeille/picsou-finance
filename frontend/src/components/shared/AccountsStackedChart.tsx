import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Line, LineChart, CartesianGrid, XAxis, YAxis } from 'recharts'
import { type ChartConfig, ChartContainer, ChartTooltip } from '@/components/ui/chart'
import { TimeRangeSelector, type TimeRange } from '@/components/shared/TimeRangeSelector'
import { signedAmountClass } from '@/lib/money'
import { cn, localeFromLanguage, capitalizeFirst, toDate } from '@/lib/utils'
import { useMoney } from '@/hooks/use-money'
import { yAxisWidth, AXIS_PROPS } from '@/lib/chart-axis'
import type { Account } from '@/types/api'

interface AccountsStackedChartProps {
  accounts: Account[]
  data: { date: string; [accountId: string]: string | number }[]
}

function PnlTooltip({ active, payload, accounts, labels }: {
  active?: boolean
  payload?: Array<{
    value: number
    dataKey: string
    payload: { date: string }
  }>
  accounts: Account[]
  labels: { locale: string; currency: string }
}) {
  const money = useMoney()
  if (!active || !payload?.length) return null

  const dateStr = payload[0]?.payload?.date
  if (!dateStr) return null

  const accountMap = new Map(accounts.map(a => [String(a.id), a]))

  // Build the visible rows and their sum up-front — mutating a `total`
  // binding while mapping inside JSX would be a reassign-after-render.
  const rows = payload
    .filter(p => p.dataKey !== 'date')
    .map(item => ({ item, account: accountMap.get(String(item.dataKey)) }))
    .filter((r): r is { item: typeof r.item; account: Account } => r.account != null)
  const rawTotal = rows.reduce((sum, { item }) => sum + item.value, 0)
  const total = rawTotal === 0 ? 0 : rawTotal

  return (
    <div className="rounded-xl bg-popover px-3 py-2.5 text-xs text-popover-foreground shadow-lg ring-1 ring-foreground/5 dark:ring-foreground/10">
      <div className="mb-1.5 font-medium">
        {toDate(dateStr).toLocaleDateString(labels.locale, { day: 'numeric', month: 'short', year: 'numeric' })}
      </div>
      <div className="space-y-0.5">
        {rows.map(({ item, account }) => {
          const value = item.value === 0 ? 0 : item.value
          return (
            <div key={item.dataKey} className="flex items-center gap-2 py-0.5">
              <div
                className="h-0.5 w-4 shrink-0 rounded-full"
                style={{ backgroundColor: account.color }}
              />
              <span className="text-muted-foreground truncate">{account.name}</span>
              <span className={cn('ml-auto font-mono font-medium tabular-nums', signedAmountClass(value))}>
                {value > 0 ? '+' : ''}{money.amount(value, labels.currency)}
              </span>
            </div>
          )
        })}
      </div>
      <div className="my-1.5 border-t border-border" />
      <div className="flex items-center justify-between py-0.5">
        <span className={cn('font-mono font-medium tabular-nums', signedAmountClass(total))}>
          {total > 0 ? '+' : ''}{money.amount(total, labels.currency)}
        </span>
      </div>
    </div>
  )
}

const DAILY_RANGES: readonly TimeRange[] = ['7D', '1M', '3M', 'YTD', '1Y', 'ALL']

function filterByRange(data: AccountsStackedChartProps['data'], range: TimeRange) {
  if (range === 'ALL') return data
  const now = new Date()
  let from: Date
  switch (range) {
    case '24H': from = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1); break
    case '7D': from = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 7); break
    case '1M': from = new Date(now.getFullYear(), now.getMonth() - 1, now.getDate()); break
    case '3M': from = new Date(now.getFullYear(), now.getMonth() - 3, now.getDate()); break
    case 'YTD': from = new Date(now.getFullYear(), 0, 1); break
    case '1Y': from = new Date(now.getFullYear() - 1, now.getMonth(), now.getDate()); break
  }
  return data.filter(p => toDate(p.date) >= from)
}

function formatXAxisTick(value: string, range: TimeRange, locale: string) {
  const date = toDate(value)
  if (range === '7D' || range === '1M') {
    return date.toLocaleDateString(locale, { day: 'numeric', month: 'short' })
  }
  if (range === 'ALL') {
    return capitalizeFirst(date.toLocaleDateString(locale, { month: 'short', year: '2-digit' }), locale)
  }
  return capitalizeFirst(date.toLocaleDateString(locale, { month: 'short' }), locale)
}

export function AccountsStackedChart({ accounts, data }: AccountsStackedChartProps) {
  const money = useMoney()
  const { i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const [range, setRange] = useState<TimeRange>('1Y')

  const filteredData = useMemo(() => filterByRange(data, range), [data, range])
  const yWidth = yAxisWidth(
    filteredData.flatMap(p => accounts.map(a => p[a.id]).filter(v => typeof v === 'number')),
    money.tick,
  )

  const chartConfig = useMemo(() => {
    const config: ChartConfig = {}
    for (const account of accounts) {
      config[account.id] = {
        label: account.name,
        color: account.color,
      }
    }
    return config
  }, [accounts])

  const labels = useMemo(() => ({
    locale,
    currency: money.currency,
  }), [money.currency, locale])

  if (data.length === 0) return null

  return (
    <div>
      <div className="flex justify-end mb-3">
        <TimeRangeSelector value={range} onChange={setRange} ranges={DAILY_RANGES} />
      </div>
      <ChartContainer config={chartConfig} className="h-[250px] w-full [&>div>div]:!w-full [&>div>div>svg]:!w-full">
        <LineChart data={filteredData} margin={{ top: 10, right: 10, left: 0, bottom: 0 }}>
          <CartesianGrid strokeDasharray="3 3" vertical={false} />
          <XAxis
            dataKey="date"
            {...AXIS_PROPS}
            tickFormatter={(value) => formatXAxisTick(String(value), range, locale)}
          />
          <YAxis
            {...AXIS_PROPS}
            tickFormatter={money.tick}
            width={yWidth}
          />
          <ChartTooltip content={<PnlTooltip accounts={accounts} labels={labels} />} />
          {accounts.map((account) => (
            <Line
              key={account.id}
              dataKey={account.id}
              type="monotone"
              stroke={account.color}
              strokeWidth={2}
              dot={false}
              activeDot={{ r: 3 }}
            />
          ))}
        </LineChart>
      </ChartContainer>
    </div>
  )
}
