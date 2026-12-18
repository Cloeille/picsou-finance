import '@testing-library/jest-dom/vitest'
import { afterEach, beforeEach, describe, it, expect, vi } from 'vitest'
import { render, screen } from '@testing-library/react'
import { LiabilitiesCard } from './LiabilitiesCard'
import type { DashboardData } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, string>) =>
      opts ? `${key}(${Object.entries(opts).map(([k, v]) => `${k}=${v}`).join(',')})` : key,
  }),
}))

vi.mock('@/hooks/use-money', () => ({
  // A code, not the symbol: the money guard keeps every currency symbol in the formatter.
  useMoney: () => ({ amount: (v: number) => `${v} EUR` }),
}))

vi.mock('@/lib/utils', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/utils')>()),
  // Whatever the test runner's locale, a share reads the same.
  formatPercent: (points: number) => `${Math.round(points)} %`,
}))

function renderCard(liabilities: DashboardData['liabilities']) {
  return render(<LiabilitiesCard liabilities={liabilities} />)
}

// Astryx reads the reduced-motion and pointer queries, which jsdom does not implement.
beforeEach(() => {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }))
})

afterEach(() => {
  vi.unstubAllGlobals()
})

const baseLoan = {
  accountId: 1,
  name: 'Mortgage',
  color: '#6366f1',
  balanceEur: 118200,
  percentage: 0,
  accountType: 'LOAN' as const,
  hasHoldings: false,
}

const baseCard = {
  accountId: 2,
  name: 'Card',
  color: '#2e77bc',
  balanceEur: 2254.9,
  percentage: 100,
  accountType: 'CREDIT_CARD' as const,
  hasHoldings: false,
}

describe('LiabilitiesCard', () => {
  it('links each debt to its account and shows what is owed', () => {
    renderCard([{ ...baseLoan, monthlyPayment: null, percentPaid: null }])
    expect(screen.getByRole('link', { name: /Mortgage/ })).toHaveAttribute('href', '/accounts/1')
    expect(screen.getByText('118200 EUR')).toBeInTheDocument()
  })

  it('shows the repaid share and the monthly payment of a configured loan', () => {
    const { container } = renderCard([{ ...baseLoan, monthlyPayment: 1050, percentPaid: 32.4 }])
    expect(screen.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '32.4')
    // Each at its end of the line: joined, the two figures ran on as one.
    expect(screen.getByText('dashboard.debts.repaid(share=32 %)')).toBeInTheDocument()
    expect(screen.getByText('dashboard.debts.monthly(amount=1050 EUR)')).toBeInTheDocument()
    expect(container).not.toHaveTextContent('·')
  })

  it('shows the repaid share alone when the monthly payment is unknown', () => {
    const { container } = renderCard([{ ...baseLoan, monthlyPayment: null, percentPaid: 50 }])
    expect(container).toHaveTextContent('dashboard.debts.repaid(share=50 %)')
    expect(container).not.toHaveTextContent('dashboard.debts.monthly')
  })

  it('says so when a loan has no parameters', () => {
    renderCard([{ ...baseLoan, monthlyPayment: null, percentPaid: null }])
    expect(screen.getByText('dashboard.loanParamsUnconfigured')).toBeInTheDocument()
    expect(screen.queryByRole('progressbar')).toBeNull()
  })

  it('never renders NaN when the JSON omits the loan fields', () => {
    // Shape of the wire format: the backend drops null fields entirely (non_null inclusion).
    const data = JSON.parse(
      '{"totalNetWorth":0,"totalLiabilities":15000,"liabilities":[' +
        '{"accountId":1,"name":"Imported loan","color":"#f97316","balanceEur":15000,' +
        '"percentage":100,"accountType":"LOAN","hasHoldings":false}]}'
    ) as DashboardData
    const { container } = renderCard(data.liabilities)
    expect(container).not.toHaveTextContent('NaN')
    expect(screen.queryByRole('progressbar')).toBeNull()
    expect(screen.getByText('dashboard.loanParamsUnconfigured')).toBeInTheDocument()
  })

  it('shows a credit card by its balance alone, its statement being a task on the same page', () => {
    const { container } = renderCard([{ ...baseCard, paymentDueAmountEur: 912.4, paymentDueDate: '2026-11-05' }])
    expect(screen.getByText('2254.9 EUR')).toBeInTheDocument()
    expect(container).not.toHaveTextContent('912.4')
    expect(screen.queryByText('dashboard.loanParamsUnconfigured')).toBeNull()
    expect(screen.queryByRole('progressbar')).toBeNull()
  })

  it('shows nothing extra for a credit card without statement data', () => {
    renderCard([baseCard])
    expect(screen.getByRole('link', { name: /Card/ })).toHaveTextContent(/^Card2254\.9 EUR$/)
  })
})
