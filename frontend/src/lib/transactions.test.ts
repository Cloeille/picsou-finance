import { describe, expect, it } from 'vitest'
import { duplicateTransactionGroups } from './transactions'
import type { Transaction } from '@/types/api'

function tx(overrides: Partial<Transaction> = {}): Transaction {
  return {
    id: 1,
    accountId: 1,
    accountName: 'Compte courant',
    date: '2026-11-01',
    description: 'TEMPORAIRE',
    amount: -10,
    type: null,
    category: null,
    nativeCurrency: 'EUR',
    isManual: false,
    ticker: null,
    name: null,
    quantity: null,
    pricePerUnit: null,
    fees: null,
    budgetNeutral: false,
    ...overrides,
  }
}

describe('duplicateTransactionGroups', () => {
  it('groups synced rows of one account with the same date, amount and currency', () => {
    const first = tx({ id: 1 })
    const second = tx({ id: 2, description: 'FINAL' })
    expect(duplicateTransactionGroups([first, second])).toEqual([[first, second]])
  })

  it('never groups manual rows, other dates, amounts, currencies or accounts', () => {
    const rows = [
      tx({ id: 1 }),
      tx({ id: 2, isManual: true }),
      tx({ id: 3, date: '2026-11-02' }),
      tx({ id: 4, amount: -11 }),
      tx({ id: 5, nativeCurrency: 'USD' }),
      tx({ id: 6, accountId: 2 }),
    ]
    expect(duplicateTransactionGroups(rows)).toEqual([])
  })

  it('returns only groups with at least two rows and keeps their input order', () => {
    const a = tx({ id: 10 })
    const b = tx({ id: 11 })
    const c = tx({ id: 12, date: '2026-11-03' })
    const d = tx({ id: 13, date: '2026-11-03' })
    const single = tx({ id: 14, date: '2026-11-04' })
    expect(duplicateTransactionGroups([a, single, b, c, d])).toEqual([
      [a, b],
      [c, d],
    ])
  })
})
