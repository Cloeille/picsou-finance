import { act, render, screen } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AXIS_MASK } from '@/lib/money'
import { fittedYTicks, ticksWidth } from '@/lib/chart-axis'
import { useAppStore } from '@/stores/app-store'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'en', language: 'en' } }),
}))

// Recharts does not lay out in jsdom: the probe reads what the chart hands its Y axis.
vi.mock('recharts', async (importOriginal) => {
  const actual = await importOriginal<typeof import('recharts')>()
  return {
    ...actual,
    YAxis: ({ domain, ticks, width, tickFormatter }: {
      domain?: number[]
      ticks?: number[]
      width?: number
      tickFormatter?: (value: number) => string
    }) => (
      <div
        data-testid="y-axis"
        data-domain={domain?.join(',')}
        data-width={width}
        data-labels={ticks?.map((t) => tickFormatter?.(t)).join('|')}
      />
    ),
  }
})

const { BalanceHistoryChart } = await import('./BalanceHistoryChart')

describe('BalanceHistoryChart', () => {
  beforeEach(() => {
    useAppStore.getState().setHideAmounts(false)
  })

  it('fits the Y axis to the balances instead of starting at zero', () => {
    render(<BalanceHistoryChart data={[
      { date: '2026-11-01', balance: 56_500 },
      { date: '2026-11-15', balance: 57_500 },
    ]} />)

    expect(screen.getByTestId('y-axis').dataset.domain).toBe('56400,57600')
  })

  it('masks every axis label and sizes the axis for the mask when amounts are hidden', () => {
    const data = [
      { date: '2026-11-01', balance: 56_500 },
      { date: '2026-11-15', balance: 57_500 },
    ]
    const ticks = fittedYTicks(data.map((d) => d.balance))
    render(<BalanceHistoryChart data={data} />)

    act(() => { useAppStore.getState().setHideAmounts(true) })

    const axis = screen.getByTestId('y-axis')
    expect(axis.dataset.labels).toBe(ticks.map(() => AXIS_MASK).join('|'))
    expect(axis.dataset.labels).not.toMatch(/\d/)
    expect(Number(axis.dataset.width)).toBe(ticksWidth(ticks, () => AXIS_MASK))
  })

  it('draws a series that dips below zero on an axis that crosses it', () => {
    render(<BalanceHistoryChart data={[
      { date: '2026-11-01', balance: -2_000 },
      { date: '2026-11-15', balance: 1_000 },
    ]} />)

    const axis = screen.getByTestId('y-axis')
    const [low, high] = axis.dataset.domain!.split(',').map(Number)
    expect(low).toBeLessThan(-2_000)
    expect(high).toBeGreaterThan(1_000)
    expect(axis.dataset.labels).toContain('-')
  })
})
