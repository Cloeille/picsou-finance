import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { GoalMonthEntry, GoalProgress } from '@/types/api'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const goal = {
  id: 2,
  type: 'SAVINGS_TARGET',
  name: 'Apport immobilier',
  monthlyNeeded: 1373.33,
} as GoalProgress

function month(yearMonth: string, effective: number | null): GoalMonthEntry {
  return { yearMonth, objective: 1373.33, actual: effective, manualActual: null, override: null, effective }
}

const months: GoalMonthEntry[] = [
  month('2026-08', 1373.33),
  month('2026-09', 984.72),
  month('2026-10', 1490),
  month('2026-11', null),
]

const hooks = vi.hoisted(() => ({
  useGoal: vi.fn(),
  useGoalMonths: vi.fn(),
  useSetMonthOverride: vi.fn(),
  useDeleteMonthOverride: vi.fn(),
}))

const mutation = () => ({ mutate: vi.fn(), reset: vi.fn(), isPending: false })

vi.mock('@/features/goals/hooks', () => ({
  useGoal: hooks.useGoal,
  useGoalMonths: hooks.useGoalMonths,
  useSetMonthOverride: hooks.useSetMonthOverride,
  useDeleteMonthOverride: hooks.useDeleteMonthOverride,
  useSetManualContribution: mutation,
  useDeleteManualContribution: mutation,
  useExtendGoalHistory: mutation,
  useExtendGoalHistoryByMonth: mutation,
}))

const { GoalCalendarPage } = await import('./GoalCalendarPage')

const scrolledIntoView: Element[] = []

beforeEach(() => {
  hooks.useGoal.mockReturnValue({ data: goal, isLoading: false, error: null })
  hooks.useSetMonthOverride.mockReturnValue(mutation())
  hooks.useDeleteMonthOverride.mockReturnValue(mutation())
  hooks.useGoalMonths.mockReturnValue({ data: months, isLoading: false })
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date(2026, 9, 31, 12))
  window.matchMedia = vi.fn().mockReturnValue({
    matches: true,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  })
  Element.prototype.scrollIntoView = function (this: Element) {
    scrolledIntoView.push(this)
  }
})

afterEach(() => {
  vi.useRealTimers()
  scrolledIntoView.length = 0
})

