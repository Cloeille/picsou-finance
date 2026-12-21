import { describe, expect, it } from 'vitest'
import { addMonths, closedMonths, goalOutlook, monthMet, monthTicks } from './goal-months'
import type { GoalMonthEntry, GoalProgress } from '@/types/api'

function month(yearMonth: string, partial: Partial<GoalMonthEntry> = {}): GoalMonthEntry {
  return { yearMonth, objective: 100, actual: null, manualActual: null, override: null, effective: null, ...partial }
}

function goal(partial: Partial<GoalProgress>): GoalProgress {
  return {
    id: 1,
    name: 'Voiture',
    type: 'SAVINGS_TARGET',
    createdAt: '2026-01-01T00:00:00Z',
    historyStartMonth: null,
    accounts: [],
    currentTotal: 5000,
    targetAmount: 20000,
    deadline: '2027-12-31',
    percentComplete: 25,
    monthlyNeeded: 1000,
    avgMonthlyContribution: 800,
    surplus: null,
    monthsLeft: 15,
    isOnTrack: false,
    monthlyAmount: null,
    expectedReturn: null,
    startDate: null,
    endDate: null,
    allocations: [],
    ...partial,
  }
}

const TODAY = '2026-08-19'

describe('addMonths', () => {
  it('crosses years both ways', () => {
    expect(addMonths('2026-11', 3)).toBe('2027-02')
    expect(addMonths('2026-02', -3)).toBe('2025-11')
    expect(addMonths('2026-08', 0)).toBe('2026-08')
  })
})

describe('closedMonths', () => {
  it('counts the months before the current one, and those that met their objective', () => {
    const months = [
      month('2026-05', { effective: 100 }),
      month('2026-06', { effective: 99.99 }),
      month('2026-07', { effective: null }),
      // The month in progress is not over: it counts neither way, met or not.
      month('2026-08', { effective: 500 }),
      month('2026-09'),
    ]
    expect(closedMonths(months, '2026-08')).toEqual({ count: 3, met: 1 })
  })
})

describe('monthMet', () => {
  it('needs an amount at least the objective', () => {
    expect(monthMet(month('2026-05', { effective: 100 }))).toBe(true)
    expect(monthMet(month('2026-05', { effective: 99 }))).toBe(false)
    expect(monthMet(month('2026-05', { effective: null }))).toBe(false)
  })
})

describe('monthTicks', () => {
  it('runs on round steps from zero to past the highest bar or objective', () => {
    expect(monthTicks([month('2026-05', { effective: 95, objective: 78 })])).toEqual([0, 25, 50, 75, 100])
  })

  it('goes below zero for a month money was taken out', () => {
    const ticks = monthTicks([month('2026-05', { effective: -150, objective: 580 })])
    expect(ticks[0]).toBeLessThanOrEqual(-150)
    expect(ticks.at(-1)).toBeGreaterThanOrEqual(580)
  })

  it('still has a scale when there is nothing to draw', () => {
    const ticks = monthTicks([month('2026-05', { objective: 0 })])
    expect(ticks[0]).toBe(0)
    expect(ticks.at(-1)).toBeGreaterThan(0)
  })
})

describe('goalOutlook', () => {
  it('says how much short of the target the pace ends at the deadline', () => {
    // 5 000 + 800 × 15 = 17 000.
    expect(goalOutlook(goal({}), TODAY)).toEqual({ kind: 'short', projected: 17000, gap: 3000, month: '2027-12' })
  })

  it('names the month the pace reaches the target, when that comes before the deadline', () => {
    // 15 000 left at 1 500 a month: ten months from August.
    expect(goalOutlook(goal({ avgMonthlyContribution: 1500 }), TODAY)).toEqual({ kind: 'reaches', month: '2027-06' })
  })

  it('keeps the deadline month when the pace gets there in that month only', () => {
    // 20 000 exactly at the deadline, while the rounded-up months would run past it.
    expect(goalOutlook(goal({ avgMonthlyContribution: 1000, monthsLeft: 15, deadline: '2027-10-31' }), TODAY))
      .toEqual({ kind: 'reaches', month: '2027-10' })
  })

  it('names a month for a goal without a deadline', () => {
    expect(goalOutlook(goal({ deadline: null }), TODAY)).toEqual({ kind: 'reaches', month: '2028-03' })
  })

  it('says nothing for a goal nothing went into, one reached, one overdue, or a scheduled investment', () => {
    expect(goalOutlook(goal({ avgMonthlyContribution: 0.5 }), TODAY)).toBeNull()
    expect(goalOutlook(goal({ avgMonthlyContribution: null }), TODAY)).toBeNull()
    expect(goalOutlook(goal({ currentTotal: 20000 }), TODAY)).toBeNull()
    expect(goalOutlook(goal({ deadline: '2026-07-31' }), TODAY)).toBeNull()
    expect(goalOutlook(goal({ type: 'RECURRING_INVESTMENT', targetAmount: null }), TODAY)).toBeNull()
  })
})
