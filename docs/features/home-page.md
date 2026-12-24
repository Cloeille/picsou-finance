# Feature: Home page

> Last updated: 2026-12-23

## Context

The dashboard answered "how much do I have", but not "what should I do" or "where is this month
going". A failed bank was a banner, the transactions to categorize sat in the Budget's fifth tab,
and the hero set an investment performance under the whole net worth, unlabelled. The redesigned
home page ([ADR](../decisions/2026-12-16-astryx-redesign.md)) puts the figure, what needs a
decision and the month so far on one screen, and one period drives every figure of the page.

## How it works

The top of the page is three Astryx cards in a grid sized by the page's own width (container
queries): three columns from about 1040 px of content, two from about 670 px, one below.

- **Header.** The title, one period control (`1M`, `3M`, `1Y`, `ALL`, default `1Y`) and the sync
  button. Below 40rem of header width the period fills its row and the sync button keeps its icon.
- **Wealth card** (`WealthCard`). A Net / Gross / Financial segmented control with an explanation,
  the figure, its change over the period named with that period ("+40 444 € (+15,9 %) over 12
  months"), the curve (`ValueChart`, shared with the accounts page) and, when there is debt, what the member owns, owes and
  repays each month. The change is the figure minus the first reading inside the period. With
  fewer than two readings, no change is claimed and no curve is drawn. On the wide grid the card
  ends level with the to-do and month cards beside it: the curve takes the room that column
  leaves over (220 px at least), so no blank band sits under the balance sheet. The balance sheet is
  a table (`FactTable`), one figure a line, its label at the start and its amount at the end: side
  by side, three different figures read as one run (2026-12-17 design pass).
- **To do** (`TodoCard`, built by `buildTodo` in `home-todo.ts`), in order of urgency: one line for
  every failed bank connection (opens the sync dialog), the transactions to categorize (links to
  `/budget/transactions?show=toReview`), the recurring payments detection found and nobody has
  confirmed or ignored yet, as one count (links to `/budget/subscriptions`), each credit card's coming debit (links to the account), each savings goal off
  track with the monthly amount that would catch up (links to the goal). A due date already past
  is the statement a deferred-debit card has debited: it is left out. Each line starts with its
  icon at the list's icon size (20 px), as in the Settings lists. A click anywhere on the row,
  padding included, opens it.
- **This month** (`MonthCard`). A table of three rows: money in and money out over the current
  budget cycle, then the amount left on the cycle's last day once the known dues are paid (« Restant
  au 31 décembre 2026 », « Manquant au … » when short): the Budget's figure (`useMonthOutlook`,
  see [budget](./budget.md#this-month)), so the two pages agree. Under it, a bar of the share of
  income spent, red once spending passes income. What the amount takes off is behind the title's
  info icon. A link opens the Budget.

Below the grid:

- **Pinned accounts** (`FavouriteAccounts`): one card each, with the balance and its performance
  over the page period, named with that period. A pinned loan shows what is owed in neutral ink.
- **Allocation** (`AllocationCard`): where the money sits, by the Accounts page's groups and with
  their labels (`allocationRows` in `home-allocation.ts`, groups from
  `features/accounts/asset-groups.ts`). One green bar per group on a shared baseline, largest
  first, with the amount and the share. It reads the backend's `distribution`, which leaves debts
  and money lent out; in financial mode it keeps the accounts the figure counts. A group whose
  sum is zero or negative (an overdrawn current account) is left out of the rows and the total.
- **Goals** (`GoalsCard`): the three target goals closest to done, each with its bar, the amount
  saved against the target and, only when the goal has a deadline, whether it keeps pace: an
  emerald dot for « Dans les temps », a red one for « En retard » (a delay is one of red's three
  uses). The header link counts the others.
- **Debts** (`LiabilitiesCard`), only when there is one: each debt's amount in neutral ink, a
  loan's repayment bar and the share repaid, a card's amount due and debit date
  ([dashboard-liabilities-card.md](./dashboard-liabilities-card.md)).

Three columns from about 1040 px of content, the debts card spanning two below that. The property
summary and the list of positions left the home page for the Accounts page, under its Real estate
and All filters: they detail one family of accounts, which is what that page filters by.

### Key files

- `frontend/src/pages/dashboard/DashboardPage.tsx` — page, period and mode state, lazy dialogs
- `frontend/src/pages/dashboard/WealthCard.tsx` — figure, change, curve
- `frontend/src/components/shared/ValueChart.tsx` — one amount over time, also on the accounts page
- `frontend/src/pages/dashboard/wealth-mode.ts` — accounts each mode adds up
- `frontend/src/lib/periods.ts` — period start, history months, points in range, shared with the accounts page
- `frontend/src/pages/dashboard/home-todo.ts`, `TodoCard.tsx` — the to-do list
- `frontend/src/pages/dashboard/MonthCard.tsx` — the current cycle
- `frontend/src/pages/dashboard/AllocationCard.tsx`, `home-allocation.ts` — the allocation
- `frontend/src/features/accounts/asset-groups.ts` — account type to group, shared with Accounts
- `frontend/src/pages/dashboard/GoalsCard.tsx`, `LiabilitiesCard.tsx`, `FavouriteAccounts.tsx`
- `frontend/src/lib/chart-axis.ts` — `calendarAxis`, `calendarTicks`, `calendarTickLabel`: time-axis labels

### Flow

```
useDashboard() ──► netWorthHistory (12 months) ──┐
                                                  ├─► pointsInRange(range, now) ─► change + curve
useHistory(ids of the mode, months) ─────────────┘   (net mode up to 1Y reads the payload;
                                                      ALL or another mode asks /api/history)
useBankSyncStatus + useUncategorized + liabilities + goals ─► buildTodo ─► TodoCard
useMonthOutlook() ─► MonthCard (cycle flow + recurring dues)
distribution (filtered in financial mode) ─► allocationRows ─► AllocationCard
goalSummaries ─► GoalsCard          liabilities ─► LiabilitiesCard
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| One period for the page | The change, the curve and the pinned accounts' performance answer the same question | A period inside the chart card: the hero and the chart disagreed |
| 1M, 3M, 1Y, All | On a household's wealth, mostly property and savings, 24 hours and 7 days show noise | Keep 24H/7D/YTD: they stay on a holding's own chart |
| Change of the figure, not portfolio PnL | The figure is what the member reads; its change is what they expect beside it | PnL under the net worth: read as a rise of everything |
| Calendar ticks on a time scale | Labels on whole hours (up to 2 days), midnights (up to 10), Mondays (up to 45), month or year starts, by the local clock, thinned to the chart's own width once it has measured itself, keeping the latest, or January for months; months rather than one or two year labels just past eighteen months (`calendarAxis`), and a January month label reads its year | Recharts' sample ticks: uneven, crowded on phones |
| Ranked bars in one green for the allocation | Shares of a whole beside their amounts read at a glance; one hue keeps colour for status | The donut with one hue per account: twenty slices, a legend to decode |
| Allocation by the Accounts page's groups | The member meets the same families on both pages | Account by account: the long tail drowns the picture |
| Goal pace only with a deadline | Without a date, "on track" means nothing | A pace on every goal |
| Short period labels in English, German and Spanish (1M, 3M, 1Y) | "3 Monate", "3 months", "3 meses" are cut in four equal segments on a 360 px phone | Hug-width segments: the control stops short of the sync button |

## Gotchas / Pitfalls

- `now` is read once per page life (`useState`), so the period, the cards and the tests agree on
  "today". A page left open over midnight keeps yesterday's period until it is reopened.
- `useHistory` stays idle on an empty selection (financial mode with no investment): the card
  treats that as an empty curve, not as one still loading.
- Recharts clones the tooltip with its own `label` prop (the hovered x): the series name is passed
  as `seriesName`.
- A new period re-mounts the curve (`key` on the `Area`): Recharts would otherwise morph the old
  points into the new ones by index.
- A goal's state and a debt's amount sit in the item's label row, not in Astryx's end column: that
  column takes each row's own width, so the bars below would end at a different place per row.
- The demo's history has monthly points, so one month shows two readings; a real instance has
  daily snapshots.

## Tests

- `DashboardPage.test.tsx` — modes, period, balance sheet, to-do links, goals (pace, order,
  empty state), debts card, loading and error, lazy dialogs
- `MonthCard.test.tsx`, `ValueChart.test.tsx`, `periods.test.ts`, `home-todo.test.ts`,
  `home-allocation.test.ts`, `LiabilitiesCard.test.tsx`, `FavouriteAccounts.test.tsx`
- `AccountsPage.test.tsx` — the property summary under Real estate, the positions under All
- `chart-axis.test.tsx` — calendar ticks and labels, day ticks on midnights and hour ticks on
  whole hours; `ValueChart.test.tsx` adds the hour to the tooltip of a day's curve
- e2e: `auth.spec.ts`, `app-shell-scroll.spec.ts` wait for "Patrimoine net"; `narrow-cards.spec.ts`
  checks the bottom cards whole at 768 px; `home-wealth-card.spec.ts` checks at 1440 px that a
  taller to-do column grows the curve rather than a blank band under the balance sheet, that the
  balance sheet takes the card in thirds, and at 375 px that the repayments take their own row

## Links

- Related ADR: [Astryx redesign](../decisions/2026-12-16-astryx-redesign.md)
- Related: [dashboard-time-range-isolation.md](./dashboard-time-range-isolation.md)
- Related: [christmas-mode.md](./christmas-mode.md) — the snow, its button in the header and the
  presents, from 1 December to 6 January
