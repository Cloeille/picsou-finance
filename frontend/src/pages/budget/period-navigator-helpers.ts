import { capitalizeFirst } from '@/lib/utils'

export function pad2(n: number): string {
  return String(n).padStart(2, '0')
}

/** Add/subtract n days from a YYYY-MM-DD string. Uses UTC arithmetic to avoid DST drift. */
export function addDays(iso: string, n: number): string {
  const [y, m, d] = iso.split('-').map(Number)
  const date = new Date(Date.UTC(y, m - 1, d + n))
  return `${date.getUTCFullYear()}-${pad2(date.getUTCMonth() + 1)}-${pad2(date.getUTCDate())}`
}

/** Extract the 4-digit year from a YYYY-MM-DD string. */
export function yearOf(iso: string): number {
  return Number(iso.slice(0, 4))
}

/**
 * Safe YTD anchor for year y.
 * Past years  → December 31 of that year (the full year is over).
 * Current/future → todayIso (can't navigate beyond today).
 */
export function yearAnchor(y: number, currentYear: number, todayIso: string): string {
  return y < currentYear ? `${y}-12-31` : todayIso
}

/** Cycle start-of-period anchor for year y, month m (1-based), start day. */
export function cycleAnchor(y: number, m: number, cycleStartDay: number): string {
  return `${y}-${pad2(m)}-${pad2(cycleStartDay)}`
}

function isoOfUtc(date: Date): string {
  return `${date.getUTCFullYear()}-${pad2(date.getUTCMonth() + 1)}-${pad2(date.getUTCDate())}`
}

/**
 * The pay cycle holding `iso`, cut as the server cuts it (`cycle_for` in
 * `backend-rs/src/budget/cycle.rs`): from `cycleStartDay` of one month to the day before it in the
 * next, the calendar month when the day is 1. The day is 1 to 28, so no month is short of it.
 */
export function cycleRange(iso: string, cycleStartDay: number): { from: string; to: string } {
  const [y, m, d] = iso.split('-').map(Number)
  // Date.UTC rolls a month index of -1 back into the previous year.
  const start = new Date(Date.UTC(y, d >= cycleStartDay ? m - 1 : m - 2, cycleStartDay))
  const end = new Date(Date.UTC(start.getUTCFullYear(), start.getUTCMonth() + 1, cycleStartDay - 1))
  return { from: isoOfUtc(start), to: isoOfUtc(end) }
}

/** The calendar year holding `iso`, whole: a future-dated operation of this year still shows. */
export function yearRange(iso: string): { from: string; to: string } {
  const y = yearOf(iso)
  return { from: `${y}-01-01`, to: `${y}-12-31` }
}

/**
 * A cycle's name: the month it starts in, "Décembre 2026". A cycle from the 25th is named after
 * the month it starts in, as the navigator's menu lists it.
 */
export function monthLabel(iso: string, locale: string): string {
  const [y, m] = iso.split('-').map(Number)
  return capitalizeFirst(
    new Intl.DateTimeFormat(locale, { month: 'long', year: 'numeric', timeZone: 'UTC' }).format(new Date(Date.UTC(y, m - 1, 1))),
    locale,
  )
}
