import '@testing-library/jest-dom/vitest'
import { afterEach, beforeAll, it, expect, vi } from 'vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useAppStore } from '@/stores/app-store'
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

const recurringMocks = vi.hoisted(() => ({
  createState: { mutate: vi.fn(), isPending: false, error: null as unknown },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => (key === 'accounts.amex.miles' ? 'Miles gagnés ce cycle' : key), i18n: { resolvedLanguage: 'fr' } }),
}))
vi.mock('@/features/budget/hooks', () => ({
  useCategories: () => ({ data: [] }),
  useCreateRecurring: () => recurringMocks.createState,
  useUpdateRecurring: () => ({ mutate: vi.fn(), isPending: false, error: null }),
  useDetectRecurring: () => ({ mutate: vi.fn(), isPending: false }),
  useRecurring: () => ({ data: [], isLoading: false, isError: false, refetch: vi.fn() }),
  useRecurringCalendar: () => ({
    data: [{ seriesId: 1, dueDate: '2026-10-01', label: 'American Express',
      expectedAmount: 75, categoryColor: null, creditCardPayment: true, rewardPoints: 1365 }],
    isLoading: false, isError: false, refetch: vi.fn(),
  }),
}))
vi.mock('@/components/shared/CurrencyDisplay', () => ({ CurrencyDisplay: () => <span>75 EUR</span> }))
vi.mock('./ActivityFeed', () => ({ ActivityFeed: () => null }))
vi.mock('./SubscriptionCard', () => ({ SubscriptionCard: () => null }))

afterEach(() => {
  cleanup()
  document.documentElement.lang = ''
  useAppStore.getState().setHideAmounts(false)
  recurringMocks.createState = { mutate: vi.fn(), isPending: false, error: null }
})

it('exposes the complete AMEX reward label despite visual truncation', () => {
  // Points follow the interface language, not the browser's, with a drawable non-breaking space.
  document.documentElement.lang = 'fr'
  render(<RecurringTab />)
  const label = screen.getByTitle(/American Express/)
  const expected = 'American Express · 1 365 Miles gagnés ce cycle'
  expect(label).toHaveAttribute('title', expected)
  expect(label).toHaveAttribute('aria-label', expected)
})

it('masks AMEX reward points when privacy mode hides amounts', () => {
  document.documentElement.lang = 'fr'
  useAppStore.getState().setHideAmounts(true)
  render(<RecurringTab />)
  const label = screen.getByTitle(/American Express/)
  const expected = 'American Express · ***** Miles gagnés ce cycle'
  expect(label).toHaveAttribute('title', expected)
  expect(label).toHaveAttribute('aria-label', expected)
  expect(label).not.toHaveTextContent('1 365')
})

it('blocks invalid recurring amounts and displays create mutation errors', () => {
  recurringMocks.createState = { mutate: vi.fn(), isPending: false, error: new Error('Server error') }
  render(<RecurringTab />)
  fireEvent.click(screen.getByRole('button', { name: 'budget.recurring.add' }))

  fireEvent.change(screen.getByLabelText('budget.recurring.label'), { target: { value: 'Netflix' } })
  const amountInput = screen.getByLabelText('budget.recurring.amount')
  const save = screen.getByRole('button', { name: 'common.save' })

  fireEvent.change(amountInput, { target: { value: '-' } })
  expect(save).toBeDisabled()

  fireEvent.change(amountInput, { target: { value: '0' } })
  expect(save).toBeDisabled()

  fireEvent.change(amountInput, { target: { value: '-13,49' } })
  expect(save).toBeEnabled()
  expect(screen.getByRole('alert')).toBeInTheDocument()
})

it('tells the user that expenses are negative and income positive, without an example amount', () => {
  render(<RecurringTab />)
  fireEvent.click(screen.getByRole('button', { name: 'budget.recurring.add' }))

  const amountInput = screen.getByLabelText('budget.recurring.amount')
  expect(amountInput).toHaveAccessibleDescription('budget.recurring.amountHint')
  expect(amountInput).not.toHaveAttribute('placeholder')
})

it('lets the next-due and category cells shrink so the two-column row does not overlap on narrow screens', () => {
  render(<RecurringTab />)
  fireEvent.click(screen.getByRole('button', { name: 'budget.recurring.add' }))

  // A grid cell's default min-width is its content's; a native date input on iOS is wider than half
  // the dialog, so without min-w-0 the Next due cell pushes into the Category cell.
  expect(document.getElementById('rec-due')?.parentElement).toHaveClass('min-w-0')
  expect(document.getElementById('rec-cat')?.parentElement).toHaveClass('min-w-0')
})
