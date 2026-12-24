import type { TFunction } from 'i18next'
import type { MoneyFormatter } from '@/lib/money'
import { formatLocalDate, formatNumber, formatPercent, formatShare, getCachedDateTimeFormat, toDate } from '@/lib/utils'
import { euroFundLabelKey, hasSyncedEuroFund } from '@/features/accounts/euro-fund'
import type { Account, LoanSummary, PeerLoanDetail, RealEstatePropertyLine } from '@/types/api'
import type { SummaryFact } from './AccountsSummaryCard'
import { gainFact } from './summary-facts'
import type { MonthFlows } from './account-template'

/**
 * The balance in the account's own currency, when the page shows it converted: a dollar account
 * reads in euros like the rest, and this says what the bank holds.
 */
export function nativeBalanceFact(
  account: Pick<Account, 'currency' | 'currentBalance' | 'ticker'>,
  referenceCurrency: string,
  t: TFunction,
  money: MoneyFormatter,
): SummaryFact[] {
  if (account.currency === referenceCurrency) return []
  const amount = money.amount(account.currentBalance, account.currency)
  return [{
    id: 'native',
    label: t('accounts.inCurrency', { currency: account.currency }),
    value: account.ticker ? `${amount} (${account.ticker})` : amount,
  }]
}

/**
 * What came in and went out this month, the month named: a balance alone does not say whether
 * the month is going well. Neither is coloured: spending is not a loss.
 *
 * The account's own currency always shows both ways, zero included; another one only the way it
 * moved.
 *
 * @param monthName the month as it reads inside a sentence ("décembre")
 */
export function monthFlowFacts(
  flows: MonthFlows,
  monthName: string,
  t: TFunction,
  money: MoneyFormatter,
): SummaryFact[] {
  // Each sum is in the currency of its transactions, not the converted balance's.
  return flows.totals.flatMap(({ currency, incoming, outgoing }, index) => {
    const own = index === 0
    const facts: SummaryFact[] = [
      { id: own ? 'incoming' : `incoming-${currency}`, label: t('accounts.monthIncoming', { month: monthName }), value: money.amount(incoming, currency) },
      { id: own ? 'outgoing' : `outgoing-${currency}`, label: t('accounts.monthOutgoing', { month: monthName }), value: money.amount(outgoing, currency) },
    ]
    return own ? facts : facts.filter((_, way) => [incoming, outgoing][way] > 0)
  })
}

/**
 * An investment account's figures under its curve: its gain since the money went in, what went
 * in, and the cash or euro fund the value includes.
 */
export function investmentFacts(
  account: Pick<Account, 'type' | 'isManual' | 'isInsurerContract' | 'cashBalance'>,
  position: { invested: number; gain: number } | null,
  t: TFunction,
  money: MoneyFormatter,
): SummaryFact[] {
  const facts: SummaryFact[] = []
  if (position) {
    facts.push(gainFact({ amount: position.gain, percent: (position.gain / position.invested) * 100 }, t, money))
    facts.push({ id: 'invested', label: t('holdings.capitalInvested'), value: money.amount(position.invested) })
  }
  if (account.cashBalance != null) {
    facts.push({
      id: 'cash',
      label: t(hasSyncedEuroFund(account) ? euroFundLabelKey(account) : 'accounts.cashBalance'),
      value: money.amount(account.cashBalance),
    })
  }
  return facts
}

/**
 * A card's statement under what it owes: the amount to pay and when, or, on a deferred-debit
 * card whose debit date has passed, the last statement and the day it left the account.
 */
