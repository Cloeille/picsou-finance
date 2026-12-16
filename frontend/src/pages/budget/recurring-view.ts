import type { RecurringSeries } from '@/types/api'
import { monthlyAmount } from './recurring-summary'

/**
 * What a row says under its amount. The runtime status the API computes decides it: a late
 * payment and one that stopped coming say so, one due within the week counts the days left, and
 * the others give their date. A suggestion has no runtime status of its own to show and keeps its
 * date.
 */
export type DueState =
  | { kind: 'late' }
  | { kind: 'stale' }
  | { kind: 'soon'; days: number }
  | { kind: 'on'; date: string }
  | { kind: 'none' }

const DAY_MS = 86_400_000

/** Whole days from `from` to `to`, both `yyyy-MM-dd`; read as UTC so a clock change adds no hour. */
function daysBetween(from: string, to: string): number {
  return Math.round((Date.parse(`${to}T00:00:00Z`) - Date.parse(`${from}T00:00:00Z`)) / DAY_MS)
}

/** `today` is the local calendar day, `yyyy-MM-dd`, the frame of the API's due dates. */
export function dueState(s: Pick<RecurringSeries, 'runtimeStatus' | 'nextDueDate' | 'status'>, today: string): DueState {
  if (s.status === 'CONFIRMED' && s.runtimeStatus === 'LATE') return { kind: 'late' }
  if (s.status === 'CONFIRMED' && s.runtimeStatus === 'STALE') return { kind: 'stale' }
  if (!s.nextDueDate) return { kind: 'none' }
  // The API counts DUE_SOON from its own day; a member a time zone ahead may already be past the
  // date, which reads as today rather than as a negative count.
  if (s.status === 'CONFIRMED' && s.runtimeStatus === 'DUE_SOON') {
    return { kind: 'soon', days: Math.max(0, daysBetween(today, s.nextDueDate)) }
  }
  return { kind: 'on', date: s.nextDueDate }
}

/** The last price step of a series, while the member has not dismissed it. */
export function priceStep(s: Pick<RecurringSeries, 'previousAmount' | 'priceChangedAt' | 'expectedAmount'>) {
  if (s.previousAmount == null || s.priceChangedAt == null) return null
  return {
    from: Math.abs(s.previousAmount),
    to: Math.abs(s.expectedAmount),
    date: s.priceChangedAt,
    rose: Math.abs(s.expectedAmount) > Math.abs(s.previousAmount),
  }
}

/** The largest monthly weight first, so the commitments that matter most lead; ties by name. */
function byMonthlyWeight(a: RecurringSeries, b: RecurringSeries): number {
  return Math.abs(monthlyAmount(b)) - Math.abs(monthlyAmount(a)) || a.label.localeCompare(b.label)
}

export interface RecurringGroups {
  /** Detected and waiting for the member's word. */
  toConfirm: RecurringSeries[]
  expenses: RecurringSeries[]
  income: RecurringSeries[]
  /** Kept so detection never offers them again; the member may follow one again. */
  ignored: RecurringSeries[]
}

/** Splits the series by what the page does with each: one place per series, never two. */
export function groupSeries(series: readonly RecurringSeries[]): RecurringGroups {
  const sorted = [...series].sort(byMonthlyWeight)
  return {
    toConfirm: sorted.filter((s) => s.status === 'SUGGESTED'),
    // A zero amount, which the form refuses but an old row may hold, still gets a place.
    expenses: sorted.filter((s) => s.status === 'CONFIRMED' && s.expectedAmount <= 0),
    income: sorted.filter((s) => s.status === 'CONFIRMED' && s.expectedAmount > 0),
    ignored: sorted.filter((s) => s.status === 'IGNORED'),
  }
}
