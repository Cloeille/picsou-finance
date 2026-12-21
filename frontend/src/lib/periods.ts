import { toDate, toLocalIsoDate } from '@/lib/utils'

/**
 * The periods the home page and the accounts page offer. 24 hours, 7 days and the year to date
 * left them: on a household's wealth, mostly property and savings, they show noise. They stay on
 * an investment account's own chart.
 */
export type Period = '1M' | '3M' | '1Y' | 'ALL'

export const PERIODS: readonly Period[] = ['1M', '3M', '1Y', 'ALL']

/** First day the period covers, counted back from `now` in local time; `null` for everything. */
export function rangeStart(range: Period, now: Date): Date | null {
  const y = now.getFullYear()
  const m = now.getMonth()
  const d = now.getDate()
  if (range === '1M') return new Date(y, m - 1, d)
  if (range === '3M') return new Date(y, m - 3, d)
  if (range === '1Y') return new Date(y - 1, m, d)
  return null
}

/**
 * Months of history to ask `/api/history` for. Every period up to a year shares the twelve
 * months the dashboard payload already carries, so switching between them filters what is
 * loaded instead of fetching again.
 */
export function historyMonths(range: Period): number {
  return range === 'ALL' ? 1200 : 12
}

/** `fromDate` of a performance request over the period: none for everything, as live PnL. */
export function pnlFromDate(range: Period, now: Date): string | undefined {
  const start = rangeStart(range, now)
  return start ? toLocalIsoDate(start) : undefined
}

/**
 * Points of a history inside the period, as epoch milliseconds for a time axis. A `yyyy-MM-dd`
 * date is read in local time (`toDate`), like `rangeStart`, so the period's first day is kept in
 * every time zone.
 */
export function pointsInRange(
  history: readonly { date: string; total: number }[],
  range: Period,
  now: Date,
): { t: number; total: number }[] {
  const start = rangeStart(range, now)?.getTime() ?? -Infinity
  return history
    .map((p) => ({ t: toDate(p.date).getTime(), total: p.total }))
    .filter((p) => p.t >= start)
}
