import '@testing-library/jest-dom/vitest'
import { render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Budget, CashflowFlowResponse, RecurringOccurrence, UpcomingDividend } from '@/types/api'
import { NEGATIVE_AMOUNT_CLASS, POSITIVE_AMOUNT_CLASS } from '@/lib/money'
import { formatLocalDate } from '@/lib/utils'

const TODAY = '2026-12-16'
const END = '2026-12-31'

const state = vi.hoisted(() => ({
  flow: undefined as CashflowFlowResponse | undefined,
  flowError: false,
  calendar: [] as RecurringOccurrence[],
  budgets: [] as Budget[],
  dividends: [] as UpcomingDividend[],
  uncategorized: [] as Array<{ id: number }>,
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('./PeriodNavigator', () => ({ PeriodNavigator: () => null }))
vi.mock('./BudgetPeriodContext', () => ({
  useBudgetPeriod: () => ({ anchor: undefined, setAnchor: vi.fn() }),
}))
vi.mock('@/components/shared/CurrencyDisplay', async () => {
  const money = await import('@/lib/money')
  return {
    CurrencyDisplay: ({ value, showSign, colorBySign }: { value: number; showSign?: boolean; colorBySign?: boolean | 'inflow' }) => (
      <span
        className={
          colorBySign
            ? money.signedAmountClass(value, colorBySign === 'inflow' ? { negative: 'neutral' } : undefined)
            : undefined
        }
      >
        {showSign && value > 0 ? `+${value}` : String(value)}
      </span>
    ),
  }
})
vi.mock('@/features/budget/hooks', () => ({
  useCashflowFlow: () => ({
    data: state.flow,
    isLoading: !state.flow && !state.flowError,
    isError: state.flowError,
    refetch: vi.fn(),
  }),
  useRecurringCalendar: () => ({ data: state.calendar, isLoading: false, isError: false, refetch: vi.fn() }),
  useBudgets: () => ({ data: state.budgets, isLoading: false, isError: false, refetch: vi.fn() }),
  useUncategorized: () => ({ data: state.uncategorized }),
}))
vi.mock('@/features/dividends/hooks', () => ({
  useUpcomingDividends: () => ({ data: state.dividends, isLoading: false, isError: false }),
}))

const { OverviewTab } = await import('./OverviewTab')

function flow(overrides: Partial<CashflowFlowResponse> = {}): CashflowFlowResponse {
  return {
    period: 'CYCLE', from: '2026-12-01', to: END, income: 3200, expense: 2176, net: 1024,
    saved: 900, withdrawn: 50, transferredOut: 0, transferredIn: 0, nodes: [], links: [],
    ...overrides,
  }
}

function due(dueDate: string, expectedAmount: number, label: string): RecurringOccurrence {
  return {
    seriesId: expectedAmount, label, counterparty: null, expectedAmount, dueDate,
    categoryId: null, categoryName: null, categoryColor: null, categoryIcon: null,
  }
}

function envelope(name: string, percent: number, remaining: number): Budget {
  return {
    id: percent, categoryId: percent, categoryName: name, categoryKind: 'EXPENSE', categoryColor: null,
    categoryIcon: null, monthlyLimit: 100, spent: 100 - remaining, remaining, percent,
    overBudget: remaining < 0, rollup: false, cycleStart: '2026-12-01', cycleEnd: END,
  }
}

function dividend(name: string, amountEur: number, paymentDate: string, countsInBudget = true): UpcomingDividend {
  return {
    id: name, source: 'HOLDING', accountId: 3, accountName: 'Compte-titres', ticker: 'X', name,
    expectedDate: paymentDate, exDate: paymentDate, paymentDate, paymentDateEstimated: false,
    cadence: 'QUARTERLY', basis: 'HISTORY_CADENCE', quantity: 1, amountPerShare: amountEur,
    amountPerShareEur: amountEur, amountEur, currency: 'EUR', reinvested: false,
    accountType: 'COMPTE_TITRES', countsInBudget,
  } as UpcomingDividend
}

const fact = (id: string) => document.querySelector(`[data-fact="${id}"]`)

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date(`${TODAY}T12:00:00`))
  state.flow = flow()
  state.flowError = false
  state.calendar = []
  state.budgets = []
  state.dividends = []
  state.uncategorized = []
})

afterEach(() => {
  vi.useRealTimers()
})

