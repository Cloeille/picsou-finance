/** One entry of `GET /prices/precious-metals`: GRAM prices per fine gram, COIN per piece. */
export interface PreciousMetalProduct {
  ticker: string
  name: string
  unit: 'GRAM' | 'COIN'
}

export type AccountType =
  | 'LEP' | 'LIVRET_A' | 'LDDS' | 'LIVRET_JEUNE' | 'PEL' | 'CEL'
  | 'PEA' | 'COMPTE_TITRES' | 'CRYPTO' | 'CHECKING' | 'SAVINGS'
  | 'REAL_ESTATE' | 'SCPI' | 'LOAN' | 'CREDIT_CARD' | 'PEER_LOAN' | 'CROWDFUNDING' | 'EMPLOYEE_SAVINGS' | 'ASSURANCE_VIE' | 'PER'
  | 'PRECIOUS_METALS' | 'BROKERAGE' | 'OTHER'

export type PropertyKind = 'HOUSE' | 'APARTMENT' | 'BUILDING' | 'LAND' | 'PARKING' | 'COMMERCIAL'

export type PropertyCategory =
  | 'PRIMARY_RESIDENCE' | 'SECONDARY_RESIDENCE' | 'RENTAL' | 'LAND' | 'OTHER'

export type ValuationMode = 'ESTIMATED' | 'MANUAL'

export type ValuationConfidence = 'HIGH' | 'MEDIUM' | 'LOW'

export type ValuationStatus =
  | 'OK'
  | 'UNSUPPORTED_AREA'
  | 'NOT_ESTIMABLE'
  | 'INCOMPLETE_DATA'
  | 'GEOCODING_FAILED'
  | 'NO_COMPARABLE_DATA'
  | 'PROVIDER_UNAVAILABLE'

export interface RealEstateMetadata {
  purchasePrice: number
  purchaseDate: string | null
  agencyFees: number | null
  notaryFees: number | null
  worksCost: number | null
  /** Purchase price plus every acquisition fee — what gain/loss is measured against. */
  costBasis: number
  propertyType: string | null
  /**
   * `propertyType` normalised by the backend's lenient `PropertyKind.parse`, or null when the
   * free-text column holds something it does not recognise. Branch on this, not on the raw
   * string — old rows predate the enum and may hold French labels.
   */
  propertyKind: PropertyKind | null
  category: PropertyCategory | null
  description: string | null
  address: string | null
  postalCode: string | null
  city: string | null
  country: string | null
  /** Present once geocoded; its absence is why a valuation cannot run. */
  inseeCode: string | null
  latitude: number | null
  longitude: number | null
  geocodeScore: number | null
  geocodedAt: string | null
  surfaceArea: number | null
  landArea: number | null
  constructionYear: number | null
  rooms: number | null
  bedrooms: number | null
  bathrooms: number | null
  floorNumber: number | null
  floorsTotal: number | null
  hasElevator: boolean | null
  garageCount: number | null
  parkingCount: number | null
  hasGarden: boolean | null
  hasTerrace: boolean | null
  hasBalcony: boolean | null
  energyClass: string | null
  valuationMode: ValuationMode
  /** Date of the newest valuation (`YYYY-MM-DD`), or null if the property was never valued. */
  lastValuedAt: string | null
  rentalIncome: number | null
}

export interface PropertyAdjustment {
  code: string
  factor: number | null
  sqm: number | null
  amount: number | null
}

export interface PropertyValuation {
  status: ValuationStatus
  mode: ValuationMode
  appliedToBalance: boolean
  estimatedValue: number | null
  lowValue: number | null
  highValue: number | null
  pricePerSqm: number | null
  sampleSize: number | null
  confidence: ValuationConfidence | null
  sourceYear: number | null
  provider: string | null
  scale: string | null
  valuedAt: string | null
  reindexRatio: number | null
  adjustments: PropertyAdjustment[]
}

export interface MemberShare {
  memberId: number
  displayName: string
  avatarColor: string
  sharePercent: number
  isOwner: boolean
}

export interface Ownership {
  shares: MemberShare[]
  totalAssigned: number
  /** 100 − totalAssigned: held outside Picsou, so counted in nobody's net worth. */
  unassigned: number
}

export interface OwnershipRequest {
  shares: { memberId: number; sharePercent: number }[]
}

export interface LinkedLoan {
  accountId: number
  name: string
  lenderName: string | null
  outstandingBalance: number
  sharePercent: number
  monthlyPayment: number | null
  endDate: string | null
}

export type DividendPolicy = 'CASH' | 'REINVEST'
export type ScpiValuationStatus = 'OK' | 'PRICE_INCOMPLETE'

/** How often a declared annual SCPI distribution is paid. Null means no forecast. */
export type DistributionFrequency = 'MONTHLY' | 'QUARTERLY'

export type DividendSource = 'HOLDING' | 'SCPI'
export type DividendCadence = 'MONTHLY' | 'QUARTERLY' | 'SEMI_ANNUAL' | 'ANNUAL'
export type DividendBasis = 'HISTORY_CADENCE' | 'SCPI_DECLARED' | 'ANNOUNCED'

/**
 * One projected payment inside the requested horizon.
 *
 * `countsInBudget` is the backend's decision: locked wrappers (PEA, assurance vie, PER,
 * employee savings) and reinvested SCPI stay listed but must not enter the budget total.
 * The UI reads the flag; it does not re-derive it from `accountType` or `reinvested`.
 */
export interface UpcomingDividend {
  /** Deterministic: SOURCE:accountId:ticker-or-isin-or-'-':expectedDate */
  id: string
  source: DividendSource
  accountId: number
  accountName: string
  /** Null for an SCPI that has no ticker. */
  ticker: string | null
  /** Holding name, or the account name for an SCPI. */
  name: string
  /** HOLDING: projected ex-date. SCPI: projected payment date. */
  expectedDate: string
  /**
   * HOLDING: the projected ex-date, equal to `expectedDate`.
   * SCPI: null — a declared distribution has a payment date, not an ex-date.
   */
  exDate: string | null
  /**
   * HOLDING: ex-date plus a lag learned from the member's own DIVIDEND transactions,
   * or null when nothing was learned. SCPI: the projected payment date (`expectedDate`).
   * Never a made-up default lag.
   */
  paymentDate: string | null
  /** True when the payment date was derived (learned lag or the SCPI declared rule). */
  paymentDateEstimated: boolean
  /**
   * Null on an announced line when no cadence was learned. The UI omits the
   * badge rather than inventing one.
   */
  cadence: DividendCadence | null
  basis: DividendBasis
  quantity: number
  amountPerShare: number
  /** `amountPerShare` converted to euros. The row total stays `amountEur`. */
  amountPerShareEur: number
  currency: string
  /** quantity * amountPerShare * fx * member ownership share, already in euros. */
  amountEur: number
  /** True only for an SCPI whose dividend policy is REINVEST. */
  reinvested: boolean
  accountType: AccountType
  countsInBudget: boolean
}

export interface ScpiPosition {
  isin: string | null
  managementCompany: string | null
  corumFundCode: string | null
  sofidyFundCode: string | null
  louveFundCode: string | null
  shareCount: number
  subscriptionPriceEur: number | null
  withdrawalPriceEur: number | null
  /** Withdrawal price times share count. Null when the withdrawal price is missing. */
  withdrawalValueEur: number | null
  dividendPolicy: DividendPolicy
  jouissanceDate: string | null
  valuationStatus: ScpiValuationStatus
  /** Gross distribution per share, in euros. Null when the member has not declared one. */
  annualDistributionPerShareEur: number | null
  distributionFrequency: DistributionFrequency | null
}

/** What the latest CORUM, Sofidy or Louve Invest sync did with one fund (GH issue #232). */
export type ScpiFundOutcome =
  | 'CREATED'
  | 'LINKED'
  | 'UPDATED'
  | 'PRICE_INCOMPLETE'
  | 'AMBIGUOUS'
  | 'IGNORED'
  | 'MISSING_AT_PROVIDER'
  /** Louve Invest: a nue-propriété or usufruct line, not valued as full ownership. */
  | 'UNSUPPORTED_OWNERSHIP'

export type ScpiProvider = 'CORUM' | 'SOFIDY' | 'LOUVE'

/** A fund a sync has seen. `accountId` is null when no account is linked to it. */
export interface ScpiFund {
  provider: ScpiProvider
  fundCode: string
  label: string | null
  ignored: boolean
  lastOutcome: ScpiFundOutcome | null
  lastSeenAt: string | null
  /** Shared by every fund the same sync run wrote. */
  lastSyncedAt: string | null
  accountId: number | null
  accountName: string | null
}

export interface ScpiPositionRequest {
  isin?: string | null
  managementCompany?: string | null
  /** Links this account to one fund of a CORUM contract, so a sync can fill it. */
  corumFundCode?: string | null
  /** Links this account to one fund of a Sofidy portfolio, so a sync can fill it. */
  sofidyFundCode?: string | null
  /** Links this account to one Louve Invest fund (its `scpiUrlId`), so a sync can fill it. */
  louveFundCode?: string | null
  shareCount: number
  subscriptionPriceEur?: number | null
  withdrawalPriceEur?: number | null
  dividendPolicy?: DividendPolicy
  jouissanceDate?: string | null
  /**
   * Omitted leaves the stored value, the same rule as a fund code.
   * Null clears it: a number has no blank string, and the form sends null for none.
   * Must be >= 0 when set.
   */
  annualDistributionPerShareEur?: number | null
  /** Omitted leaves the stored frequency. Null clears it, same rule as the amount. */
  distributionFrequency?: DistributionFrequency | null
}

/** One SCPI vehicle in the property summary. Kept out of the open-data gross. */
export interface ScpiPaperLine {
  accountId: number
  name: string
  color: string | null
  managementCompany: string | null
  shareCount: number | null
  sharePercent: number
  withdrawalPriceEur: number | null
  subscriptionPriceEur: number | null
  grossValue: number
  outstandingDebt: number
  netValue: number
  valuationStatus: ScpiValuationStatus | null
  loans: LinkedLoan[]
}

export interface RealEstatePropertyLine {
  accountId: number
  name: string
  color: string
  propertyType: string | null
  category: string | null
  city: string | null
  sharePercent: number
  grossValue: number
  outstandingDebt: number
  netValue: number
  costBasis: number
  unrealizedGain: number
  surfaceArea: number | null
  rentalIncome: number | null
  valuationMode: ValuationMode
  lastValuedAt: string | null
  lastConfidence: ValuationConfidence | null
  loans: LinkedLoan[]
}

export interface RealEstateSummary {
  grossValue: number
  outstandingDebt: number
  netValue: number
  costBasis: number
  unrealizedGain: number
  unrealizedGainPercent: number | null
  loanToValue: number | null
  monthlyRentalIncome: number
  properties: RealEstatePropertyLine[]
  /** SCPI shares. Not included in grossValue, which is the open-data figure for physical property. */
  paperGross: number
  paperDebt: number
  paperNet: number
  paper: ScpiPaperLine[]
}

export interface GeocodeSuggestion {
  label: string
  score: number | null
  postcode: string | null
  city: string | null
  inseeCode: string | null
  latitude: number | null
  longitude: number | null
}

export interface DebtInfo {
  linkedAccountId: number | null
  linkedAccountName: string | null
  borrowedAmount: number
  interestRate: number | null
  monthlyPayment: number | null
  lenderName: string | null
  startDate: string | null
  endDate: string | null
  insuranceMonthly: number | null
  fileFees: number | null
}

