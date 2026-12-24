import '@testing-library/jest-dom/vitest'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { useAppStore } from '@/stores/app-store'
import type { RecurringSeries } from '@/types/api'
import { UNDO_TOAST_MS } from './operations'
import { RecurringRow, SuggestionRow } from './RecurringRow'

const mocks = vi.hoisted(() => ({
  confirm: vi.fn(),
  ignore: vi.fn(),
  undo: vi.fn(),
  toastSuccess: vi.fn(),
  toastError: vi.fn(),
}))

// Keys stand for the copy; a `name` follows its key, other values are joined after it.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      !opts ? key : 'name' in opts ? `${key}:${String(opts.name)}` : `${key}:${Object.values(opts).join('|')}`,
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))
vi.mock('sonner', () => ({ toast: { success: mocks.toastSuccess, error: mocks.toastError } }))
vi.mock('@/features/budget/hooks', () => ({
  useConfirmRecurring: () => ({ mutateAsync: mocks.confirm, isPending: false }),
  useIgnoreRecurring: () => ({ mutateAsync: mocks.ignore, isPending: false }),
  useUndoRecurring: () => ({ mutateAsync: mocks.undo, isPending: false }),
}))

const TODAY = '2026-12-16'

function series(overrides: Partial<RecurringSeries> = {}): RecurringSeries {
  return {
    id: 1, label: 'Netflix', counterparty: 'NETFLIX.COM', expectedAmount: -13.49, cadence: 'MONTHLY',
    status: 'CONFIRMED', nextDueDate: '2026-12-22', lastSeenDate: '2026-11-22', categoryId: null,
    categoryName: null, categoryColor: null, categoryIcon: null, confidence: 0.86, amountMin: -13.49,
    amountMax: -13.49, variable: false, previousAmount: null, priceChangedAt: null, autoConfirmed: false,
    runtimeStatus: 'SCHEDULED',
    ...overrides,
  } as RecurringSeries
}

function renderRow(s: RecurringSeries) {
  const onEdit = vi.fn()
  const onDelete = vi.fn()
  render(<RecurringRow series={s} today={TODAY} onEdit={onEdit} onDelete={onDelete} />)
  return { onEdit, onDelete }
}

/** Astryx opens its menu on pointer down for a mouse and on click for the keyboard: both, as a click does. */
function openMenu() {
  const button = screen.getByRole('button', { name: 'common.actionsFor:Netflix' })
  fireEvent.pointerDown(button, { button: 0, ctrlKey: false })
  fireEvent.click(button)
}

const item = (name: string) => screen.findByRole('menuitem', { name })
const menuLabels = async () => (await screen.findAllByRole('menuitem')).map((el) => el.textContent)

/** The Undo of the last success notice. */
function lastUndo(): () => unknown {
  const options = mocks.toastSuccess.mock.calls.at(-1)?.[1] as { action: { onClick: () => unknown } }
  return options.action.onClick
}

beforeEach(() => {
  useAppStore.setState({ hideAmounts: false })
  for (const fn of [mocks.confirm, mocks.ignore, mocks.undo]) fn.mockReset().mockResolvedValue({})
  mocks.toastSuccess.mockReset()
  mocks.toastError.mockReset()
})

