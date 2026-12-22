import { describe, expect, it } from 'vitest'
import type { Account, GoalProgress, WealthPyramid } from '@/types/api'
import { PRESETS, PRESET_GROUPS, addMonths, classOfAccountType, inflationErosion, monthsToReach, simulate, type Assumptions } from './simulation'

const TODAY = '2026-12-01'

// Synthetic holdings: 10 000 cushion + 2 000 cash, a 100 000 PEA, a 250 000 flat carrying a
// 150 000 mortgage (the tier is net: 100 000), 20 000 of crypto and 5 000 of gold.
const pyramid: WealthPyramid = {
  totalAssetsEur: 237000,
  allocatableEur: 225000,
  safetyNet: { valueEur: 10000, dailyCashEur: 2000, targetEur: null, coverage: null, excessEur: 0, known: false, score: null },
  tiers: [
    {
      tier: 'REAL_ESTATE', valueEur: 100000, actualPercent: 44.44, targetPercent: 30, targetEur: 0, gapPercent: 0,
      accounts: [{ accountId: 8, name: 'Flat', color: '#000', valueEur: 250000 }],
    },
    {
      tier: 'EQUITY', valueEur: 100000, actualPercent: 44.44, targetPercent: 50, targetEur: 0, gapPercent: 0,
      accounts: [{ accountId: 2, name: 'PEA', color: '#000', valueEur: 100000 }],
    },
    {
      tier: 'CRYPTO', valueEur: 20000, actualPercent: 8.89, targetPercent: 10, targetEur: 0, gapPercent: 0,
      accounts: [{ accountId: 3, name: 'Wallet', color: '#000', valueEur: 20000 }],
    },
    {
      tier: 'ALTERNATIVE', valueEur: 5000, actualPercent: 2.22, targetPercent: 10, targetEur: 0, gapPercent: 0,
      accounts: [{ accountId: 7, name: 'Gold', color: '#000', valueEur: 5000 }],
    },
  ],
  score: { global: null, allocation: null, misplacedPercent: 0, cryptoPenalty: 0, leverageBonus: 0, cryptoTopTenShare: null, loanToValue: null },
  alerts: [],
}

const assumptions: Assumptions = { annualReturnPercent: 0, monthlySavingsEur: 1000, monthlyExpensesEur: 2000 }

function goal(overrides: Partial<GoalProgress>): GoalProgress {
  return {
    id: 1, name: 'House deposit', type: 'SAVINGS_TARGET', createdAt: '2026-01-01T00:00:00Z', historyStartMonth: null,
    accounts: [], currentTotal: 0, targetAmount: null, deadline: null, percentComplete: null, monthlyNeeded: null,
    avgMonthlyContribution: null, surplus: null, monthsLeft: 0, isOnTrack: true, monthlyAmount: null,
    expectedReturn: null, startDate: null, endDate: null, allocations: [],
    ...overrides,
  }
}

function account(id: number, type: Account['type'], currentBalanceEur: number): Account {
  return { id, type, currentBalanceEur } as Account
}

