import '@testing-library/jest-dom/vitest'
import { describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import type { Budget } from '@/types/api'

const deleteMutateAsync = vi.fn()
const budgetsData: Budget[] = [
  {
    id: 1,
    categoryId: 10,
    categoryName: 'Abonnements',
    categoryKind: 'EXPENSE',
    categoryColor: '#6366f1',
    categoryIcon: null,
    monthlyLimit: 100,
    spent: 120,
    remaining: -20,
    percent: 120,
    overBudget: true,
    rollup: false,
    cycleStart: '2026-11-01',
    cycleEnd: '2026-11-30',
  },
]

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts && 'name' in opts ? `${key}:${String(opts.name)}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (v: number) => `${v} EUR` }),
}))

vi.mock('@/components/shared/CurrencyDisplay', () => ({
  CurrencyDisplay: ({ value }: { value: number }) => <span>{value} EUR</span>,
}))

vi.mock('@/features/budget/hooks', () => ({
  useBudgets: () => ({ data: budgetsData, isLoading: false, isError: false, refetch: vi.fn() }),
  useCategories: () => ({
    data: [{ id: 10, name: 'Abonnements', kind: 'EXPENSE', archived: false }],
  }),
  useCreateBudget: () => ({ mutate: vi.fn(), isPending: false }),
  useUpdateBudget: () => ({ mutate: vi.fn(), isPending: false }),
  useDeleteBudget: () => ({ mutateAsync: deleteMutateAsync, isPending: false }),
}))

const { EnvelopesTab } = await import('./EnvelopesTab')

function renderTab() {
  return render(
    <MemoryRouter initialEntries={['/budget/envelopes']}>
      <EnvelopesTab />
    </MemoryRouter>,
  )
}

function openActionsMenu() {
  fireEvent.pointerDown(
    screen.getByRole('button', { name: 'common.actionsFor:Abonnements' }),
    { button: 0, ctrlKey: false },
  )
}

describe('EnvelopesTab', () => {
  it('links each envelope card to category spending and exposes Edit / Delete in its actions menu', async () => {
    deleteMutateAsync.mockReset().mockResolvedValue(undefined)
    renderTab()

    // Clicking the card navigates to the category spending detail page.
    expect(screen.getByRole('link', { name: 'Abonnements' })).toHaveAttribute(
      'href',
      '/budget/spending/10',
    )

    // Edit dialog opens from the actions menu and no longer hides Delete in its footer.
    openActionsMenu()
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.edit' }))
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'common.delete' })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))

    // Delete opens the confirmation dialog and confirms via mutateAsync.
    openActionsMenu()
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.delete' }))
    expect(screen.getByText('budget.envelope.deleteTitle')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(deleteMutateAsync).toHaveBeenCalledWith(1))
  })

  it('blocks non-finite or zero envelope limits from submitting', () => {
    renderTab()
    openActionsMenu()
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.edit' }))

    const input = screen.getByLabelText('budget.envelope.monthlyLimit')
    const save = screen.getByRole('button', { name: 'common.save' })

    fireEvent.change(input, { target: { value: '.' } })
    expect(save).toBeDisabled()

    fireEvent.change(input, { target: { value: '0' } })
    expect(save).toBeDisabled()

    fireEvent.change(input, { target: { value: '250,5' } })
    expect(save).toBeEnabled()
  })
})
