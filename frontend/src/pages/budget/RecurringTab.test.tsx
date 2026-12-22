import '@testing-library/jest-dom/vitest'
import { afterEach, beforeAll, beforeEach, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { useAppStore } from '@/stores/app-store'
import type { RecurringOccurrence, RecurringSeries } from '@/types/api'
import { RecurringTab } from './RecurringTab'

beforeAll(() => {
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

const state = vi.hoisted(() => ({
  series: [] as RecurringSeries[],
  calendar: [] as RecurringOccurrence[],
  detect: vi.fn(),
  remove: vi.fn(),
  toastSuccess: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      key === 'accounts.amex.miles'
        ? 'Miles gagnés ce cycle'
        : opts && 'count' in opts ? `${key}:${String(opts.count)}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('sonner', () => ({ toast: { success: state.toastSuccess, error: vi.fn() } }))
vi.mock('@/features/budget/hooks', () => {
  const idle = { mutate: vi.fn(), mutateAsync: vi.fn(), isPending: false, error: null }
  return {
    useCategories: () => ({ data: [] }),
    useCreateRecurring: () => idle,
    useUpdateRecurring: () => idle,
    useConfirmRecurring: () => idle,
    useIgnoreRecurring: () => idle,
    useUndoRecurring: () => idle,
    useDeleteRecurring: () => ({ mutateAsync: state.remove, isPending: false }),
    useDetectRecurring: () => ({ mutateAsync: state.detect, isPending: false }),
    useRecurring: () => ({ data: state.series, isLoading: false, isError: false, refetch: vi.fn() }),
    useRecurringCalendar: () => ({ data: state.calendar, isLoading: false, isError: false, refetch: vi.fn() }),
  }
})
vi.mock('@/components/shared/CurrencyDisplay', () => ({ CurrencyDisplay: () => <span>75 EUR</span> }))

/** Astryx opens its menu on pointer down for a mouse and on click for the keyboard: both, as a click does. */
function openMenu(name: string) {
  const button = screen.getByRole('button', { name })
  fireEvent.pointerDown(button, { button: 0, ctrlKey: false })
  fireEvent.click(button)
}

function series(overrides: Partial<RecurringSeries>): RecurringSeries {
  return {
    id: 1, label: 'Netflix', counterparty: null, expectedAmount: -13.49, cadence: 'MONTHLY',
    status: 'CONFIRMED', nextDueDate: '2026-12-22', lastSeenDate: '2026-11-22', categoryId: null,
    categoryName: null, categoryColor: null, categoryIcon: null, confidence: null, amountMin: null,
    amountMax: null, variable: false, previousAmount: null, priceChangedAt: null, autoConfirmed: false,
    runtimeStatus: 'SCHEDULED',
    ...overrides,
  } as RecurringSeries
}

const AMEX: RecurringOccurrence = {
  seriesId: 1, dueDate: '2026-10-01', label: 'American Express',
  expectedAmount: 75, categoryColor: null, creditCardPayment: true, rewardPoints: 1365,
} as RecurringOccurrence

beforeEach(() => {
  state.series = []
  state.calendar = []
  state.detect.mockReset().mockResolvedValue({ detected: 0 })
  state.remove.mockReset().mockResolvedValue(undefined)
  state.toastSuccess.mockReset()
})

afterEach(() => {
  cleanup()
  document.documentElement.lang = ''
  useAppStore.getState().setHideAmounts(false)
})

it('puts suggestions first, then expenses and income under their monthly totals, with the ignored folded away', () => {
  state.series = [
    series({ id: 1, label: 'Spotify', status: 'SUGGESTED' }),
    series({ id: 2, label: 'Loyer', expectedAmount: -900 }),
    series({ id: 3, label: 'Salaire', expectedAmount: 3200 }),
    series({ id: 4, label: 'Assurance', status: 'IGNORED' }),
  ]
  render(<RecurringTab />)

  const headings = screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)
  expect(headings).toEqual(['budget.recurring.toConfirm', 'budget.recurring.series', 'budget.recurring.upcoming'])
  expect(screen.getByText('budget.recurring.expenses')).toBeInTheDocument()
  expect(screen.getByText('budget.recurring.income')).toBeInTheDocument()
  // The monthly totals lead the card, one a line, rather than ending each group's heading.
  expect(screen.getByText('budget.recurring.expensesPerMonth')).toBeInTheDocument()
  expect(screen.getByText('budget.recurring.incomePerMonth')).toBeInTheDocument()
  // One count stands for the ignored ones; their rows wait behind it.
  expect(screen.getByRole('button', { name: 'budget.recurring.ignoredCount:1' })).toHaveAttribute('aria-expanded', 'false')
})

it('leaves out the "to confirm" card when nothing waits for an answer', () => {
  state.series = [series({ id: 2, label: 'Loyer' })]
  render(<RecurringTab />)
  expect(screen.queryByText('budget.recurring.toConfirm')).not.toBeInTheDocument()
  expect(screen.queryByText('budget.recurring.income')).not.toBeInTheDocument()
})

it('says nothing is followed yet while suggestions wait above', () => {
  state.series = [series({ id: 1, label: 'Spotify', status: 'SUGGESTED' })]
  render(<RecurringTab />)
  expect(screen.getByText('budget.recurring.noSeries')).toBeInTheDocument()
  expect(screen.getByText('budget.recurring.toConfirm')).toBeInTheDocument()
})

it('searches the transactions on request and says when it is done', async () => {
  render(<RecurringTab />)
  openMenu('common.moreActions')
  fireEvent.click(await screen.findByRole('menuitem', { name: 'budget.recurring.detect' }))
  await waitFor(() => expect(state.toastSuccess).toHaveBeenCalledWith('budget.recurring.detectDone'))
  expect(state.detect).toHaveBeenCalled()
})

it('warns before deleting a detected series that it will come back, and deletes on confirmation', async () => {
  state.series = [series({ id: 7, label: 'Netflix', confidence: 0.9 })]
  render(<RecurringTab />)
  openMenu('common.actionsFor')
  fireEvent.click(await screen.findByRole('menuitem', { name: 'common.delete' }))

  const dialog = screen.getByRole('alertdialog')
  expect(within(dialog).getByText('budget.recurring.deleteDetectedHint')).toBeInTheDocument()
  expect(state.remove).not.toHaveBeenCalled()
  fireEvent.click(within(dialog).getByRole('button', { name: 'common.delete' }))
  await waitFor(() => expect(state.remove).toHaveBeenCalledWith(7))
})

it('spares a series the member added by hand the warning about detection', async () => {
  state.series = [series({ id: 7, label: 'Netflix', confidence: null })]
  render(<RecurringTab />)
  openMenu('common.actionsFor')
  fireEvent.click(await screen.findByRole('menuitem', { name: 'common.delete' }))
  expect(screen.queryByText('budget.recurring.deleteDetectedHint')).not.toBeInTheDocument()
})

it('exposes the complete AMEX reward label despite visual truncation', () => {
  // Points follow the interface language, not the browser's, with a drawable non-breaking space.
  document.documentElement.lang = 'fr'
  state.calendar = [AMEX]
  render(<RecurringTab />)
  const label = screen.getByTitle(/American Express/)
  const expected = 'American Express · 1\u00a0365 Miles gagnés ce cycle'
  expect(label).toHaveAttribute('title', expected)
  expect(label).toHaveAttribute('aria-label', expected)
})

it('masks AMEX reward points when privacy mode hides amounts', () => {
  document.documentElement.lang = 'fr'
  useAppStore.getState().setHideAmounts(true)
  state.calendar = [AMEX]
  render(<RecurringTab />)
  const label = screen.getByTitle(/American Express/)
  const expected = 'American Express · ***** Miles gagnés ce cycle'
  expect(label).toHaveAttribute('title', expected)
  expect(label).toHaveAttribute('aria-label', expected)
  expect(label).not.toHaveTextContent('1\u00a0365')
})
