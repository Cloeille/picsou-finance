import { describe, expect, it } from 'vitest'
import { lastPaidMonth, loanRepaymentMonths, repaymentSeries } from './repayment-series'
import type { CrowdfundingInstalment } from '@/types/api'

const today = new Date(2026, 11, 15)

describe('repaymentSeries', () => {
  it('fills the months without a payment with 0, up to the current month', () => {
    const bars = repaymentSeries([
      { month: '2026-10', capitalEur: 400, gainEur: 50 },
      { month: '2026-12', capitalEur: 0, gainEur: 12 },
    ], '3M', today)
    expect(bars).toEqual([
      { month: '2026-09', capital: 0, gain: 0 },
      { month: '2026-10', capital: 400, gain: 50 },
      { month: '2026-11', capital: 0, gain: 0 },
      { month: '2026-12', capital: 0, gain: 12 },
    ])
  })

  it('starts the whole history at the first payment, and never shows a month to come', () => {
    const bars = repaymentSeries([
      { month: '2026-09', capitalEur: 100, gainEur: 5 },
      { month: '2027-01', capitalEur: 999, gainEur: 9 },
    ], 'ALL', today)
    expect(bars.map(bar => bar.month)).toEqual(['2026-09', '2026-10', '2026-11', '2026-12'])
  })

  it('bounds a year to the months from the same day a year ago to the current one', () => {
    const bars = repaymentSeries([{ month: '2025-06', capitalEur: 1, gainEur: 1 }], '1Y', today)
    expect(bars).toHaveLength(13)
    expect(bars[0].month).toBe('2025-12')
    expect(bars.every(bar => bar.capital === 0 && bar.gain === 0)).toBe(true)
  })

  it('covers the month a short range starts in, as the curves under the same selector do', () => {
    const january = new Date(2027, 0, 3)
    const rows = [{ month: '2026-12', capitalEur: 100, gainEur: 8 }]
    expect(repaymentSeries(rows, '7D', january).map(bar => bar.month)).toEqual(['2026-12', '2027-01'])
    expect(repaymentSeries(rows, '1M', january).map(bar => bar.month)).toEqual(['2026-12', '2027-01'])
    expect(repaymentSeries(rows, '7D', today).map(bar => bar.month)).toEqual(['2026-12'])
  })
})

describe('loanRepaymentMonths', () => {
  const line = (partial: Partial<CrowdfundingInstalment>): CrowdfundingInstalment =>
    ({ status: 'Payée', paid: true, overdue: false, extended: false, ...partial })

  it('adds up the paid instalments by month of payment, leaving the unpaid ones out', () => {
    expect(loanRepaymentMonths([
      line({ dueOn: '2026-03-01', paidOn: '2026-03-02', capitalEur: 100, interestEur: 8 }),
      line({ dueOn: '2026-03-15', capitalEur: 50, interestEur: 4 }),
      line({ dueOn: '2026-01-01', paidOn: '2026-02-05', interestEur: 10 }),
      line({ dueOn: '2026-06-01', paid: false, capitalEur: 900, interestEur: 30 }),
      // Paid ahead of a due date to come: this month, never a month to come.
      line({ dueOn: '2026-09-01', capitalEur: 20, interestEur: 1 }),
    ], '2026-03-20')).toEqual([
      { month: '2026-02', capitalEur: 0, gainEur: 10 },
      { month: '2026-03', capitalEur: 170, gainEur: 13 },
    ])
  })
})

describe('lastPaidMonth', () => {
  it('is the last month with a payment, or null when none', () => {
    expect(lastPaidMonth([
      { month: '2025-04', capitalEur: 100, gainEur: 8 },
      { month: '2025-06', capitalEur: 0, gainEur: 0 },
      { month: '2024-11', capitalEur: 0, gainEur: 5 },
    ])).toBe('2025-04')
    expect(lastPaidMonth([])).toBeNull()
  })
})
