import type { TFunction } from 'i18next'
import type { MoneyFormatter } from '@/lib/money'
import { formatNumber, getCachedDateTimeFormat, toDate } from '@/lib/utils'
import { euroFundLabelKey, hasSyncedEuroFund } from '@/features/accounts/euro-fund'
import type { Account } from '@/types/api'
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
 * @param monthName the month as it reads inside a sentence ("décembre")
 * @param currency the account's own currency, which its transactions are in
 */
export function monthFlowFacts(
  flows: MonthFlows,
  monthName: string,
  currency: string,
  t: TFunction,
  money: MoneyFormatter,
): SummaryFact[] {
  // A transaction's amount is in the account's own currency, not the converted balance's.
  return [
    { id: 'incoming', label: t('accounts.monthIncoming', { month: monthName }), value: money.amount(flows.incoming, currency) },
    { id: 'outgoing', label: t('accounts.monthOutgoing', { month: monthName }), value: money.amount(flows.outgoing, currency) },
  ]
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
  account: Pick<Account, 'cardNature' | 'paymentDueAmount' | 'paymentDueDate' | 'rewardPoints'>,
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
      value: money.amount(account.paymentDueAmount),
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
