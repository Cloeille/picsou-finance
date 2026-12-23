import { describe, expect, it } from 'vitest'
import { accountTemplate, drawsBalanceCurve, monthFlows } from './account-template'

describe('accountTemplate', () => {
  it.each([
    ['CHECKING', 'cash'],
    ['SAVINGS', 'cash'],
    ['LEP', 'cash'],
    ['PEA', 'investment'],
    ['COMPTE_TITRES', 'investment'],
    ['CRYPTO', 'investment'],
    ['CROWDFUNDING', 'investment'],
    ['REAL_ESTATE', 'property'],
    ['SCPI', 'scpi'],
    ['LOAN', 'loan'],
    ['CREDIT_CARD', 'card'],
    ['PEER_LOAN', 'peerLoan'],
  ] as const)('lays out a %s account as %s', (type, template) => {
    expect(accountTemplate(type)).toBe(template)
  })
})

describe('drawsBalanceCurve', () => {
  it('leaves out the saw of a current account and of a card, and keeps every other curve', () => {
    expect(drawsBalanceCurve('CHECKING')).toBe(false)
    expect(drawsBalanceCurve('CREDIT_CARD')).toBe(false)
    expect(drawsBalanceCurve('SAVINGS')).toBe(true)
    expect(drawsBalanceCurve('PEA')).toBe(true)
  })
})

describe('monthFlows', () => {
  it("sums what came in and what went out in today's month only", () => {
    const flows = monthFlows(
      [
        { date: '2026-12-01', amount: 2500 },
        { date: '2026-12-03', amount: -80.5 },
        { date: '2026-12-15', amount: -19.5 },
        { date: '2026-12-16', amount: 0 },
        { date: '2026-11-30', amount: -40 },
        { date: '2025-12-10', amount: 999 },
      ],
      '2026-12-16',
      'EUR',
    )
    expect(flows).toEqual({ month: '2026-12-01', totals: [{ currency: 'EUR', incoming: 2500, outgoing: 100 }] })
  })

  it("never adds a row in another currency to the account's own", () => {
    const flows = monthFlows(
      [
        { date: '2026-12-02', amount: -5000, nativeCurrency: 'HUF' },
        { date: '2026-12-03', amount: -80.5, nativeCurrency: 'EUR' },
      ],
      '2026-12-16',
      'EUR',
    )
    expect(flows.totals).toEqual([
      { currency: 'EUR', incoming: 0, outgoing: 80.5 },
      { currency: 'HUF', incoming: 0, outgoing: 5000 },
    ])
  })

  it('is zero both ways on a month without movements', () => {
    expect(monthFlows([{ date: '2026-11-02', amount: 10 }], '2026-12-01', 'EUR')).toEqual({
      month: '2026-12-01',
      totals: [{ currency: 'EUR', incoming: 0, outgoing: 0 }],
    })
  })
})
