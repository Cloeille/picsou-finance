import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import type { AllocationResponse } from '@/types/api'

const mocks = vi.hoisted(() => ({ useAllocation: vi.fn(), refetch: vi.fn() }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { amount?: string }) => (opts?.amount ? `${key}(${opts.amount})` : key),
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('@/hooks/use-money', () => ({ useMoney: () => ({ amount: (v: number) => `${v} EUR` }) }))
vi.mock('@/components/shared/CurrencyDisplay', () => ({
  CurrencyDisplay: ({ value }: { value: number }) => <span>{value} EUR</span>,
}))
vi.mock('@/features/budget/hooks', () => ({ useAllocation: mocks.useAllocation }))
// The cycle chosen in the navigator above the page.
vi.mock('./BudgetPeriodContext', () => ({ useBudgetPeriod: () => ({ anchor: '2025-11-20', setAnchor: vi.fn() }) }))

vi.stubGlobal(
  'ResizeObserver',
  class {
    observe() {}
    unobserve() {}
    disconnect() {}
  },
)

const { SavingsCard } = await import('./SavingsCard')

const ALLOCATION: AllocationResponse = {
  period: 'CYCLE',
  from: '2025-11-01',
  to: '2025-11-30',
  totalStock: 0,
  stock: [],
  totalContributions: 850,
  contributions: [
    { accountId: 11, accountName: 'LEP', assetClass: 'SAVINGS', color: null, amount: 150 },
    { accountId: 12, accountName: 'PEA', assetClass: 'INVESTMENT', color: null, amount: 400 },
    { accountId: 13, accountName: 'Livret A', assetClass: 'SAVINGS', color: null, amount: 300 },
  ],
}

const answer = (data: AllocationResponse | undefined, extra: Record<string, unknown> = {}) =>
  mocks.useAllocation.mockReturnValue({ data, isLoading: false, isError: false, refetch: mocks.refetch, ...extra })

const renderCard = () =>
  render(
    <MemoryRouter>
      <SavingsCard />
    </MemoryRouter>,
  )

beforeEach(() => {
  mocks.useAllocation.mockReset()
  answer(ALLOCATION)
})

describe('SavingsCard', () => {
  it('lists what went into each account, the largest first, each opening its account', () => {
    renderCard()
    const links = screen.getAllByRole('link')
    expect(links.map((l) => l.textContent)).toEqual(['PEA400 EUR', 'Livret A300 EUR', 'LEP150 EUR'])
    expect(links[0]).toHaveAttribute('href', '/accounts/12')
    expect(mocks.useAllocation).toHaveBeenLastCalledWith('CYCLE', '2025-11-20')
  })

  it('gives no total for the cycle, which the amount set aside above already says, net', () => {
    renderCard()
    expect(screen.queryByText(/budget\.savings\.totalYtd/)).toBeNull()
    // Nor a sentence restating the title over the rows.
    expect(screen.queryByText(/budget\.savings\.hint/)).toBeNull()
  })

  it('totals the year to date, up to the cycle chosen above', () => {
    renderCard()
    fireEvent.click(screen.getByRole('radio', { name: 'budget.period.ytd' }))
    expect(mocks.useAllocation).toHaveBeenLastCalledWith('YTD', '2025-11-20')
    expect(screen.getByText('budget.savings.totalYtd(850 EUR)')).toBeInTheDocument()
  })

  it('says so when nothing went into savings', () => {
    answer({ ...ALLOCATION, totalContributions: 0, contributions: [] })
    renderCard()
    expect(screen.getByText('budget.savings.empty')).toBeInTheDocument()
    expect(screen.queryByRole('link')).toBeNull()
  })

  it('offers to try again when the payments could not be read', () => {
    answer(undefined, { isError: true })
    renderCard()
    expect(screen.getByText('budget.savings.error')).toBeInTheDocument()
  })
})
