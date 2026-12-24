import { describe, expect, it } from 'vitest'
import { isChristmasSeason } from './christmas'

describe('isChristmasSeason', () => {
  it.each([
    ['30 November, the last minute', new Date(2026, 10, 30, 23, 59), false],
    ['1 December, the first minute', new Date(2026, 11, 1, 0, 0), true],
    ['31 December', new Date(2026, 11, 31, 23, 59), true],
    ['6 January, the last minute', new Date(2027, 0, 6, 23, 59), true],
    ['7 January, the first minute', new Date(2027, 0, 7, 0, 0), false],
    ['midsummer', new Date(2027, 5, 24), false],
  ])('%s', (_, date, inSeason) => {
    expect(isChristmasSeason(date)).toBe(inSeason)
  })
})
