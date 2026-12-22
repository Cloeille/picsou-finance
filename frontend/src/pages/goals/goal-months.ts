import { getNiceTickValues } from 'recharts'
import { savingsGoalState } from './plan-math'
import type { GoalMonthEntry, GoalProgress } from '@/types/api'

/** `YYYY-MM` shifted by `count` months, either way. */
export function addMonths(yearMonth: string, count: number): string {
  const [year, month] = yearMonth.split('-').map(Number)
  const index = year * 12 + (month - 1) + count
  return `${Math.floor(index / 12)}-${String((index % 12) + 1).padStart(2, '0')}`
}

/** Whether a month's saving met its objective. A zero objective is met by anything but a withdrawal. */
export function monthMet(entry: GoalMonthEntry): boolean {
  return entry.effective != null && entry.effective >= entry.objective
}

/**
 * The months already over, and in how many of them the saving met the month's objective. The
 * month in progress is left out: half a month's saving set against a whole month's objective
 * would count a month that may still be met as missed.
 */
export function closedMonths(months: readonly GoalMonthEntry[], currentMonth: string): { count: number; met: number } {
  const closed = months.filter((entry) => entry.yearMonth < currentMonth)
  return { count: closed.length, met: closed.filter(monthMet).length }
}

/**
 * The round amounts of the monthly bars' scale: zero, so a month's bar is read against nothing
 * saved, up to the highest saving or objective, and down to the deepest withdrawal when there
 * is one. Future months count by their objective only, since nothing is saved there yet.
 */
export function monthTicks(months: readonly GoalMonthEntry[]): number[] {
  let low = 0
  let high = 0
  for (const entry of months) {
    high = Math.max(high, entry.objective, entry.effective ?? 0)
    low = Math.min(low, entry.effective ?? 0)
  }
  // A goal with nothing to draw yet still gets a scale, rather than every tick on zero. The
  // adaptive steps are the other charts' (25, 30, 40...): the default one drew 0, 35, 70, 105.
  return getNiceTickValues([low, Math.max(high, 1)], 5, true, 'adaptive')
}

export type GoalOutlook =
  | { kind: 'reaches'; month: string }
  | { kind: 'short'; projected: number; gap: number; month: string }

/**
 * Where a savings target ends up if the last three months' pace carries on: the month it is
 * reached, or how much short it falls by its deadline. The test is the amount at the deadline,
 * `currentTotal + avg × monthsLeft`, the end of the dashed line on the goal's chart, so the
 * sentence and the line never disagree. Nothing for a goal already reached or overdue, or one
 * that nothing has gone into lately: its pace sentence already says so.
 */
export function goalOutlook(goal: GoalProgress, today: string): GoalOutlook | null {
  const target = goal.targetAmount
  const avg = goal.avgMonthlyContribution
  if (goal.type !== 'SAVINGS_TARGET' || target == null || avg == null || avg < 1) return null
  const state = savingsGoalState(goal, today)
  const todayMonth = today.slice(0, 7)
  const deadlineMonth = goal.deadline?.slice(0, 7) ?? null
  if (state === 'reached' || (deadlineMonth != null && deadlineMonth < todayMonth)) return null

  const reachMonth = addMonths(todayMonth, Math.ceil((target - goal.currentTotal) / avg))
  if (deadlineMonth == null) return { kind: 'reaches', month: reachMonth }
  const projected = goal.currentTotal + avg * Math.max(goal.monthsLeft, 0)
  if (projected >= target) {
    return { kind: 'reaches', month: reachMonth < deadlineMonth ? reachMonth : deadlineMonth }
  }
  return { kind: 'short', projected, gap: target - projected, month: deadlineMonth }
}
