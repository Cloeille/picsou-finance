import type { LoanRange } from './loan-capital'
import type { CrowdfundingInstalment, LoanRepaymentMonth } from '@/types/api'

export interface RepaymentBar {
  /** `YYYY-MM`. */
  month: string
  capital: number
  gain: number
}

const monthKey = (year: number, monthIndex: number) => `${year}-${String(monthIndex + 1).padStart(2, '0')}`

/**
 * The first month a range shows: the month its first day falls in, that day being the one
 * a value curve starts the same range at (7 days, or 1, 3 or 12 months back), so the bars cover
 * every month the curves under the same selector touch. 1M on 3 January shows December too.
 */
function firstMonth(range: LoanRange, today: Date, rows: LoanRepaymentMonth[]): string {
  const [y, m, d] = [today.getFullYear(), today.getMonth(), today.getDate()]
  const monthOf = (day: Date) => monthKey(day.getFullYear(), day.getMonth())
  switch (range) {
    case '7D': return monthOf(new Date(y, m, d - 7))
    case '1M': return monthOf(new Date(y, m - 1, d))
    case '3M': return monthOf(new Date(y, m - 3, d))
    case 'YTD': return monthKey(y, 0)
    case '1Y': return monthOf(new Date(y - 1, m, d))
    case 'ALL': return rows.reduce((first, row) => (row.month < first ? row.month : first), monthKey(y, m))
  }
}

/**
 * One bar per month of the range, up to the current month: the API lists the months with a
 * payment only, the others are 0 here, so a quiet month reads as one. Future months never show.
 */
export function repaymentSeries(rows: LoanRepaymentMonth[], range: LoanRange, today: Date): RepaymentBar[] {
  const byMonth = new Map(rows.map(row => [row.month, row]))
  const last = monthKey(today.getFullYear(), today.getMonth())
  const bars: RepaymentBar[] = []
  const [year, month] = firstMonth(range, today, rows).split('-').map(Number)
  for (let d = new Date(year, month - 1, 1); ; d = new Date(d.getFullYear(), d.getMonth() + 1, 1)) {
    const key = monthKey(d.getFullYear(), d.getMonth())
    if (key > last) break
    const row = byMonth.get(key)
    bars.push({ month: key, capital: row?.capitalEur ?? 0, gain: row?.gainEur ?? 0 })
  }
  return bars
}

/**
 * One loan's repayments by month, from its paid instalments (dated by payment, else by due date):
 * capital, and gross gains as the API counts interest (bonus and penalty included).
 */
export function loanRepaymentMonths(instalments: CrowdfundingInstalment[], today: string): LoanRepaymentMonth[] {
  const byMonth = new Map<string, LoanRepaymentMonth>()
  for (const line of instalments) {
    const day = line.paidOn ?? line.dueOn
    if (!line.paid || !day) continue
    // Paid by today: a line paid ahead of a due date to come counts this month, as the API does.
    const month = (day < today ? day : today).slice(0, 7)
    const row = byMonth.get(month) ?? { month, capitalEur: 0, gainEur: 0 }
    row.capitalEur += line.capitalEur ?? 0
    row.gainEur += line.interestEur ?? 0
    byMonth.set(month, row)
  }
  return [...byMonth.values()].sort((a, b) => a.month.localeCompare(b.month))
}

/** The last month anything was paid back, or null when nothing ever was. */
export function lastPaidMonth(rows: LoanRepaymentMonth[]): string | null {
  return rows
    .filter(row => row.capitalEur !== 0 || row.gainEur !== 0)
    .reduce<string | null>((last, row) => (last == null || row.month > last ? row.month : last), null)
}
