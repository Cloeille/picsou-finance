import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { GoalMonthEntry, GoalProgress } from '@/types/api'

const hooks = vi.hoisted(() => ({
  months: [] as GoalMonthEntry[],
  setOverride: vi.fn(),
  deleteOverride: vi.fn(),
  setManual: vi.fn(),
  deleteManual: vi.fn(),
  extendYear: vi.fn(),
  extendMonth: vi.fn(),
}))

// The values are kept in the rendered key, so a sentence is checked with the figures it carries.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' | ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const mutation = (mutateAsync: unknown) => ({ mutateAsync, isPending: false })
vi.mock('@/features/goals/hooks', () => ({
  useGoalMonths: () => ({ data: hooks.months, isLoading: false }),
  useSetMonthOverride: () => mutation(hooks.setOverride),
  useDeleteMonthOverride: () => mutation(hooks.deleteOverride),
  useSetManualContribution: () => mutation(hooks.setManual),
  useDeleteManualContribution: () => mutation(hooks.deleteManual),
  useExtendGoalHistory: () => ({ mutate: hooks.extendYear, isPending: false, error: null }),
  useExtendGoalHistoryByMonth: () => ({ mutate: hooks.extendMonth, isPending: false, error: null }),
}))

const { GoalMonthsSection } = await import('./GoalMonths')

const EUR = '\\s\\u20ac'
const TODAY = '2026-08-19'

const goal = {
  id: 7,
  type: 'SAVINGS_TARGET',
  monthlyNeeded: 78.25,
} as GoalProgress

function entry(yearMonth: string, partial: Partial<GoalMonthEntry> = {}): GoalMonthEntry {
  const merged = { yearMonth, objective: 78.25, actual: null, manualActual: null, override: null, effective: null, ...partial }
  return { ...merged, objective: merged.override ?? merged.objective, effective: merged.manualActual ?? merged.actual }
}

function renderMonths() {
  return render(<GoalMonthsSection goal={goal} today={TODAY} />)
}

async function openMonth(name: string) {
  fireEvent.click(screen.getByRole('button', { name }))
  return screen.findByRole('dialog')
}