describe('RecurringRow', () => {
  it('ignores a followed series at once and offers the way back in the notice', async () => {
    renderRow(series())
    openMenu()
    fireEvent.click(await item('budget.recurring.ignoreAction'))

    await waitFor(() => expect(mocks.toastSuccess).toHaveBeenCalled())
    expect(mocks.ignore).toHaveBeenCalledWith(1)
    expect(mocks.toastSuccess).toHaveBeenCalledWith('budget.recurring.ignored:Netflix', expect.objectContaining({
      duration: UNDO_TOAST_MS,
      action: expect.objectContaining({ label: 'common.undo' }),
    }))
    // Undo follows it again: ignoring never went through a dialog, so it must be one click back.
    void lastUndo()()
    expect(mocks.confirm).toHaveBeenCalledWith(1)
  })

  it('follows an ignored series again from its menu, with the same way back', async () => {
    renderRow(series({ status: 'IGNORED' }))
    // An ignored series is not expected, so its row gives no date.
    expect(screen.queryByText('Dec 22')).not.toBeInTheDocument()
    openMenu()
    expect(await menuLabels()).not.toContain('budget.recurring.ignoreAction')
    fireEvent.click(await item('budget.recurring.follow'))

    await waitFor(() => expect(mocks.toastSuccess).toHaveBeenCalledWith('budget.recurring.followed:Netflix', expect.anything()))
    expect(mocks.confirm).toHaveBeenCalledWith(1)
    void lastUndo()()
    expect(mocks.ignore).toHaveBeenCalledWith(1)
  })

  it('reports a failed move instead of claiming it worked', async () => {
    mocks.ignore.mockRejectedValue(new Error('Server error'))
    renderRow(series())
    openMenu()
    fireEvent.click(await item('budget.recurring.ignoreAction'))

    await waitFor(() => expect(mocks.toastError).toHaveBeenCalled())
    expect(mocks.toastSuccess).not.toHaveBeenCalled()
  })

  it('says a price change on the row, and lets the member stop showing it', async () => {
    renderRow(series({ previousAmount: -10.99, priceChangedAt: '2026-12-13' }))
    // An arrow by the amount, its sentence in the tooltip and in its accessible name.
    expect(screen.getByRole('img', { name: /^budget\.recurring\.priceStep:/ })).toBeInTheDocument()
    openMenu()
    fireEvent.click(await item('budget.recurring.dismissPriceStep'))
    await waitFor(() => expect(mocks.undo).toHaveBeenCalledWith(1))
  })

  it('offers no price action when the price has not moved', async () => {
    renderRow(series())
    openMenu()
    expect(await menuLabels()).not.toContain('budget.recurring.dismissPriceStep')
  })

  it('says one thing under the name, when the next one comes, with nothing joined to it', () => {
    renderRow(series({ autoConfirmed: true, categoryName: 'Subscriptions', runtimeStatus: 'LATE', nextDueDate: '2026-12-10' }))
    // The cadence and the category no longer ride along with dots: the category is the form's.
    expect(screen.getByText(/^budget\.recurring\.lateSince:Dec 10$/)).toBeInTheDocument()
    expect(screen.queryByText(/Subscriptions/)).not.toBeInTheDocument()
    expect(screen.queryByText(/budget\.cadence\./)).not.toBeInTheDocument()
  })

  it('says a cadence under the amount only when it is not monthly', () => {
    const { unmount } = render(
      <RecurringRow series={series({ cadence: 'YEARLY' })} today={TODAY} onEdit={vi.fn()} onDelete={vi.fn()} />,
    )
    expect(screen.getByText('budget.recurring.per.YEARLY')).toBeInTheDocument()
    unmount()
    // Monthly is what the totals above count in: said on every row, it would be noise.
    renderRow(series())
    expect(screen.queryByText(/^budget\.recurring\.per\./)).not.toBeInTheDocument()
  })

  it('says a late payment in words, with the date it was expected', () => {
    renderRow(series({ runtimeStatus: 'LATE', nextDueDate: '2026-12-10' }))
    expect(screen.getByText(/^budget\.recurring\.lateSince:Dec 10$/)).toBeInTheDocument()
  })

  it('says a series stopped coming, and when it was last seen', () => {
    renderRow(series({ runtimeStatus: 'STALE', lastSeenDate: '2026-08-01' }))
    expect(screen.getByText(/^budget\.recurring\.staleSince:Aug 1$/)).toBeInTheDocument()
  })

  it('counts the days to a payment due within the week, and dates the others', () => {
    const { unmount } = render(
      <RecurringRow series={series({ runtimeStatus: 'DUE_SOON', nextDueDate: '2026-12-19' })} today={TODAY} onEdit={vi.fn()} onDelete={vi.fn()} />,
    )
    expect(screen.getByText('In 3 days')).toBeInTheDocument()
    unmount()
    renderRow(series({ nextDueDate: '2027-01-14' }))
    // Another year than today's carries its year.
    expect(screen.getByText('Jan 14, 2027')).toBeInTheDocument()
  })

  it('gives the range a variable amount moves in, low to high', () => {
    const { unmount } = render(
      <RecurringRow series={series({ variable: true, amountMin: -55.2, amountMax: -38.4 })} today={TODAY} onEdit={vi.fn()} onDelete={vi.fn()} />,
    )
    // The lower bound first, whatever sign the detector stored them with.
    expect(screen.getByText(/budget\.recurring\.amountRange:[^|]*38[.,]40[^|]*\|[^|]*55[.,]20/)).toBeInTheDocument()
    unmount()
    renderRow(series({ variable: true, amountMin: -40, amountMax: -40 }))
    expect(screen.getByText(/budget\.recurring\.variable/)).toBeInTheDocument()
  })

  it('hands editing and deleting to the list, which owns the dialogs', async () => {
    const s = series()
    const { onEdit, onDelete } = renderRow(s)
    openMenu()
    fireEvent.click(await item('common.edit'))
    expect(onEdit).toHaveBeenCalledWith(s)
    openMenu()
    fireEvent.click(await item('common.delete'))
    expect(onDelete).toHaveBeenCalledWith(s)
  })
})

describe('SuggestionRow', () => {
  it('answers a suggestion from its row, each answer said in a notice without Undo', async () => {
    render(<SuggestionRow series={series({ status: 'SUGGESTED' })} today={TODAY} />)
    // Nothing else to do with a suggestion: no menu to dig into.
    expect(screen.queryByRole('button', { name: 'common.actionsFor:Netflix' })).not.toBeInTheDocument()
    // When it comes next, under the amount as on a followed row.
    expect(screen.getByText('Dec 22')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'budget.a11y.confirm:Netflix' }))
    await waitFor(() => expect(mocks.toastSuccess).toHaveBeenCalledWith('budget.recurring.confirmed:Netflix'))
    expect(mocks.confirm).toHaveBeenCalledWith(1)

    fireEvent.click(screen.getByRole('button', { name: 'budget.a11y.ignore:Netflix' }))
    await waitFor(() => expect(mocks.toastSuccess).toHaveBeenCalledWith('budget.recurring.ignoredSuggestion:Netflix'))
    expect(mocks.ignore).toHaveBeenCalledWith(1)
  })

  it('reports a failed answer instead of claiming it worked', async () => {
    mocks.confirm.mockRejectedValue(new Error('Server error'))
    render(<SuggestionRow series={series({ status: 'SUGGESTED' })} today={TODAY} />)
    fireEvent.click(screen.getByRole('button', { name: 'budget.a11y.confirm:Netflix' }))
    await waitFor(() => expect(mocks.toastError).toHaveBeenCalled())
    expect(mocks.toastSuccess).not.toHaveBeenCalled()
  })
})
