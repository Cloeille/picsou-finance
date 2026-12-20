import '@testing-library/jest-dom/vitest'
import { cloneElement } from 'react'
import { describe, it, expect, beforeEach, vi } from 'vitest'
import { act, render, screen } from '@testing-library/react'
import { AXIS_MASK } from '@/lib/money'
import { useAppStore } from '@/stores/app-store'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

/**
 * Recharts does not lay out in jsdom — it measures its container, which reports 0x0 — so the tick
 * labels never reach the DOM and cannot be asserted on directly.
 *
 * The probe stands in for the axis and renders whatever formatter the chart handed it. That makes
 * the assertion below a real one in two ways: it proves the chart masks its scale, and it proves
 * the masking *propagates on toggle*, since the probe only re-renders when the chart passes it a
 * new tickFormatter. If a stale useMemo dependency or a memoised axis broke that chain, this is
 * where it would show.
 */
vi.mock('recharts', async (importOriginal) => {
  const actual = await importOriginal<typeof import('recharts')>()
  return {
    ...actual,
    // A size, so a chart that waits for its container's draws its axis.
    ResponsiveContainer: ({ children }: { children: React.ReactElement<{ width?: number; height?: number }> }) =>
      cloneElement(children, { width: 600, height: 240 }),
    YAxis: ({ tickFormatter }: { tickFormatter?: (value: never) => string }) => (
      <div data-testid="y-ticks">{tickFormatter?.(350_000 as never)}</div>
    ),
  }
})

const { BalanceHistoryChart } = await import('@/components/shared/BalanceHistoryChart')
const { ValueChart } = await import('@/components/shared/ValueChart')

describe('a chart scale', () => {
  beforeEach(() => {
    useAppStore.getState().setHideAmounts(false)
  })

  it('is masked when amounts are hidden, so no magnitude can be read off the grid', () => {
    render(<BalanceHistoryChart data={[
      { date: '2026-01-31', balance: 350_000 },
      { date: '2026-02-28', balance: 360_000 },
    ]} />)

    // 350 000 renders as a compact amount ("350 k €") — the order of magnitude is exactly what a
    // curve plus its axis discloses. ICU builds disagree on the spaces (U+202F, U+00A0) and some
    // keep a ",0" despite minimumFractionDigits: 0, so neither is part of the assertion.
    const tick = screen.getByTestId('y-ticks').textContent?.replace(/[\u202f\u00a0]/g, ' ')
    expect(tick).toMatch(/^350(,0)? ?k ?€$/)

    act(() => { useAppStore.getState().setHideAmounts(true) })

    expect(screen.getByTestId('y-ticks')).toHaveTextContent(AXIS_MASK)
    expect(screen.getByTestId('y-ticks').textContent).not.toMatch(/\d/)
  })

  it("masks a goal's scale too, the target and the forecast included", () => {
    render(
      <ValueChart
        points={[
          { t: new Date(2026, 0, 31).getTime(), total: 350_000 },
          { t: new Date(2026, 1, 28).getTime(), total: 360_000, forecast: 360_000 },
          { t: new Date(2026, 11, 1).getTime(), total: null, forecast: 380_000 },
        ]}
        label="goals.detail.chartTotal"
        forecastLabel="goals.atCurrentPace"
        level={{ value: 400_000, label: 'goals.detail.chartTarget' }}
      />,
    )

    const tick = screen.getByTestId('y-ticks').textContent?.replace(/[\u202f\u00a0]/g, ' ')
    expect(tick).toMatch(/^350(,0)? ?k ?€$/)

    act(() => { useAppStore.getState().setHideAmounts(true) })

    expect(screen.getByTestId('y-ticks')).toHaveTextContent(AXIS_MASK)
    expect(screen.getByTestId('y-ticks').textContent).not.toMatch(/\d/)
  })
})
