import '@testing-library/jest-dom/vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter, Route, Routes, type InitialEntry } from 'react-router'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { useAppStore } from '@/stores/app-store'
import type { Account } from '@/types/api'

const hooks = vi.hoisted(() => ({
  useAccount: vi.fn(),
  useAccountHistory: vi.fn(),
  useHoldingsWithLivePrices: vi.fn(),
  useAccountPositions: vi.fn(),
  useAccountTransactions: vi.fn(),
  useAddTransaction: vi.fn(),
  useDeleteTransaction: vi.fn(),
  useUpdateTransaction: vi.fn(),
  useUpdateHolding: vi.fn(),
  useDeleteHolding: vi.fn(),
  useImportTRTransactions: vi.fn(),
  useHistory: vi.fn(),
  useSavingsSuggestions: vi.fn(),
  useCategories: vi.fn(),
  useCategorizeMany: vi.fn(),
  useMerchantLogoUrl: vi.fn(),
  // Defaults to no schedule: only the loan tests give it one.
  useLoanSummary: vi.fn((): { data: unknown; isLoading: boolean; isError?: boolean } => ({ data: undefined, isLoading: false })),
  useOwnership: vi.fn(),
  useUpdateOwnership: vi.fn(),
  // Defaults to nothing loaded: only the property tests give it a line.
  useRealEstateSummary: vi.fn((): { data: unknown } => ({ data: undefined })),
  // Defaults to nothing loaded: only the tests of a loan to a relative give it one.
  usePeerLoan: vi.fn((): { data: unknown; isLoading: boolean } => ({ data: undefined, isLoading: false })),
  // Defaults to no answer yet: only the tests of loans entered by hand give it one.
  useCrowdfundingLoans: vi.fn((): { data: unknown; isLoading: boolean; isSuccess?: boolean } => ({ data: undefined, isLoading: false })),
  useUpdateAccount: vi.fn(() => mutation()),
}))

// The last props the page gave the (stubbed) account form: what it shows is the page's to decide.
const accountFormProps = vi.hoisted(() => ({
  last: null as null | {
    open: boolean
    error?: string | null
    onOpenChange: (open: boolean) => void
    onSubmit: (data: unknown) => unknown
  },
}))

vi.mock('@/features/accounts/hooks', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/features/accounts/hooks')>()
  return {
    holdingToPortfolioLine: actual.holdingToPortfolioLine,
    useAccount: hooks.useAccount,
    useAccounts: () => ({ data: [] }),
    useAccountDeletionImpact: () => ({ data: undefined }),
    useUpdateAccount: hooks.useUpdateAccount,
    useDeleteAccount: () => mutation(),
    useUpdateDebtMetadata: () => mutation(),
    useAccountHistory: hooks.useAccountHistory,
    useHoldingsWithLivePrices: hooks.useHoldingsWithLivePrices,
    useAccountPositions: hooks.useAccountPositions,
    useCrowdfundingLoans: hooks.useCrowdfundingLoans,
    useCrowdfundingLoan: () => ({ data: undefined, isError: false }),
    useManualLoanMutations: () => ({ create: mutation(), update: mutation(), remove: mutation(), setPaid: mutation() }),
    useAccountTransactions: hooks.useAccountTransactions,
    useAddTransaction: hooks.useAddTransaction,
    useDeleteTransaction: hooks.useDeleteTransaction,
    useUpdateTransaction: hooks.useUpdateTransaction,
    useUpdateHolding: hooks.useUpdateHolding,
    useDeleteHolding: hooks.useDeleteHolding,
    useImportTRTransactions: hooks.useImportTRTransactions,
    useLoanSummary: hooks.useLoanSummary,
    useOwnership: hooks.useOwnership,
    useUpdateOwnership: hooks.useUpdateOwnership,
    useRealEstateSummary: hooks.useRealEstateSummary,
  }
})

vi.mock('@/features/history/hooks', () => ({ useHistory: hooks.useHistory }))
vi.mock('@/features/peer-loans/hooks', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/features/peer-loans/hooks')>()),
  usePeerLoan: hooks.usePeerLoan,
}))
vi.mock('@/features/family/hooks', () => ({
  useFamilyMembers: () => ({ data: [] }),
}))
vi.mock('@/features/savings/hooks', () => ({
  useSavingsSuggestions: hooks.useSavingsSuggestions,
  useSetSavingsConfig: () => mutation(),
  useDeleteSavingsConfig: () => mutation(),
  useSavingsInterest: () => ({ data: undefined, isLoading: false }),
}))
vi.mock('@/features/budget/hooks', () => ({
  useCategories: hooks.useCategories,
  useCategorizeMany: hooks.useCategorizeMany,
  useMerchantLogoUrl: hooks.useMerchantLogoUrl,
}))
vi.mock('react-i18next', () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { label?: string; name?: string }) =>
      opts?.label ? `${opts.label}:` : opts?.name ? `${key}:${opts.name}` : key === 'accounts.perEuroFundBalance' ? 'Fonds euro' : key,
    i18n: { resolvedLanguage: 'fr', language: 'fr' },
  }),
}))

