import { describe, expect, it } from 'vitest'
import { isPosition, loanLogoUrl, loanState } from './loan-display'

describe('loan display', () => {
  it("shows La Première Brique's mark on its loans, and nothing bundled for another platform", () => {
    expect(loanLogoUrl({ provider: 'PREMIERE_BRIQUE' })).toBe('/providers/la-premiere-brique.svg')
    expect(loanLogoUrl({ provider: 'BRICKS' })).toBeNull()
  })

  it("reads our state from the API's, or from the flags for a platform that gives none", () => {
    expect(loanState({ state: 'LATE', repaid: false, late: true })).toBe('LATE')
    expect(loanState({ repaid: true, late: false })).toBe('FINISHED')
    expect(loanState({ repaid: false, late: true })).toBe('LATE')
    expect(loanState({ repaid: false, late: false })).toBe('ONGOING')
  })
  it('makes a running loan a position by its line, except on a platform without lines', () => {
    const lines = new Set(['LPB-OPERATION-AA'])
    expect(isPosition({ provider: 'PREMIERE_BRIQUE', repaid: false, ticker: 'lpb-operation-aa' }, lines)).toBe(true)
    expect(isPosition({ provider: 'PREMIERE_BRIQUE', repaid: false, ticker: 'LPB-OPERATION-BB' }, lines)).toBe(false)
    // Its capital all back but its interest still due: no line, still running, never hidden.
    expect(isPosition({ provider: 'PREMIERE_BRIQUE', repaid: false, ticker: undefined }, lines)).toBe(true)
    expect(isPosition({ provider: 'PREMIERE_BRIQUE', repaid: false }, undefined)).toBe(true)
    expect(isPosition({ provider: 'BRICKS', repaid: false }, lines)).toBe(true)
    expect(isPosition({ provider: 'PREMIERE_BRIQUE', repaid: true, ticker: 'LPB-OPERATION-AA' }, lines)).toBe(false)
  })
})
