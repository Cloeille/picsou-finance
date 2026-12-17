import type { ReactNode } from 'react'
import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
import { BudgetPeriodProvider } from './BudgetPeriodContext'
import { BudgetTransactionsPage } from './BudgetTransactionsPage'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'en', language: 'en' } }),
}))

vi.mock('@/features/budget/hooks', () => ({
  useTransactions: () => ({ data: [], isPending: false, isError: false, refetch: vi.fn() }),
  useCategories: () => ({ data: [] }),
  useBudgetSettings: () => ({ data: { cycleStartDay: 1 }, isError: false }),
  useCategorizeMany: () => ({ mutateAsync: vi.fn() }),
  useMerchantLogoUrl: () => () => null,
}))

// The queue to classify has its own tests; here only which list the filter shows matters. The
// filter rides in the tab's own first line, so the stand-in shows what it is given.
vi.mock('./CategorizeTab', () => ({
  CategorizeTab: ({ leading }: { leading?: ReactNode }) => <div>{leading}operations to classify</div>,
}))

vi.mock('@/hooks/use-touch-device', () => ({ useIsTouchDevice: () => false }))

vi.mock('@/features/accounts/hooks', () => ({
  useAccounts: () => ({ data: [] }),
}))

// The filter test has no transaction to associate with a peer loan.
vi.mock('@/features/peer-loans/hooks', () => ({
  useOpenPeerLoans: () => ({ data: [] }),
  useCreatePeerLoanFromTransaction: () => ({ mutateAsync: vi.fn(), isPending: false }),
  useAssignPeerLoanRepayment: () => ({ mutateAsync: vi.fn(), isPending: false }),
}))

/** A filter's trigger: its hidden label also names the list it opens. */
function filter(name: string) {
  return screen.queryAllByLabelText(name).find((el) => el.getAttribute('aria-haspopup') === 'listbox') ?? null
}

describe('BudgetTransactionsPage filters', () => {
  it('names the account and category filters for assistive technology', () => {
    render(
      <MemoryRouter>
        <BudgetPeriodProvider>
          <BudgetTransactionsPage />
        </BudgetPeriodProvider>
      </MemoryRouter>,
    )

    expect(filter('transactions.account')).toBeInTheDocument()
    expect(filter('common.category')).toBeInTheDocument()
  })
})

function SearchProbe() {
  return <div data-testid="search">{useLocation().search}</div>
}

function renderAt(entry: string) {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <Routes>
        <Route
          path="/budget/transactions"
          element={<BudgetPeriodProvider><BudgetTransactionsPage /><SearchProbe /></BudgetPeriodProvider>}
        />
      </Routes>
    </MemoryRouter>,
  )
}

// "To categorize" was a tab of its own; it is now a filter of the operations, reached from the
// home page and the month's recap by ?show=toReview.
describe('BudgetTransactionsPage to-classify filter', () => {
  it('shows every operation by default', () => {
    renderAt('/budget/transactions')

    expect(screen.getByRole('radio', { name: 'budget.transactions.all' })).toBeChecked()
    expect(filter('transactions.account')).toBeInTheDocument()
    expect(screen.queryByText('operations to classify')).not.toBeInTheDocument()
  })

  it('opens on the operations to classify from ?show=toReview', () => {
    renderAt('/budget/transactions?show=toReview')

    expect(screen.getByRole('radio', { name: 'budget.transactions.toReview' })).toBeChecked()
    expect(screen.getByText('operations to classify')).toBeInTheDocument()
    expect(filter('transactions.account')).not.toBeInTheDocument()
  })

  it('keeps the choice in the address so Back and a reload return to it', () => {
    renderAt('/budget/transactions')

    fireEvent.click(screen.getByRole('radio', { name: 'budget.transactions.toReview' }))
    expect(screen.getByTestId('search')).toHaveTextContent('?show=toReview')
    expect(screen.getByText('operations to classify')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('radio', { name: 'budget.transactions.all' }))
    expect(screen.getByTestId('search')).toBeEmptyDOMElement()
  })
})