vi.mock('@/components/accounts/usePinToDashboardItem', () => ({
  usePinToDashboardItem: () => ({ label: 'pin-to-home', onClick: () => {} }),
}))
vi.mock('@/components/shared/AccountTypeBadge', () => ({ AccountTypeBadge: () => null }))
vi.mock('@/components/shared/CurrencyDisplay', () => ({
  CurrencyDisplay: ({ value }: { value: number }) => <span>{value}</span>,
}))
vi.mock('@/components/shared/ValueChart', () => ({
  ValueChart: ({ points }: { points: unknown[] }) => <div data-testid="value-chart" data-points={points.length} />,
}))
// The loan views have tests of their own: here only whether the page shows them.
vi.mock('@/components/crowdfunding/CrowdfundingLoansSection', () => ({ CrowdfundingLoansSection: () => <div data-testid="loans-section" /> }))
vi.mock('@/components/crowdfunding/LoanInterestChange', () => ({ LoanInterestChange: () => null }))
vi.mock('@/components/crowdfunding/LoanRepaymentsView', () => ({ LoanRepaymentsView: () => null }))
vi.mock('@/components/shared/HoldingsTable', () => ({
  HoldingsTable: ({
    isManual,
    holdings,
    onSelect,
    onEdit,
    onDelete,
  }: {
    isManual?: boolean
    holdings: Array<{ ticker: string; name: string | null }>
    onSelect?: (h: { ticker: string; name: string | null }) => void
    onEdit?: (h: { ticker: string; name: string | null }) => void
    onDelete?: (h: { ticker: string; name: string | null }) => void
  }) => (
    <div data-testid="holdings-table" data-manual={isManual}>
      {holdings.map((h) => (
        <div key={h.ticker}>
          <button type="button" onClick={() => onSelect?.(h)}>{`select-${h.ticker}`}</button>
          {onEdit && <button type="button" onClick={() => onEdit(h)}>{`edit-${h.ticker}`}</button>}
          <button type="button" onClick={() => onDelete?.(h)}>{`delete-${h.ticker}`}</button>
        </div>
      ))}
    </div>
  ),
}))
vi.mock('@/components/shared/HoldingDetailSheet', () => ({
  HoldingDetailSheet: ({ line }: { line: { ticker: string | null; accountName: string } | null }) =>
    line ? <div data-testid="holding-detail-sheet">{`${line.ticker}@${line.accountName}`}</div> : null,
}))
vi.mock('@/pages/analysis/HoldingClassificationModal', () => ({ HoldingClassificationModal: () => null }))
vi.mock('@/components/shared/PositionsByProduct', () => ({ PositionsByProduct: () => null }))
vi.mock('@/components/shared/RealizedPnlSection', () => ({ RealizedPnlSection: () => null }))
vi.mock('@/components/shared/HistoryGapsNotice', () => ({
  HistoryGapsNotice: ({ accountId, canFollow }: { accountId: number; canFollow: boolean }) => (
    <div data-testid="history-gaps-notice">{`${accountId}:${canFollow}`}</div>
  ),
}))
const transactionsListProps = vi.hoisted(() => ({
  last: null as {
    accountProvider?: string | null
    logoUrlFor?: (brandId: number | null | undefined) => string | null
    singleAccount?: boolean
    hidesTitle?: boolean
  } | null,
}))
vi.mock('@/components/shared/TransactionsList', () => ({
  TransactionsList: (props: {
    accountProvider?: string | null
    logoUrlFor?: (brandId: number | null | undefined) => string | null
    singleAccount?: boolean
    hidesTitle?: boolean
  }) => {
    transactionsListProps.last = props
    return null
  },
}))
vi.mock('@/components/shared/AddTransactionModal', () => ({ AddTransactionModal: () => null }))
vi.mock('@/components/shared/AccountForm', () => ({
  AccountForm: (props: NonNullable<typeof accountFormProps.last>) => {
    accountFormProps.last = props
    return null
  },
}))
vi.mock('@/components/shared/ConfirmDialog', () => ({
  ConfirmDialog: ({
    open,
    title,
    description,
    error,
    onConfirm,
  }: {
    open: boolean
    title: string
    description: string
    error?: string
    onConfirm: () => void
  }) =>
    open ? (
      <div data-testid="confirm-dialog">
        <span>{title}</span>
        <span>{description}</span>
        {error && <span data-testid="confirm-error">{error}</span>}
        <button type="button" onClick={() => void onConfirm()}>confirm-action</button>
      </div>
    ) : null,
}))
vi.mock('@/components/shared/ImportTransactionsModal', () => ({
  ImportTransactionsModal: ({ accountId }: { accountId: number }) => (
    <div data-testid={`import-transactions-modal-${accountId}`} />
  ),
}))
vi.mock('@/components/peer-loan/PeerLoanDetailSection', () => ({ PeerLoanDetailSection: () => null }))
vi.mock('@/components/property/PropertyDetailSection', () => ({ PropertyDetailSection: () => null }))
vi.mock('@/components/dividends/AccountDividendsSection', () => ({ AccountDividendsSection: () => null }))
vi.mock('@/components/shared/EditHoldingModal', () => ({ EditHoldingModal: () => null }))
vi.mock('@/components/shared/MonthEndBalanceModal', () => ({ MonthEndBalanceModal: () => null }))

const { AccountDetailPage } = await import('./AccountDetailPage')

/** A figure of the account's summary card, by its id. */
const fact = (id: string) => document.querySelector(`[data-fact="${id}"]`)

const PER_ACCOUNT: Account = {
  id: 42,
  name: 'My PER',
  type: 'PER',
  provider: 'Example insurer',
  currency: 'EUR',
  currentBalance: 9987,
  currentBalanceEur: 9987,
  cashBalance: 1234,
  lastSyncedAt: null,
  isManual: false,
  color: '#000000',
  ticker: null,
  logoUrl: null,
  logoKey: null,
  createdAt: '2026-08-01T00:00:00Z',
  hidden: false,
  listPosition: null,
  listCollapsed: false,
}

function mutation() {
  return { mutate: vi.fn(), mutateAsync: vi.fn(), isPending: false }
}

