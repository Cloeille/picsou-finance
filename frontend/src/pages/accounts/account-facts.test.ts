import { describe, expect, it } from 'vitest'
import type { TFunction } from 'i18next'
import { makeMoneyFormatter } from '@/lib/money'
import { localeFromLanguage } from '@/lib/utils'
import { cardFacts, investmentFacts, monthFlowFacts, nativeBalanceFact } from './account-facts'

// The key, then what was interpolated: enough to see which text and which value were picked.
const t = ((key: string, opts?: Record<string, unknown>) =>
  opts ? `${key}(${Object.values(opts).map(String).join(',')})` : key) as unknown as TFunction
const locale = localeFromLanguage('fr')
const money = makeMoneyFormatter({ hidden: false, locale })

describe('nativeBalanceFact', () => {
  it('says what the bank holds in its own currency, with its ticker, and nothing for the reference one', () => {
    expect(nativeBalanceFact({ currency: 'EUR', currentBalance: 10, ticker: null }, 'EUR', t, money)).toEqual([])
    const [fact] = nativeBalanceFact({ currency: 'USD', currentBalance: 1200, ticker: 'BTC' }, 'EUR', t, money)
    expect(fact.label).toBe('accounts.inCurrency(USD)')
    expect(fact.value).toBe(`${money.amount(1200, 'USD')} (BTC)`)
  })
})

describe('monthFlowFacts', () => {
  it("names the month and formats both sums in the account's own currency, neither coloured", () => {
    const facts = monthFlowFacts({ month: '2026-12-01', incoming: 2500, outgoing: 100 }, 'décembre', 'USD', t, money)
    expect(facts.map((f) => [f.id, f.label, f.value, f.sign])).toEqual([
      ['incoming', 'accounts.monthIncoming(décembre)', money.amount(2500, 'USD'), undefined],
      ['outgoing', 'accounts.monthOutgoing(décembre)', money.amount(100, 'USD'), undefined],
    ])
  })
})

describe('investmentFacts', () => {
  const account = { type: 'PEA' as const, isManual: false, isInsurerContract: false, cashBalance: null }

  it('gives the gain since the money went in, then what went in', () => {
    const facts = investmentFacts(account, { invested: 8000, gain: 2000 }, t, money)
    expect(facts.map((f) => f.id)).toEqual(['gain', 'invested'])
    expect(facts[0].percent).toMatch(/^\+25[,.]0/)
    expect(facts[1].value).toBe(money.amount(8000))
  })

  it('claims no gain without a basis, and names a PER euro fund as such', () => {
    const facts = investmentFacts({ ...account, type: 'PER', cashBalance: 300 }, null, t, money)
    expect(facts.map((f) => [f.id, f.label])).toEqual([['cash', 'accounts.perEuroFundBalance']])
  })
})

describe('cardFacts', () => {
  const card = { cardNature: 'DEFERRED_DEBIT' as const, paymentDueAmount: 120, paymentDueDate: '2026-12-28', rewardPoints: 48250 }

  it('reads a statement still to come as an amount due', () => {
    const facts = cardFacts(card, '2026-12-16', locale, t, money)
    expect(facts.map((f) => f.label)).toEqual([
      'accounts.amex.amountDue',
      'accounts.amex.dueDate',
      'accounts.cardNature.label',
      'accounts.amex.miles',
    ])
  })

  it('reads a deferred-debit statement whose day has come as the last one, debited', () => {
    const facts = cardFacts(card, '2026-12-28', locale, t, money)
    expect(facts.slice(0, 2).map((f) => f.label)).toEqual(['accounts.amex.lastStatement', 'accounts.amex.debitedOn'])
  })

  it('masks the miles with the amounts', () => {
    const hidden = makeMoneyFormatter({ hidden: true, locale })
    const miles = cardFacts(card, '2026-12-16', locale, t, hidden).find((f) => f.id === 'miles')
    expect(miles?.value).not.toMatch(/\d/)
  })
})
