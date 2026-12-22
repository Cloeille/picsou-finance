import type { AccountType, GoalProgress, WealthPyramid } from '@/types/api'
import { parseAmount } from '@/lib/utils'

/** The classes a shock applies to: the pyramid's tiers, the cushion and current accounts as cash. */
export type ShockClass = 'EQUITY' | 'REAL_ESTATE' | 'CRYPTO' | 'ALTERNATIVE' | 'CASH'

export const SHOCK_CLASSES: readonly ShockClass[] = ['EQUITY', 'REAL_ESTATE', 'CRYPTO', 'ALTERNATIVE', 'CASH']

export interface Scenario {
  /** Percent change per class (-30 is a 30 % fall). A missing class does not move. */
  shocks: Partial<Record<ShockClass, number>>
  /** Months without income: savings stop and expenses are paid out of the wealth. */
  incomeLossMonths: number
}

/** Shown next to the result, never hidden: every figure below follows from these. */
export interface Assumptions {
  annualReturnPercent: number
  monthlySavingsEur: number
  monthlyExpensesEur: number
}

export interface ClassImpact {
  cls: ShockClass
  beforeEur: number
  afterEur: number
}

export type AccountRowKind = 'account' | 'cash' | 'propertyDebt' | 'incomeLoss'

export interface AccountImpact {
  kind: AccountRowKind
  accountId: number | null
  name: string | null
  beforeEur: number
  afterEur: number
}

export interface GoalImpact {
  goalId: number
  name: string
  /** Already at its target today: `beforeMonth` is then this month, not a date the goal is due. */
  reached: boolean
  /** `yyyy-MM`, or null when the goal cannot be reached at its current pace. */
  beforeMonth: string | null
  afterMonth: string | null
  slipMonths: number | null
}

export interface SimulationResult {
  beforeEur: number
  afterEur: number
  /** Expenses paid during the months without income. */
  incomeLossEur: number
  byClass: ClassImpact[]
  byAccount: AccountImpact[]
  /** Months until the wealth is back to its level before the shock; null beyond MAX_MONTHS. */
  recoveryMonths: number | null
  goals: GoalImpact[]
}

export const MAX_MONTHS = 600

/** Half a cent: a sum of monthly additions can land a hair under its target in floating point. */
const REACHED_TOLERANCE_EUR = 0.005

export interface Preset {
  id: string
  scenario: Scenario
}

/** Real value lost by money that earns nothing while prices rise `annualPercent` a year. */
export function inflationErosion(annualPercent: number, years: number): number {
  return round2((1 / Math.pow(1 + annualPercent / 100, years) - 1) * 100)
}

// ponytail: fixed historical-style vectors, a per-region shock needs the diversification payload.
export const PRESETS: readonly Preset[] = [
  { id: 'equity20', scenario: { shocks: { EQUITY: -20 }, incomeLossMonths: 0 } },
  { id: 'equity35', scenario: { shocks: { EQUITY: -35 }, incomeLossMonths: 0 } },
  { id: 'equity50', scenario: { shocks: { EQUITY: -50 }, incomeLossMonths: 0 } },
  { id: 'like2008', scenario: { shocks: { EQUITY: -50, REAL_ESTATE: -15, CRYPTO: -70 }, incomeLossMonths: 0 } },
  { id: 'like2020', scenario: { shocks: { EQUITY: -34, CRYPTO: -50 }, incomeLossMonths: 0 } },
  { id: 'risingRates', scenario: { shocks: { EQUITY: -10, REAL_ESTATE: -15 }, incomeLossMonths: 0 } },
  { id: 'inflation', scenario: { shocks: { CASH: inflationErosion(6, 3) }, incomeLossMonths: 0 } },
  { id: 'cryptoCrash', scenario: { shocks: { CRYPTO: -75 }, incomeLossMonths: 0 } },
  { id: 'incomeLoss', scenario: { shocks: {}, incomeLossMonths: 6 } },
]

/**
 * The class of an account the pyramid does not list (hidden, or a pocket), as `WealthTier.of` in
 * backend-rs/src/ledger/model.rs. Null for what a shock does not move (loans, cards, peer loans).
 */
export function classOfAccountType(type: AccountType): ShockClass | null {
  switch (type) {
    case 'CHECKING': case 'SAVINGS': case 'LEP': case 'LIVRET_A': case 'LDDS': case 'LIVRET_JEUNE': case 'PEL': case 'CEL':
      return 'CASH'
    case 'REAL_ESTATE': case 'SCPI':
      return 'REAL_ESTATE'
    case 'PEA': case 'COMPTE_TITRES': case 'EMPLOYEE_SAVINGS': case 'ASSURANCE_VIE': case 'PER': case 'BROKERAGE':
      return 'EQUITY'
    case 'CRYPTO':
      return 'CRYPTO'
    case 'PRECIOUS_METALS': case 'CROWDFUNDING': case 'OTHER':
      return 'ALTERNATIVE'
    default:
      return null
  }
}

