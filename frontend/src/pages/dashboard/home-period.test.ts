import { describe, expect, it } from 'vitest'
import { historyMonths, pnlFromDate, pointsInRange, rangeStart } from './home-period'

const now = new Date(2026, 11, 16, 9, 30)

describe('home periods', () => {
  it('counts each period back from today in local time', () => {
    expect(rangeStart('1M', now)).toEqual(new Date(2026, 10, 16))
    expect(rangeStart('3M', now)).toEqual(new Date(2026, 8, 16))
    expect(rangeStart('1Y', now)).toEqual(new Date(2025, 11, 16))
    expect(rangeStart('ALL', now)).toBeNull()
  })

  it('shares the twelve loaded months between every period up to a year', () => {
    expect(historyMonths('1M')).toBe(12)
    expect(historyMonths('1Y')).toBe(12)
    expect(historyMonths('ALL')).toBe(1200)
  })

  it('asks for performance from the first day of the period, and live performance for everything', () => {
    expect(pnlFromDate('3M', now)).toBe('2026-09-16')
    expect(pnlFromDate('ALL', now)).toBeUndefined()
  })

  it('keeps the points from the first day of the period on', () => {
    const history = [
      { date: '2026-11-15', total: 1 },
      { date: '2026-11-16', total: 2 },
      { date: '2026-12-16', total: 3 },
    ]
    expect(pointsInRange(history, '1M', now)).toEqual([
      { t: new Date(2026, 10, 16).getTime(), total: 2 },
      { t: new Date(2026, 11, 16).getTime(), total: 3 },
    ])
    expect(pointsInRange(history, 'ALL', now)).toHaveLength(3)
  })
})
