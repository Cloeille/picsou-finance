import type {
  CrowdfundingInstalment, CrowdfundingLoan, CrowdfundingLoanDetail, HoldingResponse, LoanRepaymentMonth,
  UpcomingCrowdfundingInstalment,
} from '@/types/api'
import { daysBeforeToday, daysFromToday, hoursAgo, isoDate } from './dates'

// A La Première Brique loans account, invented from end to end: project names, rates and amounts
// are made up, round and plausible, and match no real project. Everything the screens read (the
// loans, their lines, the monthly repayments, the history) is derived from one schedule per loan,
// so the figures agree with each other as the API's do. Dates are counted in months from today.

export const DEMO_CROWDFUNDING_ACCOUNT_ID = 20
export const DEMO_CROWDFUNDING_WALLET_ID = 21

const PROVIDER = 'PREMIERE_BRIQUE'
/** When the demo account was last read, fixed at load as the API stores it. */
const SYNCED_AT = hoursAgo(3)
/** The day of the month every demo instalment falls due. */
const DUE_DAY = 5

interface DemoLoanSpec {
  id: number
  name: string
  product: 'OPERATION' | 'RENTAL'
  ratePercent: number
  investedEur: number
  /** The month of the collection, counted from the current one (negative: in the past). */
  collectedIn: number
  /** The schedule's length in months. */
  months: number
  /** `interest`: monthly interest, capital at the end. `amortising`: capital paid down monthly.
   *  `capitalised`: nothing monthly (0 € instalments), capital and all the interest at the end. */
  kind: 'interest' | 'amortising' | 'capitalised'
  /** From this month (counted from the current one) on, past instalments stay unpaid: late. */
  unpaidFrom?: number
  /** Past its maturity, the capital is pushed back this many months: late without arrears. */
  extendedBy?: number
  /** A default: what the last instalment gave back of the capital, the rest written off. */
  recoveredEur?: number
  /** A bonus paid with the last instalment, part of its interest. */
  bonusEur?: number
}

const SPECS: DemoLoanSpec[] = [
  // Running, interest monthly, capital at the end.
  { id: 201, name: 'Résidence des Tilleuls', product: 'OPERATION', ratePercent: 10, investedEur: 2000, collectedIn: -10, months: 24, kind: 'interest' },
  // Running rental loan, capital paid down every month.
  { id: 202, name: 'Les Ateliers du Canal', product: 'RENTAL', ratePercent: 6.5, investedEur: 1500, collectedIn: -20, months: 84, kind: 'amortising' },
  // Late with arrears: the last three instalments are unpaid.
  { id: 203, name: 'Villa Opaline', product: 'OPERATION', ratePercent: 11, investedEur: 1000, collectedIn: -16, months: 24, kind: 'interest', unpaidFrom: -2 },
  // Late without arrears: past its maturity, extended by six months, its interest still paid.
  { id: 204, name: 'Le Clos des Mésanges', product: 'OPERATION', ratePercent: 9.5, investedEur: 1500, collectedIn: -21, months: 18, kind: 'interest', extendedBy: 6 },
  // In fine with capitalised interest: 0 € instalments until everything comes at the end.
  { id: 205, name: 'Hôtel du Port', product: 'OPERATION', ratePercent: 10.5, investedEur: 1000, collectedIn: -14, months: 24, kind: 'capitalised' },
  // Collected this month: its first instalment falls due next month, nothing paid yet.
  { id: 206, name: 'Domaine des Glycines', product: 'OPERATION', ratePercent: 11.5, investedEur: 500, collectedIn: 0, months: 18, kind: 'interest' },
  { id: 207, name: "Les Terrasses de l'Orme", product: 'OPERATION', ratePercent: 9, investedEur: 500, collectedIn: -7, months: 24, kind: 'interest' },
  // Finished.
  { id: 208, name: 'Le Moulin Bleu', product: 'OPERATION', ratePercent: 10, investedEur: 1000, collectedIn: -22, months: 18, kind: 'interest', bonusEur: 25 },
  { id: 209, name: 'Cour des Artisans', product: 'OPERATION', ratePercent: 9, investedEur: 1500, collectedIn: -26, months: 12, kind: 'interest' },
  { id: 210, name: 'Maison Garance', product: 'OPERATION', ratePercent: 8.5, investedEur: 500, collectedIn: -24, months: 15, kind: 'interest' },
  // Finished at a loss: a default, 600 € of the 1 000 € recovered.
  { id: 211, name: 'Îlot Bellevue', product: 'OPERATION', ratePercent: 12, investedEur: 1000, collectedIn: -23, months: 12, kind: 'interest', recoveredEur: 600 },
]

/** A subscription still in collection: a line of the account, no loan yet. */
const SUBSCRIPTION = { ticker: 'LPB-SUB-DEMO1', name: 'Les Jardins d’Abel', valueEur: 500 }

const round2 = (n: number) => Math.round(n * 100) / 100