/** How a bank card is debited; set by the Caisse d'Epargne sync on cards only. */
export type CardNature = 'IMMEDIATE_DEBIT' | 'DEFERRED_DEBIT' | 'CREDIT'

export interface DeletedAccount {
  id: number
  name: string
  type: AccountType
  provider?: string | null
  institutionName?: string | null
  currency: string
  currentBalance: number
  isManual: boolean
  deletedAt: string
}

export interface Account {
  id: number
  name: string
  type: AccountType
  provider: string | null
  currency: string
  currentBalance: number
  currentBalanceEur: number
  cashBalance?: number | null
  lastSyncedAt: string | null
  isManual: boolean
  color: string
  ticker: string | null
  logoUrl: string | null
  /** Key of a bundled frontend asset (`lib/provider-logos.ts`); null for accounts with no choice made. */
  logoKey: string | null
  createdAt: string
  /**
   * When the member says the wrapper was opened — a PEA's fifth anniversary and an
   * assurance-vie's eighth turn on it. Distinct from `createdAt`, which dates the Picsou row.
   * Omitted by the API when never stated.
   */
  openedAt?: string | null
  realEstate?: RealEstateMetadata
  debt?: DebtInfo
  /** Set for Revolut pocket sub-accounts: the id of the parent Revolut wallet.
   *  Null / absent for regular top-level accounts. */
  parentAccountId?: number | null
  /** Stable external identifier (e.g. Revolut pocket UUID from "To EUR MB:<uuid>").
   *  Null / absent for regular accounts. */
  externalAccountId?: string | null
  savingsConfig?: SavingsConfig | null
  paymentDueAmount?: number
  paymentDueDate?: string
  rewardPoints?: number
  /** Cards only: immediate debit, deferred debit or credit. Absent when the bank does not say. */
  cardNature?: CardNature | null
  /**
   * The bank behind an account an aggregator (SimpleFIN) delivered. Absent when `provider`
   * already is the bank. `hasLogo` says only that a logo can be requested, never the domain.
   */
  institution?: { name: string; hasLogo: boolean } | null
  /** Display-only visibility flag; hidden account still syncs normally. */
  hidden: boolean
  /** Member-defined position in the account list; null keeps natural order. Display-only. */
  listPosition: number | null
  /** Collapsed in the account list only; still counted in every total, budget and chart. */
  listCollapsed: boolean
  /** Pinned to the viewer's dashboard as a favourite. Display-only; absent when not pinned. */
  dashboardPinned?: boolean
  /** Set only when the member owns less than all of it — the co-ownership badge signal. */
  sharePercent?: number | null
  /** Whether the viewer administers the account. Holding a share does not grant write access. */
  isOwner?: boolean | null
  /** Present only for a SCPI account. */
  scpi?: ScpiPosition | null
  /** Insurer-reported contract figures (a synced assurance-vie); null when the provider reports none. */
  contract?: LifeContract | null
  /** True for a synced BPCE insurer contract (Caisse d'Epargne or Banque Populaire PER / assurance-vie). */
  isInsurerContract?: boolean
  /** True when the member can switch this synced Enable Banking cash-ledger account to manual (#560). */
  canTakeOver?: boolean
  /** The bank connection determines the provider. Omitted when editable. */
  providerLocked?: boolean
  /** Only the source can remove holdings. Omitted when false. */
  holdingDeletionLocked?: boolean
}

/**
 * What the insurer reports about a life-insurance contract as a whole. Each field is null when
 * the provider does not report it. `netInvestedEur` is the contract's cost basis: the gain is
 * the balance minus it, never a sum over the fund lines (see `docs/features/corum-life.md`).
 */
export interface LifeContract {
  /** Gross payments, entry fees included. */
  paidInEur: number | null
  netInvestedEur: number | null
  scheduledPaymentEur: number | null
  scheduledPaymentCadence: RecurringCadence | null
}

export interface AccountRequest {
  name: string
  type: AccountType
  provider?: string
  currency: string
  currentBalance?: number
  isManual: boolean
  color?: string
  ticker?: string
  /** Omitted leaves the stored key untouched — the backend only overwrites it when set. */
  logoKey?: string
  /**
   * The bank picked in the account form, as the catalog's own id. Consumed server-side to
   * resolve the logo (never sent as a URL — see `docs/features/bank-logos.md`) and not stored.
   */
  institutionId?: string
  /**
   * ISO date. **Omitting it leaves the stored value alone** — the backend cannot tell an absent
   * field from a cleared one, and treating null as "clear" would let any client that predates
   * the field wipe it. The form can change the date but not blank it.
   */
  openedAt?: string | null
}

export interface RealEstateMetadataRequest {
  purchasePrice: number
  purchaseDate?: string | null
  agencyFees?: number | null
  notaryFees?: number | null
  worksCost?: number | null
  propertyType?: string | null
  category?: PropertyCategory | null
  description?: string | null
  address?: string | null
  postalCode?: string | null
  city?: string | null
  country?: string | null
  surfaceArea?: number | null
  landArea?: number | null
  constructionYear?: number | null
  rooms?: number | null
  bedrooms?: number | null
  bathrooms?: number | null
  floorNumber?: number | null
  floorsTotal?: number | null
  hasElevator?: boolean | null
  garageCount?: number | null
  parkingCount?: number | null
  hasGarden?: boolean | null
  hasTerrace?: boolean | null
  hasBalcony?: boolean | null
  energyClass?: string | null
  valuationMode?: ValuationMode
  rentalIncome?: number | null
}

export interface DebtRequest {
  linkedAccountId?: number | null
  borrowedAmount: number
  interestRate?: number
  monthlyPayment?: number
  lenderName?: string
  startDate?: string
  endDate?: string
  insuranceMonthly?: number
  fileFees?: number
}

// ─── Savings livrets ─────────────────────────────────────────────────────────

export type SavingsProduct = 'LIVRET_A' | 'LDDS' | 'LEP' | 'COMMERCIAL'
export type RateBasis = 'GROSS' | 'NET'

export interface SavingsConfig {
  product: SavingsProduct
  annualRate: number
  rateBasis: RateBasis
  taxRatePct: number | null
  ceiling: number | null
}

export interface SavingsConfigRequest {
  product: SavingsProduct
  annualRate: number
  rateBasis: RateBasis
  taxRatePct: number | null
  ceiling: number | null
}

export interface SavingsInterestProjection {
  estimatedInterestYtd: number
  projectedInterestFullYear: number
  nextCapitalizationDate: string
  annualRatePct: number
  basis: RateBasis
  netOfTax: boolean
}

export interface SavingsSuggestion {
  accountId: number
  accountName: string
  suggestedProduct: SavingsProduct
  defaultAnnualRate: number | null
  uncertain: boolean
}

export interface LoanInstallment {
  number: number
  date: string
  capital: number
  interest: number
  insurance: number
  totalPayment: number
  remainingBalance: number
}

export interface LoanSummary {
  totalInstallments: number
  paidInstallments: number
  remainingInstallments: number
  endDate: string | null
  monthlyPayment: number
  monthlyCapital: number
  monthlyInterest: number
  monthlyInsurance: number
  totalCost: number
  totalCapitalCost: number
  totalInterestCost: number
  totalInsuranceCost: number
  fileFees: number
  totalRepaid: number
  capitalRepaid: number
  interestRepaid: number
  insuranceRepaid: number
  remainingBalance: number
  capitalRepaidPct: number
}

export interface LoanScheduleResponse {
  summary: LoanSummary
  schedule: LoanInstallment[]
}

// ─── Peer loans (receivables between individuals) ─────────────────────────────

export type PeerLoanRepaymentKind = 'PRINCIPAL' | 'INTEREST' | 'WRITE_OFF'

export interface PeerLoanRepayment {
  id: number
  paidOn: string
  amount: number
  kind: PeerLoanRepaymentKind
  note?: string | null
  /** Interest applied by this row (interest first, then capital). */
  interestPart?: number | null
  capitalPart?: number | null
  /** True when this row has a cash movement in a linked account. */
  hasCashLeg?: boolean
  /**
   * True when Picsou wrote that movement and deletes it with the row; false when the row only
   * links a transaction that stays in its account.
   */
  cashLegOwned?: boolean
}

export type PeerLoanRatePeriod = 'ANNUAL' | 'MONTHLY'

export interface PeerLoanTermsRequest {
  principal: number
  lentAt: string
  expectedBack?: string | null
  /** Annual rate as a fraction (0.06 = 6 %), whatever the period it was entered in. */
  annualRate?: number | null
  /** How the member stated the rate; defaults to annual. */
  ratePeriod?: PeerLoanRatePeriod | null
  /** Forecast only: both fields go together, or neither. */
  plannedMonthlyAmount?: number | null
  plannedMonths?: number | null
  /** Required: the receivable must balance a real cash movement. */
  linkedAccountId: number
  note?: string | null
  /**
   * Whether Picsou writes the lending outflow on a manual linked account. False is for a
   * loan recorded after the fact, already reflected in the account's typed balance.
   */
  withCashLeg?: boolean | null
}

export interface PeerLoanFromTransactionRequest {
  transactionId: number
  /** Defaults to the transaction's merchant label or description. */
  beneficiary?: string | null
}

export interface PeerLoanRepaymentFromTransactionRequest {
  transactionId: number
  /** Omitted: a payment, interest first then capital. */
  kind?: Exclude<PeerLoanRepaymentKind, 'WRITE_OFF'> | null
}

/** An open loan a received transaction can be assigned to. */
export interface PeerLoanOpen {
  accountId: number
  name: string
  remaining: number
}

export interface PeerLoanRepaymentRequest {
  paidOn: string
  amount: number
  /** Omitted: a payment, interest first then capital. */
  kind?: PeerLoanRepaymentKind | null
  note?: string | null
  /**
   * Whether Picsou writes the matching cash movement on a manual linked account.
   * False records a compensation: the receivable falls, the cash account is untouched.
   */
  withCashLeg?: boolean | null
}

export interface PeerLoanSimulationRequest {
  principal: number
  annualRate?: number | null
  months?: number | null
  monthlyPayment?: number | null
}

export interface PeerLoanSimulationResponse {
  monthlyPayment: number
  months: number
  totalInterest: number
  totalCost: number
}

export interface PeerLoanCurvePoint {
  date: string
  actual: number
  /** Null when the loan has no plan. */
  scheduled?: number | null
}

/** Facts only: no score, no predicted risk. */
export interface PeerLoanDetail {
  accountId: number
  /** The borrower: one account is one loan, so its own name identifies the debt. */
  accountName: string
  /** False while the account exists without terms yet. */
  configured: boolean
  principal: number
  lentAt?: string | null
  expectedBack?: string | null
  annualRate?: number | null
  /** How the rate was stated, so the page shows it as agreed. */
  ratePeriod?: PeerLoanRatePeriod | null
  plannedMonthlyAmount?: number | null
  plannedMonths?: number | null
  linkedAccountId?: number | null
  linkedAccountName?: string | null
  note?: string | null
  closedAt?: string | null
  principalRemaining: number
  interestAccrued: number
  interestReceived: number
  principalRepaid: number
  totalRepaid: number
  writtenOff: number
  repaidPct: number
  /** Forecast only; null without a plan. */
  scheduledRemaining?: number | null
  installmentsBehind?: number | null
  /** Total interest the plan implies over its whole duration; null without a plan. */
  plannedInterest?: number | null
  repayments: PeerLoanRepayment[]
  /** Actual capital over time, plus the forecast when a plan exists. */
  curve: PeerLoanCurvePoint[]
}

