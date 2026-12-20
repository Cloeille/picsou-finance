import { ASSET_GROUP_OF, type AssetGroup } from '@/features/accounts/asset-groups'
import type { DashboardDistributionItem } from '@/types/api'

export interface AllocationRow {
  group: AssetGroup
  value: number
  /** Percentage points of the positive total, 0 to 100. */
  share: number
}

/**
 * Adds the accounts up by group, largest first. A group at or below zero (an overdrawn current
 * account) is left out and does not count in the total: it holds no share of what the member owns,
 * and a negative bar would have nowhere to go.
 */
export function allocationRows(items: readonly DashboardDistributionItem[]): AllocationRow[] {
  const sums = new Map<AssetGroup, number>()
  for (const item of items) {
    const group = ASSET_GROUP_OF[item.accountType]
    sums.set(group, (sums.get(group) ?? 0) + item.balanceEur)
  }
  const positive = [...sums].filter(([, value]) => value > 0)
  const total = positive.reduce((sum, [, value]) => sum + value, 0)
  return positive
    .map(([group, value]) => ({ group, value, share: (value / total) * 100 }))
    .sort((a, b) => b.value - a.value)
}
