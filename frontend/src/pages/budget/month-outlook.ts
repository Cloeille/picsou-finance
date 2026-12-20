import { useCashflowFlow, useRecurringCalendar } from '@/features/budget/hooks'
import { toLocalIsoDate } from '@/lib/utils'
import type { CashflowFlowResponse, RecurringOccurrence } from '@/types/api'

/**
 * Days of recurring dues fetched. A pay cycle is a month at most, so 31 days from today always
 * reach its last day; the dues after it are filtered out.
 */
export const OUTLOOK_CALENDAR_DAYS = 31

/**
 * What a cycle leaves on the everyday accounts, the figure a member opening the Budget asks for
 * first ("how much can I still spend this month?").
 *
 * Every part is one the page names, so the figure reads as a sum: income, less spending, less what
 * went to savings or to accounts Picsou does not see, plus the dues still expected before the
 * cycle ends. Moves between the member's own current accounts are in none of them.
 */
export interface MonthOutlook {
  from: string
  /** The cycle's last day. */
  to: string
  income: number
  /** Positive magnitude, as the API gives it. */
  expense: number
  /** Net put into savings and investment accounts; negative when more came out of them. */
  saved: number
  /** Net sent to accounts Picsou does not see; negative when more came in from them. */
  sentOut: number
  /** What stayed on the everyday accounts so far. Equals the flow diagram's unspent (or shortfall). */
  leftSoFar: number
  /** The cycle runs to today or later: only then are dues still ahead. */
  current: boolean
  /** Recurring dues from today to the cycle's last day, by date; none on a past cycle. */
  upcoming: RecurringOccurrence[]
  upcomingTotal: number
  /** `leftSoFar` plus the dues ahead: what the cycle's last day will leave if nothing else moves. */
  leftAtEnd: number
}

const cents = (n: number) => Math.round(n * 100) / 100

export function monthOutlook(
  flow: CashflowFlowResponse,
  calendar: readonly RecurringOccurrence[] | undefined,
  today: string,
): MonthOutlook {
  const saved = cents(flow.saved - flow.withdrawn)
  const sentOut = cents(flow.transferredOut - flow.transferredIn)
  const leftSoFar = cents(flow.income - flow.expense - saved - sentOut)
  const current = flow.to >= today
  // ISO dates compare as strings. A due of today is still ahead: the calendar drops a due once
  // its payment is matched.
  const upcoming = current
    ? (calendar ?? [])
        .filter((due) => due.dueDate >= today && due.dueDate <= flow.to)
        .sort((a, b) => a.dueDate.localeCompare(b.dueDate))
    : []
  const upcomingTotal = cents(upcoming.reduce((sum, due) => sum + due.expectedAmount, 0))
  return {
    from: flow.from,
    to: flow.to,
    income: flow.income,
    expense: flow.expense,
    saved,
    sentOut,
    leftSoFar,
    current,
    upcoming,
    upcomingTotal,
    leftAtEnd: cents(leftSoFar + upcomingTotal),
  }
}

/**
 * The outlook of the cycle around `anchor` (the current one without it). Shared by the Budget's
 * month and the home page, so both say the same amount is left.
 */
export function useMonthOutlook(anchor?: string, today: string = toLocalIsoDate()) {
  const flowQ = useCashflowFlow('CYCLE', anchor)
  const calendarQ = useRecurringCalendar(OUTLOOK_CALENDAR_DAYS)
  const flow = flowQ.data
  // A past cycle has no dues ahead, so it does not wait on the calendar or fail with it.
  const needsCalendar = !flow || flow.to >= today
  const data = flow && (!needsCalendar || calendarQ.data) ? monthOutlook(flow, calendarQ.data, today) : undefined
  return {
    data,
    isLoading: flowQ.isLoading || (needsCalendar && calendarQ.isLoading),
    isError: flowQ.isError || (needsCalendar && calendarQ.isError),
    refetch: () => {
      void flowQ.refetch()
      if (needsCalendar) void calendarQ.refetch()
    },
  }
}
