import '@testing-library/jest-dom/vitest'
import type { ReactNode } from 'react'
import { describe, it, expect, vi } from 'vitest'
import { render, screen } from '@testing-library/react'

const referenceLineProps = vi.hoisted(() => vi.fn())

vi.mock('recharts', () => {
  const Container = ({ children }: { children?: ReactNode }) => <div>{children}</div>
  const Empty = () => null
  return {
    ResponsiveContainer: Container,
    AreaChart: Container,
    Area: Empty,
    CartesianGrid: Empty,
    XAxis: Empty,
    YAxis: Empty,
    Tooltip: Empty,
    ReferenceLine: (props: Record<string, unknown>) => {
      referenceLineProps(props)
      return <span data-testid="reference-line" />
    },
  }
})

vi.mock('@/components/ui/chart', () => ({
  ChartContainer: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
  ChartTooltip: () => null,
  ChartTooltipContent: () => null,
}))

vi.mock('@/features/accounts/hooks', () => ({
  usePropertyValuations: () => ({
    data: [
      { id: 1, valuedAt: '2026-01-01', estimatedValue: 260000 },
      { id: 2, valuedAt: '2026-02-01', estimatedValue: 265000 },
    ],
  }),
}))

vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({
    amount: (value: number) => String(value),
    tick: (value: number) => String(value),
  }),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

const { PropertyValuationChart } = await import('./PropertyValuationChart')

describe('PropertyValuationChart', () => {
  it('themes the cost-basis ReferenceLine label with var(--muted-foreground) for dark mode', () => {
    referenceLineProps.mockReset()
    render(<PropertyValuationChart accountId={7} costBasis={250000} />)

    expect(screen.getByTestId('reference-line')).toBeInTheDocument()
    expect(referenceLineProps).toHaveBeenCalledWith(
      expect.objectContaining({
        y: 250000,
        stroke: 'var(--muted-foreground)',
        label: expect.objectContaining({
          value: 'property.chart.costBasis',
          fill: 'var(--muted-foreground)',
        }),
      }),
    )
  })
})
