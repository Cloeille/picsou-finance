import { describe, expect, it } from 'vitest'
import { EMPTY_DRAFT, parseDraft, parseShock, parseWhole, type Assumptions } from './simulation'

const defaults: Assumptions = { annualReturnPercent: 5, monthlySavingsEur: 800, monthlyExpensesEur: 2500 }

describe('parseDraft', () => {
  it('turns the typed fields into a scenario, empty fields falling back to the detected figures', () => {
    const parsed = parseDraft(
      { ...EMPTY_DRAFT, shocks: { ...EMPTY_DRAFT.shocks, EQUITY: '-30', CASH: '-2,5' }, incomeLossMonths: '4', monthlySavings: '1200' },
      defaults,
    )

    expect(parsed).toEqual({
      scenario: { shocks: { EQUITY: -30, CASH: -2.5 }, incomeLossMonths: 4 },
      assumptions: { annualReturnPercent: 5, monthlySavingsEur: 1200, monthlyExpensesEur: 2500 },
    })
  })

  it('shows no result while a field is invalid', () => {
    expect(parseDraft({ ...EMPTY_DRAFT, shocks: { ...EMPTY_DRAFT.shocks, CRYPTO: '-120' } }, defaults)).toBeNull()
    expect(parseDraft({ ...EMPTY_DRAFT, incomeLossMonths: '2.5' }, defaults)).toBeNull()
    expect(parseDraft({ ...EMPTY_DRAFT, monthlyExpenses: '-10' }, defaults)).toBeNull()
  })
})

describe('field parsers', () => {
  it('bounds a shock between -100 % and +200 %', () => {
    expect(parseShock('')).toBe(0)
    expect(parseShock('-100')).toBe(-100)
    expect(parseShock('+15')).toBe(15)
    expect(parseShock('-')).toBeNull()
    expect(parseShock('201')).toBeNull()
  })

  it('accepts only whole months up to the maximum', () => {
    expect(parseWhole('', 120)).toBe(0)
    expect(parseWhole('12', 120)).toBe(12)
    expect(parseWhole('121', 120)).toBeNull()
    expect(parseWhole('-1', 120)).toBeNull()
  })
})
