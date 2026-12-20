import { describe, expect, it } from 'vitest'
import { lateLoans } from './late-loans'
import type { CrowdfundingLoan } from '@/types/api'

const loan = (partial: Partial<CrowdfundingLoan>): CrowdfundingLoan => ({
  id: 1, provider: 'PREMIERE_BRIQUE', product: 'OPERATION', name: 'Projet', status: 'Finalisée',
  investedEur: 1000, capitalRepaidEur: 0, remainingEur: 1000, interestEur: 0, bonusEur: 0,
  penaltyEur: 0, gainEur: 0, repaid: false, late: true, lastSyncedAt: '2026-12-14T10:00:00Z', ...partial,
})

describe('lateLoans', () => {
  it('keeps the late loans only, the longest late first, an undated one last', () => {
    const order = lateLoans([
      loan({ id: 1, lateSince: '2025-06-01' }),
      loan({ id: 2, late: false }),
      loan({ id: 3, lateSince: undefined }),
      loan({ id: 4, lateSince: '2024-03-01' }),
      loan({ id: 5, repaid: true, lateSince: '2020-01-01' }),
    ]).map(l => l.id)
    expect(order).toEqual([4, 1, 3])
  })
})
