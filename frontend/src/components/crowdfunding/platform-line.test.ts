import { describe, expect, it } from 'vitest'
import { linePlatformName, loanForLine } from './platform-line'
import type { CrowdfundingLoan } from '@/types/api'

const loan = (partial: Partial<CrowdfundingLoan>): CrowdfundingLoan => ({
  id: 1, provider: 'PREMIERE_BRIQUE', product: 'OPERATION', name: 'Projet Alpha', status: 'Finalisée',
  investedEur: 1000, capitalRepaidEur: 0, remainingEur: 1000, interestEur: 50, bonusEur: 0,
  penaltyEur: 0, gainEur: 50, gainPercent: 5, repaid: false, late: false,
  lastSyncedAt: '2026-12-14T10:00:00Z', ...partial,
})

describe('loanForLine', () => {
  const loans = [
    loan({ id: 1, ticker: 'LPB-OPERATION-3f9a' }),
    // Its name differs from the line's (an emoji LPB added): the ticker still ties them.
    loan({ id: 2, name: 'Projet Alpha 🌳', ticker: 'LPB-RENTAL-77aa' }),
  ]

  it('finds the loan whose ticker is the line’s, whatever their names', () => {
    expect(loanForLine(loans, { ticker: 'LPB-OPERATION-3f9a' })?.id).toBe(1)
    expect(loanForLine(loans, { ticker: 'lpb-rental-77aa' })?.id).toBe(2)
  })

  it('finds none for a subscription, an unknown line, or loans not loaded', () => {
    expect(loanForLine(loans, { ticker: 'LPB-SUB-3f9a' })).toBeUndefined()
    expect(loanForLine(loans, { ticker: null })).toBeUndefined()
    expect(loanForLine(undefined, { ticker: 'LPB-OPERATION-3f9a' })).toBeUndefined()
  })
})

describe('linePlatformName', () => {
  it('names the platform a line\'s prefix stands for, for its mark\'s accessible name', () => {
    expect(linePlatformName('lpb-operation-3f9a2c')).toBe('La Première Brique')
    expect(linePlatformName('CW8')).toBeUndefined()
    expect(linePlatformName(null)).toBeUndefined()
  })
})
