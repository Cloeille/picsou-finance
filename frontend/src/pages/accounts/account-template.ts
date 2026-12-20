import { HOLDING_ACCOUNT_TYPES } from '@/lib/constants'
import type { AccountType, Transaction } from '@/types/api'

/**
 * The page an account gets, by what it is rather than by its exact type: a current account and
 * a livret are read for their balance and their movements, a PEA for its value and its positions,
 * a house for its estimate, a loan for what is left to repay. One page for all of them showed a
 * house a "current balance", monthly statements and an empty transaction ledger.
 */
export type AccountTemplate = 'cash' | 'investment' | 'property' | 'scpi' | 'loan' | 'card' | 'peerLoan'

export function accountTemplate(type: AccountType): AccountTemplate {
  // Every account read through its lines, crowdfunding included: a crowdfunding account holds
  // loans or contracts valued against what was invested, and its money moves in a wallet of its
  // own, not on it.
  if (HOLDING_ACCOUNT_TYPES.includes(type)) return 'investment'
  if (type === 'REAL_ESTATE') return 'property'
  if (type === 'SCPI') return 'scpi'
  if (type === 'LOAN') return 'loan'
  if (type === 'CREDIT_CARD') return 'card'
  if (type === 'PEER_LOAN') return 'peerLoan'
  // Current accounts, livrets and "other": a balance and what moves it.
  return 'cash'
}

/**
 * Whether the account's page draws its balance over time. A current account's balance rises with
 * each pay and falls back through the month, and a card's debt resets on each statement: their
 * curves are a saw that says nothing, so their page leads with the month's movements instead.
 */
export function drawsBalanceCurve(type: AccountType): boolean {
  return type !== 'CHECKING' && type !== 'CREDIT_CARD'
}

export interface MonthFlows {
  /** First day of the month, `yyyy-MM-01`. */
  month: string
  incoming: number
  outgoing: number
}

/**
 * What came in and went out of the account in the calendar month of `today`. Amounts are signed:
 * money leaving the account is negative, and `outgoing` is returned as a positive sum.
 */
export function monthFlows(transactions: readonly Pick<Transaction, 'date' | 'amount'>[], today: string): MonthFlows {
  const prefix = today.slice(0, 7)
  let incoming = 0
  let outgoing = 0
  for (const tx of transactions) {
    if (!tx.date.startsWith(prefix)) continue
    if (tx.amount > 0) incoming += tx.amount
    else outgoing -= tx.amount
  }
  return { month: `${prefix}-01`, incoming, outgoing }
}