describe('GoalMonthsSection', () => {
  beforeEach(() => {
    for (const fn of [hooks.setOverride, hooks.deleteOverride, hooks.setManual, hooks.deleteManual]) {
      fn.mockReset().mockResolvedValue({})
    }
    hooks.extendYear.mockReset()
    hooks.extendMonth.mockReset()
    hooks.months = [
      entry('2026-05', { actual: 90 }),
      entry('2026-06', { actual: 40 }),
      entry('2026-07', { actual: 80, manualActual: 120.5 }),
      entry('2026-08'),
      entry('2026-09', { override: 50 }),
    ]
  })

  it('says how many of the months gone by met their objective, the month in progress aside', () => {
    renderMonths()

    expect(screen.getByText(/^goals\.months\.summary 2 \| 3 goals\.months\.hint$/)).toBeInTheDocument()
  })

  it.each([
    [[90, 100], 'goals.months.summaryAll 2'],
    [[10, 20], 'goals.months.summaryNone 2'],
  ])('has its own sentence when every month or none met it (%j)', (amounts, sentence) => {
    hooks.months = [entry('2026-06', { actual: amounts[0] }), entry('2026-07', { actual: amounts[1] }), entry('2026-08')]
    renderMonths()

    expect(screen.getByText(`${sentence} goals.months.hint`)).toBeInTheDocument()
  })

  it('names each month, marks the month in progress, and says it in words', () => {
    renderMonths()

    const buttons = within(screen.getByRole('group', { name: 'goals.months.chartLabel' })).getAllByRole('button')
    expect(buttons.map((button) => button.getAttribute('aria-label'))).toEqual([
      'Mai 2026', 'Juin 2026', 'Juillet 2026', 'Août 2026', 'Septembre 2026',
    ])
    expect(screen.getByRole('button', { name: 'Août 2026' })).toHaveAttribute('aria-current', 'date')
    expect(screen.getByRole('button', { name: 'Juin 2026' })).toHaveAccessibleDescription(
      new RegExp(`goals\\.months\\.tipSaved 40${EUR} \\| 78${EUR}`),
    )
    expect(screen.getByRole('button', { name: 'Juillet 2026' })).toHaveAccessibleDescription(/goals\.months\.tipManual/)
    // The month in progress with nothing known yet is no missing month: it is still to come.
    expect(screen.getByRole('button', { name: 'Août 2026' })).toHaveAccessibleDescription(
      new RegExp(`goals\\.months\\.tipCurrent goals\\.months\\.tipFuture 78${EUR}`),
    )
    expect(screen.getByRole('button', { name: 'Septembre 2026' })).toHaveAccessibleDescription(/goals\.months\.tipOverride/)
  })

  it('says a past month with nothing known is unknown, not to come', () => {
    hooks.months = [entry('2026-04'), entry('2026-05', { actual: 90 }), entry('2026-08')]
    renderMonths()

    expect(screen.getByRole('button', { name: 'Avril 2026' })).toHaveAccessibleDescription(/goals\.months\.tipNoData/)
  })

  it('is one stop in the tab order, on the month in progress, the arrows moving between months', () => {
    renderMonths()

    const current = screen.getByRole('button', { name: 'Août 2026' })
    const row = screen.getByRole('group', { name: 'goals.months.chartLabel' })
    expect(within(row).getAllByRole('button').filter((button) => button.tabIndex === 0)).toEqual([current])

    current.focus()
    fireEvent.keyDown(current, { key: 'ArrowRight' })
    expect(screen.getByRole('button', { name: 'Septembre 2026' })).toHaveFocus()
    fireEvent.keyDown(document.activeElement!, { key: 'Home' })
    expect(screen.getByRole('button', { name: 'Mai 2026' })).toHaveFocus()
    fireEvent.keyDown(document.activeElement!, { key: 'ArrowLeft' })
    expect(screen.getByRole('button', { name: 'Mai 2026' })).toHaveFocus()
    fireEvent.keyDown(document.activeElement!, { key: 'End' })
    expect(screen.getByRole('button', { name: 'Septembre 2026' })).toHaveFocus()
    expect(screen.getByRole('button', { name: 'Septembre 2026' }).tabIndex).toBe(0)
  })

  it('names in its legend only what the bars show', () => {
    renderMonths()
    for (const kind of ['met', 'short', 'objective', 'future', 'corrected']) {
      expect(screen.getByText(`goals.months.legend.${kind}`)).toBeInTheDocument()
    }
  })

  it('leaves out of the legend a grey bar no month has, and a correction none was given', () => {
    hooks.months = [entry('2026-07', { actual: 90 }), entry('2026-08')]
    renderMonths()

    expect(screen.queryByText('goals.months.legend.short')).not.toBeInTheDocument()
    expect(screen.queryByText('goals.months.legend.corrected')).not.toBeInTheDocument()
    expect(screen.getByText('goals.months.legend.met')).toBeInTheDocument()
  })

  it('opens a month with what the accounts show and what the objective would be without a correction', async () => {
    renderMonths()
    const dialog = await openMonth('Juillet 2026')

    expect(within(dialog).getByRole('heading', { name: 'Juillet 2026' })).toBeInTheDocument()
    const saved = within(dialog).getByRole('textbox', { name: 'goals.months.savedField' })
    expect(saved).toHaveValue('120,5')
    expect(saved).toHaveAccessibleDescription(new RegExp(`goals\\.months\\.savedHint 80${EUR}`))
    const objective = within(dialog).getByRole('textbox', { name: 'goals.months.objectiveField' })
    expect(objective).toHaveValue('')
    expect(objective).toHaveAccessibleDescription(new RegExp(`goals\\.months\\.objectiveHint 78,25${EUR}`))
  })

  it('saves only what changed, and goes back to the computed amount for a field left empty', async () => {
    renderMonths()
    const dialog = await openMonth('Juillet 2026')

    fireEvent.change(within(dialog).getByRole('textbox', { name: 'goals.months.savedField' }), { target: { value: '' } })
    fireEvent.change(within(dialog).getByRole('textbox', { name: 'goals.months.objectiveField' }), { target: { value: '60,5' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(hooks.deleteManual).toHaveBeenCalledWith({ id: 7, ym: '2026-07' })
    expect(hooks.setOverride).toHaveBeenCalledWith({ id: 7, ym: '2026-07', amount: 60.5 })
    expect(hooks.setManual).not.toHaveBeenCalled()
    expect(hooks.deleteOverride).not.toHaveBeenCalled()
  })

  it('sends nothing when nothing changed', async () => {
    renderMonths()
    const dialog = await openMonth('Juillet 2026')

    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    for (const fn of [hooks.setOverride, hooks.deleteOverride, hooks.setManual, hooks.deleteManual]) {
      expect(fn).not.toHaveBeenCalled()
    }
  })

  it('says under the field what is wrong with an amount, and sends nothing', async () => {
    renderMonths()
    const dialog = await openMonth('Juin 2026')

    const saved = within(dialog).getByRole('textbox', { name: 'goals.months.savedField' })
    fireEvent.change(saved, { target: { value: '-5' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))

    expect(await within(dialog).findByText('goals.months.amountInvalid')).toBeInTheDocument()
    expect(saved).toHaveAttribute('aria-invalid', 'true')
    expect(hooks.setManual).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })

  it('keeps the month open with the server\'s refusal', async () => {
    hooks.setOverride.mockRejectedValueOnce(Object.assign(new Error('Boom'), { response: { status: 500 } }))
    renderMonths()
    const dialog = await openMonth('Juin 2026')

    fireEvent.change(within(dialog).getByRole('textbox', { name: 'goals.months.objectiveField' }), { target: { value: '30' } })
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))

    expect(await within(dialog).findByText('common.errors.serverError')).toBeInTheDocument()
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })

  it('asks only for the objective of a month to come', async () => {
    renderMonths()
    const dialog = await openMonth('Septembre 2026')

    expect(within(dialog).queryByRole('textbox', { name: 'goals.months.savedField' })).not.toBeInTheDocument()
    expect(within(dialog).getByRole('textbox', { name: 'goals.months.objectiveField' })).toHaveValue('50')
  })

  it('adds the month or the twelve months before the goal', () => {
    renderMonths()

    fireEvent.click(screen.getByRole('button', { name: 'goals.months.addMonth' }))
    fireEvent.click(screen.getByRole('button', { name: 'goals.months.addYear' }))
    expect(hooks.extendMonth).toHaveBeenCalledWith(7)
    expect(hooks.extendYear).toHaveBeenCalledWith(7)
  })
})