/**
 * How the scenario list groups the presets. Every preset must sit in one group, or it would vanish
 * from the list: a test checks it, so a preset added to `PRESETS` cannot be forgotten here.
 */
export const PRESET_GROUPS: readonly { id: 'markets' | 'pastCrises' | 'economy'; presets: readonly string[] }[] = [
  { id: 'markets', presets: ['equity20', 'equity35', 'equity50', 'cryptoCrash'] },
  { id: 'pastCrises', presets: ['like2008', 'like2020'] },
  { id: 'economy', presets: ['risingRates', 'inflation', 'incomeLoss'] },
]

export const MAX_INCOME_LOSS_MONTHS = 120

/** A shock typed by the member, in percent: empty is no shock, null is invalid (below −100 or above +200). */
export function parseShock(raw: string): number | null {
  const trimmed = raw.trim().replace(',', '.')
  if (trimmed === '') return 0
  if (!/^[-+]?\d+(?:\.\d*)?$/.test(trimmed)) return null
  const value = Number(trimmed)
  return value < -100 || value > 200 ? null : value
}

/** A whole, non-negative number up to `max`: empty is 0, anything else is null. */
export function parseWhole(raw: string, max: number): number | null {
  const trimmed = raw.trim()
  if (trimmed === '') return 0
  if (!/^\d+$/.test(trimmed)) return null
  const value = Number(trimmed)
  return value > max ? null : value
}

/** What the member typed, kept as text so a half-typed "-1" is not rewritten under them. */
export interface CustomDraft {
  shocks: Record<ShockClass, string>
  incomeLossMonths: string
  monthlySavings: string
  monthlyExpenses: string
}

export const EMPTY_DRAFT: CustomDraft = {
  shocks: { EQUITY: '', REAL_ESTATE: '', CRYPTO: '', ALTERNATIVE: '', CASH: '' },
  incomeLossMonths: '',
  monthlySavings: '',
  monthlyExpenses: '',
}

/**
 * The amount syntaxes `parseAmount` reads without guessing, so "1,2,3" and "1..2" are not amounts:
 * digits with at most one decimal separator ("12,50"), one separator kind repeated between groups
 * of three ("1.000.000"), or one kind grouping the digits before the other as decimal ("12.500,50").
 */
const AMOUNT = /^(?:\d+(?:[.,]\d*)?|[1-9]\d{0,2}([.,])\d{3}(?:\1\d{3})+|[1-9]\d{0,2}(?:\.\d{3})+,\d*|[1-9]\d{0,2}(?:,\d{3})+\.\d*)$/

export function parseEuros(raw: string, fallback: number): number | null {
  if (raw.trim() === '') return fallback
  const trimmed = raw.trim()
  if (!AMOUNT.test(trimmed)) return null
  return parseAmount(trimmed)
}

export interface ParsedDraft {
  scenario: Scenario
  assumptions: Assumptions
}

/** Null while any field is invalid; empty fields fall back to no shock and to the detected figures. */
export function parseDraft(draft: CustomDraft, defaults: Assumptions): ParsedDraft | null {
  const shocks: Partial<Record<ShockClass, number>> = {}
  for (const cls of SHOCK_CLASSES) {
    const value = parseShock(draft.shocks[cls])
    if (value == null) return null
    if (value !== 0) shocks[cls] = value
  }
  const incomeLossMonths = parseWhole(draft.incomeLossMonths, MAX_INCOME_LOSS_MONTHS)
  const monthlySavingsEur = parseEuros(draft.monthlySavings, defaults.monthlySavingsEur)
  const monthlyExpensesEur = parseEuros(draft.monthlyExpenses, defaults.monthlyExpensesEur)
  if (incomeLossMonths == null || monthlySavingsEur == null || monthlyExpensesEur == null) return null
  return {
    scenario: { shocks, incomeLossMonths },
    assumptions: { ...defaults, monthlySavingsEur, monthlyExpensesEur },
  }
}

function round2(value: number): number {
  return Math.round(value * 100) / 100
}

function factor(scenario: Scenario, cls: ShockClass): number {
  return 1 + (scenario.shocks[cls] ?? 0) / 100
}

/** Months until `start` reaches `target`, saving `monthly` after `pausedMonths`, compounded monthly. */
export function monthsToReach(
  start: number,
  target: number,
  monthly: number,
  annualPercent: number,
  pausedMonths = 0,
): number | null {
  if (start >= target) return 0
  const rate = annualPercent === 0 ? 0 : Math.pow(1 + annualPercent / 100, 1 / 12) - 1
  let value = start
  for (let month = 1; month <= MAX_MONTHS; month++) {
    value = value * (1 + rate) + (month <= pausedMonths ? 0 : monthly)
    if (value >= target - REACHED_TOLERANCE_EUR) return month
  }
  return null
}

