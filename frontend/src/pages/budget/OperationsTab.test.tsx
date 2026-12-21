import '@testing-library/jest-dom/vitest'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { chooseSelectorOption } from '@/test/astryx-selector'
import type { Category, Transaction } from '@/types/api'
import { BudgetPeriodProvider } from './BudgetPeriodContext'
import { OperationsTab } from './OperationsTab'

// A fixed day: the cycle and the year are cut around it.
const NOW = new Date('2026-06-15T10:00:00')

const state = vi.hoisted(() => ({
  rows: [] as Transaction[],
  settings: { data: { cycleStartDay: 1 } as { cycleStartDay: number } | undefined, isError: false },
  mutateAsync: vi.fn<(items: { id: number; categoryId: number | null }[]) => Promise<void>>(async () => {}),
  useTransactions: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    // A count shows in the text, so a test can read how many rows a line speaks of.
    t: (key: string, options?: { count?: number }) => (options?.count != null ? `${key}:${options.count}` : key),
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const categories: Category[] = [
  { id: 1, name: 'Salary', kind: 'INCOME', parentId: null, sortOrder: 0, archived: false },
  { id: 4, name: 'Food', kind: 'EXPENSE', parentId: null, sortOrder: 0, archived: false },
  { id: 7, name: 'Leisure', kind: 'EXPENSE', parentId: null, sortOrder: 1, archived: false },
] as Category[]

vi.mock('@/features/budget/hooks', () => ({
  useTransactions: (params: unknown) => {
    state.useTransactions(params)
    return { data: state.rows, isPending: false, isError: false, refetch: vi.fn() }
  },
  useCategories: () => ({ data: categories }),
  useBudgetSettings: () => state.settings,
  useCategorizeMany: () => ({ mutateAsync: state.mutateAsync }),
  useMerchantLogoUrl: () => () => null,
}))

vi.mock('@/features/accounts/hooks', () => ({ useAccounts: () => ({ data: [] }) }))

vi.mock('@/features/peer-loans/hooks', () => ({
  useOpenPeerLoans: () => ({ data: [] }),
  useCreatePeerLoanFromTransaction: () => ({ mutateAsync: vi.fn(), isPending: false }),
  useAssignPeerLoanRepayment: () => ({ mutateAsync: vi.fn(), isPending: false }),
}))


const toast = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn() }))
vi.mock('sonner', () => ({ toast }))

function row(over: Partial<Transaction>): Transaction {
  return {
    id: 1,
    accountId: 1,
    accountName: 'Main account',
    date: '2026-06-10',
    amount: -10,
    nativeCurrency: 'EUR',
    description: 'CARD PAYMENT',
    merchantLabel: null,
    category: null,
    categoryId: null,
    ...over,
  } as Transaction
}

const ROWS = [
  row({ id: 1, merchantLabel: 'Carrefour', amount: -40, category: 'Food', categoryId: 4 }),
  row({ id: 2, merchantLabel: 'Netflix', amount: -15 }),
  row({ id: 3, merchantLabel: 'Employer', amount: 2000, category: 'Salary', categoryId: 1 }),
]

function renderTab() {
  return render(
    <MemoryRouter>
      <BudgetPeriodProvider>
        <OperationsTab />
      </BudgetPeriodProvider>
    </MemoryRouter>,
  )
}

function lastRange() {
  const calls = state.useTransactions.mock.calls
  const { from, to } = calls[calls.length - 1][0] as { from: string; to: string }
  return { from, to }
}

/** The listbox a Selector trigger controls. */
function listboxOf(trigger: HTMLElement) {
  return document.getElementById(trigger.getAttribute('aria-controls') ?? '') as HTMLElement
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(NOW)
  sessionStorage.clear()
  state.rows = ROWS
  state.settings = { data: { cycleStartDay: 1 }, isError: false }
  state.mutateAsync.mockClear()
  state.useTransactions.mockClear()
  toast.success.mockClear()
})

afterEach(() => {
  vi.useRealTimers()
})

describe('OperationsTab period', () => {
  it('shows the pay cycle of the day, cut on the member start day', () => {
    state.settings = { data: { cycleStartDay: 25 }, isError: false }
    renderTab()
    expect(lastRange()).toEqual({ from: '2026-05-25', to: '2026-06-24' })
  })

  it('asks for nothing until the start day is known', () => {
    state.settings = { data: undefined, isError: false }
    renderTab()
    expect(lastRange()).toEqual({ from: '', to: '' })
    expect(screen.queryByRole('table')).not.toBeInTheDocument()
  })

  it('falls back to the calendar month when the settings cannot be read', () => {
    state.settings = { data: undefined, isError: true }
    renderTab()
    expect(lastRange()).toEqual({ from: '2026-06-01', to: '2026-06-30' })
  })

  it('shows the whole year on Year', () => {
    renderTab()
    fireEvent.click(screen.getByRole('radio', { name: 'budget.period.ytd' }))
    expect(lastRange()).toEqual({ from: '2026-01-01', to: '2026-12-31' })
  })

  it('starts chosen dates from the range on screen', () => {
    renderTab()
    fireEvent.click(screen.getByRole('radio', { name: 'budget.period.dates' }))
    expect(lastRange()).toEqual({ from: '2026-06-01', to: '2026-06-30' })
    // One field holds both bounds; its calendar opens from it.
    expect(screen.getByRole('button', { name: /^budget\.operations\.dates/ })).toBeInTheDocument()
  })
})

