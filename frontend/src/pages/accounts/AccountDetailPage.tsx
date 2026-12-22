import { useCallback, useEffect, useState, useRef, useMemo } from 'react'
import { toast } from 'sonner'
import { useParams, useNavigate, useLocation, useSearchParams } from 'react-router'
import { useTranslation } from 'react-i18next'
import {
  useAccount, useAccounts, useAccountDeletionImpact, useCrowdfundingLoans, useAccountHistory, useHoldingsWithLivePrices, useAccountPositions,
  useAccountTransactions, useAddTransaction, useDeleteTransaction,
  useMergeTransactions, useTransactionConflicts, useUpdateTransaction, useUpdateHolding, useDeleteHolding, useImportTRTransactions,
  useUpdateAccount, useDeleteAccount, useUpdateDebtMetadata, useRealEstateSummary, useLoanSummary, holdingToPortfolioLine,
} from '@/features/accounts/hooks'
import { useCategories, useMerchantLogoUrl } from '@/features/budget/hooks'
import { useFileOperations } from '@/pages/budget/useFileOperations'
import { useHistory } from '@/features/history/hooks'
import { HoldingsTable } from '@/components/shared/HoldingsTable'
import { HoldingDetailSheet } from '@/components/shared/HoldingDetailSheet'
import { HoldingClassificationModal } from '@/pages/analysis/HoldingClassificationModal'
import { PositionsByProduct } from '@/components/shared/PositionsByProduct'
import { RealizedPnlSection } from '@/components/shared/RealizedPnlSection'
import { CrowdfundingLoansSection } from '@/components/crowdfunding/CrowdfundingLoansSection'
import { LoanInterestChange } from '@/components/crowdfunding/LoanInterestChange'
import { LoanRepaymentsView } from '@/components/crowdfunding/LoanRepaymentsView'
import { isCollectingLine, loanForLine } from '@/components/crowdfunding/platform-line'
import { TransactionsList } from '@/components/shared/TransactionsList'
import { MergeTransactionsDialog } from '@/components/shared/MergeTransactionsDialog'
import { TransactionImportConflictsCard } from '@/components/shared/TransactionImportConflictsCard'
import { AddTransactionModal } from '@/components/shared/AddTransactionModal'
import { AccountForm, type AccountFormData } from '@/components/shared/AccountForm'
import { ConfirmDialog } from '@/components/shared/ConfirmDialog'
import { ImportTransactionsModal } from '@/components/shared/ImportTransactionsModal'
import { EditHoldingModal } from '@/components/shared/EditHoldingModal'
import { MonthEndBalanceModal } from '@/components/shared/MonthEndBalanceModal'
import { useAppStore } from '@/stores/app-store'
import { PageHeader } from '@/components/shared/PageHeader'
import { ErrorState } from '@/components/shared/ErrorState'
import { buildBackState } from '@/lib/back-navigation'
import { LoanDetailSection } from '@/components/loan/LoanDetailSection'
import { PeerLoanDetailSection } from '@/components/peer-loan/PeerLoanDetailSection'
import { useClosePeerLoanItem } from '@/components/peer-loan/useClosePeerLoanItem'
import { CreatePeerLoanDialog } from '@/components/peer-loan/CreatePeerLoanDialog'
import { AssignRepaymentDialog } from '@/components/peer-loan/AssignRepaymentDialog'
import {
  useAssignPeerLoanRepayment,
  useCreatePeerLoanFromTransaction,
  useOpenPeerLoans,
  usePeerLoan,
} from '@/features/peer-loans/hooks'
import { formatApiError, getErrorCode, getErrorStatus } from '@/lib/errors'
import { OwnershipEditor } from '@/components/property/OwnershipEditor'
import { SavingsConfigSection } from '@/features/savings/SavingsConfigSection'
import { useSavingsSuggestions } from '@/features/savings/hooks'
import { PropertyDetailSection } from '@/components/property/PropertyDetailSection'
import { ScpiDetailSection } from '@/components/scpi/ScpiDetailSection'
import { LifeContractSection } from '@/components/accounts/LifeContractSection'
import { AccountDividendsSection } from '@/components/dividends/AccountDividendsSection'
import { ASSET_GROUP_OF } from '@/features/accounts/asset-groups'
import { usePinToDashboardItem } from '@/components/accounts/usePinToDashboardItem'
import { Button } from '@astryxdesign/core/Button'
import { Card } from '@astryxdesign/core/Card'
import { Icon } from '@astryxdesign/core/Icon'
import { MoreMenu } from '@astryxdesign/core/MoreMenu'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { Text } from '@astryxdesign/core/Text'
import { Tab, TabList } from '@astryxdesign/core/TabList'
import type { DropdownMenuOption } from '@astryxdesign/core/DropdownMenu'
import { CalendarBlank, FileArrowUp, PencilSimple, Plus, Trash } from '@phosphor-icons/react'
import { useMoney } from '@/hooks/use-money'
import { getCachedDateTimeFormat, localeFromLanguage, toDate, toLocalIsoDate } from '@/lib/utils'
import { accountTypeLabelKey, CASH_ACCOUNT_TYPES, HOLDING_ACCOUNT_TYPES, INVESTMENT_ACCOUNT_TYPES } from '@/lib/constants'
import { duplicateTransactionGroups } from '@/lib/transactions'
import type { AccountRequest, HoldingResponse, Transaction } from '@/types/api'
import { AccountsSummaryCard, type SummaryFact } from './AccountsSummaryCard'
import { accountTemplate, drawsBalanceCurve, monthFlows } from './account-template'
import { cardFacts, investmentFacts, loanFacts, monthFlowFacts, nativeBalanceFact, peerLoanFacts, propertyFacts } from './account-facts'