/** One row of the member-wide peer-loan view. */
export interface PeerLoanOverviewEntry {
  accountId: number
  name: string
  principal: number
  principalRemaining: number
  repaidPct: number
  interestAccrued: number
  interestReceived: number
  lentAt?: string | null
  expectedBack?: string | null
  /** Null without a plan; 0 or negative means on or ahead of schedule. */
  installmentsBehind?: number | null
  lastPaymentDate?: string | null
  lastPaymentAmount?: number | null
  closedAt?: string | null
}

export interface PeerLoanOverviewPoint {
  date: string
  outstanding: number
}

/** The member's peer loans as one view: who owes what, and the total over time. */
export interface PeerLoansOverview {
  totalOutstanding: number
  openCount: number
  closedCount: number
  interestAccrued: number
  /** Open loans first, then by name. */
  loans: PeerLoanOverviewEntry[]
  history: PeerLoanOverviewPoint[]
}

export interface BalanceSnapshot {
  id: number
  date: string
  balance: number
  investedAmount?: number
  createdAt?: string
}

export type GoalType = 'SAVINGS_TARGET' | 'RECURRING_INVESTMENT'

/** One line of a recurring plan's monthly split. */
export interface GoalAllocation {
  ticker: string
  /** The holding's name in the funded account; the ticker is what identifies the line. */
  name: string | null
  monthlyAmount: number
}

export interface GoalProgress {
  id: number
  name: string
  type: GoalType
  createdAt: string
  historyStartMonth: string | null
  accounts: Account[]
  currentTotal: number

  /**
   * The target machinery. All null for a RECURRING_INVESTMENT — discriminate on `type`, which is
   * always present, rather than on which of these happens to be missing.
   */
  targetAmount: number | null
  deadline: string | null
  percentComplete: number | null
  monthlyNeeded: number | null
  avgMonthlyContribution: number | null
  surplus: number | null

  /**
   * Primitives on the backend, so they cannot be dropped from the JSON: a recurring plan reports
   * 0 and true. Meaningless for it — never render them without checking `type` first.
   */
  monthsLeft: number
  isOnTrack: boolean

  /** RECURRING_INVESTMENT only. */
  monthlyAmount: number | null
  expectedReturn: number | null
  startDate: string | null
  endDate: string | null

  /**
   * Where the monthly amount goes. **Always an array** — empty for a savings target and for a
   * plan nobody has detailed, never omitted. The backend sends `[]` on purpose here, against its
   * own `non_null` rule, precisely so this can be mapped over without a guard.
   */
  allocations: GoalAllocation[]
}

export interface GoalRequest {
  name: string
  type: GoalType
  targetAmount: number | null
  deadline: string | null
  monthlyAmount: number | null
  expectedReturn: number | null
  startDate: string | null
  endDate: string | null
  /** Only tickers the funded account already holds; the backend answers 400 for any other. */
  allocations: { ticker: string; monthlyAmount: number }[]
  accountIds: number[]
}

// --- Analysis: wealth projection ---

export interface ProjectionPoint {
  date: string
  valueEur: number
  /** Capital in — the base plus everything paid in since, so the chart can shade the gain. */
  contributedEur: number
}

export interface ProjectionScenario {
  key: 'PESSIMISTIC' | 'CAUTIOUS' | 'REFERENCE' | 'OPTIMISTIC'
  /**
   * The effective blended rate this scenario works out to, given where the money sits and where
   * each plan sends it. Not a headline applied to everything — the same "optimistic" curve is
   * 10 % for someone fully invested and 3 % for someone whose plans mostly feed a passbook.
   */
  annualPercent: number
  /** Points added to risky assets to obtain this scenario. Cash does not have a good year. */
  riskyDelta: number
  points: ProjectionPoint[]
}

/** The mix at one horizon, under the reference scenario, beside the member's own targets. */
export interface AllocationPoint {
  date: string
  tiers: AllocationTierShare[]
}

export interface AllocationTierShare {
  tier: WealthTier
  valueEur: number
  percent: number
  targetPercent: number | null
}

export interface Projection {
  /** Investable only: no property, no loans, no alternative assets. */
  baseValueEur: number
  monthlyInflowEur: number
  /** Observed monthly net external inflow into investments (member-weighted, rounded to 10 €), omitted when none. */
  detectedMonthlyInflowEur?: number | null
  /** Unweighted monthly amount (rounded to 10 €) for the suggested account, used to prefill a recurring goal without double-weighting ownership shares. */
  detectedInflowPrefillAmountEur?: number | null
  /** Number of active months with positive net inflow in the 6-month rolling window. */
  detectedInflowActiveMonths?: number | null
  /** Primary owned investment account id to prefill when creating a recurring plan from the suggestion. */
  detectedInflowAccountId?: number | null
  years: number
  scenarios: ProjectionScenario[]
  /** Where the mix is heading — the question the pyramid asks and a total could never answer. */
  allocation: AllocationPoint[]
}

export interface GoalMonthEntry {
  yearMonth: string
  objective: number
  actual: number | null
  manualActual: number | null
  override: number | null
  effective: number | null
}

/**
 * The backend serialises with `default-property-inclusion: non_null`, so a null field is
 * omitted from the JSON rather than sent as null. Optional + nullable is the honest type.
 */
export interface DashboardLiability {
  accountId: number
  name: string
  color: string
  balanceEur: number
  percentage: number
  accountType: AccountType
  hasHoldings: boolean
  /** Loans with configured parameters only. */
  monthlyPayment?: number | null
  /** Loans with a borrowed amount only. */
  percentPaid?: number | null
  /** Credit cards only, when the statement is known. */
  paymentDueAmountEur?: number | null
  /** Credit cards only, `yyyy-MM-dd`. */
  paymentDueDate?: string | null
  /** Credit cards only: a past due date reads as the last statement on deferred-debit cards. */
  cardNature?: CardNature | null
}

export interface DashboardDistributionItem {
  accountId: number
  name: string
  color: string
  balanceEur: number
  percentage: number
  accountType: AccountType
  hasHoldings: boolean
}

export interface DashboardData {
  totalNetWorth: number
  totalLiabilities: number
  totalMonthlyPayment?: number | null
  netWorthHistory: { date: string; total: number; invested: number | null; pnl: number | null }[]
  /** The allocation donut: investments and cash, never a receivable. */
  distribution: DashboardDistributionItem[]
  /** Every asset, receivables included: the wealth modes and history build on it. */
  assets: DashboardDistributionItem[]
  liabilities: DashboardLiability[]
  goalSummaries: GoalProgress[]
}

export interface Institution {
  /** Opaque round-trip token ("Swan::FR::business") — pass back to /sync/initiate verbatim. */
  id: string
  name: string
  bic: string | null
  logoUrl: string | null
  country: string
  /** 'personal' | 'business' — kept as a string so an unknown provider value degrades to no badge. */
  psuType: string
}

export interface HoldingResponse {
  ticker: string
  /** The line's ISIN on a non-crypto account: its price history is recorded under it (#702). */
  isin?: string | null
  name: string | null
  // The image to show beside the ticker, or null when the asset has no known logo. A crypto
  // mark is a CoinGecko URL; a share or fund mark is Picsou's own /api/instrument-logos
  // endpoint, present once the background lookup stored one. A null is a normal answer, not a
  // failure — see docs/features/holding-logos.md.
  logoUrl: string | null
  // The same mark drawn for a dark background, when the source has a distinct one.
  logoUrlDark?: string | null
  quantity: number
  averageBuyIn: number | null
  currentPrice: number | null
  quoteCurrency?: string | null
  currentValueEur: number | null
  costBasisEur: number | null
  pnlEur: number | null
  pnlPercent: number | null
  priceUpdatedAt: string | null
  // The day the EUR price is for, and whether it is a recorded price rather than a live quote.
  // Set by the backend when the price provider could not be reached; the value is still shown,
  // marked, instead of leaving the line blank.
  priceAsOf: string | null
  priceStale: boolean
  /**
   * The wealth tier the provider's own classification implies (a CORUM Life real-estate fund
   * line → REAL_ESTATE), or null when it implies none. A member override still wins.
   */
  providerWealthTier?: WealthTier | null
}

// --- Security insight (asset type + ETF composition) ---
export type AssetType = 'ETF' | 'STOCK' | 'CRYPTO' | 'UNKNOWN'

export interface WeightedSlice {
  label: string
  percent: number
}

export interface EtfComposition {
  companies: WeightedSlice[]
  countries: WeightedSlice[]
  sectors: WeightedSlice[]
  source: string | null
  asOf: string | null
}

export interface SecurityInsight {
  ticker: string
  assetType: AssetType
  composition: EtfComposition | null
  /** The instrument whose price the line follows, when this insight is that instrument's. */
  followed?: string
}

/**
 * Crypto exchanges, in the order the pickers show them.
 *
 * Mirrors the backend `com.picsou.model.ExchangeType` enum *and* its `CryptoExchangePort` beans —
 * there is no codegen between them, so adding an exchange means editing both sides in the same
 * change. The credential flags and region codes mirror the adapter's requirements.
 * `CryptoExchangeSyncService` returns 400 for missing or unexpected credentials.
 */
export const SUPPORTED_EXCHANGES = [
  { type: 'BINANCE', requiresApiSecret: true, requiresApiPassphrase: false, regions: [] as readonly string[] },
  { type: 'KRAKEN', requiresApiSecret: true, requiresApiPassphrase: false, regions: [] as readonly string[] },
  { type: 'MERIA', requiresApiSecret: false, requiresApiPassphrase: false, regions: [] as readonly string[] },
  { type: 'OKX', requiresApiSecret: true, requiresApiPassphrase: true, regions: ['GLOBAL', 'EEA', 'US'] as readonly string[] },
] as const

export type ExchangeType = (typeof SUPPORTED_EXCHANGES)[number]['type']

export interface AddCryptoExchangeRequest {
  type: ExchangeType
  apiKey: string
  apiSecret?: string
  apiPassphrase?: string
  region?: string
}

/** Whether the exchange needs an API secret on top of its API key. */
export function exchangeRequiresApiSecret(type: ExchangeType): boolean {
  return SUPPORTED_EXCHANGES.find(exchange => exchange.type === type)?.requiresApiSecret ?? true
}

/** Whether the exchange needs an API passphrase. */
export function exchangeRequiresApiPassphrase(type: ExchangeType): boolean {
  return SUPPORTED_EXCHANGES.find(exchange => exchange.type === type)?.requiresApiPassphrase ?? false
}
/**
 * On-chain wallet chains, in the order the pickers show them.
 *
 * Mirrors the backend `com.picsou.model.Chain` enum — there is no codegen between the two, so
 * adding a chain means editing both in the same change. The backend side fails fast if you
 * forget the adapter (`WalletSyncService.verifyAdapterCoverage`); on this side a missing entry
 * shows up as a chain that never appears in the picker.
 */
export const SUPPORTED_CHAINS = ['BITCOIN', 'EVM', 'SOLANA'] as const

