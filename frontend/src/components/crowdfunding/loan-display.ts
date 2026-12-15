import type { KeyboardEvent } from 'react'
import { providerLogoUrl } from '@/lib/provider-logos'
import { formatPercent } from '@/lib/utils'
import type { CrowdfundingInstalment, CrowdfundingLoan } from '@/types/api'

/** The contractual rate, two decimals because platforms quote 9,75 %; a dash when unknown. */
export function loanRate(loan: Pick<CrowdfundingLoan, 'ratePercent'>): string {
  return loan.ratePercent != null ? formatPercent(loan.ratePercent, { fractionDigits: 2 }) : '—'
}

/** The platforms that write loans, by the code the API gives, to the provider name their mark is under. */
const PLATFORM_NAMES: Record<string, string> = { PREMIERE_BRIQUE: 'La Première Brique' }

/** The platform's name, for a mark's accessible name: its code when it is not one we name. */
export function platformName(loan: Pick<CrowdfundingLoan, 'provider'>): string {
  return PLATFORM_NAMES[loan.provider] ?? loan.provider
}

/** The loan's platform mark, or null when none ships with the app (its initials stand in). */
export function loanLogoUrl(loan: Pick<CrowdfundingLoan, 'provider'>): string | null {
  return providerLogoUrl(PLATFORM_NAMES[loan.provider])
}

/** Enter or Space on a focused row opens it, as a click does. */
export function activateOnKey(open: () => void) {
  return (event: KeyboardEvent<HTMLElement>) => {
    if (event.target !== event.currentTarget) return
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault()
      open()
    }
  }
}

/**
 * A past, unpaid, zero instalment: interest the platform capitalises (an in-fine loan), not a
 * missed payment, on a late loan as on any other. It is neither overdue nor still to come.
 */
export function isCapitalizedInterest(
  line: Pick<CrowdfundingInstalment, 'paid' | 'overdue' | 'dueOn' | 'amountEur' | 'capitalEur' | 'interestEur' | 'bonusEur' | 'penaltyEur'>,
  today: string,
): boolean {
  return !line.paid && !line.overdue && line.dueOn != null && line.dueOn < today && isZeroInstalment(line)
}

/** Our state of a loan: the API's, or for a platform that gives none, from its repaid and late flags. */
export type LoanState = 'COLLECTING' | 'ONGOING' | 'LATE' | 'FINISHED'

export function loanState(loan: Pick<CrowdfundingLoan, 'state' | 'repaid' | 'late'>): LoanState {
  return loan.state ?? (loan.repaid ? 'FINISHED' : loan.late ? 'LATE' : 'ONGOING')
}

export const LOAN_STATE_KEY: Record<LoanState, string> = {
  COLLECTING: 'crowdfunding.state.COLLECTING',
  ONGOING: 'crowdfunding.state.ONGOING',
  LATE: 'crowdfunding.state.LATE',
  FINISHED: 'crowdfunding.state.FINISHED',
}

/** The platforms that keep an account line per loan: the lines, not the loans, make the value. */
const PLATFORMS_WITH_LINES = new Set(['PREMIERE_BRIQUE'])

/**
 * Whether a running loan is a position: on a platform with lines, only when the account holds the
 * line its `ticker` names (the lines are what the account is worth; a loan whose details lag
 * behind still has its line). Before the lines are read, and on a platform without lines (Bricks),
 * every running loan is, as one that owes no capital (no line to hold, its interest still due).
 */
export function isPosition(
  loan: Pick<CrowdfundingLoan, 'provider' | 'repaid' | 'ticker'>,
  lineTickers: ReadonlySet<string> | undefined,
): boolean {
  if (loan.repaid) return false
  if (!lineTickers || !PLATFORMS_WITH_LINES.has(loan.provider)) return true
  // No capital owed, so no line to hold, yet running (interest still due, late): still a position.
  if (loan.ticker == null) return true
  return loan.ticker != null && lineTickers.has(loan.ticker.trim().toUpperCase())
}

type Amounts = Pick<CrowdfundingInstalment, 'amountEur' | 'capitalEur' | 'interestEur' | 'bonusEur' | 'penaltyEur'>

/**
 * The instalment's amount when known: the one the platform gives, else its capital and interest
 * when both are. Null when a part is missing: an unknown part is never counted as 0.
 */
export function knownAmount(line: Pick<CrowdfundingInstalment, 'amountEur' | 'capitalEur' | 'interestEur'>): number | null {
  if (line.amountEur != null) return line.amountEur
  return line.capitalEur != null && line.interestEur != null ? line.capitalEur + line.interestEur : null
}

/**
 * Zero as the API counts it: some amount is given, and every one given is 0. A line with no
 * amount at all is not known to be zero: it stays due.
 */
export function isZeroInstalment(line: Amounts): boolean {
  const given = [line.amountEur, line.capitalEur, line.interestEur, line.bonusEur, line.penaltyEur].filter(value => value != null)
  return given.length > 0 && given.every(value => value === 0)
}
