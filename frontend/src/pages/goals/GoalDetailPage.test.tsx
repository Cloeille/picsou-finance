import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ValueChartProps } from '@/components/shared/ValueChart'
import type { GoalProgress } from '@/types/api'

const hooks = vi.hoisted(() => ({
  useGoal: vi.fn(),
  useDeleteGoal: vi.fn(),
  useHistory: vi.fn(),
  chart: { props: null as ValueChartProps | null },
}))

// The values are kept in the rendered key, so a sentence is checked with the figures it carries.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' | ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/features/goals/hooks', () => ({
  useGoal: hooks.useGoal,
  useDeleteGoal: hooks.useDeleteGoal,
}))

vi.mock('@/features/history/hooks', () => ({
  useHistory: hooks.useHistory,
}))

// Recharts does not lay out in jsdom: the chart is checked by what the page hands it.
vi.mock('@/components/shared/ValueChart', () => ({
  ValueChart: (props: ValueChartProps) => {
    hooks.chart.props = props
    return <div data-testid="goal-chart">{props.label}</div>
  },
}))

// The months have their own tests; here, only where they sit and whether the page reaches them.
vi.mock('./GoalMonths', () => ({
  GoalMonthsSection: ({ goal }: { goal: GoalProgress }) => (
    <section data-testid="goal-months-section">
      <h2 id="goal-months" tabIndex={-1}>months {goal.id}</h2>
    </section>
  ),
}))

const { GoalDetailPage } = await import('./GoalDetailPage')

const EUR = '\\s\\u20ac'

const savingsGoal: GoalProgress = {
  id: 2,
  name: 'Apport immobilier',
  type: 'SAVINGS_TARGET',
  createdAt: '2026-01-10T00:00:00Z',
  historyStartMonth: null,
  accounts: [
    { id: 10, name: 'Livret A', type: 'SAVINGS', color: '#0B6B4F', currentBalanceEur: 5000 } as GoalProgress['accounts'][number],
  ],
  currentTotal: 5000,
  targetAmount: 20000,
  deadline: '2027-12-31',
  percentComplete: 25,
  monthlyNeeded: 1000,
  avgMonthlyContribution: 800,
  surplus: -200,
  monthsLeft: 15,
  isOnTrack: false,
  monthlyAmount: null,
  expectedReturn: null,
  startDate: null,
  endDate: null,
  allocations: [],
}

function mockGoal(partial: Partial<GoalProgress> = {}) {
  hooks.useGoal.mockReturnValue({
    data: { ...savingsGoal, ...partial },
    isLoading: false,
    isError: false,
    error: null,
    refetch: vi.fn(),
  })
}

function LocationProbe() {
  const loc = useLocation()
  return <div data-testid="location-probe">{`${loc.pathname}${loc.search}`}</div>
}

function renderRoute(initialEntry: string | { pathname: string; search?: string; state?: unknown }) {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <Routes>
        <Route path="/goals/:id" element={<GoalDetailPage />} />
        <Route path="/goals/:id/calendar" element={<GoalDetailPage initialSection="months" />} />
        <Route path="/goals" element={<LocationProbe />} />
        <Route path="/accounts/:id" element={<LocationProbe />} />
      </Routes>
    </MemoryRouter>,
  )
}

/** Astryx opens its menu on pointer down for a mouse and on click for the keyboard: both, as a click does. */
async function openDelete() {
  const button = screen.getByRole('button', { name: 'common.actionsFor Apport immobilier' })
  fireEvent.pointerDown(button, { button: 0, ctrlKey: false })
  fireEvent.click(button)
  fireEvent.click(await screen.findByRole('menuitem', { name: 'common.delete' }))
  return screen.findByRole('alertdialog')
}

const localMs = (iso: string) => new Date(`${iso}T00:00:00`).getTime()

