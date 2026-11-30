import '@testing-library/jest-dom/vitest'
import { Children, cloneElement, isValidElement, type ComponentProps, type ReactElement, type ReactNode } from 'react'
import { render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

let tooltipPayload: unknown[] = []

vi.mock('recharts', async (importOriginal) => ({
  ...(await importOriginal<typeof import('recharts')>()),
  ResponsiveContainer: ({ children }: { children?: ReactNode }) => <div>{children}</div>,
  AreaChart: ({ children }: { children?: ReactNode }) => <div>{Children.map(children, c => isValidElement(c) && typeof c.type !== 'string' ? c : null)}</div>,
  Area: () => null, CartesianGrid: () => null, YAxis: () => null, Tooltip: () => null,
  ReferenceLine: ({ x }: { x?: string | number }) => <span data-testid="ref-line" data-x={String(x ?? '')} />,
  XAxis: ({ tickFormatter }: { tickFormatter?: (v: string) => string }) => <span data-testid="x-tick">{tickFormatter?.('2026-07-01') ?? ''}</span>,
}))
vi.mock('@/components/ui/chart', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/components/ui/chart')>()),
  ChartTooltip: ({ content }: { content?: ReactNode }) => isValidElement(content)
    ? <div data-testid="tooltip">{cloneElement(content as ReactElement<Record<string, unknown>>, { active: true, payload: tooltipPayload })}</div> : null,
}))
vi.mock('@/hooks/use-money', () => ({ useMoney: () => ({ amount: String, tick: String, currency: 'EUR' }) }))
vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (k: string) => k, i18n: { resolvedLanguage: 'en', language: 'en' } }) }))
vi.mock('@/features/accounts/hooks', () => ({
  usePropertyValuations: () => ({ data: [{ valuedAt: '2026-07-01', estimatedValue: 300_000 }, { valuedAt: '2026-08-01', estimatedValue: 305_000 }] }),
}))

const { BalanceHistoryChart } = await import('./BalanceHistoryChart')
const { LoanAmortizationChart } = await import('@/components/loan/LoanAmortizationChart')
const { LoanProgressCard } = await import('@/components/loan/LoanProgressCard')
const { PropertyValuationChart } = await import('@/components/property/PropertyValuationChart')
const { PropertyFinancingCard } = await import('@/components/property/PropertyFinancingCard')

const SCHEDULE = [
  { number: 1, date: '2026-06-01', capital: 500, interest: 200, insurance: 20, totalPayment: 720, remainingBalance: 100_500 },
  { number: 2, date: '2026-07-01', capital: 500, interest: 199, insurance: 20, totalPayment: 719, remainingBalance: 100_000 },
  { number: 3, date: '2026-07-02', capital: 500, interest: 198, insurance: 20, totalPayment: 718, remainingBalance: 99_500 },
]

describe('chart and card date-only formatting across time zones', () => {
  beforeEach(() => {
    vi.stubEnv('TZ', 'America/New_York')
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-07-01T12:00:00Z'))
    tooltipPayload = []
  })
  afterEach(() => { vi.useRealTimers(); vi.unstubAllEnvs() })

  it('keeps BalanceHistoryChart and PropertyValuationChart ticks in July', () => {
    const { unmount } = render(<BalanceHistoryChart data={[{ date: '2026-07-01', balance: 1000 }]} />)
    expect(screen.getByTestId('x-tick')).toHaveTextContent('Jul 1')
    unmount()
    render(<PropertyValuationChart accountId={1} costBasis={250_000} />)
    expect(screen.getByTestId('x-tick')).toHaveTextContent('Jul 26')
  })

  it('keeps LoanAmortizationChart axis, tooltip, and today marker on their calendar dates', () => {
    tooltipPayload = [{ value: 100_000, payload: { date: '2026-07-01', remaining: 100_000, isPast: true } }]
    const { rerender } = render(<LoanAmortizationChart schedule={SCHEDULE} />)
    expect(screen.getByTestId('x-tick')).toHaveTextContent('Jul 26')
    expect(screen.getByTestId('tooltip')).toHaveTextContent('July 2026')
    expect(screen.getByTestId('ref-line')).toHaveAttribute('data-x', '2026-07-01')
    vi.stubEnv('TZ', 'Europe/Paris')
    rerender(<LoanAmortizationChart schedule={SCHEDULE.slice(0, 2)} />)
    expect(screen.getByTestId('ref-line')).toHaveAttribute('data-x', '2026-07-01')
  })

  it('keeps LoanProgressCard and PropertyFinancingCard end dates in July', () => {
    const summary = { totalInstallments: 120, paidInstallments: 12, remainingInstallments: 108, endDate: '2036-07-01', monthlyPayment: 800, monthlyCapital: 600, monthlyInterest: 180, monthlyInsurance: 20, totalCost: 96_000, totalCapitalCost: 80_000, totalInterestCost: 14_000, totalInsuranceCost: 2_000, fileFees: 0, totalRepaid: 9_600, capitalRepaid: 7_200, interestRepaid: 2_160, insuranceRepaid: 240, remainingBalance: 72_800, capitalRepaidPct: 10 }
    const line = { propertyId: 1, propertyName: 'Home', grossValue: 300_000, outstandingDebt: 150_000, netValue: 150_000, ownershipSharePct: 100, loans: [{ accountId: 2, name: 'Mortgage', lenderName: 'Bank', outstandingBalance: 150_000, ownershipSharePct: 100, endDate: '2040-07-01' }] } as unknown as ComponentProps<typeof PropertyFinancingCard>['line']
    render(<MemoryRouter><LoanProgressCard summary={summary} /><PropertyFinancingCard line={line} /></MemoryRouter>)
    expect(screen.getByText('July 2036')).toBeInTheDocument()
    expect(screen.getByText('Jul 2040')).toBeInTheDocument()
  })
})
