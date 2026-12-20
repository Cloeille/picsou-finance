import type { CrowdfundingLoan } from '@/types/api'

/** The platforms by the prefix they write their lines under, loans and subscriptions alike. */
const PLATFORM_BY_LINE_PREFIX: Record<string, string> = { 'LPB-': 'La Première Brique' }

/** The prefixes a platform writes its lines under, loans and subscriptions alike. */
const PLATFORM_LINE_PREFIXES = Object.keys(PLATFORM_BY_LINE_PREFIX)

/** The platform a line's ticker names, for its mark's accessible name: the ticker is an internal key. */
export function linePlatformName(ticker: string | null | undefined): string | undefined {
  const upper = ticker?.trim().toUpperCase() ?? ''
  const prefix = PLATFORM_LINE_PREFIXES.find(candidate => upper.startsWith(candidate))
  return prefix ? PLATFORM_BY_LINE_PREFIX[prefix] : undefined
}

/** The prefixes of a subscription still in collection: no loan yet, only the amount put in. */
const COLLECTING_LINE_PREFIXES = ['LPB-SUB-']

/**
 * Whether a line is one a crowdfunding platform writes for a loan or a subscription: never
 * market-priced, worth the capital it still owes. A line entered by hand on a crowdfunding account
 * is an ordinary holding.
 */
export function isPlatformLoanLine(line: { accountType?: string; isCash?: boolean; ticker: string | null }): boolean {
  return line.accountType === 'CROWDFUNDING' && !line.isCash && linePlatformName(line.ticker) != null
}

/** Whether a line is a subscription still in collection (`premiere_brique/portfolio.rs`). */
export function isCollectingLine(line: { ticker: string | null }): boolean {
  const ticker = line.ticker?.toUpperCase() ?? ''
  return COLLECTING_LINE_PREFIXES.some(prefix => ticker.startsWith(prefix))
}

/**
 * The loan a platform's line stands for: the one whose `ticker` is the line's. Undefined for a
 * line no loan carries (a subscription still in collection) or while the loans are not read.
 */
export function loanForLine(
  loans: CrowdfundingLoan[] | undefined,
  line: { ticker: string | null },
): CrowdfundingLoan | undefined {
  const ticker = line.ticker?.trim().toUpperCase()
  if (!ticker || !loans) return undefined
  return loans.find(loan => loan.ticker?.trim().toUpperCase() === ticker)
}
