import { toDate, toLocalIsoDate } from '@/lib/utils'
import type { CrowdfundingInstalment, CrowdfundingLoan } from '@/types/api'

export interface CapitalPoint {
  /** Epoch milliseconds, so the chart spaces the points by time. */
  time: number
  /** Capital still owed once the instalments paid so far are in. */
  owed: number
}

/**
 * The capital a loan has owed so far: the amount invested less the capital each paid instalment
 * returned, ending today at what it still owes. Past only: the instalments to come are the
 * schedule's, not the curve's.
 *
 * Built from the capital each line returns, not from its "capital owed before": a rank that two
 * subscriptions split over two lines carries each part's own balance there, not the loan's. A
 * paid line is placed by its payment date (else its due date, today at the latest), never before
 * the previous one. A repaid loan's curve ends at its last payment. Before any payment, a running loan owes what was
 * invested: a flat line from its collection to today. Without a collection date or a payment
 * there is nothing to draw.
 */
export function capitalCurve(
  // `remainingEur`, when known, is what the loan owes today: the curve ends on it, as the sheet's
  // figure does, whatever lines the schedule left undated or paid ahead of their date.
  loan: Pick<CrowdfundingLoan, 'collectedOn' | 'investedEur' | 'repaid'> & { remainingEur?: number },
  instalments: CrowdfundingInstalment[],
  todayMs: number,
): CapitalPoint[] {
  // A paid line dated later (paid ahead of a due date to come) was paid by today at the latest.
  const at = (line: CrowdfundingInstalment) => Math.min(toDate((line.paidOn ?? line.dueOn)!).getTime(), todayMs)
  const paid = instalments
    .filter(line => line.paid && (line.paidOn ?? line.dueOn) != null)
    .sort((a, b) => at(a) - at(b))
  if (paid.length === 0 && !loan.collectedOn) return []

  const start = loan.collectedOn ? toDate(loan.collectedOn).getTime() : at(paid[0])
  const points: CapitalPoint[] = [{ time: Math.min(start, todayMs), owed: loan.investedEur }]
  // The capital returned so far, signed: a correction line can take back part of an earlier one.
  let returned = 0
  const last = () => points[points.length - 1]
  for (const line of paid) {
    returned += line.capitalEur ?? 0
    points.push({ time: Math.max(last().time, at(line)), owed: Math.max(0, loan.investedEur - returned) })
  }
  // It ends on what it owes, when known: today for a running loan, at its last payment for a repaid
  // one (a loss written off there).
  if (!loan.repaid && todayMs > last().time) points.push({ time: todayMs, owed: last().owed })
  if (loan.remainingEur != null && points.length > 1) last().owed = loan.remainingEur
  return points
}

/** The periods of a loan's sheet: the account's, but no day, a loan moving on its due dates. */
export type LoanRange = '7D' | '1M' | '3M' | 'YTD' | '1Y' | 'ALL'

/** The first day a period shows, as a holding's sheet cuts it; null for the whole history. */
function rangeStart(range: LoanRange, now: Date): Date | null {
  switch (range) {
    case '7D': return new Date(now.getFullYear(), now.getMonth(), now.getDate() - 7)
    case '1M': return new Date(now.getFullYear(), now.getMonth() - 1, now.getDate())
    case '3M': return new Date(now.getFullYear(), now.getMonth() - 3, now.getDate())
    case 'YTD': return new Date(now.getFullYear(), 0, 1)
    case '1Y': return new Date(now.getFullYear() - 1, now.getMonth(), now.getDate())
    case 'ALL': return null
  }
}

/**
 * The capital curve's points for a period: the points inside it, and the capital owed when it
 * opens carried to its first day, so the curve starts there instead of at its first move inside
 * the period (or at nothing).
 */
export function curveForRange(
  points: { date: string; total: number }[],
  range: LoanRange,
  now: Date,
): { date: string; total: number }[] {
  const start = rangeStart(range, now)
  if (!start) return points
  const first = toLocalIsoDate(start)
  const inside = points.filter(point => point.date >= first)
  const before = points.filter(point => point.date < first).at(-1)
  return before && inside[0]?.date !== first ? [{ date: first, total: before.total }, ...inside] : inside
}
