import '@testing-library/jest-dom/vitest'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { AMOUNT_MASK } from '@/lib/money'
import { useAppStore } from '@/stores/app-store'
import type { RecurringSeries } from '@/types/api'
import { SubscriptionCard } from './SubscriptionCard'

const mocks = vi.hoisted(() => ({
  confirmMutate: vi.fn(),
  ignoreMutate: vi.fn(),
  deleteMutateAsync: vi.fn(),
  updateMutate: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts && 'percent' in opts
        ? `${key}:${String(opts.percent)}`
        : opts && 'name' in opts
          ? `${key}:${String(opts.name)}`
          : key,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))
vi.mock('@/features/budget/hooks', () => ({
  useConfirmRecurring: () => ({ mutate: mocks.confirmMutate, isPending: false }),
  useIgnoreRecurring: () => ({ mutate: mocks.ignoreMutate, isPending: false }),
  useDeleteRecurring: () => ({ mutateAsync: mocks.deleteMutateAsync, isPending: false }),
  useUpdateRecurring: () => ({ mutate: mocks.updateMutate, isPending: false, error: null }),
  useCreateRecurring: () => ({ mutate: vi.fn(), isPending: false, error: null }),
  useCategories: () => ({ data: [] }),
}))

function series(overrides: Partial<RecurringSeries>): RecurringSeries {
  return {
    id: 1, label: 'Netflix', counterparty: 'NETFLIX.COM', expectedAmount: -13.49, cadence: 'MONTHLY',
    status: 'CONFIRMED', nextDueDate: '2026-12-01', lastSeenDate: '2026-11-01', categoryId: null,
    categoryName: null, categoryColor: null, categoryIcon: null, confidence: 0.86, amountMin: -13.49,
    amountMax: -13.49, variable: false, previousAmount: null, priceChangedAt: null, autoConfirmed: false,
    runtimeStatus: 'SCHEDULED',
    ...overrides,
  } as RecurringSeries
}

describe('SubscriptionCard', () => {
  // The edit dialog's date field asks matchMedia whether the pointer is coarse; jsdom has none.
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

  beforeEach(() => {
    useAppStore.setState({ hideAmounts: false })
    mocks.confirmMutate.mockReset()
    mocks.ignoreMutate.mockReset()
    mocks.deleteMutateAsync.mockReset().mockResolvedValue(undefined)
    mocks.updateMutate.mockReset()
  })

  it('says a series was confirmed automatically, with the detector confidence', () => {
    render(<SubscriptionCard series={series({ autoConfirmed: true })} />)
    expect(screen.getByText(/^budget\.recurring\.autoConfirmedConfident:/)).toBeInTheDocument()
  })

  it('stays silent about auto-confirmation for a series the member confirmed', () => {
    render(<SubscriptionCard series={series({ autoConfirmed: false })} />)
    expect(screen.queryByText(/autoConfirmed/)).not.toBeInTheDocument()
  })

  it('uses a neutral gray badge for DUE_SOON instead of amber', () => {
    render(<SubscriptionCard series={series({ runtimeStatus: 'DUE_SOON' })} />)
    const badge = screen.getByText('budget.recurring.runtime.dueSoon')
    expect(badge.className).toContain('bg-secondary')
    expect(badge.className).not.toContain('amber')
  })

  it('keeps one-click triage buttons for SUGGESTED rows and guards delete behind ConfirmDialog', async () => {
    render(<SubscriptionCard series={series({ status: 'SUGGESTED' })} />)

    fireEvent.click(screen.getByRole('button', { name: 'budget.a11y.confirm:Netflix' }))
    expect(mocks.confirmMutate).toHaveBeenCalledWith(1)

    fireEvent.click(screen.getByRole('button', { name: 'budget.a11y.ignore:Netflix' }))
    expect(mocks.ignoreMutate).toHaveBeenCalledWith(1)

    fireEvent.pointerDown(
      screen.getByRole('button', { name: 'common.actionsFor:Netflix' }),
      { button: 0, ctrlKey: false },
    )
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.delete' }))
    expect(mocks.deleteMutateAsync).not.toHaveBeenCalled()
    expect(screen.getByText('budget.recurring.deleteTitle')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(mocks.deleteMutateAsync).toHaveBeenCalledWith(1))
  })

  it('consolidates CONFIRMED actions into the overflow menu and confirms deletion', async () => {
    render(<SubscriptionCard series={series({ status: 'CONFIRMED' })} />)

    expect(screen.queryByRole('button', { name: 'budget.a11y.ignore:Netflix' })).not.toBeInTheDocument()

    fireEvent.pointerDown(
      screen.getByRole('button', { name: 'common.actionsFor:Netflix' }),
      { button: 0, ctrlKey: false },
    )
    fireEvent.click(screen.getByRole('menuitem', { name: 'budget.recurring.ignoreAction' }))
    expect(mocks.ignoreMutate).toHaveBeenCalledWith(1)
  })

  it('edits a series from the overflow menu, starting from its current values', () => {
    render(<SubscriptionCard series={series({ status: 'CONFIRMED' })} />)

    fireEvent.pointerDown(
      screen.getByRole('button', { name: 'common.actionsFor:Netflix' }),
      { button: 0, ctrlKey: false },
    )
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.edit' }))

    expect(screen.getByText('budget.recurring.edit')).toBeInTheDocument()
    expect(screen.getByLabelText('budget.recurring.label')).toHaveValue('Netflix')
    const amount = screen.getByLabelText('budget.recurring.amount')
    expect(amount).toHaveValue('-13.49')

    fireEvent.change(amount, { target: { value: '-15.99' } })
    // Emptying a field must reach the PUT as absent, which is how the backend clears it.
    fireEvent.change(screen.getByLabelText('budget.recurring.counterparty'), { target: { value: '' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))

    expect(mocks.updateMutate).toHaveBeenCalledWith(
      {
        id: 1,
        data: {
          label: 'Netflix',
          counterparty: undefined,
          expectedAmount: -15.99,
          cadence: 'MONTHLY',
          nextDueDate: '2026-12-01',
          categoryId: undefined,
        },
      },
      expect.objectContaining({ onSuccess: expect.any(Function) }),
    )
  })

  function editInPrivacyMode() {
    useAppStore.setState({ hideAmounts: true })
    render(<SubscriptionCard series={series({ status: 'CONFIRMED' })} />)
    fireEvent.pointerDown(screen.getByRole('button', { name: 'common.actionsFor:Netflix' }),
      { button: 0, ctrlKey: false })
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.edit' }))
    return screen.getByLabelText('budget.recurring.amount')
  }

  it('keeps the saved amount out of the dialog while renaming a series in privacy mode', () => {
    const amount = editInPrivacyMode()
    expect(amount).toHaveValue(AMOUNT_MASK)
    expect(amount).toHaveAttribute('readonly')
    expect(screen.getByRole('dialog').innerHTML).not.toContain('13.49')
    fireEvent.change(screen.getByLabelText('budget.recurring.label'), { target: { value: 'Films' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))
    expect(mocks.updateMutate.mock.calls[0][0].data).toMatchObject({ label: 'Films', expectedAmount: -13.49 })
  })

  it('reveals only this amount on request and keeps edits after masking it again', () => {
    const amount = editInPrivacyMode()
    fireEvent.click(screen.getByRole('button', { name: 'budget.recurring.showAmount' }))
    expect(amount).toHaveValue('-13.49')
    fireEvent.change(amount, { target: { value: '-15,99' } })
    fireEvent.click(screen.getByRole('button', { name: 'budget.recurring.hideAmount' }))
    expect(amount).toHaveValue(AMOUNT_MASK)
    expect(useAppStore.getState().hideAmounts).toBe(true)
    fireEvent.click(screen.getByRole('button', { name: 'common.save' }))
    expect(mocks.updateMutate.mock.calls[0][0].data.expectedAmount).toBe(-15.99)
  })

  it('refuses to save while the date field shows text that is not a date', () => {
    // getLocale() reads <html lang>; day-first is how the field's users type dates.
    document.documentElement.lang = 'fr'
    render(<SubscriptionCard series={series({ status: 'CONFIRMED' })} />)
    fireEvent.pointerDown(
      screen.getByRole('button', { name: 'common.actionsFor:Netflix' }),
      { button: 0, ctrlKey: false },
    )
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.edit' }))

    const due = screen.getByLabelText('budget.recurring.nextDue')
    const save = screen.getByRole('button', { name: 'common.save' })
    // 31 February never parses, so the field keeps the old ISO date: saving would store
    // 2026-12-01 while the screen shows another date.
    fireEvent.change(due, { target: { value: '31/02/2027' } })
    expect(save).toBeDisabled()
    fireEvent.click(save)
    expect(mocks.updateMutate).not.toHaveBeenCalled()

    fireEvent.change(due, { target: { value: '28/02/2027' } })
    expect(save).toBeEnabled()
    fireEvent.click(save)
    expect(mocks.updateMutate).toHaveBeenCalledWith(
      expect.objectContaining({ data: expect.objectContaining({ nextDueDate: '2027-02-28' }) }),
      expect.anything(),
    )
  })
})