export function cardFacts(
  account: Pick<Account, 'currency' | 'cardNature' | 'paymentDueAmount' | 'paymentDueDate' | 'rewardPoints'>,
  today: string,
  locale: string,
  t: TFunction,
  money: MoneyFormatter,
): SummaryFact[] {
  // A due date already behind us is the last statement, already debited (deferred-debit cards).
  const settled = account.cardNature === 'DEFERRED_DEBIT' && account.paymentDueDate != null && account.paymentDueDate <= today
  const facts: SummaryFact[] = []
  if (account.paymentDueAmount != null) {
    facts.push({
      id: 'due',
      label: t(settled ? 'accounts.amex.lastStatement' : 'accounts.amex.amountDue'),
      value: money.amount(account.paymentDueAmount, account.currency),
    })
  }
  if (account.paymentDueDate) {
    facts.push({
      id: 'dueDate',
      label: t(settled ? 'accounts.amex.debitedOn' : 'accounts.amex.dueDate'),
      // The month abbreviated: in full, the date took a row of its own on a phone and left the
      // amount due alone on the row above.
      value: getCachedDateTimeFormat(locale, 'fact-date', { day: 'numeric', month: 'short', year: 'numeric' })
        .format(toDate(account.paymentDueDate)),
    })
  }
  if (account.cardNature) {
    facts.push({ id: 'nature', label: t('accounts.cardNature.label'), value: t(`accounts.cardNature.${account.cardNature}`) })
  }
  if (account.rewardPoints != null) {
    facts.push({ id: 'miles', label: t('accounts.amex.miles'), value: money.quantity(formatNumber(account.rewardPoints, locale)) })
  }
  return facts
}

/**
 * Under a property's estimated value: what it gained over its cost, what is still owed on it and
 * what is left once that is repaid, then the rent. They come from the real-estate summary's line,
 * which counts the member's share in euros, as the Accounts page's real-estate total does: so a
 * co-owned property also says what the share is worth, and the footnote says the figures are it.
 * The account's own balance, the figure above, is the whole property's.
 *
 * The line's gross value is not repeated when the property is held in full: it is the figure.
 */
export function propertyFacts(
  line: RealEstatePropertyLine | undefined,
  t: TFunction,
  money: MoneyFormatter,
): { facts: SummaryFact[]; footnote?: string } {
  if (!line) return { facts: [] }
  const facts: SummaryFact[] = []
  const coOwned = line.sharePercent < 100
  if (coOwned) {
    facts.push({ id: 'share', label: t('property.details.yourShare'), value: money.amount(line.grossValue) })
  }
  // No purchase price, no gain: the server's gain would then be the whole value.
  if (line.costBasis > 0) {
    const amount = line.unrealizedGain
    facts.push(gainFact({ amount, percent: (amount / line.costBasis) * 100 }, t, money, 'property.details.gainHelp'))
  }
  if (line.outstandingDebt > 0) {
    facts.push({
      id: 'debt',
      label: t('accounts.stillOwed'),
      value: money.amount(line.outstandingDebt),
      detail:
        line.grossValue > 0
          ? t('property.summary.debtShare', { pct: formatPercent((line.outstandingDebt / line.grossValue) * 100, { fractionDigits: 0 }) })
          : undefined,
    })
    facts.push({
      id: 'equity',
      label: t('property.summary.net'),
      value: money.amount(line.netValue),
      help: { label: t('property.summary.netHelpLabel'), content: t('property.details.netHelp') },
    })
  }
  if (line.rentalIncome != null && line.rentalIncome > 0) {
    facts.push({ id: 'rent', label: t('property.summary.monthlyRent'), value: money.amount(line.rentalIncome) })
  }
  return {
    facts,
    footnote: coOwned ? t('property.details.coOwnedNote', { percent: formatShare(line.sharePercent) }) : undefined,
  }
}

/**
 * Under what a loan still owes: the monthly payment and the interest in it, when it ends and how
 * many payments are left, what it still costs (interest and insurance yet to pay) and the capital
 * already repaid. They come from the loan's schedule, which counts the member's share; a co-owned
 * loan's footnote says so. None is coloured: a debt being repaid is not a loss.
 */
