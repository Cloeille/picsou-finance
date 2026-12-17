import '@testing-library/jest-dom/vitest'
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import type { Budget } from '@/types/api'

const mocks = vi.hoisted(() => ({
  budgets: [] as unknown[],
  create: { mutate: vi.fn(), mutateAsync: vi.fn(), isPending: false, error: null },
  update: { mutate: vi.fn(), isPending: false, error: null },
  remove: { mutateAsync: vi.fn(), isPending: false },
  toast: { success: vi.fn(), error: vi.fn() },
}))

// Each key shows what it was given, so a test reads which amounts and names reached the sentence.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts ? `${key}(${Object.values(opts).map(String).join('|')})` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (v: number) => `${v} EUR`, quantity: (v: string) => v, hidden: false }),
}))
vi.mock('sonner', () => ({ toast: mocks.toast }))
vi.mock('@/features/budget/hooks', () => ({
  useBudgets: () => ({ data: mocks.budgets, isLoading: false, isError: false, refetch: vi.fn() }),
  useBudgetSettings: () => ({ data: { cycleStartDay: 1 } }),
  useCategories: () => ({ data: [] }),
  useCreateBudget: () => mocks.create,
  useUpdateBudget: () => mocks.update,
  useDeleteBudget: () => mocks.remove,
}))

const { EnvelopesTab } = await import('./EnvelopesTab')

const envelope = (over: Partial<Budget>): Budget => ({
  id: 1, categoryId: 10, categoryName: 'Courses', categoryKind: 'EXPENSE', categoryColor: null, categoryIcon: null,
  monthlyLimit: 500, spent: 412.3, remaining: 87.7, percent: 82.46, overBudget: false, rollup: false,
  cycleStart: '2026-12-01', cycleEnd: '2026-12-31', ...over,
})

const COURSES = envelope({})
const LOISIRS = envelope({ id: 2, categoryId: 20, categoryName: 'Loisirs', monthlyLimit: 150, spent: 187.9, remaining: -37.9, percent: 125.27, overBudget: true })
const LOGEMENT = envelope({ id: 3, categoryId: 30, categoryName: 'Logement', monthlyLimit: 1100, spent: 1100, remaining: 0, percent: 100, rollup: true })

beforeAll(() => {
  // The day the hint counts from; only the date is faked, so the menus' timers still run.
  vi.useFakeTimers({ toFake: ['Date'], now: new Date(2026, 11, 16, 10) })
  // jsdom has no matchMedia, which Astryx asks to choose between a menu and a bottom sheet.
  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: (query: string) => ({
      matches: false, media: query, onchange: null,
      addEventListener: () => {}, removeEventListener: () => {},
      addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
    }),
  })
})
afterAll(() => {
  vi.useRealTimers()
})

beforeEach(() => {
  mocks.budgets = [COURSES, LOISIRS, LOGEMENT]
  mocks.create = { mutate: vi.fn(), mutateAsync: vi.fn().mockResolvedValue(undefined), isPending: false, error: null }
  mocks.update = { mutate: vi.fn(), isPending: false, error: null }
  mocks.remove = { mutateAsync: vi.fn().mockResolvedValue(undefined), isPending: false }
  mocks.toast.success.mockReset()
  mocks.toast.error.mockReset()
})

function renderTab() {
  return render(
    <MemoryRouter initialEntries={['/budget/envelopes']}>
      <EnvelopesTab />
    </MemoryRouter>,
  )
}

async function chooseAction(envelopeName: string, action: string) {
  const trigger = screen.getByRole('button', { name: `common.actionsFor(${envelopeName})` })
  fireEvent.pointerDown(trigger, { button: 0, ctrlKey: false })
  fireEvent.click(trigger)
  fireEvent.click(await screen.findByRole('menuitem', { name: action }))
}