describe('AccountDetailPage PER balance', () => {
  beforeEach(() => {
    hooks.useAccount.mockReturnValue({ data: PER_ACCOUNT, isLoading: false })
    hooks.useAccountHistory.mockReturnValue({ data: [] })
    hooks.useHoldingsWithLivePrices.mockReturnValue({ data: [] })
    hooks.useAccountPositions.mockReturnValue({ data: [] })
    hooks.useAccountTransactions.mockReturnValue({ data: [] })
    hooks.useAddTransaction.mockReturnValue(mutation())
    hooks.useDeleteTransaction.mockReturnValue(mutation())
    hooks.useUpdateTransaction.mockReturnValue(mutation())
    hooks.useUpdateHolding.mockReturnValue(mutation())
    hooks.useDeleteHolding.mockReturnValue(mutation())
    hooks.useImportTRTransactions.mockReturnValue(mutation())
    hooks.useHistory.mockReturnValue({
      data: [{ date: '2026-08-19', total: 9987, invested: null, pnl: null }],
    })
    hooks.useSavingsSuggestions.mockReturnValue({ data: [] })
    hooks.useCategories.mockReturnValue({ data: [] })
    hooks.useCategorizeMany.mockReturnValue(mutation())
    hooks.useMerchantLogoUrl.mockReset().mockReturnValue(() => null)
    transactionsListProps.last = null
  })

  it('renders the euro-fund balance without implying zero PnL when basis is unknown', () => {
    hooks.useHistory.mockReturnValue({
      data: [{ date: '2026-08-19', total: 9987, invested: 10000, pnl: null }],
    })
    const client = new QueryClient()
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByText('Fonds euro')).toBeInTheDocument()
    expect(fact('cash')).toHaveTextContent(/1\s?234/)
    expect(fact('gain')).toBeNull()
    expect(fact('invested')).toBeNull()
  })

  it('keeps the assurance-vie euro-fund label when a synced insurer contract provider was renamed, not on a manual one', () => {
    const renderAccount = (account: Account) => {
      hooks.useAccount.mockReturnValue({ data: account, isLoading: false })
      return render(
        <QueryClientProvider client={new QueryClient()}>
          <MemoryRouter initialEntries={['/accounts/42']}>
            <Routes>
              <Route path="/accounts/:id" element={<AccountDetailPage />} />
            </Routes>
          </MemoryRouter>
        </QueryClientProvider>,
      )
    }

    const { unmount } = renderAccount({
      ...PER_ACCOUNT,
      type: 'ASSURANCE_VIE',
      provider: 'Renamed bank',
      isManual: false,
      isInsurerContract: true,
      cashBalance: 350,
    })
    expect(screen.getByText('accounts.lifeEuroFundBalance')).toBeInTheDocument()
    expect(fact('cash')).toHaveTextContent('350')
    unmount()

    renderAccount({
      ...PER_ACCOUNT,
      type: 'ASSURANCE_VIE',
      provider: "Caisse d'Epargne",
      isManual: true,
      cashBalance: 350,
    })
    expect(screen.getByText('accounts.cashBalance')).toBeInTheDocument()
    expect(screen.queryByText('accounts.lifeEuroFundBalance')).not.toBeInTheDocument()
  })

  it('shows the insurer-reported contract figures on a synced assurance-vie', () => {
    hooks.useAccount.mockReturnValue({
      data: {
        ...PER_ACCOUNT,
        type: 'ASSURANCE_VIE',
        provider: 'CORUM',
        cashBalance: null,
        openedAt: '2020-03-12',
        contract: { paidInEur: 10200, netInvestedEur: 9000, scheduledPaymentEur: 150, scheduledPaymentCadence: 'MONTHLY' },
      } satisfies Account,
      isLoading: false,
    })
    const client = new QueryClient()
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByText('accounts.lifeContract.title')).toBeInTheDocument()
    expect(screen.getByText('accounts.lifeContract.taxAdvantageFrom')).toBeInTheDocument()
    expect(screen.getByText('accounts.lifeContract.scheduledPayment')).toBeInTheDocument()
    // The ledger knows its account is CORUM's, so it can label the contract's payments.
    expect(transactionsListProps.last?.accountProvider).toBe('CORUM')
  })

  it('leaves the contract section off an account without contract figures', () => {
    const client = new QueryClient()
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.queryByText('accounts.lifeContract.title')).not.toBeInTheDocument()
  })

  it('reads a crowdfunding account without lines as an investment: its value, a gain of 0, what it holds invested', () => {
    // A Bricks contract: one account, no lines, the amount invested equal to the value.
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, type: 'CROWDFUNDING', provider: 'Bricks', cashBalance: null, currentBalance: 1500, currentBalanceEur: 1500 },
      isLoading: false,
    })
    hooks.useHistory.mockReturnValue({
      data: [{ date: '2026-08-19', total: 1500, invested: 1500, pnl: 0 }],
    })
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByText('portfolio.value')).toBeInTheDocument()
    expect(fact('gain')).toHaveTextContent('0')
    expect(fact('invested')).toHaveTextContent(/1\s?500/)
    expect(fact('cash')).toBeNull()
  })

  it('offers to record a loan by hand in a manual crowdfunding account named after its platform', () => {
    // The add-account form writes the platform's name in `provider`: it is no connector.
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, type: 'CROWDFUNDING', provider: 'Plateforme Synthétique', isManual: true, lastSyncedAt: null },
      isLoading: false,
    })
    hooks.useCrowdfundingLoans.mockReturnValue({ data: [], isLoading: false, isSuccess: true })
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    // The loans section, offered with nothing recorded yet (its own tests cover what it shows).
    expect(screen.getByTestId('loans-section')).toBeInTheDocument()
    hooks.useCrowdfundingLoans.mockReset()
    hooks.useCrowdfundingLoans.mockReturnValue({ data: undefined, isLoading: false })
  })

  it('offers no loan entry when the loans endpoint answers no list (demo mode)', () => {
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, type: 'CROWDFUNDING', provider: 'Plateforme Synthétique', isManual: true, lastSyncedAt: null },
      isLoading: false,
    })
    hooks.useCrowdfundingLoans.mockReturnValue({ data: {}, isLoading: false, isSuccess: true })
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.queryByTestId('loans-section')).toBeNull()
    hooks.useCrowdfundingLoans.mockReset()
    hooks.useCrowdfundingLoans.mockReturnValue({ data: undefined, isLoading: false })
  })

  it('keeps the lines typed in a manual crowdfunding account as positions once a loan is recorded', () => {
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, type: 'CROWDFUNDING', provider: 'Plateforme Synthétique', isManual: true, lastSyncedAt: null },
      isLoading: false,
    })
    hooks.useCrowdfundingLoans.mockReturnValue({
      data: [{ id: 30, provider: 'MANUAL', product: 'OPERATION', name: 'Prêt synthétique', repaid: false }],
      isLoading: false,
      isSuccess: true,
    })
    hooks.useHoldingsWithLivePrices.mockReturnValue({ data: [{ ticker: 'LIGNE1', name: 'Ligne saisie' }] })
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    // The positions (and their P&L) stay on: the typed line is not moved under "Other lines".
    expect(hooks.useAccountPositions).toHaveBeenLastCalledWith(42, true)
    expect(screen.getAllByTestId('holdings-table')).toHaveLength(1)
    hooks.useCrowdfundingLoans.mockReset()
    hooks.useCrowdfundingLoans.mockReturnValue({ data: undefined, isLoading: false })
    hooks.useHoldingsWithLivePrices.mockReturnValue({ data: [] })
  })

  it('forwards logoUrlFor from useMerchantLogoUrl to TransactionsList', () => {
    const logoUrlFor = (brandId: number | null | undefined) =>
      brandId != null ? `/api/merchants/${brandId}/logo` : null
    hooks.useMerchantLogoUrl.mockReturnValue(logoUrlFor)

    const client = new QueryClient()
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(hooks.useMerchantLogoUrl).toHaveBeenCalledTimes(1)
    expect(transactionsListProps.last?.logoUrlFor).toBe(logoUrlFor)
    expect(transactionsListProps.last?.logoUrlFor?.(17)).toBe('/api/merchants/17/logo')
  })
})

const LOAN_ACCOUNT: Account = {
  ...PER_ACCOUNT,
  id: 7,
  name: 'Mortgage',
  type: 'LOAN',
  isOwner: true,
}

const LOAN_OWNERSHIP = {
  shares: [
    { memberId: 1, displayName: 'Alice', avatarColor: '#6366f1', sharePercent: 50, isOwner: true },
  ],
  totalAssigned: 50,
  unassigned: 50,
}

