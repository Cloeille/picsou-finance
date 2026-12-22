import { Text } from '@astryxdesign/core/Text'
import { useTranslation } from 'react-i18next'
import { PeriodChange } from '@/components/shared/PeriodChange'
import { useLoanRepayments } from '@/features/accounts/hooks'
import type { Period } from '@/lib/periods'
import { localeFromLanguage, toDate } from '@/lib/utils'
import { repaymentSeries } from './repayment-series'

/**
 * What a crowdfunding account's loans earned over the summary card's period: the interest they
 * paid (bonus and penalty included), gross, over the months the period touches, as the bars beside
 * it count them: whole months, so it says the first one ("since December 2025"), never "over the
 * period". It replaces the card's change since the period's first reading, which counted the money
 * lent as a gain. Nothing while the repayments load or cannot be read, nor without a month to count.
 */
export function LoanInterestChange({ accountId, period, now }: { accountId: number; period: Period; now: Date }) {
  const { t, i18n } = useTranslation()
  const repayments = useLoanRepayments(accountId)
  if (!Array.isArray(repayments.data)) return null
  const bars = repaymentSeries(repayments.data, period, now)
  if (bars.length === 0) return null
  const month = toDate(`${bars[0].month}-01`)
    .toLocaleDateString(localeFromLanguage(i18n.resolvedLanguage ?? i18n.language), { month: 'long', year: 'numeric' })
  const label = t('crowdfunding.history.interestSince', { month })
  // An interest amount the platform left out makes the sum unknown: never a partial sum shown whole.
  if (bars.some(bar => bar.gainPartial)) return <Text color="secondary">{'\u2014'} {label}</Text>
  // To the cent before its sign: a float residue of 0 is never a loss.
  const interest = Math.round(bars.reduce((sum, bar) => sum + bar.gain, 0) * 100) / 100 || 0
  return <PeriodChange delta={interest} share={null} period={label} />
}
