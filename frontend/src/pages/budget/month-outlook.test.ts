import { describe, expect, it } from 'vitest'
import type { CashflowFlowResponse, RecurringOccurrence } from '@/types/api'
import { monthOutlook } from './month-outlook'

const TODAY = '2026-12-16'

function flow(overrides: Partial<CashflowFlowResponse> = {}): CashflowFlowResponse {
  return {
    period: 'CYCLE',
    from: '2026-12-01',
    to: '2026-12-31',
    income: 3200,
    expense: 2176,
    net: 1024,
    saved: 0,
    withdrawn: 0,
    transferredOut: 0,
    transferredIn: 0,
    nodes: [],
    links: [],
    ...overrides,
  }
}

function due(dueDate: string, expectedAmount: number, label = dueDate): RecurringOccurrence {
  return {
    seriesId: Number(dueDate.replaceAll('-', '')),
    label,
    counterparty: null,
    expectedAmount,
    dueDate,
    categoryId: null,
    categoryName: null,
    categoryColor: null,
    categoryIcon: null,
  }
}

describe('monthOutlook', () => {
  // The diagram's unspent is income + withdrawn + received − (expense + saved + sent): the amount
  // left so far must be that same figure, or the page would show two.
  it('takes savings and money sent elsewhere off the income less spending', () => {
    const outlook = monthOutlook(
      flow({ saved: 900, withdrawn: 50, transferredOut: 100 }),
      [],
      TODAY,
    )
    expect(outlook.saved).toBe(850)
    expect(outlook.sentOut).toBe(100)
    expect(outlook.leftSoFar).toBe((3200 + 50) - (2176 + 900 + 100))
    expect(outlook.leftAtEnd).toBe(outlook.leftSoFar)
  })

  it('counts money taken out of savings or received from elsewhere as coming in', () => {
    const outlook = monthOutlook(flow({ withdrawn: 300, transferredIn: 40 }), [], TODAY)
    expect(outlook.saved).toBe(-300)
    expect(outlook.sentOut).toBe(-40)
    expect(outlook.leftSoFar).toBe(1024 + 300 + 40)
  })

  it('adds the dues from today to the last day of the cycle, by date, and no others', () => {
    const outlook = monthOutlook(
      flow(),
      [
        due('2026-12-20', -50, 'Loyer'),
        due('2026-12-10', -30, 'Déjà passé'),
        due('2027-01-02', -999, 'Cycle suivant'),
        due(TODAY, 100, 'Remboursement'),
        due('2026-12-31', -20, 'Abonnement'),
      ],
      TODAY,
    )
    expect(outlook.current).toBe(true)
    expect(outlook.upcoming.map((d) => d.label)).toEqual(['Remboursement', 'Loyer', 'Abonnement'])
    expect(outlook.upcomingTotal).toBe(30)
    expect(outlook.leftAtEnd).toBe(1054)
  })

  it('has no dues ahead on a past cycle', () => {
    const outlook = monthOutlook(
      flow({ from: '2026-11-01', to: '2026-11-30' }),
      [due('2026-12-20', -50)],
      TODAY,
    )
    expect(outlook.current).toBe(false)
    expect(outlook.upcoming).toEqual([])
    expect(outlook.upcomingTotal).toBe(0)
    expect(outlook.leftAtEnd).toBe(1024)
  })

  it('treats a cycle ending today as current', () => {
    const outlook = monthOutlook(flow({ to: TODAY }), [due(TODAY, -10)], TODAY)
    expect(outlook.current).toBe(true)
    expect(outlook.leftAtEnd).toBe(1014)
  })

  it('goes below zero when spending and dues pass what came in', () => {
    const outlook = monthOutlook(flow({ income: 1000, expense: 1250, net: -250 }), [due('2026-12-20', -100)], TODAY)
    expect(outlook.leftSoFar).toBe(-250)
    expect(outlook.leftAtEnd).toBe(-350)
  })

  it('rounds to the cent so sums of decimals read as the bank does', () => {
    const outlook = monthOutlook(
      flow({ income: 0.1, expense: 0, net: 0.1, saved: 0, transferredOut: 0 }),
      [due('2026-12-20', 0.2)],
      TODAY,
    )
    expect(outlook.leftAtEnd).toBe(0.3)
  })
})
