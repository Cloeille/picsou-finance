import { useTranslation } from 'react-i18next'
import { Button } from '@astryxdesign/core/Button'
import { InfoTip } from '@astryxdesign/core/InfoTip'
import { Text } from '@astryxdesign/core/Text'
import { useMoney } from '@/hooks/use-money'
import { FRENCH_HOUSEHOLD_SAVINGS_RATE } from '@/lib/constants'
import { formatPercent } from '@/lib/utils'
import { monthlyContributions } from './plan-math'
import type { GoalProgress } from '@/types/api'

interface SavingsRateSummaryProps {
  /** The member's recurring plans; the line decides for itself which are running. */
  plans: GoalProgress[]
  /**
   * Net monthly income from the settings profile — what actually lands in the account. Null
   * until both figures behind it are stated, which is when the line asks instead of computing.
   */
  monthlyNetIncome: number | null
  /** ISO date, passed in rather than read here so the component stays pure. */
  today: string
  onOpenSettings: () => void
}

/**
 * What the running plans put aside every month, and what share of the member's income that is,
 * against the national average.
 *
 * The denominator is **net** income, because that is what INSEE's rate uses too: "revenu
 * disponible brut" is gross of capital consumption, not of tax — it is measured after
 * compulsory levies. Dividing by a gross salary would understate the rate by roughly a quarter
 * and put the two sides of the comparison on different bases.
 *
 * They are still not the same quantity — disposable income is not salary, and standing orders
 * are not all of saving — so the tip quotes the definition rather than presenting the
 * comparison as arithmetic. It answers "more or less than people around me", which is the
 * question being asked.
 *
 * One sentence under the section title rather than a card: a card in a list of plans read as one
 * more plan, and this is a total over them, not an item of the list.
 */
export function SavingsRateSummary({
  plans,
  monthlyNetIncome,
  today,
  onOpenSettings,
}: SavingsRateSummaryProps) {
  const { t } = useTranslation()
  const money = useMoney()

  const contributions = monthlyContributions(plans, today)
  if (contributions <= 0) return null
  const amount = money.amount(contributions, undefined, { maximumFractionDigits: 0 })

  // No income stated: say what is put aside and offer to fill in what is missing, rather than
  // inventing a denominator. Same principle as the allocation targets form, which never guesses
  // an expense on the member's behalf.
  if (monthlyNetIncome == null || monthlyNetIncome <= 0) {
    return (
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Text color="secondary">{t('goals.savingsRate.sentenceNoIncome', { amount })}</Text>
        <Button
          label={t('goals.savingsRate.setIncome')}
          variant="ghost"
          size="sm"
          tooltip={t('goals.savingsRate.needsIncome')}
          onClick={onOpenSettings}
          className="-ms-3"
        />
      </div>
    )
  }

  // A ratio, so it stays legible in privacy mode, where the amount beside it does not.
  const rate = formatPercent((contributions / monthlyNetIncome) * 100)
  return (
    // The tip sits in the sentence after a no-break space, so a narrow screen wraps it with the
    // last word instead of leaving the icon alone on a line.
    <Text color="secondary">
      {t('goals.savingsRate.sentence', { amount, rate })}
      {'\u00a0'}
      <span className="inline-flex align-middle">
        <InfoTip
          label={t('goals.savingsRate.benchmarkLabel')}
          content={t('goals.savingsRate.benchmark', { rate: formatPercent(FRENCH_HOUSEHOLD_SAVINGS_RATE) })}
        />
      </span>
    </Text>
  )
}