describe('OverviewTab amount left', () => {
  it('adds up income, spending, savings and the dues of the cycle', () => {
    state.calendar = [due('2026-12-20', -50, 'Loyer'), due('2026-12-18', 2000, 'Salaire')]
    render(<OverviewTab />)

    expect(screen.getByText('budget.outlook.title')).toBeInTheDocument()
    expect(fact('income')).toHaveTextContent('+3200')
    expect(fact('expense')).toHaveTextContent('-2176')
    expect(fact('saved')).toHaveTextContent('-850')
    expect(fact('upcoming')).toHaveTextContent('+1950')
    // Each part is a label and its amount: the dues themselves are listed in their own card.
    expect(fact('upcoming')).toHaveTextContent(/^budget\.outlook\.upcoming\+1950/)
    // Nothing went to accounts Picsou does not see: no line says so.
    expect(fact('sentOut')).toBeNull()
    // 3200 − 2176 − 850 + 1950.
    expect(screen.getByText(/2\s?124/)).toBeInTheDocument()
    expect(screen.getByText(`budget.outlook.atDate ${formatLocalDate(END)}`)).toBeInTheDocument()
  })

  it('keeps money out in ink and only money in green', () => {
    render(<OverviewTab />)
    expect(within(fact('income') as HTMLElement).getByText('+3200')).toHaveClass(POSITIVE_AMOUNT_CLASS)
    expect(within(fact('expense') as HTMLElement).getByText('-2176')).not.toHaveClass(NEGATIVE_AMOUNT_CLASS)
  })

  it('turns red and says what will be missing when the cycle ends short', () => {
    state.flow = flow({ income: 1000, expense: 1250, net: -250, saved: 0, withdrawn: 0 })
    render(<OverviewTab />)
    expect(screen.getByText(`budget.outlook.atDate ${formatLocalDate(END)}`)).toBeInTheDocument()
    expect(screen.getByText(/^-250/)).toHaveClass(NEGATIVE_AMOUNT_CLASS)
  })

  it('names money sent to other accounts', () => {
    state.flow = flow({ transferredOut: 120 })
    render(<OverviewTab />)
    expect(fact('sentOut')).toHaveTextContent('budget.outlook.sentOut')
    expect(fact('sentOut')).toHaveTextContent('-120')
  })

  it('shows what a past cycle left, without dues, envelopes or the dues card', () => {
    state.flow = flow({ from: '2026-11-01', to: '2026-11-30' })
    state.calendar = [due('2026-12-20', -50, 'Loyer')]
    state.budgets = [envelope('Loisirs', 50, 50)]
    render(<OverviewTab />)

    expect(screen.getByText('budget.outlook.titlePast')).toBeInTheDocument()
    expect(screen.getByText(`budget.outlook.cycleEnd ${formatLocalDate('2026-11-30')}`)).toBeInTheDocument()
    expect(fact('upcoming')).toBeNull()
    expect(screen.queryByText('budget.overview.dues')).not.toBeInTheDocument()
    expect(screen.queryByText('Loisirs')).not.toBeInTheDocument()
    expect(screen.getByText('budget.overview.pastPeriodNote')).toBeInTheDocument()
  })

  it('offers a retry when the cycle cannot load', () => {
    state.flow = undefined
    state.flowError = true
    render(<OverviewTab />)
    expect(screen.getByText('budget.overview.error')).toBeInTheDocument()
  })

  it('no longer carries the savings stock or a dividend card', () => {
    state.dividends = [dividend('Danone', 34, '2026-12-20')]
    render(<OverviewTab />)
    expect(screen.queryByText('budget.overview.investable')).not.toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'budget.overview.capitalIncome' })).not.toBeInTheDocument()
  })
})

describe('OverviewTab dues', () => {
  it('lists the dues of the cycle by date and leaves the next cycle out', () => {
    state.calendar = [
      due('2026-12-20', -50, 'Loyer'),
      due('2026-12-18', 2000, 'Salaire'),
      due('2027-01-05', -15, 'Cycle suivant'),
    ]
    render(<OverviewTab />)
    // The dues are the page's only list while nothing waits to be classified.
    const items = screen.getAllByRole('listitem').map((li) => li.textContent)
    expect(items[0]).toContain('Salaire')
    expect(items[1]).toContain('Loyer')
    expect(screen.queryByText('Cycle suivant')).not.toBeInTheDocument()
  })

  it('says when no due is known before the cycle ends', () => {
    render(<OverviewTab />)
    expect(screen.getByText(`budget.overview.noDues ${formatLocalDate(END)}`)).toBeInTheDocument()
  })

  // Gross estimates, often paid into a brokerage account: named apart, and not in the amount left.
  it('adds the dividends expected in the cycle as one line, outside the amount left', () => {
    state.flow = flow({ saved: 0, withdrawn: 0 })
    state.dividends = [
      dividend('Danone', 34, '2026-12-20'),
      dividend('Airbus', 18, '2026-12-21', false),
      dividend('Sanofi', 6, '2027-01-20'),
    ]
    render(<OverviewTab />)
    expect(fact('dividends')?.querySelector('dt')).toHaveTextContent(/^budget\.overview\.dividendsLabel/)
    expect(fact('dividends')?.querySelector('dd')).toHaveTextContent(/^34[,.]00\s\S+$/)
    expect(screen.queryByText('Danone')).not.toBeInTheDocument()
    expect(fact('upcoming')).toHaveTextContent('0')
  })
})

describe('OverviewTab envelopes', () => {
  it('shows the most used envelopes first, with what is left or how much is overspent', () => {
    state.budgets = [envelope('Courses', 50, 50), envelope('Loisirs', 125, -25), envelope('Logement', 100, 0)]
    render(<OverviewTab />)

    const text = document.body.textContent ?? ''
    expect(text.indexOf('Loisirs')).toBeLessThan(text.indexOf('Logement'))
    expect(text.indexOf('Logement')).toBeLessThan(text.indexOf('Courses'))
    // Past the limit, the bar is full rather than drawn beyond its track.
    expect(screen.getByRole('progressbar', { name: 'Loisirs' })).toHaveAttribute('aria-valuenow', '100')
    expect(screen.getByText(/^budget\.envelope\.over 25/)).toBeInTheDocument()
    expect(screen.getByText(/^budget\.envelope\.left 50/)).toBeInTheDocument()
  })

  it('says when there is no envelope yet', () => {
    render(<OverviewTab />)
    expect(screen.getByText('budget.overview.noEnvelopes')).toBeInTheDocument()
  })
})

describe('OverviewTab operations to classify', () => {
  it('links to the operations still to classify while some wait', () => {
    state.uncategorized = [{ id: 1 }, { id: 2 }]
    render(<OverviewTab />)
    expect(screen.getByRole('link', { name: /budget\.overview\.toCategorize 2/ })).toHaveAttribute(
      'href',
      '/budget/transactions?show=toReview',
    )
  })

  it('says nothing when none wait', () => {
    render(<OverviewTab />)
    expect(screen.queryByText(/budget\.overview\.toCategorize/)).not.toBeInTheDocument()
  })
})
