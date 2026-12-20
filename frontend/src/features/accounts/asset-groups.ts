import type { AccountType } from '@/types/api'

/**
 * The families accounts are filed under: the Accounts page's filters and the home page's
 * allocation use the same ones, so a member reads the same words in both places.
 */
export type AssetGroup =
  | 'STOCKS' | 'METALS' | 'SAVINGS' | 'CHECKING' | 'CRYPTO' | 'REAL_ESTATE' | 'CROWDFUNDING' | 'RECEIVABLES' | 'DEBTS' | 'OTHER'

/** Every account type in exactly one group: a `Record` makes a new type fail to compile until filed. */
export const ASSET_GROUP_OF: Record<AccountType, AssetGroup> = {
  PEA: 'STOCKS',
  COMPTE_TITRES: 'STOCKS',
  EMPLOYEE_SAVINGS: 'STOCKS',
  ASSURANCE_VIE: 'STOCKS',
  PER: 'STOCKS',
  BROKERAGE: 'STOCKS',
  PRECIOUS_METALS: 'METALS',
  OTHER: 'OTHER',
  // Its own group, no longer under OTHER: a platform account carries dozens of loans.
  CROWDFUNDING: 'CROWDFUNDING',
  LEP: 'SAVINGS',
  LIVRET_A: 'SAVINGS',
  LDDS: 'SAVINGS',
  LIVRET_JEUNE: 'SAVINGS',
  PEL: 'SAVINGS',
  CEL: 'SAVINGS',
  SAVINGS: 'SAVINGS',
  CHECKING: 'CHECKING',
  CRYPTO: 'CRYPTO',
  REAL_ESTATE: 'REAL_ESTATE',
  SCPI: 'REAL_ESTATE',
  PEER_LOAN: 'RECEIVABLES',
  LOAN: 'DEBTS',
  CREDIT_CARD: 'DEBTS',
}

/**
 * The order groups are listed and filtered in: everyday money first, then savings, investments
 * and property, debts last, the order a household goes through its accounts. A `Record` key
 * order would follow the type list instead, so it is spelled out.
 */
export const ASSET_GROUP_ORDER: readonly AssetGroup[] = [
  'CHECKING', 'SAVINGS', 'STOCKS', 'CRYPTO', 'METALS', 'REAL_ESTATE', 'CROWDFUNDING', 'RECEIVABLES', 'OTHER', 'DEBTS',
]

/** The account types of one group, in the order `ASSET_GROUP_OF` lists them. */
export function accountTypesOf(group: AssetGroup): AccountType[] {
  return (Object.keys(ASSET_GROUP_OF) as AccountType[]).filter((type) => ASSET_GROUP_OF[type] === group)
}

/** The group's name, as the Accounts page's filter shows it. */
export function assetGroupLabelKey(group: AssetGroup): string {
  return `accounts.filters.${group}`
}
