import { describe, expect, it } from 'vitest'
import { cycleRange, monthLabel, yearRange } from './period-navigator-helpers'

// The Operations tab cuts the pay cycle in the browser; it must fall on the days the server's
// `cycle_for` picks, or the tab and the This month tab would count different operations.
describe('cycleRange', () => {
  it('is the calendar month when the cycle starts on the 1st', () => {
    expect(cycleRange('2026-06-15', 1)).toEqual({ from: '2026-06-01', to: '2026-06-30' })
    expect(cycleRange('2026-02-01', 1)).toEqual({ from: '2026-02-01', to: '2026-02-28' })
  })

  it('starts in the month of the day once the start day is reached', () => {
    expect(cycleRange('2026-06-25', 25)).toEqual({ from: '2026-06-25', to: '2026-07-24' })
    expect(cycleRange('2026-06-30', 25)).toEqual({ from: '2026-06-25', to: '2026-07-24' })
  })

  it('starts in the month before while the start day is still ahead', () => {
    expect(cycleRange('2026-06-24', 25)).toEqual({ from: '2026-05-25', to: '2026-06-24' })
  })

  it('crosses the turn of the year both ways', () => {
    expect(cycleRange('2026-01-10', 25)).toEqual({ from: '2025-12-25', to: '2026-01-24' })
    expect(cycleRange('2026-12-28', 25)).toEqual({ from: '2026-12-25', to: '2027-01-24' })
  })

  it('ends the day before the start day in a short month', () => {
    expect(cycleRange('2026-02-10', 28)).toEqual({ from: '2026-01-28', to: '2026-02-27' })
    expect(cycleRange('2028-02-29', 28)).toEqual({ from: '2028-02-28', to: '2028-03-27' })
  })
})

describe('yearRange', () => {
  it('is the whole calendar year, the days still ahead included', () => {
    expect(yearRange('2026-06-15')).toEqual({ from: '2026-01-01', to: '2026-12-31' })
  })
})

describe('monthLabel', () => {
  it('names a cycle after the month it starts in, capitalised', () => {
    expect(monthLabel('2026-12-01', 'fr-FR')).toBe('Décembre 2026')
    // A cycle from the 25th of December runs into January and keeps December's name.
    expect(monthLabel('2026-12-25', 'fr-FR')).toBe('Décembre 2026')
    expect(monthLabel('2027-01-01', 'en-GB')).toBe('January 2027')
  })
})
