import '@testing-library/jest-dom/vitest'
import { fireEvent, render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Account } from '@/types/api'

const hooks = vi.hoisted(() => ({
  useAccounts: vi.fn(),
  usePnl: vi.fn(),
}))

vi.mock('@/features/accounts/hooks', () => ({ useAccounts: hooks.useAccounts }))
vi.mock('@/features/dashboard/hooks', () => ({ usePnl: hooks.usePnl }))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({ t: (key: string) => key === 'goals.noData' ? '—' : key }),
}))
vi.mock('@/components/shared/CurrencyDisplay', () => ({
  CurrencyDisplay: ({ value, currency, className }: { value: number; currency?: string; className?: string }) => (
    <span data-testid="currency" className={className}>{value}{currency ? ` ${currency}` : ''}</span>
  ),
}))

const { FavouriteAccounts } = await import('./FavouriteAccounts')

function account(id: number, name: string, extra: Partial<Account> = {}): Account {
  return {
    id, name, type: 'CHECKING', provider: null, currency: 'EUR',
    currentBalance: 100 * id, currentBalanceEur: 100 * id, lastSyncedAt: null, isManual: true,
    color: '#000000', ticker: null, logoUrl: null, logoKey: null, createdAt: '2026-01-01T00:00:00Z',
    hidden: false, listPosition: null, listCollapsed: false, ...extra,
  }
}

const PNL = {
  total: 1500, invested: 1000, pnl: 500, pnlPercent: 50, valueAtFrom: 1200, rangePnl: 300, rangePnlPercent: 25,
}

function renderFavourites(props: { holdingAccountIds?: number[]; pnlFromDate?: string } = {}) {
  return render(
    <MemoryRouter>
      <FavouriteAccounts
        holdingAccountIds={new Set(props.holdingAccountIds ?? [])}
        pnlFromDate={props.pnlFromDate}
        range={props.pnlFromDate ? '1Y' : 'ALL'}
      />
    </MemoryRouter>,
  )
}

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

