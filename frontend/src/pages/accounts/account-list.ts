import { ASSET_GROUP_OF, ASSET_GROUP_ORDER, type AssetGroup } from '@/features/accounts/asset-groups'
import type { Account } from '@/types/api'

/** One line of the list: a top-level account and, for a wallet, its sub-accounts. */
export interface AccountEntry {
  account: Account
  pockets: Account[]
}

export interface AccountListGroup {
  group: AssetGroup
  /** What the group holds, or for debts what is owed: every figure in it reads as a positive. */
  total: number
  entries: AccountEntry[]
}

/**
 * The member's part of the account's balance. `currentBalanceEur` is the whole account's, and
 * the server weights only its own aggregates (the history, the home page): a figure added up
 * here has to apply the share itself, or a house held at 50 % counts twice its weight.
 */
export function memberBalance(account: Account): number {
  const share = account.sharePercent != null ? Number(account.sharePercent) / 100 : 1
  return account.currentBalanceEur * share
}

/** What the account adds to the member's net worth: a loan's balance is the capital still owed. */
export function netWorthContribution(account: Account): number {
  return account.type === 'LOAN' ? -memberBalance(account) : memberBalance(account)
}

/**
 * The figure a row shows. Debts read as what is owed, a positive amount under the "Debts"
 * heading, as on the home page: a loan is stored as the positive capital left to repay, a card
 * as a negative balance. Everything else is its balance.
 */
export function listedAmount(account: Account): number {
  if (account.type === 'CREDIT_CARD') return -memberBalance(account)
  return memberBalance(account)
}

/**
 * Files the entries under their group, in `ASSET_GROUP_ORDER`, keeping their order inside each
 * group: the caller has already applied the member's manual order. An empty group is left out.
 */
export function groupAccountEntries(entries: readonly AccountEntry[]): AccountListGroup[] {
  const byGroup = new Map<AssetGroup, AccountEntry[]>()
  for (const entry of entries) {
    const group = ASSET_GROUP_OF[entry.account.type]
    byGroup.set(group, [...(byGroup.get(group) ?? []), entry])
  }
  return ASSET_GROUP_ORDER.flatMap((group) => {
    const groupEntries = byGroup.get(group)
    if (!groupEntries) return []
    // A pocket's balance is already in its wallet's: only top-level accounts add up.
    const total = groupEntries.reduce((sum, { account }) => sum + listedAmount(account), 0)
    return [{ group, total, entries: groupEntries }]
  })
}

/**
 * The manual order after moving one entry a place up or down inside its group, as the ids the
 * backend saves. Groups keep their place, so the saved order is the groups' entries one after
 * the other; a move past either end of its group changes nothing and returns null.
 */
export function moveInGroup(groups: readonly AccountListGroup[], accountId: number, step: -1 | 1): number[] | null {
  const next = groups.map((g) => [...g.entries])
  for (const entries of next) {
    const index = entries.findIndex((e) => e.account.id === accountId)
    if (index < 0) continue
    const target = index + step
    if (target < 0 || target >= entries.length) return null
    ;[entries[index], entries[target]] = [entries[target], entries[index]]
    return next.flat().map((e) => e.account.id)
  }
  return null
}
