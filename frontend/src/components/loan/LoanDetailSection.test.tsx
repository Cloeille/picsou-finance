import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { LoanDetailSection } from './LoanDetailSection'
import { useLoanSummary } from '@/features/accounts/hooks'
import type { DebtInfo, LoanInstallment, LoanSummary } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    // A count is printed after its key, so the duration can be read.
    t: (key: string, options?: { count?: number; years?: string; months?: string }) =>
      options?.count != null ? `${key} ${options.count}` : options?.years ? `${options.years} + ${options.months}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (value: number) => `amount ${value}`, tick: String, quantity: String, currency: 'EUR' }),
}))

// The chart draws in a measured box jsdom does not have: what it is given is what matters here.
const chartProps = vi.hoisted(() => ({ last: null as null | { points: { t: number; total: number }[]; marker?: { t: number; label: string } } }))
vi.mock('@/components/shared/ValueChart', () => ({
  ValueChart: (props: { points: { t: number; total: number }[]; marker?: { t: number; label: string } }) => {
    chartProps.last = props
    return <div data-testid="value-chart" />
  },
}))

const listed = vi.hoisted(() => ({ accounts: [] as { id: number; name: string; type: string }[] }))
vi.mock('@/features/accounts/hooks', () => ({
  useLoanSummary: vi.fn(),
  useAccounts: () => ({ data: listed.accounts }),
}))

const summary: LoanSummary = {
  totalInstallments: 180,
  paidInstallments: 24,
  remainingInstallments: 156,
  endDate: '2040-01-01',
  monthlyPayment: 800,
  monthlyCapital: 600,
  monthlyInterest: 180,
  monthlyInsurance: 20,
  totalCost: 200_000,
  totalCapitalCost: 180_000,
  totalInterestCost: 18_000,
  totalInsuranceCost: 2_000,
  fileFees: 0,
  totalRepaid: 19_200,
  capitalRepaid: 14_400,
  interestRepaid: 4_320,
  insuranceRepaid: 480,
  remainingBalance: 165_600,
  capitalRepaidPct: 8,
}

const schedule: LoanInstallment[] = [
  { number: 1, date: '2026-06-01', capital: 500, interest: 200, insurance: 20, totalPayment: 720, remainingBalance: 100_500 },
  { number: 2, date: '2026-07-01', capital: 500, interest: 199, insurance: 20, totalPayment: 719, remainingBalance: 100_000 },
  { number: 3, date: '2026-08-01', capital: 500, interest: 198, insurance: 20, totalPayment: 718, remainingBalance: 99_500 },
]

const debt: DebtInfo = {
  linkedAccountId: 11,
  linkedAccountName: 'Maison',
  borrowedAmount: 180_000,
  interestRate: 0.0185,
  monthlyPayment: 800,
  lenderName: 'Banque',
  startDate: '2025-01-05',
  endDate: '2040-01-01',
  insuranceMonthly: 20,
  fileFees: 0,
}

const NOW = new Date(2026, 6, 15)

// `null` for a loan without recorded terms: an explicit `undefined` would take the default.
function renderSection(loan: Partial<LoanSummary> = {}, debtInfo: DebtInfo | null = debt) {
  vi.mocked(useLoanSummary).mockReturnValue({
    data: { summary: { ...summary, ...loan }, schedule },
    isLoading: false,
    isError: false,
  } as never)
  return render(
    <MemoryRouter>
      <LoanDetailSection account={{ id: 7, debt: debtInfo ?? undefined }} now={NOW} />
    </MemoryRouter>,
  )
}

/** A term's value: each fact is a `dt` holding its name, then the `dd` holding its value. */
const value = (label: string) => screen.getByText(label).closest('dt')?.nextElementSibling

describe('LoanDetailSection', () => {
  beforeEach(() => {
    chartProps.last = null
    listed.accounts = [{ id: 11, name: 'Maison', type: 'REAL_ESTATE' }, { id: 4, name: 'Compte courant', type: 'CHECKING' }]
  })

  it('draws the capital left installment by installment, today marked on it', () => {
    // West of Greenwich, an ISO date read as UTC midnight fell on the day before.
    vi.stubEnv('TZ', 'America/New_York')
    renderSection()
    vi.unstubAllEnvs()

    expect(screen.getByText('debt.schedule')).toBeInTheDocument()
    expect(chartProps.last?.points.map((p) => p.total)).toEqual([100_500, 100_000, 99_500])
    // Each installment on its own calendar day, in local time.
    const july = new Date(chartProps.last!.points[1].t)
    expect([july.getMonth(), july.getDate()]).toEqual([6, 1])
    expect(chartProps.last?.marker).toEqual({ t: NOW.getTime(), label: 'debt.today' })
  })

  it('leaves today unmarked outside the schedule', () => {
    vi.mocked(useLoanSummary).mockReturnValue({
      data: { summary, schedule },
      isLoading: false,
      isError: false,
    } as never)
    render(
      <MemoryRouter>
        <LoanDetailSection account={{ id: 7, debt }} now={new Date(2030, 0, 1)} />
      </MemoryRouter>,
    )

    expect(chartProps.last?.marker).toBeUndefined()
  })

  it('states the terms once, and none of the figures the summary above already gives', () => {
    renderSection()

    expect(value('debt.borrowedAmount')).toHaveTextContent('amount 180000')
    // The rate as the bank writes it, not rounded to one decimal.
    expect(value('debt.interestRate')).toHaveTextContent('1,85 %')
    expect(value('debt.duration')).toHaveTextContent('debt.durationYears 15')
    expect(value('debt.interest')).toHaveTextContent('amount 18000')
    expect(value('debt.insurance')).toHaveTextContent('amount 2000')
    expect(value('debt.creditCost')).toHaveTextContent('amount 20000')
    expect(value('debt.paidSoFar')).toHaveTextContent('amount 19200')
    expect(value('debt.financedProperty')).toHaveTextContent('Maison')
    expect(screen.getByRole('link', { name: 'Maison' })).toHaveAttribute('href', '/accounts/11')
    // What is owed, the payment and the end date are the page summary's.
    expect(screen.queryByText('amount 165600')).not.toBeInTheDocument()
    expect(screen.queryByText('amount 800')).not.toBeInTheDocument()
    expect(screen.queryByText('debt.fileFees')).not.toBeInTheDocument()
  })

  it('leaves out the cost in all when the interest is the only cost', () => {
    renderSection({ totalInsuranceCost: 0, totalInstallments: 76 })

    expect(screen.queryByText('debt.insurance')).not.toBeInTheDocument()
    expect(screen.queryByText('debt.creditCost')).not.toBeInTheDocument()
    // 76 months in years and months, not left for the reader to divide.
    expect(value('debt.duration')).toHaveTextContent('debt.durationYears 6 + debt.durationMonths 4')
  })

  it('names an account the payments leave as such, and leaves out one no longer listed', () => {
    const { unmount } = renderSection({}, { ...debt, linkedAccountId: 4, linkedAccountName: 'Compte courant' })
    expect(value('debt.paidFrom')).toHaveTextContent('Compte courant')
    expect(screen.queryByText('debt.financedProperty')).not.toBeInTheDocument()
    unmount()

    renderSection({}, { ...debt, linkedAccountId: 99, linkedAccountName: 'Supprimé' })
    expect(screen.queryByRole('link')).not.toBeInTheDocument()
  })

  it('leaves out the terms the loan does not record', () => {
    renderSection({}, null)

    expect(screen.queryByText('debt.interestRate')).not.toBeInTheDocument()
    expect(screen.queryByText('debt.startDate')).not.toBeInTheDocument()
    expect(screen.queryByRole('link')).not.toBeInTheDocument()
  })

  it('renders nothing while the schedule loads or when it fails — the editor lives on the page (issue #550)', () => {
    vi.mocked(useLoanSummary).mockReturnValue({ data: undefined, isLoading: true, isError: false } as never)
    const { container, rerender } = render(<LoanDetailSection account={{ id: 7, debt }} now={NOW} />)
    expect(container).toBeEmptyDOMElement()

    vi.mocked(useLoanSummary).mockReturnValue({ data: undefined, isLoading: false, isError: true } as never)
    rerender(<LoanDetailSection account={{ id: 7, debt }} now={NOW} />)
    expect(container).toBeEmptyDOMElement()
  })
})
