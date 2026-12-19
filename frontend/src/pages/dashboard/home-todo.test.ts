import { describe, expect, it } from 'vitest'
import type { DashboardLiability, GoalProgress } from '@/types/api'
import { buildTodo } from './home-todo'

const card = (over: Partial<DashboardLiability> = {}): DashboardLiability => ({
  accountId: 7,
  name: 'Carte Visa',
  color: '#000',
  balanceEur: -420,
  percentage: 10,
  accountType: 'CREDIT_CARD',
  hasHoldings: false,
  paymentDueAmountEur: 420.5,
  paymentDueDate: '2026-12-28',
  ...over,
})

const goal = (over: Partial<GoalProgress> = {}) =>
  ({
    id: 3,
    name: 'Voyage',
    type: 'SAVINGS_TARGET',
    targetAmount: 3000,
    isOnTrack: false,
    monthlyNeeded: 250,
    ...over,
  }) as GoalProgress

const base = { liabilities: [], goals: [], today: '2026-12-16' }

describe('buildTodo', () => {
  it('lists nothing when nothing waits', () => {
    expect(buildTodo(base)).toEqual([])
  })

  it('gathers every failed bank connection into one line, named after the first', () => {
    const banks = [
      { id: 1, institutionName: 'BNP', status: 'FAILED' },
      { id: 2, institutionName: 'Boursorama', status: 'SYNCED' },
      { id: 3, institutionName: 'Revolut', status: 'FAILED' },
    ]
    expect(buildTodo({ ...base, banks })).toEqual([
      { kind: 'bank', key: 'bank', connectionCount: 2, institution: 'BNP' },
    ])
  })

  it('counts the transactions to categorise', () => {
    expect(buildTodo({ ...base, uncategorizedCount: 12 })).toEqual([{ kind: 'review', key: 'review', count: 12 }])
  })

  it('lists a card statement due today or later, not one already debited', () => {
    const items = buildTodo({
      ...base,
      liabilities: [card(), card({ accountId: 8, paymentDueDate: '2026-12-16' }), card({ accountId: 9, paymentDueDate: '2026-12-15' })],
    })
    expect(items.map((i) => i.key)).toEqual(['card-7', 'card-8'])
    expect(items[0]).toMatchObject({ amount: 420.5, dueDate: '2026-12-28', name: 'Carte Visa' })
  })

  it('leaves out a loan and a card whose statement is unknown', () => {
    const items = buildTodo({
      ...base,
      liabilities: [card({ accountType: 'LOAN' }), card({ paymentDueAmountEur: null }), card({ paymentDueDate: null })],
    })
    expect(items).toEqual([])
  })

  it('lists a target falling behind, never a recurring plan or a goal on track', () => {
    const items = buildTodo({
      ...base,
      goals: [goal(), goal({ id: 4, isOnTrack: true }), goal({ id: 5, type: 'RECURRING_INVESTMENT', targetAmount: null })],
    })
    expect(items).toEqual([{ kind: 'goal', key: 'goal-3', goalId: 3, name: 'Voyage', monthlyNeeded: 250 }])
  })

  it('makes one line of the recurring payments to confirm', () => {
    expect(buildTodo({ ...base, recurringToConfirm: 3 })).toEqual([{ kind: 'recurring', key: 'recurring', count: 3 }])
    expect(buildTodo({ ...base, recurringToConfirm: 0 })).toEqual([])
  })

  it('orders the lines by urgency: bank, categorising, recurring payments, cards, goals', () => {
    const items = buildTodo({
      banks: [{ id: 1, institutionName: 'BNP', status: 'FAILED' }],
      uncategorizedCount: 2,
      recurringToConfirm: 1,
      liabilities: [card()],
      goals: [goal()],
      today: '2026-12-16',
    })
    expect(items.map((i) => i.kind)).toEqual(['bank', 'review', 'recurring', 'card', 'goal'])
  })
})
