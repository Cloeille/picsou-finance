import type { ReactNode } from 'react'
import { useCrowdfundingLoans } from '@/features/accounts/hooks'
import { LoanSheet } from './LoanSheet'
import { loanForLine } from './platform-line'

interface PlatformLoanSheetProps {
  /** A platform's loan line, from any list of positions; null when none is open. */
  line: { accountId: number; ticker: string | null } | null
  onClose: () => void
  /** What opens when no loan stands for the line (its loans not reported, or a line of another kind). */
  fallback: ReactNode
}

/**
 * The sheet of the loan a platform's line stands for, the one its account's positions open: a
 * loan's sheet wherever the line is listed. Its account's loans are read on the account page's
 * cache.
 */
export function PlatformLoanSheet({ line, onClose, fallback }: PlatformLoanSheetProps) {
  const loansQuery = useCrowdfundingLoans(line?.accountId ?? 0, line != null)
  // Demo mode answers `{}` to an endpoint it does not know.
  const loans = Array.isArray(loansQuery.data) ? loansQuery.data : []
  const loan = line ? loanForLine(loans, line) : undefined
  if (line && !loansQuery.isLoading && !loan) return fallback
  return <LoanSheet accountId={line?.accountId ?? 0} loanId={loan?.id ?? null} open={line != null} onClose={onClose} />
}
