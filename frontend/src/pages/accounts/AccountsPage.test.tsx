import '@testing-library/jest-dom/vitest'
import type { ReactNode } from 'react'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import type { Account, PeerLoansOverview, RealEstateMetadata } from '@/types/api'
import type { NetWorthPoint } from '@/features/history/api'
import { makeMoneyFormatter } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'

const useAccounts = vi.fn()
const useHistory = vi.fn()
const usePeerLoansOverview = vi.fn<() => { data: PeerLoansOverview | undefined }>(() => ({ data: undefined }))
const useSavingsSuggestions = vi.fn<() => { data: Array<{ accountId: number; accountName: string; suggestedProduct: string; defaultAnnualRate: number }> | undefined }>(() => ({ data: undefined }))
const navigateMock = vi.fn()
const orderMutate = vi.fn()
const collapseMutate = vi.fn()

vi.mock('@/features/accounts/hooks', async (importActual) => ({
  // useAccountTree is a pure useMemo over the accounts handed in -- it groups Revolut pockets
  // under their wallet. Stubbing it would stub out the grouping these cases render through, so
  // the real one stays and only the query hooks are replaced.
  ...(await importActual<typeof import('@/features/accounts/hooks')>()),
  useAccounts: () => useAccounts(),
  // Reads the budget settings query, which has no client in this test and nothing to say here.
  useInstitutionLogoUrl: () => () => null,
  useAccountDeletionImpact: () => ({ data: undefined }),
  useUpdateAccount: () => ({ mutate: vi.fn(), isPending: false }),
  useDeleteAccount: () => ({ mutate: vi.fn(), isPending: false }),
  useUpdateDebtMetadata: () => ({ mutate: vi.fn(), isPending: false }),
  useSetDisplayOrder: () => ({ mutate: orderMutate, isPending: false }),
  useSetListCollapsed: () => ({ mutate: collapseMutate, isPending: false }),
}))

// The savings-suggestion banner is a query of its own and has nothing to say about gain/loss.
vi.mock('@/features/savings/hooks', () => ({
  useSavingsSuggestions: () => useSavingsSuggestions(),
}))

vi.mock('@/features/history/hooks', () => ({
  useHistory: (...args: unknown[]) => useHistory(...args),
}))

// The closed-loan filter is a query of its own; it has nothing to say about gain/loss.
vi.mock('@/features/peer-loans/hooks', () => ({
  usePeerLoansOverview: () => usePeerLoansOverview(),
}))

// The form and the two add-account modals drag in zod and the whole connector catalog. They
// are never opened here, so stubbing them keeps this suite about the summary card.
const addAccountModalSpy = vi.fn()
vi.mock('@/components/shared/AccountForm', () => ({ AccountForm: () => null }))
vi.mock('@/components/shared/AddAccountModal', () => ({
  AddAccountModal: (props: { open: boolean }) => {
    addAccountModalSpy(props)
    return <div data-testid="add-account-modal" data-open={String(props.open)} />
  },
}))
vi.mock('@/components/property/AddPropertyModal', () => ({ AddPropertyModal: () => null }))
// Both cards fetch on their own; these cases only decide where the page shows them.
vi.mock('@/components/property/RealEstateSummaryCard', () => ({
  RealEstateSummaryCard: ({ enabled }: { enabled?: boolean }) => (
    <div data-testid="property-summary" data-enabled={String(enabled)} />
  ),
}))
vi.mock('@/components/shared/HoldingsCard', () => ({
  HoldingsCard: () => <div data-testid="holdings-card" />,
}))
vi.mock('@/components/shared/AccountsStackedChart', () => ({
  AccountsStackedChart: ({ data }: { data: { date: string; [key: string]: string | number }[] }) => (
    <div data-testid="pnl-chart" data-chart={JSON.stringify(data)} />
  ),
}))
vi.mock('@/components/shared/NetWorthChart', () => ({
  NetWorthChart: ({
    data,
    range,
    ranges,
    onRangeChange,
    showInvested,
    totalLabel,
  }: {
    data: { date: string; total: number }[]
    range: string
    ranges?: readonly string[]
    onRangeChange: (r: '24H' | '7D' | '1M' | '3M' | 'YTD' | '1Y' | 'ALL') => void
    showInvested?: boolean
    totalLabel?: string
  }) => (
    <div
      data-testid="balance-chart"
      data-chart={JSON.stringify(data)}
      data-range={range}
      data-ranges={ranges?.join(',') ?? ''}
      data-show-invested={String(showInvested)}
      data-total-label={totalLabel ?? ''}
    >
      <button type="button" onClick={() => onRangeChange('ALL')}>range-all</button>
    </div>
  ),
}))

