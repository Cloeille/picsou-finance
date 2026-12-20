import { describe, expect, it } from 'vitest'
import de from '@/i18n/locales/de.json'
import en from '@/i18n/locales/en.json'
import es from '@/i18n/locales/es.json'
import fr from '@/i18n/locales/fr.json'
import { EMPTY_DRAFT, parseDraft, parseEuros, parseShock, parseWhole, type Assumptions } from './simulation'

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

  it('accepts a non-negative amount with either decimal separator, empty falling back', () => {
    expect(parseEuros('', 800)).toBe(800)
    expect(parseEuros('100', 0)).toBe(100)
    expect(parseEuros('12,50', 0)).toBe(12.5)
    expect(parseEuros('12.50', 0)).toBe(12.5)
    expect(parseEuros(' 1200 ', 0)).toBe(1200)
    expect(parseEuros('12.500,50', 0)).toBe(12500.5)
    expect(parseEuros('0', 800)).toBe(0)
  })

  it('rejects an amount with trailing garbage or a negative one', () => {
    expect(parseEuros('100abc', 0)).toBeNull()
    expect(parseEuros('1e3', 0)).toBeNull()
    expect(parseEuros('1,2,3x', 0)).toBeNull()
    expect(parseEuros('abc', 0)).toBeNull()
    expect(parseEuros('-10', 0)).toBeNull()
    expect(parseEuros('-', 0)).toBeNull()
  })

  it('rejects repeated or doubled separators that no grouping explains', () => {
    for (const raw of ['1,2,3', '1.2.3', '1..2', '1,,2', '12,50,5', '1.000,500.5', '1,23,456', '1.0000.000']) {
      expect(parseEuros(raw, 0), raw).toBeNull()
    }
  })

  it('keeps the decimal and thousands groupings parseAmount reads', () => {
    expect(parseEuros('12.5', 0)).toBe(12.5)
    expect(parseEuros('1.000.000', 0)).toBe(1000000)
    expect(parseEuros('1,000,000', 0)).toBe(1000000)
    expect(parseEuros('12,500.50', 0)).toBe(12500.5)
    expect(parseEuros('12,', 0)).toBe(12)
  })
})

describe('custom scenario messages', () => {
  // Each field now says what is wrong with it under itself, so the bounds live in the field's own
  // message rather than in one sentence for the whole form.
  it.each([['de', de], ['en', en], ['es', es], ['fr', fr]])(
    'the %s field messages state the bounds they enforce',
    (_lang, locale) => {
      const { monthsInvalid, shockInvalid } = locale.analysis.simulation.custom
      expect(monthsInvalid).toContain('120')
      expect(monthsInvalid).toMatch(/\b0\b/)
      expect(shockInvalid).toMatch(/[-\u2212]100/)
      expect(shockInvalid).toContain('+200')
    },
  )
})