/** `today` is a `yyyy-MM-dd` string, passed in so no figure depends on the clock. */
export function addMonths(today: string, months: number): string {
  const [year, month] = today.split('-').map(Number)
  const index = year * 12 + (month - 1) + months
  return `${Math.floor(index / 12)}-${String((index % 12) + 1).padStart(2, '0')}`
}

export function simulate(
  pyramid: WealthPyramid,
  goals: readonly GoalProgress[],
  scenario: Scenario,
  assumptions: Assumptions,
  today: string,
): SimulationResult {
  const cashBefore = pyramid.safetyNet.valueEur + pyramid.safetyNet.dailyCashEur
  const byClass: ClassImpact[] = [{ cls: 'CASH', beforeEur: cashBefore, afterEur: cashBefore * factor(scenario, 'CASH') }]
  const accounts = new Map<number, AccountImpact>()
  let propertyDebt = 0

  for (const tier of pyramid.tiers) {
    const f = factor(scenario, tier.tier)
    let gross = 0
    for (const line of tier.accounts) {
      // Older responses already carry gross account values. New ones also expose equity.
      const exposure = line.grossValueEur ?? line.valueEur
      gross += exposure
      const row = accounts.get(line.accountId) ?? {
        kind: 'account', accountId: line.accountId, name: line.name, beforeEur: 0, afterEur: 0,
      }
      row.beforeEur += exposure
      row.afterEur += exposure * f
      accounts.set(line.accountId, row)
    }
    // The tier is net of the mortgage; the debt does not fall with the property.
    const debt = Math.max(0, round2(gross - tier.valueEur))
    if (tier.tier === 'REAL_ESTATE') propertyDebt = debt
    byClass.push({ cls: tier.tier, beforeEur: tier.valueEur, afterEur: gross * f - debt })
  }

  const byAccount: AccountImpact[] = [
    { kind: 'cash', accountId: null, name: null, beforeEur: cashBefore, afterEur: cashBefore * factor(scenario, 'CASH') },
    ...accounts.values(),
  ]
  if (propertyDebt > 0) {
    byAccount.push({ kind: 'propertyDebt', accountId: null, name: null, beforeEur: -propertyDebt, afterEur: -propertyDebt })
  }

  const incomeLossEur = round2(scenario.incomeLossMonths * assumptions.monthlyExpensesEur)
  if (incomeLossEur > 0) {
    byAccount.push({ kind: 'incomeLoss', accountId: null, name: null, beforeEur: 0, afterEur: -incomeLossEur })
  }
  const beforeEur = round2(byClass.reduce((sum, c) => sum + c.beforeEur, 0))
  const afterEur = round2(byClass.reduce((sum, c) => sum + c.afterEur, 0) - incomeLossEur)
  const recoveryMonths = monthsToReach(
    afterEur, beforeEur, assumptions.monthlySavingsEur, assumptions.annualReturnPercent, scenario.incomeLossMonths,
  )

  return {
    beforeEur,
    afterEur,
    incomeLossEur,
    byClass: byClass.map((c) => ({ ...c, afterEur: round2(c.afterEur) })),
    byAccount: byAccount.map((a) => ({ ...a, beforeEur: round2(a.beforeEur), afterEur: round2(a.afterEur) })),
    recoveryMonths,
    goals: goalImpacts(goals, accounts, scenario, today),
  }
}

/**
 * A savings goal keeps its observed pace (`avgMonthlyContribution`, no return) and loses what the
 * shock takes from its linked accounts; the months without income add no contribution.
 */
function goalImpacts(
  goals: readonly GoalProgress[],
  accounts: ReadonlyMap<number, AccountImpact>,
  scenario: Scenario,
  today: string,
): GoalImpact[] {
  const out: GoalImpact[] = []
  for (const goal of goals) {
    if (goal.type !== 'SAVINGS_TARGET' || goal.targetAmount == null) continue
    let loss = 0
    for (const account of goal.accounts) {
      const row = accounts.get(account.id)
      if (row) {
        loss += row.beforeEur - row.afterEur
        continue
      }
      // Not in the pyramid: shock it by its type, at the member's share like `currentTotal`.
      const cls = classOfAccountType(account.type)
      if (cls == null) continue
      const share = (account.sharePercent ?? 100) / 100
      loss += account.currentBalanceEur * share * -(scenario.shocks[cls] ?? 0) / 100
    }
    const pace = goal.avgMonthlyContribution ?? 0
    const before = monthsToReach(goal.currentTotal, goal.targetAmount, pace, 0)
    const after = monthsToReach(goal.currentTotal - loss, goal.targetAmount, pace, 0, scenario.incomeLossMonths)
    out.push({
      goalId: goal.id,
      name: goal.name,
      reached: before === 0,
      beforeMonth: before == null ? null : addMonths(today, before),
      afterMonth: after == null ? null : addMonths(today, after),
      slipMonths: before == null || after == null ? null : after - before,
    })
  }
  return out
}