describe('FavouriteAccounts', () => {
  beforeEach(() => {
    hooks.usePnl.mockReset().mockReturnValue({ data: undefined, isLoading: false })
  })

  it('renders nothing when no account is pinned', () => {
    hooks.useAccounts.mockReturnValue({ data: [account(1, 'Checking'), account(2, 'Savings')] })
    const { container } = renderFavourites()
    expect(container).toBeEmptyDOMElement()
  })

  it('shows one card per pinned visible account using live EUR valuation', () => {
    hooks.useAccounts.mockReturnValue({
      data: [
        account(1, 'Checking'),
        account(2, 'Wallet', { dashboardPinned: true, currency: 'USD', currentBalance: 0, currentBalanceEur: 12500 }),
        account(3, 'PEA', { dashboardPinned: true, type: 'PEA', currentBalance: 500, currentBalanceEur: 1500 }),
        account(4, 'Hidden pinned', { dashboardPinned: true, hidden: true }),
      ],
    })
    renderFavourites()

    const links = screen.getAllByRole('link')
    expect(links.map(l => l.getAttribute('href'))).toEqual(['/accounts/2', '/accounts/3'])
    expect(links[0]).toHaveAccessibleName('Wallet')
    // Astryx's card puts its link beside the content, as a hidden element the whole card answers
    // for: the figures are read from the card itself.
    const cards = links.map(l => l.parentElement as HTMLElement)
    expect(within(cards[0]).getByText('Wallet')).toBeInTheDocument()
    expect(within(cards[0]).getByTestId('currency')).toHaveTextContent('12500')
    expect(within(cards[0]).getByTestId('currency')).toHaveClass('text-foreground')
    expect(within(cards[1]).getByTestId('currency')).toHaveTextContent('1500')
    expect(screen.queryByText('Checking')).not.toBeInTheDocument()
    expect(screen.queryByText('Hidden pinned')).not.toBeInTheDocument()
  })

  it('does not pass an old performance for a current one when its refresh fails', () => {
    hooks.useAccounts.mockReturnValue({ data: [account(3, 'PEA', { dashboardPinned: true, type: 'PEA' })] })
    hooks.usePnl.mockReturnValue({ data: { pnl: 1200, pnlPercent: 5 }, isLoading: false, isError: true })
    renderFavourites({ holdingAccountIds: [3] })
    expect(screen.getByText('common.error')).toBeInTheDocument()
  })

  it('says a performance could not be read rather than that there is none', () => {
    hooks.useAccounts.mockReturnValue({ data: [account(3, 'PEA', { dashboardPinned: true, type: 'PEA' })] })
    hooks.usePnl.mockReturnValue({ data: undefined, isLoading: false, isError: true })
    renderFavourites({ holdingAccountIds: [3] })
    expect(screen.getByText('common.error')).toBeInTheDocument()
    expect(screen.queryByText('goals.noData')).not.toBeInTheDocument()
  })

  it('renders a pinned loan as a negative figure in neutral ink', () => {
    hooks.useAccounts.mockReturnValue({
      data: [account(14, 'Mortgage', { dashboardPinned: true, type: 'LOAN', currentBalance: 200000, currentBalanceEur: 168400 })],
    })
    renderFavourites()

    const balance = screen.getByTestId('currency')
    expect(balance).toHaveTextContent('-168400')
    expect(balance).toHaveClass('text-foreground')
    expect(balance).not.toHaveClass('text-destructive')
  })

  it('weights a shared pinned account by the viewer share and displays the share badge', () => {
    hooks.useAccounts.mockReturnValue({
      data: [account(5, 'Joint PEA', { dashboardPinned: true, type: 'PEA', currentBalanceEur: 10000, sharePercent: 50 })],
    })
    renderFavourites()

    expect(screen.getByTestId('currency')).toHaveTextContent('5000')
    expect(screen.getByText(/^50\s*%$/)).toBeInTheDocument()
  })

  it('orders the cards like the account list: manual positions first', () => {
    hooks.useAccounts.mockReturnValue({
      data: [
        account(1, 'First', { dashboardPinned: true }),
        account(2, 'Second', { dashboardPinned: true, listPosition: 1 }),
        account(3, 'Third', { dashboardPinned: true, listPosition: 0 }),
      ],
    })
    renderFavourites()
    expect(screen.getAllByRole('link').map(l => l.getAttribute('href')))
      .toEqual(['/accounts/3', '/accounts/2', '/accounts/1'])
  })

  it('shows range performance only for an account with holdings', () => {
    hooks.useAccounts.mockReturnValue({
      data: [account(2, 'Cash', { dashboardPinned: true }), account(3, 'PEA', { dashboardPinned: true, type: 'PEA' })],
    })
    hooks.usePnl.mockImplementation((ids: number[]) => ({ data: ids.length ? PNL : undefined, isLoading: false }))
    renderFavourites({ holdingAccountIds: [3], pnlFromDate: '2026-01-01' })

    expect(hooks.usePnl).toHaveBeenCalledWith([], '2026-01-01')
    expect(hooks.usePnl).toHaveBeenCalledWith([3], '2026-01-01')
    expect(screen.queryByTestId('favourite-performance-2')).not.toBeInTheDocument()
    const row = screen.getByTestId('favourite-performance-3')
    expect(within(row).getByTestId('currency')).toHaveTextContent('300')
    expect(row).toHaveTextContent('25')
    // Named with the page's period, as the wealth card names its change.
    expect(row).toHaveTextContent('dashboard.periodChange.1Y')
  })

  it('shows a loading skeleton while performance is fetching instead of noData', () => {
    hooks.useAccounts.mockReturnValue({
      data: [account(3, 'PEA', { dashboardPinned: true, type: 'PEA' })],
    })
    hooks.usePnl.mockReturnValue({ data: undefined, isLoading: true })
    renderFavourites({ holdingAccountIds: [3], pnlFromDate: '2026-01-01' })

    const row = screen.getByTestId('favourite-performance-3')
    expect(row).not.toHaveTextContent('—')
    // Astryx's skeleton is a hidden placeholder: nothing is read out while the figure loads.
    expect(row.querySelector('[aria-hidden="true"]')).not.toBeNull()
  })

  it('uses the live PnL for the ALL range and says unknown instead of zero', () => {
    hooks.useAccounts.mockReturnValue({
      data: [account(3, 'PEA', { dashboardPinned: true }), account(4, 'Crypto', { dashboardPinned: true })],
    })
    hooks.usePnl.mockImplementation((ids: number[]) => ({
      data: ids[0] === 3 ? PNL : { ...PNL, pnl: null, pnlPercent: null },
      isLoading: false,
    }))
    renderFavourites({ holdingAccountIds: [3, 4] })

    expect(within(screen.getByTestId('favourite-performance-3')).getByTestId('currency')).toHaveTextContent('500')
    const unknown = screen.getByTestId('favourite-performance-4')
    expect(unknown).toHaveTextContent('—')
    expect(within(unknown).queryByTestId('currency')).toBeNull()
  })

  it('renders an error state with retry when accounts fail to load', () => {
    const refetch = vi.fn()
    hooks.useAccounts.mockReturnValue({ data: undefined, isError: true, refetch })
    renderFavourites()

    expect(screen.getByText('common.error')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'common.retry' }))
    expect(refetch).toHaveBeenCalledTimes(1)
  })
})
