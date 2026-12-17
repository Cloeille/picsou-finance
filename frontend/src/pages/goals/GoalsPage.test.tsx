import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import type { GoalProgress } from '@/types/api'

beforeAll(() => {
  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    value: vi.fn().mockImplementation((query: string) => ({
      matches: false,
      media: query,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })),
  })
})

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { name?: string }) => (opts?.name ? `${key}:${opts.name}` : key),
    i18n: { resolvedLanguage: 'en', language: 'en' },
  }),
}))

const behindGoal: GoalProgress = {
  id: 1,
  name: 'New car',
  type: 'SAVINGS_TARGET',
  createdAt: '2026-01-01T00:00:00Z',
  historyStartMonth: null,
  accounts: [],
  currentTotal: 1000,
  targetAmount: 10000,
  deadline: '2027-12-31',
  percentComplete: 10,
  monthlyNeeded: 600,
  avgMonthlyContribution: -3,
  surplus: null,
  monthsLeft: 15,
  isOnTrack: false,
  monthlyAmount: null,
  expectedReturn: null,
  startDate: null,
  endDate: null,
  allocations: [],
}

const defaultAccounts = [
  {
    id: 2,
    name: 'PEA Synthetic',
    type: 'PEA',
    color: '#6366f1',
    currentBalanceEur: 5000,
  },
]

// Dates far from any real "today", so the plan statuses below hold whatever day the suite runs.
const runningPlan: GoalProgress = {
  ...behindGoal,
  id: 3,
  name: 'Monthly ETF',
  type: 'RECURRING_INVESTMENT',
  targetAmount: null,
  deadline: null,
  percentComplete: null,
  monthlyNeeded: null,
  avgMonthlyContribution: null,
  monthlyAmount: 150,
  startDate: '2000-01-01',
  endDate: '2999-12-01',
}

const endedPlan: GoalProgress = {
  ...runningPlan,
  id: 4,
  name: 'Old PEA plan',
  monthlyAmount: 200,
  startDate: '2019-11-29',
  endDate: '2019-11-30',
}

const goalsData = vi.fn<() => GoalProgress[]>()
const useAccounts = vi.fn<() => { data: typeof defaultAccounts | undefined }>()
const allocationPicker = vi.fn()
const mutation = { mutate: vi.fn(), mutateAsync: vi.fn(), isPending: false }

vi.mock('@/features/goals/hooks', () => ({
  useGoals: () => ({ data: goalsData(), isLoading: false, isError: false, refetch: vi.fn() }),
  useCreateGoal: () => mutation,
  useUpdateGoal: () => mutation,
  useDeleteGoal: () => mutation,
}))
vi.mock('@/features/accounts/hooks', () => ({
  useAccounts: () => useAccounts(),
}))
vi.mock('@/features/profile/hooks', () => ({ useMemberProfile: () => ({ data: undefined }) }))
vi.mock('./SavingsRateSummary', () => ({ SavingsRateSummary: () => null }))
vi.mock('./AllocationPicker', () => ({
  AllocationPicker: (props: { accountId: number | null }) => {
    allocationPicker(props)
    return null
  },
}))

const { GoalsPage } = await import('./GoalsPage')

