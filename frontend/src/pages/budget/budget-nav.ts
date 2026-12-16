/**
 * The Budget section's four tabs, one per question a member brings to it: how is this month
 * going (the overview and where the money went, on one page), which operations came in (with
 * the ones still to classify), what comes back every month, and how the envelopes hold.
 *
 * `to` is relative to `/budget`; the overview is the index route (`to: ''`). The budget's own
 * settings (categories, rules, pay cycle) live in Settings, with every other setting.
 */
export type BudgetSection = 'overview' | 'transactions' | 'subscriptions' | 'envelopes'

export interface BudgetNavItem {
  section: BudgetSection
  /** Path relative to `/budget`. Empty string = the index (overview) route. */
  to: string
  labelKey: string
  /** Whether this tab carries the count of operations still to classify. */
  badge?: boolean
}

export const BUDGET_NAV: BudgetNavItem[] = [
  { section: 'overview', to: '', labelKey: 'budget.tab.thisMonth' },
  { section: 'transactions', to: 'transactions', labelKey: 'budget.tab.transactions', badge: true },
  { section: 'subscriptions', to: 'subscriptions', labelKey: 'budget.tab.recurring' },
  { section: 'envelopes', to: 'envelopes', labelKey: 'budget.tab.envelopes' },
]

/** The address of a tab, from its `to`. */
export function budgetPath(to: string): string {
  return to ? `/budget/${to}` : '/budget'
}

/**
 * The tab a Budget address belongs to. A category's page (`/budget/spending/:id`) is opened
 * from the month's spending, so the month's tab stays lit there; an address the section does
 * not know falls back to the month too, as the index route does.
 */
export function budgetSectionFor(pathname: string): BudgetSection {
  const first = pathname.replace(/^\/budget\/?/, '').split('/')[0]
  const match = BUDGET_NAV.find((item) => item.to !== '' && item.to === first)
  return match?.section ?? 'overview'
}

/** Where the operations tab opens on the operations still to classify. */
export const TO_REVIEW_PATH = '/budget/transactions?show=toReview'

/** The budget's settings: categories, rules, pay cycle, logos and automatic classification. */
export const BUDGET_SETTINGS_PATH = '/settings?tab=budget'

/** The month's spending on the "This month" tab, which the recap's net card scrolls to. */
export const SPENDING_SECTION_ID = 'budget-spending'
