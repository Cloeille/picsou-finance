import type { DashboardLiability, GoalProgress } from '@/types/api'

/**
 * One decision waiting for the member, as the home page's "To do" card lists it. Each kind opens
 * the screen that settles it, and leaves the list once settled.
 */
export type TodoItem =
  | { kind: 'bank'; key: string; connectionCount: number; institution: string }
  | { kind: 'review'; key: string; count: number }
  | { kind: 'recurring'; key: string; count: number }
  | { kind: 'card'; key: string; accountId: number; name: string; amount: number; dueDate: string }
  | { kind: 'goal'; key: string; goalId: number; name: string; monthlyNeeded: number | null }

interface TodoSources {
  /** `/sync/status` rows; a `FAILED` one needs reconnecting. */
  banks?: readonly { id: number; institutionName: string; status: string }[]
  /** Transactions waiting for a category, as the Budget's "to review" badge counts them. */
  uncategorizedCount?: number
  /** Recurring series the detector found and the member has not answered yet. */
  recurringToConfirm?: number
  liabilities: readonly DashboardLiability[]
  goals: readonly GoalProgress[]
  /** Today as a local `yyyy-MM-dd`, compared with the cards' due dates. */
  today: string
}

/**
 * Gathers what needs a decision, in order of urgency: a bank to reconnect (nothing else is
 * current until it is), transactions to categorise, recurring payments to confirm, card
 * statements still to come, goals falling behind.
 */
export function buildTodo({ banks, uncategorizedCount = 0, recurringToConfirm = 0, liabilities, goals, today }: TodoSources): TodoItem[] {
  const items: TodoItem[] = []

  // Every failed connection is fixed in the same sync dialog, so they make one line: the dialog
  // lists them all.
  const failed = banks?.filter((b) => b.status === 'FAILED') ?? []
  if (failed.length > 0) {
    items.push({ kind: 'bank', key: 'bank', connectionCount: failed.length, institution: failed[0].institutionName })
  }

  if (uncategorizedCount > 0) items.push({ kind: 'review', key: 'review', count: uncategorizedCount })

  // Like the operations, the suggestions make one line: the Recurring page lists them.
  if (recurringToConfirm > 0) items.push({ kind: 'recurring', key: 'recurring', count: recurringToConfirm })

  for (const l of liabilities) {
    // A due date already past is the statement a deferred-debit card has debited: nothing to do.
    if (l.accountType !== 'CREDIT_CARD' || !l.paymentDueAmountEur || !l.paymentDueDate) continue
    if (l.paymentDueDate < today) continue
    items.push({
      kind: 'card',
      key: `card-${l.accountId}`,
      accountId: l.accountId,
      name: l.name,
      amount: l.paymentDueAmountEur,
      dueDate: l.paymentDueDate,
    })
  }

  for (const g of goals) {
    // `isOnTrack` is a placeholder `true` on a recurring plan; only a target can fall behind.
    if (g.type === 'RECURRING_INVESTMENT' || g.isOnTrack || g.targetAmount == null) continue
    items.push({ kind: 'goal', key: `goal-${g.id}`, goalId: g.id, name: g.name, monthlyNeeded: g.monthlyNeeded })
  }

  return items
}
