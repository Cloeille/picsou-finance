import { describe, expect, it } from 'vitest'
import type { TFunction } from 'i18next'
import { makeMoneyFormatter } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'
import type { PeerLoansOverview, RealEstatePropertyLine, RealEstateSummary, ScpiPaperLine } from '@/types/api'
import { gainFact, realEstateFacts, receivableFacts } from './summary-facts'

// The key, then what was interpolated: enough to see which text and which figure were picked.
const t = ((key: string, opts?: Record<string, unknown>) =>
  opts?.pct != null ? `${key}(${String(opts.pct)})` : key) as unknown as TFunction
const money = makeMoneyFormatter({ hidden: false, locale: localeFromLanguage('fr') })
const shown = (value: number) => money.amount(value)

const line = (costBasis: number, unrealizedGain: number) => ({ costBasis, unrealizedGain }) as RealEstatePropertyLine

function summary(overrides: Partial<RealEstateSummary> = {}): RealEstateSummary {
  return {
    grossValue: 412000,
    outstandingDebt: 168400,
    netValue: 243600,
    costBasis: 368800,
    unrealizedGain: 43200,
    unrealizedGainPercent: 11.71,
    loanToValue: 40.87,
    monthlyRentalIncome: 0,
    properties: [line(368800, 43200)],
    paperGross: 8800,
    paperDebt: 0,
    paperNet: 8800,
    paper: [],
    ...overrides,
  }
}

describe('realEstateFacts', () => {
  it('gives what is owed with its share of the whole value, what is left, and the gain', () => {
    const { facts, footnote } = realEstateFacts(summary(), t, money)

    expect(facts.map((fact) => fact.id)).toEqual(['debt', 'equity', 'gain'])
    const [debt, equity, gain] = facts
    expect(debt.label).toBe('accounts.stillOwed')
    expect(debt.value).toBe(shown(168400))
    // 168 400 on 420 800 of buildings and shares together: the total the card shows above.
    expect(debt.detail?.replace(/\s/g, ' ')).toMatch(/^property\.summary\.debtShare\(40 ?%\)$/)
    expect(equity.value).toBe(shown(252400))
    expect(gain.value).toBe(`+${shown(43200)}`)
    expect(gain.percent?.replace(/\s/g, ' ')).toMatch(/^\+11[.,]7 ?%$/)
    expect(gain.help?.content).toBe('property.summary.gainHelp')
    expect(footnote).toBeUndefined()
  })

  it('counts a loan on shares in a property company with the buildings', () => {
    const [debt, equity] = realEstateFacts(summary({ paperDebt: 4000, paperNet: 4800 }), t, money).facts

    expect(debt.value).toBe(shown(172400))
    expect(equity.value).toBe(shown(248400))
  })

  it('says nothing of debt or equity once no loan is left: both would be the total', () => {
    const { facts } = realEstateFacts(summary({ outstandingDebt: 0, netValue: 412000 }), t, money)

    expect(facts.map((fact) => fact.id)).toEqual(['gain'])
  })

  it('leaves a property without a purchase price out of the gain, and states none without any', () => {
    // The server counts the whole value of the second one as gain: 43 200 + 200 000.
    const mixed = summary({ properties: [line(368800, 43200), line(0, 200000)], unrealizedGain: 243200 })
    const gain = realEstateFacts(mixed, t, money).facts.find((fact) => fact.id === 'gain')!
    expect(gain.value).toBe(`+${shown(43200)}`)
    expect(gain.percent?.replace(/\s/g, ' ')).toMatch(/^\+11[.,]7 ?%$/)

    const none = summary({ properties: [line(0, 412000)] })
    expect(realEstateFacts(none, t, money).facts.some((fact) => fact.id === 'gain')).toBe(false)
  })

  it('adds the rent, and a caveat when a share has no withdrawal price', () => {
    const paper = [{ valuationStatus: 'PRICE_INCOMPLETE' } as ScpiPaperLine]
    const { facts, footnote } = realEstateFacts(summary({ monthlyRentalIncome: 900, paper }), t, money)

    expect(facts.at(-1)).toMatchObject({ id: 'rent', label: 'property.summary.monthlyRent', value: shown(900) })
    expect(footnote).toBe('scpi.summary.incomplete')
  })
})

describe('gainFact', () => {
  it('signs a gain, and calls a negative one a loss without a second minus', () => {
    expect(gainFact({ amount: 120, percent: 12 }, t, money)).toMatchObject({
      label: 'accounts.unrealisedGain',
      value: `+${shown(120)}`,
      sign: 120,
    })
    const loss = gainFact({ amount: -300, percent: null }, t, money)
    expect(loss).toMatchObject({ label: 'accounts.unrealisedLoss', value: shown(-300), percent: undefined })
    expect(loss.value).not.toMatch(/^\+/)
  })
})

describe('receivableFacts', () => {
  const overview = (interestAccrued: number) => ({ interestAccrued }) as PeerLoansOverview

  it('gives the interest relatives owe on top of the capital, and nothing when there is none', () => {
    expect(receivableFacts(overview(14.48), t, money)).toEqual([
      expect.objectContaining({ id: 'interest', value: shown(14.48) }),
    ])
    expect(receivableFacts(overview(0), t, money)).toEqual([])
  })
})