function renderLoanPage() {
  const client = new QueryClient()
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={['/accounts/7']}>
        <Routes>
          <Route path="/accounts/:id" element={<AccountDetailPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

describe('AccountDetailPage card statement', () => {
  beforeEach(() => {
    hooks.useAccountHistory.mockReturnValue({ data: [] })
    hooks.useHoldingsWithLivePrices.mockReturnValue({ data: [] })
    hooks.useAccountPositions.mockReturnValue({ data: [] })
    hooks.useAccountTransactions.mockReturnValue({ data: [] })
    hooks.useAddTransaction.mockReturnValue(mutation())
    hooks.useDeleteTransaction.mockReturnValue(mutation())
    hooks.useUpdateTransaction.mockReturnValue(mutation())
    hooks.useUpdateHolding.mockReturnValue(mutation())
    hooks.useDeleteHolding.mockReturnValue(mutation())
    hooks.useImportTRTransactions.mockReturnValue(mutation())
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useSavingsSuggestions.mockReturnValue({ data: [] })
    hooks.useCategories.mockReturnValue({ data: [] })
    hooks.useCategorizeMany.mockReturnValue(mutation())
    hooks.useMerchantLogoUrl.mockReset().mockReturnValue(() => null)
  })

  const card = (cardNature: Account['cardNature'], paymentDueDate: string): Account => ({
    ...PER_ACCOUNT,
    type: 'CREDIT_CARD',
    name: 'Card',
    currentBalance: 0,
    currentBalanceEur: 0,
    cashBalance: null,
    cardNature,
    paymentDueAmount: 120,
    paymentDueDate,
  })

  const renderCard = (account: Account) => {
    hooks.useAccount.mockReturnValue({ data: account, isLoading: false })
    return render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>
    )
  }

  it('calls a deferred-debit statement already debited the last statement', () => {
    renderCard(card('DEFERRED_DEBIT', '2000-01-01'))
    expect(screen.getByText('accounts.amex.lastStatement')).toBeInTheDocument()
    expect(screen.getByText('accounts.amex.debitedOn')).toBeInTheDocument()
  })

  it('keeps an amount due on a deferred-debit statement still to come', () => {
    renderCard(card('DEFERRED_DEBIT', '2999-01-01'))
    expect(screen.getByText('accounts.amex.amountDue')).toBeInTheDocument()
  })

  it('keeps an amount due on another card whose due date has passed', () => {
    renderCard(card('CREDIT', '2000-01-01'))
    expect(screen.getByText('accounts.amex.amountDue')).toBeInTheDocument()
  })
})

describe('AccountDetailPage loan ownership editor', () => {
  beforeEach(() => {
    hooks.useAccount.mockReturnValue({ data: LOAN_ACCOUNT, isLoading: false })
    hooks.useAccountHistory.mockReturnValue({ data: [] })
    hooks.useHoldingsWithLivePrices.mockReturnValue({ data: [] })
    hooks.useAccountPositions.mockReturnValue({ data: [] })
    hooks.useAccountTransactions.mockReturnValue({ data: [] })
    hooks.useAddTransaction.mockReturnValue(mutation())
    hooks.useDeleteTransaction.mockReturnValue(mutation())
    hooks.useUpdateTransaction.mockReturnValue(mutation())
    hooks.useUpdateHolding.mockReturnValue(mutation())
    hooks.useDeleteHolding.mockReturnValue(mutation())
    hooks.useImportTRTransactions.mockReturnValue(mutation())
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useSavingsSuggestions.mockReturnValue({ data: [] })
    hooks.useCategories.mockReturnValue({ data: [] })
    hooks.useCategorizeMany.mockReturnValue(mutation())
    hooks.useMerchantLogoUrl.mockReset().mockReturnValue(() => null)
    // No debt details: the summary call answers 404 (issue #550).
    hooks.useLoanSummary.mockReturnValue({ data: undefined, isLoading: false, isError: true })
    hooks.useOwnership.mockReturnValue({ data: LOAN_OWNERSHIP, isLoading: false })
    hooks.useUpdateOwnership.mockReturnValue({ mutate: vi.fn(), isPending: false, isError: false })
  })

  it('still renders the editor for an owner when the debt details fail', () => {
    renderLoanPage()

    expect(hooks.useOwnership).toHaveBeenCalledWith(7)
    expect(screen.getByText('property.ownership.title')).toBeInTheDocument()
    expect(screen.getByText('Alice')).toBeInTheDocument()
    // The split is read on the page; changing it opens a dialog with its own Save.
    expect(screen.getByRole('button', { name: 'property.ownership.edit' })).toBeInTheDocument()
    expect(screen.queryByText('common.save')).not.toBeInTheDocument()
  })

  it('renders the editor read-only for a co-owner when the debt details fail', () => {
    hooks.useAccount.mockReturnValue({ data: { ...LOAN_ACCOUNT, isOwner: false }, isLoading: false })
    renderLoanPage()

    expect(screen.getByText('property.ownership.title')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'property.ownership.edit' })).not.toBeInTheDocument()
  })
})

describe('AccountDetailPage savings tab query param', () => {
  const SAVINGS_ACCOUNT: Account = {
    ...PER_ACCOUNT,
    id: 99,
    name: 'Livret A',
    type: 'SAVINGS',
  }

  beforeEach(() => {
    hooks.useAccount.mockReturnValue({ data: SAVINGS_ACCOUNT, isLoading: false })
    hooks.useAccountHistory.mockReturnValue({ data: [] })
    hooks.useHoldingsWithLivePrices.mockReturnValue({ data: [] })
    hooks.useAccountPositions.mockReturnValue({ data: [] })
    hooks.useAccountTransactions.mockReturnValue({ data: [] })
    hooks.useAddTransaction.mockReturnValue(mutation())
    hooks.useDeleteTransaction.mockReturnValue(mutation())
    hooks.useUpdateTransaction.mockReturnValue(mutation())
    hooks.useUpdateHolding.mockReturnValue(mutation())
    hooks.useDeleteHolding.mockReturnValue(mutation())
    hooks.useImportTRTransactions.mockReturnValue(mutation())
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useSavingsSuggestions.mockReturnValue({ data: [] })
    hooks.useCategories.mockReturnValue({ data: [] })
    hooks.useCategorizeMany.mockReturnValue(mutation())
    hooks.useMerchantLogoUrl.mockReset().mockReturnValue(() => null)
    transactionsListProps.last = null
  })

  it('opens directly on the savings configuration tab when ?tab=config is present', () => {
    const client = new QueryClient()
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/accounts/99?tab=config']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByRole('tab', { name: 'savings.rateTab' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('tab', { name: 'accounts.transactions' })).toHaveAttribute('aria-selected', 'false')
  })

  it('defaults to the transactions tab when no tab query param is provided', () => {
    const client = new QueryClient()
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={['/accounts/99']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    expect(screen.getByRole('tab', { name: 'accounts.transactions' })).toHaveAttribute('aria-selected', 'true')
    expect(screen.getByRole('tab', { name: 'savings.rateTab' })).toHaveAttribute('aria-selected', 'false')
    // The tab names the ledger: the card under it does not say it again.
    expect(transactionsListProps.last?.hidesTitle).toBe(true)
  })
})

describe('AccountDetailPage CSV import eligibility', () => {
  beforeEach(() => {
    hooks.useAccountHistory.mockReturnValue({ data: [] })
    hooks.useHoldingsWithLivePrices.mockReturnValue({ data: [] })
    hooks.useAccountPositions.mockReturnValue({ data: [] })
    hooks.useAccountTransactions.mockReturnValue({ data: [] })
    hooks.useAddTransaction.mockReturnValue(mutation())
    hooks.useDeleteTransaction.mockReturnValue(mutation())
    hooks.useUpdateTransaction.mockReturnValue(mutation())
    hooks.useUpdateHolding.mockReturnValue(mutation())
    hooks.useDeleteHolding.mockReturnValue(mutation())
    hooks.useImportTRTransactions.mockReturnValue(mutation())
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useSavingsSuggestions.mockReturnValue({ data: [] })
    hooks.useCategories.mockReturnValue({ data: [] })
    hooks.useCategorizeMany.mockReturnValue(mutation())
    hooks.useMerchantLogoUrl.mockReset().mockReturnValue(() => null)
    hooks.useLoanSummary.mockReturnValue({ data: undefined, isLoading: false, isError: true })
    hooks.useOwnership.mockReturnValue({ data: LOAN_OWNERSHIP, isLoading: false })
    hooks.useUpdateOwnership.mockReturnValue({ mutate: vi.fn(), isPending: false, isError: false })
  })

  function renderAccount(account: Account) {
    hooks.useAccount.mockReturnValue({ data: account, isLoading: false })
    const client = new QueryClient()
    render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[`/accounts/${account.id}`]}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )
  }

  it.each([
    ['LOAN', { ...LOAN_ACCOUNT, id: 7, type: 'LOAN' as const, isManual: true }],
    ['PEER_LOAN', { ...LOAN_ACCOUNT, id: 8, name: 'Loan to friend', type: 'PEER_LOAN' as const, isManual: true }],
    ['synced investment account', { ...PER_ACCOUNT, id: 42, type: 'PER' as const, isManual: false }],
  ])('does not mount ImportTransactionsModal for %s', (_label, account) => {
    renderAccount(account)
    expect(screen.queryByTestId(`import-transactions-modal-${account.id}`)).not.toBeInTheDocument()
  })

  it.each([
    ['synced CHECKING', { ...PER_ACCOUNT, id: 10, type: 'CHECKING' as const, isManual: false }],
    ['manual PER', { ...PER_ACCOUNT, id: 11, type: 'PER' as const, isManual: true }],
  ])('mounts ImportTransactionsModal for %s', (_label, account) => {
    renderAccount(account)
    expect(screen.getByTestId(`import-transactions-modal-${account.id}`)).toBeInTheDocument()
  })
})