export type ChainType = (typeof SUPPORTED_CHAINS)[number]
export type FinaryMappingAction = 'SKIP' | 'MAP_EXISTING' | 'CREATE_NEW'

/** One line of a crypto exchange account's per-product breakdown. */
export interface ExchangePositionResponse {
  product: 'SPOT' | 'STAKING' | 'LENDING'
  ticker: string
  /** The coin's image, or null when CoinGecko has no mark for it. See HoldingResponse.logoUrl. */
  logoUrl: string | null
  quantity: number
  /** Capital part of `quantity`; null when the exchange doesn't split it. */
  principal: number | null
  /** Yield *already included* in `quantity` — a decomposition, never an addition. */
  interest: number | null
  /** Unit cost basis, shared by every line of the same asset (cost is tracked per asset). */
  averageBuyIn: number | null
  currentPriceEur: number | null
  currentValueEur: number | null
  costBasisEur: number | null
  pnlEur: number | null
  pnlPercent: number | null
  /** The day `currentPriceEur` is for; null when no price could be resolved. */
  priceAsOf: string | null
  /** True when the price is the last one recorded rather than a live quote — shown, but marked. */
  priceStale: boolean
}

export interface ExchangeStatus {
  id: number
  exchangeType: ExchangeType
  region?: string
  status: string
  lastSyncedAt: string | null
}

export interface WalletStatus {
  id: number
  chain: ChainType
  address: string
  label: string | null
  lastSyncedAt: string | null
}

/** Codes a Trade Republic auth or sync call can fail with (`SidecarBank.TRADE_REPUBLIC`). */
export type TrErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'INVALID_OTP'
  | 'APP_VALIDATION_TIMEOUT'
  | 'APP_VALIDATION_CANCELLED'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'INVALID_SESSION_STATE'
  | 'RATE_LIMITED'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'INVALID_DATA'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INTERNAL_ERROR'

/** Same shape as every sidecar-backed session: a deactivated session reports `SESSION_EXPIRED`. */
export type TrSessionStatus = SidecarSessionStatusOf<
  TrErrorCode,
  {
    /** Phone stored with the session (e.g. `+33 * ** ** ** 78`), `null` when none: reconnect needs it. */
    maskedPhone: string | null
    /** When the login that stored this session ended, `null` without a session. A sync never moves it. */
    connectedAt: string | null
  }
>

/**
 * `confirmInApp`: the member confirms the login in the Trade Republic app and `auth/complete`
 * stays open until they do. `otp`: Trade Republic texted a 4-digit code the member types.
 * `authenticator`: the member types the 6-digit code of their authenticator (TOTP) app.
 */
export type TrAuthFlow = 'confirmInApp' | 'otp' | 'authenticator'

export interface TrAuthInitResponse {
  processId: string
  flow: TrAuthFlow
  /** How long the member has to confirm in the app. */
  countdownInSeconds: number
  /** On the clock of the status's `connectedAt`. */
  startedAt: string
}

/**
 * What deleting an account costs beyond the account itself. `connectionLabel` names the
 * connection that goes with it — null when nothing else is removed.
 */
export interface AccountDeletionImpact {
  removesConnection: boolean
  connectionLabel: string | null
}

export interface IbkrConnectionStatus {
  connected: boolean
  connectionId: number | null
  status: string | null
  lastSyncedAt: string | null
  maskedToken: string | null
}

export interface SimplefinConnectionStatus {
  connected: boolean
  connectionId: number | null
  status: string | null
  lastSyncedAt: string | null
  maskedToken: string | null
}

export interface WiseConnectionStatus {
  connected: boolean
  connectionId: number | null
  status: string | null
  lastSyncedAt: string | null
  maskedToken: string | null
}

export interface YomoniConnectionStatus {
  connected: boolean
  status: 'CONNECTED' | 'ERROR' | 'REAUTH_REQUIRED' | null
  lastSyncedAt: string | null
}

export interface YomoniSyncResponse {
  contracts: number
}

interface SidecarSyncTimes {
  /** End of the latest attempt, including failures. Cleared when the next job is queued. */
  lastSyncCompletedAt: string | null
  /** Last committed import on this session. Omitted on older servers or before the first success. */
  lastSuccessfulSyncAt?: string | null
}

/**
 * Session status every browser-sidecar provider answers with: a failed sync
 * carries one of the provider's error codes, any other state carries none.
 * `Extra` adds the fields only some providers report.
 */
export type SidecarSessionStatusOf<ErrorCode extends string, Extra extends object = object> = Extra & SidecarSyncTimes &
  (
    | {
        isActive: boolean
        lastSyncStartedAt: string | null
        syncStatus: 'FAILED'
        lastSyncError: ErrorCode
      }
    | {
        isActive: boolean
        lastSyncStartedAt: string | null
        syncStatus: 'IDLE' | 'QUEUED' | 'RUNNING' | 'SUCCESS'
        lastSyncError: null
      }
  )

export interface LegacyAccountChoice {
  id: number
  sameLogin: boolean
}

/** What the shared panel and the status poll read from any provider's session status. */
export interface SidecarSessionStatus extends SidecarSyncTimes {
  /** Earlier plans with no known owner. Only a fresh sign-in can link them. */
  legacyAccounts?: { id: number; name: string; deleted: boolean }[]
  isActive: boolean
  syncStatus: 'IDLE' | 'QUEUED' | 'RUNNING' | 'SUCCESS' | 'FAILED'
  lastSyncError: string | null
  /** Set by providers that can log in again from stored credentials. */
  canReconnect?: boolean
  /** Set by providers whose login form offers to remember the credentials (CORUM). Never the credentials. */
  credentialsRemembered?: boolean
  /** Present and true on Picsou Desktop where native OS WebView login is available. */
  webviewLoginSupported?: boolean
}

/** `auth/initiate` answer of a sidecar provider; `MfaType` narrows the kinds of second factor it can ask for. */
export interface SidecarAuthInitResponse<MfaType extends string = string> {
  processId: string | null
  mfaRequired: boolean
  mfaType: MfaType | null
}

/** Status field only some sidecar providers report: when the stored session lapses. */
interface SessionExpiry {
  expiresAt: string | null
}

export interface RevolutSessionStatus {
  connected: boolean
  lastSyncedAt: string | null
  /** Present and true when an interactive login is available: the Desktop WebView or the remote browser. */
  webviewLoginSupported?: boolean
  /** True in Docker/server remote-browser mode: no quick sync, every sync is a new interactive login. */
  remoteLogin?: boolean
}

export interface RevolutWebviewStartResponse {
  processId: string
  status: 'WAITING_LOGIN'
  /** True when the login runs in a remote browser to show in the tab (Docker), absent on Desktop. */
  remoteView?: boolean
}

export interface RevolutWebviewStatusResponse {
  status: 'WAITING_LOGIN' | 'FETCHING' | 'SYNCING' | 'DONE' | 'CANCELLED' | 'FAILED'
  errorCode?: string
  session?: RevolutSessionStatus
}

export interface RevolutWebviewCancelResponse {
  cancelled: boolean
}

/** An account the last BoursoBank sync listed but did not import or refresh (#632). */
export interface BoursoSkippedAccount {
  kind: 'PER_UNREADABLE' | 'ACCOUNT_UNREADABLE' | 'THIRD_PARTY'
  reason: string
  /** The member's own account an unreadable one keeps stale; `null` when it is not in Picsou. */
  accountName: string | null
  lastSyncedAt: string | null
}

/** `skipped` comes with `GET /bourso/status` only. */
export type BoursoSessionStatus = SidecarSessionStatusOf<BoursoErrorCode, { skipped?: BoursoSkippedAccount[] }>

/**
 * No `INVALID_OTP`: BoursoBank's app validation is the only second factor the
 * connector drives, so there is never a code to reject. An SMS or e-mail prompt
 * surfaces as `MFA_TYPE_UNSUPPORTED` instead. `FRAUD_ACK_REQUIRED` means the
 * login was parked on the bank's fraud-education notice: the credentials work,
 * the holder must tick the notice on the bank's website and retry.
 * `IDENTITY_SELECTION_UNSUPPORTED` means the access holds several identities
 * and the personal one could not be singled out.
 */
export type BoursoErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'FRAUD_ACK_REQUIRED'
  | 'IDENTITY_SELECTION_UNSUPPORTED'
  | 'MFA_TYPE_UNSUPPORTED'
  | 'APP_VALIDATION_TIMEOUT'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

/** `mfaType` is always `APP_PUSH` when a second factor is required. */
export type BoursoAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH'>

/**
 * Contract the sidecar saw but Picsou does not import: shown by family and sub-family code only,
 * never by id. `subFamilyCode` is null when the bank sends none, or on a list stored before it.
 */
export interface CaisseEpargneUnsupportedContract {
  externalId: string
  familyCode: string
  subFamilyCode?: string | null
}

export type CaisseEpargneErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'KEYPAD_CHANGED'
  | 'KEYPAD_EXPIRED'
  | 'INVALID_POSITIONS'
  | 'APP_VALIDATION_TIMEOUT'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'INVALID_SESSION_STATE'
  | 'INTERNAL_ERROR'

/** Mirrors `CaisseEpargneSyncService.SessionStatusResponse`. */
export interface CaisseEpargneSessionStatus extends SidecarSyncTimes {
  isActive: boolean
  syncStatus: 'IDLE' | 'QUEUED' | 'RUNNING' | 'SUCCESS' | 'FAILED'
  lastSyncStartedAt: string | null
  lastSyncError: CaisseEpargneErrorCode | null
  unsupported: CaisseEpargneUnsupportedContract[]
  unsupportedCount: number
  /** An identifier is stored (encrypted): an empty one at initiate reuses it. Never the value. */
  remembered?: boolean
}

/**
 * The bank's virtual keypad for this login: 10 `data:image/png` images in the bank's DOM
 * order. The user reads and clicks his digits himself; only the clicked positions go back.
 */
export interface CaisseEpargneKeypad {
  images: string[]
  columns: number
}

export interface CaisseEpargneAuthInitResponse {
  processId: string
  keypad: CaisseEpargneKeypad
  /** Lifetime of the keypad step (90 s), not of the Sécur'Pass wait. */
  expiresInSeconds: number
}

/** The second factor is always Sécur'Pass: a human approves it on the phone. */
export interface CaisseEpargneAuthKeypadResponse {
  processId: string
  status: 'SECURPASS_PENDING'
}

export interface CaisseEpargneAuthCompleteResponse {
  connected: boolean
}

/** `bankSessionRevoked` is always false: only Picsou's stored copy is deleted. */
export interface CaisseEpargneDeleteResponse {
  removed: boolean
  bankSessionRevoked: boolean
  message: string
}

/**
 * Banque Populaire runs on the same BPCE platform as Caisse d'Epargne: same login,
 * keypad, Sécur'Pass, payloads and error codes. Only the login adds the regional bank.
 */
export type BanquePopulaireRegion =
  | 'ALSACE_LORRAINE_CHAMPAGNE'
  | 'AQUITAINE_CENTRE_ATLANTIQUE'
  | 'AUVERGNE_RHONE_ALPES'
  | 'BOURGOGNE_FRANCHE_COMTE'
  | 'BRED'
  | 'GRAND_OUEST'
  | 'MEDITERRANEE'
  | 'NORD'
  | 'OCCITANE'
  | 'RIVES_DE_PARIS'
  | 'SUD'
  | 'VAL_DE_FRANCE'
