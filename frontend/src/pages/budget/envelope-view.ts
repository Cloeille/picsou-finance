import type { TFunction } from 'i18next'
import type { SelectorOptionData } from '@astryxdesign/core/Selector'
import type { Budget, Category } from '@/types/api'

/**
 * Most used first, as on the month's card: an overspent envelope opens the list, and the four the
 * month shows are the four this list starts with.
 */
export function sortEnvelopes(budgets: readonly Budget[]): Budget[] {
  return [...budgets].sort((a, b) => b.percent - a.percent || a.categoryName.localeCompare(b.categoryName))
}

/** Days left in the cycle, today included: on its last day, one. */
export function daysLeft(today: string, cycleEnd: string): number {
  const day = (iso: string) => Date.UTC(Number(iso.slice(0, 4)), Number(iso.slice(5, 7)) - 1, Number(iso.slice(8, 10)))
  return Math.max(0, Math.round((day(cycleEnd) - day(today)) / 86_400_000) + 1)
}

/**
 * The expense categories a new envelope can take, each parent followed by its sub-categories.
 *
 * A category that has its envelope is left out: it is edited from its row. One whose parent or
 * sub-category has one stays listed, greyed out, with the reason: the server refuses it, since the
 * same spending would count in two envelopes, and a category missing from the list without a word
 * reads as a bug. Those come last.
 */
export function envelopeCategoryOptions(
  categories: readonly Category[] | undefined,
  budgets: readonly Budget[] | undefined,
  t: TFunction,
): SelectorOptionData[] {
  const expense = (categories ?? []).filter((c) => c.kind === 'EXPENSE' && !c.archived)
  const budgeted = new Set((budgets ?? []).map((b) => b.categoryId))
  const names = new Map(expense.map((c) => [c.id, c.name]))
  const bySort = (a: Category, b: Category) => a.sortOrder - b.sortOrder || a.name.localeCompare(b.name)
  const childrenOf = (id: number) => expense.filter((c) => c.parentId === id).sort(bySort)

  const option = (c: Category): SelectorOptionData | null => {
    if (budgeted.has(c.id)) return null
    if (c.parentId != null && budgeted.has(c.parentId)) {
      return { value: String(c.id), label: c.name, disabled: true, description: t('budget.envelope.inParent', { name: names.get(c.parentId) }) }
    }
    const budgetedChild = childrenOf(c.id).find((child) => budgeted.has(child.id))
    if (budgetedChild) {
      return { value: String(c.id), label: c.name, disabled: true, description: t('budget.envelope.childHasOne', { name: budgetedChild.name }) }
    }
    // A sub-category says which parent it belongs to: two parents may each have a "Divers".
    const parentName = c.parentId != null ? names.get(c.parentId) : undefined
    return { value: String(c.id), label: c.name, ...(parentName ? { description: parentName } : {}) }
  }

  const roots = expense.filter((c) => c.parentId == null || !names.has(c.parentId)).sort(bySort)
  const listed = roots
    .flatMap((root) => [root, ...childrenOf(root.id)])
    .map(option)
    .filter((o): o is SelectorOptionData => o != null)
  // The ones that can be picked first; the greyed ones after them, still in order, rather than
  // between the member and the first choice.
  return [...listed.filter((o) => !o.disabled), ...listed.filter((o) => o.disabled)]
}
