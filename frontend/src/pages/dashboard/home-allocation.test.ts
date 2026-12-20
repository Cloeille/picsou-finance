import { describe, expect, it } from 'vitest'
import type { AccountType, DashboardDistributionItem } from '@/types/api'
import { allocationRows } from './home-allocation'

function item(accountId: number, accountType: AccountType, balanceEur: number): DashboardDistributionItem {
  return { accountId, name: `Compte ${accountId}`, color: '#000', balanceEur, percentage: 0, accountType, hasHoldings: false }
}

describe('allocationRows', () => {
  it('adds accounts up by the Accounts page groups, largest first', () => {
    const rows = allocationRows([
      item(1, 'LIVRET_A', 10_000),
      item(2, 'PEA', 30_000),
      item(3, 'ASSURANCE_VIE', 20_000),
      item(4, 'LDDS', 5_000),
      item(5, 'SCPI', 15_000),
      item(6, 'REAL_ESTATE', 20_000),
    ])
    expect(rows.map(r => [r.group, r.value])).toEqual([
      ['STOCKS', 50_000],
      ['REAL_ESTATE', 35_000],
      ['SAVINGS', 15_000],
    ])
    expect(rows.map(r => r.share)).toEqual([50, 35, 15])
  })

  it('leaves an overdrawn group out of the rows and of the total', () => {
    const rows = allocationRows([item(1, 'CHECKING', -500), item(2, 'PEA', 3_000), item(3, 'LIVRET_A', 1_000)])
    expect(rows.map(r => r.group)).toEqual(['STOCKS', 'SAVINGS'])
    expect(rows.map(r => r.share)).toEqual([75, 25])
  })

  it('returns no row when nothing is positive', () => {
    expect(allocationRows([])).toEqual([])
    expect(allocationRows([item(1, 'CHECKING', 0)])).toEqual([])
  })
})
