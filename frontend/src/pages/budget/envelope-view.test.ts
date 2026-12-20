import type { TFunction } from 'i18next'
import { describe, expect, it } from 'vitest'
import type { Budget, Category } from '@/types/api'
import { daysLeft, envelopeCategoryOptions, sortEnvelopes } from './envelope-view'

const t = ((key: string, opts?: { name?: string }) => (opts?.name ? `${key}:${opts.name}` : key)) as unknown as TFunction

const category = (id: number, name: string, extra: Partial<Category> = {}): Category => ({
  id, name, kind: 'EXPENSE', color: null, icon: null, isDefault: false, archived: false, sortOrder: id, parentId: null, ...extra,
})

const budget = (categoryId: number, categoryName: string, percent = 50): Budget => ({
  id: categoryId * 10, categoryId, categoryName, categoryKind: 'EXPENSE', categoryColor: null, categoryIcon: null,
  monthlyLimit: 100, spent: percent, remaining: 100 - percent, percent, overBudget: percent > 100, rollup: false,
  cycleStart: '2026-12-01', cycleEnd: '2026-12-31',
})

describe('sortEnvelopes', () => {
  it('puts the most used first, then goes by name', () => {
    const sorted = sortEnvelopes([budget(1, 'Transport', 40), budget(2, 'Loisirs', 125), budget(3, 'Courses', 40)])
    expect(sorted.map((b) => b.categoryName)).toEqual(['Loisirs', 'Courses', 'Transport'])
  })
})

describe('daysLeft', () => {
  it('counts today, so the last day of the cycle leaves one', () => {
    expect(daysLeft('2026-12-16', '2026-12-31')).toBe(16)
    expect(daysLeft('2026-12-31', '2026-12-31')).toBe(1)
  })

  it('never goes below zero once the cycle is over', () => {
    expect(daysLeft('2027-01-02', '2026-12-31')).toBe(0)
  })

  it('is not thrown off by a change of clocks', () => {
    // Summer time ends on 25 October 2026 in Europe: that day lasts 25 hours in local time.
    expect(daysLeft('2026-10-20', '2026-10-31')).toBe(12)
  })
})

describe('envelopeCategoryOptions', () => {
  const LOGEMENT = category(1, 'Logement')
  const LOYER = category(2, 'Loyer', { parentId: 1 })
  const ENERGIE = category(3, 'Énergie', { parentId: 1 })
  const LOISIRS = category(4, 'Loisirs')
  const CINEMA = category(5, 'Cinéma', { parentId: 4 })
  const SALAIRE = category(6, 'Salaire', { kind: 'INCOME' })
  const ANCIENNE = category(7, 'Ancienne', { archived: true })
  const ALL = [CINEMA, LOISIRS, ENERGIE, LOYER, LOGEMENT, SALAIRE, ANCIENNE]

  it('lists expense categories, each parent followed by its sub-categories, which name it', () => {
    const options = envelopeCategoryOptions(ALL, [], t)
    expect(options.map((o) => o.label)).toEqual(['Logement', 'Loyer', 'Énergie', 'Loisirs', 'Cinéma'])
    expect(options.find((o) => o.label === 'Loyer')).toMatchObject({ value: '2', description: 'Logement' })
    expect(options.find((o) => o.label === 'Logement')?.description).toBeUndefined()
  })

  it('leaves out the categories that already have their envelope', () => {
    const options = envelopeCategoryOptions(ALL, [budget(5, 'Cinéma')], t)
    expect(options.map((o) => o.label)).not.toContain('Cinéma')
  })

  it('greys out, with the reason, a sub-category of a parent that has its envelope, after the others', () => {
    const options = envelopeCategoryOptions(ALL, [budget(1, 'Logement')], t)
    // Already counted in Logement's envelope: the server refuses a second one.
    expect(options.map((o) => o.label)).toEqual(['Loisirs', 'Cinéma', 'Loyer', 'Énergie'])
    expect(options.find((o) => o.label === 'Loyer')).toMatchObject({ disabled: true, description: 'budget.envelope.inParent:Logement' })
    expect(options.find((o) => o.label === 'Cinéma')?.disabled).toBeFalsy()
  })

  it('greys out, with the reason, a parent one of whose sub-categories has its envelope', () => {
    const options = envelopeCategoryOptions(ALL, [budget(5, 'Cinéma')], t)
    // Its envelope would count the cinema's spending a second time.
    expect(options.at(-1)).toMatchObject({ label: 'Loisirs', disabled: true, description: 'budget.envelope.childHasOne:Cinéma' })
  })

  it('copes with data not loaded yet', () => {
    expect(envelopeCategoryOptions(undefined, undefined, t)).toEqual([])
  })
})
