import '@testing-library/jest-dom/vitest'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import { AMOUNT_MASK } from '@/lib/money'
import { escapeRegExp } from '@/test/escape-regexp'
import { useAppStore } from '@/stores/app-store'
import type { RecurringSeries } from '@/types/api'
import { RecurringForm } from './RecurringForm'

const mocks = vi.hoisted(() => ({
  create: { mutate: vi.fn(), isPending: false, error: null as unknown },
  update: { mutate: vi.fn(), isPending: false, error: null as unknown },
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { resolvedLanguage: 'fr', language: 'fr' } }),
}))
vi.mock('@/features/budget/hooks', () => ({
  useCategories: () => ({ data: [] }),
  useCreateRecurring: () => mocks.create,
  useUpdateRecurring: () => mocks.update,
}))

// jsdom has no matchMedia, which Astryx's date field asks to pick its touch or desktop picker.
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

const NETFLIX = {
  id: 1, label: 'Netflix', counterparty: 'NETFLIX.COM', expectedAmount: -13.49, cadence: 'MONTHLY',
  status: 'CONFIRMED', nextDueDate: '2026-12-22', lastSeenDate: '2026-11-22', categoryId: null,
  categoryName: null, categoryColor: null, categoryIcon: null, confidence: 0.86, amountMin: -13.49,
  amountMax: -13.49, variable: false, previousAmount: null, priceChangedAt: null, autoConfirmed: false,
  runtimeStatus: 'SCHEDULED',
} as RecurringSeries

const field = (label: string) => screen.getByLabelText(new RegExp(`^${escapeRegExp(label)}`))
const save = (label = 'common.save') => fireEvent.click(screen.getByRole('button', { name: label }))

beforeEach(() => {
  document.documentElement.lang = 'fr'
  useAppStore.setState({ hideAmounts: false })
  mocks.create = { mutate: vi.fn(), isPending: false, error: null }
  mocks.update = { mutate: vi.fn(), isPending: false, error: null }
})

describe('RecurringForm, adding', () => {
  it('takes the amount as the statement shows it, the sign coming from the type', () => {
    render(<RecurringForm open onOpenChange={vi.fn()} />)
    fireEvent.change(field('budget.recurring.label'), { target: { value: 'Salle de sport' } })
    fireEvent.change(field('budget.recurring.amount'), { target: { value: '29,90' } })
    save('budget.recurring.add')
    expect(mocks.create.mutate.mock.calls[0][0]).toMatchObject({ label: 'Salle de sport', expectedAmount: -29.9 })

    fireEvent.click(screen.getByRole('radio', { name: 'budget.kind.income' }))
    save('budget.recurring.add')
    expect(mocks.create.mutate.mock.calls[1][0]).toMatchObject({ expectedAmount: 29.9 })
  })

  it('names each missing field under it rather than greying out the button', () => {
    render(<RecurringForm open onOpenChange={vi.fn()} />)
    const submit = screen.getByRole('button', { name: 'budget.recurring.add' })
    expect(submit).not.toHaveAttribute('aria-disabled', 'true')

    fireEvent.click(submit)
    expect(mocks.create.mutate).not.toHaveBeenCalled()
    expect(screen.getByText('budget.recurring.labelRequired')).toBeInTheDocument()
    expect(screen.getByText('budget.recurring.amountInvalid')).toBeInTheDocument()

    // A zero is no payment either.
    fireEvent.change(field('budget.recurring.label'), { target: { value: 'Netflix' } })
    fireEvent.change(field('budget.recurring.amount'), { target: { value: '0' } })
    fireEvent.click(submit)
    expect(mocks.create.mutate).not.toHaveBeenCalled()
    expect(screen.queryByText('budget.recurring.labelRequired')).not.toBeInTheDocument()
    expect(screen.getByText('budget.recurring.amountInvalid')).toBeInTheDocument()
  })

  it('shows what the server answered when saving fails', () => {
    mocks.create = { mutate: vi.fn(), isPending: false, error: new Error('Server error') }
    render(<RecurringForm open onOpenChange={vi.fn()} />)
    expect(screen.getByText(/Server error|common\.error/)).toBeInTheDocument()
  })
})

describe('RecurringForm, editing', () => {
  it('starts from the series and sends an emptied field as absent, which is how the PUT clears it', () => {
    render(<RecurringForm open onOpenChange={vi.fn()} editing={NETFLIX} />)
    expect(field('budget.recurring.label')).toHaveValue('Netflix')
    const amount = field('budget.recurring.amount')
    expect(amount).toHaveValue('13,49')

    fireEvent.change(amount, { target: { value: '15,99' } })
    fireEvent.change(field('budget.recurring.counterparty'), { target: { value: '' } })
    save()

    expect(mocks.update.mutate).toHaveBeenCalledWith(
      {
        id: 1,
        data: {
          label: 'Netflix',
          counterparty: undefined,
          expectedAmount: -15.99,
          cadence: 'MONTHLY',
          nextDueDate: '2026-12-22',
          categoryId: undefined,
        },
      },
      expect.objectContaining({ onSuccess: expect.any(Function) }),
    )
  })

  it('keeps the saved amount out of the dialog while amounts are hidden', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<RecurringForm open onOpenChange={vi.fn()} editing={NETFLIX} />)
    const amount = field('budget.recurring.amount')
    expect(amount).toHaveValue(AMOUNT_MASK)
    expect(amount).toHaveAttribute('readonly')
    expect(screen.getByRole('dialog').innerHTML).not.toContain('13,49')

    fireEvent.change(field('budget.recurring.label'), { target: { value: 'Films' } })
    save()
    expect(mocks.update.mutate.mock.calls[0][0].data).toMatchObject({ label: 'Films', expectedAmount: -13.49 })
  })

  it('reveals only this amount on request and keeps an edit after masking it again', () => {
    useAppStore.setState({ hideAmounts: true })
    render(<RecurringForm open onOpenChange={vi.fn()} editing={NETFLIX} />)
    const amount = field('budget.recurring.amount')
    fireEvent.click(screen.getByRole('button', { name: 'common.showAmount' }))
    expect(amount).toHaveValue('13,49')
    fireEvent.change(amount, { target: { value: '15,99' } })
    fireEvent.click(screen.getByRole('button', { name: 'common.hideAmount' }))
    expect(amount).toHaveValue(AMOUNT_MASK)
    expect(useAppStore.getState().hideAmounts).toBe(true)
    save()
    expect(mocks.update.mutate.mock.calls[0][0].data.expectedAmount).toBe(-15.99)
  })

  it('refuses to save while the date field holds text that is not a date', () => {
    render(<RecurringForm open onOpenChange={vi.fn()} editing={NETFLIX} />)
    const due = field('budget.recurring.nextDue')
    // 31 February never parses, so the field keeps the old date: saving would store 22 December
    // while the screen shows another day.
    fireEvent.change(due, { target: { value: '31/02/2027' } })
    fireEvent.blur(due)
    save()
    expect(mocks.update.mutate).not.toHaveBeenCalled()
    expect(screen.getByText('budget.recurring.dateInvalid')).toBeInTheDocument()

    fireEvent.change(due, { target: { value: '28/02/2027' } })
    fireEvent.blur(due)
    save()
    expect(mocks.update.mutate).toHaveBeenCalledWith(
      expect.objectContaining({ data: expect.objectContaining({ nextDueDate: '2027-02-28' }) }),
      expect.anything(),
    )
  })
})
