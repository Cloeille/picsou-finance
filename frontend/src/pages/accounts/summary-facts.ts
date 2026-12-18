import type { TFunction } from 'i18next'
import type { MoneyFormatter } from '@/lib/money'
import { formatPercent } from '@/lib/utils'
import type { PeerLoansOverview, RealEstateSummary } from '@/types/api'
import type { SummaryFact } from './AccountsSummaryCard'

/** A gain carries its sign; a loss already has one. */
const signedAmount = (money: MoneyFormatter, value: number) => `${value > 0 ? '+' : ''}${money.amount(value)}`

/**
 * What the selection is worth above what went into it, since it went in.
 *
 * @param helpKey what the tip says the basis is: sums paid in, or a purchase price with its costs
 */
export function gainFact(
  gain: { amount: number; percent: number | null },
  t: TFunction,
  money: MoneyFormatter,
  helpKey = 'accounts.unrealisedGainHelp',
): SummaryFact {
  return {
    id: 'gain',
    label: t(gain.amount < 0 ? 'accounts.unrealisedLoss' : 'accounts.unrealisedGain'),
    value: signedAmount(money, gain.amount),
    percent: gain.percent != null ? formatPercent(gain.percent, { signed: true }) : undefined,
    sign: gain.amount,
    help: { label: t('accounts.unrealisedGainHelpLabel'), content: t(helpKey) },
  }
}

/**
 * The property position under the Real estate total: what is still owed, what is left once it is
 * repaid, the gain over the purchase price and the rent. Shares in a property company count with
 * the buildings: the total above already does.
 *
 * The gross value is not repeated, nor anything when no loan is left: the equity would then be
 * the total above. A property without a purchase price is left out of the gain, which would
 * otherwise count its whole value: the server's own total does, so the gain is summed per line.
 */
export function realEstateFacts(
  summary: RealEstateSummary,
  t: TFunction,
  money: MoneyFormatter,
): { facts: SummaryFact[]; footnote?: string } {
  const facts: SummaryFact[] = []
  const gross = summary.grossValue + summary.paperGross
  const debt = summary.outstandingDebt + summary.paperDebt
  if (debt > 0) {
    facts.push({
      id: 'debt',
      label: t('accounts.stillOwed'),
      value: money.amount(debt),
      detail:
        gross > 0
          ? t('property.summary.debtShare', { pct: formatPercent((debt / gross) * 100, { fractionDigits: 0 }) })
          : undefined,
    })
    facts.push({
      id: 'equity',
      label: t('property.summary.net'),
      value: money.amount(summary.netValue + summary.paperNet),
      help: { label: t('property.summary.netHelpLabel'), content: t('property.summary.netHelp') },
    })
  }
  const measured = summary.properties.filter((line) => line.costBasis > 0)
  const basis = measured.reduce((sum, line) => sum + line.costBasis, 0)
  if (basis > 0) {
    const amount = measured.reduce((sum, line) => sum + line.unrealizedGain, 0)
    facts.push(gainFact({ amount, percent: (amount / basis) * 100 }, t, money, 'property.summary.gainHelp'))
  }
  if (summary.monthlyRentalIncome > 0) {
    facts.push({
      id: 'rent',
      label: t('property.summary.monthlyRent'),
      value: money.amount(summary.monthlyRentalIncome),
    })
  }
  const incomplete = summary.paper.some((line) => line.valuationStatus === 'PRICE_INCOMPLETE')
  return { facts, footnote: incomplete ? t('scpi.summary.incomplete') : undefined }
}

/**
 * Under the loans to relatives: the interest they have earned and not yet paid, which the capital
 * above leaves out. The count of loans is not given: the list below has one row each.
 */
export function receivableFacts(overview: PeerLoansOverview, t: TFunction, money: MoneyFormatter): SummaryFact[] {
  if (overview.interestAccrued <= 0) return []
  return [
    {
      id: 'interest',
      label: t('peerLoan.overview.interestAccrued'),
      value: money.amount(overview.interestAccrued),
      help: {
        label: t('peerLoan.overview.interestAccruedHelpLabel'),
        content: t('peerLoan.overview.interestAccruedHelp'),
      },
    },
  ]
}
