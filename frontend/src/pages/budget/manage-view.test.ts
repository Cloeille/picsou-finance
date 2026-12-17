import { describe, expect, it } from 'vitest'
import type { TFunction } from 'i18next'
import type { CategorizationRule, Category } from '@/types/api'
import { categoryTree, NO_PARENT, parentOptions, readablePattern, ruleCategoryChoices } from './manage-view'

const t = ((key: string) => key) as unknown as TFunction

const category = (over: Partial<Category> & Pick<Category, 'id' | 'name'>): Category => ({
  kind: 'EXPENSE', color: null, icon: null, isDefault: false, archived: false, sortOrder: over.id, parentId: null, ...over,
})

const HOME = category({ id: 1, name: 'Logement' })
const RENT = category({ id: 2, name: 'Loyer', parentId: 1 })
const FOOD = category({ id: 3, name: 'Courses', sortOrder: 0 })
const PAY = category({ id: 4, name: 'Salaire', kind: 'INCOME' })
const OLD = category({ id: 5, name: 'Ancien', archived: true })

describe('readablePattern', () => {
  it('writes a rule kept in the bank’s capitals as a name', () => {
    expect(readablePattern('NETFLIX', 'fr')).toBe('Netflix')
    expect(readablePattern('ÉLECTRICITÉ DE FRANCE', 'fr')).toBe('Électricité de france')
  })

  it('leaves text typed in mixed case, and text with no letters, as it is', () => {
    expect(readablePattern('Carte Netflix', 'fr')).toBe('Carte Netflix')
    expect(readablePattern('12345', 'fr')).toBe('12345')
  })
})

describe('categoryTree', () => {
  it('puts each parent before its sub-categories, in the order the member set', () => {
    const tree = categoryTree([HOME, RENT, FOOD, PAY], 'EXPENSE')
    expect(tree.map((b) => [b.category.name, b.children.map((c) => c.name)])).toEqual([
      ['Courses', []],
      ['Logement', ['Loyer']],
    ])
  })

  it('lets a sub-category stand alone when its parent is not in the pool', () => {
    expect(categoryTree([RENT], 'EXPENSE').map((b) => b.category.name)).toEqual(['Loyer'])
  })
})

describe('ruleCategoryChoices', () => {
  const rule = (categoryId: number, categoryName: string): CategorizationRule => ({
    id: 1, matchType: 'KEYWORD', pattern: 'X', categoryId, categoryName, priority: 0, source: 'USER',
  })

  it('offers the active categories only, by kind', () => {
    const choices = ruleCategoryChoices([HOME, RENT, OLD, PAY], null, t)
    expect(JSON.stringify(choices)).not.toContain('Ancien')
    expect(choices.map((c) => (typeof c === 'object' && 'title' in c ? c.title : null))).toEqual([
      'budget.categorize.expenseGroup', 'budget.categorize.incomeGroup',
    ])
  })

  it('keeps the archived category a rule being edited files into, first', () => {
    const choices = ruleCategoryChoices([HOME, OLD], rule(5, 'Ancien'), t)
    expect(choices[0]).toEqual({ value: '5', label: 'Ancien' })
    expect(choices[1]).toEqual({ type: 'divider' })
  })
})

describe('parentOptions', () => {
  it('offers the top-level categories of the kind, itself left out, after staying at the top', () => {
    expect(parentOptions([HOME, RENT, FOOD, PAY, OLD], 'EXPENSE', 3, t)).toEqual([
      { value: NO_PARENT, label: 'budget.category.parentNone' },
      { value: '1', label: 'Logement' },
    ])
  })
})