/** The `day` of the month `months` away from the current one, as `YYYY-MM-DD`. */
function inMonth(months: number, day = DUE_DAY): string {
  const now = new Date()
  return isoDate(new Date(now.getFullYear(), now.getMonth() + months, day))
}

const isPast = (iso: string) => daysBeforeToday(iso) >= 0

interface DemoLoan {
  spec: DemoLoanSpec
  instalments: CrowdfundingInstalment[]
  repaid: boolean
  late: boolean
}

function schedule(spec: DemoLoanSpec): DemoLoan {
  const { investedEur, ratePercent, months, kind, collectedIn } = spec
  const monthlyInterest = round2((investedEur * ratePercent) / 1200)
  const lastMonth = months + (spec.extendedBy ?? 0)
  const instalments: CrowdfundingInstalment[] = []
  let owed = investedEur
  for (let k = 1; k <= lastMonth; k++) {
    const extended = k > months
    const due = collectedIn + k
    const dueOn = inMonth(due)
    let capitalEur = 0
    let interestEur = 0
    if (kind === 'amortising') {
      capitalEur = k === months ? owed : round2(investedEur / months)
      interestEur = round2((owed * ratePercent) / 1200)
    } else if (kind === 'capitalised') {
      if (k === months) {
        capitalEur = owed
        interestEur = round2((investedEur * ratePercent * months) / 1200)
      }
    } else {
      interestEur = monthlyInterest
      // An extended loan pays its capital at the end of the extension, not at maturity.
      if (k === lastMonth) capitalEur = spec.recoveredEur ?? owed
    }
    const bonusEur = k === lastMonth && spec.bonusEur ? spec.bonusEur : 0
    interestEur = round2(interestEur + bonusEur)
    const amountEur = round2(capitalEur + interestEur)
    const unpaid = spec.unpaidFrom != null && due >= spec.unpaidFrom
    // A 0 € instalment is never paid: the platform keeps capitalised interest "Programmée" at 0 €.
    const paid = isPast(dueOn) && !unpaid && amountEur !== 0
    // Only a late loan's past instalments with an amount are overdue; a 0 € one is capitalised interest.
    const overdue = !paid && unpaid && isPast(dueOn) && amountEur !== 0
    instalments.push({
      number: k,
      status: paid ? 'Payée' : 'Programmée',
      paid,
      overdue,
      dueOn,
      ...(paid ? { paidOn: dueOn } : {}),
      amountEur,
      capitalOwedBeforeEur: owed,
      capitalEur,
      interestEur,
      ...(bonusEur ? { bonusEur } : {}),
      extended,
    })
    // The schedule's capital owed, paid or not: what the loan owes today is the paid lines' (`summary`).
    owed = round2(owed - capitalEur)
  }
  const repaid = instalments.every(line => line.paid || line.amountEur === 0)
  const late = !repaid && (spec.unpaidFrom != null || (spec.extendedBy != null && isPast(inMonth(collectedIn + months + 1))))
  return { spec, instalments, repaid, late }
}

const LOANS: DemoLoan[] = SPECS.map(schedule)

const sum = (values: number[]) => round2(values.reduce((total, value) => total + value, 0))

function summary({ spec, instalments, repaid, late }: DemoLoan): CrowdfundingLoan {
  const paid = instalments.filter(line => line.paid)
  const capitalRepaidEur = sum(paid.map(line => line.capitalEur ?? 0))
  const interestEur = sum(paid.map(line => line.interestEur ?? 0))
  const bonusEur = sum(paid.map(line => line.bonusEur ?? 0))
  const overdue = instalments.filter(line => line.overdue)
  const extendedDue = instalments.find(line => line.extended && line.dueOn != null && isPast(line.dueOn))
  const next = instalments.find(line => !line.paid && !line.overdue && line.dueOn != null && !isPast(line.dueOn))
  return {
    id: spec.id,
    provider: PROVIDER,
    product: spec.product,
    name: spec.name,
    status: repaid ? 'Remboursé' : late ? 'En retard' : 'En cours de remboursement',
    ...(repaid ? {} : { ticker: `LPB-${spec.product}-DEMO${spec.id}` }),
    ratePercent: spec.ratePercent,
    collectedOn: inMonth(spec.collectedIn, 1),
    maturityOn: instalments[instalments.length - 1].dueOn,
    investedEur: spec.investedEur,
    capitalRepaidEur,
    remainingEur: repaid ? 0 : round2(spec.investedEur - capitalRepaidEur),
    interestEur,
    bonusEur,
    penaltyEur: 0,
    gainEur: interestEur,
    gainPercent: round2((interestEur * 100) / spec.investedEur),
    ...(repaid ? { realizedEur: round2(capitalRepaidEur + interestEur - spec.investedEur) } : {}),
    repaid,
    late,
    state: repaid ? 'FINISHED' : late ? 'LATE' : 'ONGOING',
    ...(late ? {
      lateSince: overdue[0]?.dueOn ?? extendedDue?.dueOn,
      overdueCount: overdue.length,
    } : {}),
    ...(next?.dueOn ? { nextDueOn: next.dueOn } : {}),
    lastSyncedAt: SYNCED_AT,
  }
}