describe('simulate', () => {
  it('shocks the full property price even when the pyramid reports equity per account', () => {
    const home = {
      ...pyramid.tiers[0],
      valueEur: 30000,
      accounts: [{ accountId: 8, name: 'Home', color: '#000', valueEur: 30000, grossValueEur: 300000 }],
    }
    const result = simulate(
      { ...pyramid, tiers: [home], totalAssetsEur: 42000, allocatableEur: 30000 },
      [],
      { shocks: { REAL_ESTATE: -20 }, incomeLossMonths: 0 },
      assumptions,
      TODAY,
    )
    expect(result.byClass.find(c => c.cls === 'REAL_ESTATE')).toMatchObject({ beforeEur: 30000, afterEur: -30000 })
    expect(result.byAccount.find(a => a.kind === 'propertyDebt')).toMatchObject({ beforeEur: -270000, afterEur: -270000 })
    expect(result.byAccount.find(a => a.accountId === 8)).toMatchObject({ beforeEur: 300000, afterEur: 240000 })
    expect(result.recoveryMonths).toBe(60)
  })

  it('splits a preset equity crash by class and by account from the current exposure', () => {
    const crash = PRESETS.find((p) => p.id === 'equity35')!.scenario
    const result = simulate(pyramid, [], crash, assumptions, TODAY)

    expect(result.beforeEur).toBe(237000)
    expect(result.afterEur).toBe(202000)
    expect(result.byClass.find((c) => c.cls === 'EQUITY')).toEqual({ cls: 'EQUITY', beforeEur: 100000, afterEur: 65000 })
    expect(result.byClass.find((c) => c.cls === 'REAL_ESTATE')).toEqual({ cls: 'REAL_ESTATE', beforeEur: 100000, afterEur: 100000 })
    expect(result.byAccount.find((a) => a.accountId === 2)).toMatchObject({ beforeEur: 100000, afterEur: 65000 })
    expect(result.byAccount.find((a) => a.kind === 'propertyDebt')).toMatchObject({ beforeEur: -150000, afterEur: -150000 })
    // 35 000 to rebuild at 1 000 a month and no return.
    expect(result.recoveryMonths).toBe(35)
  })

  it('applies several custom shocks, the mortgage staying whole while the property falls', () => {
    const result = simulate(
      pyramid,
      [],
      { shocks: { EQUITY: -20, REAL_ESTATE: -10, CRYPTO: -50, ALTERNATIVE: 10, CASH: -5 }, incomeLossMonths: 3 },
      assumptions,
      TODAY,
    )

    // Equity -20 000, property -25 000 on the gross 250 000, crypto -10 000, gold +500, cash -600,
    // and three months of 2 000 expenses with no income.
    expect(result.byClass).toEqual([
      { cls: 'CASH', beforeEur: 12000, afterEur: 11400 },
      { cls: 'REAL_ESTATE', beforeEur: 100000, afterEur: 75000 },
      { cls: 'EQUITY', beforeEur: 100000, afterEur: 80000 },
      { cls: 'CRYPTO', beforeEur: 20000, afterEur: 10000 },
      { cls: 'ALTERNATIVE', beforeEur: 5000, afterEur: 5500 },
    ])
    expect(result.incomeLossEur).toBe(6000)
    expect(result.afterEur).toBe(175900)
    // 61 100 to rebuild: three paused months, then 62 months of 1 000.
    expect(result.recoveryMonths).toBe(65)
  })

  it('lists the expenses paid without income in the account breakdown, so its rows add up to the total', () => {
    const result = simulate(pyramid, [], PRESETS.find((p) => p.id === 'incomeLoss')!.scenario, assumptions, TODAY)

    expect(result.afterEur).toBe(225000)
    expect(result.byAccount.find((a) => a.kind === 'incomeLoss')).toEqual({
      kind: 'incomeLoss', accountId: null, name: null, beforeEur: 0, afterEur: -12000,
    })
    expect(result.byAccount.reduce((sum, a) => sum + a.afterEur, 0)).toBe(225000)
    expect(result.byAccount.reduce((sum, a) => sum + a.beforeEur, 0)).toBe(237000)
  })

  it('moves each savings goal date by what the shock takes from its accounts', () => {
    const goals = [
      goal({ id: 1, name: 'Equity goal', accounts: [account(2, 'PEA', 100000)], currentTotal: 100000, targetAmount: 120000, avgMonthlyContribution: 1000 }),
      goal({ id: 2, name: 'Cash goal', accounts: [account(11, 'LIVRET_A', 10000)], currentTotal: 10000, targetAmount: 16000, avgMonthlyContribution: 500 }),
      goal({ id: 3, name: 'Plan', type: 'RECURRING_INVESTMENT', monthlyAmount: 200 }),
    ]
    const result = simulate(pyramid, goals, { shocks: { EQUITY: -20 }, incomeLossMonths: 2 }, assumptions, TODAY)

    expect(result.goals).toEqual([
      // 20 000 left at 1 000 a month: 20 months; after the fall, 40 000 left plus two paused months.
      { goalId: 1, name: 'Equity goal', reached: false, beforeMonth: '2028-08', afterMonth: '2030-06', slipMonths: 22 },
      // Cash is not shocked: only the two months without income delay it.
      { goalId: 2, name: 'Cash goal', reached: false, beforeMonth: '2027-12', afterMonth: '2028-02', slipMonths: 2 },
    ])
  })

  it('shocks a goal account the pyramid does not list by its type, at the member share', () => {
    const hiddenWallet = { ...account(40, 'CRYPTO', 10000), sharePercent: 50 }
    const jointLivret = { ...account(41, 'LIVRET_A', 8000), sharePercent: 50 }
    const goals = [
      goal({ id: 4, accounts: [hiddenWallet], currentTotal: 5000, targetAmount: 6000, avgMonthlyContribution: 500 }),
      goal({ id: 5, accounts: [jointLivret], currentTotal: 4000, targetAmount: 5000, avgMonthlyContribution: 500 }),
    ]
    const result = simulate(pyramid, goals, { shocks: { CRYPTO: -40, CASH: -25 }, incomeLossMonths: 0 }, assumptions, TODAY)

    // Wallet: 2 000 lost on the member's 5 000; livret: 1 000 lost on the member's 4 000.
    expect(result.goals.map((g) => g.slipMonths)).toEqual([4, 2])
  })

  it('tells a goal already reached from one due this month', () => {
    // Over its target today, then 10 000 below it after the fall: due again in 10 months.
    const goals = [goal({ accounts: [account(2, 'PEA', 100000)], currentTotal: 100000, targetAmount: 90000, avgMonthlyContribution: 1000 })]
    const result = simulate(pyramid, goals, { shocks: { EQUITY: -20 }, incomeLossMonths: 0 }, assumptions, TODAY)

    expect(result.goals[0]).toMatchObject({ reached: true, beforeMonth: TODAY.slice(0, 7), slipMonths: 10 })
  })

  it('reports a goal with no pace as unreachable rather than inventing a date', () => {
    const goals = [goal({ accounts: [account(2, 'PEA', 100000)], currentTotal: 100000, targetAmount: 120000, avgMonthlyContribution: null })]
    const result = simulate(pyramid, goals, { shocks: { EQUITY: -20 }, incomeLossMonths: 0 }, assumptions, TODAY)

    expect(result.goals[0]).toMatchObject({ beforeMonth: null, afterMonth: null, slipMonths: null })
  })

  it('never mutates its inputs', () => {
    const snapshot = JSON.stringify(pyramid)
    simulate(pyramid, [], PRESETS[0].scenario, assumptions, TODAY)
    expect(JSON.stringify(pyramid)).toBe(snapshot)
  })
})