export function loanFacts(
  summary: LoanSummary | undefined,
  sharePercent: number | null | undefined,
  locale: string,
  t: TFunction,
  money: MoneyFormatter,
): { facts: SummaryFact[]; footnote?: string } {
  if (!summary) return { facts: [] }
  const facts: SummaryFact[] = []
  // "dont 450,76 € d'intérêts": the capital part is what is left of the payment.
  const interestDetail = summary.monthlyInterest > 0
    ? summary.monthlyInsurance > 0
      ? t('debt.facts.withInterestAndInsurance', {
        interest: money.amount(summary.monthlyInterest),
        insurance: money.amount(summary.monthlyInsurance),
      })
      : t('debt.facts.withInterest', { interest: money.amount(summary.monthlyInterest) })
    : undefined
  facts.push({ id: 'payment', label: t('debt.monthlyPayment'), value: money.amount(summary.monthlyPayment), detail: interestDetail })
  if (summary.endDate) {
    facts.push({
      id: 'end',
      label: t('debt.facts.end'),
      // "août 2043": the day of the last payment says nothing a month does not.
      value: getCachedDateTimeFormat(locale, 'month-year-long', { month: 'long', year: 'numeric' }).format(toDate(summary.endDate)),
      detail: t('debt.facts.paymentsLeft', { count: summary.remainingInstallments }),
    })
  }
  const remainingCost = Math.max(
    0,
    summary.totalInterestCost + summary.totalInsuranceCost - summary.interestRepaid - summary.insuranceRepaid,
  )
  facts.push({
    id: 'remainingCost',
    label: t('debt.facts.remainingCost'),
    value: money.amount(remainingCost),
    help: { label: t('debt.facts.remainingCostHelpLabel'), content: t('debt.facts.remainingCostHelp') },
  })
  facts.push({
    id: 'repaid',
    label: t('debt.facts.capitalRepaid'),
    value: money.amount(summary.capitalRepaid),
    detail: summary.totalCapitalCost > 0
      ? t('debt.facts.ofBorrowed', { pct: formatPercent((summary.capitalRepaid / summary.totalCapitalCost) * 100, { fractionDigits: 0 }, locale) })
      : undefined,
  })
  const coOwned = sharePercent != null && sharePercent < 100
  return {
    facts,
    footnote: coOwned ? t('debt.facts.coOwnedNote', { percent: formatShare(sharePercent, locale) }) : undefined,
  }
}

/**
 * A loan to a relative under what is still owed: what was lent and when, the capital back, the
 * interest it earned, and when it should be repaid with how the repayments keep to the plan. In
 * plain ink, as a bank loan's: money coming back is neither a gain nor a loss. A closed loan says
 * why it is closed, since reopening one means deleting its write-off, and a loan repaid in full
 * has none.
 */
export function peerLoanFacts(
  loan: PeerLoanDetail | undefined,
  locale: string,
  t: TFunction,
  money: MoneyFormatter,
): { facts: SummaryFact[]; footnote?: string } {
  if (!loan?.configured) return { facts: [] }
  const facts: SummaryFact[] = [
    {
      id: 'lent',
      label: t('peerLoan.summary.lent'),
      value: money.amount(loan.principal),
      detail: loan.lentAt ? t('peerLoan.facts.lentOn', { date: formatLocalDate(loan.lentAt, locale) }) : undefined,
    },
    {
      id: 'repaid',
      label: t('peerLoan.summary.principalRepaid'),
      value: money.amount(loan.principalRepaid),
      detail: t('peerLoan.facts.ofLoan', { pct: formatPercent(loan.repaidPct, { fractionDigits: 0 }, locale) }),
    },
  ]
  const interest = loan.interestReceived + loan.interestAccrued
  if (interest > 0) {
    facts.push({
      id: 'interest',
      label: t('peerLoan.facts.interest'),
      value: money.amount(interest),
      // What has run but not been paid yet; a closed loan has nothing left to receive.
      detail: !loan.closedAt && loan.interestAccrued > 0
        ? t('peerLoan.facts.interestToReceive', { amount: money.amount(loan.interestAccrued) })
        : undefined,
    })
  }
  if (loan.expectedBack && !loan.closedAt) {
    const behind = loan.installmentsBehind
    facts.push({
      id: 'back',
      label: t('peerLoan.fields.expectedBack'),
      value: getCachedDateTimeFormat(locale, 'month-year-long', { month: 'long', year: 'numeric' }).format(toDate(loan.expectedBack)),
      // Only a plan says whether the repayments keep to it.
      detail: behind == null
        ? undefined
        : behind > 0
          ? t('peerLoan.forecast.behind', { count: behind })
          : behind < 0
            ? t('peerLoan.forecast.ahead', { count: -behind })
            : t('peerLoan.forecast.onTrack'),
    })
  }
  if (loan.writtenOff > 0) {
    facts.push({ id: 'writtenOff', label: t('peerLoan.summary.writtenOff'), value: money.amount(loan.writtenOff) })
  }
  const footnote = loan.closedAt
    ? t(loan.writtenOff > 0 ? 'peerLoan.closedHint' : 'peerLoan.facts.repaidInFull')
    : undefined
  return { facts, footnote }
}
