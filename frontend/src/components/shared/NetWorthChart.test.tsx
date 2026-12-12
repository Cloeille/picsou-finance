import '@testing-library/jest-dom/vitest'
import { Children, cloneElement, isValidElement, type ReactNode } from 'react'
import { render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { NEGATIVE_AMOUNT_CLASS, POSITIVE_AMOUNT_CLASS } from '@/lib/money'

interface ChartPoint {
  date: string
  total: number | null
  invested?: number | null
  pnl?: number | null
}

interface TooltipPoint {
  date?: string
  timestamp?: string
  total: number | null
  invested?: number | null
  pnl?: number | null
  target?: number
  projection?: number
}

interface TooltipEntry {
  value: number | null
  dataKey: string
  payload: TooltipPoint
}

interface TooltipProps {
  active?: boolean
  payload?: TooltipEntry[]
}

const UNKNOWN_POINT_TOOLTIP: TooltipEntry[] = [
  {
    dataKey: 'total',
    value: 1200,
    payload: { date: '2026-02-01', total: 1200, invested: null, pnl: null },
  },
  {
    dataKey: 'invested',
    value: null,
    payload: { date: '2026-02-01', total: 1200, invested: null, pnl: null },
  },
]

vi.mock('recharts', async (importOriginal) => {
  const { getNiceTickValues } = await importOriginal<typeof import('recharts')>()
  const ResponsiveContainer = ({ children }: { children?: ReactNode }) => <div>{children}</div>
  const AreaChart = ({ data, children }: { data: (ChartPoint & { dateMs?: number })[]; children?: ReactNode }) => (
    <div data-testid="area-chart">
      {data.map((point, index) => (
        <div key={point.date}>
          <span data-testid={`chart-date-${index}`}>{point.date}</span>
          <span data-testid={`chart-date-ms-${index}`}>{point.dateMs ?? ''}</span>
          <span data-testid={`chart-total-${index}`}>{point.total ?? '—'}</span>
          <span data-testid={`chart-invested-${index}`}>{point.invested ?? '—'}</span>
        </div>
      ))}
      {Children.map(children, child => isValidElement(child) && typeof child.type !== 'string' ? child : null)}
    </div>
  )
  const Area = ({ dataKey }: { dataKey: string }) => <span data-testid={`series-${dataKey}`} />
  const Line = ({ dataKey }: { dataKey: string }) => <span data-testid={`series-${dataKey}`} />
  const Legend = ({ content }: { content?: () => ReactNode }) => <div>{content?.()}</div>
  const Empty = () => null

  return {
    getNiceTickValues,
    ResponsiveContainer,
    AreaChart,
    Area,
    Line,
    Legend,
    CartesianGrid: Empty,
    ReferenceLine: Empty,
    XAxis: ({ tickFormatter, ticks }: { tickFormatter?: (v: string | number) => string; ticks?: (string | number)[] }) => (
      <span
        data-testid="x-axis"
        data-tick-str={tickFormatter ? tickFormatter('2026-07-01') : ''}
        data-ticks={ticks ? ticks.map(v => (tickFormatter ? tickFormatter(v) : String(v))).join(',') : ''}
      />
    ),
    YAxis: ({ width, domain, ticks }: { width?: number; domain?: number[]; ticks?: number[] }) => (
      <span data-testid="y-axis" data-width={width} data-domain={domain?.join(',')} data-ticks={ticks?.join(',')} />
    ),
    Tooltip: Empty,
  }
})

let activeTooltipPayload: TooltipEntry[] = UNKNOWN_POINT_TOOLTIP

vi.mock('@/components/ui/chart', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/components/ui/chart')>()
  return {
    ...actual,
    ChartTooltip: ({ content }: { content?: ReactNode }) => {
      if (!isValidElement<TooltipProps>(content)) return null
      return (
        <div data-testid="active-tooltip">
          {cloneElement(content, { active: true, payload: activeTooltipPayload })}
        </div>
      )
    },
  }
})
vi.mock('@/components/shared/TimeRangeSelector', () => ({
  TimeRangeSelector: ({ ranges }: { ranges?: readonly string[] }) => (
    <div data-testid="range-selector" data-ranges={ranges?.join(',') ?? 'default'} />
  ),
}))
vi.mock('@/components/shared/EmptyChartState', () => ({
  EmptyChartState: ({ title }: { title?: string }) => <div data-testid="empty-chart" data-title={title ?? ''} />,
}))
vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({
    // Preserve -0 as '-0' (matching Intl.NumberFormat) so tests catch unnormalized negative zero.
    amount: (value: number) => (Object.is(value, -0) ? '-0' : String(value)),
    tick: (value: number) => String(value),
  }),
}))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