export type BanquePopulaireErrorCode = CaisseEpargneErrorCode
export type BanquePopulaireSessionStatus = CaisseEpargneSessionStatus
/** The BPCE platform's login and status payloads, shared by Caisse d'Epargne and Banque Populaire. */
export type BpceAuthInitResponse = CaisseEpargneAuthInitResponse
export type BpceSessionStatus = CaisseEpargneSessionStatus
export type BanquePopulaireAuthInitResponse = CaisseEpargneAuthInitResponse
export type BanquePopulaireAuthKeypadResponse = CaisseEpargneAuthKeypadResponse
export type BanquePopulaireAuthCompleteResponse = CaisseEpargneAuthCompleteResponse
export type BanquePopulaireDeleteResponse = CaisseEpargneDeleteResponse

// --- La Banque Postale ---

export type LbpErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'KEYPAD_CHANGED'
  | 'KEYPAD_EXPIRED'
  | 'INVALID_POSITIONS'
  | 'APP_VALIDATION_TIMEOUT'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'INVALID_SESSION_STATE'
  | 'INTERNAL_ERROR'

/** A product the sidecar saw but does not import: family code only, never the account id. */
export interface LbpUnsupportedProduct {
  externalId: string
  familyCode: string
}

/** Mirrors `LbpSyncService.SessionStatusResponse`. */
export interface LbpSessionStatus extends SidecarSyncTimes {
  isActive: boolean
  syncStatus: 'IDLE' | 'QUEUED' | 'RUNNING' | 'SUCCESS' | 'FAILED'
  lastSyncStartedAt: string | null
  lastSyncError: LbpErrorCode | null
  unsupported: LbpUnsupportedProduct[]
  unsupportedCount: number
  /** The identifier the user asked to remember, decrypted for the form. Never a password. */
  savedIdentifier: string | null
}

/**
 * The bank's shuffled keypad: ten digit labels in DOM order. The user clicks his
 * own digits and only the clicked positions go back, never the digits.
 */
export interface LbpKeypad {
  keys: string[]
  columns: number
}

export interface LbpAuthInitResponse {
  processId: string
  keypad: LbpKeypad
  /** Lifetime of the keypad step, not of the mobile-approval wait. */
  expiresInSeconds: number
}

/** The second factor is a notification in the bank's mobile app: a human approves it. */
export interface LbpAuthKeypadResponse {
  processId: string
  status: 'APPROVAL_PENDING'
}

export type LbpAuthCompleteResponse = LbpSessionStatus

/** `bankSessionRevoked` is always false: only Picsou's stored copy is deleted. */
export interface LbpDeleteResponse {
  removed: boolean
  bankSessionRevoked: boolean
  message: string
}

// --- BNP Paribas / Hello bank! ---

export type BnpBrand = 'bnp' | 'hellobank'

export type BnpErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'INVALID_OTP'
  | 'KEYPAD_CHANGED'
  | 'KEYPAD_EXPIRED'
  | 'INVALID_POSITIONS'
  | 'MFA_TYPE_UNSUPPORTED'
  | 'ACTION_REQUIRED'
  | 'RATE_LIMITED'
  | 'APP_VALIDATION_TIMEOUT'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'INVALID_SESSION_STATE'
  | 'INTERNAL_ERROR'

/** A product the sidecar saw but does not import: family code only, never the account id. */
export interface BnpUnsupportedProduct {
  externalId: string
  familyCode: string
}

/** Mirrors `BnpSyncService.SessionStatusResponse`. */
export interface BnpSessionStatus extends SidecarSyncTimes {
  isActive: boolean
  syncStatus: 'IDLE' | 'QUEUED' | 'RUNNING' | 'SUCCESS' | 'FAILED'
  lastSyncStartedAt: string | null
  lastSyncError: BnpErrorCode | null
  unsupported: BnpUnsupportedProduct[]
  unsupportedCount: number
  /** Present and true on Picsou Desktop where native OS WebView login is available. */
  webviewLoginSupported?: boolean
}

export interface BnpWebviewStartResponse {
  processId: string
  status: 'WAITING_LOGIN'
}

export interface BnpWebviewStatusResponse {
  status: 'WAITING_LOGIN' | 'FETCHING' | 'SYNCING' | 'DONE' | 'CANCELLED' | 'FAILED'
  errorCode?: BnpErrorCode
  session?: BnpSessionStatus
}

export interface BnpWebviewCancelResponse {
  cancelled: boolean
}

/**
 * The bank's shuffled keypad: the digit written on each of the ten keys, in the order the bank
 * shows them (row by row). The member clicks his own digits; only the clicked positions (0..9)
 * go back, never the digits.
 */
export interface BnpKeypad {
  keys: string[]
  columns: number
}

export interface BnpAuthInitResponse {
  processId: string
  keypad: BnpKeypad
  /** Lifetime of the keypad step, not of the second-factor wait. */
  expiresInSeconds: number
}

/** `CODE_REQUIRED`: an SMS code is typed in Picsou. `APPROVAL_PENDING`: approve in the bank's app. */
export interface BnpAuthKeypadResponse {
  processId: string
  status: 'APPROVAL_PENDING' | 'CODE_REQUIRED'
}

export type BnpAuthCompleteResponse = BnpSessionStatus

/** `bankSessionRevoked` is always false: only Picsou's stored copy is deleted. */
export interface BnpDeleteResponse {
  removed: boolean
  bankSessionRevoked: boolean
  message: string
}

export type DegiroSessionStatusValue = 'ACTIVE' | 'REAUTH_REQUIRED' | 'FAILED'

export interface DegiroSessionStatus {
  isActive: boolean
  /** `null` when no session has ever been stored for this member. */
  status: DegiroSessionStatusValue | null
  lastSyncedAt: string | null
}

/**
 * A discriminated union rather than `{ processId: string | null; totpRequired: boolean }`:
 * the /complete endpoint cannot work without a processId, so the TOTP branch must not
 * type-check with a null one. The no-TOTP branch keeps it nullable — the backend has
 * nothing useful to send there and the client never reads it.
 */
export type DegiroAuthInitResponse =
  | { totpRequired: true; processId: string }
  | { totpRequired: false; processId: string | null }

export type BourseDirectSessionStatus = SidecarSessionStatusOf<BourseDirectErrorCode, SessionExpiry>

export type BourseDirectErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'INVALID_OTP'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

export type BourseDirectAuthInitResponse = SidecarAuthInitResponse

export type FortuneoSessionStatus = SidecarSessionStatusOf<FortuneoErrorCode, SessionExpiry>

export type FortuneoErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'INVALID_OTP'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'INVESTOR_PROFILE_REQUIRED'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

export type FortuneoAuthInitResponse = SidecarAuthInitResponse

export type AmundiSessionStatus = SidecarSessionStatusOf<AmundiErrorCode>

export type AmundiErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'CAPTCHA_BLOCKED'
  | 'INVALID_OTP'
  | 'APP_VALIDATION_TIMEOUT'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

export type GroupamaEsSessionStatus = SidecarSessionStatusOf<
  GroupamaEsErrorCode, Pick<SidecarSessionStatus, 'legacyAccounts'>
>
export type GroupamaEsAuthInitResponse = SidecarAuthInitResponse<'SMS'>

export type GroupamaEsErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'INVALID_OTP'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'CAPTCHA_BLOCKED'
  | 'ACTION_REQUIRED'
  | 'MFA_TYPE_UNSUPPORTED'
  | 'SESSION_EXPIRED'
  | 'INVALID_SESSION_STATE'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

export type NatixisSessionStatus = SidecarSessionStatusOf<NatixisErrorCode>

export type NatixisErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'MFA_TYPE_UNSUPPORTED'
  | 'INVALID_OTP'
  | 'RATE_LIMITED'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

/** Natixis always asks for a code, typed from an SMS, a voice call or an e-mail. */
export type NatixisAuthInitResponse = SidecarAuthInitResponse<'SMS' | 'VOICE' | 'EMAIL'>

/** La Première Brique: one sign-in call, no second factor; the answer is the session status. */
export type PremiereBriqueSessionStatus = SidecarSessionStatusOf<PremiereBriqueErrorCode>

export type PremiereBriqueErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'SESSION_EXPIRED'
  | 'CAPTCHA_BLOCKED'
  | 'RATE_LIMITED'
  | 'INVALID_SESSION_STATE'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

export type CmesSessionStatus = SidecarSessionStatusOf<CmesErrorCode>

export type CmesErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'ACTION_REQUIRED'
  | 'MFA_TYPE_UNSUPPORTED'
  | 'INVALID_OTP'
  | 'APP_VALIDATION_TIMEOUT'
  | 'APP_VALIDATION_CANCELLED'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

/** `mfaType` is `APP_PUSH` for a mobile confirmation, `SMS` for a code to type. */
export type CmesAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>

/** The saver's site a CMES login is for: CIC Épargne Salariale runs the same platform on its own host. */
export type CmesBank = 'CREDIT_MUTUEL' | 'CIC'

interface CicReconnect {
  /** Credentials from the last login are stored, so a reconnect needs no typing. */
  canReconnect: boolean
}

export type CicSessionStatus = SidecarSessionStatusOf<CicErrorCode, CicReconnect>

export type CicErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'ACTION_REQUIRED'
  | 'MFA_TYPE_UNSUPPORTED'
  | 'INVALID_OTP'
  | 'APP_VALIDATION_TIMEOUT'
  | 'APP_VALIDATION_CANCELLED'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

/** `mfaType` is `APP_PUSH` for a mobile confirmation, `SMS` for a code to type. */
export type CicAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>

/** The site a login of the CIC connector is for: both banks run the same platform. */
export type CicBank = 'CIC' | 'CREDIT_MUTUEL'

/** `mfaType` is `APP_PUSH` when the user must approve in the Mon Épargne app, `SMS` otherwise. */
export type AmundiAuthInitResponse = SidecarAuthInitResponse<'APP_PUSH' | 'SMS'>

// --- American Express ---

/**
 * `autoReconnect` is present only where the remote browser exists (server/Docker, never the
 * desktop app): `true` once the member stored credentials so an expired session logs in again.
 * The login and password are never returned.
 */
export type AmexSessionStatus = SidecarSessionStatusOf<AmexErrorCode, { autoReconnect?: boolean }>

export type AmexErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'INVALID_OTP'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

export interface AmexWebviewStartResponse {
  processId: string
  status: 'WAITING_LOGIN'
  /** True when the login runs in a remote browser to show in the panel (Docker), absent on Desktop. */
  remoteView?: boolean
}

export interface AmexWebviewStatusResponse {
  status: 'WAITING_LOGIN' | 'FETCHING' | 'SYNCING' | 'DONE' | 'CANCELLED' | 'FAILED'
  errorCode?: AmexErrorCode
  session?: AmexSessionStatus
}

export interface AmexWebviewCancelResponse {
  cancelled: boolean
}

export type SofidyErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'MFA_INVALID'
  | 'FIRST_VISIT_PENDING'
  | 'EMAIL_UNREACHABLE'
  | 'ACCOUNT_INACTIVE'
  | 'RATE_LIMITED'
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

export type SofidySessionStatus = SidecarSessionStatusOf<SofidyErrorCode>

/**
 * Sofidy always asks for a six-digit code by e-mail, so `mfaRequired` is
 * effectively always true. It is kept because a portal that stopped asking would
 * then work without a change here. No push variant: `mfaType` is null today.
 */
