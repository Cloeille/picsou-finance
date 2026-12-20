import { useTranslation } from 'react-i18next'
import { Card } from '@astryxdesign/core/Card'
import { List, ListItem } from '@astryxdesign/core/List'
import { ProgressBar } from '@astryxdesign/core/ProgressBar'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { formatPercent } from '@/lib/utils'
import type { DashboardLiability } from '@/types/api'
import { CardTitleRow } from '@/components/shared/CardTitleRow'

/**
 * The member's debts, each with where it stands: a loan's repayment progress and monthly
 * payment. A credit card shows its balance alone: its next statement is a task on the same page
 * ("To do"), and the one already debited belongs to the card's own page. The totals sit in the
 * wealth card's balance sheet (owned, owed, repaid each month), so this card does not repeat
 * them. Amounts are in neutral ink: a mortgage being repaid is not an alarm.
 */
export function LiabilitiesCard({ liabilities }: { liabilities: readonly DashboardLiability[] }) {
  const { t } = useTranslation()
  const money = useMoney()

  return (
    <Card padding={5} height="100%">
      <CardTitleRow title={t('dashboard.liabilities')} />
      <List density="compact" edge="outset" hasDividers className="picsou-list-ends-card">
        {liabilities.map(liability => (
          <ListItem
            key={liability.accountId}
            href={`/accounts/${liability.accountId}`}
            // The amount sits in the label row rather than in the item's end column: an end
            // column takes each row's own width, so the bars below would end at a different
            // place on every row.
            label={
              <span className="flex items-baseline justify-between gap-3">
                <span className="min-w-0">{liability.name}</span>
                <span className="shrink-0">
                  <Text weight="medium" hasTabularNumbers>
                    {money.amount(liability.balanceEur, undefined, { maximumFractionDigits: 0 })}
                  </Text>
                </span>
              </span>
            }
            description={liability.accountType === 'CREDIT_CARD' ? undefined : <LoanProgress liability={liability} />}
          />
        ))}
      </List>
    </Card>
  )
}

function LoanProgress({ liability }: { liability: DashboardLiability }) {
  const { t } = useTranslation()
  const money = useMoney()
  const { percentPaid, monthlyPayment } = liability

  // The wire format drops null fields, so both may be undefined: `== null` covers either.
  if (percentPaid == null) {
    return <span>{t('dashboard.loanParamsUnconfigured')}</span>
  }
  const repaid = formatPercent(percentPaid, { fractionDigits: 0 })
  return (
    <span className="mt-1.5 flex flex-col gap-1.5">
      <ProgressBar
        label={t('dashboard.debts.repaidLabel', { name: liability.name })}
        value={Math.min(100, Math.max(0, percentPaid))}
        isLabelHidden
      />
      {/* Two facts, one at each end of the line under the bar: joined, they read as one run of
          figures. */}
      <span className="flex items-baseline justify-between gap-3">
        <span>{t('dashboard.debts.repaid', { share: repaid })}</span>
        {monthlyPayment != null && (
          <span className="shrink-0">
            {t('dashboard.debts.monthly', { amount: money.amount(monthlyPayment, undefined, { maximumFractionDigits: 0 }) })}
          </span>
        )}
      </span>
    </span>
  )
}

