import '@testing-library/jest-dom/vitest'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import type { Account, AccountType, PeerLoanOverviewEntry } from '@/types/api'
import { AccountGroupList } from './AccountGroupList'
import { groupAccountEntries, type AccountEntry } from './account-list'

vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: Record<string, unknown>) =>
      opts
        ? `${key}(${Object.entries(opts)
            .map(([k, v]) => `${k}=${String(v)}`)
            .join(',')})`
        : key,
  }),
}))

vi.mock('@/hooks/use-money', () => ({
  useMoney: () => ({ amount: (v: number, currency?: string) => `${v} ${currency ?? 'EUR'}` }),
}))

vi.mock('@/features/accounts/hooks', () => ({
  // The bank behind a bridge has no logo in these cases: every row falls back to its glyph.
  useInstitutionLogoUrl: () => () => null,
}))

vi.mock('@/lib/utils', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/lib/utils')>()),
  // Whatever the test runner's locale, a share and a date read the same.
  formatPercent: (points: number) => `${Math.round(points)} %`,
  formatSince: () => 'some days ago',
  formatDate: (date: string) => `date(${date})`,
}))

// Astryx reads the reduced-motion and pointer queries, which jsdom does not implement.
beforeEach(() => {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }))
})

afterEach(() => {
  vi.unstubAllGlobals()
})

// A row measures a date's age against today: a fixed day keeps "3 days ago" stale and "a few hours
// ago" fresh whatever day the suite runs. Only Date is faked, so timers still run.
const TODAY = new Date('2026-08-15T12:00:00Z')
vi.useFakeTimers({ toFake: ['Date'] })
vi.setSystemTime(TODAY)

const DAY_MS = 24 * 60 * 60 * 1000
const daysAgo = (days: number) => new Date(TODAY.getTime() - days * DAY_MS).toISOString()

function account(id: number, type: AccountType, extra: Partial<Account> = {}): Account {
  return {
    id,
    name: `Account ${id}`,
    type,
    provider: 'Example Bank',
    currency: 'EUR',
    currentBalance: 100,
    currentBalanceEur: 100,
    lastSyncedAt: null,
    isManual: true,
    color: '#6366f1',
    logoUrl: null,
    logoKey: null,
    listPosition: null,
    listCollapsed: false,
    ...extra,
  } as Account
}

function renderList(entries: AccountEntry[], props: Partial<Parameters<typeof AccountGroupList>[0]> = {}) {
  return render(
    <AccountGroupList
      groups={groupAccountEntries(entries)}
      showHeadings
      peerLoans={new Map()}
      {...props}
    />,
  )
}

const entry = (a: Account, pockets: Account[] = []): AccountEntry => ({ account: a, pockets })
const row = (name: string) => screen.getByText(name).closest('li') as HTMLElement