/**
 * One account's page, laid out by what the account is (`accountTemplate`). A current account or
 * a livret leads with its balance and the month's movements, then its transactions month by
 * month; an investment account with its value, its curve and its gain, then its positions and
 * dividends; a card with what it owes and its statement. A property, an SCPI, a loan and a loan to
 * a relative lead with their own section, which already holds their figures and their one curve.
 */

const SAVINGS_PANEL_ID = 'savings-panel'

export function AccountDetailPage() {
  const referenceCurrency = useAppStore(state => state.referenceCurrency)
  const money = useMoney()
  // Today, fixed for the page's life: the period the curve starts from and the month the flows
  // count read the same day.
  const [now] = useState(() => new Date())
  const { id } = useParams<{ id: string }>()
  const navigate = useNavigate()
  const location = useLocation()
  const [searchParams, setSearchParams] = useSearchParams()
  const { t, i18n } = useTranslation()
  const locale = localeFromLanguage(i18n.resolvedLanguage ?? i18n.language)
  const accountId = id && /^\d+$/.test(id) ? Number(id) : Number.NaN
  const hasValidAccountId = Number.isFinite(accountId) && accountId > 0
  const activeSavingsTab = searchParams.get('tab') === 'config' ? 'config' : 'overview'

  const { data: account, isLoading, isError, error, refetch } = useAccount(accountId)
  const showHoldings = account ? HOLDING_ACCOUNT_TYPES.includes(account.type) : false
  const { data: accounts } = useAccounts()
  const updateAccount = useUpdateAccount()
  const updateDebt = useUpdateDebtMetadata()
  const deleteAccount = useDeleteAccount()
  const { data: history } = useAccountHistory(accountId)
  // A crowdfunding account whose platform reports its loans shows them instead of the generic
  // lines. One without any (entered by hand, or a failed read) keeps the holdings table.
  const isCrowdfunding = account?.type === 'CROWDFUNDING'
  const loansQuery = useCrowdfundingLoans(accountId, isCrowdfunding)
  // Demo mode answers `{}` to an endpoint it does not know.
  const loans = Array.isArray(loansQuery.data) ? loansQuery.data : []
  const showLoans = isCrowdfunding && (loansQuery.isLoading || loans.length > 0)
  const showGenericHoldings = showHoldings && !showLoans
  const { data: holdings } = useHoldingsWithLivePrices(accountId, showHoldings)
  const { data: positions } = useAccountPositions(accountId, showGenericHoldings)
  // Lines no running loan stands for still count in the account's value: a subscription still in
  // collection joins the positions, any other line stays under "Other lines", a repaid loan's
  // leftover line (a default whose capital LPB still lists) included.
  const runningLoans = loans.filter(loan => !loan.repaid)
  const unmatched = showLoans && loans.length > 0 && holdings ? holdings.filter(h => !loanForLine(runningLoans, h)) : []
  const collecting = unmatched.filter(isCollectingLine)
    .map(h => ({ ticker: h.ticker, name: h.name ?? h.ticker, valueEur: h.currentValueEur ?? 0 }))
  const otherHoldings = unmatched.filter(h => !isCollectingLine(h))
  const lineTickers = useMemo(
    () => (holdings ? new Set(holdings.map(h => h.ticker.trim().toUpperCase())) : undefined),
    [holdings],
  )
  const { data: transactions } = useAccountTransactions(accountId)
  const addTxMutation = useAddTransaction(accountId)
  const deleteTxMutation = useDeleteTransaction(accountId)
  const updateTxMutation = useUpdateTransaction(accountId)
  const mergeTxMutation = useMergeTransactions(accountId)
  const deleteHoldingMutation = useDeleteHolding(accountId)
  const updateHoldingMutation = useUpdateHolding(accountId)
  const importTRMutation = useImportTRTransactions(accountId)
  const createPeerLoan = useCreatePeerLoanFromTransaction()
  const assignRepayment = useAssignPeerLoanRepayment()
  const openLoans = useOpenPeerLoans()
  // The whole history, as on the Accounts page: the card's period then filters what is loaded.
  const { data: pnlData, isLoading: isPnlLoading } = useHistory(hasValidAccountId ? [accountId] : [], 1200)
  const pinItem = usePinToDashboardItem({ id: accountId, dashboardPinned: account?.dashboardPinned })
  // A property's figures under its value are its line of the real-estate summary: the share and
  // the loans weighed the same way as on the Accounts page. Its section reads the same query.
  const { data: realEstate } = useRealEstateSummary(account?.type === 'REAL_ESTATE')
  const propertyLine = realEstate?.properties.find(p => p.accountId === account?.id)
  // A loan's figures come from its schedule, which counts the member's share: the summary reads
  // them, the section under it the curve and the terms, from the same query.
  const { data: loan, isLoading: isLoanLoading } = useLoanSummary(
    accountId,
    account ? accountTemplate(account.type) === 'loan' : false,
  )
  // A loan to a relative the same way: its summary and its section read one query.
  const peerLoanTemplate = account ? accountTemplate(account.type) === 'peerLoan' : false
  const { data: peerLoan, isLoading: isPeerLoanLoading } = usePeerLoan(accountId, peerLoanTemplate)
  // Closing one belongs to its owner, in the page's menu.
  const closePeerLoan = useClosePeerLoanItem(accountId, peerLoanTemplate && account?.isOwner !== false)
  const { data: savingsSuggestions } = useSavingsSuggestions()
  const { data: categories } = useCategories()
  const logoUrlFor = useMerchantLogoUrl()

  const [showHistory, setShowHistory] = useState(false)
  const [showEditForm, setShowEditForm] = useState(false)
  const [editError, setEditError] = useState<string | null>(null)
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false)
  const [showAddTx, setShowAddTx] = useState(false)
  const [showMerge, setShowMerge] = useState(false)
  // Every opening of the merge dialog gets a generation: an older merge resolving after a close
  // and reopen must not close the newer dialog.
  const mergeDialogGenerationRef = useRef(0)
  const canResolveLbpIssues = account?.canMergeDuplicates === true && account.isOwner !== false
  const {
    data: transactionConflicts,
    isError: conflictsFailed,
    refetch: refetchConflicts,
  } = useTransactionConflicts(accountId, canResolveLbpIssues)
  const conflicts = Array.isArray(transactionConflicts) ? transactionConflicts : []
  const duplicateGroups = useMemo(() => duplicateTransactionGroups(transactions ?? []), [transactions])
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
    setEditError(null)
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
      // Said in the form, which stays open with the edits, so the member can retry.
      setEditError(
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
    setEditError(null)
    setShowDeleteConfirm(false)
    setDeleteAccountError(null)
    setShowMerge(false)
    setSelectedTicker(null)
    setEditingHolding(null)
    setClassifyingHolding(null)
    setDeletingHolding(null)
    setDeleteHoldingError(null)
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
          toast.error(t('accounts.importError', { message: formatApiError(err, t) }))
        },
      })
    }
    if (fileInputRef.current) {
      fileInputRef.current.value = ''
    }
  }

  // As on the Budget's operations: filed at once, with Undo in the notice.
  const { fileById } = useFileOperations(categories)
  const handleCategorize = useCallback((tx: Transaction, categoryId: number) => fileById([tx], String(categoryId)), [fileById])

  // The figure's curve: the account's own line of the history the Accounts page draws. Loading,
  // it is null; once loaded, an account without readings has an empty one.
  const valueHistory = useMemo(
    () => (pnlData ? pnlData.map((p) => ({ date: p.date, total: p.total })) : isPnlLoading ? null : []),
    [pnlData, isPnlLoading],
  )

  if (!account && !isLoading) {
    // A 404 is an account that is gone (deleted, or never this member's): trying again would not
    // bring it back, so it is said as missing, without the retry a failed load gets.
    const failed = isError && getErrorStatus(error) !== 404
    return (
      <div className="space-y-4">
        <PageHeader title={t('accounts.title')} back={{ to: '/accounts' }} />
        <ErrorState
          message={failed ? t('common.error') : t('common.notFound')}
          onRetry={failed ? () => void refetch() : undefined}
        />
      </div>
    )
  }

  const template = account ? accountTemplate(account.type) : null
  const isLoan = template === 'loan'
  const isPeerLoan = template === 'peerLoan'
  const isRealEstate = template === 'property'
  // A house has no ledger worth reading: what moves its value is the estimate, not transactions;
  // nor has a loan, whose schedule says more than its monthly debits, nor a loan to a relative,
  // whose repayments are its own list.
  const hasLedger = !isRealEstate && !isLoan && !isPeerLoan
  const canStartPeerLoan = account ? CASH_ACCOUNT_TYPES.includes(account.type) : false
  // A freshly bank-synced livret is typed CHECKING until configured, so also surface the
  // section when it already has a config or the detector flagged it as a savings candidate.
  const savingsSuggestion = Array.isArray(savingsSuggestions)
    ? savingsSuggestions.find(s => s.accountId === account?.id)
    : undefined
  const isSavings = account
    ? (account.type === 'SAVINGS' || account.type === 'LEP' || !!account.savingsConfig || !!savingsSuggestion)
    : false
  const isScpi = template === 'scpi'
  // Mirrors the backend: trades rebuild positions, so a synced investment account keeps its
  // provider's; cash lines never touch a synced balance, so every other non-loan account takes them.
  const canImportCsv = account
    ? !isLoan && !isPeerLoan && (account.isManual || !INVESTMENT_ACCOUNT_TYPES.includes(account.type))
    : false

  // The backend owns EUR valuation and falls back atomically to the broker snapshot.
  const displayBalance = account?.currentBalanceEur ?? 0
  const today = toLocalIsoDate(now)

  // Gain since the money went in, from the same history. Only an account with holdings has a
  // basis apart from its value: anything else, an SCPI included, is its own basis, and a gain of
  // zero would be a figure that says nothing.
  const pnlLatest = pnlData && pnlData.length > 0 ? pnlData[pnlData.length - 1] : null
  // A loan's cost equals its value, so its gain reads zero: the loans' own gain is in their card.
  const position = showGenericHoldings && pnlLatest && pnlLatest.invested != null && pnlLatest.invested > 0 && pnlLatest.pnl != null
    ? { invested: pnlLatest.invested, gain: pnlLatest.pnl }
    : null

  const summary = (() => {
    if (!account || !template) return null
    const native = nativeBalanceFact(account, referenceCurrency, t, money)
    if (template === 'property') {
      // The estimate leads, under its own name: "balance" called a house's value what a bank
      // account holds. Its curve is the only one on the page.
      const { facts, footnote } = propertyFacts(propertyLine, t, money)
      return { label: t('property.estimatedValue'), value: displayBalance, facts: [...facts, ...native], footnote, showsCurve: true }
    }
    if (template === 'loan') {
      // What is owed reads as a positive amount in plain ink, as the Accounts page's debts do: a
      // loan being repaid is not a loss, and the old page wrote it large and red. Without a
      // schedule (no rate or term recorded), the balance alone, with no facts to go with it.
      const { facts, footnote } = loanFacts(loan?.summary, account.sharePercent, locale, t, money)
      return {
        label: t('accounts.stillOwed'),
        value: loan?.summary.remainingBalance ?? -displayBalance,
        facts: [...facts, ...native],
        footnote,
        // The schedule below is the page's curve: the balance's own would draw the same descent.
        showsCurve: false,
      }
    }
    if (template === 'peerLoan') {
      // A loan without its terms has nothing to sum up yet: its section asks for them.
      if (peerLoan && !peerLoan.configured) return null
      const { facts, footnote } = peerLoanFacts(peerLoan, locale, t, money)
      return {
        label: t('accounts.stillOwed'),
        value: peerLoan?.principalRemaining ?? displayBalance,
        facts: [...facts, ...native],
        footnote,
        // The capital left and the plan are the section's curve, under the summary.
        showsCurve: false,
      }
    }
    if (template === 'card') {
      // What the card owes reads as a positive amount, as the Accounts page's debts do.
      return {
        label: t('accounts.currentDebt'),
        value: -displayBalance,
        facts: [...cardFacts(account, today, locale, t, money), ...native],
        showsCurve: false,
      }
    }
    if (template === 'investment' || template === 'scpi') {
      return {
        label: t('portfolio.value'),
        value: displayBalance,
        facts: [...investmentFacts(account, position, t, money), ...native],
        showsCurve: true,
      }
    }
    const showsCurve = drawsBalanceCurve(account.type)
    // Without a curve, the month's movements say how the balance got here. Counted only once the
    // ledger is loaded and holds something: zero before then, or on an account whose bank sends
    // no transactions, would be a claim.
    const flows: SummaryFact[] = !showsCurve && transactions && transactions.length > 0
      ? monthFlowFacts(
          monthFlows(transactions, today),
          getCachedDateTimeFormat(locale, 'month-name', { month: 'long' }).format(toDate(today)),
          account.currency,
          t,
          money,
        )
      : []
    return { label: t('accounts.balance'), value: displayBalance, facts: [...flows, ...native], showsCurve }
  })()

  // An account's own ledger: the property's, the loans' are left out (see `hasLedger`).
  // Keyed on the account: this route reuses the page across :id, and the months shown and the
  // search must not carry from one account to the next.
  const transactionsCard = (inTab: boolean) => account && hasLedger && transactions && (
    <>
      <input
        type="file"
        accept=".csv"
        className="hidden"
        ref={fileInputRef}
        onChange={handleFileChange}
      />
      <TransactionsList
        key={`transactions-${account.id}`}
        singleAccount
        hidesTitle={inTab}
        actions={<>
          {duplicateGroups.length > 0 && account.canMergeDuplicates === true && account.isOwner !== false && (
            <Button
              label={t('transactions.merge.action')}
              variant="secondary"
              onClick={() => {
                mergeDialogGenerationRef.current += 1
                setShowMerge(true)
              }}
            />
          )}
          {account.provider === 'Trade Republic' && account.type === 'CHECKING' && (
            <Button
              label={t('accounts.importCsvTR')}
              variant="secondary"
              icon={<Icon icon={FileArrowUp} />}
              onClick={() => fileInputRef.current?.click()}
              isLoading={importTRMutation.isPending}
            />
          )}
          {canImportCsv && (
            <Button
              label={t('import.importCsv')}
              variant="secondary"
              icon={<Icon icon={FileArrowUp} />}
              onClick={() => setShowImport(true)}
            />
          )}
          <Button
            label={t('common.add')}
            variant="secondary"
            icon={<Icon icon={Plus} />}
            onClick={() => setShowAddTx(true)}
          />
        </>}
        transactions={transactions}
        logoUrlFor={logoUrlFor}
        accountProvider={account.provider}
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
  )

  const isOwner = account?.isOwner !== false
  // The page's actions: Edit beside the title for owners, the rest in one menu. Pinning is the
  // viewer's own display choice, so a co-owner has it too; statements and deletion are the owner's.
  const menuItems: DropdownMenuOption[] = account
    ? [
        pinItem,
        ...(isOwner && !isPeerLoan
          ? [{ label: t('accounts.snapshots'), icon: <Icon icon={CalendarBlank} />, onClick: () => setShowHistory(true) }]
          : []),
        ...(isOwner
          ? [
              { type: 'divider' as const },
              ...(closePeerLoan.item ? [closePeerLoan.item] : []),
              {
                label: t('common.delete'),
                icon: <Icon icon={Trash} />,
                variant: 'destructive' as const,
                onClick: () => {
                  setDeleteAccountError(null)
                  setShowDeleteConfirm(true)
                },
              },
            ]
          : []),
      ]
    : []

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
        actions={account && (
          <>
            {isOwner && (
              <Button
                label={t('common.edit')}
                variant="secondary"
                icon={<Icon icon={PencilSimple} />}
                onClick={() => setShowEditForm(true)}
              />
            )}
            <MoreMenu label={t('accounts.moreActions')} variant="secondary" items={menuItems} alignment="end" presentation="adaptive" />
          </>
        )}
      />

      {/* A loan waits for its schedule: its balance alone is the whole loan's, and would jump to
          the member's share once the schedule answers. A loan to a relative waits for its terms,
          which say whether there is anything to sum up. */}
      {(isLoading && !account) || (isLoan && isLoanLoading) || (isPeerLoan && isPeerLoanLoading) ? (
        <Card padding={5}>
          <div className="flex flex-col gap-3">
            <Skeleton width={96} height={16} />
            <Skeleton width={224} height={40} />
            {/* A loan's summary has no curve of its own: its placeholder would jump away. */}
            {!isLoan && !isPeerLoan && <Skeleton height={220} />}
          </div>
        </Card>
      ) : summary ? (
        <AccountsSummaryCard
          // Another account starts on its own figures, not on the period picked for the last one.
          key={`summary-${account!.id}`}
          label={summary.label}
          value={summary.value}
          history={valueHistory}
          facts={summary.facts}
          footnote={'footnote' in summary ? summary.footnote : undefined}
          showsCurve={summary.showsCurve}
          now={now}
          // Its value moves with the money lent, not with a gain: what its loans earned instead, and
          // nothing while they load or when they cannot be read, decided on the type.
          renderChange={isCrowdfunding
            ? (loans.length > 0 ? (period) => <LoanInterestChange accountId={accountId} period={period} now={now} /> : () => null)
            : undefined}
          // A loan account's value barely moves (a loan is worth the capital it still owes): beside
          // its curve, what its loans paid back each month, over the same period.
          secondView={showLoans && loans.length > 0 ? {
            label: t('crowdfunding.history.repayments'),
            curveLabel: t('portfolio.value'),
            render: (period) => <LoanRepaymentsView accountId={accountId} period={period} now={now} />,
          } : undefined}
        />
      ) : null}

      {account && canResolveLbpIssues && conflictsFailed && transactionConflicts === undefined && (
        <Card padding={5}>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <Text type="supporting" color="secondary">{t('transactions.conflicts.loadError')}</Text>
            <Button
              label={t('common.retry')}
              variant="secondary"
              size="sm"
              onClick={() => void refetchConflicts()}
            />
          </div>
        </Card>
      )}

      {account && canResolveLbpIssues && conflicts.length > 0 && (
        <TransactionImportConflictsCard
          key={`conflicts-${account.id}`}
          accountId={account.id}
          conflicts={conflicts}
          transactions={transactions ?? []}
          accountProvider={account.provider}
        />
      )}

      {/* Loan detail */}
      {isLoan && account && <LoanDetailSection account={account} now={now} />}
      {/* A mortgage split is independent from the property's and from the debt details:
          the editor lives outside the summary's loading and error branches so the split
          stays editable with or without debt details, for owners and co-owners
          (issues #354, #550). */}
      {isLoan && account && (
        <OwnershipEditor accountId={account.id} canEdit={account.isOwner !== false} />
      )}

      {/* A loan to a relative: its curve against the plan, its terms and its repayments. */}
      {isPeerLoan && account && <PeerLoanDetailSection key={`peer-loan-${account.id}`} accountId={account.id} now={now} />}
      {closePeerLoan.dialog}

      {/* Property detail: description, valuation, financing and ownership split */}
      {isRealEstate && account && <PropertyDetailSection key={`property-${account.id}`} account={account} />}

      {isScpi && account && <ScpiDetailSection key={`scpi-${account.id}`} account={account} />}

      {/* Contract figures the insurer reports (a synced assurance-vie). */}
      {account?.type === 'ASSURANCE_VIE' && account.contract && <LifeContractSection account={account} />}

      {/* Holdings — grouped by product when the connector reports one (crypto exchanges),
          otherwise the flat table. They follow the value and its curve: what the account holds
          is the next question, before what it pays.

          Both are keyed on the account id so their column sort resets when the reader moves to
          another account. This route keeps the same component across a change of :id, so without
          the key a sort chosen on one portfolio would silently carry over to the next. The prefix
          keeps it distinct from the realized P&L section's key: both are siblings here. */}
      {showLoans && (loans.length > 0 ? (
        <CrowdfundingLoansSection key={`loans-${accountId}`} accountId={accountId} loans={loans} collecting={collecting} lineTickers={lineTickers} />
      ) : (
        <Card padding={5}>
          <Skeleton height={128} />
        </Card>
      ))}

      {showLoans && otherHoldings.length > 0 && (
        <HoldingsTable
          key={`other-holdings-${accountId}`}
          title={t('crowdfunding.otherLines')}
          holdings={otherHoldings}
          // A crowdfunding account's lines: their buy-in and price are the member's own amounts.
          privatePrices
          onSelect={(h) => setSelectedTicker(h.ticker)}
          onEdit={canManageHoldings ? setEditingHolding : undefined}
          onClassify={canManageHoldings ? setClassifyingHolding : undefined}
          onDelete={canManageHoldings ? (h) => {
            setDeleteHoldingError(null)
            setDeletingHolding(h)
          } : undefined}
        />
      )}

      {showGenericHoldings && (
        holdings ? (
          positions && positions.length > 0 ? (
            <PositionsByProduct key={`holdings-${accountId}`} positions={positions} />
          ) : (
            <HoldingsTable
              key={`holdings-${accountId}`}
              holdings={holdings}
              countsInCoins={account != null && ASSET_GROUP_OF[account.type] === 'CRYPTO'}
              privatePrices={account?.type === 'CROWDFUNDING'}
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
          <Card padding={5}>
            <Skeleton height={128} />
          </Card>
        )
      )}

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

      {/* Realized P&L on closed positions (investment accounts only) */}
      {showGenericHoldings && <RealizedPnlSection key={`realized-${accountId}`} accountId={accountId} enabled={showGenericHoldings} />}

      {/* A livret's rate and interest are set once: they wait in a tab of their own, beside the
          ledger, instead of a form in the middle of the page. */}
      {isSavings && account ? (
        <div className="flex flex-col gap-4">
          {/* As on the Accounts page: the first label lines up with the title, its hover paint in
              the gutter, which the page's plain div gives here. */}
          <TabList
            value={activeSavingsTab}
            onChange={(next) => setSearchParams(next === 'config' ? { tab: 'config' } : {}, { replace: true })}
            role="tablist"
            edge="outsetStart"
            hasDivider
            className="[--container-padding-inline-start:1rem]"
          >
            <Tab value="overview" label={t('accounts.transactions')} panelId={SAVINGS_PANEL_ID} />
            <Tab value="config" label={t('savings.rateTab')} panelId={SAVINGS_PANEL_ID} />
          </TabList>
          <div id={SAVINGS_PANEL_ID} role="tabpanel" aria-label={t(activeSavingsTab === 'config' ? 'savings.rateTab' : 'accounts.transactions')}>
            {activeSavingsTab === 'config' ? (
              <SavingsConfigSection
                key={`savings-${account.id}`}
                accountId={account.id}
                initialConfig={account.savingsConfig}
                suggestedProduct={savingsSuggestion?.suggestedProduct}
                suggestedRate={savingsSuggestion?.defaultAnnualRate}
              />
            ) : (
              transactionsCard(true)
            )}
          </div>
        </div>
      ) : (
        transactionsCard(false)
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

      {/* Merge duplicate synced rows (La Banque Postale relabels leave an old and a new row) */}
      {account && (
        <MergeTransactionsDialog
          open={showMerge}
          onOpenChange={setShowMerge}
          transactions={transactions ?? []}
          accountProvider={account.provider}
          onMerge={async (data) => {
            const generation = mergeDialogGenerationRef.current
            const requestAccountId = account.id
            await mergeTxMutation.mutateAsync(data)
            if (mergeDialogGenerationRef.current !== generation
              || !Object.is(activeAccountIdRef.current, requestAccountId)) return
            toast.success(t('transactions.merge.success'))
            setShowMerge(false)
          }}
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
        // A refusal rejects into the dialog, which says it and stays open.
        onSubmit={async (data) => {
          const created = await createPeerLoan.mutateAsync(data)
          toast.success(t('peerLoan.fromTransaction.created'))
          setPeerLoanTx(null)
          navigate(`/accounts/${created.accountId}`, { state: buildBackState(location) })
        }}
      />

      <AssignRepaymentDialog
        open={!!repaymentTx}
        onOpenChange={(open) => { if (!open) setRepaymentTx(null) }}
        transaction={repaymentTx}
        loans={openLoans.data ?? []}
        loading={assignRepayment.isPending}
        onSubmit={async (loanAccountId, data) => {
          await assignRepayment.mutateAsync({ accountId: loanAccountId, data })
          toast.success(t('peerLoan.assignRepayment.created'))
          setRepaymentTx(null)
          navigate(`/accounts/${loanAccountId}`, { state: buildBackState(location) })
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
        onOpenChange={(next) => {
          setShowEditForm(next)
          setEditError(null)
        }}
        onSubmit={handleEditSubmit}
        error={editError}
        defaultValues={editDefaultValues}
        fixedProvider={account?.providerLocked ? account.provider ?? undefined : undefined}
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
        title={t('accounts.deleteTitle', { name: account?.name ?? '' })}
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
