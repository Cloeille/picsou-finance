import { describe, expect, it } from 'vitest'
import type { GoalProgress } from '@/types/api'
import { isActiveThisMonth, planSchedule, planStatus } from './plan-math'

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