describe('AccountGroupList', () => {
  it('heads each group with its name and total, one row per account linking to it', () => {
    renderList([entry(account(1, 'CHECKING')), entry(account(2, 'LIVRET_A', { currentBalanceEur: 250 }))])

    const headings = screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent)
    expect(headings).toEqual(['accounts.filters.CHECKING', 'accounts.filters.SAVINGS'])
    const savings = screen.getByRole('heading', { name: 'accounts.filters.SAVINGS' })
    expect(within(savings.parentElement as HTMLElement).getByText('250 EUR')).toBeInTheDocument()
    expect(within(row('Account 2')).getByRole('link')).toHaveAttribute('href', '/accounts/2')
  })

  it('lays several groups out in two columns on a wide page, and a single one across it', () => {
    const columns = (container: HTMLElement) => container.querySelector('[class*="columns-2"]')
    const { container, unmount } = renderList([entry(account(1, 'CHECKING')), entry(account(2, 'LIVRET_A'))])
    expect(columns(container)).not.toBeNull()
    unmount()

    // One group, a type's tab: alone in the first column it left the second one empty.
    const single = renderList([entry(account(1, 'CHECKING'))], { showHeadings: false })
    expect(columns(single.container)).toBeNull()
  })

  it('names the type only where a group mixes several, and the bank only when the name does not', () => {
    renderList([
      entry(account(1, 'CHECKING', { name: 'Example Bank current' })),
      entry(account(2, 'CHECKING')),
      entry(account(3, 'LEP')),
      entry(account(4, 'LIVRET_A')),
    ])

    // Both current accounts are current accounts: the heading says so.
    expect(within(row('Example Bank current')).queryByText(/Example Bank$/)).not.toBeInTheDocument()
    expect(within(row('Account 2')).getByText('Example Bank')).toBeInTheDocument()
    // Savings mixes a LEP and a Livret A: each says which.
    expect(within(row('Account 3')).getByText('accountTypes.lep · Example Bank')).toBeInTheDocument()
  })

  it('names the bank a bridge reaches, never the bridge as a third word', () => {
    renderList([
      entry(account(1, 'LEP', { provider: 'Bridge', institution: { name: 'Example Bank' } as Account['institution'] })),
      entry(account(2, 'LIVRET_A')),
    ])
    expect(within(row('Account 1')).getByText('accountTypes.lep · Example Bank')).toBeInTheDocument()
    expect(within(row('Account 1')).queryByText(/viaProvider/)).not.toBeInTheDocument()
  })

  it('shows the member\'s part of a co-owned account, and says it is a part', () => {
    renderList([entry(account(1, 'REAL_ESTATE', { currentBalanceEur: 400000, sharePercent: 50 }))])

    const house = row('Account 1')
    expect(within(house).getByText('accounts.shareBadge(percent=50 %)')).toBeInTheDocument()
    expect(within(house).getByText('200000 EUR')).toBeInTheDocument()
  })

  it('reads a debt as what is owed, with what was borrowed beside it', () => {
    renderList([
      entry(account(1, 'LOAN', { currentBalanceEur: 8500, debt: { borrowedAmount: 19000 } as Account['debt'] })),
      entry(account(2, 'CREDIT_CARD', { currentBalanceEur: -400 })),
    ])

    expect(within(row('Account 1')).getByText('8500 EUR')).toBeInTheDocument()
    expect(within(row('Account 1')).getByText('19000 EUR')).toBeInTheDocument()
    expect(within(row('Account 2')).getByText('400 EUR')).toBeInTheDocument()
  })

  it('says when a connected account last synced, and warns once it stopped (#1421)', () => {
    renderList([
      entry(account(1, 'CHECKING', { isManual: false, lastSyncedAt: daysAgo(3) })),
      entry(account(2, 'CHECKING', { isManual: false, lastSyncedAt: daysAgo(0.1) })),
      // A figure the member types in has no session to lose.
      entry(account(3, 'CHECKING', { isManual: true, lastSyncedAt: daysAgo(30) })),
      // Connected but never synced: no date to give.
      entry(account(4, 'CHECKING', { isManual: false, lastSyncedAt: null })),
    ])

    const stale = within(row('Account 1')).getByText('accounts.syncedSince(time=some days ago)')
    expect(stale).toHaveAttribute('data-sync-stale', 'true')
    // A healthy connected account still says it syncs: without the line it read like a manual one.
    const fresh = within(row('Account 2')).getByText('accounts.syncedSince(time=some days ago)')
    expect(fresh).not.toHaveAttribute('data-sync-stale')
    expect(fresh).toHaveClass('text-muted-foreground')
    expect(within(row('Account 3')).queryByText(/accounts\.syncedSince/)).not.toBeInTheDocument()
    expect(within(row('Account 4')).queryByText(/accounts\.syncedSince/)).not.toBeInTheDocument()
  })

  it('warns about a property valuation older than two months, on its own monthly scale', () => {
    const property = (id: number, valuedDaysAgo: number) =>
      account(id, 'REAL_ESTATE', {
        realEstate: { propertyKind: 'HOUSE', city: 'Lyon', lastValuedAt: daysAgo(valuedDaysAgo) } as Account['realEstate'],
      })
    renderList([entry(property(1, 70)), entry(property(2, 20))])

    expect(within(row('Account 1')).getByText(/accounts\.lastValuation/)).toBeInTheDocument()
    expect(within(row('Account 2')).queryByText(/accounts\.lastValuation/)).not.toBeInTheDocument()
    expect(within(row('Account 2')).getByText('property.kind.HOUSE · Lyon')).toBeInTheDocument()
  })

  it('says how far a loan to a relative is repaid, and flags only a late or closed one', () => {
    const loan = (accountId: number, entry: Partial<PeerLoanOverviewEntry>): PeerLoanOverviewEntry => ({
      accountId,
      name: `Account ${accountId}`,
      principal: 3000,
      principalRemaining: 1500,
      repaidPct: 43,
      interestAccrued: 0,
      interestReceived: 0,
      closedAt: null,
      ...entry,
    })
    const peerLoans = new Map([
      [1, loan(1, { installmentsBehind: 5, expectedBack: '2027-02-01' })],
      [2, loan(2, { installmentsBehind: 0 })],
      [3, loan(3, { repaidPct: 100, closedAt: '2026-11-05', expectedBack: '2026-10-01' })],
    ])
    renderList([1, 2, 3].map((id) => entry(account(id, 'PEER_LOAN'))), { peerLoans })

    // The delay leads the line under the name, as text that wraps: a badge cut it at 360px.
    const late = within(row('Account 1')).getByText('peerLoan.overview.status.behind(count=5)')
    expect(late).toHaveClass('text-destructive')
    expect(late.closest('.astryx-badge')).toBeNull()
    // The share alone: the date it is due back is on the loan's page.
    expect(within(row('Account 1')).getByText(/^peerLoan\.row\.repaid\(pct=43\s?%\)$/)).toBeInTheDocument()
    expect(within(row('Account 1')).queryByText(/expectedBack/)).not.toBeInTheDocument()
    // On time: no state to report, and no date it was never given.
    expect(within(row('Account 2')).queryByText(/status\.behind/)).not.toBeInTheDocument()
    expect(within(row('Account 2')).getByText(/^peerLoan\.row\.repaid\(pct=43\s?%\)$/)).toBeInTheDocument()
    // Closed: the badge says so, and a date to come back no longer applies.
    expect(within(row('Account 3')).getByText('peerLoan.summary.closed')).toBeInTheDocument()
    expect(within(row('Account 3')).queryByText(/expectedBack/)).not.toBeInTheDocument()
  })

  it('lists a wallet\'s pockets under it, in their own currency, outside the group total', () => {
    const pocket = account(2, 'CHECKING', { name: 'Holidays', currentBalance: 80, currency: 'USD', parentAccountId: 1 })
    renderList([entry(account(1, 'CHECKING', { currentBalanceEur: 1000 }), [pocket])])

    expect(within(row('Holidays')).getByRole('link')).toHaveAttribute('href', '/accounts/2')
    expect(within(row('Holidays')).getByText('80 USD')).toBeInTheDocument()
    expect(screen.getAllByText('1000 EUR')).toHaveLength(2) // the wallet's row and its group's total
  })

  it('while arranging, moves inside the group and toggles collapse, with no links', () => {
    const onMove = vi.fn()
    const onToggleCollapsed = vi.fn()
    const collapsed = account(2, 'CHECKING', { listCollapsed: true })
    renderList([entry(account(1, 'CHECKING')), entry(collapsed), entry(account(3, 'PEA'))], {
      arrange: { onMove, onToggleCollapsed, isPending: false },
    })

    expect(screen.queryAllByRole('link')).toHaveLength(0)
    // The first of a group cannot go up, the last cannot go down, even with a group after it.
    // Astryx keeps a disabled button focusable and says so with aria-disabled.
    const disabled = (name: string, label: string) =>
      expect(within(row(name)).getByRole('button', { name: label })).toHaveAttribute('aria-disabled', 'true')
    disabled('Account 1', 'accounts.moveUp')
    disabled('Account 2', 'accounts.moveDown')
    disabled('Account 3', 'accounts.moveUp')

    fireEvent.click(within(row('Account 1')).getByRole('button', { name: 'accounts.moveDown' }))
    expect(onMove).toHaveBeenCalledWith(1, 1)
    fireEvent.click(within(row('Account 2')).getByRole('button', { name: 'accounts.expandAccount' }))
    expect(onToggleCollapsed).toHaveBeenCalledWith(collapsed)
  })
})