function renderPage() {
  return render(
    <MemoryRouter initialEntries={['/goals/2/calendar']}>
      <Routes>
        <Route path="/goals/:id/calendar" element={<GoalCalendarPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

function monthButton(label: string): HTMLElement {
  return screen.getAllByRole('button').find((b) => b.textContent?.startsWith(label))!
}

describe('GoalCalendarPage year grid', () => {
  it('titles the page with the goal name rather than a sentence built around it', () => {
    renderPage()

    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent(/^Apport immobilier$/)
    expect(screen.getByText('goals.calendar')).toBeInTheDocument()
  })

  it('writes every ring amount and localized objective in whole euros, never abbreviating obj. or mixing in thousands', () => {
    renderPage()

    const september = monthButton('Septembre')
    expect(september).toHaveTextContent(/985\s/)
    expect(september).toHaveTextContent(/72\s%/)
    expect(september).toHaveTextContent(/goals\.objectiveShort\s+1\s373\s/)
    expect(september).not.toHaveTextContent(/obj\./i)

    const october = monthButton('Octobre')
    expect(october).toHaveTextContent(/1\s490\s/)
    expect(october).toHaveTextContent(/\+8\s%/)
    expect(october).toHaveTextContent(/goals\.objectiveShort\s+1\s373\s/)
    expect(october).not.toHaveTextContent(/obj\./i)

    for (const label of ['Août', 'Septembre', 'Octobre']) {
      expect(monthButton(label).textContent).not.toMatch(/\bk\b|,\d/)
    }
  })

  it('scrolls the current month into view', () => {
    renderPage()

    const october = monthButton('Octobre')
    expect(october).toHaveAttribute('aria-current', 'date')
    expect(scrolledIntoView).toContain(october)
  })

  it('explains progress and overshoot percentages in a legend', () => {
    renderPage()

    const legend = screen.getByText('goals.legendProgress').parentElement!
    expect(within(legend).getByText('goals.legendOvershoot')).toBeInTheDocument()
  })

  it('uses primary ink for achieved percentages and separates the overshoot arc from the base ring', () => {
    renderPage()

    const october = monthButton('Octobre')
    const pctLabel = within(october).getByText(/\+8\s%/)
    // jsdom 31 resolves var() in computed styles, so read the inline declaration.
    expect(pctLabel.style.color).toBe('var(--primary)')

    const circles = october.querySelectorAll('svg circle')
    expect(circles).toHaveLength(3)
    expect(circles[1]).toHaveAttribute('stroke', 'var(--chart-4)')
    expect(circles[2]).toHaveAttribute('stroke', 'var(--foreground)')
  })

  it('avoids rendering a stray rounded cap dot when a month is at 0% and uses AA destructive ink', () => {
    hooks.useGoalMonths.mockReturnValue({
      data: [month('2026-10', 0)],
      isLoading: false,
    })
    renderPage()

    const october = monthButton('Octobre')
    const circles = october.querySelectorAll('svg circle')
    expect(circles).toHaveLength(2)
    expect(circles[1]).toHaveAttribute('stroke-linecap', 'butt')
    expect(within(october).getByText(/0\s%/).style.color).toBe('var(--destructive)')
  })

  it('treats negative savings on a zero-objective month as 0% rather than achieved', () => {
    hooks.useGoalMonths.mockReturnValue({
      data: [
        { yearMonth: '2026-10', objective: 0, actual: -200, manualActual: null, override: 0, effective: -200 },
      ],
      isLoading: false,
    })
    renderPage()

    const october = monthButton('Octobre')
    const pctLabel = within(october).getByText(/0\s%/)
    expect(pctLabel.style.color).toBe('var(--destructive)')
    expect(october.querySelectorAll('svg circle')[1]).toHaveAttribute('stroke-linecap', 'butt')
  })

  it('renders full month names and monthly objectives on future months in calendar view without ellipsis noise', () => {
    renderPage()

    const calendarTab = screen.getByRole('tab', { name: 'goals.viewCalendar' })
    fireEvent.mouseDown(calendarTab)
    fireEvent.click(calendarTab)

    const november = monthButton('Novembre')
    expect(november).toHaveTextContent(/goals\.objectiveShort\s+1\s373,33\s/)
    expect(november).not.toHaveTextContent('···')

    const october = monthButton('Octobre')
    expect(october).toHaveAttribute('aria-current', 'date')
    expect(october).toHaveTextContent(/1\s490,00\s/)
    expect(october).toHaveTextContent(/goals\.objectiveShort\s+1\s373,33\s/)
  })

  it('shows both saved and objective amounts in timeline view', () => {
    renderPage()

    const timelineTab = screen.getByRole('tab', { name: 'goals.viewTimeline' })
    fireEvent.mouseDown(timelineTab)
    fireEvent.click(timelineTab)

    const october = monthButton('Octobre 2026')
    expect(october).toHaveAttribute('aria-current', 'date')
    expect(october).toHaveTextContent(/1\s490,00\s/)
    expect(october).toHaveTextContent('goals.objectiveShort')
    expect(october).toHaveTextContent(/1\s373,33\s/)
    const track = october.querySelector('.h-2.w-full.shrink-0')
    expect(track).not.toBeNull()
  })

  it('links back to /goals with common.back in loaded, loading, and error states', () => {
    const view = renderPage()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/goals')
    expect(screen.queryByRole('button', { name: 'goals.title' })).not.toBeInTheDocument()
    view.unmount()

    hooks.useGoal.mockReturnValue({ data: undefined, isLoading: true, error: null })
    const loadingView = renderPage()
    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/goals')
    loadingView.unmount()

    hooks.useGoal.mockReturnValue({ data: undefined, isLoading: false, error: new Error('Not found') })
    renderPage()
    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/goals')
    expect(screen.getByText('Not found')).toBeInTheDocument()
  })

  it('resets the side panel override input when switching to another month on desktop', () => {
    hooks.useGoalMonths.mockReturnValue({
      data: [
        { yearMonth: '2026-08', objective: 1000, actual: 1000, manualActual: null, override: 500, effective: 1000 },
        { yearMonth: '2026-09', objective: 1000, actual: 900, manualActual: null, override: 800, effective: 900 },
      ],
      isLoading: false,
    })
    renderPage()

    fireEvent.click(monthButton('Août'))
    expect(screen.getByDisplayValue('500')).toBeInTheDocument()

    fireEvent.click(monthButton('Septembre'))
    expect(screen.getByDisplayValue('800')).toBeInTheDocument()
    expect(screen.queryByDisplayValue('500')).not.toBeInTheDocument()
  })

  it('rejects non-finite override amounts, surfaces save mutation errors, and clears sibling mutation errors', () => {
    const setOverrideMutate = vi.fn()
    const setOverrideReset = vi.fn()
    const deleteOverrideMutate = vi.fn()
    const deleteOverrideReset = vi.fn()
    hooks.useSetMonthOverride.mockReturnValue({
      mutate: setOverrideMutate,
      reset: setOverrideReset,
      isPending: false,
      error: new Error('Override failed'),
    })
    hooks.useDeleteMonthOverride.mockReturnValue({
      mutate: deleteOverrideMutate,
      reset: deleteOverrideReset,
      isPending: false,
      error: null,
    })
    hooks.useGoalMonths.mockReturnValue({
      data: [
        { yearMonth: '2026-08', objective: 1000, actual: 1000, manualActual: null, override: 500, effective: 1000 },
      ],
      isLoading: false,
    })
    renderPage()

    fireEvent.click(monthButton('Août'))
    expect(screen.getByRole('alert')).toHaveTextContent('Override failed')

    // Resetting clears any stale error from the sibling save mutation.
    fireEvent.click(screen.getByRole('button', { name: 'goals.resetOverride' }))
    expect(setOverrideReset).toHaveBeenCalledTimes(1)
    expect(deleteOverrideMutate).toHaveBeenCalledWith({ id: 2, ym: '2026-08' })

    // Non-finite amount is blocked before calling mutate.
    fireEvent.change(screen.getByDisplayValue('500'), { target: { value: '9'.repeat(400) } })
    fireEvent.click(screen.getByRole('button', { name: 'goals.saveOverride' }))
    expect(setOverrideMutate).not.toHaveBeenCalled()

    // Valid save clears any stale error from the sibling delete mutation.
    deleteOverrideReset.mockClear()
    fireEvent.change(screen.getByDisplayValue('9'.repeat(400)), { target: { value: '600' } })
    fireEvent.click(screen.getByRole('button', { name: 'goals.saveOverride' }))
    expect(deleteOverrideReset).toHaveBeenCalled()
    expect(setOverrideMutate).toHaveBeenCalledWith({ id: 2, ym: '2026-08', amount: 600 })
  })
})
