import { describe, expect, it } from 'vitest'
import { AxiosHeaders } from 'axios'
import { createDemoAdapter } from './index'
import { DEMO_CROWDFUNDING_ACCOUNT_ID } from './data/crowdfunding'
import { daysFromToday } from './data/dates'
import type {
  Account, CrowdfundingLoan, CrowdfundingLoanDetail, HoldingResponse, LoanRepaymentMonth, UpcomingCrowdfundingInstalment,
} from '@/types/api'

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
    // Late with unpaid instalments, and late only by an extension, nothing unpaid.
    expect(late.some(loan => (loan.overdueCount ?? 0) > 0)).toBe(true)
    expect(late.some(loan => loan.overdueCount === 0 && loan.lateSince != null)).toBe(true)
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

  it('adds up to what the loans report, month by month, over 18 to 24 months', async () => {
    const [loans, months] = await Promise.all([
      get<CrowdfundingLoan[]>(`/accounts/${id}/loans`),
      get<LoanRepaymentMonth[]>(`/accounts/${id}/loans/repayments`),
    ])
    expect(total(months.map(m => m.capitalEur))).toBeCloseTo(total(loans.map(l => l.capitalRepaidEur)), 2)
    expect(total(months.map(m => m.gainEur))).toBeCloseTo(total(loans.map(l => l.interestEur)), 2)
    const [y0, m0] = months[0].month.split('-').map(Number)
    const [y1, m1] = months[months.length - 1].month.split('-').map(Number)
    const span = (y1 - y0) * 12 + (m1 - m0) + 1
    expect(span).toBeGreaterThanOrEqual(18)
    expect(span).toBeLessThanOrEqual(26)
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
    expect(await get(`/accounts/2/loans/repayments`)).toEqual([])
  })

  it('opens each loan on the figures its list gives, and its whole schedule', async () => {
    const loans = await get<CrowdfundingLoan[]>(`/accounts/${id}/loans`)
    const details = await Promise.all(loans.map(loan => get<CrowdfundingLoanDetail>(`/accounts/${id}/loans/${loan.id}`)))
    for (const [i, loan] of loans.entries()) {
      const { instalments, ...figures } = details[i]
      expect(figures, loan.name).toEqual(loan)
      const paid = instalments.filter(line => line.paid)
      expect(total(paid.map(line => line.capitalEur ?? 0)), loan.name).toBeCloseTo(loan.capitalRepaidEur, 2)
      // The whole schedule gives back what was lent, never more (a loss gives back less).
      expect(total(instalments.map(line => line.capitalEur ?? 0)), loan.name).toBeLessThanOrEqual(loan.investedEur + 0.01)
    }
    // A loan with nothing paid yet, and an in-fine one whose past instalments are capitalised interest.
    expect(details.some(d => !d.repaid && d.instalments.every(line => !line.paid))).toBe(true)
    expect(details.some(d => !d.late && d.instalments.some(line => !line.paid && !line.overdue && line.amountEur === 0
      && line.dueOn! < daysFromToday(0)))).toBe(true)
    await expect(get(`/accounts/${id}/loans/999999`)).rejects.toThrow('Loan not found')
  })

  it('lists what is to come within the period, and the late loans\' arrears', async () => {
    const [loans, three, twelve] = await Promise.all([
      get<CrowdfundingLoan[]>(`/accounts/${id}/loans`),
      get<UpcomingCrowdfundingInstalment[]>(`/accounts/${id}/instalments/upcoming`, { months: 3 }),
      get<UpcomingCrowdfundingInstalment[]>(`/accounts/${id}/instalments/upcoming`, { months: 12 }),
    ])
    expect(twelve.length).toBeGreaterThan(three.length)
    const late = new Set(loans.filter(loan => loan.late).map(loan => loan.id))
    expect(twelve.filter(line => line.overdue).every(line => late.has(line.loanId))).toBe(true)
    expect(twelve.some(line => line.overdue)).toBe(true)
    expect(twelve.every(line => line.amountEur !== 0 && !line.paid)).toBe(true)
    const repaid = new Set(loans.filter(loan => loan.repaid).map(loan => loan.id))
    expect(twelve.some(line => repaid.has(line.loanId))).toBe(false)
  })
})
