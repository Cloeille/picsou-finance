import { useTranslation } from 'react-i18next'
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card'
import { Progress } from '@/components/ui/progress'
import { CurrencyDisplay } from '@/components/shared/CurrencyDisplay'
import { formatLocalDate, formatPercent, toLocalIsoDate } from '@/lib/utils'
import type { DashboardLiability } from '@/types/api'

interface Props {
  liabilities: DashboardLiability[]
  totalMonthlyPayment?: number | null
}

/**
 * Renders the dashboard's liabilities as their own reading, separate from assets and
 * portfolio performance (issue #18). Each row shows the outstanding amount in red, then
 * a loan's repayment progress and monthly payment, or a credit card's next statement.
 */
export function LiabilitiesCard({ liabilities, totalMonthlyPayment }: Props) {
  const { t } = useTranslation()
  const totalDebt = liabilities.reduce((sum, l) => sum + l.balanceEur, 0)

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t('dashboard.liabilities')}</CardTitle>
        <CardDescription className="flex flex-wrap gap-x-4 gap-y-1">
          <span>
            {t('common.labelColon', { label: t('dashboard.totalLiabilities') })}{' '}
            <span className="font-medium text-destructive">
              <CurrencyDisplay value={totalDebt} />
            </span>
          </span>
          {totalMonthlyPayment != null && (
            <span>
              {t('common.labelColon', { label: t('dashboard.monthlyPayment') })}{' '}
              <span className="font-medium text-foreground">
                <CurrencyDisplay value={totalMonthlyPayment} />{t('dashboard.perMonthSuffix')}
              </span>
            </span>
          )}
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {liabilities.map((liability) => (
          <div
            key={liability.accountId}
            className="flex flex-col gap-1.5 rounded-xl bg-muted/40 px-4 py-3"
          >
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2 min-w-0">
                <span
                  className="size-2 shrink-0 rounded-full"
                  style={{ background: liability.color }}
                />
                <span className="truncate text-sm font-medium">{liability.name}</span>
              </div>
              <span className="shrink-0 text-sm font-semibold text-destructive">
                <CurrencyDisplay value={liability.balanceEur} />
              </span>
            </div>

            {liability.accountType === 'CREDIT_CARD'
              ? <CardStatement liability={liability} />
              : <LoanProgress liability={liability} />}
          </div>
        ))}
      </CardContent>
    </Card>
  )
}

function LoanProgress({ liability }: { liability: DashboardLiability }) {
  const { t } = useTranslation()
  const { percentPaid, monthlyPayment } = liability

  if (percentPaid == null) {
    return (
      <div className="flex items-center gap-1.5">
        <span
          aria-label="Parameters not configured"
          className="flex size-3.5 shrink-0 items-center justify-center rounded-full border border-muted-foreground/60 text-[9px] text-muted-foreground"
        >
          i
        </span>
        <span className="text-xs italic text-muted-foreground">
          {t('dashboard.loanParamsUnconfigured')}
        </span>
      </div>
    )
  }

  return (
    <div className="flex items-center gap-2">
      <Progress
        value={percentPaid}
        className="flex-1 [&_[data-slot=progress-indicator]]:bg-primary/60 dark:[&_[data-slot=progress-indicator]]:bg-primary/75"
      />
      <span className="shrink-0 text-xs text-muted-foreground">
        {formatPercent(percentPaid, { fractionDigits: 0 })}
        {monthlyPayment != null && (
          <> · <CurrencyDisplay value={monthlyPayment} className="text-foreground" />{t('dashboard.perMonthSuffix')}</>
        )}
      </span>
    </div>
  )
}

/** A card has no amortisation: what matters is the next statement, when the provider knows it. */
function CardStatement({ liability }: { liability: DashboardLiability }) {
  const { t } = useTranslation()
  const { paymentDueAmountEur, paymentDueDate, cardNature } = liability

  if (paymentDueAmountEur == null && !paymentDueDate) return null
  // A due date already behind us is the last statement, already debited: say so, not "due".
  // Debited on its date: from that day on it is the last statement (as the sync counts it).
  const settled = cardNature === 'DEFERRED_DEBIT'
    && paymentDueDate != null && paymentDueDate <= toLocalIsoDate()

  return (
    <p className="text-xs text-muted-foreground">
      {paymentDueAmountEur != null && (
        <>
          {t(settled ? 'dashboard.lastStatement' : 'dashboard.amountDue')}{' '}
          <span className="font-medium text-foreground">
            <CurrencyDisplay value={paymentDueAmountEur} />
          </span>
        </>
      )}
      {paymentDueAmountEur != null && paymentDueDate && ' · '}
      {paymentDueDate && t(settled ? 'dashboard.debitedOn' : 'dashboard.dueOn', { date: formatLocalDate(paymentDueDate) })}
    </p>
  )
}