export type SofidyAuthInitResponse = SidecarAuthInitResponse<'EMAIL'>

/** The codes the Louve Invest endpoints attach to a failure. */
export type LouveErrorCode =
  | 'AUTH_ATTEMPT_EXPIRED'
  | 'SESSION_EXPIRED'
  | 'INVALID_SESSION_STATE'
  | 'RATE_LIMITED'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'INVALID_DATA'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INTERNAL_ERROR'

/**
 * Shaped like `WiseConnectionStatus`: `connected` once a token set is stored. `REAUTH_REQUIRED`
 * means Louve refused the grant and only a new consent helps; `PENDING`, a first consent not
 * given yet.
 */
export interface LouveConnectionStatus {
  connected: boolean
  status: 'PENDING' | 'CONNECTED' | 'ERROR' | 'REAUTH_REQUIRED' | null
  lastSyncedAt: string | null
}

/** Louve's consent page, where the browser goes next. */
export interface LouveStartResponse {
  authorizeUrl: string
}

/** What Louve appended to the callback URL, posted back as is. */
export interface LouveCallback {
  code: string
  state: string
  iss: string
}

export type CorumErrorCode =
  | 'INVALID_CREDENTIALS'
  | 'SESSION_EXPIRED'
  | 'MULTIPLE_CONTRACTS'
  | 'PORTFOLIO_INCOMPLETE'
  | 'UPSTREAM_FORMAT_CHANGED'
  | 'UPSTREAM_UNAVAILABLE'
  | 'INVALID_DATA'
  | 'INTERNAL_ERROR'

/**
 * `lifeAmbiguousCount`: CORUM Life contracts the last successful sync wrote nowhere, because
 * a manual "CORUM Life" account could not be adopted (several, or holdings typed by hand).
 * `credentialsRemembered`: the member ticked "remember" at login, so an expired session logs in
 * again by itself.
 */
export type CorumSessionStatus = SidecarSessionStatusOf<
  CorumErrorCode,
  { lifeAmbiguousCount: number; credentialsRemembered: boolean }
>

/**
 * CORUM needs no second factor, so its `authenticate` response is the session
 * status itself. It is shaped as an auth-init result with `mfaRequired: false`
 * so the shared sidecar panel drives it exactly like the providers that do.
 */
export interface CorumAuthInitResponse {
  processId: null
  mfaRequired: false
  mfaType: null
}

export interface FinaryAccountPreview {
  finaryId: string
  finaryName: string
  finaryInstitution: string
  finaryCategory: string
  suggestedType: AccountType
  currentBalance: number
  nativeCurrency: string
  transactionCount: number
}

export interface FinaryPreviewResponse {
  accounts: FinaryAccountPreview[]
  existingPicsouAccounts: Account[]
  totalTransactionCount: number
  fileToken: string
  autoMapped?: boolean
  suggestedMappings?: FinaryAccountMapping[]
}

export interface FinaryConnectionStatus {
  connected: boolean
  sessionId: number | null
  status: string | null
  lastSyncedAt: string | null
  maskedEmail: string | null
}

export interface NewAccountDetails {
  name: string
  type: AccountType
  provider?: string
  currency: string
  color?: string
}

export interface FinaryAccountMapping {
  finaryId: string
  finaryName: string
  finaryCategory: string
  action: FinaryMappingAction
  targetAccountId?: number
  newAccount?: NewAccountDetails
}

export interface FinaryImportRequest {
  mappings: FinaryAccountMapping[]
  fileToken: string
}

export interface ImportedAccountSummary {
  id: number
  name: string
  type: AccountType
  currentBalance: number
  color: string
}

export interface FinaryImportResultResponse {
  accountsCreated: number
  accountsMapped: number
  accountsSkipped: number
  snapshotsCreated: number
  transactionsImported: number
  importedAccounts: ImportedAccountSummary[]
}

export interface FinaryAutoSyncResponse {
  status: 'OK' | 'NEEDS_MAPPING' | 'TOTP_REQUIRED' | 'NOT_CONNECTED'
  accountsSynced: number
  newAccountCount: number
}

export interface PeerLoanLink {
  kind: 'LENDING' | 'REPAYMENT'
  accountId: number
  accountName: string
}

export interface Transaction {
  id: number
  date: string
  description: string
  amount: number
  type: string | null
  /** The bank's own free-text category, kept from the import; not the Budget's category. */
  category: string | null
  categoryId?: number | null
  /** The Budget category's name, sent with `categoryId`. */
  categoryName?: string | null
  nativeCurrency: string
  isManual: boolean
  /** Omitted from the JSON for a plain cash movement (`non_null`). */
  txType?: 'DEPOSIT' | 'WITHDRAWAL' | 'BUY' | 'SELL' | 'DIVIDEND' | 'FEE' | 'INTEREST' | null
  ticker: string | null
  name: string | null
  quantity: number | null
  pricePerUnit: number | null
  /** Clean merchant name derived offline from the raw bank fields (null until enriched). */
  merchantLabel?: string | null
  /** Matched brand id from the offline knowledge base, or null. */
  merchantBrandId?: number | null
  /** Account the transaction belongs to (populated by cross-account endpoints). */
  accountId?: number | null
  accountName?: string | null
  /** Per-trade broker fees folded into the PMP cost basis (null when none recorded). */
  fees: number | null
  /**
   * Shown on its account only, excluded from the budget: a CORUM Life contract operation, an
   * investment wrapper's internal move, or an immediate-debit card's purchase (#667).
   */
  budgetNeutral: boolean
  /** The peer loan this row belongs to, if any: hides the link actions, links to the loan. */
  peerLoanLink?: PeerLoanLink | null
}

export interface TransactionRequest {
  date: string          // ISO date "YYYY-MM-DD"
  description: string
  amount: number        // signed: positive=deposit, negative=withdrawal
  txType: 'DEPOSIT' | 'WITHDRAWAL' | 'BUY' | 'SELL' | 'DIVIDEND' | 'FEE' | 'INTEREST' | null
  ticker?: string
  name?: string
  quantity?: number
  pricePerUnit?: number
  currency?: string
  categoryId?: number
  fees?: number         // per-trade fees, folded into the PMP cost basis
}

// ─── Budget & Cashflow module (mirrors com.picsou.dto.*) ─────────────────────

/** Drives cashflow/envelope/allocation behaviour. Transfers feed only allocation. */
export type CategoryKind = 'INCOME' | 'EXPENSE' | 'TRANSFER'
export type RuleMatchType = 'COUNTERPARTY' | 'KEYWORD' | 'KEYWORDS_ALL' | 'KEYWORDS_ANY'
export type RuleSource = 'USER' | 'AUTO'
export type RecurringCadence = 'WEEKLY' | 'BIWEEKLY' | 'MONTHLY' | 'QUARTERLY' | 'YEARLY'
export type RecurringStatus = 'SUGGESTED' | 'CONFIRMED' | 'IGNORED'
/** Computed (never stored) urgency of a series' next due date — drives the late / due-soon badges. */
export type RecurringRuntimeStatus = 'STALE' | 'LATE' | 'DUE_SOON' | 'SCHEDULED'
/** The kind of change surfaced in the recurring "what changed" activity feed. */
export type AssetClass = 'CURRENT' | 'SAVINGS' | 'INVESTMENT' | 'OTHER'
export type CashflowPeriod = 'CYCLE' | 'YTD'

export interface Category {
  id: number
  name: string
  kind: CategoryKind
  color: string | null
  icon: string | null
  isDefault: boolean
  archived: boolean
  sortOrder: number
  /** Parent category id, or null for a top-level category (one level of nesting only). */
  parentId: number | null
}

export interface CategoryRequest {
  name: string
  kind: CategoryKind
  color?: string
  icon?: string
  sortOrder?: number
  /** Attach as a sub-category of this parent (must share kind, be a root). null/omit = top-level. */
  parentId?: number | null
}

export interface CategorizationRule {
  id: number
  matchType: RuleMatchType
  pattern: string
  categoryId: number
  categoryName: string
  priority: number
  source: RuleSource
}

export interface CategorizationRuleRequest {
  matchType: RuleMatchType
  pattern: string
  categoryId: number
  priority?: number
}

/** Assign a category to a transaction, optionally learning a rule from it. */
export interface CategorizeRequest {
  /** `null` puts the operation back among the ones to categorize (the undo of a first choice). */
  categoryId: number | null
  createRule: boolean
  /** Explicit rule pattern from RuleDialog (KEYWORDS_ALL/KEYWORDS_ANY). When set, ruleMatchType must also be set. */
  rulePattern?: string
  /** Match type for the explicit rule pattern. */
  ruleMatchType?: RuleMatchType
  /** Cherry-pick: if non-empty, retro-apply the rule only to these transaction ids. */
  applyToTransactionIds?: number[]
}

export interface RulePreviewRequest {
  matchType: RuleMatchType
  pattern: string
}

export interface RulePreviewTransaction {
  id: number
  date: string
  label: string
  amount: number
  nativeCurrency: string
  currentCategoryName: string | null
}

export interface RulePreviewResponse {
  matchCount: number
  transactions: RulePreviewTransaction[]
}

/** A transaction still missing a managed category (the "to categorize" inbox). */
export interface UncategorizedTransaction {
  id: number
  date: string
  description: string
  amount: number
  type: string | null
  category: string | null
  nativeCurrency: string
  createdAt: string
  isManual: boolean
  txType: 'DEPOSIT' | 'WITHDRAWAL' | 'BUY' | 'SELL' | 'DIVIDEND' | 'FEE' | 'INTEREST' | null
  ticker: string | null
  quantity: number | null
  pricePerUnit: number | null
  categoryId: number | null
  categoryName: string | null
  counterparty: string | null
  /** Clean merchant name derived offline from the raw bank fields (null until enriched). */
  merchantLabel: string | null
  /** Matched brand id from the offline knowledge base, or null. */
  merchantBrandId: number | null
  /** AI-proposed category id pending the member's confirmation, or null when there is no suggestion. */
  aiSuggestedCategoryId: number | null
  /** Self-reported confidence (0–100) attached to the AI suggestion, or null. */
  aiConfidence: number | null
}

/** A monthly envelope with its current-cycle progress (computed on read). */
export interface Budget {
  id: number
  categoryId: number
  categoryName: string
  categoryKind: CategoryKind
  categoryColor: string | null
  categoryIcon: string | null
  monthlyLimit: number
  spent: number
  remaining: number
  percent: number
  overBudget: boolean
  /** True when the category is a parent — `spent` then covers its whole subtree. */
  rollup: boolean
  cycleStart: string
  cycleEnd: string
}

export interface BudgetRequest {
  categoryId: number
  monthlyLimit: number
}

/** How an AI category suggestion is applied. Mirrors the backend AiCategorizationMode enum. */
export type AiCategorizationMode = 'SUGGEST' | 'AUTO_HIGH_CONFIDENCE' | 'AUTO_ALL'

export interface BudgetSettings {
  cycleStartDay: number
  logoFetchEnabled: boolean
  /**
   * An AI provider is configured, so "categorize with AI" is offered. There is no switch: the job
   * runs only when the member asks for it.
   */
  aiAvailable: boolean
  /** How an AI suggestion is applied: suggest-only / auto on high confidence / auto-all. */
  aiMode: AiCategorizationMode
  /** Sensitivity gate (0–100) for AUTO_HIGH_CONFIDENCE. */
  aiConfidenceThreshold: number
  currentCycleStart: string
  currentCycleEnd: string
}