const { NetWorthChart } = await import('./NetWorthChart')

describe('NetWorthChart nullable performance data', () => {
  beforeEach(() => {
    activeTooltipPayload = UNKNOWN_POINT_TOOLTIP
  })

  it('keeps the total while unknown invested capital and PnL stay out of the chart tooltip', () => {
    render(
      <NetWorthChart
        data={[
          { date: '2026-02-01', total: 1200, invested: null, pnl: null },
          { date: '2026-03-01', total: 1250, invested: 1200, pnl: 50 },
        ]}
        range="ALL"
        onRangeChange={() => {}}
      />,
    )

    expect(screen.getByTestId('chart-total-0')).toHaveTextContent('1200')
    expect(screen.getByTestId('chart-invested-0')).toHaveTextContent('—')
    expect(screen.getByTestId('series-total')).toBeInTheDocument()
    expect(screen.getByTestId('series-invested')).toBeInTheDocument()

    const tooltip = screen.getByTestId('active-tooltip')
    expect(tooltip).toHaveTextContent('dashboard.netWorth')
    expect(tooltip).toHaveTextContent('1200')
    expect(tooltip).not.toHaveTextContent('dashboard.invested')
    expect(tooltip).not.toHaveTextContent('dashboard.gainLoss')
    expect(tooltip).not.toHaveTextContent('dashboard.portfolioPerformance')
    const displayedValues = Array.from(tooltip.querySelectorAll('span'), span => span.textContent?.trim())
    expect(displayedValues).not.toContain('0')
  })

  it.each([
    { pnl: 154.3, formatted: '+154.3', colorClass: POSITIVE_AMOUNT_CLASS },
    { pnl: -42.5, formatted: '-42.5', colorClass: NEGATIVE_AMOUNT_CLASS },
    { pnl: 0, formatted: '0', colorClass: '' },
    { pnl: -0, formatted: '0', colorClass: '' },
  ])('renders signed colored PnL ($formatted) in the tooltip without a visible gain/loss label', ({ pnl, formatted, colorClass }) => {
    activeTooltipPayload = [
      {
        dataKey: 'total',
        value: 1250,
        payload: { date: '2026-03-01', total: 1250, invested: 1200, pnl },
      },
      {
        dataKey: 'invested',
        value: 1200,
        payload: { date: '2026-03-01', total: 1250, invested: 1200, pnl },
      },
    ]

    render(
      <NetWorthChart
        data={[{ date: '2026-03-01', total: 1250, invested: 1200, pnl }]}
        range="ALL"
        onRangeChange={() => {}}
      />,
    )

    const tooltip = screen.getByTestId('active-tooltip')
    expect(tooltip).not.toHaveTextContent('dashboard.gainLoss')
    expect(within(tooltip).getByText('dashboard.portfolioPerformance')).toHaveClass('sr-only')

    const pnlAmount = within(tooltip).getByText(formatted)
    if (colorClass) {
      expect(pnlAmount).toHaveClass(colorClass)
    } else {
      expect(pnlAmount).not.toHaveClass(POSITIVE_AMOUNT_CLASS)
      expect(pnlAmount).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
    }
    const visibleSpansInRow = Array.from(pnlAmount.parentElement!.querySelectorAll('span'))
      .filter(span => !span.classList.contains('sr-only'))
    expect(visibleSpansInRow).toHaveLength(1)
  })
})

describe('NetWorthChart Y axis width', () => {
  const axisWidth = (props: { invested: number | null; showInvested: boolean }) => {
    const { unmount } = render(
      <NetWorthChart
        data={[{ date: '2026-02-01', total: 100, invested: props.invested, pnl: null }]}
        range="ALL"
        onRangeChange={() => {}}
        showInvested={props.showInvested}
      />,
    )
    const width = Number(screen.getByTestId('y-axis').dataset.width)
    unmount()
    return width
  }

  it('is sized for the visible series only when invested capital is hidden', () => {
    const withoutInvestedData = axisWidth({ invested: null, showInvested: false })

    expect(axisWidth({ invested: 100_000, showInvested: false })).toBe(withoutInvestedData)
    expect(axisWidth({ invested: 100_000, showInvested: true })).toBeGreaterThan(withoutInvestedData)
  })
})

