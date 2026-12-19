import { describe, expect, it } from 'vitest'
import { AxiosHeaders } from 'axios'
import { createDemoAdapter } from './index'
import { DEMO_CROWDFUNDING_ACCOUNT_ID } from './data/crowdfunding'
import type { Account, CrowdfundingLoan, HoldingResponse } from '@/types/api'

function get<T>(url: string, params?: Record<string, unknown>): Promise<T> {
  return createDemoAdapter()({ method: 'GET', url, params, headers: new AxiosHeaders() }).then(r => r.data as T)
}

const id = DEMO_CROWDFUNDING_ACCOUNT_ID
const total = (values: number[]) => Math.round(values.reduce((a, b) => a + b, 0) * 100) / 100

describe('La Première Brique demo loans', () => {
  it('covers every state the screens show', async () => {
    const loans = await get<CrowdfundingLoan[]>(`/accounts/${id}/loans`)
    const states = new Set(loans.map(loan => loan.state))
    expect(states).toEqual(new Set(['ONGOING', 'LATE', 'FINISHED']))
    const late = loans.filter(loan => loan.late)
    expect(late.length).toBeGreaterThanOrEqual(2)
    expect(loans.some(loan => loan.repaid && (loan.realizedEur ?? 0) < 0)).toBe(true)
    expect(loans.some(loan => !loan.repaid && loan.capitalRepaidEur === 0 && loan.interestEur === 0)).toBe(true)
  })

  it('values the account at its lines: the running loans at what they owe, and a subscription', async () => {
    const [accounts, loans, lines] = await Promise.all([
      get<Account[]>('/accounts'),
      get<CrowdfundingLoan[]>(`/accounts/${id}/loans`),
      get<HoldingResponse[]>(`/accounts/${id}/holdings`),
    ])
    const running = loans.filter(loan => !loan.repaid)
    expect(lines.map(line => line.ticker)).toEqual(expect.arrayContaining(running.map(loan => loan.ticker)))
    expect(lines.filter(line => line.ticker.startsWith('LPB-SUB-'))).toHaveLength(1)
    expect(accounts.find(a => a.id === id)!.currentBalanceEur).toBeCloseTo(total(lines.map(l => l.currentValueEur ?? 0)), 2)
    for (const loan of running) {
      expect(loan.remainingEur, loan.name).toBeCloseTo(loan.investedEur - loan.capitalRepaidEur, 2)
    }
  })

  it('counts the loans at cost in the net worth: no gain on what they owe', async () => {
    const points = await get<{ total: number; invested: number; pnl: number }[]>('/history', { accountIds: String(id), months: 12 })
    expect(points.length).toBeGreaterThan(1)
    for (const point of points) {
      expect(point.invested).toBeCloseTo(point.total, 2)
      expect(point.pnl).toBeCloseTo(0, 2)
    }
  })

  it('lists no loan on another account', async () => {
    expect(await get(`/accounts/2/loans`)).toEqual([])
  })
})