vi.mock('react-router', () => ({
  useNavigate: () => navigateMock,
  useLocation: () => ({ pathname: '/accounts', search: '' }),
  Link: ({ to, children, ...props }: { to: string; children?: ReactNode }) => (
    <a href={to} {...props}>{children}</a>
  ),
}))

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.stubGlobal('ResizeObserver', class {
  observe() {}
  unobserve() {}
  disconnect() {}
})

const { AccountsPage } = await import('./AccountsPage')

function property(id: number, balanceEur: number, costBasis?: number): Account {
  return {
    id,
    name: `Bien ${id}`,
    type: 'REAL_ESTATE',
    provider: null,
    currency: 'EUR',
    currentBalance: balanceEur,
    currentBalanceEur: balanceEur,
    lastSyncedAt: null,
    isManual: true,
    color: '#a855f7',
    ticker: null,
    logoUrl: null,
    logoKey: null,
    createdAt: '2026-01-01T00:00:00Z',
    ...(costBasis == null
      ? {}
      : { realEstate: { costBasis, purchasePrice: costBasis } as RealEstateMetadata }),
  } as Account
}

function investmentAccount(id: number, type: 'PEA' | 'PER' | 'PRECIOUS_METALS' | 'OTHER', balanceEur: number): Account {
  return {
    id,
    name: `Compte ${id}`,
    type,
    provider: 'Example',
    currency: 'EUR',
    currentBalance: balanceEur,
    currentBalanceEur: balanceEur,
    lastSyncedAt: null,
    isManual: true,
    color: '#6366f1',
    ticker: null,
    logoUrl: null,
    logoKey: null,
    createdAt: '2026-01-01T00:00:00Z',
  } as Account
}

/** One history point per account: a property reports invested = its own balance. */
function history(accounts: Account[]): NetWorthPoint[] {
  const entries = Object.fromEntries(
    accounts.map(a => [String(a.id), { total: a.currentBalanceEur, invested: a.currentBalanceEur, pnl: 0 }])
  )
  return [{ date: '2026-08-01', total: 0, invested: 0, pnl: 0, accounts: entries }]
}

/** Click the Immobilier filter chip. */
function selectRealEstate() {
  fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.REAL_ESTATE' }))
}

