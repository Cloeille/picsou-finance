import '@testing-library/jest-dom/vitest'
import { afterEach, it, expect, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'
import { useAppStore } from '@/stores/app-store'
import { RecurringTab } from './RecurringTab'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: () => 'Miles gagnés ce cycle', i18n: { resolvedLanguage: 'fr' } }),
}))
vi.mock('@/features/budget/hooks', () => ({
  useCategories: () => ({ data: [] }),
  useCreateRecurring: () => ({ mutate: vi.fn(), isPending: false }),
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
