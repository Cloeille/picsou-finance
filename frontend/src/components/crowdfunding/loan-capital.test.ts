import { describe, expect, it } from 'vitest'
import { capitalCurve, curveForRange } from './loan-capital'
import { toDate } from '@/lib/utils'
import type { CrowdfundingInstalment } from '@/types/api'

const line = (partial: Partial<CrowdfundingInstalment>): CrowdfundingInstalment =>
  ({ status: 'Payée', paid: true, overdue: false, extended: false, ...partial })
const at = (iso: string) => toDate(iso).getTime()
const TODAY = at('2026-12-15')

describe('capitalCurve', () => {
  it('draws the past only, ending today at what is still owed, nothing after', () => {
    const curve = capitalCurve({ collectedOn: '2025-01-10', investedEur: 1000, repaid: false }, [
      line({ dueOn: '2025-07-01', paidOn: '2025-07-02', capitalEur: 400 }),
      line({ dueOn: '2026-01-01', paid: false, overdue: true, capitalEur: 100 }),
      line({ dueOn: '2027-01-10', paid: false, capitalEur: 500 }),
    ], TODAY)

    expect(curve).toEqual([
      { time: at('2025-01-10'), owed: 1000 },
      { time: at('2025-07-02'), owed: 600 },
      { time: TODAY, owed: 600 },
    ])
    expect(curve.every(point => point.time <= TODAY)).toBe(true)
  })

  it('adds up the two parts of a rank that two subscriptions keep on two lines', () => {
    const curve = capitalCurve({ collectedOn: '2025-01-01', investedEur: 1000, repaid: false }, [
      line({ number: 1, dueOn: '2025-03-01', capitalOwedBeforeEur: 500, capitalEur: 100 }),
      line({ number: 1, dueOn: '2025-03-02', capitalOwedBeforeEur: 500, capitalEur: 100 }),
    ], TODAY)
    expect(curve.map(point => point.owed)).toEqual([1000, 900, 800, 800])
  })

  it('never steps back in time when an instalment is paid after the next one falls due', () => {
    const curve = capitalCurve({ collectedOn: '2026-01-01', investedEur: 900, repaid: false }, [
      line({ dueOn: '2026-04-01', capitalEur: 300 }),
      line({ dueOn: '2026-03-01', paidOn: '2026-05-10', capitalEur: 300 }),
    ], TODAY)
    const times = curve.map(point => point.time)
    expect(times).toEqual([...times].sort((a, b) => a - b))
    expect(curve.at(-1)).toEqual({ time: TODAY, owed: 300 })
  })

  it('stops a repaid loan at its last payment, a paid line without a due date placed at its payment', () => {
    const curve = capitalCurve({ collectedOn: '2025-01-01', investedEur: 1000, repaid: true }, [
      line({ paidOn: '2026-05-01', capitalEur: 1000 }),
      line({ dueOn: '2026-06-01', paid: false, capitalEur: 0 }),
    ], TODAY)
    expect(curve).toEqual([{ time: at('2025-01-01'), owed: 1000 }, { time: at('2026-05-01'), owed: 0 }])
  })

  it('draws a running loan with nothing paid yet as what was invested, flat up to today', () => {
    const curve = capitalCurve({ collectedOn: '2025-03-01', investedEur: 1000, repaid: false }, [
      line({ dueOn: '2027-03-01', paid: false, capitalEur: 1000 }),
    ], TODAY)
    expect(curve).toEqual([{ time: at('2025-03-01'), owed: 1000 }, { time: TODAY, owed: 1000 }])
  })

  it('ends today on what the loan owes, when known, whatever lines the schedule left behind', () => {
    // Paid ahead: the platform marks a later line paid with a date to come; the capital is back.
    const curve = capitalCurve({ collectedOn: '2025-03-01', investedEur: 1000, repaid: false, remainingEur: 0 }, [
      line({ dueOn: '2027-03-01', capitalEur: 1000 }),
    ], TODAY)
    expect(curve.at(-1)).toEqual({ time: TODAY, owed: 0 })
  })

  it('counts a line paid ahead of a due date to come today, never after', () => {
    const curve = capitalCurve({ collectedOn: '2025-03-01', investedEur: 1000, repaid: true }, [
      line({ dueOn: '2025-09-01', paidOn: '2025-09-01', capitalEur: 100 }),
      line({ dueOn: '2027-03-01', capitalEur: 900 }),
    ], TODAY)
    expect(curve.at(-1)).toEqual({ time: TODAY, owed: 0 })
  })

  it('lets a correction line take back part of an earlier one', () => {
    const curve = capitalCurve({ collectedOn: '2025-01-01', investedEur: 1000, repaid: false }, [
      line({ paidOn: '2025-03-01', capitalEur: 1100 }),
      line({ paidOn: '2025-04-01', capitalEur: -200 }),
    ], TODAY)
    // 1 100 back, then 200 of it taken back: 100 owed, never 200.
    expect(curve.map(point => point.owed)).toEqual([1000, 0, 100, 100])
  })

  it('ends a repaid loan with a loss on nothing owed, at its last payment', () => {
    const curve = capitalCurve({ collectedOn: '2025-01-01', investedEur: 500, repaid: true, remainingEur: 0 }, [
      line({ paidOn: '2025-06-01', capitalEur: 100 }),
      line({ paidOn: '2025-09-01', capitalEur: 300 }),
    ], TODAY)
    expect(curve.at(-1)).toEqual({ time: at('2025-09-01'), owed: 0 })
  })

  it('has nothing to draw without a collection date or a payment', () => {
    expect(capitalCurve({ investedEur: 500, repaid: false }, [line({ dueOn: '2027-01-01', paid: false })], TODAY)).toEqual([])
  })
})

describe('curveForRange', () => {
  const points = [
    { date: '2025-01-10', total: 1000 },
    { date: '2025-07-02', total: 600 },
    { date: '2026-12-15', total: 600 },
  ]
  const now = new Date(2026, 11, 15)

  it('keeps the period, opening on the capital owed when it starts', () => {
    expect(curveForRange(points, '3M', now)).toEqual([
      { date: '2026-09-15', total: 600 },
      { date: '2026-12-15', total: 600 },
    ])
    expect(curveForRange(points, '1Y', now)).toEqual([
      { date: '2025-12-15', total: 600 },
      { date: '2026-12-15', total: 600 },
    ])
  })

  it('leaves the whole history, and a period with nothing before it, as they are', () => {
    expect(curveForRange(points, 'ALL', now)).toEqual(points)
    expect(curveForRange(points.slice(2), '3M', now)).toEqual(points.slice(2))
  })
})
