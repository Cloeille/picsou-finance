import { describe, expect, it } from 'vitest'
import type { TFunction } from 'i18next'
import { makeMoneyFormatter } from '@/lib/money'
import { formatLocalDate, formatPercent, formatShare, localeFromLanguage } from '@/lib/utils'
import type { LoanSummary, PeerLoanDetail, RealEstatePropertyLine } from '@/types/api'
import { cardFacts, investmentFacts, loanFacts, monthFlowFacts, nativeBalanceFact, peerLoanFacts, propertyFacts } from './account-facts'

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
    const facts = monthFlowFacts({ month: '2026-12-01', totals: [{ currency: 'USD', incoming: 2500, outgoing: 100 }] }, 'décembre', t, money)
    expect(facts.map((f) => [f.id, f.label, f.value, f.sign])).toEqual([
      ['incoming', 'accounts.monthIncoming(décembre)', money.amount(2500, 'USD'), undefined],
      ['outgoing', 'accounts.monthOutgoing(décembre)', money.amount(100, 'USD'), undefined],
    ])
  })

  it('adds a line for another currency, only the way it moved', () => {
    const totals = [{ currency: 'EUR', incoming: 0, outgoing: 80.5 }, { currency: 'HUF', incoming: 0, outgoing: 5000 }]
    const facts = monthFlowFacts({ month: '2026-12-01', totals }, 'décembre', t, money)
    expect(facts.map((f) => [f.id, f.value])).toEqual([
      ['incoming', money.amount(0, 'EUR')],
      ['outgoing', money.amount(80.5, 'EUR')],
      ['outgoing-HUF', money.amount(5000, 'HUF')],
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
  const card = { currency: 'EUR', cardNature: 'DEFERRED_DEBIT' as const, paymentDueAmount: 120, paymentDueDate: '2026-12-28', rewardPoints: 48250 }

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

  it('gives the statement in the currency of the card', () => {
    const due = cardFacts({ ...card, currency: 'PLN' }, '2026-12-28', locale, t, money).find((f) => f.id === 'due')
    expect(due?.value).toBe(money.amount(120, 'PLN'))
    expect(due?.value).not.toBe(money.amount(120))
  })

  it('masks the miles with the amounts', () => {
    const hidden = makeMoneyFormatter({ hidden: true, locale })
    const miles = cardFacts(card, '2026-12-16', locale, t, hidden).find((f) => f.id === 'miles')
    expect(miles?.value).not.toMatch(/\d/)
  })
})

describe('propertyFacts', () => {
  const line: RealEstatePropertyLine = {
    accountId: 11, name: 'Maison', color: '#000000', propertyType: 'HOUSE', category: null, city: null,
    sharePercent: 100, grossValue: 412_000, outstandingDebt: 168_400, netValue: 243_600,
    costBasis: 368_800, unrealizedGain: 43_200, surfaceArea: 95, rentalIncome: null,
    valuationMode: 'ESTIMATED', lastValuedAt: null, lastConfidence: null, loans: [],
  }

  it('gives the gain over its cost, what is owed and what is left, never the value itself', () => {
    const { facts, footnote } = propertyFacts(line, t, money)
    expect(facts.map((f) => f.id)).toEqual(['gain', 'debt', 'equity'])
    expect(facts[0].percent).toMatch(/^\+11[,.]7/)
    expect(facts[1].detail).toMatch(/^property\.summary\.debtShare\(41/)
    expect(facts[2].value).toBe(money.amount(243_600))
    // The value is the figure above the facts: the gross value is not among them.
    expect(facts.map((f) => f.value)).not.toContain(money.amount(412_000))
    expect(footnote).toBeUndefined()
  })

  it('says what a co-owned share is worth, and that the figures are that share', () => {
    const { facts, footnote } = propertyFacts({ ...line, sharePercent: 50, grossValue: 206_000 }, t, money)
    expect(facts[0]).toMatchObject({ id: 'share', value: money.amount(206_000) })
    expect(footnote).toMatch(/^property\.details\.coOwnedNote\(50/)
  })

  it('claims no gain without a purchase price, and states the rent and nothing owed when free of loans', () => {
    const { facts } = propertyFacts({ ...line, costBasis: 0, outstandingDebt: 0, netValue: 412_000, rentalIncome: 1100 }, t, money)
    expect(facts.map((f) => f.id)).toEqual(['rent'])
  })

  it('waits for the summary rather than claiming nothing', () => {
    expect(propertyFacts(undefined, t, money)).toEqual({ facts: [] })
  })
})

describe('loanFacts', () => {
  const loan: LoanSummary = {
    totalInstallments: 240,
    paidInstallments: 40,
    remainingInstallments: 200,
    endDate: '2043-08-01',
    monthlyPayment: 1087.49,
    monthlyCapital: 636.73,
    monthlyInterest: 450.76,
    monthlyInsurance: 0,
    totalCost: 260_998.69,
    totalCapitalCost: 192_591.55,
    totalInterestCost: 68_407.14,
    totalInsuranceCost: 0,
    fileFees: 0,
    totalRepaid: 43_499.6,
    capitalRepaid: 24_191.55,
    interestRepaid: 19_308.05,
    insuranceRepaid: 0,
    remainingBalance: 168_400,
    capitalRepaidPct: 13,
  }
  const fact = (facts: { id: string }[], id: string) => facts.find((f) => f.id === id) as
    | { label: string; value: string; detail?: string; sign?: number }
    | undefined

  it('gives the payment, the end, what the loan still costs and the capital repaid, none of them coloured', () => {
    const { facts, footnote } = loanFacts(loan, null, locale, t, money)

    expect(facts.map((f) => f.id)).toEqual(['payment', 'end', 'remainingCost', 'repaid'])
    expect(fact(facts, 'payment')).toMatchObject({
      value: money.amount(1087.49),
      detail: `debt.facts.withInterest(${money.amount(450.76)})`,
    })
    expect(fact(facts, 'end')).toMatchObject({ value: 'août 2043', detail: 'debt.facts.paymentsLeft(200)' })
    // Interest and insurance not yet paid: 68 407,14 − 19 308,05.
    expect(fact(facts, 'remainingCost')?.value).toBe(money.amount(49_099.09))
    expect(fact(facts, 'repaid')).toMatchObject({
      value: money.amount(24_191.55),
      detail: `debt.facts.ofBorrowed(${formatPercent(13, { fractionDigits: 0 }, locale)})`,
    })
    expect(facts.every((f) => (f as { sign?: number }).sign == null)).toBe(true)
    expect(footnote).toBeUndefined()
  })

  it('names the insurance in the payment when the loan carries one, and nothing for an interest-free loan', () => {
    const insured = loanFacts({ ...loan, monthlyInsurance: 20 }, null, locale, t, money).facts
    expect(fact(insured, 'payment')?.detail).toBe(`debt.facts.withInterestAndInsurance(${money.amount(450.76)},${money.amount(20)})`)
    const free = loanFacts({ ...loan, monthlyInterest: 0 }, null, locale, t, money).facts
    expect(fact(free, 'payment')?.detail).toBeUndefined()
  })

  it('says a co-owned loan counts the share, and leaves out an end it does not know', () => {
    const { facts, footnote } = loanFacts({ ...loan, endDate: null }, 50, locale, t, money)
    expect(fact(facts, 'end')).toBeUndefined()
    expect(footnote).toBe(`debt.facts.coOwnedNote(${formatShare(50, locale)})`)
  })

  it('gives nothing without a schedule', () => {
    expect(loanFacts(undefined, null, locale, t, money)).toEqual({ facts: [] })
  })
})

describe('peerLoanFacts', () => {
  const loan: PeerLoanDetail = {
    accountId: 16,
    accountName: 'Jean',
    configured: true,
    principal: 2600,
    lentAt: '2026-02-01',
    expectedBack: '2027-02-01',
    principalRemaining: 1482.48,
    interestAccrued: 3.66,
    interestReceived: 32.48,
    principalRepaid: 1117.52,
    totalRepaid: 1150,
    writtenOff: 0,
    repaidPct: 43,
    installmentsBehind: 5,
    repayments: [],
    curve: [],
  }
  const fact = (facts: { id: string }[], id: string) => facts.find((f) => f.id === id) as
    | { label: string; value: string; detail?: string; sign?: number }
    | undefined

  it('gives what was lent and when, the capital back, the interest and the planned return, none of them coloured', () => {
    const { facts, footnote } = peerLoanFacts(loan, locale, t, money)

    expect(facts.map((f) => f.id)).toEqual(['lent', 'repaid', 'interest', 'back'])
    expect(fact(facts, 'lent')).toMatchObject({
      value: money.amount(2600),
      detail: `peerLoan.facts.lentOn(${formatLocalDate('2026-02-01', locale)})`,
    })
    expect(fact(facts, 'repaid')).toMatchObject({
      value: money.amount(1117.52),
      detail: `peerLoan.facts.ofLoan(${formatPercent(43, { fractionDigits: 0 }, locale)})`,
    })
    // Received and still running, the second named.
    expect(fact(facts, 'interest')).toMatchObject({
      value: money.amount(36.14),
      detail: `peerLoan.facts.interestToReceive(${money.amount(3.66)})`,
    })
    expect(fact(facts, 'back')).toMatchObject({ value: 'février 2027', detail: 'peerLoan.forecast.behind(5)' })
    expect(facts.every((f) => !('sign' in f))).toBe(true)
    expect(footnote).toBeUndefined()
  })

  it('says how the repayments keep to the plan only when there is one', () => {
    const ahead = peerLoanFacts({ ...loan, installmentsBehind: -2 }, locale, t, money).facts
    expect(fact(ahead, 'back')!.detail).toBe('peerLoan.forecast.ahead(2)')
    const onTrack = peerLoanFacts({ ...loan, installmentsBehind: 0 }, locale, t, money).facts
    expect(fact(onTrack, 'back')!.detail).toBe('peerLoan.forecast.onTrack')
    const noPlan = peerLoanFacts({ ...loan, installmentsBehind: null }, locale, t, money).facts
    expect(fact(noPlan, 'back')!.detail).toBeUndefined()
  })

  it('leaves out interest on an interest-free loan, and states nothing for one without terms', () => {
    const free = peerLoanFacts({ ...loan, interestAccrued: 0, interestReceived: 0 }, locale, t, money).facts
    expect(fact(free, 'interest')).toBeUndefined()
    expect(peerLoanFacts({ ...loan, configured: false }, locale, t, money)).toEqual({ facts: [] })
    expect(peerLoanFacts(undefined, locale, t, money)).toEqual({ facts: [] })
  })

  it('says why a closed loan is closed: written off, which deleting the write-off undoes, or repaid in full', () => {
    const writtenOff = peerLoanFacts({ ...loan, closedAt: '2026-11-21', writtenOff: 400, interestAccrued: 0 }, locale, t, money)
    expect(writtenOff.facts.map((f) => f.id)).toEqual(['lent', 'repaid', 'interest', 'writtenOff'])
    expect(fact(writtenOff.facts, 'writtenOff')!.value).toBe(money.amount(400))
    expect(writtenOff.footnote).toBe('peerLoan.closedHint')

    const repaid = peerLoanFacts({ ...loan, closedAt: '2026-11-21', principalRemaining: 0 }, locale, t, money)
    // Nothing left to receive, and no return to expect, once the loan is closed.
    expect(fact(repaid.facts, 'interest')!.detail).toBeUndefined()
    expect(fact(repaid.facts, 'back')).toBeUndefined()
    expect(repaid.footnote).toBe('peerLoan.facts.repaidInFull')
  })
})