describe('NetWorthChart Y axis fit', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-11-29T12:00:00Z'))
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  const yDomain = () => (screen.getByTestId('y-axis').dataset.domain ?? '').split(',').map(Number)

  it('fits the axis to the selected range instead of starting at zero, and refits on a range change', () => {
    const data = [
      { date: '2024-01-01', total: 20_000 },
      { date: '2026-11-24', total: 56_500 },
      { date: '2026-11-26', total: 57_500 },
      { date: '2026-11-28', total: 57_100 },
    ]
    const { rerender } = render(<NetWorthChart data={data} range="7D" onRangeChange={() => {}} showInvested={false} />)

    const [low, high] = yDomain()
    expect(low).toBeGreaterThanOrEqual(56_000)
    expect(low).toBeLessThan(56_500)
    expect(high).toBeGreaterThan(57_500)
    expect(high).toBeLessThanOrEqual(58_000)
    expect(screen.getByTestId('y-axis').dataset.ticks?.split(',')[0]).toBe(String(low))

    rerender(<NetWorthChart data={data} range="ALL" onRangeChange={() => {}} showInvested={false} />)

    expect(yDomain()[0]).toBeLessThan(20_000)
  })

  it('stretches the axis to a goal target drawn above the balances', () => {
    const data = [
      { date: '2026-11-24', total: 56_500 },
      { date: '2026-11-28', total: 57_500 },
    ]
    const target = { startDate: '2026-11-24', startValue: 56_500, endDate: '2026-11-28', endValue: 80_000, label: 'goal' }
    render(<NetWorthChart data={data} range="7D" onRangeChange={() => {}} showInvested={false} target={target} />)

    expect(yDomain()[1]).toBeGreaterThanOrEqual(80_000)
  })
})

describe('NetWorthChart balance-only mode (totalLabel + showInvested=false)', () => {
  it('uses totalLabel in legend and tooltip, hides invested/PnL rows, and keeps balance in neutral ink', () => {
    activeTooltipPayload = [
      {
        dataKey: 'total',
        value: 4200,
        payload: { date: '2026-03-01', total: 4200, invested: 4200, pnl: 0 },
      },
    ]

    render(
      <NetWorthChart
        data={[{ date: '2026-03-01', total: 4200, invested: 4200, pnl: 0 }]}
        range="ALL"
        onRangeChange={() => {}}
        showInvested={false}
        totalLabel="accounts.balance"
      />,
    )

    expect(screen.getByTestId('series-total')).toBeInTheDocument()
    expect(screen.queryByTestId('series-invested')).not.toBeInTheDocument()

    const tooltip = screen.getByTestId('active-tooltip')
    expect(tooltip).toHaveTextContent('accounts.balance')
    expect(screen.getAllByText('accounts.balance')).toHaveLength(2)
    expect(screen.queryByText('dashboard.netWorth')).not.toBeInTheDocument()
    expect(tooltip).not.toHaveTextContent('dashboard.invested')
    expect(tooltip).not.toHaveTextContent('dashboard.portfolioPerformance')

    const amountEl = within(tooltip).getByText('4200')
    expect(amountEl).not.toHaveClass(POSITIVE_AMOUNT_CLASS)
    expect(amountEl).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
  })
})

describe('NetWorthChart empty range', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-11-29T12:00:00Z'))
  })
  afterEach(() => {
    vi.useRealTimers()
  })

  it('keeps the selector and shows an empty state when the range holds no point, then draws ALL', () => {
    const data = [
      { date: '2024-06-01', total: 3000, invested: 3000, pnl: 0 },
      { date: '2025-01-01', total: 3200, invested: 3200, pnl: 0 },
    ]
    const ranges = ['7D', '1M', '3M', 'YTD', '1Y', 'ALL'] as const

    const { rerender } = render(
      <NetWorthChart data={data} range="1Y" ranges={ranges} onRangeChange={() => {}} showInvested={false} />,
    )

    expect(screen.getByTestId('range-selector')).toHaveAttribute('data-ranges', '7D,1M,3M,YTD,1Y,ALL')
    expect(screen.getByTestId('empty-chart')).toHaveAttribute('data-title', 'dashboard.noHistoryForRange')
    expect(screen.queryByTestId('area-chart')).not.toBeInTheDocument()

    rerender(<NetWorthChart data={data} range="ALL" ranges={ranges} onRangeChange={() => {}} showInvested={false} />)

    expect(screen.getByTestId('range-selector')).toBeInTheDocument()
    expect(screen.queryByTestId('empty-chart')).not.toBeInTheDocument()
    expect(screen.getByTestId('chart-total-0')).toHaveTextContent('3000')
  })

  it('shows a placeholder instead of the empty state while the caller is still fetching', () => {
    const { rerender } = render(<NetWorthChart data={[]} range="1Y" onRangeChange={() => {}} loading />)

    expect(screen.getByTestId('range-selector')).toBeInTheDocument()
    expect(screen.getByTestId('net-worth-chart-loading')).toBeInTheDocument()
    expect(screen.queryByTestId('empty-chart')).not.toBeInTheDocument()

    rerender(<NetWorthChart data={[]} range="1Y" onRangeChange={() => {}} />)

    expect(screen.queryByTestId('net-worth-chart-loading')).not.toBeInTheDocument()
    expect(screen.getByTestId('empty-chart')).toBeInTheDocument()
  })
})