export interface BudgetSettingsRequest {
  cycleStartDay: number
  logoFetchEnabled: boolean
  aiMode: AiCategorizationMode
  aiConfidenceThreshold: number
}

/** Live status of an async AI categorization job. */
export interface AiJobStatus {
  running: boolean
  total: number
  processed: number
  applied: number
  suggested: number
  done: boolean
  error: string | null
}

/**
 * A pocket/vault/wallet found during a Revolut discovery pass, held server-side until
 * confirmed. `type` mirrors `AccountType` but Revolut only ever discovers checking/savings.
 * `parentExternalId` groups pockets/vaults under their parent wallet.
 */
export interface DiscoveredRevolutAccount {
  externalId: string
  name: string
  type: 'CHECKING' | 'SAVINGS'
  currency: string
  balance: number
  parentExternalId: string | null
  alreadyImported: boolean
  transactionCount: number
}

/**
 * Live progress of a background bank sync job (Revolut now, Trade Republic later).
 * `phase` is a provider-specific string (see `RevolutSyncPhase` on the backend) — the
 * frontend maps it to an i18n key. `discovered` is only populated once `done` for a
 * Revolut sync that requires account selection; empty otherwise.
 */
export interface SyncProgress {
  running: boolean
  phase: string | null
  elapsedSeconds: number | null
  remainingSeconds: number | null
  accountsFound: number | null
  done: boolean
  error: string | null
  /** Stable code for `error` when the UI translates it (e.g. `HUMAN_VERIFICATION_REQUIRED`). */
  errorCode: string | null
  discovered: DiscoveredRevolutAccount[]
}

export interface CashflowBucket {
  start: string
  end: string
  label: string
  income: number
  expense: number   // positive magnitude
  net: number
}

export interface CashflowResponse {
  period: CashflowPeriod
  from: string
  to: string
  income: number
  expense: number   // positive magnitude
  net: number
  series: CashflowBucket[]
}

/**
 * Sankey node role — drives colour/position. HUB, UNSPENT, SHORTFALL, TRANSFER_IN and
 * TRANSFER_OUT are synthetic. SAVINGS (right) / WITHDRAWAL (left) are one node per
 * savings/investment account whose transfers netted in / out over the period; TRANSFER_OUT/IN
 * are money sent to / received from accounts Picsou does not see.
 */
export type FlowNodeType =
  | 'INCOME'
  | 'HUB'
  | 'EXPENSE'
  | 'SAVINGS'
  | 'WITHDRAWAL'
  | 'TRANSFER_IN'
  | 'TRANSFER_OUT'
  | 'UNSPENT'
  | 'SHORTFALL'

/**
 * One node in the income→budget→expense Sankey. `key` is `cat:<id>` for a real category,
 * `acct:<id>` for a savings/investment account, sink or withdrawal source (carries the account's name/colour), or a
 * `__…__` sentinel for a synthetic node (hub, "other income", unspent, shortfall,
 * uncategorized, rolled-up tail). Synthetic nodes carry `label`/`color` null and are
 * labelled/coloured on the frontend.
 */
export interface FlowNode {
  key: string
  label: string | null
  color: string | null
  type: FlowNodeType
  /** Only on account (`SAVINGS`/`WITHDRAWAL`) nodes: SAVINGS or INVESTMENT; the UI prefixes the name with it. */
  assetClass?: AssetClass | null
}

/** A weighted edge: indices into the response's `nodes` array. */
export interface FlowLink {
  source: number
  target: number
  value: number
}

export interface CashflowFlowResponse {
  period: CashflowPeriod
  from: string
  to: string
  income: number
  expense: number   // positive magnitude
  net: number
  saved: number     // net moved into savings/investment accounts (sum of positive per-account nets)
  withdrawn: number // net taken out of savings/investment accounts (sum of negative per-account nets, positive magnitude)
  transferredOut: number // net sent to accounts not linked in Picsou (>= 0, mutually exclusive with transferredIn)
  transferredIn: number  // net received from accounts not linked in Picsou (>= 0)
  nodes: FlowNode[]
  links: FlowLink[]
}

/**
 * One row of the ranked expense breakdown. `categoryId`/`slug`/`name` null = uncategorized.
 * Rows are always leaf-scoped (no double-counting); `parent*` lets the client group a subtree.
 * `parentId` null = a root category or the uncategorized bucket.
 */
export interface CategorySpend {
  categoryId: number | null
  slug: string | null
  name: string | null
  color: string | null
  icon: string | null
  amount: number    // positive magnitude
  count: number
  share: number     // fraction of totalExpense, 0..1 (4 decimals)
  parentId: number | null
  parentName: string | null
  parentColor: string | null
}

export interface SpendingByCategoryResponse {
  period: CashflowPeriod
  from: string
  to: string
  totalExpense: number
  categories: CategorySpend[]
}

/** Per-child rollup shown above the transaction list when drilling a parent. `total` signed. */
export interface ChildSpend {
  categoryId: number
  name: string
  color: string | null
  icon: string | null
  total: number     // signed sum
  count: number
}

/**
 * A single category's transactions over the period (the spending drill page). When the
 * category is a parent, `total`/`count`/`transactions` span its whole subtree and `children`
 * carries the per-child rollup; for a leaf category `children` is empty.
 */
export interface SpendingDetailResponse {
  categoryId: number
  slug: string | null
  name: string
  color: string | null
  icon: string | null
  period: CashflowPeriod
  from: string
  to: string
  total: number     // signed sum
  count: number
  transactions: Transaction[]
  children: ChildSpend[]
}

export interface AllocationStock {
  assetClass: AssetClass
  amount: number
  percent: number
}

export interface AllocationContribution {
  accountId: number
  accountName: string
  assetClass: AssetClass
  color: string | null
  amount: number
}

export interface AllocationResponse {
  period: CashflowPeriod
  from: string
  to: string
  totalStock: number
  stock: AllocationStock[]
  totalContributions: number
  contributions: AllocationContribution[]
}

export interface RecurringSeries {
  id: number
  label: string
  counterparty: string | null
  expectedAmount: number   // signed
  cadence: RecurringCadence
  status: RecurringStatus
  nextDueDate: string | null
  lastSeenDate: string | null
  categoryId: number | null
  categoryName: string | null
  categoryColor: string | null
  categoryIcon: string | null
  // ── Detection v2 (M3) ──
  confidence: number | null          // 0–1; null for a manually-declared series
  amountMin: number | null           // observed amount envelope (signed)
  amountMax: number | null
  variable: boolean                  // amount legitimately drifts each period (e.g. a utility bill)
  previousAmount: number | null      // expected amount before the last price step
  priceChangedAt: string | null      // ISO date the expected amount last moved
  autoConfirmed: boolean             // confirmed silently by the detector, not the user
  runtimeStatus: RecurringRuntimeStatus
}

export interface RecurringSeriesRequest {
  label: string
  counterparty?: string
  expectedAmount: number
  cadence: RecurringCadence
  nextDueDate?: string
  categoryId?: number
}

export interface RecurringOccurrence {
  seriesId: number
  label: string
  counterparty: string | null
  expectedAmount: number
  dueDate: string
  categoryId: number | null
  categoryName: string | null
  categoryColor: string | null
  categoryIcon: string | null
  rewardPoints?: number
  creditCardPayment?: boolean
}

export interface AiCallLog {
  id: number
  createdAt: string
  memberId: number | null
  transactionId: number | null
  merchantLabel: string | null
  batchId: string | null
  provider: string
  model: string | null
  prompt: string | null
  response: string | null
  /** Omitted from the JSON when the provider reported no usage (`non_null`). */
  promptTokens?: number | null
  completionTokens?: number | null
  totalTokens?: number | null
  latencyMs: number | null
  status: string
  error: string | null
  chosenSlug: string | null
  confidence: number | null
  applied: boolean
}

export interface AiCallLogPage {
  items: AiCallLog[]
  total: number
  totalTokens: number
}

// --- CSV transaction import (two-phase wizard) ---

export interface CsvDialectDto {
  delimiter: string
  decimal: 'DOT' | 'COMMA'
  dateFormat: string
}

export interface ColumnMappingDto {
  date: number | null
  side: number | null
  tickerOrIsin: number | null
  name: number | null
  quantity: number | null
  unitPrice: number | null
  fees: number | null
  currency: number | null
  amount: number | null
  description: number | null
  debit: number | null
  credit: number | null
}

/** Picked by the account type: trades on an investment account, cash lines everywhere else. */
export type TransactionImportMode = 'TRADES' | 'CASH'

export interface TransactionImportPreviewResponse {
  fileToken: string
  detectedColumns: string[]
  sampleRows: string[][]
  totalRows: number
  hasHeaderRow: boolean
  dialect: CsvDialectDto
  suggestedMapping: ColumnMappingDto
  mode: TransactionImportMode
}

export interface TransactionImportRequest {
  fileToken: string
  mapping: ColumnMappingDto
  dialect: CsvDialectDto
  hasHeaderRow: boolean
  feesIncludedInAmount: boolean
  sideValueMap?: Record<string, string>
  invertSign: boolean
}

export interface ImportRowError {
  rowNumber: number
  message: string
}

export interface TransactionImportResultResponse {
  imported: number
  skipped: number
  errors: ImportRowError[]
  /** Cash lines the account already held, left out: not errors, not in `skipped`. */
  duplicates: number
}

// --- Crowdfunding loans (La Première Brique) ---

/** One loan of a crowdfunding account. Every figure is gross of tax. */
export interface CrowdfundingLoan {
  id: number
  provider: string
  product: string
  name: string
  /** The platform's own wording, shown as it is; absent for a platform without statuses. */
  status?: string
  /** The ticker of the account line this loan is (`LPB-OPERATION-…`), to tie the two together. */
  ticker?: string
  ratePercent?: number
  collectedOn?: string
  maturityOn?: string
  investedEur: number
  capitalRepaidEur: number
  remainingEur: number
  /** Interest received, bonus and penalty included: the total, never to be added to. */
  interestEur: number
  /** Parts of `interestEur`, for detail only. */
  bonusEur: number
  penaltyEur: number
  /** Equals `interestEur`. */
  gainEur: number
  /** Gain over the invested amount; absent when nothing was invested. */
  gainPercent?: number
  /** On a repaid loan only: repaid capital + interest − invested. */
  realizedEur?: number
  repaid: boolean
  late: boolean
  /** Our state of the loan, from the platform's: running, late or finished. */
  state?: 'ONGOING' | 'LATE' | 'FINISHED'
  /** The loan's details are older than the account's last import (read on `lastSyncedAt`). */
  stale?: boolean
  /** On a late loan: the oldest unpaid instalment's due date, else the first extended one's. */
  lateSince?: string
  /** On a late loan: how many past instalments with an amount are unpaid. */
  overdueCount?: number
  nextDueOn?: string
  lastSyncedAt: string
  /**
   * A loan entered by hand, still running: the interest accrued since its last paid instalment,
   * up to today. Shown on its page only, never part of the account's value.
   */
  accruedInterestEur?: number
}

