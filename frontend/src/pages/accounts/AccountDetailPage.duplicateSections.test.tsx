import '@testing-library/jest-dom/vitest'
import { describe, it, expect, vi, beforeEach, type MockInstance } from 'vitest'
import { fireEvent, render, screen } from '@testing-library/react'
import type { Account, CrowdfundingLoan, HoldingResponse } from '@/types/api'

// Regression for #231: the holdings card and the realized P&L section were each rendered
// twice on an investment account -- once inside the overview fragment, once right above it.
// The sections are stubbed to markers so the suite counts them without their own queries.

const account = vi.fn<() => Account>()
const positions = vi.fn<() => unknown[] | undefined>()
const loans = vi.fn<() => { data?: CrowdfundingLoan[]; isLoading: boolean }>()

const HOLDING: HoldingResponse = { ticker: 'CW8', name: 'MSCI World', quantity: 1 } as HoldingResponse
const holdingsData = vi.fn<() => HoldingResponse[]>(() => [HOLDING])

const idle = { mutate: vi.fn(), mutateAsync: vi.fn(), isPending: false }

vi.mock('@/features/accounts/hooks', () => ({
  useAccount: () => ({ data: account(), isLoading: false }),
  useAccounts: () => ({ data: [] }),
  useAccountDeletionImpact: () => ({ data: undefined }),
  useCrowdfundingLoans: () => loans(),
  useUpdateAccount: () => idle,
  useDeleteAccount: () => idle,
  useUpdateDebtMetadata: () => idle,
  useAccountHistory: () => ({ data: [] }),
  useHoldingsWithLivePrices: () => ({ data: holdingsData() }),
  useAccountPositions: () => ({ data: positions() }),
  useAccountTransactions: () => ({ data: undefined }),
  useAddTransaction: () => idle,
  useDeleteTransaction: () => idle,
  useMergeTransactions: () => idle,
  useTransactionConflicts: () => ({ data: [] }),
  useUpdateTransaction: () => idle,
  useDeleteHolding: () => idle,
  useUpdateHolding: () => idle,
  useImportTRTransactions: () => idle,
  useRealEstateSummary: () => ({ data: undefined }),
  useLoanSummary: () => ({ data: undefined, isLoading: false }),
}))
vi.mock('@/components/accounts/usePinToDashboardItem', () => ({
  usePinToDashboardItem: () => ({ label: 'pin-to-home', onClick: () => {} }),
}))
vi.mock('@/features/budget/hooks', () => ({
  useCategories: () => ({ data: [] }),
  useCategorizeMany: () => idle,
  useMerchantLogoUrl: () => () => null,
}))
const history = vi.fn<() => unknown[] | undefined>()
vi.mock('@/features/history/hooks', () => ({ useHistory: () => ({ data: history() }) }))
vi.mock('@/features/savings/hooks', () => ({ useSavingsSuggestions: () => ({ data: undefined }) }))
vi.mock('@tanstack/react-query', () => ({ useQueryClient: () => ({ invalidateQueries: vi.fn() }) }))
// The account page offers peer-loan shortcuts and renders its detail on a PEER_LOAN
// account. Stub the hooks so the partially mocked react-query above is never asked for
// useQuery/useMutation.
vi.mock('@/features/peer-loans/hooks', () => ({
  usePeerLoan: () => ({ data: undefined, isLoading: false }),
  useSavePeerLoanTerms: () => idle,
  useAddPeerLoanRepayment: () => idle,
  useUpdatePeerLoanRepayment: () => idle,
  useDeletePeerLoanRepayment: () => idle,
  useClosePeerLoan: () => idle,
  useOpenPeerLoans: () => ({ data: [] }),
  useCreatePeerLoanFromTransaction: () => idle,
  useAssignPeerLoanRepayment: () => idle,
}))