describe('GoalsPage goal cards', () => {
  beforeEach(() => {
    useAccounts.mockReturnValue({ data: defaultAccounts })
    goalsData.mockReturnValue([behindGoal])
    allocationPicker.mockClear()
  })

  it('shows the goal summary without pacing figures or an on-track/behind tag', () => {
    render(<MemoryRouter><GoalsPage /></MemoryRouter>)

    const link = screen.getByRole('link', { name: 'New car' })
    const card = link.closest('[data-slot="card"]') as HTMLElement
    expect(within(card).getByText('New car')).toBeInTheDocument()
    expect(within(card).getByText(/1[,\s\u202f]000/)).toBeInTheDocument()
    expect(within(card).getByRole('progressbar')).toBeInTheDocument()
    expect(within(card).getByText(/10% dashboard\.achieved/)).toBeInTheDocument()
    expect(within(card).getByText(/10[,\s\u202f]000/)).toBeInTheDocument()
    expect(within(card).queryByText(/goals\.(behind|onTrack|waiting)/)).not.toBeInTheDocument()
    expect(within(card).queryByText('goals.monthsLeft')).not.toBeInTheDocument()
    expect(within(card).queryByText('goals.monthlyNeeded')).not.toBeInTheDocument()
    expect(within(card).queryByText('goals.avgContribution')).not.toBeInTheDocument()
  })

  it('links each savings goal card to /goals/:id without nesting interactive buttons', () => {
    function LocationProbe() {
      const loc = useLocation()
      return <div data-testid="location-probe">{loc.pathname}</div>
    }
    render(
      <MemoryRouter initialEntries={['/goals']}>
        <Routes>
          <Route path="/goals" element={<GoalsPage />} />
          <Route path="/goals/:id" element={<LocationProbe />} />
        </Routes>
      </MemoryRouter>,
    )

    const link = screen.getByRole('link', { name: 'New car' })
    expect(link).toHaveAttribute('href', '/goals/1')
    fireEvent.click(link)
    expect(screen.getByTestId('location-probe')).toHaveTextContent('/goals/1')
  })

  it('exposes Calendar, Edit, and Delete in the GoalCard actions menu with a named delete confirmation', async () => {
    render(<MemoryRouter><GoalsPage /></MemoryRouter>)

    const actionsBtn = screen.getByRole('button', { name: 'common.actions' })
    fireEvent.pointerDown(actionsBtn, { button: 0, ctrlKey: false })
    fireEvent.click(actionsBtn)

    expect(await screen.findByRole('menuitem', { name: 'goals.viewCalendar' })).toBeInTheDocument()
    expect(screen.getByRole('menuitem', { name: 'common.edit' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.delete' }))

    const confirm = screen.getByRole('alertdialog')
    expect(within(confirm).getByText('goals.deleteGoal')).toBeInTheDocument()
    expect(within(confirm).getByText('goals.deleteGoalConfirm:New car')).toBeInTheDocument()
  })

  it('returns to the originating goal detail route when closing an edit opened with returnTo state', () => {
    function LocationProbe() {
      const loc = useLocation()
      return <div data-testid="location-probe">{`${loc.pathname}${loc.search}`}</div>
    }
    render(
      <MemoryRouter
        initialEntries={[
          { pathname: '/goals', search: '?edit=1', state: { returnTo: '/goals/1?tab=calendar' } },
        ]}
      >
        <Routes>
          <Route path="/goals" element={<GoalsPage />} />
          <Route path="/goals/:id" element={<LocationProbe />} />
        </Routes>
      </MemoryRouter>,
    )

    fireEvent.click(screen.getByRole('button', { name: 'common.cancel' }))
    expect(screen.getByTestId('location-probe')).toHaveTextContent('/goals/1?tab=calendar')
  })

  it('opens a prefilled recurring investment creation dialog from query parameters', () => {
    render(
      <MemoryRouter initialEntries={['/goals?create=recurring&amount=200&accountId=2']}>
        <GoalsPage />
      </MemoryRouter>,
    )

    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByLabelText('goals.monthlyAmount')).toHaveValue('200')
    const accountCheckbox = within(dialog).getByRole('checkbox', { name: /PEA Synthetic/ })
    expect(accountCheckbox).toBeChecked()
    expect(within(dialog).getByRole('button', { name: 'common.save' })).toBeEnabled()
    expect(allocationPicker).toHaveBeenLastCalledWith(expect.objectContaining({ accountId: 2 }))
  })

  it('drops an unknown accountId from URL prefill so AllocationPicker stays idle and Save stays disabled', () => {
    render(
      <MemoryRouter initialEntries={['/goals?create=recurring&amount=200&accountId=999']}>
        <GoalsPage />
      </MemoryRouter>,
    )

    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByLabelText('goals.monthlyAmount')).toHaveValue('200')
    expect(within(dialog).getByRole('checkbox', { name: /PEA Synthetic/ })).not.toBeChecked()
    expect(within(dialog).getByRole('button', { name: 'common.save' })).toBeDisabled()
    expect(allocationPicker).toHaveBeenLastCalledWith(expect.objectContaining({ accountId: null }))
  })

  it('ignores invalid query parameters and keeps prefilled accountId empty until accounts load', () => {
    useAccounts.mockReturnValue({ data: undefined })

    render(
      <MemoryRouter initialEntries={['/goals?create=recurring&amount=999999999&accountId=2']}>
        <GoalsPage />
      </MemoryRouter>,
    )

    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByLabelText('goals.monthlyAmount')).toHaveValue('')
    expect(within(dialog).getByRole('button', { name: 'common.save' })).toBeDisabled()
    expect(allocationPicker).toHaveBeenLastCalledWith(expect.objectContaining({ accountId: null }))
  })
})

