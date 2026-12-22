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
// A date passed to a translation is printed after its key, so the test can read it.
vi.mock('react-i18next', () => ({ useTranslation: () => ({
  t: (k: string, o?: { date?: string }) => (o?.date ? `${k} ${o.date}` : k),
  i18n: { resolvedLanguage: 'en', language: 'en' },
}) }))

const { BalanceHistoryChart } = await import('./BalanceHistoryChart')
const { PropertyFinancingCard } = await import('@/components/property/PropertyFinancingCard')
const { loanFacts } = await import('@/pages/accounts/account-facts')

describe('chart and card date-only formatting across time zones', () => {
  beforeEach(() => {
    vi.stubEnv('TZ', 'America/New_York')
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-07-01T12:00:00Z'))
    tooltipPayload = []
  })
  afterEach(() => { vi.useRealTimers(); vi.unstubAllEnvs() })

  it('keeps BalanceHistoryChart ticks in July', () => {
    render(<BalanceHistoryChart data={[{ date: '2026-07-01', balance: 1000 }]} />)
    expect(screen.getByTestId('x-tick')).toHaveTextContent('Jul 1')
  })

  it("keeps a loan's end date and PropertyFinancingCard's in July", () => {
    const summary = { totalInstallments: 120, paidInstallments: 12, remainingInstallments: 108, endDate: '2036-07-01', monthlyPayment: 800, monthlyCapital: 600, monthlyInterest: 180, monthlyInsurance: 20, totalCost: 96_000, totalCapitalCost: 80_000, totalInterestCost: 14_000, totalInsuranceCost: 2_000, fileFees: 0, totalRepaid: 9_600, capitalRepaid: 7_200, interestRepaid: 2_160, insuranceRepaid: 240, remainingBalance: 72_800, capitalRepaidPct: 10 }
    const line = { propertyId: 1, propertyName: 'Home', grossValue: 300_000, outstandingDebt: 150_000, netValue: 150_000, ownershipSharePct: 100, loans: [{ accountId: 2, name: 'Mortgage', lenderName: 'Bank', outstandingBalance: 150_000, ownershipSharePct: 100, endDate: '2040-07-01' }] } as unknown as ComponentProps<typeof PropertyFinancingCard>['line']
    const t = ((k: string) => k) as unknown as Parameters<typeof loanFacts>[3]
    const money = { amount: String } as unknown as Parameters<typeof loanFacts>[4]
    expect(loanFacts(summary, null, 'en-US', t, money).facts.find((fact) => fact.id === 'end')?.value).toBe('July 2036')
    render(<MemoryRouter><PropertyFinancingCard line={line} /></MemoryRouter>)
    // The lender and the end date, one a line.
    expect(screen.getByText('Bank')).toBeInTheDocument()
    expect(screen.getByText('property.financing.until July 2040')).toBeInTheDocument()
  })
})