describe('AccountsPage - Immobilier gain / loss', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  it('shows the gain against the property cost basis, not the snapshot invested amount', () => {
    const accounts = [property(1, 300000, 250000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    selectRealEstate()

    // 300 000 - 250 000 = +50 000, i.e. +20.0 %
    expect(screen.getByTestId('portfolio-performance')).toBeInTheDocument()
    expect(screen.getByText('(+20.0%)')).toBeInTheDocument()
  })

  it('renders the PnL chart for the Immobilier filter', () => {
    const accounts = [property(1, 300000, 250000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    selectRealEstate()

    expect(screen.getByTestId('pnl-chart')).toBeInTheDocument()
  })

  it('stays silent for a property described but never given a purchase price', () => {
    // Its balance must not read as pure gain.
    const accounts = [property(1, 300000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    selectRealEstate()

    expect(screen.queryByTestId('portfolio-performance')).not.toBeInTheDocument()
    expect(screen.queryByTestId('pnl-chart')).not.toBeInTheDocument()
  })

  it('does not let a basis-less property inflate the gain of the one beside it', () => {
    const accounts = [property(1, 300000, 250000), property(2, 200000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    selectRealEstate()

    // Gain stays +50 000 over a 450 000 basis (250 000 + the second property's own value),
    // not +50 000 over 250 000 and certainly not +250 000.
    expect(screen.getByText('(+11.1%)')).toBeInTheDocument()
  })

  it('does not publish a partial group PnL when an investment account has unknown basis', () => {
    const accounts = [investmentAccount(1, 'PEA', 12000), investmentAccount(2, 'PER', 9987)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({
      data: [{
        date: '2026-08-01',
        total: 21987,
        invested: null,
        pnl: null,
        accounts: {
          '1': { total: 12000, invested: 10000, pnl: 2000 },
          '2': { total: 9987, invested: null, pnl: null },
        },
      }],
      isLoading: false,
    })

    render(<AccountsPage />)

    expect(screen.queryByTestId('portfolio-performance')).not.toBeInTheDocument()
    const chartData = JSON.parse(screen.getByTestId('pnl-chart').getAttribute('data-chart') ?? '[]') as Array<Record<string, string | number>>
    expect(chartData[0]).not.toHaveProperty('STOCKS')
  })

  it('leaves a missing historical account observation out of its PnL chart', () => {
    const accounts = [investmentAccount(1, 'PEA', 10000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({
      data: [{
        date: '2026-08-01',
        total: 0,
        invested: null,
        pnl: null,
        accounts: {},
      }],
      isLoading: false,
    })

    render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.STOCKS' }))

    const chartData = JSON.parse(screen.getByTestId('pnl-chart').getAttribute('data-chart') ?? '[]') as Array<Record<string, string | number>>
    expect(chartData[0]).not.toHaveProperty('1')
  })
})

describe('AccountsPage - clean account cards without floating edit/delete overlays', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  it('keeps account cards uncluttered by omitting floating edit and delete buttons', () => {
    const accounts = [investmentAccount(1, 'PEA', 1000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)

    expect(screen.queryByRole('button', { name: 'common.edit' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'common.delete' })).not.toBeInTheDocument()
  })
})

describe('AccountsPage - closed peer loans', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  it('hides a closed loan by default and reveals it with the Receivables toggle', () => {
    const closedLoan: Account = {
      id: 99,
      name: 'Camille',
      type: 'PEER_LOAN',
      provider: null,
      currency: 'EUR',
      currentBalance: 0,
      currentBalanceEur: 0,
      lastSyncedAt: null,
      isManual: true,
      color: '#0d9488',
      ticker: null,
      logoUrl: null,
      logoKey: null,
      createdAt: '2026-01-01T00:00:00Z',
      hidden: false,
      listPosition: null,
      listCollapsed: false,
    }
    useAccounts.mockReturnValue({ data: [closedLoan], isLoading: false })
    useHistory.mockReturnValue({ data: history([closedLoan]), isLoading: false })
    usePeerLoansOverview.mockReturnValue({
      data: {
        totalOutstanding: 0,
        openCount: 0,
        closedCount: 1,
        interestAccrued: 0,
        loans: [{
          accountId: 99,
          name: 'Camille',
          principal: 300,
          principalRemaining: 0,
          repaidPct: 100,
          interestAccrued: 0,
          interestReceived: 0,
          closedAt: '2026-11-05',
        }],
        history: [],
      },
    })

    render(<AccountsPage />)

    // Not an active card, and the Créances overview is not on screen yet.
    expect(screen.queryByText('Camille')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.RECEIVABLES' }))
    // The overview table lists it even before the toggle: only the cards are filtered.
    expect(screen.getAllByText('Camille')).toHaveLength(1)
    expect(screen.getAllByText('peerLoan.overview.status.closed')).toHaveLength(1)
    expect(screen.queryByText('peerLoan.summary.closed')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'accounts.showClosedLoans' }))
    // The closed loan now appears both in the overview table and on its account card.
    expect(screen.getAllByText('Camille')).toHaveLength(2)
    expect(screen.getAllByText('peerLoan.overview.status.closed')).toHaveLength(1)
    expect(screen.getAllByText('peerLoan.summary.closed')).toHaveLength(1)
  })
})

describe('AccountsPage — Métaux and Autre filters', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    const accounts = [investmentAccount(1, 'PRECIOUS_METALS', 5000), investmentAccount(2, 'OTHER', 700)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })
  })

  it('lists a PRECIOUS_METALS account under Métaux and no longer an OTHER one', () => {
    render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.METALS' }))

    expect(screen.getByText('Compte 1')).toBeInTheDocument()
    expect(screen.queryByText('Compte 2')).not.toBeInTheDocument()
  })

  it('keeps an OTHER account reachable under its own filter', () => {
    render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.OTHER' }))

    expect(screen.getByText('Compte 2')).toBeInTheDocument()
    expect(screen.queryByText('Compte 1')).not.toBeInTheDocument()
  })

  it('shows only populated categories directly and moves empty ones into the More menu', () => {
    render(<AccountsPage />)

    // Populated categories + ALL appear directly in the main bar
    expect(screen.getByRole('button', { name: 'accounts.filters.ALL' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'accounts.filters.METALS' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'accounts.filters.OTHER' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'accounts.filters.more' })).toBeInTheDocument()

    // Empty categories are tucked away until the More menu is opened
    expect(screen.queryByRole('button', { name: 'accounts.filters.CRYPTO' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'accounts.filters.REAL_ESTATE' })).not.toBeInTheDocument()

    // Open the More menu via pointerDown (Radix DropdownMenu trigger) and pick an empty category
    fireEvent.pointerDown(screen.getByRole('button', { name: 'accounts.filters.more' }))
    const cryptoItem = screen.getByRole('menuitem', { name: 'accounts.filters.CRYPTO' })
    fireEvent.click(cryptoItem)

    // The trigger now displays the selected overflow category in active state
    expect(screen.getByRole('button', { name: 'accounts.filters.CRYPTO' })).toHaveAttribute('aria-pressed', 'true')
  })
})

describe('AccountsPage - reorder covers co-owned accounts', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    orderMutate.mockReset()
    collapseMutate.mockReset()
  })

  function checking(id: number, extra: Partial<Account> = {}): Account {
    return {
      id,
      name: `Compte ${id}`,
      type: 'CHECKING',
      provider: 'Example',
      currency: 'EUR',
      currentBalance: 100,
      currentBalanceEur: 100,
      lastSyncedAt: null,
      isManual: true,
      color: '#6366f1',
      ticker: null,
      logoUrl: null,
      logoKey: null,
      createdAt: '2026-01-01T00:00:00Z',
      hidden: false,
      listPosition: null,
      listCollapsed: false,
      ...extra,
    } as Account
  }

  it('shows arrange controls on shared cards and sends every visible id', () => {
    const accounts = [checking(1, { isOwner: true }), checking(2, { isOwner: false })]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: [], isLoading: false })

    render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.reorder' }))

    // Both cards can be arranged: prefs are per viewer, owned or shared.
    expect(screen.getAllByRole('button', { name: 'accounts.moveUp' })).toHaveLength(2)
    expect(screen.getAllByRole('button', { name: 'accounts.moveDown' })).toHaveLength(2)
    expect(screen.getAllByRole('button', { name: 'accounts.collapseAccount' })).toHaveLength(2)

    // Moving the owned card down keeps the shared one in the saved order.
    fireEvent.click(screen.getAllByRole('button', { name: 'accounts.moveDown' })[0])
    expect(orderMutate).toHaveBeenCalledWith([2, 1])
    expect(collapseMutate).not.toHaveBeenCalled()
  })

  it('opens the savings configuration tab directly when clicking Configure on the suggestions banner', () => {
    navigateMock.mockReset()
    useSavingsSuggestions.mockReturnValue({
      data: [{ accountId: 99, accountName: 'Livret A', suggestedProduct: 'LIVRET_A', defaultAnnualRate: 2.4 }],
    })
    useAccounts.mockReturnValue({ data: [checking(99)], isLoading: false })
    useHistory.mockReturnValue({ data: [], isLoading: false })

    const { container } = render(<AccountsPage />)
    expect(container.querySelector('.bg-emerald-50')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'savings.configureSavings' }))
    expect(navigateMock).toHaveBeenCalledWith('/accounts/99?tab=config')
    useSavingsSuggestions.mockReturnValue({ data: undefined })
  })

  it('keeps one filled primary button while reordering', () => {
    useAccounts.mockReturnValue({ data: [checking(1, { isOwner: true })], isLoading: false })
    useHistory.mockReturnValue({ data: [], isLoading: false })

    const { container } = render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.reorder' }))

    const done = screen.getByRole('button', { name: 'accounts.doneReordering' })
    expect(done).toHaveAttribute('aria-pressed', 'true')
    expect(container.querySelectorAll('[data-slot="button"][data-variant="default"]')).toHaveLength(1)
  })
})

