import '@testing-library/jest-dom/vitest'
import type { ReactNode } from 'react'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { act, fireEvent, render, screen } from '@testing-library/react'
import type {
  Account,
  PeerLoanOverviewEntry,
  PeerLoansOverview,
  RealEstateMetadata,
  RealEstateSummary,
} from '@/types/api'
import type { NetWorthPoint } from '@/features/history/api'
import { SLOW_AFTER_MS } from '@/components/shared/SlowLoadingNotice'
import { makeMoneyFormatter } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'

const useAccounts = vi.fn()
const useHistory = vi.fn()
const usePeerLoansOverview = vi.fn<() => { data: PeerLoansOverview | undefined }>(() => ({ data: undefined }))
const useRealEstateSummary = vi.fn<(enabled: boolean) => { data: RealEstateSummary | undefined }>(() => ({ data: undefined }))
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
  useRealEstateSummary: (enabled: boolean) => useRealEstateSummary(enabled),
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
// It fetches on its own; these cases only decide where the page shows it.
vi.mock('./PositionsCard', () => ({
  // The accounts whose positions the card is asked to list, in id order.
  PositionsCard: ({ accountIds }: { accountIds: ReadonlySet<number> }) => (
    <div data-testid="positions-card" data-accounts={[...accountIds].sort((a, b) => a - b).join(',')} />
  ),
}))
// The curve itself is ValueChart's own business: here, only which amounts reach it.
vi.mock('@/components/shared/ValueChart', () => ({
  ValueChart: ({ points, label }: { points: { t: number; total: number }[]; label: string }) => (
    <div data-testid="value-chart" data-totals={points.map((p) => p.total).join(',')} data-label={label} />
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
// Astryx's menus and tabs read the pointer and the screen size.
vi.stubGlobal('matchMedia', (query: string) => ({
  matches: false,
  media: query,
  onchange: null,
  addEventListener: () => {},
  removeEventListener: () => {},
  addListener: () => {},
  removeListener: () => {},
  dispatchEvent: () => false,
}))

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

function investmentAccount(id: number, type: 'PEA' | 'PER' | 'PRECIOUS_METALS' | 'OTHER' | 'CROWDFUNDING', balanceEur: number): Account {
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

// The figure as the page's own formatter prints it: the money guard keeps every currency
// symbol in the formatter, tests too.
const fr = makeMoneyFormatter({ hidden: false, locale: localeFromLanguage('fr') })
// Testing Library reads the page's no-break spaces as plain ones, and compares a string as is.
const shown = (value: number) => fr.amount(value).replace(/\s/g, ' ')

// The property position is asked for under Real estate only; elsewhere it has nothing to give.
beforeEach(() => {
  useRealEstateSummary.mockReset()
  useRealEstateSummary.mockImplementation(() => ({ data: undefined }))
})

/** One figure under the summary's curve, by its id: `gain`, `debt`, `equity`, `interest`. */
const fact = (id: string) => document.querySelector(`[data-fact="${id}"]`)

/** The server's property position: one property, a mortgage, no shares in a property company. */
function realEstateSummary(overrides: Partial<RealEstateSummary> = {}): RealEstateSummary {
  return {
    grossValue: 300000,
    outstandingDebt: 0,
    netValue: 300000,
    costBasis: 250000,
    unrealizedGain: 50000,
    unrealizedGainPercent: 20,
    loanToValue: 0,
    monthlyRentalIncome: 0,
    properties: [{ accountId: 1, costBasis: 250000, unrealizedGain: 50000 } as RealEstateSummary['properties'][number]],
    paperGross: 0,
    paperDebt: 0,
    paperNet: 0,
    paper: [],
    ...overrides,
  }
}

/** Open the tab of one account type. */
function selectTab(filter: string) {
  fireEvent.click(screen.getByRole('tab', { name: `accounts.filters.${filter}` }))
}

/** Click an entry of the header's "More actions" menu. */
async function chooseMoreAction(name: string) {
  fireEvent.click(screen.getByRole('button', { name: 'accounts.moreActions' }))
  fireEvent.click(await screen.findByRole('menuitem', { name }))
}

// The card's periods count back from today: a fixed day keeps a reading "60 days ago" inside the
// year whatever day the suite runs. Only Date is faked, so `findBy*` still waits on real timers.
const TODAY = new Date(2026, 7, 15, 12)
vi.useFakeTimers({ toFake: ['Date'] })
vi.setSystemTime(TODAY)

/** `yyyy-MM-dd`, `days` before the fixed today in local time. */
function daysAgo(days: number): string {
  const d = new Date(TODAY)
  d.setDate(d.getDate() - days)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
}

/** Readings of each account's net-worth share, one row per date: `{ id: total }`. */
function split(rows: Array<[string, Record<string, number>]>): NetWorthPoint[] {
  return rows.map(([date, totals]) => ({
    date,
    total: Object.values(totals).reduce((a, b) => a + b, 0),
    invested: null,
    pnl: null,
    accounts: Object.fromEntries(Object.entries(totals).map(([id, total]) => [id, { total, invested: total, pnl: 0 }])),
  }))
}

describe('AccountsPage - a failed read', () => {
  const accounts = [{ ...investmentAccount(1, 'PEA', 1000), name: 'Mon PEA' }]

  it('keeps the accounts already read when a refresh fails, beside a retry', () => {
    const refetch = vi.fn()
    useAccounts.mockReturnValue({ data: accounts, isLoading: false, isError: true, refetch })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })
    render(<AccountsPage />)
    expect(screen.getAllByText('Mon PEA').length).toBeGreaterThan(0)
    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    expect(refetch).toHaveBeenCalledTimes(1)
  })

  it('says the page is still loading beside its placeholders', () => {
    vi.useFakeTimers()
    try {
      useAccounts.mockReturnValue({ data: undefined, isLoading: true })
      useHistory.mockReturnValue({ data: undefined, isLoading: false })
      render(<AccountsPage />)
      act(() => vi.advanceTimersByTime(SLOW_AFTER_MS))
      expect(screen.getByText('common.slowLoading.slow')).toBeInTheDocument()
    } finally {
      vi.useFakeTimers({ toFake: ['Date'] })
      vi.setSystemTime(TODAY)
    }
  })

  it('offers a retry when the history fails, rather than saying there is none', () => {
    const refetch = vi.fn()
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: undefined, isLoading: false, isError: true, refetch })
    render(<AccountsPage />)
    expect(screen.queryByText('dashboard.noHistoryForRange')).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    expect(refetch).toHaveBeenCalledTimes(1)
  })
})

describe('AccountsPage - unrealised gain', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  it('measures a property against its cost basis, not the snapshot invested amount', () => {
    const accounts = [property(1, 300000, 250000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)

    // 300 000 - 250 000 = +50 000, i.e. +20.0 %
    expect(fact('gain')).toHaveTextContent('accounts.unrealisedGain')
    expect(fact('gain')).toHaveTextContent(/\+20[.,]0\s?%/)
  })

  it('takes the gain under Real estate from the property position, fetched before the tab opens', () => {
    const accounts = [property(1, 300000, 250000), investmentAccount(2, 'PEA', 1000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })
    useRealEstateSummary.mockImplementation((enabled) => ({ data: enabled ? realEstateSummary() : undefined }))

    render(<AccountsPage />)
    // Ready when the tab opens: arriving after the card, the figures pushed the list down.
    expect(useRealEstateSummary).toHaveBeenLastCalledWith(true)
    selectTab('REAL_ESTATE')

    expect(fact('gain')).toHaveTextContent(/\+20[.,]0\s?%/)
    expect(fact('gain')).toHaveTextContent('accounts.unrealisedGain')
    // No loan: what is owed and what is left would both be the total above.
    expect(fact('debt')).toBeNull()
    expect(fact('equity')).toBeNull()
  })

  it('does not ask for a property position the member cannot have', () => {
    const accounts = [investmentAccount(2, 'PEA', 1000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)

    expect(useRealEstateSummary).toHaveBeenCalled()
    expect(useRealEstateSummary.mock.calls.every(([enabled]) => enabled === false)).toBe(true)
  })

  it('states what a mortgaged property still owes and what is left, once', () => {
    const accounts = [property(1, 300000, 250000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })
    useRealEstateSummary.mockReturnValue({
      data: realEstateSummary({ outstandingDebt: 120000, netValue: 180000, loanToValue: 40 }),
    })

    render(<AccountsPage />)
    selectTab('REAL_ESTATE')

    expect(fact('debt')).toHaveTextContent('accounts.stillOwed')
    expect(fact('debt')).toHaveTextContent(shown(120000))
    expect(fact('equity')).toHaveTextContent(shown(180000))
    // The old property card repeated the gross value, here the total, and listed the loan twice.
    expect(screen.getAllByText(shown(300000))).toHaveLength(2) // the total, and the property's row
    expect(screen.queryByText('property.summary.gross')).not.toBeInTheDocument()
  })

  it('stays silent for a property described but never given a purchase price', () => {
    // Its balance must not read as pure gain.
    const accounts = [property(1, 300000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)

    expect(fact('gain')).toBeNull()
  })

  it('does not let a basis-less property inflate the gain of the one beside it', () => {
    const accounts = [property(1, 300000, 250000), property(2, 200000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)

    // Gain stays +50 000 over a 450 000 basis (250 000 + the second property's own value),
    // not +50 000 over 250 000 and certainly not +250 000.
    expect(fact('gain')).toHaveTextContent(/\+11[.,]1\s?%/)
  })

  it('calls a negative one a loss', () => {
    const accounts = [property(1, 200000, 250000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)

    expect(fact('gain')).toHaveTextContent('accounts.unrealisedLoss')
  })

  it('publishes no partial gain when an investment account has unknown basis', () => {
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

    expect(fact('gain')).toBeNull()
  })
})

describe('AccountsPage - the selection over time', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  const checking = (id: number, balance: number, extra: Partial<Account> = {}) =>
    ({ ...investmentAccount(id, 'OTHER', balance), type: 'CHECKING', ...extra }) as Account

  it('draws net worth under All, from every account\'s reading', () => {
    const accounts = [checking(1, 2500), investmentAccount(2, 'PEA', 15000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({
      data: split([[daysAgo(60), { 1: 2000, 2: 14000 }], [daysAgo(0), { 1: 2500, 2: 15000 }]]),
      isLoading: false,
    })

    render(<AccountsPage />)

    expect(screen.getByTestId('value-chart')).toHaveAttribute('data-totals', '16000,17500')
    expect(screen.getByTestId('value-chart')).toHaveAttribute('data-label', 'dashboard.netWorth')
    // The change names its period.
    expect(screen.getByText('dashboard.periodChange.1Y')).toBeInTheDocument()
  })

  it('draws a type from its own accounts only, leaving pockets to their wallet', () => {
    const accounts = [checking(1, 2500), checking(3, 500, { parentAccountId: 1 }), investmentAccount(2, 'PEA', 15000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({
      data: split([[daysAgo(60), { 1: 2000, 2: 14000 }], [daysAgo(0), { 1: 2500, 2: 15000 }]]),
      isLoading: false,
    })

    render(<AccountsPage />)
    selectTab('CHECKING')

    expect(screen.getByTestId('value-chart')).toHaveAttribute('data-totals', '2000,2500')
    expect(screen.getByTestId('value-chart')).toHaveAttribute('data-label', 'accounts.total')
    // Cash has no cost basis: no gain line.
    expect(fact('gain')).toBeNull()
    // One request for the whole page, pockets left out: a tab only reads it differently.
    expect(useHistory).toHaveBeenCalledWith([1, 2], 1200, true)
    expect(useHistory.mock.calls.every(([, , splitArg]) => splitArg === true)).toBe(true)
  })

  it('reads debts as what is owed, positive, on the chart too', () => {
    const loan = { ...investmentAccount(1, 'OTHER', 90000), type: 'LOAN' } as Account
    const accounts = [checking(2, 1000), loan]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    // The server counts a loan against net worth: its reading is negative.
    useHistory.mockReturnValue({
      data: split([[daysAgo(60), { 1: -95000, 2: 900 }], [daysAgo(0), { 1: -90000, 2: 1000 }]]),
      isLoading: false,
    })

    render(<AccountsPage />)
    selectTab('DEBTS')

    expect(screen.getByText('accounts.stillOwed')).toBeInTheDocument()
    expect(screen.getByTestId('value-chart')).toHaveAttribute('data-totals', '95000,90000')
  })

  it('says so when the period holds fewer than two readings, and waits while they load', () => {
    const accounts = [checking(1, 2500)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: split([[daysAgo(0), { 1: 2500 }]]), isLoading: false })

    const { unmount } = render(<AccountsPage />)
    expect(screen.getByText('dashboard.noHistoryForRange')).toBeInTheDocument()
    expect(screen.queryByText('dashboard.periodChange.1Y')).not.toBeInTheDocument()
    unmount()

    useHistory.mockReturnValue({ data: undefined, isLoading: true })
    render(<AccountsPage />)
    expect(screen.queryByTestId('value-chart')).not.toBeInTheDocument()
    expect(screen.queryByText('dashboard.noHistoryForRange')).not.toBeInTheDocument()
  })

  it('switches period inside the card', () => {
    const accounts = [checking(1, 2500)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({
      data: split([[daysAgo(200), { 1: 1000 }], [daysAgo(60), { 1: 2000 }], [daysAgo(0), { 1: 2500 }]]),
      isLoading: false,
    })

    render(<AccountsPage />)
    expect(screen.getByTestId('value-chart')).toHaveAttribute('data-totals', '1000,2000,2500')

    fireEvent.click(screen.getByRole('radio', { name: 'dashboard.periods.3M' }))
    expect(screen.getByTestId('value-chart')).toHaveAttribute('data-totals', '2000,2500')
    expect(screen.getByText('dashboard.periodChange.3M')).toBeInTheDocument()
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

describe('AccountsPage - loans to relatives', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  /** A loan to a relative, as an account and as the overview describes it. */
  function peerLoan(id: number, name: string, remaining: number, entry: Partial<PeerLoanOverviewEntry> = {}) {
    const account = {
      id,
      name,
      type: 'PEER_LOAN',
      provider: null,
      currency: 'EUR',
      currentBalance: remaining,
      currentBalanceEur: remaining,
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
    } as Account
    const overview: PeerLoanOverviewEntry = {
      accountId: id,
      name,
      principal: 3000,
      principalRemaining: remaining,
      repaidPct: 50,
      interestAccrued: 0,
      interestReceived: 0,
      closedAt: null,
      ...entry,
    }
    return { account, overview }
  }

  function overviewOf(loans: PeerLoanOverviewEntry[], interestAccrued = 0): PeerLoansOverview {
    return {
      totalOutstanding: loans.reduce((sum, loan) => sum + loan.principalRemaining, 0),
      openCount: loans.filter((loan) => !loan.closedAt).length,
      closedCount: loans.filter((loan) => loan.closedAt).length,
      interestAccrued,
      loans,
      history: [],
    }
  }

  it('hides a closed loan by default, and offers it back when every loan is closed', async () => {
    const camille = peerLoan(99, 'Camille', 0, { repaidPct: 100, closedAt: '2026-11-05' })
    useAccounts.mockReturnValue({ data: [camille.account], isLoading: false })
    useHistory.mockReturnValue({ data: history([camille.account]), isLoading: false })
    usePeerLoansOverview.mockReturnValue({ data: overviewOf([camille.overview]) })

    render(<AccountsPage />)
    // Not an active account.
    expect(screen.queryByText('Camille')).not.toBeInTheDocument()

    selectTab('RECEIVABLES')
    // Rather than "no account", the tab says why it is empty.
    expect(screen.queryByText('Camille')).not.toBeInTheDocument()
    expect(screen.getByText('accounts.allLoansClosed')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'accounts.showClosedLoans' }))
    expect(screen.getByText('Camille')).toBeInTheDocument()
    expect(screen.getByText('peerLoan.summary.closed')).toBeInTheDocument()
    // The More menu hides it again.
    await chooseMoreAction('accounts.hideClosedLoans')
    expect(screen.queryByText('Camille')).not.toBeInTheDocument()
  })

  it('sums what relatives owe like any type, with a late loan flagged on its own row', () => {
    const jean = peerLoan(16, 'Jean', 1500, { installmentsBehind: 2, expectedBack: '2027-02-01' })
    const sophie = peerLoan(17, 'Sophie', 1000, { installmentsBehind: 0 })
    useAccounts.mockReturnValue({ data: [jean.account, sophie.account], isLoading: false })
    useHistory.mockReturnValue({ data: history([jean.account, sophie.account]), isLoading: false })
    usePeerLoansOverview.mockReturnValue({ data: overviewOf([jean.overview, sophie.overview], 14.48) })

    render(<AccountsPage />)
    selectTab('RECEIVABLES')

    expect(screen.getByText('accounts.owedToYou')).toBeInTheDocument()
    expect(screen.getByText(shown(2500))).toBeInTheDocument()
    expect(fact('interest')).toHaveTextContent(shown(14.48))
    // Each amount once: the overview table repeated every row's.
    expect(screen.queryByRole('table')).not.toBeInTheDocument()
    expect(screen.getAllByText(shown(1500))).toHaveLength(1)
    // Only the loan behind its plan carries a state; one on time says nothing.
    const late = screen.getAllByText('peerLoan.overview.status.behind')
    expect(late).toHaveLength(1)
    expect(late[0].closest('li')).toHaveTextContent('Jean')
    expect(screen.getAllByText(/peerLoan\.row\.repaid/)).toHaveLength(2)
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
    selectTab('METALS')

    expect(screen.getByText('Compte 1')).toBeInTheDocument()
    expect(screen.queryByText('Compte 2')).not.toBeInTheDocument()
  })

  it('lists a crowdfunding account under its own filter, no longer under Autre', () => {
    const accounts = [investmentAccount(3, 'CROWDFUNDING', 9000), investmentAccount(2, 'OTHER', 700)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })
    render(<AccountsPage />)

    selectTab('CROWDFUNDING')
    expect(screen.getByText('Compte 3')).toBeInTheDocument()
    expect(screen.queryByText('Compte 2')).not.toBeInTheDocument()
    selectTab('OTHER')
    expect(screen.getByText('Compte 2')).toBeInTheDocument()
    expect(screen.queryByText('Compte 3')).not.toBeInTheDocument()
  })

  it('keeps an OTHER account reachable under its own filter', () => {
    render(<AccountsPage />)
    selectTab('OTHER')

    expect(screen.getByText('Compte 2')).toBeInTheDocument()
    expect(screen.queryByText('Compte 1')).not.toBeInTheDocument()
  })

  it('offers a tab only for the types the member holds, in the list\'s order', () => {
    render(<AccountsPage />)

    // By name: a tab also holds a hidden bold copy of its label, which keeps its width steady.
    const tabs = screen.getAllByRole('tab')
    expect(tabs).toHaveLength(3)
    ;['ALL', 'METALS', 'OTHER'].forEach((f, i) => expect(tabs[i]).toHaveAccessibleName(`accounts.filters.${f}`))
    expect(screen.getByRole('tab', { name: 'accounts.filters.ALL' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-label', 'accounts.filters.ALL')

    selectTab('OTHER')
    expect(screen.getByRole('tab', { name: 'accounts.filters.OTHER' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-label', 'accounts.filters.OTHER')
  })

  it('hands over to All when the open tab loses its last account', () => {
    const { rerender } = render(<AccountsPage />)
    selectTab('OTHER')

    useAccounts.mockReturnValue({ data: [investmentAccount(1, 'PRECIOUS_METALS', 5000)], isLoading: false })
    rerender(<AccountsPage />)

    expect(screen.getByRole('tab', { name: 'accounts.filters.ALL' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByText('Compte 1')).toBeInTheDocument()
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

  it('shows arrange controls on shared cards and sends every visible id', async () => {
    const accounts = [checking(1, { isOwner: true }), checking(2, { isOwner: false })]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: [], isLoading: false })

    render(<AccountsPage />)
    await chooseMoreAction('accounts.reorder')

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

  it('trades the header for a single Done button while arranging', async () => {
    useAccounts.mockReturnValue({ data: [checking(1, { isOwner: true }), { ...checking(2), type: 'PEA' } as Account], isLoading: false })
    useHistory.mockReturnValue({ data: [], isLoading: false })

    render(<AccountsPage />)
    await chooseMoreAction('accounts.reorder')

    expect(screen.queryByRole('button', { name: 'accounts.addAccount' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'accounts.moreActions' })).not.toBeInTheDocument()
    // Arranging covers every account: the type tabs step aside.
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument()
    expect(screen.queryByRole('tabpanel')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'accounts.doneReordering' }))
    expect(screen.getByRole('button', { name: 'accounts.addAccount' })).toBeInTheDocument()
    expect(screen.queryAllByRole('button', { name: 'accounts.moveUp' })).toHaveLength(0)
  })
})

describe('AccountsPage - header actions', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  it('keeps one main action and puts the rest behind More', async () => {
    const accounts = [investmentAccount(1, 'PEA', 1000), property(2, 300000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)

    expect(screen.getByRole('button', { name: 'accounts.addAccount' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'accounts.export.button' })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'accounts.moreActions' }))
    expect(await screen.findByRole('menuitem', { name: 'accounts.reorder' })).toBeInTheDocument()
    expect(screen.getByRole('menuitem', { name: 'accounts.export.button' })).toBeInTheDocument()
    // The connections left the account menu for Accounts, which they feed.
    expect(screen.getByRole('menuitem', { name: 'sync.connections' })).toHaveAttribute('href', '/sync')
  })

  it('adds a property, or an SCPI from More, under Real estate', async () => {
    const accounts = [investmentAccount(1, 'PEA', 1000), property(2, 300000)]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    selectTab('REAL_ESTATE')

    expect(screen.getByRole('button', { name: 'property.add.action' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'accounts.moreActions' }))
    expect(await screen.findByRole('menuitem', { name: 'scpi.add.action' })).toBeInTheDocument()
    expect(screen.getByRole('menuitem', { name: 'sync.connections' })).toHaveAttribute('href', '/sync')
    // Arranging is for "All" only.
    expect(screen.queryByRole('menuitem', { name: 'accounts.reorder' })).not.toBeInTheDocument()
  })
})

describe('AccountsPage - accounts as links', () => {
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

  it('filters a pocket by its wallet while filtering standalone savings by their own type', () => {
    const accounts = [
      cashAccount(10, 'CHECKING', 500, { name: 'Main Wallet' }),
      cashAccount(11, 'LIVRET_A', 200, { name: 'Holiday Pocket', parentAccountId: 10 }),
      cashAccount(12, 'LDDS', 300, { name: 'Standalone savings' }),
    ]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })
    render(<AccountsPage />)

    selectTab('CHECKING')
    expect(screen.getByText('Main Wallet')).toBeInTheDocument()
    expect(screen.getByText('Holiday Pocket')).toBeInTheDocument()
    expect(screen.queryByText('Standalone savings')).not.toBeInTheDocument()

    selectTab('SAVINGS')
    expect(screen.getByText('Standalone savings')).toBeInTheDocument()
    expect(screen.queryByText('Main Wallet')).not.toBeInTheDocument()
    expect(screen.queryByText('Holiday Pocket')).not.toBeInTheDocument()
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

  it("asks for the positions of the open tab's accounts and of their pockets", () => {
    const accounts = [
      property(1, 300000, 250000),
      investmentAccount(2, 'PEA', 10000),
      { ...investmentAccount(3, 'OTHER', 2500), type: 'CHECKING' } as Account,
      // A pocket follows its wallet: listed under it, its positions go with it.
      { ...investmentAccount(4, 'OTHER', 300), type: 'CHECKING', parentAccountId: 3 } as Account,
    ]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    expect(screen.getByTestId('positions-card')).toHaveAttribute('data-accounts', '1,2,3,4')

    selectTab('STOCKS')
    expect(screen.getByTestId('positions-card')).toHaveAttribute('data-accounts', '2')

    selectTab('CHECKING')
    expect(screen.getByTestId('positions-card')).toHaveAttribute('data-accounts', '3,4')
  })
})

describe('AccountsPage - grouped account list', () => {
  beforeEach(() => {
    useAccounts.mockReset()
    useHistory.mockReset()
    usePeerLoansOverview.mockReturnValue({ data: undefined })
  })

  it('files accounts under their family, current accounts first, and drops the headings under a filter', () => {
    const accounts = [investmentAccount(1, 'PEA', 1000), { ...investmentAccount(2, 'OTHER', 50), type: 'CHECKING' } as Account]
    useAccounts.mockReturnValue({ data: accounts, isLoading: false })
    useHistory.mockReturnValue({ data: history(accounts), isLoading: false })

    render(<AccountsPage />)
    expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)).toEqual([
      'accounts.filters.CHECKING',
      'accounts.filters.STOCKS',
    ])

    selectTab('STOCKS')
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

