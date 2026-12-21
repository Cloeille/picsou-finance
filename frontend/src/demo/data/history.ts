import { LIABILITY_ACCOUNT_TYPES } from '@/lib/constants'
import type { Account } from '@/types/api'
import { mockAccounts } from './accounts'
import { daysBeforeToday, isoDate, monthStartFromToday } from './dates'
import { holdingsCostBasis, holdingsValue, mockHoldings } from './holdings'
import { DEMO_CROWDFUNDING_ACCOUNT_ID, DEMO_CROWDFUNDING_WALLET_ID, demoCrowdfundingBalanceAt } from './crowdfunding'
import { demoLoanSchedule } from './loans'
import { demoPeerLoanBalanceAt } from './peer-loans'

/** An account's holdings repriced on each of the last twelve month starts. */
function holdingsHistory(accountId: number): number[] {
  return Array.from({ length: 12 }, (_, i) =>
    holdingsValue([accountId], daysBeforeToday(monthStartFromToday(i - 11))))
}

// Twelve month-start balances per demo account, oldest first, the last on the current month's
// start. A cash account's last value is also its current balance.
export const mockBalanceHistory: Record<number, number[]> = {
  // LEP: slow steady growth
  1: [6100, 6250, 6400, 6500, 6650, 6800, 6950, 7100, 7200, 7400, 7600, 7800],
  // PEA, Compte Titres, Crypto: their holdings, so the charts, P&L and /prices agree
  2: holdingsHistory(2),
  3: holdingsHistory(3),
  // Checking BNP: fluctuates around the salary cycle
  4: [1200, 2800, 1500, 3100, 1800, 2600, 1400, 2900, 1700, 2500, 2100, 2340.2],
  // Checking BoursoBank: smaller balance, fluctuates
  5: [800, 1100, 950, 1300, 1050, 1200, 900, 1350, 1100, 1250, 1400, 1580.9],
  6: holdingsHistory(6),
  // Livret A: slow steady growth
  7: [4200, 4320, 4440, 4560, 4620, 4740, 4800, 4920, 4980, 5040, 5080, 5120],
  // Revolut wallet
  8: [3000, 3050, 3100, 3200, 3150, 3100, 3200, 3300, 3250, 3200, 3240, 3240.5],
  // Pocket "Vacances": a monthly transfer, which the trip goal reads as its contributions
  9: [0, 0, 0, 90, 175, 270, 350, 440, 520, 610, 690, 774],
  // Pocket "Impôts": inflows only
  10: [0, 0, 0, 100, 200, 200, 300, 300, 300, 300, 300, 300],
  // Property: slow appreciation, revalued monthly rather than daily
  11: [392000, 393500, 395000, 397000, 399500, 401000, 403000, 405500, 407000, 409000, 410500, 412000],
  // AMEX card: debt builds up then resets on each monthly debit
  12: [-640, -910, -720, -1050, -830, -1180, -760, -990, -1120, -870, -1030.5, -1284.6],
  // SCPI: withdrawal price easing
  13: [9100, 9100, 9050, 9050, 9000, 9000, 8950, 8950, 8900, 8900, 8850, 8800],
  // Peer loans: capital still owed, stepping down with each repayment.
  16: Array.from({ length: 12 }, (_, i) => demoPeerLoanBalanceAt(16, monthStartFromToday(i - 11))),
  17: Array.from({ length: 12 }, (_, i) => demoPeerLoanBalanceAt(17, monthStartFromToday(i - 11))),
  // Banque Populaire checking and Livret A, added by the connector's demo sync
  18: [980, 1420, 1100, 1530, 1190, 1380, 1050, 1470, 1160, 1340, 1210, 1250],
  19: [3500, 3560, 3620, 3680, 3740, 3800, 3860, 3920, 3980, 4040, 4170, 4300],
  // La Première Brique: the capital its loans owed on each month start; its wallet between them.
  [DEMO_CROWDFUNDING_ACCOUNT_ID]: Array.from({ length: 12 }, (_, i) => demoCrowdfundingBalanceAt(monthStartFromToday(i - 11))),
  [DEMO_CROWDFUNDING_WALLET_ID]: [180, 420, 95, 310, 150, 260, 75, 330, 210, 120, 290, 240],
  ...Object.fromEntries(mockAccounts.filter((account) => account.type === 'LOAN').map((account) => [
    account.id,
    Array.from({ length: 12 }, (_, i) =>
      demoLoanSchedule(account.debt, monthStartFromToday(i - 11)).summary.remainingBalance),
  ])),
}

/**
 * The dates a history spans, oldest first: the last twelve month starts, then today, which
 * HistoryService always ends on with its live point. Fixed at load, like the balances they
 * label, so a month rolling over mid-session cannot shift one against the other.
 */
const HISTORY_DATES: string[] = (() => {
  const monthStarts = Array.from({ length: 12 }, (_, i) => monthStartFromToday(i - 11))
  const today = isoDate(new Date())
  return monthStarts[11] === today ? monthStarts : [...monthStarts, today]
})()

/** An account's balance on each history date, ending on its live balance. */
export function accountBalanceHistory(account: Account): { date: string; balance: number }[] {
  const balances = mockBalanceHistory[account.id]
  if (!balances) return []
  return HISTORY_DATES.map((date, i) => ({
    date,
    balance: i === HISTORY_DATES.length - 1 ? account.currentBalanceEur : balances[i],
  }))
}

interface PointValues { total: number; invested: number; pnl: number }

const round2 = (n: number) => Math.round(n * 100) / 100

/**
 * Net-worth points on the last `months` month starts and today, mirroring HistoryService: a
 * loan's outstanding capital is negated, liabilities count nothing towards invested or pnl, and
 * an account with holdings is invested at their cost basis while every other asset is its own
 * basis.
 */
export function netWorthHistory(accountIds: number[], months: number, split: boolean, accounts: Account[]) {
  const first = 12 - Math.min(Math.max(months, 1), 12)
  const rows = accountIds.map((id) => {
    const account = accounts.find((a) => a.id === id)
    return { id, account, history: account ? accountBalanceHistory(account) : [] }
  })
  return HISTORY_DATES.slice(first).map((date, i) => {
    const sums: PointValues = { total: 0, invested: 0, pnl: 0 }
    const accounts: Record<string, PointValues> = {}
    for (const { id, account, history } of rows) {
      const balance = history[first + i]?.balance ?? 0
      const liability = account != null && LIABILITY_ACCOUNT_TYPES.includes(account.type)
      // A receivable is an asset but neither invested nor gain: HistoryService zeroes both.
      const receivable = account?.type === 'PEER_LOAN'
      const total = account?.type === 'LOAN' ? -balance : balance
      // A loan is worth the capital it still owes: a crowdfunding account's cost is its value.
      const atCost = account?.type === 'CROWDFUNDING'
      const invested = liability || receivable ? 0 : !atCost && id in mockHoldings ? holdingsCostBasis(id) : balance
      const pnl = liability || receivable ? 0 : total - invested
      sums.total += total
      sums.invested += invested
      sums.pnl += pnl
      if (split) accounts[String(id)] = { total, invested, pnl }
    }
    return {
      date,
      total: round2(sums.total),
      invested: round2(sums.invested),
      pnl: round2(sums.pnl),
      ...(split ? { accounts } : {}),
    }
  })
}
