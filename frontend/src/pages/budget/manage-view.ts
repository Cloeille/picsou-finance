import type { TFunction } from 'i18next'
import type { SelectorOptionData, SelectorOptionType } from '@astryxdesign/core/Selector'
import { capitalizeFirst } from '@/lib/utils'
import type { CategorizationRule, Category, CategoryKind } from '@/types/api'
import { categoryOptions } from './operations'

/** The parent choice that keeps a category at the top: a Selector value cannot be empty. */
export const NO_PARENT = 'none'

/**
 * A rule's text as the list shows it. Banks write their labels in capitals and a rule made from
 * one keeps them, but matching ignores case: "NETFLIX" reads "Netflix", as a merchant's name.
 * Text typed in mixed case is left as typed.
 */
export function readablePattern(pattern: string, locale: string): string {
  const hasLetters = /\p{L}/u.test(pattern)
  const allCaps = pattern === pattern.toLocaleUpperCase(locale)
  return hasLetters && allCaps ? capitalizeFirst(pattern.toLocaleLowerCase(locale), locale) : pattern
}

const bySort = (a: Category, b: Category) => a.sortOrder - b.sortOrder || a.name.localeCompare(b.name)

export interface CategoryBranch {
  category: Category
  children: Category[]
}

/**
 * The categories of one kind among `pool` as a tree, each parent followed by its sub-categories,
 * in the order the member set. A sub-category whose parent is not in the pool (archived apart, or
 * still active under an archived parent) stands on its own.
 */
export function categoryTree(pool: readonly Category[], kind: CategoryKind): CategoryBranch[] {
  const ofKind = pool.filter((c) => c.kind === kind)
  const ids = new Set(ofKind.map((c) => c.id))
  return ofKind
    .filter((c) => c.parentId == null || !ids.has(c.parentId))
    .sort(bySort)
    .map((category) => ({ category, children: ofKind.filter((c) => c.parentId === category.id).sort(bySort) }))
}

/**
 * The categories a rule can file into, by kind. An archived category is out of the choices, but
 * the rule being edited may still file into one: it stays offered first, or the field would show
 * nothing chosen while saving the old id.
 */
export function ruleCategoryChoices(
  categories: readonly Category[] | undefined,
  editing: CategorizationRule | null,
  t: TFunction,
): SelectorOptionType[] {
  const listed = categoryOptions(categories, t)
  const archived = editing && (categories ?? []).some((c) => c.id === editing.categoryId && c.archived)
    ? [{ value: String(editing.categoryId), label: editing.categoryName }, { type: 'divider' as const }]
    : []
  return [...archived, ...listed]
}

/**
 * The parents a category can go under: the top-level categories of its kind, itself left out,
 * after the choice to stay at the top. Nesting goes one level deep, so a sub-category is no parent.
 */
export function parentOptions(
  categories: readonly Category[] | undefined,
  kind: CategoryKind,
  editingId: number | null,
  t: TFunction,
): SelectorOptionData[] {
  const roots = (categories ?? [])
    .filter((c) => c.parentId == null && c.kind === kind && !c.archived && c.id !== editingId)
    .sort(bySort)
  return [
    { value: NO_PARENT, label: t('budget.category.parentNone') },
    ...roots.map((c) => ({ value: String(c.id), label: c.name })),
  ]
}
