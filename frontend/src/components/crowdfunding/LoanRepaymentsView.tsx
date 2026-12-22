import { useTranslation } from 'react-i18next'
import { Skeleton } from '@astryxdesign/core/Skeleton'
import { EmptyChartState } from '@/components/shared/EmptyChartState'
import { useLoanRepayments } from '@/features/accounts/hooks'
import type { Period } from '@/lib/periods'
import { RepaymentsChart } from './RepaymentsChart'
import { lastPaidMonth, repaymentSeries } from './repayment-series'

interface LoanRepaymentsViewProps {
  accountId: number
  /** The summary card's period. */
  period: Period
  /** Today, the summary card's, so the period's months agree with its curve. */
  now: Date
}

/**
 * What a crowdfunding account's loans paid back each month, over the summary card's period: the
 * card's second view beside its value, which barely moves since a loan is worth the capital it
 * still owes.
 */
export function LoanRepaymentsView({ accountId, period, now }: LoanRepaymentsViewProps) {
  const { t } = useTranslation()
  const repayments = useLoanRepayments(accountId)
  const rows = Array.isArray(repayments.data) ? repayments.data : []
  if (repayments.isLoading) return <Skeleton height={250} />
  // A failed read is not a loan that paid nothing: say it could not be read.
  if (repayments.isError) return <EmptyChartState title={t('crowdfunding.history.error')} />
  return <RepaymentsChart bars={repaymentSeries(rows, period, now)} lastPaidMonth={lastPaidMonth(rows)} />
}
