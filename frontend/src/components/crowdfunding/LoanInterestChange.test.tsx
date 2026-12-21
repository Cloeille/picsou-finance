import '@testing-library/jest-dom/vitest'
import { describe, expect, it, vi } from 'vitest'
import { render, screen } from '@testing-library/react'
import { LoanInterestChange } from './LoanInterestChange'

let repayments: { data?: unknown; isLoading: boolean; isError?: boolean } = { isLoading: false }
vi.mock('@/features/accounts/hooks', () => ({ useLoanRepayments: () => repayments }))
vi.mock('@/components/shared/PeriodChange', () => ({
  PeriodChange: ({ delta, share, period }: { delta: number; share: number | null; period: string }) => (
    <div data-testid="change" data-share={String(share)}>{`${delta}|${period}`}</div>
  ),
}))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: { month?: string }) => (options?.month ? `${key}:${options.month}` : key),
    i18n: { language: 'en', resolvedLanguage: 'en' },
  }),
}))

const NOW = new Date(2026, 11, 15)
const ROWS = [
  { month: '2025-06', capitalEur: 500, gainEur: 40 },
  { month: '2026-10', capitalEur: 100, gainEur: 8 },
  { month: '2026-12', capitalEur: 0, gainEur: 12.5 },
]

describe('LoanInterestChange', () => {
  it('sums the interest the loans paid over the months the period touches, capital left out', () => {
    repayments = { data: ROWS, isLoading: false }
    const { rerender } = render(<LoanInterestChange accountId={3} period="3M" now={NOW} />)
    // September to December: October's 8 and December's 12.50, not June's 40 nor any capital.
    // Whole months: it says the first one the sum starts from, never "over the period".
    expect(screen.getByTestId('change')).toHaveTextContent('20.5|crowdfunding.history.interestSince:September 2026')
    expect(screen.getByTestId('change')).toHaveAttribute('data-share', 'null')

    rerender(<LoanInterestChange accountId={3} period="ALL" now={NOW} />)
    expect(screen.getByTestId('change')).toHaveTextContent('60.5|crowdfunding.history.interestSince:June 2025')
  })

  it('gives no sum when an interest amount in the period is unknown, never a partial one', () => {
    repayments = { data: [...ROWS.slice(0, 2), { month: '2026-12', capitalEur: 0, gainEur: 12.5, gainPartial: true }], isLoading: false }
    render(<LoanInterestChange accountId={3} period="3M" now={NOW} />)
    expect(screen.queryByTestId('change')).not.toBeInTheDocument()
    expect(screen.getByText(/\u2014/)).toHaveTextContent('crowdfunding.history.interestSince:September 2026')
  })

  it('reads a sum of 0 with a float residue as 0', () => {
    repayments = { data: [
      { month: '2026-10', capitalEur: 0, gainEur: 0.3 },
      { month: '2026-11', capitalEur: 0, gainEur: -0.1 },
      { month: '2026-12', capitalEur: 0, gainEur: -0.2 },
    ], isLoading: false }
    render(<LoanInterestChange accountId={3} period="3M" now={NOW} />)
    expect(screen.getByTestId('change')).toHaveTextContent(/^0\|/)
  })

  it('says nothing while the repayments load or cannot be read', () => {
    repayments = { data: undefined, isLoading: true }
    const { container, rerender } = render(<LoanInterestChange accountId={3} period="1Y" now={NOW} />)
    expect(container).toBeEmptyDOMElement()
    repayments = { data: undefined, isLoading: false, isError: true }
    rerender(<LoanInterestChange accountId={3} period="1Y" now={NOW} />)
    expect(container).toBeEmptyDOMElement()
  })
})