describe('AccountDetailPage edit form', () => {
  beforeEach(() => {
    hooks.useAccountHistory.mockReturnValue({ data: [] })
    hooks.useHoldingsWithLivePrices.mockReturnValue({ data: [] })
    hooks.useAccountPositions.mockReturnValue({ data: [] })
    hooks.useAccountTransactions.mockReturnValue({ data: [] })
    hooks.useAddTransaction.mockReturnValue(mutation())
    hooks.useDeleteTransaction.mockReturnValue(mutation())
    hooks.useUpdateTransaction.mockReturnValue(mutation())
    hooks.useUpdateHolding.mockReturnValue(mutation())
    hooks.useDeleteHolding.mockReturnValue(mutation())
    hooks.useImportTRTransactions.mockReturnValue(mutation())
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useSavingsSuggestions.mockReturnValue({ data: [] })
    hooks.useCategories.mockReturnValue({ data: [] })
    hooks.useCategorizeMany.mockReturnValue(mutation())
    hooks.useMerchantLogoUrl.mockReset().mockReturnValue(() => null)
    accountFormProps.last = null
  })

  it('says a refused edit in the form, which stays open, and forgets it once closed', async () => {
    const refused = { response: { status: 400, data: { detail: 'Ce nom est déjà pris.' } } }
    hooks.useUpdateAccount.mockReturnValue({ ...mutation(), mutateAsync: vi.fn().mockRejectedValue(refused) })
    hooks.useAccount.mockReturnValue({ data: { ...PER_ACCOUNT, id: 42, isManual: true }, isLoading: false })
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter initialEntries={['/accounts/42']}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )

    fireEvent.click(screen.getByRole('button', { name: 'common.edit' }))
    expect(accountFormProps.last?.open).toBe(true)
    await act(async () => {
      await accountFormProps.last!.onSubmit({ name: 'PER', type: 'PER', currency: 'EUR', isManual: true, color: '#000' })
    })

    expect(accountFormProps.last?.open).toBe(true)
    expect(accountFormProps.last?.error).toBe('Ce nom est déjà pris.')

    act(() => {
      accountFormProps.last!.onOpenChange(false)
    })
    expect(accountFormProps.last?.error).toBeNull()
  })
})

describe('AccountDetailPage back control', () => {
  beforeEach(() => {
    hooks.useAccount.mockReturnValue({ data: PER_ACCOUNT, isLoading: false, isError: false, refetch: vi.fn() })
    hooks.useAccountHistory.mockReturnValue({ data: [] })
    hooks.useHoldingsWithLivePrices.mockReturnValue({ data: [] })
    hooks.useAccountPositions.mockReturnValue({ data: [] })
    hooks.useAccountTransactions.mockReturnValue({ data: [] })
    hooks.useAddTransaction.mockReturnValue(mutation())
    hooks.useDeleteTransaction.mockReturnValue(mutation())
    hooks.useUpdateTransaction.mockReturnValue(mutation())
    hooks.useUpdateHolding.mockReturnValue(mutation())
    hooks.useDeleteHolding.mockReturnValue(mutation())
    hooks.useImportTRTransactions.mockReturnValue(mutation())
    hooks.useHistory.mockReturnValue({ data: [] })
    hooks.useSavingsSuggestions.mockReturnValue({ data: [] })
    hooks.useCategories.mockReturnValue({ data: [] })
    hooks.useCategorizeMany.mockReturnValue(mutation())
    hooks.useMerchantLogoUrl.mockReset().mockReturnValue(() => null)
  })

  function renderDetail(entry: InitialEntry = '/accounts/42') {
    const client = new QueryClient()
    return render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[entry]}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )
  }

  it('links back to /accounts by default and does not duplicate Back as a button', () => {
    renderDetail()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/accounts')
    expect(screen.queryByRole('button', { name: 'common.back' })).not.toBeInTheDocument()
  })

  it('returns to a validated caller path from location.state.from', () => {
    renderDetail({ pathname: '/accounts/42', state: { from: '/budget/transactions' } })

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute(
      'href',
      '/budget/transactions',
    )
  })

  it('keeps the back link visible while loading', () => {
    hooks.useAccount.mockReturnValue({ data: undefined, isLoading: true, isError: false, refetch: vi.fn() })

    renderDetail()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/accounts')
  })

  it('keeps the back link visible when the account is missing or fails to load', () => {
    hooks.useAccount.mockReturnValue({ data: undefined, isLoading: false, isError: true, refetch: vi.fn() })

    renderDetail()

    expect(screen.getByRole('link', { name: 'common.back' })).toHaveAttribute('href', '/accounts')
    expect(screen.getByText('common.error')).toBeInTheDocument()
  })

  it('says an account the server no longer has is missing, with no retry that could not bring it back', () => {
    hooks.useAccount.mockReturnValue({
      data: undefined, isLoading: false, isError: true, error: { response: { status: 404 } }, refetch: vi.fn(),
    })

    renderDetail()

    expect(screen.getByText('common.notFound')).toBeInTheDocument()
    expect(screen.queryByText('common.error')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /common\.retry/ })).not.toBeInTheDocument()
  })
})