describe('OperationsTab totals and search', () => {
  it('counts the rows above them and adds money in and out under them', () => {
    renderTab()
    const count = screen.getByText('budget.operations.count:3')
    // The count stands alone: beside it, the two sums made one long line of figures.
    expect(count.parentElement).not.toHaveTextContent('budget.cashflow')
    const totals = screen.getByRole('group', { name: 'budget.operations.totals' })
    expect(within(totals).getByText('budget.cashflow.income')).toBeInTheDocument()
    expect(within(totals).getByText('budget.cashflow.expense')).toBeInTheDocument()
    // After the rows, as on a statement.
    expect(screen.getAllByRole('row').at(-1)!.compareDocumentPosition(totals) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(screen.getAllByRole('row')).toHaveLength(ROWS.length + 1)
  })

  it('keeps each currency apart', () => {
    state.rows = [...ROWS, row({ id: 9, amount: -12, nativeCurrency: 'USD' })]
    renderTab()
    expect(screen.getAllByText('budget.cashflow.income')).toHaveLength(2)
    expect(screen.getAllByText('budget.cashflow.expense')).toHaveLength(2)
  })

  it('narrows the rows and the count to what is searched', async () => {
    renderTab()
    fireEvent.change(screen.getByRole('searchbox', { name: 'common.search' }), { target: { value: 'carre' } })
    expect(await screen.findByText('budget.operations.count:1')).toBeInTheDocument()
    expect(screen.getAllByRole('row')).toHaveLength(2)
  })
})

describe('OperationsTab categories', () => {
  it('shows the Budget category the server sends, not the bank text kept from the import', () => {
    // As the API sends a row: `category` is the bank's text, the Budget's is `categoryName`.
    state.rows = [
      row({ id: 1, merchantLabel: 'Carrefour', category: null, categoryId: 4, categoryName: 'Food' }),
      row({ id: 2, merchantLabel: 'Netflix', category: 'LOISIRS', categoryId: null }),
      // No `categoryId`, as the API sends an uncategorized row, and bank text equal to a category name.
      row({ id: 3, merchantLabel: 'Picard', category: 'Food', categoryId: undefined }),
    ]
    renderTab()
    const carrefour = screen.getAllByRole('row').find((tr) => tr.textContent?.includes('Carrefour')) as HTMLElement
    const netflix = screen.getAllByRole('row').find((tr) => tr.textContent?.includes('Netflix')) as HTMLElement
    expect(carrefour).toHaveTextContent('Food')
    expect(carrefour).not.toHaveTextContent('budget.transactions.toReview')
    expect(netflix).toHaveTextContent('budget.transactions.toReview')
    expect(netflix).not.toHaveTextContent('LOISIRS')
    const picard = screen.getAllByRole('row').find((tr) => tr.textContent?.includes('Picard')) as HTMLElement
    expect(picard).toHaveTextContent('budget.transactions.toReview')
  })

  it('files a row from its own cell and puts it back with Undo', async () => {
    renderTab()
    const netflix = screen.getAllByRole('row').find((tr) => tr.textContent?.includes('Netflix')) as HTMLElement
    fireEvent.click(within(netflix).getByRole('button', { name: /budget\.operations\.categoryOf/ }))

    // The light button made way for the Selector, open.
    const trigger = within(netflix).getByRole('button', { name: /budget\.operations\.categoryOf/ })
    await act(async () => {
      fireEvent.click(within(listboxOf(trigger)).getByRole('option', { name: 'Leisure' }))
    })

    expect(state.mutateAsync).toHaveBeenCalledWith([{ id: 2, categoryId: 7 }])
    const [message, options] = toast.success.mock.calls[0]
    expect(message).toBe('budget.operations.filed')
    await act(async () => options.action.onClick())
    // Netflix had no category: Undo sends it back to the operations to classify.
    expect(state.mutateAsync).toHaveBeenLastCalledWith([{ id: 2, categoryId: null }])
  })

  it('files the ticked rows at once and puts each back where it was', async () => {
    renderTab()
    const rows = screen.getAllByRole('row')
    const tick = (name: string) => fireEvent.click(
      within(rows.find((tr) => tr.textContent?.includes(name)) as HTMLElement).getByRole('checkbox'),
    )
    tick('Carrefour')
    tick('Netflix')

    const toolbar = screen.getByRole('group', { name: 'budget.operations.bulkActions' })
    expect(within(toolbar).getByText('budget.operations.selected:2')).toBeInTheDocument()
    // The total of the ticked rows replaces the totals of the whole list.
    expect(within(toolbar).getByText('budget.operations.total')).toBeInTheDocument()

    const fileAs = within(toolbar).getByRole('button', { name: /budget\.operations\.fileAs/ })
    fireEvent.click(fileAs)
    await act(async () => {
      fireEvent.click(within(listboxOf(fileAs)).getByRole('option', { name: 'Leisure' }))
    })

    expect(state.mutateAsync).toHaveBeenCalledWith([
      { id: 1, categoryId: 7 },
      { id: 2, categoryId: 7 },
    ])
    expect(toast.success.mock.calls[0][0]).toBe('budget.operations.filedMany:2')
    await act(async () => toast.success.mock.calls[0][1].action.onClick())
    expect(state.mutateAsync).toHaveBeenLastCalledWith([
      { id: 1, categoryId: 4 },
      { id: 2, categoryId: null },
    ])
  })

  it('gives the line above the rows back to the totals once the ticks are cleared', () => {
    renderTab()
    const carrefour = screen.getAllByRole('row').find((tr) => tr.textContent?.includes('Carrefour')) as HTMLElement
    fireEvent.click(within(carrefour).getByRole('checkbox'))
    // The selection takes the totals' place rather than adding a band above them.
    expect(screen.queryByText(/^budget\.operations\.count/)).not.toBeInTheDocument()

    const bulk = screen.getByRole('group', { name: 'budget.operations.bulkActions' })
    fireEvent.click(within(bulk).getByRole('button', { name: 'budget.operations.clearSelection' }))
    expect(screen.queryByRole('group', { name: 'budget.operations.bulkActions' })).not.toBeInTheDocument()
    expect(screen.getByText(/^budget\.operations\.count/)).toBeInTheDocument()
  })

  it('files a row whose bank text reads like the category chosen, and Undo sends it back to classify', async () => {
    state.rows = [row({ id: 3, merchantLabel: 'Picard', category: 'Food', categoryId: undefined })]
    renderTab()
    const picard = screen.getAllByRole('row').find((tr) => tr.textContent?.includes('Picard')) as HTMLElement
    fireEvent.click(within(picard).getByRole('button', { name: /budget\.operations\.categoryOf/ }))
    const trigger = within(picard).getByRole('button', { name: /budget\.operations\.categoryOf/ })
    await act(async () => {
      fireEvent.click(within(listboxOf(trigger)).getByRole('option', { name: 'Food' }))
    })

    expect(state.mutateAsync).toHaveBeenCalledWith([{ id: 3, categoryId: 4 }])
    const [, options] = toast.success.mock.calls[0]
    await act(async () => options.action.onClick())
    expect(state.mutateAsync).toHaveBeenLastCalledWith([{ id: 3, categoryId: null }])
  })

  it('leaves a row alone when it already has the category chosen', async () => {
    renderTab()
    const carrefour = screen.getAllByRole('row').find((tr) => tr.textContent?.includes('Carrefour')) as HTMLElement
    fireEvent.click(within(carrefour).getByRole('button', { name: /budget\.operations\.categoryOf/ }))
    const trigger = within(carrefour).getByRole('button', { name: /budget\.operations\.categoryOf/ })
    await act(async () => {
      fireEvent.click(within(listboxOf(trigger)).getByRole('option', { name: 'Food' }))
    })
    expect(state.mutateAsync).not.toHaveBeenCalled()
    expect(toast.success).not.toHaveBeenCalled()
  })
})

describe('OperationsTab filters on a phone', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('keeps the account and the category in a sheet behind Filters, which counts what is chosen', async () => {
    // A phone's tab: 343px leaves the narrow tier, where two selectors side by side were cut.
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(
      { width: 343, height: 0, top: 0, left: 0, right: 343, bottom: 0, x: 0, y: 0, toJSON: () => ({}) } as DOMRect,
    )
    renderTab()
    // A selector with a search is a button named by its label and its value, not a combobox.
    expect(screen.queryByRole('button', { name: /common\.category/ })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'budget.operations.filters' }))
    const sheet = await screen.findByRole('dialog', { name: 'budget.operations.filters' })
    await chooseSelectorOption(() => within(sheet).getByRole('button', { name: /common\.category/ }), 'Food')

    expect(state.useTransactions).toHaveBeenLastCalledWith(expect.objectContaining({ categoryId: 4 }))
    expect(screen.getByRole('button', { name: 'budget.operations.filtersCount:1' })).toBeInTheDocument()
    fireEvent.click(within(sheet).getByRole('button', { name: 'budget.operations.clearFilters' }))
    expect(state.useTransactions).toHaveBeenLastCalledWith(expect.objectContaining({ categoryId: undefined }))
  })
})
