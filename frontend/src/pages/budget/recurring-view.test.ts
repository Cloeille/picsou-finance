import { describe, expect, it } from 'vitest'
import type { RecurringSeries } from '@/types/api'
import { dueState, groupSeries, priceStep } from './recurring-view'

const TODAY = '2026-12-16'

function series(overrides: Partial<RecurringSeries>): RecurringSeries {
  return {
    id: 1, label: 'Netflix', counterparty: null, expectedAmount: -13.49, cadence: 'MONTHLY',
    status: 'CONFIRMED', nextDueDate: '2026-12-22', lastSeenDate: '2026-11-22', categoryId: null,
    categoryName: null, categoryColor: null, categoryIcon: null, confidence: null, amountMin: null,
    amountMax: null, variable: false, previousAmount: null, priceChangedAt: null, autoConfirmed: false,
    runtimeStatus: 'SCHEDULED',
    ...overrides,
  } as RecurringSeries
}

describe('dueState', () => {
  it('says late and inactive in words for a followed series', () => {
    expect(dueState(series({ runtimeStatus: 'LATE' }), TODAY)).toEqual({ kind: 'late' })
    expect(dueState(series({ runtimeStatus: 'STALE' }), TODAY)).toEqual({ kind: 'stale' })
  })

  it('counts the days to a payment due within the week', () => {
    expect(dueState(series({ runtimeStatus: 'DUE_SOON', nextDueDate: '2026-12-19' }), TODAY)).toEqual({ kind: 'soon', days: 3 })
  })

  it('reads a due date already past on the member’s clock as today, never as a negative count', () => {
    expect(dueState(series({ runtimeStatus: 'DUE_SOON', nextDueDate: '2026-12-15' }), TODAY)).toEqual({ kind: 'soon', days: 0 })
  })

  it('gives the date of a scheduled payment, and of a suggestion whatever its runtime status', () => {
    expect(dueState(series({}), TODAY)).toEqual({ kind: 'on', date: '2026-12-22' })
    expect(dueState(series({ status: 'SUGGESTED', runtimeStatus: 'LATE' }), TODAY)).toEqual({ kind: 'on', date: '2026-12-22' })
  })

  it('has nothing to say without a due date', () => {
    expect(dueState(series({ nextDueDate: null }), TODAY)).toEqual({ kind: 'none' })
  })
})

describe('priceStep', () => {
  it('describes the last price change until the member dismisses it', () => {
    expect(priceStep(series({ previousAmount: -10.99, priceChangedAt: '2026-12-13' })))
      .toEqual({ from: 10.99, to: 13.49, date: '2026-12-13', rose: true })
    expect(priceStep(series({ previousAmount: -15, priceChangedAt: '2026-12-13' }))?.rose).toBe(false)
    expect(priceStep(series({}))).toBeNull()
  })
})

describe('groupSeries', () => {
  it('gives every series one place: to confirm, expenses, income or ignored', () => {
    const groups = groupSeries([
      series({ id: 1, status: 'SUGGESTED' }),
      series({ id: 2 }),
      series({ id: 3, expectedAmount: 3200 }),
      series({ id: 4, status: 'IGNORED' }),
    ])
    expect(groups.toConfirm.map((s) => s.id)).toEqual([1])
    expect(groups.expenses.map((s) => s.id)).toEqual([2])
    expect(groups.income.map((s) => s.id)).toEqual([3])
    expect(groups.ignored.map((s) => s.id)).toEqual([4])
  })

  it('leads with the heaviest commitment over a month, a yearly payment weighing a twelfth', () => {
    const groups = groupSeries([
      series({ id: 1, label: 'Assurance', expectedAmount: -1200, cadence: 'YEARLY' }),
      series({ id: 2, label: 'Loyer', expectedAmount: -900 }),
      series({ id: 3, label: 'Box', expectedAmount: -50 }),
      series({ id: 4, label: 'Abonnement', expectedAmount: -50 }),
    ])
    // 900 a month, then 100 (1,200 a year), then two of 50, tied and so by name.
    expect(groups.expenses.map((s) => s.label)).toEqual(['Loyer', 'Assurance', 'Abonnement', 'Box'])
  })
})
