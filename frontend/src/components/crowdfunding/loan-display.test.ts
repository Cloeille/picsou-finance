import { describe, expect, it } from 'vitest'
import { isCapitalizedInterest, isPosition, isZeroInstalment, knownAmount, loanLogoUrl, loanState, platformName } from './loan-display'

describe('loan display', () => {
  it("shows La Première Brique's mark on its loans, and nothing bundled for another platform", () => {
    expect(loanLogoUrl({ provider: 'PREMIERE_BRIQUE' })).toBe('/providers/la-premiere-brique.svg')
    expect(loanLogoUrl({ provider: 'BRICKS' })).toBeNull()
  })

  it('counts as capitalised interest only a past unpaid line whose every amount is 0', () => {
    const past = { paid: false, overdue: false, dueOn: '2020-06-01' }
    expect(isCapitalizedInterest({ ...past, amountEur: 0, interestEur: 0 }, '2026-12-14')).toBe(true)
    expect(isCapitalizedInterest({ ...past, capitalEur: 100 }, '2026-12-14')).toBe(false)
    expect(isCapitalizedInterest({ ...past, amountEur: 0, dueOn: '2027-01-01' }, '2026-12-14')).toBe(false)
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
  it('counts an instalment as zero only when some amount is given and all are 0, as the API does', () => {
    expect(knownAmount({ amountEur: 108 })).toBe(108)
    expect(knownAmount({ capitalEur: 100, interestEur: 8 })).toBe(108)
    // A missing part is unknown, never 0.
    expect(knownAmount({ capitalEur: 100 })).toBeNull()
    expect(knownAmount({})).toBeNull()
    expect(isZeroInstalment({ amountEur: 0, interestEur: 0 })).toBe(true)
    expect(isZeroInstalment({ capitalEur: 100 })).toBe(false)
    // No amount at all: not known to be zero, still due.
    expect(isZeroInstalment({})).toBe(false)
    expect(isCapitalizedInterest({ paid: false, overdue: false, dueOn: '2020-06-01' }, '2026-12-14')).toBe(false)
  })
})

describe('platformName', () => {
  it('names a loan entered by hand after its account, and an imported one after its platform', () => {
    expect(platformName({ provider: 'MANUAL' }, 'Plateforme Synthétique')).toBe('Plateforme Synthétique')
    expect(platformName({ provider: 'MANUAL' }, '  ')).toBe('MANUAL')
    expect(platformName({ provider: 'PREMIERE_BRIQUE' }, 'Plateforme Synthétique')).toBe('La Première Brique')
  })
})
