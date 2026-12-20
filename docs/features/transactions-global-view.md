# Global Transaction View & Transaction Component

> Last updated: 2026-12-17

## Summary

Three related improvements shipped together:

1. **Fix** — wire up inline category editing in `CategoryDetailPage` (`/budget/spending/:id`)
2. **Shared components** — `TransactionRow` (atomic row) + `TransactionDetailSheet` (detail modal) used everywhere
3. **Global view** — the Budget's Operations tab (`/budget/transactions`): every operation of a period across accounts, as a dense table with search, account and category filters, totals, and the category changed in the row

## Shared Components

### `TransactionRow` (`components/shared/TransactionRow.tsx`)

Pure presentational row. No state, no fetching.

Props:
- `transaction: Transaction`
- `logoUrlFor?: (brandId: number | null | undefined) => string | null`
- `onClick?: (tx: Transaction) => void`

Displays: merchant avatar, name, category badge (plain text, not interactive), amount, "Manuel" badge. Full row is clickable when `onClick` is provided.

### `TransactionDetailSheet` (`components/shared/TransactionDetailSheet.tsx`)

A `DetailPanel` (`components/shared/DetailPanel.tsx`): an Astryx `Drawer` at the side from 768 px,
which keeps the list in sight, and an Astryx `BottomSheet` on a phone. The panel keeps the last
operation drawn while it slides out, so its content does not blank during the exit.

Props:
- `transaction: Transaction | null`
- `categories?: Category[]`
- `onCategorize?: (tx: Transaction, categoryId: number) => void`
- `onEdit?: (tx: Transaction) => void`
- `onDelete?: (txId: number) => Promise<void>`
- peer-loan actions (`onCreatePeerLoan`, `onAssignRepayment` and their `can…` guards)
- `open: boolean`
- `onClose: () => void`

Content: the operation's name as the panel's title, its raw description under it when it differs,
the merchant's picture beside the amount and the long date, the account, then the category in the
same `CategoryPicker` as the Operations table. Choosing a category files the operation at once and
closes the panel: there is no Confirm button. Every caller passes `useFileOperations`
(`pages/budget/useFileOperations.ts`), so the notice "<operation> filed under <category>" offers
Undo for ten seconds on the Budget, on a category's page and on an account's page alike. A
manual operation gets Edit and Delete along the bottom edge; Delete asks first in `ConfirmDialog`
and the panel stays open under it, so a failed attempt can be retried.

### `TransactionsList` (refactored)

The input updates immediately while React reuses the rendered day groups until
the deferred filter changes. Search still checks the displayed label, raw text
and merchant separately. All matches stay mounted for keyboard and browser search.

Refactored to use `TransactionRow` + `TransactionDetailSheet`. Removes the inline category picker that was previously embedded. Retains: date grouping, search bar, Card wrapper (Astryx `Card`, `Heading` and search `TextInput`). When the card is shown with no rows (an account without transactions, or a search that matches nothing) it renders an `EmptyState` instead of a blank body.

