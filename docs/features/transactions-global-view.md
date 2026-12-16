# Global Transaction View & Transaction Component

> Last updated: 2026-12-16

## Summary

Three related improvements shipped together:

1. **Fix** — wire up inline category editing in `CategoryDetailPage` (`/budget/spending/:id`)
2. **Shared components** — `TransactionRow` (atomic row) + `TransactionDetailSheet` (detail modal) used everywhere
3. **Global view** — new `/budget/transactions` page with cross-account search, date range, account and category filters

## Shared Components

### `TransactionRow` (`components/shared/TransactionRow.tsx`)

Pure presentational row. No state, no fetching.

Props:
- `transaction: Transaction`
- `logoUrlFor?: (brandId: number | null | undefined) => string | null`
- `onClick?: (tx: Transaction) => void`

Displays: merchant avatar, name, category badge (plain text, not interactive), amount, "Manuel" badge. Full row is clickable when `onClick` is provided.

### `TransactionDetailSheet` (`components/shared/TransactionDetailSheet.tsx`)

Sheet (mobile bottom) / Dialog (desktop) — same responsive pattern as the rest of the app.

Props:
- `transaction: Transaction | null`
- `account?: string` — account display name, shown when in cross-account context
- `categories?: Category[]`
- `onCategorize?: (txId: number, categoryId: number) => void`
- `onEdit?: (tx: Transaction) => void`
- `onDelete?: (txId: number) => void`
- `open: boolean`
- `onClose: () => void`

Content: merchant avatar + name, raw description, amount (+ native currency if different), date, account name (if provided), category picker (select + Confirm, pre-filled with current category), edit/delete buttons for manual transactions.

### `TransactionsList` (refactored)

The input updates immediately while React reuses the rendered day groups until
the deferred filter changes. Search still checks the displayed label, raw text
and merchant separately. All matches stay mounted for keyboard and browser search.

Refactored to use `TransactionRow` + `TransactionDetailSheet`. Removes the inline category picker that was previously embedded. Retains: date grouping, search bar, Card wrapper (Astryx `Card`, `Heading` and search `TextInput`). When the card is shown with no rows (an account without transactions, or a search that matches nothing) it renders an `EmptyState` instead of a blank body.

On an account's own page it gets `singleAccount`: it opens on the latest month with a transaction, the month named once above its first day, and a "Show <month>" button adds the previous month that has one; a search still looks through every month. Its rows get `hideAccount`. `hidesTitle` leaves the card's title to a tab that already names it (a livret's).

## Fix — CategoryDetailPage

`CategoryDetailPage` was missing `categories` and `onCategorize` props on `TransactionsList`. Fix: import `useCategories` + `useCategorize` from `features/budget/hooks` and pass them, mirroring `AccountDetailPage`.

## Backend Endpoint

`GET /api/transactions`

Query params:
- `from` (ISO date, required)
- `to` (ISO date, required)
- `accountId` (integer, optional)
- `categoryId` (integer, optional)

Returns `Transaction[]` sorted by date DESC. Scoped to the authenticated user — no cross-user access.
Budget-neutral rows (`budgetNeutral: true`, e.g. a CORUM Life coupon or fee) are never returned,
not even with an `accountId` filter: they belong on the account page, which reads
`GET /api/accounts/{id}/transactions`. Each `Transaction` carries `budgetNeutral`. New method in `TransactionCategorizationController` (already mapped to `/api/transactions`).

## Frontend — Hook

`useTransactions({ from, to, accountId?, categoryId? })` in `features/budget/hooks.ts`. React Query key includes all four params. Enabled only when `from` and `to` are set.

After a successful categorization, `useCategorize` refreshes active budget, dashboard and
account transaction queries. The global list, category detail, inbox and account page rely
on this shared refresh. Calling `refetch` again from a page restarts the same request.

## Page — `/budget/transactions`

New page `BudgetTransactionsPage`.

**Filters bar:**
- Date from / Date to (date inputs)
- Account select (all accounts, optional filter)
- Category select (all categories, optional filter)
- Default: current month, all accounts, all categories

**Results:** `TransactionsList` with `onCategorize` wired, or an `EmptyState` when the period has no transactions. In demo mode `GET /transactions` is served by `mockTransactionSearch` (`demo/data/budget.ts`), which filters the shared ledger like the repository query. The ledger covers every month since January, including salary, categorized spending, and the current cycle's review inbox. Date bounds are inclusive, account and category filters are exact, and results are sorted newest first. A category picked through the demo `PUT /transactions/:id/category` stays visible in transaction searches for the rest of the session. `TransactionRow` shows account name as a sub-text line (left off on an account's own page by `hideAccount`, useful here to identify origin). Its label wraps to two lines before it is cut.

Every demo ledger row belongs to the main checking account. Its account view uses the same search, so it agrees with the global results and the spending breakdown. `categorizeDemoTransaction` replaces the ledger row, and the review inbox derives its rows from the updated ledger. Categorization therefore appears in both transaction views and budget summaries after a refetch, while previous responses stay unchanged.

**Navigation:**
- New "Transactions" tab in budget nav (`budget-nav.ts`), icon `Receipt`, route `/budget/transactions`
- `SpendingPage` gets a "View all transactions" link that navigates to `/budget/transactions` pre-filled with the current period

## Consumers After Refactor

| Page | categories | onCategorize | account shown |
|------|-----------|--------------|---------------|
| `AccountDetailPage` | ✓ (via `useCategories`) | ✓ (via `useCategorize`) | no |
| `CategoryDetailPage` | ✓ (fix) | ✓ (fix) | no |
| `BudgetTransactionsPage` | ✓ | ✓ | yes |