describe('GoalDetailPage', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(2026, 7, 19, 12))
    // jsdom lays nothing out and has no scrollIntoView.
    Element.prototype.scrollIntoView = vi.fn()
    hooks.chart.props = null
    mockGoal()
    hooks.useHistory.mockReturnValue({
      data: [
        { date: '2025-11-30', total: 3000 },
        { date: '2026-01-31', total: 4000 },
        { date: '2026-07-31', total: 4900 },
      ],
      isLoading: false,
    })
    hooks.useDeleteGoal.mockReturnValue({ mutateAsync: vi.fn().mockResolvedValue(undefined), isPending: false })
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('puts the progress, the outlook and the months on one page, without tabs or periods to pick', () => {
    renderRoute('/goals/2')

    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Apport immobilier')
    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/goals')
    expect(screen.queryByRole('tab')).not.toBeInTheDocument()
    expect(screen.queryByRole('radio')).not.toBeInTheDocument()
    expect(screen.getByText('goals.card.state.late')).toBeInTheDocument()
    expect(screen.getByTestId('goal-months-section')).toHaveTextContent('months 2')
    expect(hooks.useHistory).toHaveBeenCalledWith([10], 1200)
  })

  it('says how much the pace leaves short of the target by the deadline month', () => {
    renderRoute('/goals/2')

    // 5 000 + 800 × 15 months = 17 000, 3 000 short of 20 000.
    expect(screen.getByText(new RegExp(
      `^goals\\.detail\\.outlookShort 17\\s000${EUR} \\| décembre 2027 \\| 3\\s000${EUR}$`,
    ))).toBeInTheDocument()
  })

  it('names the month the target is reached when the pace gets there first', () => {
    mockGoal({ avgMonthlyContribution: 1500, isOnTrack: true })
    renderRoute('/goals/2')

    // 15 000 left at 1 500 a month: ten months from August 2026.
    expect(screen.getByText(new RegExp(`^goals\\.detail\\.outlookReaches 20\\s000${EUR} \\| juin 2027$`))).toBeInTheDocument()
    expect(screen.getByText('goals.card.state.onTrack')).toBeInTheDocument()
  })

  it('draws the balance from the goal\'s first month, today\'s balance, and the pace to the deadline', () => {
    renderRoute('/goals/2')

    const props = hooks.chart.props!
    // November 2025 is before the goal: the curve starts in January 2026.
    expect(props.points.map((point) => point.t)).toEqual([
      localMs('2026-01-31'),
      localMs('2026-07-31'),
      localMs('2026-08-19'),
      localMs('2027-12-31'),
    ])
    // The curve ends on the balance the page states, where the pace line starts.
    expect(props.points[2]).toMatchObject({ total: 5000, forecast: 5000 })
    expect(props.points[3]).toMatchObject({ total: null, forecast: 17000 })
    expect(props.level).toMatchObject({ value: 20000 })
    expect(props.level?.label).toMatch(new RegExp(`^goals\\.detail\\.chartTarget 20\\s000${EUR}$`))
    expect(props.forecastLabel).toBe('goals.atCurrentPace')
    expect(props.marker).toEqual({ t: localMs('2026-08-19'), label: 'common.today' })
    expect(props.label).toBe('goals.detail.chartTotal')
  })

  it('starts the curve at the earlier month the history was extended to', () => {
    mockGoal({ historyStartMonth: '2025-11' })
    renderRoute('/goals/2')

    expect(hooks.chart.props!.points[0]).toMatchObject({ t: localMs('2025-11-30'), total: 3000 })
  })

  it('draws no pace line and says no outlook when nothing went in lately', () => {
    mockGoal({ avgMonthlyContribution: 0 })
    renderRoute('/goals/2')

    expect(screen.queryByText(/goals\.detail\.outlook/)).not.toBeInTheDocument()
    const props = hooks.chart.props!
    expect(props.forecastLabel).toBeUndefined()
    expect(props.points.some((point) => point.forecast != null)).toBe(false)
    // The deadline still ends the axis, so the time left shows.
    expect(props.points.at(-1)).toEqual({ t: localMs('2027-12-31'), total: null })
  })

  it('says the curve is still to come when no balance is known yet', () => {
    hooks.useHistory.mockReturnValue({ data: [], isLoading: false })
    renderRoute('/goals/2')

    expect(screen.queryByTestId('goal-chart')).not.toBeInTheDocument()
    expect(screen.getByText('goals.detail.noHistory')).toBeInTheDocument()
  })

  it('lists the included accounts, each opening its own page', () => {
    renderRoute('/goals/2')

    const link = screen.getByRole('link', { name: /Livret A/ })
    expect(link).toHaveAttribute('href', '/accounts/10')
    expect(link).toHaveTextContent(new RegExp(`5\\s000${EUR}`))
  })

  it.each(['/goals/2/calendar', '/goals/2?tab=calendar'])('takes %s straight to the months', (entry) => {
    renderRoute(entry)

    expect(document.activeElement).toHaveAttribute('id', 'goal-months')
    expect(Element.prototype.scrollIntoView).toHaveBeenCalledTimes(1)
  })

  it('stays at the top on the plain goal address', () => {
    renderRoute('/goals/2')

    expect(document.activeElement).not.toHaveAttribute('id', 'goal-months')
    expect(Element.prototype.scrollIntoView).not.toHaveBeenCalled()
  })

  it('confirms deletion with the goal name, shows a failure in the dialog, and returns to the list on success', async () => {
    const mutateAsync = vi.fn().mockRejectedValueOnce(new Error('Boom')).mockResolvedValueOnce(undefined)
    hooks.useDeleteGoal.mockReturnValue({ mutateAsync, isPending: false })
    renderRoute('/goals/2')

    const dialog = await openDelete()
    expect(within(dialog).getByText('goals.deleteGoalConfirm Apport immobilier')).toBeInTheDocument()

    fireEvent.click(within(dialog).getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(within(dialog).getByRole('alert')).toBeInTheDocument())

    fireEvent.click(within(dialog).getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(screen.getByTestId('location-probe')).toHaveTextContent(/^\/goals$/))
  })

  it('does not send the member back to the list when they left during the deletion', async () => {
    let resolveDelete: (() => void) | undefined
    const mutateAsync = vi.fn().mockImplementation(() => new Promise<void>((resolve) => { resolveDelete = resolve }))
    hooks.useDeleteGoal.mockReturnValue({ mutateAsync, isPending: false })
    renderRoute('/goals/2')

    const dialog = await openDelete()
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.delete' }))
    expect(mutateAsync).toHaveBeenCalledWith(2)

    fireEvent.click(screen.getByRole('link', { name: /Livret A/, hidden: true }))
    await waitFor(() => expect(screen.getByTestId('location-probe')).toHaveTextContent('/accounts/10'))

    resolveDelete?.()
    await Promise.resolve()
    await Promise.resolve()
    expect(screen.getByTestId('location-probe')).toHaveTextContent('/accounts/10')
  })

  it('shows the not-found state with its way back on an invalid id', () => {
    renderRoute('/goals/invalid')

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/goals')
    expect(screen.getByText('common.notFound')).toBeInTheDocument()
  })

  it('goes back where the member came from', () => {
    renderRoute({ pathname: '/goals/2', state: { from: '/' } })

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/')
  })

  it('shows a scheduled investment with its amount and its account\'s value, and no months', () => {
    mockGoal({
      type: 'RECURRING_INVESTMENT',
      targetAmount: null,
      deadline: null,
      percentComplete: null,
      monthlyNeeded: null,
      avgMonthlyContribution: null,
      monthsLeft: 0,
      monthlyAmount: 300,
      startDate: '2026-03-01',
    })
    renderRoute('/goals/2')

    expect(screen.getByText(new RegExp(`^300${EUR}$`))).toBeInTheDocument()
    expect(screen.queryByTestId('goal-months-section')).not.toBeInTheDocument()
    expect(screen.queryByText(/goals\.detail\.outlook/)).not.toBeInTheDocument()
    const props = hooks.chart.props!
    expect(props.label).toBe('goals.detail.planChartLabel Livret A')
    expect(props.level).toBeUndefined()
    // A plan's curve starts with its first payment, and has no deadline to run to.
    expect(props.points.map((point) => point.t)).toEqual([localMs('2026-07-31'), localMs('2026-08-19')])
    expect(props.marker).toBeUndefined()
  })

  it('replaces the history entry when opening edit so returning does not duplicate /goals/:id', () => {
    function GoalsProbe() {
      const loc = useLocation()
      const nav = useNavigate()
      return (
        <div>
          <div data-testid="edit-probe">{`${loc.pathname}${loc.search}`}</div>
          <button type="button" onClick={() => void nav(-1)}>go-back</button>
        </div>
      )
    }
    render(
      <MemoryRouter initialEntries={['/goals', '/goals/2']} initialIndex={1}>
        <Routes>
          <Route path="/goals/:id" element={<GoalDetailPage />} />
          <Route path="/goals" element={<GoalsProbe />} />
        </Routes>
      </MemoryRouter>,
    )

    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    expect(screen.getByTestId('edit-probe')).toHaveTextContent('/goals?edit=2')

    // Replacing index 1 keeps the stack at ['/goals', '/goals?edit=2'], so going back returns
    // to '/goals' rather than another '/goals/2' entry.
    fireEvent.click(screen.getByRole('button', { name: 'go-back' }))
    expect(screen.getByTestId('edit-probe')).toHaveTextContent(/^\/goals$/)
  })
})
