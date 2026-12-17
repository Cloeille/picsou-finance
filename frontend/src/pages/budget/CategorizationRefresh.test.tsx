import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { expect, it, vi } from 'vitest'
import { budgetApi } from '@/features/budget/api'
import type { SpendingDetailResponse, Transaction } from '@/types/api'
import { BudgetPeriodProvider } from './BudgetPeriodContext'
import { BudgetTransactionsPage } from './BudgetTransactionsPage'
import { CategoryDetailPage } from './CategoryDetailPage'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: 'en' } }),
}))
vi.mock('@/features/accounts/hooks', () => ({ useAccounts: () => ({ data: [] }) }))
vi.mock('@/hooks/use-touch-device', () => ({ useIsTouchDevice: () => false }))
vi.mock('@/features/peer-loans/hooks', () => ({
  useOpenPeerLoans: () => ({ data: [] }),
  useCreatePeerLoanFromTransaction: () => ({}),
  useAssignPeerLoanRepayment: () => ({}),
}))
vi.mock('@/features/budget/api', () => ({
  budgetApi: {
    searchTransactions: vi.fn(),
    getCategoryDetail: vi.fn(),
    listCategories: async () => [{
      id: 2, name: 'Groceries', kind: 'EXPENSE', color: null, icon: null,
      isDefault: true, archived: false, sortOrder: 1, parentId: null,
    }],
    getSettings: async () => ({ cycleStartDay: 1 }),
    categorize: vi.fn().mockResolvedValue(undefined),
  },
}))

// Keep the real query client. Counting invalidations alone misses a page that calls refetch too.
it.each(['/budget/transactions', '/budget/spending/1'])('refreshes %s once after assigning a category', async (path) => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const tx: Transaction = {
    id: 7, date: '2025-03-04', description: 'Market', amount: -12, nativeCurrency: 'EUR',
    type: null, category: null, isManual: false, budgetNeutral: false,
    ticker: null, name: null, quantity: null, pricePerUnit: null, fees: null,
  }
  const detail: SpendingDetailResponse = {
    categoryId: 1, name: 'Other', slug: null, color: null, icon: null, period: 'CYCLE',
    count: 1, total: -12, from: '2025-03-01', to: '2025-03-31', children: [], transactions: [tx],
  }
  const search = vi.mocked(budgetApi.searchTransactions).mockReset()
  const category = vi.mocked(budgetApi.getCategoryDetail).mockReset()
  vi.mocked(budgetApi.categorize).mockClear()
  search.mockResolvedValueOnce([tx]).mockResolvedValue([{ ...tx, category: 'Groceries', categoryId: 2 }])
  category.mockResolvedValueOnce(detail).mockResolvedValue({ ...detail, count: 0, total: 0, transactions: [] })

  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[path]}>
        <BudgetPeriodProvider>
          <Routes>
            <Route path="/budget/transactions" element={<BudgetTransactionsPage />} />
            <Route path="/budget/spending/:categoryId" element={<CategoryDetailPage />} />
          </Routes>
        </BudgetPeriodProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )

  fireEvent.click(await screen.findByText('Market'))
  // The details file the operation as soon as a category is chosen: nothing to confirm.
  const sheet = within(await screen.findByRole('dialog', { name: 'Market' }))
  const picker = await sheet.findByRole('button', { name: /budget\.operations\.categoryOf/ })
  fireEvent.click(picker)
  // Read again once open: the picker's trigger names its list only then.
  const listbox = await waitFor(() => {
    const trigger = sheet.getByRole('button', { name: /budget\.operations\.categoryOf/ })
    const list = document.getElementById(trigger.getAttribute('aria-controls') ?? '')
    expect(list).not.toBeNull()
    return list as HTMLElement
  })
  await act(async () => {
    fireEvent.click(await within(listbox).findByRole('option', { name: 'Groceries' }))
  })
  if (path === '/budget/transactions') {
    await screen.findByRole('button', { name: /Groceries/ })
    expect(search).toHaveBeenCalledTimes(2)
  } else {
    await screen.findByText('budget.detail.empty')
    expect(category).toHaveBeenCalledTimes(2)
  }
  expect(budgetApi.categorize).toHaveBeenCalledExactlyOnceWith(7, { categoryId: 2, createRule: false })
})