describe('preset groups', () => {
  it('lists every preset in exactly one group, so none drops out of the scenario list', () => {
    const grouped = PRESET_GROUPS.flatMap((group) => group.presets)
    expect([...grouped].sort()).toEqual(PRESETS.map((p) => p.id).sort())
    expect(new Set(grouped).size).toBe(grouped.length)
  })
})

describe('helpers', () => {
  it('shocks a crowdfunding contract as an alternative asset, not as real estate', () => {
    expect(classOfAccountType('CROWDFUNDING')).toBe('ALTERNATIVE')
  })

  it('compounds the assumed return monthly', () => {
    expect(monthsToReach(100, 100, 0, 5)).toBe(0)
    expect(monthsToReach(1000, 1100, 0, 12)).toBe(11)
    expect(monthsToReach(0, 1, 0, 0)).toBeNull()
    // Ten additions of 0.1 sum to 0.9999999999999999: the target is reached, not a month later.
    expect(monthsToReach(0, 1, 0.1, 0)).toBe(10)
    // A real one-cent shortfall still counts as not reached.
    expect(monthsToReach(0, 1, 0.099, 0)).toBe(11)
  })

  it('counts calendar months from today', () => {
    expect(addMonths('2026-12-01', 1)).toBe('2027-01')
    expect(addMonths('2026-12-31', 0)).toBe('2026-12')
  })

  it('turns years of inflation into a real loss on cash', () => {
    expect(inflationErosion(6, 3)).toBe(-16.04)
  })
})