On an account's own page it gets `singleAccount`: it opens on the latest month with a transaction, the month named once above its first day, and a "Show <month>" button adds the previous month that has one; a search still looks through every month. Its rows get `hideAccount`. `hidesTitle` leaves the card's title to a tab that already names it (a livret's); its month headings then rise from level 3 to level 2, so the page's outline skips no level.

## Fix — CategoryDetailPage

`CategoryDetailPage` was missing `categories` and `onCategorize` props on `TransactionsList`. Fix: import `useCategories` from `features/budget/hooks` and pass a categorize handler, mirroring `AccountDetailPage` (both now go through `useFileOperations`).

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

`useCategorizeMany` files several operations at once, or puts them back with `categoryId: null`:
the Operations tab's own changes, its bulk action and every Undo. It refreshes the same queries as
`useCategorize`, once per batch, and even when one request failed, since the others may have gone
through.

After a successful categorization, `useCategorize` refreshes active budget, dashboard and
account transaction queries. The global list, category detail, inbox and account page rely
on this shared refresh. Calling `refetch` again from a page restarts the same request.

## Page — `/budget/transactions`

`BudgetTransactionsPage` holds a `SegmentedControl` (every operation, or with `?show=toReview`
the queue of `CategorizeTab`), passed to either tab as the start of its first line. Every operation
is `OperationsTab` (`pages/budget/OperationsTab.tsx`, pure helpers in `operations.ts`).

**To classify** (`CategorizeTab`): one row per operation without a category, avatar, title, day
(written as on the Operations tab, `shortDay`) and amount, then the category field
(`CategoryPicker`, shared with the Operations rows: a light button until first pressed, then the
Astryx `Selector`, a bottom sheet on a phone). Choosing a category is the whole gesture: the row
leaves at once and is filed through `useCategorizeMany`; the notice says where it went and offers
"Undo" (`categoryId: null`, the row comes back) and "Create a rule" (see `budget-rules.md`) for ten
seconds. A failure brings the row back with an error notice. The focus moves to the next row's field.
No category is preselected and no AI suggestion is shown on the rows. The search appears past three
rows; "Automate" (`DropdownMenu`) holds Categorize with AI, Recategorize, Manage rules and, for an
admin, the AI settings.

**Period:** the line of the filter above also holds a `SegmentedControl` Cycle | Year | Dates and,
except for Dates, the `PeriodNavigator`. Cycle and Year read the Budget's shared anchor
(`BudgetPeriodContext`), so the tab shows the period the This month tab shows. The cycle is cut in
the browser by `cycleRange` (`period-navigator-helpers.ts`), on the same days as the server's
`cycle_for`; until the member's start day has loaded the tab shows a skeleton and asks for nothing,
and a settings read that fails falls back to the calendar month. Dates starts from the range on
screen and shows one Astryx `DateRangeInput` (a calendar for both bounds, a bottom sheet on a phone),
which hands back a range in order and has nothing to clear, so the range is never half empty nor
upside down.

**Filters:** one line under it: the search (the displayed label, the bank wording and the merchant
name), then an account `Selector` and a category `Selector` (with a search, in sections Spending,
Income, Savings and transfers; a sub-category names its parent under it). Below 36rem of tab width
the search keeps its line beside a "Filters" button, which says how many filters are on
("Filters (1)"), and the two selectors, labelled, wait in a sheet with "Show operations" and, when
one is set, "Clear filters": side by side they left 167px each at 375px, where "Toutes les
catégories" needs about 200, and on lines of their own they pushed the first operation below the
fold. Both open as a bottom sheet on a phone (`presentation="adaptive"`).

**Summary:** the card opens on the number of rows shown, alone on its line, and closes, as a
statement does, on what they add up to: money in over money out, each figure under the amounts it
sums (a `group` named "Totals"), one pair per currency (`currencyTotals`): an amount is in its
row's `nativeCurrency`, and two currencies are never added together. Beside the count, the two
sums made one long run of figures. With rows ticked, the line above the rows (a `group` named
"Actions on the selection") shows the count, a rule, the net total of the ticked rows, a "Move to…" `Selector` that
files them all and "Unselect all"; it then sticks to the top of the scroll area, in the card's
colour, with a drawn rule under it once rows pass beneath. Both states keep one height and the
card's padding, so ticking a row moves nothing. It is not Astryx's `TableSelectionToolbar`: that
grey band bled into the card's padding and, sticky, overlapped the first row.

The tick column is 48px instead of Astryx's 36px: as the first column of a card it takes the card's
20px padding, and at 36px the 20px tick spilled 6px past the line the card's text starts on. Ticks
and amounts now line up with that text, on both sides.

**Rows:** an Astryx `Table` (dense, row dividers, selection) from 36rem up, by `useWidthTier`: a
Date column on wide cards (the date joins the account under the name on medium ones), the operation
(avatar, name as a button that opens `TransactionDetailSheet`, "Manual" badge, account), its
category and its amount. Below 36rem the rows are a list of buttons: avatar, name, then category,
date and account, wrapping rather than cut, and the amount; a row opens the detail
sheet, where the category changes. 200 rows are drawn at first, then "Show N more": the Table
cannot window rows whose cells the caller renders, and the totals still cover every row.

**Category in the row:** the cell shows the category (or "To categorize") as a light button drawn
like the `Selector`'s ghost trigger; the `Selector` itself mounts, open with its search focused, on
the first press. A closed `Selector` keeps every option in the page: mounted on every row, a year of
operations drew some 2,400 options and took a second. Choosing a category files the row at once
(`useCategorizeMany`, `createRule: false`) and a notification says so with "Undo" for ten seconds;
Undo puts back the category each row had, `null` for a row that had none (the backend's
`{ categoryId: null }` returns it to the queue). Choosing the category a row already has sends
nothing.

**Peer loans:** from the detail sheet a cash outflow can become a loan to a relative and a cash
inflow a repayment of one (`CreatePeerLoanDialog`, `AssignRepaymentDialog`), as before.

In demo mode `GET /transactions` is served by `mockTransactionSearch` (`demo/data/budget.ts`), which filters the shared ledger like the repository query. The ledger covers every month since January, including salary, categorized spending, and the current cycle's review inbox. Date bounds are inclusive, account and category filters are exact, and results are sorted newest first. A category picked through the demo `PUT /transactions/:id/category` stays visible in transaction searches for the rest of the session.

Every demo ledger row belongs to the main checking account. Its account view uses the same search, so it agrees with the global results and the spending breakdown. `categorizeDemoTransaction` replaces the ledger row, and the review inbox derives its rows from the updated ledger. Categorization therefore appears in both transaction views and budget summaries after a refetch, while previous responses stay unchanged.

**Navigation:**
- New "Transactions" tab in budget nav (`budget-nav.ts`), icon `Receipt`, route `/budget/transactions`
- `SpendingPage` gets a "View all transactions" link that navigates to `/budget/transactions` pre-filled with the current period

## Consumers After Refactor

| Page | categories | onCategorize | account shown |
|------|-----------|--------------|---------------|
| `AccountDetailPage` | ✓ (via `useCategories`) | ✓ (via `useFileOperations`) | no |
| `CategoryDetailPage` | ✓ (fix) | ✓ (via `useFileOperations`) | no |
| `OperationsTab` (`/budget/transactions`) | ✓ | ✓ (in the row, the detail sheet and in bulk) | yes |
