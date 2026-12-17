import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate, useSearchParams } from 'react-router'
import { SegmentedControl, SegmentedControlItem } from '@astryxdesign/core/SegmentedControl'
import { Receipt } from '@phosphor-icons/react'
import { toast } from 'sonner'
import { EmptyState } from '@/components/shared/EmptyState'
import { TransactionsList } from '@/components/shared/TransactionsList'
import { CreatePeerLoanDialog } from '@/components/peer-loan/CreatePeerLoanDialog'
import { AssignRepaymentDialog } from '@/components/peer-loan/AssignRepaymentDialog'
import {
  useAssignPeerLoanRepayment,
  useCreatePeerLoanFromTransaction,
  useOpenPeerLoans,
} from '@/features/peer-loans/hooks'
import { extractErrorMessage } from '@/lib/errors'
import { useCategories, useCategorize, useMerchantLogoUrl, useTransactions } from '@/features/budget/hooks'
import { useAccounts } from '@/features/accounts/hooks'
import { Card, CardContent } from '@/components/ui/card'
import { Skeleton } from '@/components/ui/skeleton'
import { ErrorState } from '@/components/shared/ErrorState'
import { DateInput } from '@/components/shared/DateInput'
import { NativeSelect } from '@/components/shared/NativeSelect'
import { CASH_ACCOUNT_TYPES } from '@/lib/constants'
import type { Transaction } from '@/types/api'
import { CategorizeTab } from './CategorizeTab'

type Shown = 'all' | 'toReview'

function startOfMonth(d: Date) {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-01`
}

function endOfMonth(d: Date) {
  const last = new Date(d.getFullYear(), d.getMonth() + 1, 0)
  return `${last.getFullYear()}-${String(last.getMonth() + 1).padStart(2, '0')}-${String(last.getDate()).padStart(2, '0')}`
}

/**
 * `/budget/transactions` — the operations, and the ones still to classify as a filter of the
 * same tab (`?show=toReview`) rather than a tab of their own: they are operations too, and the
 * count on the tab already says when some wait.
 */
export function BudgetTransactionsPage() {
  const { t } = useTranslation()
  const [searchParams, setSearchParams] = useSearchParams()
  const shown: Shown = searchParams.get('show') === 'toReview' ? 'toReview' : 'all'

  return (
    <div className="flex flex-col gap-4">
      <SegmentedControl
        label={t('budget.transactions.shown')}
        value={shown}
        onChange={(next) => setSearchParams(next === 'toReview' ? { show: 'toReview' } : {}, { replace: true })}
        size="sm"
        className="self-start"
      >
        <SegmentedControlItem value="all" label={t('budget.transactions.all')} />
        {/* No count here: the tab above already carries it. */}
        <SegmentedControlItem value="toReview" label={t('budget.transactions.toReview')} />
      </SegmentedControl>
      {shown === 'toReview' ? <CategorizeTab /> : <AllTransactions />}
    </div>
  )
}

function AllTransactions() {
  const { t } = useTranslation()
  const navigate = useNavigate()

  const [from, setFrom] = useState(() => startOfMonth(new Date()))
  const [to, setTo] = useState(() => endOfMonth(new Date()))
  const [accountId, setAccountId] = useState<number | undefined>()
  const [categoryId, setCategoryId] = useState<number | undefined>()
  const [peerLoanTx, setPeerLoanTx] = useState<Transaction | null>(null)
  const [repaymentTx, setRepaymentTx] = useState<Transaction | null>(null)

  const { data: accounts } = useAccounts()
  const { data: categories } = useCategories()
  const { data: transactions, isLoading, isError, refetch } = useTransactions({ from, to, accountId, categoryId })
  const categorizeMutation = useCategorize()
  const createPeerLoan = useCreatePeerLoanFromTransaction()
  const assignRepayment = useAssignPeerLoanRepayment()
  const openLoans = useOpenPeerLoans()
  const logoUrlFor = useMerchantLogoUrl()

  function handleCategorize(txId: number, catId: number) {
    categorizeMutation.mutate({ id: txId, data: { categoryId: catId, createRule: false } })
  }

  return (
    <div className="space-y-4">
      {/* Filters */}
      <div className="flex flex-wrap items-center gap-2">
        <div className="flex items-center gap-1.5">
          <label htmlFor="tx-filter-from" className="text-xs text-muted-foreground shrink-0">{t('transactions.filterFrom')}</label>
          <DateInput id="tx-filter-from" value={from} onChange={setFrom} className="w-36" />
        </div>
        <div className="flex items-center gap-1.5">
          <label htmlFor="tx-filter-to" className="text-xs text-muted-foreground shrink-0">{t('transactions.filterTo')}</label>
          <DateInput id="tx-filter-to" value={to} onChange={setTo} className="w-36" />
        </div>
        <NativeSelect
          aria-label={t('transactions.account')}
          value={accountId ?? ''}
          onChange={(e) => setAccountId(e.target.value ? Number(e.target.value) : undefined)}
          className="w-auto"
        >
          <option value="">{t('transactions.allAccounts')}</option>
          {(accounts ?? []).map(a => (
            <option key={a.id} value={a.id}>{a.name}</option>
          ))}
        </NativeSelect>
        <NativeSelect
          aria-label={t('common.category')}
          value={categoryId ?? ''}
          onChange={(e) => setCategoryId(e.target.value ? Number(e.target.value) : undefined)}
          className="w-auto"
        >
          <option value="">{t('transactions.allCategories')}</option>
          {(categories ?? []).filter(c => !c.archived).map(c => (
            <option key={c.id} value={c.id}>{c.name}</option>
          ))}
        </NativeSelect>
      </div>

      {isError && <ErrorState message={t('transactions.error')} onRetry={() => refetch()} />}

      {isLoading && !isError && (
        <Skeleton className="h-64 w-full rounded-xl" />
      )}

      {!isLoading && !isError && transactions && transactions.length === 0 && (
        <Card>
          <CardContent>
            <EmptyState
              className="py-8"
              icon={<Receipt className="size-10" />}
              title={t('transactions.empty')}
            />
          </CardContent>
        </Card>
      )}

      {!isLoading && !isError && transactions && transactions.length > 0 && (
        <TransactionsList
          // The tab above already reads "Operations".
          hidesTitle
          transactions={transactions}
          logoUrlFor={logoUrlFor}
          categories={categories}
          onCategorize={handleCategorize}
          onCreatePeerLoan={setPeerLoanTx}
          canCreatePeerLoan={(tx) => tx.amount < 0
            && !!accounts?.find(a => a.id === tx.accountId && CASH_ACCOUNT_TYPES.includes(a.type))}
          onAssignRepayment={setRepaymentTx}
          canAssignRepayment={(tx) => tx.amount > 0
            && !!accounts?.find(a => a.id === tx.accountId && CASH_ACCOUNT_TYPES.includes(a.type))}
        />
      )}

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
            navigate(`/accounts/${created.accountId}`)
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
            navigate(`/accounts/${loanAccountId}`)
          } catch (err) {
            toast.error(extractErrorMessage(err, t('common.error')))
            throw err
          }
        }}
      />
    </div>
  )
}