/** A loan entered by hand in a crowdfunding account no connector imports into. */
export interface ManualLoanRequest {
  name: string
  investedEur: number
  ratePercent: number
  startOn: string
  maturityOn: string
  /** At maturity; a monthly instalment of capital and interest; or monthly interest, the capital at maturity. */
  repayment: 'BULLET' | 'MONTHLY' | 'MONTHLY_INTEREST'
  bonusEur?: number | null
}

/** One instalment of a loan's schedule, paid or scheduled. Amounts are gross. */
export interface CrowdfundingInstalment {
  number?: number
  /** The platform's own wording, shown as it is. */
  status: string
  paid: boolean
  /** Scheduled and past its due date. */
  overdue: boolean
  dueOn?: string
  paidOn?: string
  amountEur?: number
  capitalOwedBeforeEur?: number
  capitalEur?: number
  /** Bonus and penalty included, as on a loan. */
  interestEur?: number
  bonusEur?: number
  penaltyEur?: number
  /** Falls in an extension of the loan. */
  extended: boolean
}

export interface CrowdfundingLoanDetail extends CrowdfundingLoan {
  /** The whole schedule, by due date. */
  instalments: CrowdfundingInstalment[]
}

export interface UpcomingCrowdfundingInstalment extends CrowdfundingInstalment {
  loanId: number
  name: string
  product: string
}

/** What an account's loans paid back in one month: capital, and gross gains (interest, bonus, penalty). */
export interface LoanRepaymentMonth {
  /** `YYYY-MM`; only the months with a payment are listed. */
  month: string
  /** The capital paid back that month: the known parts only when `capitalPartial`. */
  capitalEur: number
  /** The gross gains of the month: the known parts only when `gainPartial`. */
  gainEur: number
  /** A paid line of the month gave no capital (sent by the API; absent reads as known). */
  capitalPartial?: boolean
  /** A paid line of the month gave no interest, bonus nor penalty (`interestEur` unknown). */
  gainPartial?: boolean
}

// --- Realized P&L (closed positions) ---

/** A line without a price over days the account's history would otherwise have drawn. */
export interface HistoryGap {
  ticker: string
  name?: string
  from: string
  to: string
}

export interface RealizedLot {
  ticker: string
  name: string | null
  date: string
  quantity: number
  avgCost: number
  proceeds: number
  realized: number
}

export interface TickerRealized {
  ticker: string
  name: string | null
  realized: number
  quantitySold: number
  proceeds: number
  costBasis: number
  warning: boolean
}

export interface RealizedPnlResponse {
  currency: string
  realizedTotal: number
  byTicker: TickerRealized[]
  lots: RealizedLot[]
}

// --- Analysis: the investment pyramid ---

export type WealthTier = 'SAFETY_NET' | 'REAL_ESTATE' | 'EQUITY' | 'CRYPTO' | 'ALTERNATIVE'

export interface TierAccount {
  accountId: number
  name: string
  color: string
  valueEur: number
  grossValueEur?: number
}

/** Only the four investment tiers appear; the cushion is measured in euros, not as a share. */
export interface WealthTierLine {
  tier: Exclude<WealthTier, 'SAFETY_NET'>
  valueEur: number
  actualPercent: number
  targetPercent: number
  /** What the target percentage is worth today — a gap in euros is actionable, points are not. */
  targetEur: number
  gapPercent: number
  accounts: TierAccount[]
}

export interface SafetyNetLine {
  /** Savings passbooks only — a current account is not an emergency fund. */
  valueEur: number
  /** Current-account money: reported so it is visible, scored nowhere. */
  dailyCashEur: number
  /** null until the member states their monthly expenses. */
  targetEur: number | null
  coverage: number | null
  excessEur: number
  known: boolean
  score: number | null
}

export interface WealthScore {
  /** Null when neither sub-score could be computed — nothing to allocate and no stated expenses. */
  global: number | null
  /** Null when nothing is allocatable. Having no allocation is not a perfect allocation. */
  allocation: number | null
  misplacedPercent: number
  cryptoPenalty: number
  leverageBonus: number
  cryptoTopTenShare: number | null
  loanToValue: number | null
}

/**
 * An observation about the portfolio's shape that holds whatever the member's targets say.
 *
 * The score measures conformity to self-chosen targets, so it cannot question the targets. These
 * come from the portfolio alone and cannot be silenced by editing one.
 */
export interface WealthAlert {
  code: 'SINGLE_ASSET_CONCENTRATION' | 'EMPTY_TIER' | 'CUSHION_OVERFUNDED'
  label: string | null
  valueEur: number
  percent: number
}

export interface WealthPyramid {
  totalAssetsEur: number
  allocatableEur: number
  safetyNet: SafetyNetLine
  tiers: WealthTierLine[]
  score: WealthScore
  alerts: WealthAlert[]
}

export interface AllocationTargets {
  monthlyEssentialExpenses: number | null
  safetyNetMonths: number
  realEstatePct: number
  equityPct: number
  cryptoPct: number
  alternativePct: number
}

export type AllocationTargetsRequest = AllocationTargets

export interface EssentialExpenseEstimate {
  estimate: number | null
  monthsObserved: number
  excludedTransferCount: number
}

// --- Analysis: sector and geographic diversification ---

/**
 * What a country breakdown is measuring. An ETF's countries are look-through *exposure*; a
 * directly held share contributes its *domicile*. Once both are present the bar mixes two
 * different quantities, and says so.
 */
export type DiversificationBasis = 'EXPOSURE' | 'MIXED'

export type UnclassifiedReason =
  | 'NO_PROFILE'
  | 'LOOKUP_FAILED'
  | 'NO_DATA'
  | 'INCOMPLETE_COMPOSITION'

/** One position's unclassified contribution on a single diversification axis. */
export interface AxisUnclassifiedItem {
  ticker: string
  isin?: string | null
  name: string | null
  accountId?: number | null
  accountName?: string | null
  totalValueEur: number
  unclassifiedValueEur: number
  unclassifiedPercent: number
  reason: UnclassifiedReason
}

export interface DiversificationBreakdown {
  score: number
  effectiveCount: number
  targetCount: number
  basis: DiversificationBasis
  /**
   * What this axis alone could place. Not the same as the other axis's: a share often has a
   * known sector and no domicile, and a fund may disclose its countries far more completely than
   * its sectors. The top-level coveragePercent reports the more generous of the two.
   */
  classifiedValueEur: number
  unclassifiedValueEur?: number
  coveragePercent: number
  slices: DiversificationSlice[]
  unclassified?: AxisUnclassifiedItem[]
}

/**
 * One bar of a breakdown, with the holdings behind it.
 *
 * Distinct from WeightedSlice, which is shared with the single-security insight modal where a
 * contributor means nothing.
 */
export interface DiversificationSlice {
  label: string
  percent: number
  valueEur: number
  contributors: SliceContributor[]
  /** The real number of holdings, which exceeds contributors.length once the tail is folded. */
  contributorCount: number
}

/** One holding's share of one slice — why "France" is 8.4 %. */
export interface SliceContributor {
  /** Null on the folded tail of small contributors, rendered as "and N others". */
  ticker: string | null
  valueEur: number
  sharePercent: number
}

/** Every security appearing as a contributor, once, so slices need not repeat its name. */
export interface DiversificationSecurity {
  ticker: string
  name: string | null
  accountId: number | null
  valueEur: number
}

/** A holding a breakdown could not fully place, with what the editor needs to fix it. */
export interface UnclassifiedLine {
  ticker: string
  isin?: string | null
  name: string | null
  /** An owned account holding it — the write is account-scoped because ownership authorises it. */
  accountId?: number | null
  accountName?: string | null
  valueEur: number
  sectorMissing: boolean
  countryMissing: boolean
  /** False means no provider lookup has run yet, so a refresh may still fix it on its own. */
  profileLooked: boolean
}

export interface Diversification {
  totalValueEur: number
  classifiedValueEur: number
  unclassifiedValueEur: number
  coveragePercent: number
  unclassified: UnclassifiedLine[]
  sectors: DiversificationBreakdown
  countries: DiversificationBreakdown
  securities: DiversificationSecurity[]
}

export interface HoldingClassificationRequest {
  wealthTier: WealthTier | null
  sectorKey: string | null
  countryKey: string | null
}

/** The price a line follows when it has none of its own (#1034); no target: its own price. */
export interface PriceAliasResponse {
  ticker: string
  target?: string | null
  /** Whether the caller may change it: the account's owner. */
  editable: boolean
}

export interface HoldingClassificationResponse {
  ticker: string
  wealthTier: WealthTier | null
  sectorKey: string | null
  countryKey: string | null
}

/**
 * What the editor opens on. The member's override and the providers' guess are separate: a form
 * pre-filled with a guess cannot tell you whether you are confirming it or reading your own
 * earlier decision, and saving it would freeze the guess in place forever.
 */
export interface HoldingClassificationView {
  ticker: string
  wealthTier: WealthTier | null
  sectorKey: string | null
  countryKey: string | null
  inferredSectorKey: string | null
  inferredCountryKey: string | null
  /** The instrument whose price the line follows, when the inferred sector comes from its profile. */
  inferredSectorFrom?: string | null
  /** The same for the inferred country. */
  inferredCountryFrom?: string | null
  profileLooked: boolean
}

export interface SecurityProfileRefresh {
  queuedTickers: number
  alreadyRunning: boolean
}

// --- Member profile (personal + fiscal context) ---

export type HouseholdStatus = 'SINGLE' | 'COUPLE'
export type RiskProfile = 'PRUDENT' | 'BALANCED' | 'DYNAMIC' | 'AGGRESSIVE'

/**
 * Every field is nullable and stays that way: null means "never stated", which is not the same
 * as zero. The API omits nulls, so read these with `== null`, never `=== null`.
 */
export interface MemberProfile {
  birthDate: string | null
  /** Derived server-side from `birthDate`, so it cannot go stale in a cache. */
  age: number | null
  marginalTaxRate: number | null
  householdStatus: HouseholdStatus | null
  taxHouseholdParts: number | null
  dependents: number | null
  /** Gross: the figure a payslip states. Fiscal context; nothing is computed from it. */
  annualGrossIncome: number | null
  /** The payslip's "net à payer avant impôt" — after contributions, before withholding. */
  monthlyNetBeforeTax: number | null
  /** Taux de prélèvement à la source, in percent. */
  withholdingTaxRate: number | null
  /**
   * What reaches the account: `monthlyNetBeforeTax × (1 − withholdingTaxRate)`, derived
   * server-side. **Null unless both inputs are stated** — a blank rate means "not said", not
   * zero, so the savings rate is withheld rather than built on a guess.
   */
  monthlyNetIncome: number | null
  monthlySavingsCapacity: number | null
  targetRetirementAge: number | null
  riskProfile: RiskProfile | null
}

/** A full replacement: a null field clears what was stored. */
export type MemberProfileRequest = Omit<MemberProfile, 'age' | 'monthlyNetIncome'>

/** `GET /telemetry/config`. `dsn` is null unless telemetry is effectively enabled. */
export interface TelemetryConfig {
  available: boolean
  consent: TelemetryConsent
  enabled: boolean
  dsn: string | null
  environment: string
  release: string
}

/** Instance-wide telemetry consent. `UNSET` = never asked, treated as disabled. */
export type TelemetryConsent = 'ENABLED' | 'DISABLED' | 'UNSET'

export interface TelemetrySettings {
  /** A DSN is configured on the server; without one telemetry is inert everywhere. */
  available: boolean
  consent: TelemetryConsent
}
