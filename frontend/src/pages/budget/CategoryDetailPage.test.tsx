import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { BudgetPeriodProvider } from './BudgetPeriodContext'

const hooks = vi.hoisted(() => ({
  useCategoryDetail: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/features/budget/hooks', () => ({
  useBudgetSettings: () => ({ data: { cycleStartDay: 1 } }),
  useCategoryDetail: hooks.useCategoryDetail,
  useCategories: () => ({ data: [] }),
  useCategorizeMany: () => ({ mutateAsync: vi.fn(), isPending: false }),
  useMerchantLogoUrl: () => () => null,
}))

vi.mock('@/components/shared/TransactionsList', () => ({
  TransactionsList: () => <div data-testid="transactions-list" />,
}))

const { CategoryDetailPage } = await import('./CategoryDetailPage')

function renderPage(entry = '/budget/spending/12') {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={qc}>
      <MemoryRouter initialEntries={[entry]}>
        <BudgetPeriodProvider>
          <Routes>
            <Route path="/budget/spending/:categoryId" element={<CategoryDetailPage />} />
          </Routes>
        </BudgetPeriodProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('CategoryDetailPage back control', () => {
  beforeEach(() => {
    hooks.useCategoryDetail.mockReturnValue({
      data: {
        categoryId: 12,
        name: 'Groceries',
        color: '#0B6B4F',
        total: -240,
        count: 3,
        from: '2026-10-01',
        to: '2026-10-31',
        children: [],
        transactions: [],
      },
      isLoading: false,
      isError: false,
      refetch: vi.fn(),
    })
  })

  it('links back to the month tab (/budget) with common.back in the loaded state', () => {
    renderPage()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/budget',
    )
  })

  it('keeps the back link in the loading state', () => {
    hooks.useCategoryDetail.mockReturnValue({
      data: undefined,
      isLoading: true,
      isError: false,
      refetch: vi.fn(),
    })

    renderPage()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/budget',
    )
  })

  it('keeps the back link in the error state', () => {
    hooks.useCategoryDetail.mockReturnValue({
      data: undefined,
      isLoading: false,
      isError: true,
      refetch: vi.fn(),
    })

    renderPage()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/budget',
    )
    expect(screen.getByText('budget.detail.error')).toBeInTheDocument()
  })

  it.each(['not-a-number', '0', '-5'])('shows notFound with a back link on invalid category id %s', (badId) => {
    renderPage(`/budget/spending/${badId}`)

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/budget',
    )
    expect(screen.getByText('budget.detail.notFound')).toBeInTheDocument()
  })
})

describe('CategoryDetailPage amounts', () => {
  const detail = (overrides: Record<string, unknown>) => ({
    data: {
      categoryId: 12,
      name: 'Groceries',
      color: '#0B6B4F',
      total: -240,
      count: 3,
      from: '2026-10-01',
      to: '2026-10-31',
      children: [],
      transactions: [{ id: 1, amount: -100 }, { id: 2, amount: -90 }, { id: 3, amount: -50 }],
      ...overrides,
    },
    isLoading: false,
    isError: false,
    refetch: vi.fn(),
  })
  const text = () => document.body.textContent?.replace(/[\u202f\u00a0]/g, ' ') ?? ''

  it('shows the spending as a positive amount, as the list it is opened from does', () => {
    hooks.useCategoryDetail.mockReturnValue(detail({}))
    renderPage()

    expect(text()).toMatch(/240,00/)
    expect(text()).not.toMatch(/-\s?240/)
    expect(screen.getByText('budget.detail.spent')).toBeInTheDocument()
  })

  it('says refunds were deducted when the category took some money in', () => {
    hooks.useCategoryDetail.mockReturnValue(detail({
      total: -150,
      transactions: [{ id: 1, amount: -200 }, { id: 2, amount: -10 }, { id: 3, amount: 60 }],
    }))
    renderPage()

    expect(screen.getByText('budget.detail.spentNet')).toBeInTheDocument()
  })

  it('shows a category that took in more than it spent as received, signed', () => {
    hooks.useCategoryDetail.mockReturnValue(detail({ total: 50, count: 1, transactions: [{ id: 1, amount: 50 }] }))
    renderPage()

    expect(screen.getByText('budget.detail.received')).toBeInTheDocument()
    expect(text()).toMatch(/\+\s?50,00/)
  })

  it('gives the operations filed on the parent itself a row of their own, which leads nowhere', () => {
    hooks.useCategoryDetail.mockReturnValue(detail({
      children: [{ categoryId: 13, name: 'Fruit', color: '#000', icon: null, total: -100, count: 1 }],
    }))
    renderPage()

    expect(screen.getByRole('link', { name: /Fruit/ })).toHaveAttribute('href', '/budget/spending/13')
    const own = screen.getByText('budget.detail.own')
    expect(own.closest('a')).toBeNull()
  })

  it('says the period is empty instead of showing an empty list', () => {
    hooks.useCategoryDetail.mockReturnValue(detail({ total: 0, count: 0, transactions: [] }))
    renderPage()

    expect(screen.getByText('budget.detail.empty')).toBeInTheDocument()
    expect(screen.queryByTestId('transactions-list')).toBeNull()
  })
})