describe('EnvelopesTab', () => {
  it('names the month at the top, with the days left and what was spent of the caps', () => {
    renderTab()
    expect(screen.getByRole('heading', { level: 2, name: 'Décembre 2026' })).toBeInTheDocument()
    expect(screen.getByText(/budget\.envelope\.daysLeft\(16\|31 déc.*2026\)/)).toBeInTheDocument()
    expect(screen.getByText(/budget\.envelope\.summary\(1700\.2 EUR\|1750 EUR\)/)).toBeInTheDocument()
  })

  it('lists the most used first, each row opening its category with what is left', () => {
    renderTab()
    const links = screen.getAllByRole('link')
    expect(links.map((l) => l.getAttribute('href'))).toEqual(['/budget/spending/20', '/budget/spending/30', '/budget/spending/10'])
    expect(within(links[2]).getByText('budget.envelope.left(87.7 EUR)')).toBeInTheDocument()
    expect(within(links[2]).getByText('budget.envelope.spentOfLimit(412.3 EUR|500 EUR)')).toBeInTheDocument()
  })

  it('says by how much an envelope is overspent, in red', () => {
    renderTab()
    const status = screen.getByText('budget.envelope.over(37.9 EUR)')
    expect(status).toHaveClass('text-destructive')
    expect(screen.getByText('budget.envelope.left(0 EUR)')).not.toHaveClass('text-destructive')
  })

  it('reads each row once: the bar beside the words is hidden from screen readers', () => {
    renderTab()
    const row = screen.getByRole('link', { name: /Loisirs/ })
    expect(within(row).getByRole('progressbar', { hidden: true }).closest('[aria-hidden="true"]')).not.toBeNull()
  })

  it('says when a parent envelope counts its sub-categories', () => {
    renderTab()
    const row = screen.getByRole('link', { name: /Logement/ })
    expect(within(row).getByText('budget.envelope.includesSubcategories')).toBeInTheDocument()
    // At the end of its line, not joined to what was spent.
    expect(row).not.toHaveTextContent('·')
    expect(within(screen.getByRole('link', { name: /Courses/ })).queryByText('budget.envelope.includesSubcategories')).toBeNull()
  })

  it('deletes at once and offers to undo, which creates the envelope again with its cap', async () => {
    renderTab()
    await chooseAction('Loisirs', 'common.delete')
    await waitFor(() => expect(mocks.remove.mutateAsync).toHaveBeenCalledWith(2))
    await waitFor(() => expect(mocks.toast.success).toHaveBeenCalled())
    const [message, options] = mocks.toast.success.mock.calls[0]
    expect(message).toBe('budget.envelope.deleted(Loisirs)')
    expect(options.action.label).toBe('common.undo')

    await act(async () => options.action.onClick())
    expect(mocks.create.mutateAsync).toHaveBeenCalledWith({ categoryId: 20, monthlyLimit: 150 })
  })

  it('says so when the deletion fails, and offers nothing to undo', async () => {
    mocks.remove.mutateAsync.mockRejectedValue(new Error('Server error'))
    renderTab()
    await chooseAction('Loisirs', 'common.delete')
    await waitFor(() => expect(mocks.toast.error).toHaveBeenCalled())
    expect(mocks.toast.success).not.toHaveBeenCalled()
  })

  it('edits the cap only, the category named in the title', async () => {
    renderTab()
    await chooseAction('Courses', 'common.edit')
    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText('budget.envelope.editTitle(Courses)')).toBeInTheDocument()
    expect(within(dialog).getByLabelText('budget.envelope.monthlyLimit')).toHaveValue('500')
    expect(within(dialog).queryByText('budget.envelope.category')).toBeNull()
  })

  it('names the month from the settings before the first envelope, and explains what one is', () => {
    mocks.budgets = []
    renderTab()
    expect(screen.getByRole('heading', { level: 2, name: 'Décembre 2026' })).toBeInTheDocument()
    expect(screen.getByText('budget.envelope.empty')).toBeInTheDocument()
    expect(screen.queryByText(/budget\.envelope\.summary/)).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'budget.envelope.add' }))
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })
})