/** The account's loans, as `GET /accounts/{id}/loans` lists them. */
export function demoCrowdfundingLoans(): CrowdfundingLoan[] {
  return LOANS.map(summary)
}

/** What the loans paid back each month, as `GET /accounts/{id}/loans/repayments` sums it. */
export function demoLoanRepayments(): LoanRepaymentMonth[] {
  const byMonth = new Map<string, LoanRepaymentMonth>()
  for (const line of LOANS.flatMap(loan => loan.instalments)) {
    const day = line.paidOn ?? line.dueOn
    if (!line.paid || !day) continue
    const month = day.slice(0, 7)
    const row = byMonth.get(month) ?? { month, capitalEur: 0, gainEur: 0, capitalPartial: false, gainPartial: false }
    // As the API: a part left out marks its month, never counts as 0.
    if (line.capitalEur != null) row.capitalEur = round2(row.capitalEur + line.capitalEur)
    else row.capitalPartial = true
    if (line.interestEur != null) row.gainEur = round2(row.gainEur + line.interestEur)
    else row.gainPartial = true
    byMonth.set(month, row)
  }
  return [...byMonth.values()].sort((a, b) => a.month.localeCompare(b.month))
}

function line(ticker: string, name: string, valueEur: number): HoldingResponse {
  return {
    ticker,
    name,
    logoUrl: null,
    quantity: 1,
    averageBuyIn: valueEur,
    currentPrice: valueEur,
    currentValueEur: valueEur,
    // A loan is worth the capital it still owes: what it cost.
    costBasisEur: valueEur,
    pnlEur: 0,
    pnlPercent: 0,
    priceUpdatedAt: SYNCED_AT,
    priceAsOf: isoDate(new Date()),
    priceStale: false,
  }
}

/** The account's lines: one per running loan at the capital it owes, and the subscription. */
export function demoCrowdfundingLines(): HoldingResponse[] {
  return [
    ...demoCrowdfundingLoans()
      .filter(loan => !loan.repaid && loan.ticker)
      .map(loan => line(loan.ticker!, loan.name, loan.remainingEur)),
    line(SUBSCRIPTION.ticker, SUBSCRIPTION.name, SUBSCRIPTION.valueEur),
  ]
}

/** What the account holds today: the lines' value. */
export function demoCrowdfundingBalance(): number {
  return sum(demoCrowdfundingLines().map(holding => holding.currentValueEur ?? 0))
}

/** What the loans owed on `date` (`YYYY-MM-DD`), the subscription counted from last month. */
export function demoCrowdfundingBalanceAt(date: string): number {
  const owed = LOANS.map(({ spec, instalments }) => {
    if (date < inMonth(spec.collectedIn, 1)) return 0
    const paid = instalments.filter(line => line.paid && (line.paidOn ?? line.dueOn)! <= date)
    // A written-off loan owes nothing once its last instalment is in.
    if (spec.recoveredEur != null && paid.length === instalments.length) return 0
    return round2(spec.investedEur - sum(paid.map(line => line.capitalEur ?? 0)))
  })
  const subscription = date >= inMonth(-1, 1) ? SUBSCRIPTION.valueEur : 0
  return sum([...owed, subscription])
}

/** One loan and its whole schedule, as `GET /accounts/{id}/loans/{loanId}` gives it; null when unknown. */
export function demoCrowdfundingLoan(loanId: number): CrowdfundingLoanDetail | null {
  const loan = LOANS.find(candidate => candidate.spec.id === loanId)
  return loan ? { ...summary(loan), instalments: loan.instalments } : null
}

/**
 * What the running loans will pay within `months` months, as `GET /accounts/{id}/instalments/upcoming`
 * lists it: the scheduled instalments from today on, then the late loans' overdue ones. A 0 €
 * instalment pays nothing and is never coming.
 */
export function demoUpcomingInstalments(months: number): UpcomingCrowdfundingInstalment[] {
  const today = daysFromToday(0)
  const now = new Date()
  const until = isoDate(new Date(now.getFullYear(), now.getMonth() + months, now.getDate()))
  return LOANS.filter(loan => !loan.repaid).flatMap(({ spec, instalments, late }) => instalments
    .filter(line => !line.paid && line.amountEur !== 0 && line.dueOn != null
      && ((line.dueOn >= today && line.dueOn <= until) || (late && line.overdue)))
    .map(line => ({ ...line, loanId: spec.id, name: spec.name, product: spec.product })))
    .sort((a, b) => a.dueOn!.localeCompare(b.dueOn!))
}

/** The demo's loan ids, for the handler coverage test. */
export const DEMO_CROWDFUNDING_LOAN_IDS = SPECS.map(spec => spec.id)

