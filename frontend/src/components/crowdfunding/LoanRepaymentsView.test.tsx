import '@testing-library/jest-dom/vitest'
import { describe, expect, it, vi } from 'vitest'
import { render, screen } from '@testing-library/react'
import { LoanRepaymentsView } from './LoanRepaymentsView'

let repayments: { data?: unknown; isLoading: boolean; isError?: boolean } = { isLoading: false }
vi.mock('@/features/accounts/hooks', () => ({ useLoanRepayments: () => repayments }))
vi.mock('./RepaymentsChart', () => ({
  RepaymentsChart: ({ bars }: { bars: { month: string }[] }) => (
    <div data-testid="repayments-chart">{bars.map(bar => bar.month).join(',')}</div>
  ),
}))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'en', resolvedLanguage: 'en' } }),
}))

const NOW = new Date(2026, 11, 15)

describe('LoanRepaymentsView', () => {
  it('draws the months the summary card\'s period touches', () => {
    repayments = { data: [{ month: '2026-12', capitalEur: 100, gainEur: 8 }], isLoading: false }
    const { rerender } = render(<LoanRepaymentsView accountId={3} period="3M" now={NOW} />)
    expect(screen.getByTestId('repayments-chart')).toHaveTextContent('2026-09,2026-10,2026-11,2026-12')
    // A year: from December last year, as the card's curve cuts it.
    rerender(<LoanRepaymentsView accountId={3} period="1Y" now={NOW} />)
    expect(screen.getByTestId('repayments-chart')).toHaveTextContent(/^2025-12,.*,2026-12$/)
  })

  it('says the repayments could not be read rather than that none came', () => {
    repayments = { data: undefined, isLoading: false, isError: true }
    render(<LoanRepaymentsView accountId={3} period="1Y" now={NOW} />)
    expect(screen.getByText('crowdfunding.history.error')).toBeInTheDocument()
    expect(screen.queryByTestId('repayments-chart')).not.toBeInTheDocument()
  })
})