describe('GoalsPage recurring plans', () => {
  beforeEach(() => {
    useAccounts.mockReturnValue({ data: defaultAccounts })
    goalsData.mockReturnValue([endedPlan, runningPlan])
  })

  // A plan past its end date pays nothing and drops out of the projection; before, its card looked
  // like a running one, so the member created a second plan for the same money.
  it('says a plan has ended and lists it after the running ones', () => {
    render(<MemoryRouter><GoalsPage /></MemoryRouter>)

    const names = screen.getAllByText(/Monthly ETF|Old PEA plan/).map((el) => el.textContent)
    expect(names).toEqual(['Monthly ETF', 'Old PEA plan'])
    expect(screen.getByText('goals.planStatus.ended')).toBeInTheDocument()
    expect(screen.getByText('goals.endedOn')).toBeInTheDocument()
    expect(screen.getByText('goals.endedHint')).toBeInTheDocument()
  })

  it('shows how far through its schedule a dated running plan is', () => {
    render(<MemoryRouter><GoalsPage /></MemoryRouter>)

    expect(screen.getByRole('progressbar', { name: 'goals.schedule' })).toBeInTheDocument()
    expect(screen.getByText('goals.until')).toBeInTheDocument()
  })

  it('opens the plan named by ?edit= and warns that its end date has passed', () => {
    render(
      <MemoryRouter initialEntries={['/goals?edit=4']}>
        <GoalsPage />
      </MemoryRouter>,
    )

    const dialog = screen.getByRole('dialog')
    expect(within(dialog).getByLabelText('goals.title')).toHaveValue('Old PEA plan')
    expect(within(dialog).getByText('goals.endDatePast')).toBeInTheDocument()
  })

  it('shows an error alert inside the form dialog when saving a goal fails', async () => {
    const editableGoal: GoalProgress = {
      ...behindGoal,
      accounts: [{ id: 2, name: 'PEA Synthetic', type: 'PEA', color: '#6366f1', currentBalanceEur: 5000 } as GoalProgress['accounts'][number]],
    }
    goalsData.mockReturnValue([editableGoal])
    mutation.mutateAsync.mockRejectedValueOnce(new Error('Goal update failed'))

    render(
      <MemoryRouter initialEntries={['/goals?edit=1']}>
        <GoalsPage />
      </MemoryRouter>,
    )

    const dialog = screen.getByRole('dialog')
    fireEvent.click(within(dialog).getByRole('button', { name: 'common.save' }))

    const alert = await within(dialog).findByRole('alert')
    expect(alert).toHaveTextContent('Goal update failed')
    expect(screen.getByRole('dialog')).toBeInTheDocument()
  })

  it('ignores a late failure from a dismissed form when another form is opened', async () => {
    const editableGoal: GoalProgress = {
      ...behindGoal,
      accounts: [{ id: 2, name: 'PEA Synthetic', type: 'PEA', color: '#6366f1', currentBalanceEur: 5000 } as GoalProgress['accounts'][number]],
    }
    goalsData.mockReturnValue([editableGoal])
    let rejectSave: ((err: Error) => void) | undefined
    mutation.mutateAsync.mockImplementationOnce(
      () => new Promise<void>((_, reject) => {
        rejectSave = reject
      }),
    )

    render(
      <MemoryRouter initialEntries={['/goals?edit=1']}>
        <GoalsPage />
      </MemoryRouter>,
    )

    const editDialog = screen.getByRole('dialog')
    fireEvent.click(within(editDialog).getByRole('button', { name: 'common.save' }))
    fireEvent.click(within(editDialog).getByRole('button', { name: 'common.cancel' }))

    // Open a new create dialog before the dismissed submission rejects.
    fireEvent.click(screen.getByRole('button', { name: 'goals.addGoal' }))
    const createDialog = screen.getByRole('dialog')

    rejectSave?.(new Error('Stale failure'))
    await Promise.resolve()
    await Promise.resolve()
    expect(within(createDialog).queryByRole('alert')).not.toBeInTheDocument()
  })
})
