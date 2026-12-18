import { describe, expect, it } from 'vitest'
import { BUDGET_NAV, budgetPath, budgetSectionFor } from './budget-nav'

describe('budget navigation', () => {
  it('has four tabs: the month, the operations, what recurs and the envelopes', () => {
    expect(BUDGET_NAV.map((item) => budgetPath(item.to))).toEqual([
      '/budget',
      '/budget/transactions',
      '/budget/subscriptions',
      '/budget/envelopes',
    ])
  })

  it.each([
    ['/budget', 'overview'],
    ['/budget/', 'overview'],
    // A category is opened from the month's spending, so the month stays the current tab.
    ['/budget/spending/12', 'overview'],
    ['/budget/transactions', 'transactions'],
    ['/budget/subscriptions', 'subscriptions'],
    ['/budget/envelopes', 'envelopes'],
    ['/budget/unknown', 'overview'],
  ])('lights the right tab on %s', (pathname, section) => {
    expect(budgetSectionFor(pathname)).toBe(section)
  })
})
