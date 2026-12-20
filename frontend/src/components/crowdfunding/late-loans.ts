import type { CrowdfundingLoan } from '@/types/api'

/**
 * The late loans, the longest late first: since the oldest unpaid instalment, or since the
 * extension began when every past instalment is capitalised interest. A late loan the platform
 * gave no date for comes last.
 */
export function lateLoans(loans: CrowdfundingLoan[]): CrowdfundingLoan[] {
  return loans
    .filter(loan => loan.late && !loan.repaid)
    .sort((a, b) => {
      if (a.lateSince == null || b.lateSince == null) return a.lateSince == null ? (b.lateSince == null ? 0 : 1) : -1
      return a.lateSince.localeCompare(b.lateSince) || a.id - b.id
    })
}
