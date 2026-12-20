import type { DashboardData } from '@/types/api'

export type WealthMode = 'net' | 'gross' | 'financial'

export const WEALTH_MODES: readonly WealthMode[] = ['net', 'gross', 'financial']

// Financial wealth = liquid and investable assets only. Checking is the day-to-day cash excluded
// by design; real estate is tangible property; physical precious metals are tangible movables;
// OTHER has an unknown nature and must not inflate the figure by default. A peer loan is a real
// asset but neither liquid nor invested, so it counts in net and gross wealth only. SCPI stays in:
// a share of a real-estate fund is an intangible, exchangeable security. CROWDFUNDING stays in
// too: a bond on a project is money the member placed to earn a return, unlike a loan to someone
// they know.
export const EXCLUDED_FINANCIAL = new Set(['CHECKING', 'LOAN', 'REAL_ESTATE', 'PRECIOUS_METALS', 'PEER_LOAN', 'OTHER'])

export const MODE_LABEL_KEY: Record<WealthMode, string> = {
  net: 'dashboard.netWorth',
  gross: 'dashboard.grossWorth',
  financial: 'dashboard.financialWorth',
}

/** Accounts a wealth mode adds up, for both the headline figure and its curve. */
export function accountIdsForMode(data: DashboardData, mode: WealthMode): number[] {
  if (mode === 'gross') return data.assets.map((a) => a.accountId)
  if (mode === 'financial') {
    return data.assets.filter((a) => !EXCLUDED_FINANCIAL.has(a.accountType)).map((a) => a.accountId)
  }
  // Net: everything, liabilities and receivables included.
  return [...data.assets.map((a) => a.accountId), ...data.liabilities.map((l) => l.accountId)]
}

export function valueForMode(data: DashboardData, mode: WealthMode): number {
  if (mode === 'net') return data.totalNetWorth
  return data.assets
    .filter((a) => mode === 'gross' || !EXCLUDED_FINANCIAL.has(a.accountType))
    .reduce((sum, a) => sum + a.balanceEur, 0)
}
