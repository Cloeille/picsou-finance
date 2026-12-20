import { describe, expect, it } from 'vitest'
import { roundProjected } from './projection-rounding'

describe('roundProjected', () => {
  it('keeps the precision a projection can claim', () => {
    expect(roundProjected(475_633.28)).toBe(476_000)
    expect(roundProjected(87_028)).toBe(87_000)
    expect(roundProjected(9_876)).toBe(9_880)
  })

  it('rounds at the threshold by the larger unit', () => {
    expect(roundProjected(100_000)).toBe(100_000)
    expect(roundProjected(99_960)).toBe(100_000)
  })
})