vi.mock('@/components/shared/HoldingsTable', () => ({
  HoldingsTable: ({ title, holdings }: { title?: string; holdings: HoldingResponse[] }) => (
    <div data-testid="holdings-table" data-title={title ?? ''}>{holdings.map(h => h.ticker).join(',')}</div>
  ),
}))
vi.mock('@/components/shared/PositionsByProduct', () => ({
  PositionsByProduct: () => <div data-testid="positions-by-product" />,
}))
vi.mock('@/components/shared/RealizedPnlSection', () => ({
  RealizedPnlSection: () => <div data-testid="realized-pnl" />,
}))
vi.mock('@/components/crowdfunding/CrowdfundingLoansSection', () => ({
  CrowdfundingLoansSection: ({ collecting = [] }: { collecting?: { ticker: string }[] }) => (
    <div data-testid="crowdfunding-loans">{collecting.map(line => line.ticker).join(',')}</div>
  ),
}))
vi.mock('@/components/crowdfunding/LoanInterestChange', () => ({
  LoanInterestChange: ({ period }: { period: string }) => <div data-testid="loan-interest">{period}</div>,
}))
vi.mock('@/components/crowdfunding/LoanRepaymentsView', () => ({
  LoanRepaymentsView: ({ period }: { period: string }) => <div data-testid="loan-repayments">{period}</div>,
}))
vi.mock('@/components/shared/ImportTransactionsModal', () => ({ ImportTransactionsModal: () => null }))
vi.mock('@/components/shared/AddTransactionModal', () => ({ AddTransactionModal: () => null }))
vi.mock('@/components/shared/AccountForm', () => ({ AccountForm: () => null }))
vi.mock('@/components/shared/ConfirmDialog', () => ({ ConfirmDialog: () => null }))
vi.mock('@/components/shared/EditHoldingModal', () => ({ EditHoldingModal: () => null }))
vi.mock('@/components/shared/MonthEndBalanceModal', () => ({ MonthEndBalanceModal: () => null }))
vi.mock('@/components/dividends/AccountDividendsSection', () => ({
  AccountDividendsSection: () => <div data-testid="account-dividends" />,
}))
vi.mock('@/features/savings/SavingsConfigSection', () => ({ SavingsConfigSection: () => null }))

vi.mock('react-router', () => ({
  useParams: () => ({ id: '7' }),
  useNavigate: () => vi.fn(),
  useLocation: () => ({ pathname: '/accounts/7', search: '', state: null }),
  useSearchParams: () => [new URLSearchParams(), vi.fn()],
  Link: ({ to, children, ...props }: { to: string; children?: React.ReactNode }) => (
    <a href={to} {...props}>{children}</a>
  ),
}))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

const { AccountDetailPage } = await import('./AccountDetailPage')

function investmentAccount(overrides: Partial<Account> = {}): Account {
  return {
    id: 7,
    name: 'PER',
    type: 'ASSURANCE_VIE',
    provider: null,
    currency: 'EUR',
    currentBalance: 1000,
    currentBalanceEur: 1000,
    lastSyncedAt: null,
    isManual: true,
    color: '#22c55e',
    ticker: null,
    logoUrl: null,
    logoKey: null,
    createdAt: '2026-01-01T00:00:00Z',
    ...overrides,
  } as Account
}

