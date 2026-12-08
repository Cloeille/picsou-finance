import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'en', language: 'en' } }),
}))

// Recharts does not lay out in jsdom: the probe reads the domain the chart hands its Y axis.
vi.mock('recharts', async (importOriginal) => {
  const actual = await importOriginal<typeof import('recharts')>()
  return {
    ...actual,
    YAxis: ({ domain }: { domain?: number[] }) => <div data-testid="y-axis" data-domain={domain?.join(',')} />,
  }
})

const { BalanceHistoryChart } = await import('./BalanceHistoryChart')

describe('BalanceHistoryChart', () => {
  it('fits the Y axis to the balances instead of starting at zero', () => {
    render(<BalanceHistoryChart data={[
      { date: '2026-11-01', balance: 56_500 },
      { date: '2026-11-15', balance: 57_500 },
    ]} />)

    expect(screen.getByTestId('y-axis').dataset.domain).toBe('56400,57600')
  })
})