describe('AccountDetailPage holdings and route-id query gating', () => {
  beforeEach(() => {
    hooks.useAccount.mockReset()
    hooks.useAccountHistory.mockReset().mockReturnValue({ data: [] })
    hooks.useHoldingsWithLivePrices.mockReset().mockReturnValue({ data: [] })
    hooks.useAccountPositions.mockReset().mockReturnValue({ data: [] })
    hooks.useAccountTransactions.mockReset().mockReturnValue({ data: [] })
    hooks.useAddTransaction.mockReturnValue(mutation())
    hooks.useDeleteTransaction.mockReturnValue(mutation())
    hooks.useUpdateTransaction.mockReturnValue(mutation())
    hooks.useUpdateHolding.mockReturnValue(mutation())
    hooks.useDeleteHolding.mockReturnValue(mutation())
    hooks.useImportTRTransactions.mockReturnValue(mutation())
    hooks.useHistory.mockReset().mockReturnValue({ data: [] })
    hooks.useSavingsSuggestions.mockReturnValue({ data: [] })
    hooks.useCategories.mockReturnValue({ data: [] })
    hooks.useCategorizeMany.mockReturnValue(mutation())
    hooks.useMerchantLogoUrl.mockReset().mockReturnValue(() => null)
    hooks.useLoanSummary.mockReturnValue({ data: undefined, isLoading: false, isError: false })
    hooks.useOwnership.mockReturnValue({ data: undefined, isLoading: false })
    hooks.useUpdateOwnership.mockReturnValue({ mutate: vi.fn(), isPending: false, isError: false })
  })

  function renderPath(path: string) {
    const client = new QueryClient()
    return render(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[path]}>
          <Routes>
            <Route path="/accounts/:id" element={<AccountDetailPage />} />
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    )
  }

  it.each(['CHECKING', 'SAVINGS', 'LOAN', 'REAL_ESTATE'] as const)(
    'disables holdings polling and positions queries on non-holding %s accounts',
    (type) => {
      hooks.useAccount.mockReturnValue({
        data: { ...PER_ACCOUNT, id: 15, type },
        isLoading: false,
      })

      renderPath('/accounts/15')

      expect(hooks.useHoldingsWithLivePrices).toHaveBeenCalledWith(15, false)
      expect(hooks.useAccountPositions).toHaveBeenCalledWith(15, false)
    },
  )

  it.each(['PER', 'PEA', 'CRYPTO'] as const)(
    'enables holdings and positions queries on holding %s accounts',
    (type) => {
      hooks.useAccount.mockReturnValue({
        data: { ...PER_ACCOUNT, id: 42, type },
        isLoading: false,
      })

      renderPath('/accounts/42')

      expect(hooks.useHoldingsWithLivePrices).toHaveBeenCalledWith(42, true)
      expect(hooks.useAccountPositions).toHaveBeenCalledWith(42, true)
    },
  )

  it.each([
    ['PEA', false, undefined, '42:true'],
    ['COMPTE_TITRES', false, false, '42:false'],
    ['PEA', true, undefined, null],
    ['CRYPTO', false, undefined, null],
  ] as const)('shows the unpriced lines of a %s account (manual: %s, owner: %s) as %s', (type, isManual, isOwner, shown) => {
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, id: 42, type, isManual, isOwner },
      isLoading: false,
    })

    renderPath('/accounts/42')

    expect(screen.queryByTestId('history-gaps-notice')?.textContent ?? null).toBe(shown)
  })

  it('disables holdings, positions and history queries on an invalid route id', () => {
    hooks.useAccount.mockReturnValue({ data: undefined, isLoading: false, isError: false, refetch: vi.fn() })

    renderPath('/accounts/invalid')

    expect(hooks.useHoldingsWithLivePrices).toHaveBeenCalledWith(Number.NaN, false)
    expect(hooks.useAccountPositions).toHaveBeenCalledWith(Number.NaN, false)
    expect(hooks.useHistory).toHaveBeenCalledWith([], 1200)
    expect(screen.getByText('common.notFound')).toBeInTheDocument()
  })

  it('allows the owner to edit fund units after switching a plan to manual management', () => {
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, id: 42, type: 'BROKERAGE', isManual: true, isOwner: true },
      isLoading: false,
    })
    hooks.useHoldingsWithLivePrices.mockReturnValue({
      data: [{ ticker: 'GES-A1B2C3D4E5F6A1B2C3D4E5F6', name: 'Fonds A', quantity: 0, currentValueEur: 30 }],
    })

    renderPath('/accounts/42')

    expect(screen.getByTestId('holdings-table')).toHaveAttribute('data-manual', 'true')
    expect(screen.getByRole('button', { name: /^edit-GES-/ })).toBeVisible()
  })

  it('keeps imported Groupama funds visible without enabling deletion', () => {
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, id: 42, type: 'EMPLOYEE_SAVINGS', isManual: false, holdingDeletionLocked: true },
      isLoading: false,
    })
    hooks.useHoldingsWithLivePrices.mockReturnValue({
      data: [{ ticker: 'GES-A1B2C3D4E5F6A1B2C3D4E5F6', name: 'Fonds A', quantity: 0, currentValueEur: 30 }],
    })

    renderPath('/accounts/42')

    expect(screen.getByTestId('holdings-table')).toHaveAttribute('data-manual', 'false')
    expect(screen.getByRole('button', { name: /^select-GES-/ })).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: /^delete-GES-/ }))
    expect(screen.queryByTestId('confirm-dialog')).not.toBeInTheDocument()
  })

  it('opens HoldingDetailSheet when selecting a holding row and confirms before deleting', async () => {
    const mutateAsync = vi.fn().mockResolvedValue(undefined)
    hooks.useDeleteHolding.mockReturnValue({ mutate: vi.fn(), mutateAsync, isPending: false })
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, id: 42, type: 'PEA', name: 'My PEA' },
      isLoading: false,
    })
    hooks.useHoldingsWithLivePrices.mockReturnValue({
      data: [{
        ticker: 'CW8',
        name: 'Amundi MSCI World',
        logoUrl: null,
        quantity: 2,
        averageBuyIn: 450,
        currentPrice: 500,
        quoteCurrency: 'EUR',
        currentValueEur: 1000,
        costBasisEur: 900,
        pnlEur: 100,
        pnlPercent: 11.1,
        priceUpdatedAt: '2026-01-14T08:00:00Z',
        priceAsOf: null,
        priceStale: false,
      }],
    })

    renderPath('/accounts/42')

    fireEvent.click(screen.getByRole('button', { name: 'select-CW8' }))
    expect(screen.getByTestId('holding-detail-sheet')).toHaveTextContent('CW8@My PEA')

    fireEvent.click(screen.getByRole('button', { name: 'delete-CW8' }))
    expect(mutateAsync).not.toHaveBeenCalled()
    const dialog = screen.getByTestId('confirm-dialog')
    expect(dialog).toHaveTextContent('holdings.deleteTitle')
    expect(dialog).toHaveTextContent('holdings.deleteConfirm:Amundi MSCI World')

    fireEvent.click(screen.getByRole('button', { name: 'confirm-action' }))
    await waitFor(() => expect(mutateAsync).toHaveBeenCalledWith('CW8'))
  })

  it('surfaces delete holding errors inside ConfirmDialog instead of leaving an unhandled rejection', async () => {
    const mutateAsync = vi.fn().mockRejectedValue(new Error('Forbidden'))
    hooks.useDeleteHolding.mockReturnValue({ mutate: vi.fn(), mutateAsync, isPending: false })
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, id: 42, type: 'PEA', name: 'My PEA' },
      isLoading: false,
    })
    hooks.useHoldingsWithLivePrices.mockReturnValue({
      data: [{
        ticker: 'CW8',
        name: 'Amundi MSCI World',
        logoUrl: null,
        quantity: 2,
        averageBuyIn: 450,
        currentPrice: 500,
        quoteCurrency: 'EUR',
        currentValueEur: 1000,
        costBasisEur: 900,
        pnlEur: 100,
        pnlPercent: 11.1,
        priceUpdatedAt: '2026-01-14T08:00:00Z',
        priceAsOf: null,
        priceStale: false,
      }],
    })

    renderPath('/accounts/42')

    fireEvent.click(screen.getByRole('button', { name: 'delete-CW8' }))
    fireEvent.click(screen.getByRole('button', { name: 'confirm-action' }))
    await waitFor(() => expect(screen.getByTestId('confirm-error')).toBeInTheDocument())
  })

  it('hides holding write actions for co-owners who do not own the account', () => {
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, id: 42, type: 'PEA', name: 'Shared PEA', isOwner: false },
      isLoading: false,
    })
    hooks.useHoldingsWithLivePrices.mockReturnValue({
      data: [{
        ticker: 'CW8',
        name: 'Amundi MSCI World',
        logoUrl: null,
        quantity: 2,
        averageBuyIn: 450,
        currentPrice: 500,
        quoteCurrency: 'EUR',
        currentValueEur: 1000,
        costBasisEur: 900,
        pnlEur: 100,
        pnlPercent: 11.1,
        priceUpdatedAt: '2026-01-14T08:00:00Z',
        priceAsOf: null,
        priceStale: false,
      }],
    })

    const mutateAsync = vi.fn()
    hooks.useDeleteHolding.mockReturnValue({ mutate: vi.fn(), mutateAsync, isPending: false })
    renderPath('/accounts/42')

    fireEvent.click(screen.getByRole('button', { name: 'delete-CW8' }))
    expect(screen.queryByTestId('confirm-dialog')).not.toBeInTheDocument()
  })

  it('keeps Edit in the header and places pinning, Snapshots and Delete in the overflow menu for owners', async () => {
    hooks.useAccount.mockReturnValue({ data: PER_ACCOUNT, isLoading: false })
    renderPath('/accounts/42')

    expect(screen.getByRole('button', { name: 'common.edit' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'common.delete' })).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'accounts.moreActions' }))
    expect(await screen.findByRole('menuitem', { name: 'pin-to-home' })).toBeInTheDocument()
    expect(screen.getByRole('menuitem', { name: 'accounts.snapshots' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('menuitem', { name: 'common.delete' }))
    expect(screen.getByTestId('confirm-dialog')).toHaveTextContent('accounts.deleteTitle')
  })

  it('leaves a co-owner only the pin, their own display choice', async () => {
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, isOwner: false },
      isLoading: false,
    })
    renderPath('/accounts/42')

    expect(screen.queryByRole('button', { name: 'common.edit' })).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'accounts.moreActions' }))
    expect(await screen.findByRole('menuitem', { name: 'pin-to-home' })).toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'accounts.snapshots' })).not.toBeInTheDocument()
    expect(screen.queryByRole('menuitem', { name: 'common.delete' })).not.toBeInTheDocument()
  })

  it('masks credit card reward points when privacy mode hides amounts', () => {
    try {
      useAppStore.getState().setHideAmounts(true)
      hooks.useAccount.mockReturnValue({
        data: {
          ...PER_ACCOUNT,
          type: 'CREDIT_CARD',
          name: 'Gold Card',
          rewardPoints: 14500,
          rewardUnit: 'POINTS',
        },
        isLoading: false,
      })
      renderPath('/accounts/42')

      const miles = fact('miles')
      expect(miles).toHaveTextContent('accounts.amex.miles')
      const valueEl = miles?.querySelector('dd')
      expect(valueEl).toHaveTextContent('*****')
      expect(valueEl?.textContent).not.toMatch(/\d/)
    } finally {
      cleanup()
      useAppStore.getState().setHideAmounts(false)
    }
  })

  it("draws an investment account's value from its whole history, its gain named beside what went in", () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    try {
      vi.setSystemTime(new Date(2026, 0, 15, 12))
      hooks.useAccount.mockReturnValue({ data: PER_ACCOUNT, isLoading: false })
      hooks.useHistory.mockReturnValue({
        data: [
          { date: '2025-03-01', total: 8000, invested: 7000, pnl: 1000 },
          { date: '2026-01-01', total: 9987, invested: 8000, pnl: 1987 },
        ],
      })
      renderPath('/accounts/42')

      // All of it at once: the card's periods filter what is loaded instead of fetching again.
      expect(hooks.useHistory).toHaveBeenCalledWith([42], 1200)
      expect(screen.getByText('portfolio.value')).toBeInTheDocument()
      expect(screen.getByTestId('value-chart')).toHaveAttribute('data-points', '2')
      expect(fact('gain')).toHaveTextContent('accounts.unrealisedGain')
      expect(fact('gain')).toHaveTextContent(/\+1\s?987/)
      expect(fact('invested')).toHaveTextContent(/8\s?000/)
    } finally {
      vi.useRealTimers()
    }
  })

  it("shows a current account's month in and out instead of a curve, and its rows without its name", () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    try {
      vi.setSystemTime(new Date(2026, 11, 16, 12))
      hooks.useAccount.mockReturnValue({ data: { ...PER_ACCOUNT, type: 'CHECKING', cashBalance: null }, isLoading: false })
      hooks.useAccountTransactions.mockReturnValue({
        data: [
          { id: 1, date: '2026-12-01', amount: 2500, description: 'Pay', nativeCurrency: 'EUR' },
          { id: 2, date: '2026-12-03', amount: -80.5, description: 'Shop', nativeCurrency: 'EUR' },
          { id: 3, date: '2026-11-28', amount: -40, description: 'Last month', nativeCurrency: 'EUR' },
        ],
      })
      renderPath('/accounts/42')

      expect(screen.getByText('accounts.balance')).toBeInTheDocument()
      expect(screen.queryByTestId('value-chart')).not.toBeInTheDocument()
      expect(screen.queryAllByRole('radio')).toHaveLength(0)
      expect(fact('incoming')).toHaveTextContent(/2\s?500/)
      expect(fact('outgoing')).toHaveTextContent('80,50')
      expect(transactionsListProps.last?.singleAccount).toBe(true)
      cleanup()

      // A bank that sends no transactions: no month of zeros.
      hooks.useAccountTransactions.mockReturnValue({ data: [] })
      renderPath('/accounts/42')
      expect(screen.getByText('accounts.balance')).toBeInTheDocument()
      expect(fact('incoming')).toBeNull()
    } finally {
      vi.useRealTimers()
    }
  })

  it('leads a loan to a relative with what is still owed and its figures, closes it from the menu, and has no ledger', async () => {
    hooks.useAccount.mockReturnValue({ data: { ...PER_ACCOUNT, type: 'PEER_LOAN', cashBalance: null }, isLoading: false })
    hooks.usePeerLoan.mockReturnValue({
      data: {
        accountId: 42, accountName: 'Jean', configured: true, principal: 2600, lentAt: '2026-02-01',
        expectedBack: '2027-02-01', principalRemaining: 1482.48, interestAccrued: 3.66, interestReceived: 32.48,
        principalRepaid: 1117.52, totalRepaid: 1150, writtenOff: 0, repaidPct: 43, installmentsBehind: 5,
        repayments: [], curve: [],
      },
      isLoading: false,
    })
    transactionsListProps.last = null
    renderPath('/accounts/42')

    expect(screen.getByText('accounts.stillOwed')).toBeInTheDocument()
    expect(screen.getByText(/1[\s\u202f\u00a0,.]482/)).toBeInTheDocument()
    for (const id of ['lent', 'repaid', 'interest', 'back']) expect(fact(id)).not.toBeNull()
    expect(transactionsListProps.last).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'accounts.moreActions' }))
    expect(await screen.findByRole('menuitem', { name: 'peerLoan.actions.close' })).toBeInTheDocument()
    // A statement of a loan to a relative is its repayments, not a balance snapshot.
    expect(screen.queryByRole('menuitem', { name: 'accounts.snapshots' })).not.toBeInTheDocument()
  })

  it('sums up nothing for a loan to a relative without its terms, and waits for them', () => {
    hooks.useAccount.mockReturnValue({ data: { ...PER_ACCOUNT, type: 'PEER_LOAN', cashBalance: null }, isLoading: false })
    hooks.usePeerLoan.mockReturnValue({ data: undefined, isLoading: true })
    const { unmount } = renderPath('/accounts/42')
    expect(screen.queryByText('accounts.stillOwed')).not.toBeInTheDocument()
    unmount()

    hooks.usePeerLoan.mockReturnValue({
      data: {
        accountId: 42, accountName: 'Jean', configured: false, principal: 0, principalRemaining: 0,
        interestAccrued: 0, interestReceived: 0, principalRepaid: 0, totalRepaid: 0, writtenOff: 0, repaidPct: 0,
        repayments: [], curve: [],
      },
      isLoading: false,
    })
    renderPath('/accounts/42')
    expect(screen.queryByText('accounts.stillOwed')).not.toBeInTheDocument()
    expect(screen.queryByText('accounts.balance')).not.toBeInTheDocument()
  })

  it("leads a loan with what is still owed and its schedule's figures, in plain ink and without a ledger", () => {
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, type: 'LOAN', cashBalance: null, currentBalance: -170_000, currentBalanceEur: -170_000 },
      isLoading: false,
    })
    hooks.useLoanSummary.mockReturnValue({
      data: {
        summary: {
          totalInstallments: 240, paidInstallments: 40, remainingInstallments: 200, endDate: '2043-08-01',
          monthlyPayment: 1087.49, monthlyCapital: 636.73, monthlyInterest: 450.76, monthlyInsurance: 0,
          totalCost: 260_998.69, totalCapitalCost: 192_591.55, totalInterestCost: 68_407.14, totalInsuranceCost: 0,
          fileFees: 0, totalRepaid: 43_499.6, capitalRepaid: 24_191.55, interestRepaid: 19_308.05,
          insuranceRepaid: 0, remainingBalance: 168_400, capitalRepaidPct: 13,
        },
        schedule: [],
      },
      isLoading: false,
    })
    transactionsListProps.last = null
    renderPath('/accounts/42')

    expect(screen.getByText('accounts.stillOwed')).toBeInTheDocument()
    // The schedule's figure, the member's share, rather than the account's balance.
    expect(screen.getByText(/168[\s\u202f\u00a0,.]400/)).toBeInTheDocument()
    expect(screen.queryByText(/170[\s\u202f\u00a0,.]000/)).not.toBeInTheDocument()
    for (const id of ['payment', 'end', 'remainingCost', 'repaid']) expect(fact(id)).not.toBeNull()
    expect(transactionsListProps.last).toBeNull()
  })

  it("states a loan's balance alone when no schedule can be computed, and waits for one being computed", () => {
    hooks.useAccount.mockReturnValue({
      data: { ...PER_ACCOUNT, type: 'LOAN', cashBalance: null, currentBalance: -170_000, currentBalanceEur: -170_000 },
      isLoading: false,
    })
    hooks.useLoanSummary.mockReturnValue({ data: undefined, isLoading: true })
    const { unmount } = renderPath('/accounts/42')
    // The whole loan's balance would jump to the member's share once the schedule answers.
    expect(screen.queryByText('accounts.stillOwed')).not.toBeInTheDocument()
    unmount()

    hooks.useLoanSummary.mockReturnValue({ data: undefined, isLoading: false, isError: true })
    renderPath('/accounts/42')
    expect(screen.getByText('accounts.stillOwed')).toBeInTheDocument()
    expect(screen.getByText(/170[\s\u202f\u00a0,.]000/)).toBeInTheDocument()
    expect(fact('payment')).toBeNull()
  })

  it('leads a property with its estimated value and the figures of its line, without a ledger', () => {
    hooks.useAccount.mockReturnValue({ data: { ...PER_ACCOUNT, type: 'REAL_ESTATE', cashBalance: null }, isLoading: false })
    hooks.useRealEstateSummary.mockReturnValue({
      data: {
        properties: [{
          accountId: PER_ACCOUNT.id, sharePercent: 100, grossValue: 412_000, outstandingDebt: 168_400,
          netValue: 243_600, costBasis: 368_800, unrealizedGain: 43_200, rentalIncome: null, loans: [],
        }],
      },
    })
    transactionsListProps.last = null
    renderPath('/accounts/42')

    // "Balance" called a house's value what a bank account holds.
    expect(screen.getByText('property.estimatedValue')).toBeInTheDocument()
    expect(screen.queryByText('accounts.balance')).not.toBeInTheDocument()
    expect(fact('gain')).not.toBeNull()
    expect(fact('equity')).not.toBeNull()
    expect(transactionsListProps.last).toBeNull()
    // Only a property's page asks for the real-estate summary.
    expect(hooks.useRealEstateSummary).toHaveBeenLastCalledWith(true)
  })
})
