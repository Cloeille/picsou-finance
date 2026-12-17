import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { GoalProgress } from '@/types/api'

const hooks = vi.hoisted(() => ({
  useGoal: vi.fn(),
  useDeleteGoal: vi.fn(),
  useHistory: vi.fn(),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { name?: string }) => (opts?.name ? `${key}:${opts.name}` : key),
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

vi.mock('@/features/goals/hooks', () => ({
  useGoal: hooks.useGoal,
  useDeleteGoal: hooks.useDeleteGoal,
}))

vi.mock('@/features/history/hooks', () => ({
  useHistory: hooks.useHistory,
}))

vi.mock('@/components/shared/NetWorthChart', () => ({
  NetWorthChart: ({ totalLabel, ranges }: { totalLabel?: string; ranges?: string[] }) => (
    <div data-testid="goal-chart" data-ranges={ranges?.join(',') ?? ''}>{totalLabel}</div>
  ),
}))

vi.mock('./GoalCalendarPage', () => ({
  GoalCalendarSection: ({ goalId }: { goalId: number }) => (
    <div data-testid="goal-calendar-section">{goalId}</div>
  ),
}))

const { GoalDetailPage } = await import('./GoalDetailPage')

const savingsGoal: GoalProgress = {
  id: 2,
  name: 'Apport immobilier',
  type: 'SAVINGS_TARGET',
  createdAt: '2026-01-01T00:00:00Z',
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

function LocationProbe() {
  const loc = useLocation()
  return <div data-testid="location-probe">{`${loc.pathname}${loc.search}`}</div>
}

function renderRoute(initialEntry: string | { pathname: string; search?: string; state?: unknown }, initialTab?: 'overview' | 'calendar') {
  return render(
    <MemoryRouter initialEntries={[initialEntry]}>
      <Routes>
        <Route path="/goals/:id" element={<GoalDetailPage initialTab={initialTab} />} />
        <Route path="/goals/:id/calendar" element={<GoalDetailPage initialTab="calendar" />} />
        <Route path="/goals" element={<LocationProbe />} />
        <Route path="/accounts/:id" element={<LocationProbe />} />
      </Routes>
    </MemoryRouter>,
  )
}

describe('GoalDetailPage', () => {
  beforeEach(() => {
    hooks.useGoal.mockReturnValue({ data: savingsGoal, isLoading: false, isError: false, error: null, refetch: vi.fn() })
    hooks.useHistory.mockReturnValue({
      data: [{ date: '2026-01-01', total: 4000 }, { date: '2026-02-01', total: 5000 }],
      isLoading: false,
    })
    hooks.useDeleteGoal.mockReturnValue({ mutateAsync: vi.fn().mockResolvedValue(undefined), isPending: false })
  })

  it('renders goal overview with pacing stats, chart, and clickable linked accounts', () => {
    renderRoute('/goals/2')

    expect(screen.getByRole('heading', { level: 1 })).toHaveTextContent('Apport immobilier')
    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/goals')
    expect(screen.getByTestId('goal-chart')).toHaveTextContent('goals.currentTotal')
    expect(screen.getByTestId('goal-chart').getAttribute('data-ranges')).not.toContain('24H')
    expect(hooks.useHistory).toHaveBeenCalledWith([10], 1200)
    expect(screen.getByText('goals.monthsLeft')).toBeInTheDocument()
    expect(screen.getByText('15')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /Livret A/ })).toHaveAttribute('href', '/accounts/10')
  })

  it('opens directly on the calendar tab on /goals/:id/calendar or ?tab=calendar', () => {
    const first = renderRoute('/goals/2/calendar')
    expect(screen.getByTestId('goal-calendar-section')).toHaveTextContent('2')
    first.unmount()

    renderRoute('/goals/2?tab=calendar')
    expect(screen.getByTestId('goal-calendar-section')).toHaveTextContent('2')
  })

  it('confirms deletion with goal name, redirects to /goals on success, and surfaces errors on failure', async () => {
    const mutateAsync = vi.fn().mockRejectedValueOnce(new Error('Boom')).mockResolvedValueOnce(undefined)
    hooks.useDeleteGoal.mockReturnValue({ mutateAsync, isPending: false })

    renderRoute('/goals/2')

    const actionsBtn = screen.getByRole('button', { name: 'common.actions' })
    fireEvent.pointerDown(actionsBtn, { button: 0, ctrlKey: false })
    fireEvent.click(actionsBtn)
    fireEvent.click(await screen.findByRole('menuitem', { name: 'common.delete' }))

    const dialog = screen.getByRole('alertdialog')
    expect(within(dialog).getByText('goals.deleteGoalConfirm:Apport immobilier')).toBeInTheDocument()

    // First click rejects -> stays open and displays error
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(within(dialog).getByRole('alert')).toBeInTheDocument())

    // Second click resolves -> navigates back to /goals
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.delete' }))
    await waitFor(() => expect(screen.getByTestId('location-probe')).toHaveTextContent('/goals'))
  })

  it('shows not-found state with back link on invalid route id', () => {
    renderRoute('/goals/invalid')
    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/goals')
    expect(screen.getByText('common.notFound')).toBeInTheDocument()
  })

  it('preserves location.state.from on BackLink when switching between Overview and Calendar tabs', () => {
    renderRoute({ pathname: '/goals/2', state: { from: '/' } })

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/')
    fireEvent.mouseDown(screen.getByRole('tab', { name: 'goals.calendar' }))
    fireEvent.click(screen.getByRole('tab', { name: 'goals.calendar' }))

    expect(screen.getByTestId('goal-calendar-section')).toHaveTextContent('2')
    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/')
  })

  it('omits savings pacing stats and calendar tab for RECURRING_INVESTMENT goals', () => {
    hooks.useGoal.mockReturnValue({
      data: {
        ...savingsGoal,
        type: 'RECURRING_INVESTMENT',
        targetAmount: null,
        deadline: null,
        percentComplete: null,
        monthlyNeeded: null,
        avgMonthlyContribution: null,
        monthsLeft: 0,
        monthlyAmount: 300,
      },
      isLoading: false,
      isError: false,
      error: null,
      refetch: vi.fn(),
    })

    renderRoute('/goals/2')

    expect(screen.getByText('goals.monthlyAmount')).toBeInTheDocument()
    expect(screen.queryByRole('tab', { name: 'goals.calendar' })).not.toBeInTheDocument()
    expect(screen.queryByText('goals.monthsLeft')).not.toBeInTheDocument()
    expect(screen.queryByText('goals.monthlyNeeded')).not.toBeInTheDocument()
  })

  it('does not redirect back to /goals when the user navigates away during deletion', async () => {
    let resolveDelete: (() => void) | undefined
    const mutateAsync = vi.fn().mockImplementation(
      () => new Promise<void>((resolve) => {
        resolveDelete = resolve
      }),
    )
    hooks.useDeleteGoal.mockReturnValue({ mutateAsync, isPending: false })

    renderRoute('/goals/2')

    fireEvent.pointerDown(screen.getByRole('button', { name: 'common.actions' }))
    const deleteItem = await screen.findByRole('menuitem', { name: 'common.delete' })
    fireEvent.click(deleteItem)

    const dialog = await screen.findByRole('alertdialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.delete' }))
    expect(mutateAsync).toHaveBeenCalledWith(2)

    // Navigate away to another page before deletion resolves
    fireEvent.click(screen.getByRole('link', { name: /Livret A/, hidden: true }))
    await waitFor(() => expect(screen.getByTestId('location-probe')).toHaveTextContent('/accounts/10'))

    resolveDelete?.()
    await Promise.resolve()
    await Promise.resolve()
    expect(screen.getByTestId('location-probe')).toHaveTextContent('/accounts/10')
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
