import { describe, expect, it } from 'vitest'
import type { GoalProgress } from '@/types/api'
import { isActiveThisMonth, planSchedule, planStatus, savingsGoalState } from './plan-math'

function plan(startDate: string | null, endDate: string | null): GoalProgress {
  return {
    id: 1,
    name: 'Plan',
    type: 'RECURRING_INVESTMENT',
    createdAt: '2026-01-01T00:00:00Z',
    historyStartMonth: null,
    accounts: [],
    currentTotal: 0,
    targetAmount: null,
    deadline: null,
    percentComplete: null,
    monthlyNeeded: null,
    avgMonthlyContribution: null,
    surplus: null,
    monthsLeft: 0,
    isOnTrack: true,
    monthlyAmount: 200,
    expectedReturn: null,
    startDate,
    endDate,
    allocations: [],
  }
}

describe('planStatus', () => {
  // The projection counts a plan for its whole end month; the goals page has to agree, or the
  // savings rate drops a plan the projection still adds.
  it('keeps a plan running through the month it ends in', () => {
    expect(planStatus(plan(null, '2026-12-15'), '2026-12-20')).toBe('active')
    expect(isActiveThisMonth(plan(null, '2026-12-15'), '2026-12-20')).toBe(true)
  })

  it('ends a plan once its end month is over', () => {
    expect(planStatus(plan('2026-11-29', '2026-11-30'), '2026-12-01')).toBe('ended')
  })

  it('starts a plan in its start month, whatever the day', () => {
    expect(planStatus(plan('2027-01-20', null), '2026-12-31')).toBe('upcoming')
    expect(planStatus(plan('2027-01-20', null), '2027-01-02')).toBe('active')
  })
})

describe('planSchedule', () => {
  it('counts both end months, like the projection', () => {
    expect(planSchedule(plan('2026-12-01', '2050-12-01'), '2026-12-01')).toEqual({ current: 1, total: 289 })
  })

  it('stays within its bounds before the start and after the end', () => {
    expect(planSchedule(plan('2027-01-01', '2027-12-01'), '2026-06-01')).toEqual({ current: 0, total: 12 })
    expect(planSchedule(plan('2025-01-01', '2025-12-01'), '2026-06-01')).toEqual({ current: 12, total: 12 })
  })

  it('has no schedule without both dates', () => {
    expect(planSchedule(plan('2026-01-01', null), '2026-06-01')).toBeNull()
    expect(planSchedule(plan(null, '2027-01-01'), '2026-06-01')).toBeNull()
  })
})

describe('savingsGoalState', () => {
  const target = (partial: Partial<GoalProgress>): GoalProgress => ({
    ...plan(null, null),
    type: 'SAVINGS_TARGET',
    monthlyAmount: null,
    targetAmount: 1000,
    currentTotal: 400,
    deadline: '2027-06-30',
    isOnTrack: true,
    ...partial,
  })

  it('calls a goal reached once its total meets the target, whatever the date', () => {
    expect(savingsGoalState(target({ currentTotal: 1000, deadline: '2020-01-31' }), '2026-08-19')).toBe('reached')
  })

  it('follows the pace until the deadline month, then calls an unreached goal late', () => {
    expect(savingsGoalState(target({}), '2026-08-19')).toBe('onTrack')
    expect(savingsGoalState(target({ isOnTrack: false }), '2026-08-19')).toBe('late')
    // Still the deadline's month: the member has until its end.
    expect(savingsGoalState(target({ deadline: '2026-08-01' }), '2026-08-19')).toBe('onTrack')
    expect(savingsGoalState(target({ deadline: '2026-07-31' }), '2026-08-19')).toBe('late')
  })

  it('names no state for a goal with no deadline and nothing to measure against', () => {
    expect(savingsGoalState(target({ deadline: null }), '2026-08-19')).toBeNull()
    expect(savingsGoalState(target({ deadline: null, targetAmount: null, currentTotal: 5 }), '2026-08-19')).toBeNull()
  })
})
