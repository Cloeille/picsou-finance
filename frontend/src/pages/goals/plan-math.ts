import { parseAmount } from '@/lib/utils'
import type { GoalProgress } from '@/types/api'

/** One line of a plan's split while it is being edited: the amount stays as typed text. */
export interface AllocationDraft {
  ticker: string
  amount: string
}

/** parseAmount returns NaN for an empty or half-typed field; every total here wants 0. */
export function draftAmount(raw: string): number {
  const parsed = parseAmount(raw)
  return Number.isFinite(parsed) ? parsed : 0
}

export function allocatedTotal(allocations: AllocationDraft[]): number {
  return allocations.reduce((sum, a) => sum + draftAmount(a.amount), 0)
}

/** True when any checked holding still lacks a positive monthly amount. */
export function hasIncompleteAllocations(allocations: AllocationDraft[]): boolean {
  return allocations.some(a => draftAmount(a.amount) <= 0)
}

/** Splits `total` equally across checked holdings, placing any rounding cent on the last row. */
export function splitEqually(allocations: AllocationDraft[], total: number): AllocationDraft[] {
  const count = allocations.length
  if (count === 0 || !Number.isFinite(total) || total <= 0) return allocations
  const totalCents = Math.round(total * 100)
  const baseCents = Math.floor(totalCents / count)
  const remainderCents = totalCents - baseCents * count
  return allocations.map((a, idx) => {
    const cents = idx === count - 1 ? baseCents + remainderCents : baseCents
    const euros = cents / 100
    const formatted = Number.isInteger(euros) ? String(euros) : euros.toFixed(2)
    return { ...a, amount: formatted }
  })
}

/** Where a plan stands this month: paying in, not started yet, or over. */
export type PlanStatus = 'active' | 'upcoming' | 'ended'

/** `yyyy-MM` of an ISO date: plans pay once a month, so months are what they are compared on. */
function monthOf(isoDate: string): string {
  return isoDate.slice(0, 7)
}

/**
 * Compared month by month, like the projection on the backend, which counts a plan for every
 * month from its start month through its end month: a plan ending on the 15th still pays that
 * month, and both screens have to agree on it.
 */
export function planStatus(goal: GoalProgress, today: string): PlanStatus {
  const month = monthOf(today)
  if (goal.startDate != null && monthOf(goal.startDate) > month) return 'upcoming'
  if (goal.endDate != null && monthOf(goal.endDate) < month) return 'ended'
  return 'active'
}

/**
 * Whether a plan is paying in this month.
 *
 * A plan that starts next year or ended last one still belongs on the page — it is a record the
 * member keeps — but it contributes nothing to what they are putting aside today.
 */
export function isActiveThisMonth(goal: GoalProgress, today: string): boolean {
  return planStatus(goal, today) === 'active'
}

function monthIndex(isoDate: string): number {
  return Number(isoDate.slice(0, 4)) * 12 + Number(isoDate.slice(5, 7)) - 1
}

/**
 * Which payment of a dated plan this month is, out of how many: both ends count, as on the
 * backend. Null without both dates, where there is no total to measure against.
 */
export function planSchedule(
  goal: GoalProgress,
  today: string,
): { current: number; total: number } | null {
  if (goal.startDate == null || goal.endDate == null) return null
  const start = monthIndex(goal.startDate)
  const total = monthIndex(goal.endDate) - start + 1
  if (total < 1) return null
  const current = Math.min(Math.max(monthIndex(today) - start + 1, 0), total)
  return { current, total }
}

/**
 * What the member's running plans add up to per month.
 *
 * Deliberately *not* ownership-weighted, unlike `ProjectionService.monthlyInflowEur`: this figure
 * sits directly above the plan cards, which each print their raw monthly amount, and two numbers
 * that disagree on the same screen are worse than one that is approximate about a joint account.
 */
export function monthlyContributions(plans: GoalProgress[], today: string): number {
  return plans
    .filter(plan => isActiveThisMonth(plan, today))
    .reduce((sum, plan) => sum + (plan.monthlyAmount ?? 0), 0)
}

export type SavingsGoalState = 'onTrack' | 'late' | 'reached'

/**
 * Where a savings target stands. Reached wins over everything; a deadline gone by without the
 * target is late whatever the past months said; otherwise the backend's verdict, which compares
 * what went in with what each past month asked for. Without a deadline there is no pace to keep
 * and no state is claimed, as on the home page.
 */
export function savingsGoalState(goal: GoalProgress, today: string): SavingsGoalState | null {
  const target = goal.targetAmount ?? 0
  if (target > 0 && goal.currentTotal >= target) return 'reached'
  if (goal.deadline == null) return null
  if (goal.deadline.slice(0, 7) < today.slice(0, 7)) return 'late'
  return goal.isOnTrack ? 'onTrack' : 'late'
}
