import '@testing-library/jest-dom/vitest'
import type { HTMLAttributes, ReactNode } from 'react'
import { act, fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { TimeRange } from '@/components/shared/TimeRangeSelector'
import type { DashboardData } from '@/types/api'

const distributionPieSpy = vi.hoisted(() => vi.fn())
const netWorthChartSpy = vi.hoisted(() => vi.fn())
const realEstateSummarySpy = vi.hoisted(() => vi.fn())
const syncModalSpy = vi.hoisted(() => vi.fn())
const addAccountModalSpy = vi.hoisted(() => vi.fn())

const hooks = vi.hoisted(() => ({
  useDashboard: vi.fn(),
  useNetWorthIntraday: vi.fn(),
  usePnl: vi.fn(),
  useHistory: vi.fn(),
  useBankSyncStatus: vi.fn(),
  useAccounts: vi.fn(),
}))

vi.mock('@/features/dashboard/hooks', () => ({
  useDashboard: hooks.useDashboard,
  useNetWorthIntraday: hooks.useNetWorthIntraday,
  usePnl: hooks.usePnl,
}))
vi.mock('@/features/history/hooks', () => ({ useHistory: hooks.useHistory }))
vi.mock('@/features/accounts/hooks', () => ({ useAccounts: hooks.useAccounts }))
vi.mock('@/features/sync/hooks', () => ({ useBankSyncStatus: hooks.useBankSyncStatus }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key === 'goals.noData' ? '—' : key,
  }),
}))
vi.mock('@/components/shared/CurrencyDisplay', () => ({
  CurrencyDisplay: ({ value }: { value: number }) => <span data-testid="currency">{value}</span>,
}))
vi.mock('@/components/shared/PageHeader', () => ({
  PageHeader: ({ title, actions }: { title: string; actions?: ReactNode }) => <header><h1>{title}</h1>{actions}</header>,
}))
vi.mock('@/components/shared/NetWorthChart', () => ({ NetWorthChart: netWorthChartSpy }))
vi.mock('@/components/shared/DistributionPie', () => ({ DistributionPie: distributionPieSpy }))
vi.mock('@/components/shared/LoadingSkeleton', () => ({ LoadingSkeleton: () => null }))
vi.mock('@/components/shared/HoldingsCard', () => ({ HoldingsCard: () => null }))
vi.mock('@/components/shared/LiabilitiesCard', () => ({ LiabilitiesCard: () => null }))
vi.mock('@/components/property/RealEstateSummaryCard', () => ({
  RealEstateSummaryCard: (props: { enabled?: boolean }) => {
    realEstateSummarySpy(props)
    return null
  },
}))
vi.mock('@/components/shared/AddAccountModal', () => ({
  AddAccountModal: (props: { open: boolean }) => {
    addAccountModalSpy(props)
    return <div data-testid="add-account-modal" data-open={String(props.open)} />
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
vi.mock('@/components/ui/card', () => {
  const Part = ({ children }: { children?: ReactNode }) => <div>{children}</div>
  return {
    Card: Part,
    CardContent: Part,
    CardDescription: Part,
    CardFooter: ({ children }: { children?: ReactNode }) => <div data-testid="card-footer">{children}</div>,
    CardHeader: Part,
    CardTitle: Part,
    CardAction: Part,
  }
})
vi.mock('@/components/ui/dropdown-menu', () => {
  const Part = ({ children }: { children?: ReactNode }) => <div>{children}</div>
  return {
    DropdownMenu: Part,
    DropdownMenuContent: Part,
    DropdownMenuItem: ({ children, onClick }: { children?: ReactNode; onClick?: () => void }) => (
      <button onClick={onClick}>{children}</button>
    ),
    DropdownMenuTrigger: Part,
  }
})
vi.mock('@/components/ui/item', () => {
  const Part = ({ children, ...props }: HTMLAttributes<HTMLDivElement>) => <div {...props}>{children}</div>
  return { Item: Part, ItemContent: Part, ItemDescription: Part, ItemFooter: Part, ItemGroup: Part }
})
vi.mock('@/components/ui/button', () => ({
  Button: ({ children, onClick }: { children?: ReactNode; onClick?: () => void }) => <button onClick={onClick}>{children}</button>,
}))
vi.mock('@/components/ui/progress', () => ({ Progress: () => null }))

const { DashboardPage } = await import('./DashboardPage')

const DASHBOARD_DATA: DashboardData = {
  totalNetWorth: 1200,
  totalLiabilities: 0,
  netWorthHistory: [],
  distribution: [],
  assets: [],
  liabilities: [],
  goalSummaries: [],
}

function renderDashboard() {
  return render(
    <MemoryRouter>
      <DashboardPage />
    </MemoryRouter>,
  )
}

describe('DashboardPage portfolio performance', () => {
  beforeEach(() => {
    hooks.useDashboard.mockReturnValue({ data: DASHBOARD_DATA, isLoading: false })
    hooks.useNetWorthIntraday.mockReturnValue({ data: [] })
    hooks.usePnl.mockReturnValue({
      data: {
        total: 1200,
        invested: null,
        pnl: null,
        pnlPercent: null,
        valueAtFrom: 1200,
        rangePnl: null,
        rangePnlPercent: null,
      },
    })
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useBankSyncStatus.mockReturnValue({ data: [] })
    hooks.useAccounts.mockReturnValue({ data: [] })
  })

  it('names the performance row for screen readers', () => {
    renderDashboard()

    const row = screen.getByTestId('portfolio-performance')
    expect(row).not.toHaveAttribute('aria-label')
    expect(within(row).getByText('dashboard.portfolioPerformance')).toHaveClass('sr-only')
  })

  it('shows unavailable performance instead of zero when the selected range has unknown PnL', () => {
    renderDashboard()

    const row = screen.getByTestId('portfolio-performance')
    expect(row).toHaveTextContent('—')
    expect(row.querySelector('[data-testid="currency"]')).toBeNull()
    expect(row.querySelector('svg')).toBeNull()
  })

  it('does not substitute known live PnL when the selected range PnL is unknown', () => {
    hooks.usePnl.mockReturnValue({
      data: {
        total: 1200,
        invested: 1000,
        pnl: 200,
        pnlPercent: 20,
        valueAtFrom: null,
        rangePnl: null,
        rangePnlPercent: null,
      },
    })

    renderDashboard()

    const row = screen.getByTestId('portfolio-performance')
    expect(row).toHaveTextContent('—')
    expect(row.querySelector('[data-testid="currency"]')).toBeNull()
  })

  it('keeps a known zero range PnL as zero', () => {
    hooks.usePnl.mockReturnValue({
      data: {
        total: 1200,
        invested: 1200,
        pnl: 0,
        pnlPercent: 0,
        valueAtFrom: 1200,
        rangePnl: 0,
        rangePnlPercent: 0,
      },
    })

    renderDashboard()

    const row = screen.getByTestId('portfolio-performance')
    expect(row.querySelector('[data-testid="currency"]')).toHaveTextContent('0')
    expect(row).toHaveTextContent('(0.0%)')
    expect(row.querySelector('svg')).not.toBeNull()
  })
})

describe('DashboardPage financial wealth mode', () => {
  // The headline and the curve read `assets`, the donut reads `distribution`. The backend keeps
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
    accountId: 7, name: 'Loan to Camille', color: '#7', balanceEur: 2000, percentage: 0, accountType: 'PEER_LOAN', hasHoldings: false,
  }
  const FINANCIAL_DATA: DashboardData = {
    totalNetWorth: 221500,
    totalLiabilities: 0,
    netWorthHistory: [],
    distribution: ACCOUNTS,
    assets: [...ACCOUNTS, PEER_LOAN],
    liabilities: [],
    goalSummaries: [],
  }

  beforeEach(() => {
    hooks.useDashboard.mockReturnValue({ data: FINANCIAL_DATA, isLoading: false })
    hooks.useNetWorthIntraday.mockReturnValue({ data: [] })
    hooks.usePnl.mockReturnValue({
      data: {
        total: 219500,
        invested: null,
        pnl: null,
        pnlPercent: null,
        valueAtFrom: 219500,
        rangePnl: null,
        rangePnlPercent: null,
      },
    })
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useBankSyncStatus.mockReturnValue({ data: [] })
    hooks.useAccounts.mockReturnValue({ data: [] })
    distributionPieSpy.mockClear()
  })

  function switchToFinancialWealth() {
    renderDashboard()
    fireEvent.click(screen.getByText('dashboard.financialWorth'))
  }

  it('excludes real estate, checking, other, metals and a peer loan from the headline value but keeps SCPI', () => {
    switchToFinancialWealth()

    // The hero figure is the only amount on screen (no liabilities, no goals)
    const values = screen.getAllByTestId('currency').map(el => el.textContent)
    expect(values).toEqual(['3000'])
  })

  it('counts a peer loan in gross wealth, which the financial figure leaves out', () => {
    renderDashboard()
    fireEvent.click(screen.getByText('dashboard.grossWorth'))

    const values = screen.getAllByTestId('currency').map(el => el.textContent)
    expect(values).toEqual(['221500'])
    expect(hooks.useHistory.mock.calls.at(-1)?.[0]).toEqual([1, 2, 3, 4, 5, 6, 7])
  })

  it('feeds only financial accounts to the history curve', () => {
    switchToFinancialWealth()

    const lastCall = hooks.useHistory.mock.calls.at(-1)
    expect(lastCall?.[0]).toEqual([1, 4])
  })

  it('feeds only financial holding accounts to the PnL', () => {
    switchToFinancialWealth()

    const lastCall = hooks.usePnl.mock.calls.at(-1)
    expect(lastCall?.[0]).toEqual([4])
  })

  it('hides non-financial accounts from the distribution donut', () => {
    hooks.useDashboard.mockReturnValue({
      data: {
        ...FINANCIAL_DATA,
        distribution: FINANCIAL_DATA.distribution.map(item => ({
          ...item,
          percentage: (item.balanceEur / 219500) * 100,
        })),
      },
      isLoading: false,
    })
    switchToFinancialWealth()

    const props = distributionPieSpy.mock.calls.at(-1)?.[0] as {
      data: { accountId: number; percentage: number }[]
    }
    expect(props.data.map(d => d.accountId)).toEqual([1, 4])
    expect(props.data[0]?.percentage).toBeCloseTo(33.3, 1)
    expect(props.data[1]?.percentage).toBeCloseTo(66.7, 1)
  })
})

describe('DashboardPage goals card', () => {
  beforeEach(() => {
    hooks.useDashboard.mockReturnValue({
      data: {
        ...DASHBOARD_DATA,
        goalSummaries: [
          {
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
          },
        ],
      },
      isLoading: false,
    })
    hooks.useNetWorthIntraday.mockReturnValue({ data: [] })
    hooks.usePnl.mockReturnValue({ data: undefined })
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useBankSyncStatus.mockReturnValue({ data: [] })
    hooks.useAccounts.mockReturnValue({ data: [] })
  })

  it('renders the goal list without a tagline footer beneath it', () => {
    renderDashboard()

    expect(screen.getByText('Emergency fund')).toBeInTheDocument()
    expect(screen.queryByText('dashboard.goalsSummary')).not.toBeInTheDocument()
    expect(screen.queryByTestId('card-footer')).not.toBeInTheDocument()
  })

  it('links each goal summary directly to its /goals/:id detail page', () => {
    renderDashboard()

    const goalLink = screen.getByRole('link', { name: /Emergency fund/ })
    expect(goalLink).toHaveAttribute('href', '/goals/1')
  })
})

describe('DashboardPage lazy modals', () => {
  beforeEach(() => {
    syncModalSpy.mockClear()
    addAccountModalSpy.mockClear()
    hooks.useDashboard.mockReturnValue({ data: DASHBOARD_DATA, isLoading: false })
    hooks.useNetWorthIntraday.mockReturnValue({ data: [] })
    hooks.usePnl.mockReturnValue({ data: undefined })
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useBankSyncStatus.mockReturnValue({ data: [] })
    hooks.useAccounts.mockReturnValue({ data: [] })
  })

  it('mounts SyncAllModal on open, unmounts on idle close, and keeps it mounted while a sync runs', async () => {
    renderDashboard()
    expect(syncModalSpy).not.toHaveBeenCalled()

    fireEvent.click(screen.getByText('dashboard.syncAccounts'))
    expect(await screen.findByTestId('sync-all-modal')).toHaveAttribute('data-open', 'true')
    fireEvent.click(screen.getByText('close-sync'))
    expect(screen.queryByTestId('sync-all-modal')).not.toBeInTheDocument()

    fireEvent.click(screen.getByText('dashboard.syncAccounts'))
    await screen.findByTestId('sync-all-modal')
    fireEvent.click(screen.getByText('start-sync'))
    fireEvent.click(screen.getByText('close-sync'))
    expect(screen.getByTestId('sync-all-modal')).toHaveAttribute('data-open', 'false')

    fireEvent.click(screen.getByText('finish-sync'))
    expect(screen.queryByTestId('sync-all-modal')).not.toBeInTheDocument()
  })

  it('does not mount AddAccountModal until the empty-state CTA is clicked', async () => {
    hooks.useDashboard.mockReturnValue({ data: { ...DASHBOARD_DATA, totalNetWorth: 0 }, isLoading: false })
    renderDashboard()
    expect(addAccountModalSpy).not.toHaveBeenCalled()

    fireEvent.click(screen.getByText('desktop.emptyDashboard.cta'))
    expect(await screen.findByTestId('add-account-modal')).toHaveAttribute('data-open', 'true')
  })
})

describe('DashboardPage PnL range dates across time zones', () => {
  beforeEach(() => {
    hooks.useDashboard.mockReturnValue({ data: DASHBOARD_DATA, isLoading: false })
    hooks.useNetWorthIntraday.mockReturnValue({ data: [] })
    hooks.usePnl.mockClear()
    hooks.usePnl.mockReturnValue({ data: undefined })
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useBankSyncStatus.mockReturnValue({ data: [] })
    hooks.useAccounts.mockReturnValue({ data: [] })
    netWorthChartSpy.mockClear()
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllEnvs()
  })

  it.each([
    [
      'Europe/Paris',
      '2026-06-14T22:30:00Z',
      {
        '1Y': '2025-06-15',
        '24H': '2026-06-14',
        '7D': '2026-06-08',
        '1M': '2026-05-15',
        '3M': '2026-03-15',
        YTD: '2026-01-01',
        ALL: undefined,
      },
    ],
    [
      'America/New_York',
      '2026-06-15T02:30:00Z',
      {
        '1Y': '2025-06-14',
        '24H': '2026-06-13',
        '7D': '2026-06-07',
        '1M': '2026-05-14',
        '3M': '2026-03-14',
        YTD: '2026-01-01',
        ALL: undefined,
      },
    ],
  ] as const)('passes local calendar fromDate for every range in %s', (tz, instant, expected) => {
    vi.stubEnv('TZ', tz)
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date(instant))

    renderDashboard()
    expect(hooks.usePnl.mock.calls.at(-1)?.[1]).toBe(expected['1Y'])

    for (const range of ['24H', '7D', '1M', '3M', 'YTD', 'ALL'] as const) {
      const { onRangeChange } = netWorthChartSpy.mock.calls.at(-1)?.[0] as {
        onRangeChange: (r: TimeRange) => void
      }
      act(() => onRangeChange(range))
      expect(hooks.usePnl.mock.calls.at(-1)?.[1], `${tz} ${range}`).toBe(expected[range])
    }
  })

  it('passes a wealth-mode totalLabel to NetWorthChart', () => {
    renderDashboard()
    const lastProps = netWorthChartSpy.mock.calls.at(-1)?.[0] as { totalLabel?: string }
    expect(lastProps.totalLabel).toBe('dashboard.netWorth')
  })
})

describe('DashboardPage range isolation and request deduplication', () => {
  const HISTORY_12M = [
    { date: '2025-07-01', total: 1000, invested: 900, pnl: 100 },
    { date: '2026-06-01', total: 1200, invested: 900, pnl: 300 },
  ]
  const DASHBOARD_WITH_HISTORY: DashboardData = {
    totalNetWorth: 1200,
    totalLiabilities: 0,
    netWorthHistory: HISTORY_12M,
    distribution: [],
    assets: [
      { accountId: 1, name: 'Livret', color: '#1', balanceEur: 1200, percentage: 100, accountType: 'SAVINGS', hasHoldings: false },
    ],
    liabilities: [],
    goalSummaries: [],
  }

  beforeEach(() => {
    hooks.useDashboard.mockClear()
    hooks.useHistory.mockClear()
    realEstateSummarySpy.mockClear()
    netWorthChartSpy.mockClear()
    hooks.useDashboard.mockReturnValue({ data: DASHBOARD_WITH_HISTORY, isLoading: false })
    hooks.useNetWorthIntraday.mockReturnValue({ data: [] })
    hooks.usePnl.mockReturnValue({ data: undefined })
    hooks.useHistory.mockReturnValue({ data: undefined, isFetching: false })
    hooks.useBankSyncStatus.mockReturnValue({ data: [] })
    hooks.useAccounts.mockReturnValue({ data: [] })
  })

  it('calls useDashboard() without a range parameter even after switching ranges', () => {
    renderDashboard()
    expect(hooks.useDashboard).toHaveBeenLastCalledWith()

    for (const nextRange of ['7D', '1M', '3M', 'YTD', 'ALL', '24H'] as const) {
      const { onRangeChange } = netWorthChartSpy.mock.calls.at(-1)?.[0] as {
        onRangeChange: (r: TimeRange) => void
      }
      act(() => onRangeChange(nextRange))
      expect(hooks.useDashboard).toHaveBeenLastCalledWith()
    }
  })

  it('reuses netWorthHistory in net mode for <=1Y ranges and enables useHistory only for ALL or filtered modes', () => {
    renderDashboard()

    // Initial net/1Y reuses dashboard netWorthHistory and keeps remote useHistory disabled
    expect(hooks.useHistory.mock.calls.at(-1)?.[3]).toBe(false)
    expect((netWorthChartSpy.mock.calls.at(-1)?.[0] as { data: unknown }).data).toEqual(HISTORY_12M)

    // 3M in net mode still reuses netWorthHistory
    const switchRange = (nextRange: TimeRange) => {
      const { onRangeChange } = netWorthChartSpy.mock.calls.at(-1)?.[0] as {
        onRangeChange: (r: TimeRange) => void
      }
      act(() => onRangeChange(nextRange))
    }
    switchRange('3M')
    expect(hooks.useHistory.mock.calls.at(-1)?.[3]).toBe(false)

    // ALL needs >12 months -> enables remote useHistory, while keeping netWorthHistory until it arrives
    switchRange('ALL')
    expect(hooks.useHistory.mock.calls.at(-1)?.[1]).toBe(1200)
    expect(hooks.useHistory.mock.calls.at(-1)?.[3]).toBe(true)
    expect((netWorthChartSpy.mock.calls.at(-1)?.[0] as { data: unknown }).data).toEqual(HISTORY_12M)

    // 24H uses intraday -> disables remote useHistory
    switchRange('24H')
    expect(hooks.useHistory.mock.calls.at(-1)?.[3]).toBe(false)

    // Switching back to 1Y and selecting gross wealth mode enables remote useHistory without reusing net data
    switchRange('1Y')
    fireEvent.click(screen.getByText('dashboard.grossWorth'))
    expect(hooks.useHistory.mock.calls.at(-1)?.[3]).toBe(true)
    expect((netWorthChartSpy.mock.calls.at(-1)?.[0] as { data: unknown }).data).toEqual([])
  })

  it('mounts RealEstateSummaryCard only when the member has a visible REAL_ESTATE or SCPI account', () => {
    const { rerender } = renderDashboard()
    expect(realEstateSummarySpy).not.toHaveBeenCalled()

    hooks.useDashboard.mockReturnValue({
      data: {
        ...DASHBOARD_WITH_HISTORY,
        assets: [
          ...DASHBOARD_WITH_HISTORY.assets,
          { accountId: 2, name: 'SCPI', color: '#2', balanceEur: 5000, percentage: 0, accountType: 'SCPI', hasHoldings: true },
        ],
      },
      isLoading: false,
    })
    rerender(
      <MemoryRouter>
        <DashboardPage />
      </MemoryRouter>,
    )
    expect(realEstateSummarySpy).toHaveBeenCalledTimes(1)
  })
})