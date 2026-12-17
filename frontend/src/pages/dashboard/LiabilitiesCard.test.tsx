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
  formatLocalDate: (date: string) => `formatted(${date})`,
  // Whatever the test runner's locale, a share reads the same.
  formatPercent: (points: number) => `${Math.round(points)} %`,
  // A fixed "today": the statements below are due after it unless a test says otherwise.
  toLocalIsoDate: () => '2026-11-01',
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
    expect(container).toHaveTextContent('dashboard.debts.repaidMonthly(share=32 %,amount=1050 EUR)')
  })

  it('shows the repaid share alone when the monthly payment is unknown', () => {
    const { container } = renderCard([{ ...baseLoan, monthlyPayment: null, percentPaid: 50 }])
    expect(container).toHaveTextContent('dashboard.debts.repaid(share=50 %)')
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

  it('shows the amount due and due date for a credit card instead of loan details', () => {
    const { container } = renderCard([{ ...baseCard, paymentDueAmountEur: 912.4, paymentDueDate: '2026-11-05' }])
    expect(container).toHaveTextContent('dashboard.amountDue 912.4 EUR · dashboard.dueOn(date=formatted(2026-11-05))')
    expect(screen.queryByText('dashboard.loanParamsUnconfigured')).toBeNull()
    expect(screen.queryByRole('progressbar')).toBeNull()
  })

  it('shows a statement already debited as the last statement, not as an amount due', () => {
    const { container } = renderCard([{ ...baseCard, paymentDueAmountEur: 120, paymentDueDate: '2026-10-31', cardNature: 'DEFERRED_DEBIT' }])
    expect(container).toHaveTextContent('dashboard.lastStatement 120 EUR · dashboard.debitedOn(date=formatted(2026-10-31))')
    expect(container).not.toHaveTextContent('dashboard.amountDue')
  })

  it('keeps an amount due on another card whose due date has passed', () => {
    const { container } = renderCard([{ ...baseCard, paymentDueAmountEur: 120, paymentDueDate: '2026-10-31', cardNature: 'CREDIT' }])
    expect(container).toHaveTextContent('dashboard.amountDue')
    expect(container).not.toHaveTextContent('dashboard.lastStatement')
  })

  it('keeps an amount due on a deferred-debit statement still to come', () => {
    const { container } = renderCard([{ ...baseCard, paymentDueAmountEur: 80, paymentDueDate: '2026-11-30', cardNature: 'DEFERRED_DEBIT' }])
    expect(container).toHaveTextContent('dashboard.amountDue 80 EUR · dashboard.dueOn(date=formatted(2026-11-30))')
    expect(container).not.toHaveTextContent('dashboard.lastStatement')
  })

  it('reads a statement debited today as the last statement', () => {
    const { container } = renderCard([{ ...baseCard, paymentDueAmountEur: 120, paymentDueDate: '2026-11-01', cardNature: 'DEFERRED_DEBIT' }])
    expect(container).toHaveTextContent('dashboard.lastStatement')
  })

  it('shows only the known half of a credit card statement', () => {
    const { container } = renderCard([{ ...baseCard, paymentDueDate: '2026-11-05' }])
    expect(container).toHaveTextContent('dashboard.dueOn(date=formatted(2026-11-05))')
    expect(container).not.toHaveTextContent('dashboard.amountDue')
    expect(container).not.toHaveTextContent('·')
  })

  it('shows nothing extra for a credit card without statement data', () => {
    renderCard([baseCard])
    expect(screen.getByRole('link', { name: /Card/ })).toHaveTextContent(/^Card2254\.9 EUR$/)
  })
})
