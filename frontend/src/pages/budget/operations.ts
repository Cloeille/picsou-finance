import type { TFunction } from 'i18next'
import type { SelectorOptionType } from '@astryxdesign/core/Selector'
import { transactionDescription } from '@/lib/transactions'
import { getCachedDateTimeFormat } from '@/lib/utils'
import type { Category, CategoryKind, Transaction } from '@/types/api'

/**
 * Pure helpers of the Operations and To classify tabs: what a row is called, which categories it
 * can take, and what the rows shown add up to.
 */

/**
 * How long "Undo" stays on screen. The four seconds of a plain notice are gone before a member who
 * picked the wrong line has found the button; Sonner also holds it while the pointer is over it.
 */
export const UNDO_TOAST_MS = 10_000

/**
 * An operation's day as both tabs write it, "14 déc.": the month as a word reads faster down a list
 * than 14/12/2026. The year joins it only when the reader could not tell it otherwise.
 */
export function shortDay(iso: string, locale: string, withYear: boolean): string {
  return getCachedDateTimeFormat(locale, withYear ? 'op-day-y' : 'op-day', {
    day: 'numeric',
    month: 'short',
    ...(withYear ? { year: 'numeric' } : {}),
  }).format(new Date(`${iso}T00:00:00`))
}

/** The name a row shows: the clean merchant name when the offline knowledge base found one. */
export function operationLabel(tx: Transaction, t: TFunction): string {
  // No account provider here: the budget search never returns a budget-neutral row, so no CORUM
  // Life contract operation, the only rows whose own label beats the merchant's.
  return tx.merchantLabel || transactionDescription(tx, t, null)
}

/**
 * Whether a row matches what was typed: the label it shows, the bank's raw wording and the
 * merchant name, so a row is found by what the member reads as well as by what the bank wrote.
 */
export function matchesSearch(tx: Transaction, needle: string, t: TFunction, locale: string): boolean {
  if (!needle) return true
  const has = (text: string | null | undefined) => !!text && text.toLocaleLowerCase(locale).includes(needle)
  return has(operationLabel(tx, t)) || has(tx.description) || has(tx.merchantLabel)
}

/**
 * The row's category id. A row read before `categoryId` was sent carries only the name; the undo of
 * a change must still know which category to put back.
 */
export function categoryIdOf(tx: Transaction, categories: readonly Category[] | undefined): number | null {
  if (tx.categoryId != null) return tx.categoryId
  if (!tx.category) return null
  return categories?.find((c) => c.name === tx.category)?.id ?? null
}

/**
 * The name of the row's Budget category, or null when it has none. The server sends it as
 * `categoryName`; `category` is the bank's own text from the import, a name only on a row read
 * before `categoryId` was sent.
 */
export function categoryNameOf(tx: Transaction, categories: readonly Category[] | undefined): string | null {
  const id = categoryIdOf(tx, categories)
  if (id == null) return null
  return tx.categoryName ?? categories?.find((c) => c.id === id)?.name ?? tx.category ?? null
}

/** The kinds in the order the Budget lists them: spending first, as it is what most rows are. */
export const KIND_ORDER: readonly CategoryKind[] = ['EXPENSE', 'INCOME', 'TRANSFER']
/** The heading of each kind's group, in category choices and in the Budget settings. */
export const KIND_TITLE: Record<CategoryKind, string> = {
  EXPENSE: 'budget.categorize.expenseGroup',
  INCOME: 'budget.categorize.incomeGroup',
  TRANSFER: 'budget.categorize.transferGroup',
}

/**
 * The categories a row can be filed under, for a `Selector`: one section per kind, spending first
 * as it is what most rows are, each parent followed by its sub-categories, which name their
 * parent under them so two "Autres" can be told apart. Archived categories are left out.
 */
export function categoryOptions(categories: readonly Category[] | undefined, t: TFunction): SelectorOptionType[] {
  const active = (categories ?? []).filter((c) => !c.archived)
  const bySort = (a: Category, b: Category) => a.sortOrder - b.sortOrder || a.name.localeCompare(b.name)
  const names = new Map(active.map((c) => [c.id, c.name]))
  const sections: SelectorOptionType[] = []
  for (const kind of KIND_ORDER) {
    const ofKind = active.filter((c) => c.kind === kind)
    const parents = ofKind.filter((c) => c.parentId == null || !names.has(c.parentId)).sort(bySort)
    const options = parents.flatMap((parent) => [
      { value: String(parent.id), label: parent.name },
      ...ofKind
        .filter((c) => c.parentId === parent.id)
        .sort(bySort)
        .map((child) => ({ value: String(child.id), label: child.name, description: parent.name })),
    ])
    if (options.length > 0) sections.push({ type: 'section', title: t(KIND_TITLE[kind]), options })
  }
  return sections
}

export interface CurrencyTotals {
  currency: string
  /** Money in, positive. */
  income: number
  /** Money out, negative. */
  expense: number
  net: number
}

/**
 * What the rows add up to, one line per currency: an account kept in dollars cannot be summed
 * with euros, and the amounts are in each row's own currency. The most used currency comes first.
 */
export function currencyTotals(rows: readonly Transaction[]): CurrencyTotals[] {
  const byCurrency = new Map<string, CurrencyTotals & { rows: number }>()
  for (const tx of rows) {
    const currency = tx.nativeCurrency || 'EUR'
    const totals = byCurrency.get(currency) ?? { currency, income: 0, expense: 0, net: 0, rows: 0 }
    if (tx.amount >= 0) totals.income += tx.amount
    else totals.expense += tx.amount
    totals.net += tx.amount
    totals.rows += 1
    byCurrency.set(currency, totals)
  }
  // Rounded to the cent: a sum of floats drifts (0.1 + 0.2), and a total is read to the cent.
  const cents = (n: number) => Math.round(n * 100) / 100
  return [...byCurrency.values()]
    .sort((a, b) => b.rows - a.rows)
    .map(({ currency, income, expense, net }) => ({
      currency,
      income: cents(income),
      expense: cents(expense),
      net: cents(net),
    }))
}
