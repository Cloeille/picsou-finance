# Feature: Home page

> Last updated: 2026-12-16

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
  months"), the curve (`WealthChart`) and, when there is debt, what the member owns, owes and
  repays each month. The change is the figure minus the first reading inside the period. With
  fewer than two readings, no change is claimed and no curve is drawn.
- **To do** (`TodoCard`, built by `buildTodo` in `home-todo.ts`), in order of urgency: one line for
  every failed bank connection (opens the sync dialog), the transactions to categorize (links to
  `/budget/review`), each credit card's coming debit (links to the account), each savings goal off
  track with the monthly amount that would catch up (links to the goal). A due date already past
  is the statement a deferred-debit card has debited: it is left out.
- **This month** (`MonthCard`). Money in, money out and what is left over the current budget
  cycle (`useCashflow('CYCLE')`; transfers between the member's accounts do not count), a bar of
  the share of income spent, red once spending passes income, and a link to the Budget.

Below the grid, unchanged for now: pinned accounts (their performance follows the page period),
the distribution donut, the property summary, goals, liabilities and holdings.

### Key files

- `frontend/src/pages/dashboard/DashboardPage.tsx` — page, period and mode state, lazy dialogs
- `frontend/src/pages/dashboard/WealthCard.tsx`, `WealthChart.tsx` — figure, change, curve
- `frontend/src/pages/dashboard/wealth-mode.ts` — accounts each mode adds up
- `frontend/src/pages/dashboard/home-period.ts` — period start, history months, points in range
- `frontend/src/pages/dashboard/home-todo.ts`, `TodoCard.tsx` — the to-do list
- `frontend/src/pages/dashboard/MonthCard.tsx` — the current cycle
- `frontend/src/lib/chart-axis.ts` — `calendarTicks`, `calendarTickLabel`: time-axis labels

### Flow

```
useDashboard() ──► netWorthHistory (12 months) ──┐
                                                  ├─► pointsInRange(range, now) ─► change + curve
useHistory(ids of the mode, months) ─────────────┘   (net mode up to 1Y reads the payload;
                                                      ALL or another mode asks /api/history)
useBankSyncStatus + useUncategorized + liabilities + goals ─► buildTodo ─► TodoCard
useCashflow('CYCLE') ─► MonthCard
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| One period for the page | The change, the curve and the pinned accounts' performance answer the same question | A period inside the chart card: the hero and the chart disagreed |
| 1M, 3M, 1Y, All | On a household's wealth, mostly property and savings, 24 hours and 7 days show noise | Keep 24H/7D/YTD: they stay on an account's own chart |
| Change of the figure, not portfolio PnL | The figure is what the member reads; its change is what they expect beside it | PnL under the net worth: read as a rise of everything |
| Calendar ticks on a time scale | Labels on month starts or Mondays, thinned to the chart's own width, keeping the latest | Recharts' sample ticks: uneven, crowded on phones |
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
- The demo's history has monthly points, so one month shows two readings; a real instance has
  daily snapshots.

## Tests

- `DashboardPage.test.tsx` — modes, period, balance sheet, to-do links, loading and error, lazy
  dialogs, property summary gating
- `MonthCard.test.tsx`, `WealthChart.test.tsx`, `home-period.test.ts`, `home-todo.test.ts`
- `chart-axis.test.tsx` — calendar ticks and labels
- e2e: `auth.spec.ts`, `app-shell-scroll.spec.ts` wait for "Patrimoine net"

## Links

- Related ADR: [Astryx redesign](../decisions/2026-12-16-astryx-redesign.md)
- Related: [dashboard-time-range-isolation.md](./dashboard-time-range-isolation.md)
