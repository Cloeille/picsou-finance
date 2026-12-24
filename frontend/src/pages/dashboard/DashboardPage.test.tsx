import '@testing-library/jest-dom/vitest'
import { QueryClientProvider } from '@tanstack/react-query'
import { dashboardApi } from '@/features/dashboard/api'
import { createQueryClient } from '@/lib/query-client'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { DashboardData, GoalProgress } from '@/types/api'
import { makeMoneyFormatter } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'
import { escapeRegExp } from '@/test/escape-regexp'
import { useAppStore } from '@/stores/app-store'

const allocationSpy = vi.hoisted(() => vi.fn())
const wealthChartSpy = vi.hoisted(() => vi.fn())
const favouritesSpy = vi.hoisted(() => vi.fn())
const syncModalSpy = vi.hoisted(() => vi.fn())
const addAccountModalSpy = vi.hoisted(() => vi.fn())

const hooks = vi.hoisted(() => ({
  useDashboard: vi.fn(),
  useHistory: vi.fn(),
  useBankSyncStatus: vi.fn(),
  useUncategorized: vi.fn(),
  useRecurring: vi.fn(),
  useMonthOutlook: vi.fn(),
}))

vi.mock('@/features/dashboard/hooks', () => ({ useDashboard: hooks.useDashboard }))
vi.mock('@/features/history/hooks', () => ({ useHistory: hooks.useHistory }))
vi.mock('@/features/sync/hooks', () => ({ useBankSyncStatus: hooks.useBankSyncStatus }))
vi.mock('@/features/budget/hooks', () => ({ useUncategorized: hooks.useUncategorized, useRecurring: hooks.useRecurring }))
vi.mock('@/pages/budget/month-outlook', () => ({ useMonthOutlook: hooks.useMonthOutlook }))
// Keys stand for the copy; interpolated values follow them, so a test can read both.
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key} ${Object.values(options).join(' ')}` : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))
vi.mock('@/components/shared/ValueChart', () => ({
  ValueChart: (props: { points: { t: number; total: number }[] }) => {
    wealthChartSpy(props)
    return <div data-testid="wealth-chart" />
  },
}))
vi.mock('./FavouriteAccounts', () => ({
  FavouriteAccounts: (props: { pnlFromDate?: string }) => {
    favouritesSpy(props)
    return null
  },
}))
vi.mock('./AllocationCard', () => ({
  AllocationCard: (props: unknown) => {
    allocationSpy(props)
    return null
  },
}))
vi.mock('@/components/shared/AddAccountModal', () => ({
  AddAccountModal: (props: { open: boolean }) => {
    addAccountModalSpy(props)
    return (
      <div data-testid="add-account-modal" data-open={String(props.open)}>
        <input aria-label="Account name" />
      </div>
    )
  },
}))
vi.mock('@/components/sync/SyncAllModal', () => ({
  SyncAllModal: (props: { open: boolean; onOpenChange: (o: boolean) => void; onActiveSyncChange?: (a: boolean) => void }) => {
    syncModalSpy(props)
    return (
      <div data-testid="sync-all-modal" data-open={String(props.open)}>
        <button type="button" onClick={() => props.onOpenChange(false)}>close-sync</button>
        <button type="button" onClick={() => props.onActiveSyncChange?.(true)}>start-sync</button>
        <button type="button" onClick={() => props.onActiveSyncChange?.(false)}>finish-sync</button>
      </div>
    )
  },
}))

const { DashboardPage } = await import('./DashboardPage')

// The figure as the page's own formatter prints it, symbol and no-break spaces included: the
// money guard keeps every currency symbol in the formatter, tests too.
const fr = makeMoneyFormatter({ hidden: false, locale: localeFromLanguage('fr') })
const eur = (value: number, maximumFractionDigits?: number) =>
  fr.amount(value, undefined, maximumFractionDigits === undefined ? undefined : { maximumFractionDigits })
// Intl separates groups and the currency with no-break spaces: match any space.
const amount = (text: string) => new RegExp(escapeRegExp(text).replace(/\s/g, '\\s'))

// Wednesday 16 December 2026, 10:00 local time.
const NOW = new Date(2026, 11, 16, 10)

const EMPTY: DashboardData = {
  totalNetWorth: 1200,
  totalLiabilities: 0,
  netWorthHistory: [],
  distribution: [],
  assets: [],
  liabilities: [],
  goalSummaries: [],
}

function goal(overrides: Partial<GoalProgress>): GoalProgress {
  return {
    id: 1,
    name: 'Emergency fund',
    type: 'SAVINGS_TARGET',
    createdAt: '2026-01-01T00:00:00Z',
    historyStartMonth: null,
    accounts: [],
    currentTotal: 3000,
    targetAmount: 10000,
    deadline: '2027-12-31',
    percentComplete: 30,
    monthlyNeeded: 500,
    avgMonthlyContribution: 400,
    surplus: -100,
    monthsLeft: 14,
    isOnTrack: true,
    monthlyAmount: null,
    expectedReturn: null,
    startDate: null,
    endDate: null,
    allocations: [],
    ...overrides,
  }
}

function serve(data: DashboardData) {
  hooks.useDashboard.mockReturnValue({ data, isLoading: false, isError: false, refetch: vi.fn() })
}

function renderDashboard() {
  return render(
    <MemoryRouter>
      <DashboardPage />
    </MemoryRouter>,
  )
}

const radio = (name: string) => screen.getByRole('radio', { name })

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(NOW)
  // jsdom has no matchMedia; Astryx's controls listen to it.
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }))
  serve(EMPTY)
  hooks.useHistory.mockReturnValue({ data: [] })
  hooks.useBankSyncStatus.mockReturnValue({ data: [] })
  hooks.useUncategorized.mockReturnValue({ data: [] })
  hooks.useRecurring.mockReturnValue({ data: [] })
  hooks.useMonthOutlook.mockReturnValue({ data: { income: 0, expense: 0, leftAtEnd: 0, to: '2026-12-31' }, isError: false })
  for (const spy of [allocationSpy, wealthChartSpy, favouritesSpy, syncModalSpy, addAccountModalSpy]) {
    spy.mockClear()
  }
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('DashboardPage wealth modes', () => {
  // The headline and the curve read `assets`, the allocation reads `distribution`. The backend keeps
  // a receivable out of `distribution`, so only `assets` carries the peer loan.
  const ACCOUNTS: DashboardData['assets'] = [
    { accountId: 1, name: 'Livret', color: '#1', balanceEur: 1000, percentage: 0, accountType: 'SAVINGS', hasHoldings: false },
    { accountId: 2, name: 'Appart', color: '#2', balanceEur: 215000, percentage: 0, accountType: 'REAL_ESTATE', hasHoldings: true },
    { accountId: 3, name: 'Courant', color: '#3', balanceEur: 300, percentage: 0, accountType: 'CHECKING', hasHoldings: false },
    { accountId: 4, name: 'SCPI Rendement', color: '#4', balanceEur: 2000, percentage: 0, accountType: 'SCPI', hasHoldings: true },
    { accountId: 5, name: 'Divers', color: '#5', balanceEur: 500, percentage: 0, accountType: 'OTHER', hasHoldings: false },
    { accountId: 6, name: 'Napoleon', color: '#6', balanceEur: 700, percentage: 0, accountType: 'PRECIOUS_METALS', hasHoldings: false },
  ]
  const PEER_LOAN: DashboardData['assets'][number] = {
    accountId: 7, name: 'Loan to a relative', color: '#7', balanceEur: 2000, percentage: 0, accountType: 'PEER_LOAN', hasHoldings: false,
  }

  beforeEach(() => {
    serve({ ...EMPTY, totalNetWorth: 221500, distribution: ACCOUNTS, assets: [...ACCOUNTS, PEER_LOAN] })
  })

  it('leaves real estate, checking, other, metals and a peer loan out of financial wealth, but keeps SCPI', () => {
    renderDashboard()
    fireEvent.click(radio('dashboard.modes.financial'))

    expect(screen.getByText(amount(eur(3000)))).toBeInTheDocument()
    expect(screen.getByText('dashboard.financialWorth')).toBeInTheDocument()
    expect(hooks.useHistory.mock.calls.at(-1)?.[0]).toEqual([1, 4])
    expect(hooks.useHistory.mock.calls.at(-1)?.[3]).toBe(true)
  })

  it('counts a peer loan in gross wealth', () => {
    renderDashboard()
    fireEvent.click(radio('dashboard.modes.gross'))

    expect(screen.getByText(amount(eur(221500)))).toBeInTheDocument()
    expect(hooks.useHistory.mock.calls.at(-1)?.[0]).toEqual([1, 2, 3, 4, 5, 6, 7])
  })

  it('gives the allocation only what the financial figure counts', () => {
    renderDashboard()
    const all = allocationSpy.mock.calls.at(-1)?.[0] as { items: { accountId: number }[] }
    expect(all.items.map((d) => d.accountId)).toEqual([1, 2, 3, 4, 5, 6])

    fireEvent.click(radio('dashboard.modes.financial'))
    const financial = allocationSpy.mock.calls.at(-1)?.[0] as { items: { accountId: number }[] }
    expect(financial.items.map((d) => d.accountId)).toEqual([1, 4])
  })

  it('draws an empty curve, not a loading one, when the mode counts no account', () => {
    serve({ ...EMPTY, totalNetWorth: 300, assets: [ACCOUNTS[2]], distribution: [ACCOUNTS[2]] })
    // An empty selection leaves the query idle: no data ever comes.
    hooks.useHistory.mockReturnValue({ data: undefined })
    renderDashboard()
    fireEvent.click(radio('dashboard.modes.financial'))

    expect(screen.getByText('dashboard.noHistoryForRange')).toBeInTheDocument()
  })
})

describe('DashboardPage period', () => {
  const HISTORY = [
    { date: '2025-12-01', total: 150000, invested: 0, pnl: 0 },
    { date: '2026-01-01', total: 200000, invested: 0, pnl: 0 },
    { date: '2026-11-20', total: 210000, invested: 0, pnl: 0 },
    { date: '2026-12-16', total: 220000, invested: 0, pnl: 0 },
  ]

  beforeEach(() => {
    serve({ ...EMPTY, totalNetWorth: 220000, netWorthHistory: HISTORY })
  })

  it('reads net worth up to a year from the dashboard payload, and asks the history only for everything', () => {
    renderDashboard()
    expect(hooks.useDashboard).toHaveBeenLastCalledWith()
    expect(hooks.useHistory.mock.calls.at(-1)?.[3]).toBe(false)

    fireEvent.click(radio('dashboard.periods.ALL'))
    expect(hooks.useHistory.mock.calls.at(-1)?.[1]).toBe(1200)
    expect(hooks.useHistory.mock.calls.at(-1)?.[3]).toBe(true)
    expect(hooks.useDashboard).toHaveBeenLastCalledWith()
  })

  it('measures the change from the first reading of the period, and names the period', () => {
    renderDashboard()

    // A year back from 16 December 2026 starts on 16 December 2025: the 1 December reading is out.
    expect(screen.getByText(amount(eur(20000, 0)))).toHaveTextContent(
      new RegExp(`^\\+${amount(eur(20000, 0)).source} \\(\\+10[,.]0\\s?%\\)$`),
    )
    expect(screen.getByText('dashboard.periodChange.1Y')).toBeInTheDocument()
    expect((wealthChartSpy.mock.calls.at(-1)?.[0] as { points: unknown[] }).points).toHaveLength(3)

    fireEvent.click(radio('dashboard.periods.1M'))
    expect(screen.getByText(amount(eur(10000, 0)))).toBeInTheDocument()
    expect(screen.getByText('dashboard.periodChange.1M')).toBeInTheDocument()
  })

  it('claims no change and draws no curve from a single reading', () => {
    serve({ ...EMPTY, totalNetWorth: 220000, netWorthHistory: HISTORY.slice(-1) })
    renderDashboard()

    expect(screen.queryByText('dashboard.periodChange.1Y')).not.toBeInTheDocument()
    expect(screen.queryByTestId('wealth-chart')).not.toBeInTheDocument()
    expect(screen.getByText('dashboard.noHistoryForRange')).toBeInTheDocument()
  })

  it('gives the favourite accounts the performance window of the period, in local time', () => {
    renderDashboard()
    expect(favouritesSpy.mock.calls.at(-1)?.[0]).toMatchObject({ pnlFromDate: '2025-12-16', range: '1Y' })

    fireEvent.click(radio('dashboard.periods.3M'))
    expect(favouritesSpy.mock.calls.at(-1)?.[0]).toMatchObject({ pnlFromDate: '2026-09-16', range: '3M' })

    fireEvent.click(radio('dashboard.periods.ALL'))
    expect((favouritesSpy.mock.calls.at(-1)?.[0] as { pnlFromDate?: string }).pnlFromDate).toBeUndefined()
  })
})

describe('DashboardPage balance sheet', () => {
  it('stays hidden without debt, where it would repeat the net worth', () => {
    renderDashboard()
    expect(screen.queryByText('dashboard.owned')).not.toBeInTheDocument()
  })

  it('shows what is owned, owed and repaid each month when there is debt', () => {
    serve({ ...EMPTY, totalNetWorth: 100000, totalLiabilities: 50000, totalMonthlyPayment: 900 })
    renderDashboard()

    expect(screen.getByText('dashboard.owned').closest('dt')?.nextElementSibling).toHaveTextContent(amount(eur(150000, 0)))
    expect(screen.getByText('dashboard.owed').closest('dt')?.nextElementSibling).toHaveTextContent(amount(eur(50000, 0)))
    expect(screen.getByText('dashboard.repayments').closest('dt')?.nextElementSibling).toHaveTextContent(amount(`dashboard.perMonth ${eur(900, 0)}`))
  })

  it('leaves the repayments out when no loan has a monthly payment', () => {
    serve({ ...EMPTY, totalNetWorth: 100000, totalLiabilities: 500, totalMonthlyPayment: 0 })
    renderDashboard()

    expect(screen.getByText('dashboard.owed')).toBeInTheDocument()
    expect(screen.queryByText('dashboard.repayments')).not.toBeInTheDocument()
  })
})

describe('DashboardPage to-do', () => {
  it('says when nothing waits', () => {
    renderDashboard()
    expect(screen.getByText('dashboard.todo.empty')).toBeInTheDocument()
  })

  it('opens the sync dialog from a failed bank, and sends the transactions to categorize to their review', async () => {
    hooks.useBankSyncStatus.mockReturnValue({ data: [{ id: 1, institutionName: 'Banque Exemple', status: 'FAILED' }] })
    hooks.useUncategorized.mockReturnValue({ data: [{ id: 1 }, { id: 2 }] })
    renderDashboard()

    expect(screen.getByRole('link', { name: /dashboard\.todo\.review 2/ })).toHaveAttribute('href', '/budget/transactions?show=toReview')
    fireEvent.click(screen.getByRole('button', { name: /dashboard\.todo\.bank 1 Banque Exemple/ }))
    expect(await screen.findByTestId('sync-all-modal')).toHaveAttribute('data-open', 'true')
  })

  it('counts the recurring payments waiting for an answer and sends them to their page', () => {
    // A followed or ignored series is answered already; only the suggestions count.
    hooks.useRecurring.mockReturnValue({
      data: [{ id: 1, status: 'SUGGESTED' }, { id: 2, status: 'SUGGESTED' }, { id: 3, status: 'CONFIRMED' }, { id: 4, status: 'IGNORED' }],
    })
    renderDashboard()

    expect(screen.getByRole('link', { name: /dashboard\.todo\.recurring 2/ })).toHaveAttribute('href', '/budget/subscriptions')
  })

  it('links a card debit to its account and a late goal to its page', () => {
    serve({
      ...EMPTY,
      liabilities: [{
        accountId: 12, name: 'Carte Exemple', color: '#1', balanceEur: 400, percentage: 0, accountType: 'CREDIT_CARD',
        hasHoldings: false, paymentDueAmountEur: 400, paymentDueDate: '2026-12-28',
      }],
      goalSummaries: [goal({ id: 9, name: 'Voyage', isOnTrack: false, monthlyNeeded: 250 })],
    })
    renderDashboard()

    expect(screen.getByRole('link', { name: /dashboard\.todo\.card/ })).toHaveAttribute('href', '/accounts/12')
    expect(screen.getByRole('link', { name: /dashboard\.todo\.goal Voyage/ })).toHaveAttribute('href', '/goals/9')
  })
})

describe('DashboardPage goals card', () => {
  it('links each goal summary to its page', () => {
    serve({ ...EMPTY, goalSummaries: [goal({})] })
    renderDashboard()

    expect(screen.getByText('Emergency fund').closest('a')).toHaveAttribute('href', '/goals/1')
  })

  it('says whether a goal keeps pace, and claims nothing without a deadline', () => {
    serve({
      ...EMPTY,
      goalSummaries: [
        goal({ id: 1, name: 'On pace', percentComplete: 60 }),
        goal({ id: 2, name: 'Falling behind', percentComplete: 50, isOnTrack: false }),
        goal({ id: 3, name: 'Open-ended', percentComplete: 40, deadline: null }),
      ],
    })
    renderDashboard()

    // Anchored on the name: the to-do also links the goal that falls behind.
    expect(screen.getByRole('link', { name: /^On pace/ })).toHaveTextContent('dashboard.goalsCard.onTrack')
    expect(screen.getByRole('link', { name: /^Falling behind/ })).toHaveTextContent('dashboard.goalsCard.late')
    const open = screen.getByRole('link', { name: /^Open-ended/ })
    expect(open).not.toHaveTextContent('dashboard.goalsCard.onTrack')
    expect(open).not.toHaveTextContent('dashboard.goalsCard.late')
  })

  it('shows the three goals closest to done and counts the others in its link', () => {
    serve({
      ...EMPTY,
      goalSummaries: [10, 90, 50, 70, 30].map((pct, i) => goal({ id: i + 1, name: `Goal ${pct}`, percentComplete: pct })),
    })
    renderDashboard()

    expect(screen.getAllByRole('link', { name: /^Goal / }).map(l => l.getAttribute('href')))
      .toEqual(['/goals/2', '/goals/4', '/goals/3'])
    expect(screen.getByRole('link', { name: 'dashboard.otherGoals 2' })).toHaveAttribute('href', '/goals')
  })

  it('offers to create a goal when there is none', () => {
    renderDashboard()

    expect(screen.getByText('dashboard.noGoals')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'goals.addGoal' })).toHaveAttribute('href', '/goals')
  })
})

describe('DashboardPage debts card', () => {
  it('appears only when there is a debt', () => {
    renderDashboard()
    expect(screen.queryByRole('heading', { name: 'dashboard.liabilities' })).not.toBeInTheDocument()

    serve({
      ...EMPTY,
      liabilities: [{ accountId: 8, name: 'Prêt', color: '#1', balanceEur: 9000, percentage: 100, accountType: 'LOAN', hasHoldings: false }],
    })
    renderDashboard()
    expect(screen.getByRole('heading', { name: 'dashboard.liabilities' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /Prêt/ })).toHaveAttribute('href', '/accounts/8')
  })
})

describe('DashboardPage loading and errors', () => {
  it('keeps the title and the period in place while the figures load', () => {
    hooks.useDashboard.mockReturnValue({ data: undefined, isLoading: true, isError: false, refetch: vi.fn() })
    renderDashboard()

    expect(screen.getByRole('heading', { level: 1, name: 'dashboard.title' })).toBeInTheDocument()
    expect(screen.getByRole('radiogroup', { name: 'dashboard.period' })).toBeInTheDocument()
  })

  it('keeps the first-account draft through a failed foreground refresh and retry', async () => {
    const { useDashboard } = await vi.importActual<typeof import('@/features/dashboard/hooks')>('@/features/dashboard/hooks')
    hooks.useDashboard.mockImplementation(useDashboard)
    const client = createQueryClient()
    client.setQueryDefaults(['dashboard'], { retry: false })
    const data = { ...EMPTY, totalNetWorth: 0 }
    client.setQueryData(['dashboard'], data)
    const get = vi.spyOn(dashboardApi, 'get').mockRejectedValueOnce(new Error('offline')).mockResolvedValue(data)
    try {
      render(
        <QueryClientProvider client={client}>
          <MemoryRouter><DashboardPage /></MemoryRouter>
        </QueryClientProvider>,
      )
      fireEvent.click(screen.getByRole('button', { name: 'desktop.emptyDashboard.cta' }))
      fireEvent.change(await screen.findByLabelText('Account name'), { target: { value: 'Savings' } })
      vi.setSystemTime(new Date(NOW.getTime() + 10 * 60_000))
      act(() => { window.dispatchEvent(new Event('visibilitychange')) })
      const retry = await screen.findByRole('button', { name: 'common.retry' })
      expect(screen.getByLabelText('Account name')).toHaveValue('Savings')
      fireEvent.click(retry)
      await waitFor(() => expect(retry).not.toBeInTheDocument())
      expect(get).toHaveBeenCalledTimes(2)
      expect(screen.getByLabelText('Account name')).toHaveValue('Savings')
    } finally {
      get.mockRestore()
    }
  })

  it('offers to retry when the figures fail to load', () => {
    const refetch = vi.fn()
    hooks.useDashboard.mockReturnValue({ data: undefined, isLoading: false, isError: true, refetch })
    renderDashboard()

    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    expect(refetch).toHaveBeenCalled()
  })
})

describe('DashboardPage lazy modals', () => {
  it('mounts SyncAllModal on open, unmounts it on an idle close, and keeps it while a sync runs', async () => {
    renderDashboard()
    expect(syncModalSpy).not.toHaveBeenCalled()

    fireEvent.click(screen.getAllByRole('button', { name: 'dashboard.syncAccounts' })[0])
    expect(await screen.findByTestId('sync-all-modal')).toHaveAttribute('data-open', 'true')
    fireEvent.click(screen.getByText('close-sync'))
    expect(screen.queryByTestId('sync-all-modal')).not.toBeInTheDocument()

    fireEvent.click(screen.getAllByRole('button', { name: 'dashboard.syncAccounts' })[0])
    fireEvent.click(await screen.findByText('start-sync'))
    fireEvent.click(screen.getByText('close-sync'))
    expect(screen.getByTestId('sync-all-modal')).toHaveAttribute('data-open', 'false')
    act(() => { fireEvent.click(screen.getByText('finish-sync')) })
    expect(screen.queryByTestId('sync-all-modal')).not.toBeInTheDocument()
  })

  it('does not mount AddAccountModal until the empty-state button is pressed', async () => {
    serve({ ...EMPTY, totalNetWorth: 0 })
    renderDashboard()
    expect(addAccountModalSpy).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'desktop.emptyDashboard.cta' }))
    expect(await screen.findByTestId('add-account-modal')).toHaveAttribute('data-open', 'true')
  })
})

describe('DashboardPage Christmas mode', () => {
  const decor = () => ['snowfall', 'snow-cap', 'christmas-gifts'].filter((id) => screen.queryByTestId(id))
  const flake = () => screen.queryByRole('button', { name: 'christmas.snowfall' })

  beforeEach(() => {
    useAppStore.setState({ christmasMode: useAppStore.getInitialState().christmasMode })
  })

  it('snows by default, over the settled snow and the presents', () => {
    renderDashboard()
    expect(decor()).toEqual(['snowfall', 'snow-cap', 'christmas-gifts'])
    // In the page's root, the snow would take its `space-y` margin and stop short of the window.
    expect(screen.getByTestId('snowfall').parentElement).not.toHaveClass('space-y-6')
    // Tab reaches the presents, drawn above the card, before what the card holds.
    const present = screen.getByRole('button', { name: 'christmas.smallGift' })
    expect(present.compareDocumentPosition(radio('dashboard.modes.net')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
  })

  it('leaves the presents out of an empty space, where they would cover the first-account card', () => {
    serve({ ...EMPTY, totalNetWorth: 0 })
    renderDashboard()
    expect(decor()).toEqual(['snowfall', 'snow-cap'])
  })

  it('stops the falling snow in one click, keeps the decor, and starts it again', () => {
    renderDashboard()
    expect(flake()).toHaveAttribute('aria-pressed', 'true')

    fireEvent.click(flake()!)
    expect(decor()).toEqual(['snow-cap', 'christmas-gifts'])
    expect(flake()).toHaveAttribute('aria-pressed', 'false')

    fireEvent.click(flake()!)
    expect(decor()).toContain('snowfall')
  })

  it('leaves nothing of it once the mode is off, the button included', () => {
    useAppStore.setState({ christmasMode: 'off' })
    renderDashboard()
    expect(decor()).toEqual([])
    expect(flake()).not.toBeInTheDocument()
  })

  it('keeps everything up after the holidays: a release takes the mode down, not the date', () => {
    vi.setSystemTime(new Date(2027, 1, 10, 10))
    renderDashboard()
    expect(decor()).toEqual(['snowfall', 'snow-cap', 'christmas-gifts'])
    expect(flake()).toBeInTheDocument()
  })

  it('drops nothing for a member who asked the system for less motion', () => {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query.includes('prefers-reduced-motion'),
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }))
    renderDashboard()
    expect(decor()).toEqual(['snow-cap', 'christmas-gifts'])
    expect(flake()).not.toBeInTheDocument()

    // The present still opens, without its confetti.
    fireEvent.click(screen.getByRole('button', { name: 'christmas.bigGift' }))
    expect(screen.getByRole('button', { name: 'christmas.bigGift' })).toHaveAttribute('aria-pressed', 'true')
    expect(screen.queryByTestId('confetti')).not.toBeInTheDocument()
  })

  it('opens a present with a burst of confetti, taken off the page once it has flown', () => {
    renderDashboard()
    const present = screen.getByRole('button', { name: 'christmas.bigGift' })

    fireEvent.click(present)
    expect(present).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('button', { name: 'christmas.smallGift' })).toHaveAttribute('aria-pressed', 'false')

    // jsdom has no AnimationEvent, so React listens for the prefixed name there.
    const animationEnds = (el: Element) => fireEvent(el, new Event('webkitAnimationEnd', { bubbles: true }))
    // A piece that lands is not the end of the burst.
    animationEnds(screen.getByTestId('confetti').firstElementChild!)
    expect(screen.getByTestId('confetti')).toBeInTheDocument()
    animationEnds(screen.getByTestId('confetti'))
    expect(screen.queryByTestId('confetti')).not.toBeInTheDocument()

    fireEvent.click(present)
    expect(present).toHaveAttribute('aria-pressed', 'false')
    expect(screen.queryByTestId('confetti')).not.toBeInTheDocument()
  })
})
