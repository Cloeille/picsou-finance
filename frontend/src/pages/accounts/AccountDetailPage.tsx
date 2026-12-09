import { useEffect, useState, useRef, useMemo } from 'react'
import { toast } from 'sonner'
import { useParams, useNavigate, useLocation, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import { useQueryClient } from '@tanstack/react-query'
import {
  useAccount, useAccounts, useAccountDeletionImpact, useAccountHistory, useHoldingsWithLivePrices, useAccountPositions,
  useAccountTransactions, useAddTransaction, useDeleteTransaction,
  useUpdateTransaction, useUpdateHolding, useDeleteHolding, useImportTRTransactions,
  useUpdateAccount, useDeleteAccount, useUpdateDebtMetadata, holdingToPortfolioLine,
} from '@/features/accounts/hooks'
import { euroFundLabelKey, hasSyncedEuroFund } from '@/features/accounts/euro-fund'
import { useCategories, useCategorize, useMerchantLogoUrl } from '@/features/budget/hooks'
import { useHistory } from '@/features/history/hooks'
import { BalanceHistoryChart } from '@/components/shared/BalanceHistoryChart'
import { NetWorthChart } from '@/components/shared/NetWorthChart'
import { HoldingsTable } from '@/components/shared/HoldingsTable'
import { HoldingDetailSheet } from '@/components/shared/HoldingDetailSheet'
import { HoldingClassificationModal } from '@/pages/analysis/HoldingClassificationModal'
import { PositionsByProduct } from '@/components/shared/PositionsByProduct'
import { RealizedPnlSection } from '@/components/shared/RealizedPnlSection'
import { TransactionsList } from '@/components/shared/TransactionsList'
import { AddTransactionModal } from '@/components/shared/AddTransactionModal'
import { AccountForm, type AccountFormData } from '@/components/shared/AccountForm'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ImportTransactionsModal } from '@/components/shared/ImportTransactionsModal'
import { EditHoldingModal } from '@/components/shared/EditHoldingModal'
import { MonthEndBalanceModal } from '@/components/shared/MonthEndBalanceModal'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { useAppStore } from '@/stores/app-store'
import { AccountTypeBadge } from '@/components/shared/AccountTypeBadge'
import { CardNatureField } from '@/components/shared/CardNatureField'
import { PageHeader } from '@/components/shared/PageHeader'
import { ErrorState } from '@/components/shared/ErrorState'
import { buildBackState } from '@/lib/back-navigation'
import { LoanDetailSection } from '@/components/loan/LoanDetailSection'
import { PeerLoanDetailSection } from '@/components/peer-loan/PeerLoanDetailSection'
import { CreatePeerLoanDialog } from '@/components/peer-loan/CreatePeerLoanDialog'
import { AssignRepaymentDialog } from '@/components/peer-loan/AssignRepaymentDialog'
import {
  useAssignPeerLoanRepayment,
  useCreatePeerLoanFromTransaction,
  useOpenPeerLoans,
} from '@/features/peer-loans/hooks'
import { extractErrorMessage, formatApiError, getErrorCode } from '@/lib/errors'
import { OwnershipEditor } from '@/components/property/OwnershipEditor'
import { SavingsConfigSection } from '@/features/savings/SavingsConfigSection'
import { useSavingsSuggestions } from '@/features/savings/hooks'
import { PropertyDetailSection } from '@/components/property/PropertyDetailSection'
import { ScpiDetailSection } from '@/components/scpi/ScpiDetailSection'
import { LifeContractSection } from '@/components/accounts/LifeContractSection'
import { AccountDividendsSection } from '@/components/dividends/AccountDividendsSection'
import { PinToDashboardButton } from '@/components/accounts/PinToDashboardButton'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Skeleton } from '@/components/ui/skeleton'
import {
  CalendarBlank,
  DotsThree,
  PencilSimple,
  Trash,
  TrendUp,
  TrendDown,
  UploadSimple,
} from '@phosphor-icons/react'
import { NEGATIVE_AMOUNT_CLASS, signedAmountClass } from '@/lib/money'
import { useMoney } from '@/hooks/use-money'
import { cn, formatLocalDate, formatNumber, formatPercent, localeFromLanguage, toLocalIsoDate } from '@/lib/utils'
import { accountTypeLabelKey, CASH_ACCOUNT_TYPES, HOLDING_ACCOUNT_TYPES, INVESTMENT_ACCOUNT_TYPES } from '@/lib/constants'
import { type TimeRange } from '@/components/shared/TimeRangeSelector'
import type { AccountRequest, HoldingResponse, Transaction } from '@/types/api'


