import '@testing-library/jest-dom/vitest'
import { render, screen, within } from '@testing-library/react'
import { MemoryRouter } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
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
  CurrencyDisplay: ({ value, currency }: { value: number; currency?: string }) => (
    <span data-testid="currency">{value}{currency ? ` ${currency}` : ''}</span>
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
      <FavouriteAccounts holdingAccountIds={new Set(props.holdingAccountIds ?? [])} pnlFromDate={props.pnlFromDate} />
    </MemoryRouter>,
  )
}

describe('FavouriteAccounts', () => {
  beforeEach(() => {
    hooks.usePnl.mockReset().mockReturnValue({ data: undefined })
  })

  it('renders nothing when no account is pinned', () => {
    hooks.useAccounts.mockReturnValue({ data: [account(1, 'Checking'), account(2, 'Savings')] })
    const { container } = renderFavourites()
    expect(container).toBeEmptyDOMElement()
  })

  it('shows one card per pinned account, linked to the account, with its balance in its own currency', () => {
    hooks.useAccounts.mockReturnValue({
      data: [
        account(1, 'Checking'),
        account(2, 'Wallet', { dashboardPinned: true, currency: 'USD' }),
        account(3, 'PEA', { dashboardPinned: true, type: 'PEA' }),
      ],
    })
    renderFavourites()

    const links = screen.getAllByRole('link')
    expect(links.map(l => l.getAttribute('href'))).toEqual(['/accounts/2', '/accounts/3'])
    expect(within(links[0]).getByText('Wallet')).toBeInTheDocument()
    expect(within(links[0]).getByTestId('currency')).toHaveTextContent('200 USD')
    expect(screen.queryByText('Checking')).not.toBeInTheDocument()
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
    hooks.usePnl.mockImplementation((ids: number[]) => ({ data: ids.length ? PNL : undefined }))
    renderFavourites({ holdingAccountIds: [3], pnlFromDate: '2026-01-01' })

    expect(hooks.usePnl).toHaveBeenCalledWith([], '2026-01-01')
    expect(hooks.usePnl).toHaveBeenCalledWith([3], '2026-01-01')
    expect(screen.queryByTestId('favourite-performance-2')).not.toBeInTheDocument()
    const row = screen.getByTestId('favourite-performance-3')
    expect(within(row).getByTestId('currency')).toHaveTextContent('300')
    expect(row).toHaveTextContent('25')
  })

  it('uses the live PnL for the ALL range and says unknown instead of zero', () => {
    hooks.useAccounts.mockReturnValue({
      data: [account(3, 'PEA', { dashboardPinned: true }), account(4, 'Crypto', { dashboardPinned: true })],
    })
    hooks.usePnl.mockImplementation((ids: number[]) => ({
      data: ids[0] === 3 ? PNL : { ...PNL, pnl: null, pnlPercent: null },
    }))
    renderFavourites({ holdingAccountIds: [3, 4] })

    expect(within(screen.getByTestId('favourite-performance-3')).getByTestId('currency')).toHaveTextContent('500')
    const unknown = screen.getByTestId('favourite-performance-4')
    expect(unknown).toHaveTextContent('—')
    expect(within(unknown).queryByTestId('currency')).toBeNull()
  })
})