describe('AccountsPage - mobile header actions', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  it('wraps the header action buttons so they do not overflow a single row on narrow screens', () => {
    const accounts = [investmentAccount(1, 'PEA', 1000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)

    const exportButton = screen.getByRole('button', { name: 'accounts.export.button' })
    const addButton = screen.getByRole('button', { name: 'accounts.addAccount' })
    const reorderButton = screen.getByRole('button', { name: 'accounts.reorder' })

    const actionsRow = exportButton.parentElement
    expect(actionsRow).not.toBeNull()
    expect(addButton.parentElement).toBe(actionsRow)
    expect(reorderButton.parentElement).toBe(actionsRow)
    expect(actionsRow).toHaveClass('flex', 'flex-wrap')
  })
})

describe('AccountsPage - balance history chart for cash-only filters (CHECKING, SAVINGS)', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  function cashAccount(id: number, type: 'CHECKING' | 'LIVRET_A' | 'LDDS', balanceEur: number, extra: Partial<Account> = {}): Account {
    return {
      id,
      name: `Compte ${id}`,
      type,
      provider: 'Example Bank',
      currency: 'EUR',
      currentBalance: balanceEur,
      currentBalanceEur: balanceEur,
      lastSyncedAt: null,
      isManual: false,
      color: '#0ea5e9',
      ticker: null,
      logoUrl: null,
      logoKey: null,
      createdAt: '2026-01-01T00:00:00Z',
      hidden: false,
      listPosition: null,
      listCollapsed: false,
      ...extra,
    } as Account
  }

  it('shows the summed balance history chart for CHECKING accounts and hides the PnL chart', () => {
    const accounts = [
      cashAccount(1, 'CHECKING', 2500),
      cashAccount(2, 'CHECKING', 500, { parentAccountId: 1 }),
      cashAccount(3, 'LIVRET_A', 10000),
      investmentAccount(4, 'PEA', 15000),
    ]
    const checkingPoints: NetWorthPoint[] = [
      { date: '2026-01-01', total: 2100, invested: 2100, pnl: 0 },
      { date: '2026-02-01', total: 2500, invested: 2500, pnl: 0 },
    ]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockImplementation((ids: number[], _months: number, split?: boolean) => ({
      data: split ? history(accounts) : ids.length > 0 ? checkingPoints : undefined,
      isLoading: false,
    }))

    render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.CHECKING' }))

    const chart = screen.getByTestId('balance-chart')
    expect(chart).toBeInTheDocument()
    expect(screen.getByText('accounts.balanceHistory')).toBeInTheDocument()
    expect(chart).toHaveAttribute('data-show-invested', 'false')
    expect(chart).toHaveAttribute('data-total-label', 'accounts.balance')
    expect(JSON.parse(chart.getAttribute('data-chart') ?? '[]')).toEqual(checkingPoints)
    expect(screen.queryByTestId('pnl-chart')).not.toBeInTheDocument()
    // Pocket account 2 is excluded so only parent checking account 1 is requested.
    expect(useHistory).toHaveBeenCalledWith([1], 1200)
  })

  it('shows the summed balance history chart for SAVINGS accounts across regulated passbooks', () => {
    const accounts = [
      cashAccount(1, 'CHECKING', 2500),
      cashAccount(2, 'LIVRET_A', 10000),
      cashAccount(3, 'LDDS', 5000),
      investmentAccount(4, 'PEA', 15000),
    ]
    const savingsPoints: NetWorthPoint[] = [
      { date: '2026-01-01', total: 14200, invested: 14200, pnl: 0 },
      { date: '2026-02-01', total: 15000, invested: 15000, pnl: 0 },
    ]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockImplementation((ids: number[], _months: number, split?: boolean) => ({
      data: split ? history(accounts) : ids.length > 0 ? savingsPoints : undefined,
      isLoading: false,
    }))

    render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.SAVINGS' }))

    const chart = screen.getByTestId('balance-chart')
    expect(chart).toBeInTheDocument()
    expect(screen.getByText('accounts.balanceHistory')).toBeInTheDocument()
    expect(chart).toHaveAttribute('data-show-invested', 'false')
    expect(JSON.parse(chart.getAttribute('data-chart') ?? '[]')).toEqual(savingsPoints)
    expect(screen.queryByTestId('pnl-chart')).not.toBeInTheDocument()
    expect(useHistory).toHaveBeenCalledWith([2, 3], 1200)
  })

  it('fetches the full cash history once, offers no 24H range and keeps the chart mounted across ranges', () => {
    const accounts = [cashAccount(1, 'CHECKING', 2500)]
    const checkingPoints: NetWorthPoint[] = [
      { date: '2026-01-01', total: 2100, invested: 2100, pnl: 0 },
      { date: '2026-02-01', total: 2500, invested: 2500, pnl: 0 },
    ]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockImplementation((ids: number[], _months: number, split?: boolean) => ({
      data: split ? history(accounts) : ids.length > 0 ? checkingPoints : undefined,
      isLoading: false,
    }))

    render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.CHECKING' }))

    expect(screen.getByTestId('balance-chart')).toHaveAttribute('data-ranges', '7D,1M,3M,YTD,1Y,ALL')

    fireEvent.click(screen.getByRole('button', { name: 'range-all' }))
    expect(screen.getByTestId('balance-chart')).toHaveAttribute('data-range', 'ALL')
    const cashCalls = useHistory.mock.calls.filter(([ids, , split]) => !split && (ids as number[]).length > 0)
    expect(cashCalls.length).toBeGreaterThan(0)
    expect(cashCalls.every(([, months]) => months === 1200)).toBe(true)
  })

  it('keeps the PnL chart unchanged for ALL and investment filters and renders no balance chart there', () => {
    const accounts = [
      cashAccount(1, 'CHECKING', 2500),
      cashAccount(2, 'LIVRET_A', 10000),
      investmentAccount(3, 'PEA', 15000),
      investmentAccount(4, 'OTHER', 700),
    ]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)

    // ALL filter keeps PnL chart, never balance chart
    expect(screen.getByTestId('pnl-chart')).toBeInTheDocument()
    expect(screen.queryByTestId('balance-chart')).not.toBeInTheDocument()

    // STOCKS filter keeps PnL chart, never balance chart
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.STOCKS' }))
    expect(screen.getByTestId('pnl-chart')).toBeInTheDocument()
    expect(screen.queryByTestId('balance-chart')).not.toBeInTheDocument()

    // OTHER filter shows neither chart
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.OTHER' }))
    expect(screen.queryByTestId('pnl-chart')).not.toBeInTheDocument()
    expect(screen.queryByTestId('balance-chart')).not.toBeInTheDocument()
  })

  it('does not render the balance chart when the cash filter matches no account', () => {
    const accounts = [investmentAccount(1, 'PEA', 15000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: [], isLoading: false })

    render(<AccountsPage />)
    fireEvent.pointerDown(screen.getByRole('button', { name: 'accounts.filters.more' }))
    fireEvent.click(screen.getByRole('menuitem', { name: 'accounts.filters.CHECKING' }))

    expect(screen.queryByText('accounts.balanceHistory')).not.toBeInTheDocument()
    expect(screen.queryByTestId('balance-chart')).not.toBeInTheDocument()
    expect(screen.queryByTestId('pnl-chart')).not.toBeInTheDocument()
  })

  it('keeps the card and its range selector when the cash history is empty, so ALL stays reachable', () => {
    useAccounts.mockReturnValue({ data: [cashAccount(1, 'CHECKING', 2500)], isLoading: false })
    useHistory.mockReturnValue({ data: [], isLoading: false })

    render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.CHECKING' }))

    expect(screen.getByText('accounts.balanceHistory')).toBeInTheDocument()
    expect(screen.getByTestId('balance-chart')).toHaveAttribute('data-chart', '[]')

    fireEvent.click(screen.getByRole('button', { name: 'range-all' }))
    expect(screen.getByTestId('balance-chart')).toHaveAttribute('data-range', 'ALL')
  })

  it('shows a skeleton in the card while the cash history first loads', () => {
    useAccounts.mockReturnValue({ data: [cashAccount(1, 'CHECKING', 2500)], isLoading: false })
    useHistory.mockReturnValue({ data: undefined, isLoading: true })

    render(<AccountsPage />)
    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.CHECKING' }))

    expect(screen.getByText('accounts.balanceHistory')).toBeInTheDocument()
    expect(screen.queryByTestId('balance-chart')).not.toBeInTheDocument()
  })

  it('renders account cards and nested pocket cards as accessible links', () => {
    const wallet: Account = { ...cashAccount(10, 'CHECKING', 500), name: 'Main Wallet', provider: 'Revolut' }
    const pocket: Account = { ...cashAccount(11, 'LIVRET_A', 200), name: 'Holiday Pocket', parentAccountId: 10 }
    useAccounts.mockReturnValue({ data: [wallet, pocket], isLoading: false })
    useHistory.mockReturnValue({ data: [], isLoading: false })

    render(<AccountsPage />)

    // A row's link reads its name, then the line under it.
    expect(screen.getByRole('link', { name: /^Main Wallet/ })).toHaveAttribute('href', '/accounts/10')
    expect(screen.getByRole('link', { name: /Holiday Pocket/ })).toHaveAttribute('href', '/accounts/11')
  })
})