/**
 * One account's page: value history, holdings and positions, transactions, and the sections that
 * only apply to its type (property, SCPI, a synced CORUM Life contract, dividends).
 */
const ACCOUNT_HISTORY_RANGES: TimeRange[] = ['7D', '1M', '3M', 'YTD', '1Y', 'ALL']

export function AccountDetailPage() {
  const referenceCurrency = useAppStore(state => state.referenceCurrency)
  const money = useMoney()
  const { id } = useParams<{ id: string }>()
  const navigate = useNavigate()
  const location = useLocation()
  const [searchParams, setSearchParams] = useSearchParams()
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const accountId = id && /^\d+$/.test(id) ? Number(id) : Number.NaN
  const hasValidAccountId = Number.isFinite(accountId) && accountId > 0
  const activeSavingsTab = searchParams.get('tab') === 'config' ? 'config' : 'overview'

  const { data: account, isLoading, isError, refetch } = useAccount(accountId)
  const showHoldings = account ? HOLDING_ACCOUNT_TYPES.includes(account.type) : false
  const { data: accounts } = useAccounts()
  const updateAccount = useUpdateAccount()
  const updateDebt = useUpdateDebtMetadata()
  const deleteAccount = useDeleteAccount()
  const { data: history } = useAccountHistory(accountId)
  const { data: holdings } = useHoldingsWithLivePrices(accountId, showHoldings)
  const { data: positions } = useAccountPositions(accountId, showHoldings)
  const { data: transactions } = useAccountTransactions(accountId)
  const addTxMutation = useAddTransaction(accountId)
  const deleteTxMutation = useDeleteTransaction(accountId)
  const updateTxMutation = useUpdateTransaction(accountId)
  const deleteHoldingMutation = useDeleteHolding(accountId)
  const updateHoldingMutation = useUpdateHolding(accountId)
  const importTRMutation = useImportTRTransactions(accountId)
  const createPeerLoan = useCreatePeerLoanFromTransaction()
  const assignRepayment = useAssignPeerLoanRepayment()
  const openLoans = useOpenPeerLoans()
  const [range, setRange] = useState<TimeRange>('1Y')
  const { data: pnlData } = useHistory(hasValidAccountId ? [accountId] : [], range === 'ALL' ? 1200 : 12)
  const { data: savingsSuggestions } = useSavingsSuggestions()
  const { data: categories } = useCategories()
  const categorizeMutation = useCategorize()
  const logoUrlFor = useMerchantLogoUrl()
  const qc = useQueryClient()

  const [showHistory, setShowHistory] = useState(false)
  const [showEditForm, setShowEditForm] = useState(false)
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false)
  const [showAddTx, setShowAddTx] = useState(false)
  const { data: deletionImpact } = useAccountDeletionImpact(showDeleteConfirm ? accountId : null)

  const editDefaultValues: Partial<AccountFormData> | undefined = useMemo(() => {
    if (!account) return undefined
    const debt = account.debt
    return {
      name: account.name,
      type: account.type,
      provider: (account.type === 'LOAN' ? debt?.lenderName : account.provider) ?? '',
      currency: account.currency,
      currentBalance: account.type === 'CREDIT_CARD'
        ? Math.abs(account.currentBalance)
        : account.currentBalance,
      isManual: account.isManual,
      color: account.color,
      ticker: account.ticker ?? '',
      logoKey: account.logoKey ?? '',
      openedAt: account.openedAt ?? '',
      ...(debt
        ? {
            borrowedAmount: debt.borrowedAmount,
            interestRatePct: debt.interestRate != null ? debt.interestRate * 100 : undefined,
            monthlyPayment: debt.monthlyPayment ?? undefined,
            insuranceMonthly: debt.insuranceMonthly ?? undefined,
            fileFees: debt.fileFees ?? undefined,
            startDate: debt.startDate ?? '',
            endDate: debt.endDate ?? '',
            linkedAccountId: debt.linkedAccountId ?? undefined,
          }
        : {}),
    }
  }, [account])

  async function handleEditSubmit(data: AccountFormData) {
    if (!account) return
    const request: AccountRequest = {
      name: data.name,
      type: data.type,
      provider: data.provider || undefined,
      currency: data.currency,
      currentBalance: data.currentBalance,
      isManual: data.isManual,
      color: data.color,
      ticker: data.ticker || undefined,
      logoKey: data.logoKey || undefined,
      institutionId: data.institutionId,
      openedAt: data.openedAt || undefined,
    }
    try {
      await updateAccount.mutateAsync({ id: account.id, data: request })
      if (data.type === 'LOAN' && data.borrowedAmount && data.borrowedAmount > 0) {
        await updateDebt.mutateAsync({
          id: account.id,
          data: {
            borrowedAmount: data.borrowedAmount,
            interestRate: data.interestRatePct != null ? data.interestRatePct / 100 : undefined,
            monthlyPayment: data.monthlyPayment,
            insuranceMonthly: data.insuranceMonthly,
            fileFees: data.fileFees,
            lenderName: data.provider || undefined,
            startDate: data.startDate || undefined,
            endDate: data.endDate || undefined,
            linkedAccountId: data.linkedAccountId ?? null,
          },
        })
      }
      setShowEditForm(false)
    } catch (err) {
      toast.error(
        getErrorCode(err) === 'ACCOUNT_TAKE_OVER_UNSUPPORTED'
          ? t('accounts.takeOverUnsupported')
          : formatApiError(err, t),
      )
    }
  }

  const [deleteAccountError, setDeleteAccountError] = useState<string | null>(null)
  const activeAccountIdRef = useRef(accountId)
  useEffect(() => {
    activeAccountIdRef.current = accountId
  }, [accountId])

  async function handleConfirmDelete() {
    if (!account) return
    const targetAccountId = account.id
    setDeleteAccountError(null)
    try {
      await deleteAccount.mutateAsync(targetAccountId)
      if (!Object.is(activeAccountIdRef.current, targetAccountId)) return
      setShowDeleteConfirm(false)
      navigate('/accounts')
    } catch (err) {
      if (!Object.is(activeAccountIdRef.current, targetAccountId)) return
      setDeleteAccountError(formatApiError(err, t))
    }
  }
  const [showImport, setShowImport] = useState(false)
  const [editingTx, setEditingTx] = useState<Transaction | null>(null)
  const [selectedTicker, setSelectedTicker] = useState<string | null>(null)
  const [editingHolding, setEditingHolding] = useState<HoldingResponse | null>(null)
  const [classifyingHolding, setClassifyingHolding] = useState<HoldingResponse | null>(null)
  const [deletingHolding, setDeletingHolding] = useState<HoldingResponse | null>(null)
  const [deleteHoldingError, setDeleteHoldingError] = useState<string | null>(null)
  // AccountDetailPage is reused across /accounts/:id changes: clear overlays when switching accounts.
  const [prevAccountId, setPrevAccountId] = useState(accountId)
  if (!Object.is(accountId, prevAccountId)) {
    setPrevAccountId(accountId)
    setShowHistory(false)
    setShowEditForm(false)
    setShowDeleteConfirm(false)
    setDeleteAccountError(null)
    setSelectedTicker(null)
    setEditingHolding(null)
    setClassifyingHolding(null)
    setDeletingHolding(null)
    setDeleteHoldingError(null)
    setRange('1Y')
  }
  const selectedHolding = selectedTicker ? (holdings?.find((h) => h.ticker === selectedTicker) ?? null) : null
  const canManageHoldings = account?.isOwner !== false
  const [peerLoanTx, setPeerLoanTx] = useState<Transaction | null>(null)
  const [repaymentTx, setRepaymentTx] = useState<Transaction | null>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)

  function handleFileChange(event: React.ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0]
    if (file) {
      importTRMutation.mutate(file, {
        onSuccess: (result) => {
          if (result && result.inserted > 0) {
            toast.success(
              result.skipped > 0
                ? t('accounts.importSuccessWithSkipped', { count: result.inserted, skipped: result.skipped })
                : t('accounts.importSuccess', { count: result.inserted }),
            )
          } else {
            toast.info(t('accounts.importAlreadyDone'))
          }
        },
        onError: (err) => {
          toast.error(t('accounts.importError', { message: err instanceof Error ? err.message : 'Unknown error' }))
        },
      })
    }
    if (fileInputRef.current) {
      fileInputRef.current.value = ''
    }
  }

  function handleCategorize(txId: number, categoryId: number) {
    categorizeMutation.mutate(
      { id: txId, data: { categoryId, createRule: false } },
      {
        // The hook's own onSuccess already invalidates ['budget'] and ['dashboard'].
        // Additionally refresh the account transaction list so the new category shows.
        onSuccess: () => qc.invalidateQueries({ queryKey: ['accounts', accountId, 'transactions'] }),
      },
    )
  }

  if (!account && !isLoading) {
    return (
      <div className="space-y-4">
        <PageHeader title={t('accounts.title')} back={{ to: '/accounts' }} />
        <ErrorState
          message={isError ? t('common.error') : t('common.notFound')}
          onRetry={isError ? () => void refetch() : undefined}
        />
      </div>
    )
  }

  const chartData = (history ?? []).map(s => ({ date: s.date, balance: s.balance }))
  const isLoan = account?.type === 'LOAN'
  // A peer loan is a receivable: its own section replaces the transaction ledger and the
  // snapshot list, exactly as a LOAN's amortization view does.
  const isPeerLoan = account?.type === 'PEER_LOAN'
  const hidesLedger = isLoan || isPeerLoan
  const canStartPeerLoan = account ? CASH_ACCOUNT_TYPES.includes(account.type) : false
  // A freshly bank-synced livret is typed CHECKING until configured, so also surface the
  // section when it already has a config or the detector flagged it as a savings candidate.
  const savingsSuggestion = Array.isArray(savingsSuggestions)
    ? savingsSuggestions.find(s => s.accountId === account?.id)
    : undefined
  const isSavings = account
    ? (account.type === 'SAVINGS' || account.type === 'LEP' || !!account.savingsConfig || !!savingsSuggestion)
    : false
  const isRealEstate = account?.type === 'REAL_ESTATE'
  const isScpi = account?.type === 'SCPI'
  // Mirrors the backend: trades rebuild positions, so a synced investment account keeps its
  // provider's; cash lines never touch a synced balance, so every other non-loan account takes them.
  const canImportCsv = account
    ? !isLoan && !isPeerLoan && (account.isManual || !INVESTMENT_ACCOUNT_TYPES.includes(account.type))
    : false
  const recentSnapshots = [...(history ?? [])].reverse().slice(0, 10)

  // The backend owns EUR valuation and falls back atomically to the broker snapshot.
  const displayBalance = account?.currentBalanceEur ?? 0
  // A due date already behind us is the last statement, already debited (deferred-debit cards).
  const statementSettled = account?.cardNature === 'DEFERRED_DEBIT'
    && account.paymentDueDate != null && account.paymentDueDate <= toLocalIsoDate()

  // PnL from unified history endpoint (pre-computed by backend)
  const pnlLatest = pnlData && pnlData.length > 0 ? pnlData[pnlData.length - 1] : null
  const canShowPnl = pnlLatest !== null
    && pnlLatest.invested !== null
    && pnlLatest.invested > 0
    && pnlLatest.pnl !== null
  const pnl = canShowPnl ? pnlLatest.pnl : null
  const pnlPct = pnl !== null && pnlLatest !== null && pnlLatest.invested !== null && pnlLatest.invested > 0
    ? (pnl / pnlLatest.invested) * 100 : null
  const pnlColor = signedAmountClass(pnl)

  // History + holdings + transactions + snapshots. Rendered flat for most accounts,
  // or inside the "Aperçu" tab for savings accounts (config lives in its own tab).
  const overviewSections = (
    <>
      {/* History chart */}
      {!hidesLedger && showHoldings && pnlData && pnlData.length > 1 ? (
        <Card>
          <CardHeader>
            <CardTitle className="text-base">{t('accounts.valueAndInvested')}</CardTitle>
          </CardHeader>
          <CardContent>
            <NetWorthChart data={pnlData} range={range} ranges={ACCOUNT_HISTORY_RANGES} onRangeChange={setRange} totalLabel={t('accounts.balance')} />
          </CardContent>
        </Card>
      ) : !hidesLedger && chartData.length > 1 ? (
        <Card>
          <CardHeader>
            <CardTitle className="text-base">{t('accounts.history')}</CardTitle>
          </CardHeader>
          <CardContent>
            <BalanceHistoryChart data={chartData} />
          </CardContent>
        </Card>
      ) : null}

      {/* Holdings and realized P&L are rendered once, above, outside this fragment. */}

      {/* Transactions */}
      {!hidesLedger && transactions && (
        <>
          <input
            type="file"
            accept=".csv"
            className="hidden"
            ref={fileInputRef}
            onChange={handleFileChange}
          />
          <TransactionsList
            actions={<>
              {account?.provider === 'Trade Republic' && account?.type === 'CHECKING' && (
                <Button size="sm" variant="outline" onClick={() => fileInputRef.current?.click()} disabled={importTRMutation.isPending}>
                  {importTRMutation.isPending ? t('common.loading') : t('accounts.importCsvTR')}
                </Button>
              )}
              {canImportCsv && (
                <Button size="sm" variant="outline" onClick={() => setShowImport(true)}>
                  <UploadSimple className="size-4" />
                  {t('import.importCsv')}
                </Button>
              )}
              <Button size="sm" variant="outline" onClick={() => setShowAddTx(true)}>
                + {t('common.add')}
              </Button>
            </>}
            transactions={transactions}
            logoUrlFor={logoUrlFor}
            accountProvider={account?.provider}
            onDelete={(txId) => deleteTxMutation.mutateAsync(txId)}
            onEdit={(tx) => setEditingTx(tx)}
            categories={categories}
            onCategorize={handleCategorize}
            onCreatePeerLoan={setPeerLoanTx}
            onAssignRepayment={setRepaymentTx}
            canAssignRepayment={(tx) => tx.amount > 0 && canStartPeerLoan}
            canCreatePeerLoan={(tx) => tx.amount < 0 && canStartPeerLoan}
          />
        </>
      )}

      {/* Snapshot list */}
      {!hidesLedger && recentSnapshots.length > 0 && (
        <Card>
          <CardHeader>
            <CardTitle className="text-base">{t('accounts.snapshots')}</CardTitle>
          </CardHeader>
          <CardContent className="p-0">
            {recentSnapshots.map(snap => (
              <div
                key={snap.id}
                className="flex items-center justify-between px-4 py-3 border-b last:border-0"
              >
                <span className="text-sm text-muted-foreground">
                  {formatLocalDate(snap.date)}
                </span>
                <CurrencyDisplay value={snap.balance} className="text-sm font-semibold" />
              </div>
            ))}
          </CardContent>
        </Card>
      )}
    </>
  )

  return (
    <div className="space-y-4">
      <PageHeader
        surtitle={
          account
            ? `${t(accountTypeLabelKey(account.type))}${account.provider ? ` · ${account.provider}` : ''}`
            : undefined
        }
        title={account?.name ?? ''}
        back={{ to: '/accounts' }}
        actions={
          <div className="flex flex-wrap items-center gap-2">
            {account && <PinToDashboardButton account={account} />}
            {account && account.isOwner !== false && (
              <>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => setShowEditForm(true)}
                >
                  <PencilSimple className="size-3.5" aria-hidden="true" />
                  {t('common.edit')}
                </Button>
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      type="button"
                      variant="outline"
                      size="icon-sm"
                      aria-label={t('common.actions')}
                    >
                      <DotsThree className="size-4" aria-hidden="true" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end">
                    {!isPeerLoan && (
                      <>
                        <DropdownMenuItem onSelect={() => setShowHistory(true)}>
                          <CalendarBlank className="size-4" aria-hidden="true" />
                          {t('accounts.snapshots')}
                        </DropdownMenuItem>
                        <DropdownMenuSeparator />
                      </>
                    )}
                    <DropdownMenuItem
                      variant="destructive"
                      onSelect={() => {
                        setDeleteAccountError(null)
                        setShowDeleteConfirm(true)
                      }}
                    >
                      <Trash className="size-4" aria-hidden="true" />
                      {t('common.delete')}
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              </>
            )}
          </div>
        }
      />

      {/* Balance card */}
      {isLoading && !account ? (
        <Card>
          <CardContent>
            <Skeleton className="h-8 w-48 mb-2" />
            <Skeleton className="h-5 w-32" />
          </CardContent>
        </Card>
      ) : account ? (
        <Card>
        <CardHeader className="pb-3">
          <CardTitle className="flex flex-wrap items-center gap-3">
            <div className="flex min-w-0 items-center gap-2">
              <div className="size-3 shrink-0 rounded-full" style={{ backgroundColor: account.color }} />
              <span className="truncate">{account.name}</span>
              <AccountTypeBadge type={account.type} />
            </div>
          </CardTitle>
        </CardHeader>
        <CardContent>
          {account.type === 'CREDIT_CARD' ? (
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
              <div>
                <p className="mb-1 text-xs text-muted-foreground">{t('accounts.currentDebt')}</p>
                <CurrencyDisplay value={displayBalance} className="text-3xl font-bold tabular-nums" />
              </div>
              {account.paymentDueAmount != null && <div>
                <p className="mb-1 text-xs text-muted-foreground">{t(statementSettled ? 'accounts.amex.lastStatement' : 'accounts.amex.amountDue')}</p>
                <CurrencyDisplay value={account.paymentDueAmount} className="text-xl font-semibold tabular-nums" />
              </div>}
              {account.paymentDueDate && <div>
                <p className="mb-1 text-xs text-muted-foreground">{t(statementSettled ? 'accounts.amex.debitedOn' : 'accounts.amex.dueDate')}</p>
                <p className="text-base font-medium">{formatLocalDate(account.paymentDueDate)}</p>
              </div>}
              <CardNatureField nature={account.cardNature} />
              {account.rewardPoints != null && <div>
                <p className="mb-1 text-xs text-muted-foreground">{t('accounts.amex.miles')}</p>
                <p className="text-xl font-semibold tabular-nums">{money.quantity(formatNumber(account.rewardPoints, locale))}</p>
              </div>}
            </div>
          ) : <>
            <p className="text-xs text-muted-foreground mb-1">{t('accounts.currentBalance')}</p>
            <CurrencyDisplay value={displayBalance} className={cn('text-3xl font-bold', isLoan ? NEGATIVE_AMOUNT_CLASS : 'text-foreground')} />
            {showHoldings && account.cashBalance != null && (
              <p className="mt-1 text-xs text-muted-foreground">
                {t('common.labelColon', { label: t(hasSyncedEuroFund(account) ? euroFundLabelKey(account) : 'accounts.cashBalance') })} <CurrencyDisplay value={account.cashBalance} className="text-foreground" />
              </p>
            )}
            {account.currency !== referenceCurrency && (
              <p className="text-xs text-muted-foreground mt-0.5">
                <CurrencyDisplay value={account.currentBalance} currency={account.currency} className="text-foreground" />
                {account.ticker ? ` (${account.ticker})` : ''}
              </p>
            )}
            {showHoldings && pnl !== null && (
              <div
                className="mt-3 flex items-center gap-2"
                data-testid="portfolio-performance"
              >
                <span className="sr-only">{t('dashboard.portfolioPerformance')}</span>
                {pnl >= 0
                  ? <TrendUp className={pnlColor || 'text-muted-foreground'} size={16} />
                  : <TrendDown className={pnlColor} size={16} />}
                <span className={cn('text-sm font-medium', pnlColor)}>
                  <CurrencyDisplay value={pnl} showSign />
                  {pnlPct !== null && (
                    <span className="ml-1 font-normal text-muted-foreground">
                      ({formatPercent(pnlPct, { signed: true }, locale)})
                    </span>
                  )}
                </span>
              </div>
            )}
          </>
          }
        </CardContent>
        </Card>
      ) : null}

      {/* Loan detail */}
      {isLoan && account && <LoanDetailSection accountId={account.id} />}
      {/* A mortgage split is independent from the property's and from the debt details:
          the editor lives outside the summary's loading and error branches so the split
          stays editable with or without debt details, for owners and co-owners
          (issues #354, #550). */}
      {isLoan && account && (
        <OwnershipEditor accountId={account.id} canEdit={account.isOwner !== false} />
      )}

      {/* Peer loan detail: nominal receivable, dated ledger, forecast and closure */}
      {isPeerLoan && account && <PeerLoanDetailSection key={`peer-loan-${account.id}`} accountId={account.id} />}

      {/* Property detail: description, valuation, financing and ownership split */}
      {isRealEstate && account && <PropertyDetailSection key={`property-${account.id}`} account={account} />}

      {isScpi && account && <ScpiDetailSection key={`scpi-${account.id}`} account={account} />}

      {/* Contract figures the insurer reports (a synced assurance-vie). */}
      {account?.type === 'ASSURANCE_VIE' && account.contract && <LifeContractSection account={account} />}

      {/* Upcoming dividends for a libre securities account, a brokerage account or a PEA only.
          Other wrappers (assurance vie, PER, employee savings) and a checking account stay off
          this view. Keyed on the account id: this route reuses the page across :id, and the
          carousel scroll must not carry from one compte to the next. */}
      {account && (account.type === 'COMPTE_TITRES' || account.type === 'BROKERAGE' || account.type === 'PEA') && (
        <AccountDividendsSection
          key={`dividends-${account.id}`}
          accountId={account.id}
          holdings={holdings}
        />
      )}

      {/* Holdings — grouped by product when the connector reports one (crypto exchanges),
          otherwise the flat table.

          Both are keyed on the account id so their column sort resets when the reader moves to
          another account. This route keeps the same component across a change of :id, so without
          the key a sort chosen on one portfolio would silently carry over to the next. The prefix
          keeps it distinct from the realized P&L section's key: both are siblings here. */}
      {showHoldings && (
        holdings ? (
          positions && positions.length > 0 ? (
            <PositionsByProduct key={`holdings-${accountId}`} positions={positions} />
          ) : (
            <HoldingsTable
              key={`holdings-${accountId}`}
              holdings={holdings}
              onSelect={(h) => setSelectedTicker(h.ticker)}
              onEdit={canManageHoldings ? setEditingHolding : undefined}
              onClassify={canManageHoldings ? setClassifyingHolding : undefined}
              onDelete={canManageHoldings ? (h) => {
                setDeleteHoldingError(null)
                setDeletingHolding(h)
              } : undefined}
            />
          )
        ) : (
          <Card>
            <CardContent>
              <Skeleton className="h-32 w-full" />
            </CardContent>
          </Card>
        )
      )}

      {/* Realized P&L on closed positions (investment accounts only) */}
      {showHoldings && <RealizedPnlSection key={`realized-${accountId}`} accountId={accountId} enabled={showHoldings} />}

      {/* Savings accounts: split into Overview / Config tabs so the page stays clean. */}
      {isSavings && account ? (
        <Tabs
          value={activeSavingsTab}
          onValueChange={(next) => setSearchParams(next === 'config' ? { tab: 'config' } : {}, { replace: true })}
        >
          <TabsList className="w-full">
            <TabsTrigger value="overview">{t('accounts.tabOverview')}</TabsTrigger>
            <TabsTrigger value="config">{t('savings.configSection')}</TabsTrigger>
          </TabsList>
          <TabsContent value="overview" className="mt-4 space-y-4">
            {overviewSections}
          </TabsContent>
          <TabsContent value="config" className="mt-4">
            <SavingsConfigSection
              key={`savings-${account.id}`}
              accountId={account.id}
              initialConfig={account.savingsConfig}
              suggestedProduct={savingsSuggestion?.suggestedProduct}
              suggestedRate={savingsSuggestion?.defaultAnnualRate}
            />
          </TabsContent>
        </Tabs>
      ) : (
        overviewSections
      )}

      {/* Add Transaction modal */}
      {account && (
        <AddTransactionModal
          open={showAddTx}
          onOpenChange={setShowAddTx}
          accountId={account.id}
          accountType={account.type}
          onSubmit={async (data) => { await addTxMutation.mutateAsync(data) }}
          isLoading={addTxMutation.isPending}
        />
      )}

      {/* Import CSV modal: trades on a manual investment account, statement lines on any other */}
      {account && canImportCsv && (
        <ImportTransactionsModal
          open={showImport}
          onOpenChange={setShowImport}
          accountId={account.id}
        />
      )}

      {/* Edit Transaction modal */}
      {account && editingTx && (
        <AddTransactionModal
          open={!!editingTx}
          onOpenChange={(open) => { if (!open) setEditingTx(null) }}
          accountId={account.id}
          accountType={account.type}
          initialValues={{
            id: editingTx.id,
            date: editingTx.date,
            description: editingTx.description,
            amount: editingTx.amount,
            txType: editingTx.txType ?? null,
            ticker: editingTx.ticker ?? undefined,
            name: editingTx.name ?? undefined,
            quantity: editingTx.quantity ?? undefined,
            pricePerUnit: editingTx.pricePerUnit ?? undefined,
            currency: editingTx.nativeCurrency,
            categoryId: editingTx.categoryId ?? undefined,
          }}
          onSubmit={async (data) => {
            await updateTxMutation.mutateAsync({ txId: editingTx.id, data })
            setEditingTx(null)
          }}
          isLoading={updateTxMutation.isPending}
        />
      )}

      {/* Holding detail drawer — same sheet as Dashboard */}
      {selectedHolding && account && (
        <HoldingDetailSheet
          line={holdingToPortfolioLine(selectedHolding, account)}
          onClose={() => setSelectedTicker(null)}
        />
      )}

      {/* Classify holding modal */}
      {classifyingHolding && (
        <HoldingClassificationModal
          open
          accountId={account?.id ?? null}
          ticker={classifyingHolding.ticker}
          name={classifyingHolding.name ?? classifyingHolding.ticker}
          onClose={() => setClassifyingHolding(null)}
        />
      )}

      {/* Delete holding confirmation */}
      <ConfirmDialog
        open={!!deletingHolding}
        onOpenChange={(open) => {
          if (!open) {
            setDeletingHolding(null)
            setDeleteHoldingError(null)
          }
        }}
        title={t('holdings.deleteTitle')}
        description={t('holdings.deleteConfirm', {
          name: deletingHolding?.name ?? deletingHolding?.ticker ?? '',
        })}
        error={deleteHoldingError ?? undefined}
        onConfirm={async () => {
          if (!deletingHolding) return
          setDeleteHoldingError(null)
          try {
            await deleteHoldingMutation.mutateAsync(deletingHolding.ticker)
            setDeletingHolding(null)
          } catch (err) {
            setDeleteHoldingError(formatApiError(err, t))
          }
        }}
        loading={deleteHoldingMutation.isPending}
        variant="destructive"
      />

      {/* Edit Holding modal */}
      <EditHoldingModal
        open={!!editingHolding}
        onOpenChange={(open) => { if (!open) setEditingHolding(null) }}
        holding={editingHolding}
        // Synced accounts (on-chain wallets, exchanges) own the quantity from
        // the chain/exchange, so only the cost basis is editable there.
        quantityReadOnly={account ? !account.isManual : false}
        onSubmit={async (ticker, quantity, averageBuyIn) => {
          await updateHoldingMutation.mutateAsync({ ticker, data: { quantity, averageBuyIn } })
          setEditingHolding(null)
        }}
        isLoading={updateHoldingMutation.isPending}
      />

      {/* Create a peer loan from an outgoing transaction (the transaction becomes its
          cash leg, so the outflow is not counted twice). */}
      <CreatePeerLoanDialog
        open={!!peerLoanTx}
        onOpenChange={(open) => { if (!open) setPeerLoanTx(null) }}
        transaction={peerLoanTx}
        loading={createPeerLoan.isPending}
        onSubmit={async (data) => {
          try {
            const created = await createPeerLoan.mutateAsync(data)
            toast.success(t('peerLoan.fromTransaction.created'))
            setPeerLoanTx(null)
            navigate(`/accounts/${created.accountId}`, { state: buildBackState(location) })
          } catch (err) {
            toast.error(extractErrorMessage(err, t('common.error')))
            throw err
          }
        }}
      />

      <AssignRepaymentDialog
        open={!!repaymentTx}
        onOpenChange={(open) => { if (!open) setRepaymentTx(null) }}
        transaction={repaymentTx}
        loans={openLoans.data ?? []}
        loading={assignRepayment.isPending}
        onSubmit={async (loanAccountId, data) => {
          try {
            await assignRepayment.mutateAsync({ accountId: loanAccountId, data })
            toast.success(t('peerLoan.assignRepayment.created'))
            setRepaymentTx(null)
            navigate(`/accounts/${loanAccountId}`, { state: buildBackState(location) })
          } catch (err) {
            toast.error(extractErrorMessage(err, t('common.error')))
            throw err
          }
        }}
      />

      {/* Monthly history dialog */}
      <MonthEndBalanceModal
        open={showHistory}
        onClose={() => setShowHistory(false)}
        accountId={accountId}
        history={history}
        amountOwed={account?.type === 'CREDIT_CARD'}
      />

      {/* Edit & delete account dialogs */}
      <AccountForm
        key={account?.id}
        open={showEditForm}
        onOpenChange={setShowEditForm}
        onSubmit={handleEditSubmit}
        defaultValues={editDefaultValues}
        canTakeOver={account?.canTakeOver}
        accounts={accounts}
        title={t('accounts.editAccount')}
        loading={updateAccount.isPending || updateDebt.isPending}
      />

      <ConfirmDialog
        open={showDeleteConfirm}
        onOpenChange={(open) => {
          if (!open && !deleteAccount.isPending) {
            setShowDeleteConfirm(false)
            setDeleteAccountError(null)
          }
        }}
        title={t('accounts.deleteAccount')}
        description={
          deletionImpact?.removesConnection
            ? `${t('accounts.deleteConfirm')} ${t('accounts.deleteRemovesConnection', { connection: deletionImpact.connectionLabel })}`
            : t('accounts.deleteConfirm')
        }
        onConfirm={() => void handleConfirmDelete()}
        loading={deleteAccount.isPending}
        error={deleteAccountError ?? undefined}
        variant="destructive"
      />
    </div>
  )
}
