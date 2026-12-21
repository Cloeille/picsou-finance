import { describe, expect, it } from 'vitest'
import type { TFunction } from 'i18next'
import type { Category, Transaction } from '@/types/api'
import { categoryIdOf, categoryNameOf, categoryOptions, currencyTotals, matchesSearch, operationLabel } from './operations'

const t = ((key: string) => key) as unknown as TFunction

function tx(over: Partial<Transaction>): Transaction {
  return {
    id: 1,
    accountId: 1,
    accountName: 'Main account',
    date: '2026-06-10',
    amount: -10,
    nativeCurrency: 'EUR',
    description: 'CB CARREFOUR 0612',
    category: null,
    categoryId: null,
    ...over,
  } as Transaction
}

function category(over: Partial<Category>): Category {
  return { id: 1, name: 'Food', kind: 'EXPENSE', parentId: null, sortOrder: 0, archived: false, ...over } as Category
}

describe('categoryOptions', () => {
  const categories = [
    category({ id: 1, name: 'Salary', kind: 'INCOME' }),
    category({ id: 2, name: 'Home', sortOrder: 1 }),
    category({ id: 3, name: 'Rent', parentId: 2 }),
    category({ id: 4, name: 'Food', sortOrder: 0 }),
    category({ id: 5, name: 'Old', archived: true }),
    category({ id: 6, name: 'Savings', kind: 'TRANSFER' }),
  ]

  it('puts spending first, then income, then savings and transfers', () => {
    const sections = categoryOptions(categories, t)
    expect(sections.map((s) => (s as { title: string }).title)).toEqual([
      'budget.categorize.expenseGroup',
      'budget.categorize.incomeGroup',
      'budget.categorize.transferGroup',
    ])
  })

  it('follows each parent with its children, which name the parent', () => {
    const [spending] = categoryOptions(categories, t) as { options: unknown[] }[]
    expect(spending.options).toEqual([
      { value: '4', label: 'Food' },
      { value: '2', label: 'Home' },
      { value: '3', label: 'Rent', description: 'Home' },
    ])
  })

  it('offers no archived category and no empty section', () => {
    const sections = categoryOptions([category({ id: 5, name: 'Old', archived: true }), category({ id: 4 })], t)
    expect(sections).toHaveLength(1)
    expect(JSON.stringify(sections)).not.toContain('Old')
  })
})

describe('currencyTotals', () => {
  it('adds money in and money out apart, to the cent', () => {
    expect(currencyTotals([tx({ amount: 0.1 }), tx({ amount: 0.2 }), tx({ amount: -1.15 })])).toEqual([
      { currency: 'EUR', income: 0.3, expense: -1.15, net: -0.85 },
    ])
  })

  it('never adds two currencies together, the most used first', () => {
    const totals = currencyTotals([
      tx({ amount: -20, nativeCurrency: 'USD' }),
      tx({ amount: -5 }),
      tx({ amount: 100 }),
    ])
    expect(totals).toEqual([
      { currency: 'EUR', income: 100, expense: -5, net: 95 },
      { currency: 'USD', income: 0, expense: -20, net: -20 },
    ])
  })
})

describe('categoryIdOf', () => {
  it('reads the id the server sends', () => {
    expect(categoryIdOf(tx({ categoryId: 4 }))).toBe(4)
  })

  it('never takes the bank text for a category, even when it reads like one', () => {
    expect(categoryIdOf(tx({ category: 'Food', categoryId: undefined }))).toBeNull()
    expect(categoryIdOf(tx({ category: null }))).toBeNull()
  })
})

describe('categoryNameOf', () => {
  const categories = [category({ id: 4, name: 'Food' })]

  it('names the Budget category the server sends, not the bank text kept from the import', () => {
    expect(categoryNameOf(tx({ category: 'CARTE', categoryId: 4, categoryName: 'Food' }), categories)).toBe('Food')
  })

  it('reads the name from the categories when the row carries only the id', () => {
    expect(categoryNameOf(tx({ categoryId: 4 }), categories)).toBe('Food')
  })

  it('keeps a row without a Budget category among the ones to categorize, whatever the bank text', () => {
    expect(categoryNameOf(tx({ category: 'CARTE', categoryId: null }), categories)).toBeNull()
    // The API leaves `categoryId` out when there is none; bank text that reads like a category stays bank text.
    expect(categoryNameOf(tx({ category: 'Food', categoryId: undefined }), categories)).toBeNull()
  })
})

describe('matchesSearch', () => {
  it('finds a row by the name it shows and by the bank wording', () => {
    const row = tx({ merchantLabel: 'Carrefour', description: 'CB CARREFOUR 0612' })
    expect(operationLabel(row, t)).toBe('Carrefour')
    expect(matchesSearch(row, 'carrefour', t, 'fr')).toBe(true)
    expect(matchesSearch(row, '0612', t, 'fr')).toBe(true)
    expect(matchesSearch(row, 'lidl', t, 'fr')).toBe(false)
  })
})