describe('AccountDetailPage holdings (#231)', () => {
  let consoleError: MockInstance<typeof console.error>
  beforeEach(() => {
    consoleError = vi.spyOn(console, 'error').mockImplementation(() => {})
    account.mockReturnValue(investmentAccount())
    positions.mockReturnValue(undefined)
    loans.mockReturnValue({ data: undefined, isLoading: false })
    holdingsData.mockReturnValue([HOLDING])
    history.mockReturnValue(undefined)
  })

  it('renders a single holdings card and a single realized P&L section', () => {
    render(<AccountDetailPage />)

    expect(screen.getAllByTestId('holdings-table')).toHaveLength(1)
    expect(screen.getAllByTestId('realized-pnl')).toHaveLength(1)
  })

  it('gives the holdings and realized P&L siblings distinct keys', () => {
    // Both were keyed on the bare account id; React then warns about a duplicate key and may
    // drop or duplicate one of them.
    render(<AccountDetailPage />)

    const duplicateKey = consoleError.mock.calls.some((args: unknown[]) => String(args[0]).includes('same key'))
    expect(duplicateKey).toBe(false)
  })

  it('renders the by-product view alone when the connector reports positions', () => {
    positions.mockReturnValue([{ product: 'SPOT' }])

    render(<AccountDetailPage />)

    expect(screen.getAllByTestId('positions-by-product')).toHaveLength(1)
    expect(screen.queryByTestId('holdings-table')).not.toBeInTheDocument()
    expect(screen.getAllByTestId('realized-pnl')).toHaveLength(1)
  })

  it('keeps a single holdings card when the savings tabs are shown', () => {
    // A savings suggestion or config switches the overview into tabs; the holdings stay above them.
    account.mockReturnValue(investmentAccount({ type: 'PEA', savingsConfig: {} as Account['savingsConfig'] }))

    render(<AccountDetailPage />)

    expect(screen.getAllByTestId('holdings-table')).toHaveLength(1)
    expect(screen.getAllByTestId('realized-pnl')).toHaveLength(1)
  })

  it('does not mount upcoming dividends on a checking account', () => {
    account.mockReturnValue(investmentAccount({ type: 'CHECKING' }))
    render(<AccountDetailPage />)
    expect(screen.queryByTestId('account-dividends')).not.toBeInTheDocument()
  })

  it('mounts upcoming dividends once on a securities account, a brokerage account and a PEA, not on a wrapper', () => {
    account.mockReturnValue(investmentAccount({ type: 'COMPTE_TITRES' }))
    const { rerender } = render(<AccountDetailPage />)
    expect(screen.getAllByTestId('account-dividends')).toHaveLength(1)

    account.mockReturnValue(investmentAccount({ type: 'BROKERAGE' }))
    rerender(<AccountDetailPage />)
    expect(screen.getAllByTestId('account-dividends')).toHaveLength(1)

    account.mockReturnValue(investmentAccount({ type: 'PEA' }))
    rerender(<AccountDetailPage />)
    expect(screen.getAllByTestId('account-dividends')).toHaveLength(1)

    account.mockReturnValue(investmentAccount({ type: 'ASSURANCE_VIE' }))
    rerender(<AccountDetailPage />)
    expect(screen.queryByTestId('account-dividends')).not.toBeInTheDocument()
  })

  it('shows a crowdfunding account its loans instead of the generic lines', () => {
    account.mockReturnValue(investmentAccount({ type: 'CROWDFUNDING' }))
    history.mockReturnValue([{ date: '2026-12-01', value: 600, invested: 600, pnl: 0 }])
    // The account's only line is the loan's own (same ticker).
    loans.mockReturnValue({ data: [{ id: 1, name: 'Projet Alpha', ticker: 'CW8' } as CrowdfundingLoan], isLoading: false })
    render(<AccountDetailPage />)

    expect(screen.getByTestId('crowdfunding-loans')).toBeInTheDocument()
    expect(screen.queryByTestId('holdings-table')).not.toBeInTheDocument()
    expect(screen.queryByTestId('realized-pnl')).not.toBeInTheDocument()
    // The generic performance reads zero on a loan: it gives way to the loans' own gain.
    expect(screen.queryByText('holdings.capitalInvested')).not.toBeInTheDocument()
    // The summary card offers what the loans paid back beside its value, on its own period.
    fireEvent.click(screen.getByRole('radio', { name: 'crowdfunding.history.repayments' }))
    expect(screen.getByTestId('loan-repayments')).toHaveTextContent('1Y')
    // In place of the change since the start, which counted the money lent as a gain: the interest.
    expect(screen.getByTestId('loan-interest')).toHaveTextContent('1Y')
  })

  it('keeps listing the lines no loan stands for, under the loans', () => {
    account.mockReturnValue(investmentAccount({ type: 'CROWDFUNDING' }))
    // A subscription still in collection, or a line entered by hand: no loan carries its ticker.
    loans.mockReturnValue({ data: [{ id: 1, name: 'Projet Alpha', ticker: 'LPB-OPERATION-AA' } as CrowdfundingLoan], isLoading: false })
    render(<AccountDetailPage />)

    expect(screen.getByTestId('crowdfunding-loans')).toBeInTheDocument()
    expect(screen.getByTestId('holdings-table')).toBeInTheDocument()
  })

  it('puts a subscription in collection among the positions and a hand-entered line under Other lines', () => {
    account.mockReturnValue(investmentAccount({ type: 'CROWDFUNDING' }))
    holdingsData.mockReturnValue([
      { ticker: 'LPB-OPERATION-AA', name: 'Projet Alpha', quantity: 1 } as HoldingResponse,
      { ticker: 'LPB-SUB-77', name: 'Le Cabas', quantity: 1, currentValueEur: 250 } as HoldingResponse,
      HOLDING,
    ])
    loans.mockReturnValue({ data: [{ id: 1, name: 'Projet Alpha', ticker: 'LPB-OPERATION-AA' } as CrowdfundingLoan], isLoading: false })
    render(<AccountDetailPage />)

    expect(screen.getByTestId('crowdfunding-loans')).toHaveTextContent('LPB-SUB-77')
    const other = screen.getByTestId('holdings-table')
    expect(other).toHaveTextContent(/^CW8$/)
    expect(other.dataset.title).toBe('crowdfunding.otherLines')
  })

  it('lists a repaid loan\'s leftover line under Other lines, never nowhere', () => {
    account.mockReturnValue(investmentAccount({ type: 'CROWDFUNDING' }))
    holdingsData.mockReturnValue([
      { ticker: 'LPB-OPERATION-AA', name: 'Projet Alpha', quantity: 1 } as HoldingResponse,
      { ticker: 'LPB-OPERATION-BB', name: 'Projet Défaut', quantity: 1, currentValueEur: 1000 } as HoldingResponse,
    ])
    loans.mockReturnValue({ data: [
      { id: 1, name: 'Projet Alpha', ticker: 'LPB-OPERATION-AA', repaid: false } as CrowdfundingLoan,
      // A default: repaid for the platform, its line still held with capital owed.
      { id: 2, name: 'Projet Défaut', ticker: 'LPB-OPERATION-BB', repaid: true } as CrowdfundingLoan,
    ], isLoading: false })
    render(<AccountDetailPage />)

    const other = screen.getByTestId('holdings-table')
    expect(other).toHaveTextContent('LPB-OPERATION-BB')
    expect(other).not.toHaveTextContent('LPB-OPERATION-AA')
  })

  it('keeps the generic lines on a crowdfunding account that reports no loan', () => {
    account.mockReturnValue(investmentAccount({ type: 'CROWDFUNDING' }))
    history.mockReturnValue([{ date: '2026-12-01', value: 600, invested: 600, pnl: 0 }])
    loans.mockReturnValue({ data: [], isLoading: false })
    render(<AccountDetailPage />)

    expect(screen.getByText('holdings.capitalInvested')).toBeInTheDocument()
    // No loans, no repayments to offer: the summary card is any account's.
    expect(screen.queryByRole('radio', { name: 'crowdfunding.history.repayments' })).not.toBeInTheDocument()
    expect(screen.getByTestId('holdings-table')).toBeInTheDocument()
    expect(screen.queryByTestId('crowdfunding-loans')).not.toBeInTheDocument()
  })

  it('shows a loans account at 0, every loan repaid, its finished loans and no generic line', () => {
    account.mockReturnValue(investmentAccount({ type: 'CROWDFUNDING', currentBalance: 0 }))
    history.mockReturnValue([{ date: '2026-12-01', value: 0, invested: 0, pnl: 0 }])
    holdingsData.mockReturnValue([])
    loans.mockReturnValue({ data: [
      { id: 1, name: 'Projet Alpha', ticker: undefined, repaid: true } as CrowdfundingLoan,
      { id: 2, name: 'Projet Beta', ticker: undefined, repaid: true } as CrowdfundingLoan,
    ], isLoading: false })
    render(<AccountDetailPage />)

    expect(screen.getByTestId('crowdfunding-loans')).toBeInTheDocument()
    expect(screen.queryByTestId('holdings-table')).not.toBeInTheDocument()
    expect(screen.queryByText('holdings.capitalInvested')).not.toBeInTheDocument()
  })

  it('does not flash the generic lines while the loans are loading', () => {
    account.mockReturnValue(investmentAccount({ type: 'CROWDFUNDING' }))
    loans.mockReturnValue({ data: undefined, isLoading: true })
    render(<AccountDetailPage />)

    expect(screen.queryByTestId('holdings-table')).not.toBeInTheDocument()
  })
})