describe('NetWorthChart dates west of UTC', () => {
  beforeEach(() => {
    vi.stubEnv('TZ', 'America/New_York')
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-06-15T12:00:00Z'))
  })
  afterEach(() => { vi.useRealTimers(); vi.unstubAllEnvs() })

  it('keeps Jan 1 inside YTD and anchors date-only points at local midnight', () => {
    render(
      <NetWorthChart data={[{ date: '2026-01-01', total: 1000 }, { date: '2026-06-01', total: 1200 }]} range="YTD" onRangeChange={() => {}} />,
    )
    expect(screen.getByTestId('chart-date-0')).toHaveTextContent('2026-01-01')
    const janDate = new Date(Number(screen.getByTestId('chart-date-ms-0').textContent))
    expect([janDate.getMonth(), janDate.getDate()]).toEqual([0, 1])
    expect(screen.getByTestId('x-axis')).toHaveAttribute('data-tick-str', 'Jul')
  })

  it('emits at most one tick per month over a 1Y span so month labels never repeat', () => {
    render(
      <NetWorthChart
        data={[
          { date: '2025-12-01', total: 100 },
          { date: '2026-06-01', total: 110 },
          { date: '2026-11-30', total: 120 },
        ]}
        range="ALL"
        onRangeChange={() => {}}
      />,
    )
    const ticks = (screen.getByTestId('x-axis').getAttribute('data-ticks') ?? '').split(',').filter(Boolean)
    expect(ticks.length).toBe(12)
    expect(new Set(ticks).size).toBe(ticks.length)
  })

  it('adds 2-digit years on an exact 1Y span starting on the 1st so boundary months stay distinct', () => {
    render(
      <NetWorthChart
        data={[
          { date: '2025-12-01', total: 100 },
          { date: '2026-06-01', total: 110 },
          { date: '2026-12-01', total: 120 },
        ]}
        range="ALL"
        onRangeChange={() => {}}
      />,
    )
    const ticks = (screen.getByTestId('x-axis').getAttribute('data-ticks') ?? '').split(',').filter(Boolean)
    expect(ticks.length).toBe(7)
    expect(ticks[0]).toMatch(/25/)
    expect(ticks[ticks.length - 1]).toMatch(/26/)
    expect(new Set(ticks).size).toBe(ticks.length)
  })

  it('keeps day numbers on a 3M span (<= 95 days) and includes years beyond 12 months', () => {
    const { rerender } = render(
      <NetWorthChart
        data={[
          { date: '2026-03-15', total: 100 },
          { date: '2026-06-10', total: 110 },
        ]}
        range="3M"
        onRangeChange={() => {}}
      />,
    )
    expect(screen.getByTestId('x-axis')).toHaveAttribute('data-ticks', '')
    expect(screen.getByTestId('x-axis').getAttribute('data-tick-str')).toMatch(/1/)

    rerender(
      <NetWorthChart
        data={[
          { date: '2024-06-01', total: 100 },
          { date: '2026-06-01', total: 150 },
        ]}
        range="ALL"
        onRangeChange={() => {}}
      />,
    )
    const ticks = (screen.getByTestId('x-axis').getAttribute('data-ticks') ?? '').split(',').filter(Boolean)
    expect(ticks.length).toBeGreaterThan(0)
    expect(ticks.length).toBeLessThanOrEqual(12)
    expect(ticks[0]).toMatch(/24/)
    expect(new Set(ticks).size).toBe(ticks.length)
  })
})