describe('AccountsPage lazy AddAccountModal', () => {
  beforeEach(() => {
    addAccountModalSpy.mockClear()
    useAccounts.mockReturnValue({ data: [property(1, 2500)], isLoading: false })
    useHistory.mockReturnValue({ data: [], isLoading: false })
  })

  it('does not mount AddAccountModal until the user opens it', async () => {
    render(<AccountsPage />)

    expect(addAccountModalSpy).not.toHaveBeenCalled()
    expect(screen.queryByTestId('add-account-modal')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'accounts.addAccount' }))
    const modal = await screen.findByTestId('add-account-modal')
    expect(modal).toHaveAttribute('data-open', 'true')
    expect(useHistory).toHaveBeenCalledWith([1], 1200, true)
  })
})

describe('AccountsPage - cards moved from the home page', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  it('shows the property position under Immobilier only', () => {
    const accounts = [property(1, 300000, 250000), investmentAccount(2, 'PEA', 10000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    expect(screen.queryByTestId('property-summary')).not.toBeInTheDocument()

    selectRealEstate()
    expect(screen.getByTestId('property-summary')).toHaveAttribute('data-enabled', 'true')
  })

  it('lists every position under All, and not under a category', () => {
    const accounts = [property(1, 300000, 250000), investmentAccount(2, 'PEA', 10000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    expect(screen.getByTestId('holdings-card')).toBeInTheDocument()

    selectRealEstate()
    expect(screen.queryByTestId('holdings-card')).not.toBeInTheDocument()
  })
})

describe('AccountsPage - grouped account list', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  // The figure as the page's own formatter prints it: the money guard keeps every currency
  // symbol in the formatter, tests too.
  const fr = makeMoneyFormatter({ hidden: false, locale: localeFromLanguage('fr') })
  // Testing Library reads the page's no-break spaces as plain ones, and compares a string as is.
  const shown = (value: number) => fr.amount(value).replace(/\s/g, ' ')

  it('files accounts under their family, current accounts first, and drops the headings under a filter', () => {
    const accounts = [investmentAccount(1, 'PEA', 1000), { ...investmentAccount(2, 'OTHER', 50), type: 'CHECKING' } as Account]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual([
      'accounts.filters.CHECKING',
      'accounts.filters.STOCKS',
    ])

    fireEvent.click(screen.getByRole('button', { name: 'accounts.filters.STOCKS' }))
    expect(screen.queryAllByRole('heading', { level: 2 })).toHaveLength(0)
    expect(screen.getByRole('link', { name: /^Compte 1/ })).toHaveAttribute('href', '/accounts/1')
  })

  it('totals only the member\'s share of a co-owned property and its mortgage', () => {
    const house = { ...property(1, 400000), sharePercent: 50 } as Account
    const mortgage = { ...investmentAccount(2, 'OTHER', 300000), type: 'LOAN', sharePercent: 50 } as Account
    useAccounts.mockReturnValue({ data: [house, mortgage], isLoading: false })
    useHistory.mockReturnValue({ data: history([house, mortgage]), isLoading: false })

    render(<AccountsPage />)

    // 50 % of 400 000 owned, less 50 % of 300 000 owed. The full value counted 100 000.
    expect(screen.getByText(shown(50000))).toBeInTheDocument()
    expect(screen.queryByText(shown(100000))).not.toBeInTheDocument()
  })
})

