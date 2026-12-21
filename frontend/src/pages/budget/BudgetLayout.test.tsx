import '@testing-library/jest-dom/vitest'
import { render, screen, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const uncategorized = vi.hoisted(() => ({ data: [] as Array<{ id: number }> }))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, params?: { count?: number }) => (params?.count === undefined ? key : `${key}:${params.count}`),
  }),
}))
vi.mock('@/features/budget/hooks', () => ({
  useUncategorized: () => ({ data: uncategorized.data }),
}))
vi.mock('@/components/shared/PageHeader', () => ({
  PageHeader: ({ title }: { title: string }) => <h1>{title}</h1>,
}))

const { BudgetLayout } = await import('./BudgetLayout')

function renderAt(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path="/budget" element={<BudgetLayout />}>
          <Route index element={<p>month</p>} />
          <Route path="spending/:categoryId" element={<p>category</p>} />
          <Route path="transactions" element={<p>operations</p>} />
        </Route>
      </Routes>
    </MemoryRouter>,
  )
}

describe('BudgetLayout', () => {
  beforeEach(() => {
    uncategorized.data = []
  })

  it('links the four tabs and marks the current one', () => {
    renderAt('/budget/transactions')

    const nav = screen.getByRole('navigation', { name: 'budget.title' })
    const links = within(nav).getAllByRole('link')
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '/budget',
      '/budget/transactions',
      '/budget/subscriptions',
      '/budget/envelopes',
    ])
    expect(within(nav).getByRole('link', { name: 'budget.tab.transactions' })).toHaveAttribute('aria-current', 'true')
    expect(within(nav).getByRole('link', { name: 'budget.tab.thisMonth' })).not.toHaveAttribute('aria-current')
  })

  it('keeps the month tab current on a category opened from its spending', () => {
    renderAt('/budget/spending/12')

    expect(screen.getByRole('link', { name: 'budget.tab.thisMonth' })).toHaveAttribute('aria-current', 'true')
  })

  it('says how many operations wait to be classified, on the operations tab only', () => {
    uncategorized.data = [{ id: 1 }, { id: 2 }, { id: 3 }]
    renderAt('/budget')

    const operations = screen.getByRole('link', { name: /^budget\.tab\.transactions/ })
    // The visible "3" is hidden from screen readers, which hear what it counts instead.
    // jsdom joins the inline spans without a space; a browser separates them.
    expect(operations).toHaveAccessibleName(/^budget\.tab\.transactions\s*budget\.transactions\.toReviewCount:3$/)
    expect(within(operations).getByText('3').closest('[aria-hidden="true"]')).not.toBeNull()
    expect(screen.getByRole('link', { name: 'budget.tab.thisMonth' })).not.toHaveTextContent('3')
  })

  it('shows no count when nothing waits', () => {
    renderAt('/budget')

    expect(screen.getByRole('link', { name: 'budget.tab.transactions' })).toBeInTheDocument()
  })
})
