# Feature: Dashboard Time Range Isolation

> Last updated: 2026-12-16

## Context

The home page shows net worth history, the change of the figure over a period, account
distribution and goals. One period control in the page header (1M, 3M, 1Y, All) drives the
figure's change, the curve and the pinned accounts' performance. The `range` state lives in
`DashboardPage`. The home page itself is described in [home-page.md](./home-page.md).

## How it works

The dashboard fetches its payload once via `useDashboard()` (no range parameter). The backend returns 12 months of top-level net-worth history (`netWorthHistory`, `split=false`).

Both the dashboard and `/api/history` walk the snapshot dates in order. Each account keeps
its latest weighted balance and invested amount until the next observation. Only insurer
contracts can carry a statement in from before the window. A single contract uses a direct
date lookup. Several contracts share one query for their latest statements.
Those statements add no dates to the chart. Live valuations replace any point for today.

- In the default **net worth** mode for `1M`, `3M` and `1Y`, `WealthCard` filters `data.netWorthHistory` client-side (`pointsInRange`) and disables the separate `useHistory` query — eliminating a redundant `/api/history` round-trip on initial load and making range switches instant without unmounting the page.
- `useHistory` is only enabled when the chart needs data outside that 12-month net-worth window: `ALL` (1200 months), or a filtered wealth mode (`gross` / `financial`). Both `useHistory` and `usePnl` preserve previous data across range changes for the same account set (`placeholderData`) so switching ranges never flashes a skeleton or bleeds another account's values.
- The home page no longer offers 24 hours, 7 days or the year to date: on a household's wealth they show noise. `NetWorthChart` and its `TimeRangeSelector`, intraday included, stay on an account's own page.
- `RealEstateSummaryCard` is gated to members who have at least one visible `REAL_ESTATE` or `SCPI` account, and `usePortfolio` reuses the shared `['accounts']` TanStack Query cache via `fetchQuery` instead of firing a duplicate `GET /api/accounts`.

### Key files

- `frontend/src/pages/dashboard/DashboardPage.tsx` — owns `range` (default `'1Y'`) and the wealth mode, passes them down
- `frontend/src/pages/dashboard/WealthCard.tsx` — picks the history source, computes the change over the period
- `frontend/src/pages/dashboard/home-period.ts` — `rangeStart`, `historyMonths`, `pnlFromDate`, `pointsInRange`
- `backend-rs/src/accounts/dashboard.rs` — `buildNetWorthHistory()` always fetches last 12 months

### Flow

```
DashboardPage mounts
  ↓
useDashboard() fetches /api/dashboard (no range param)
  ↓
Backend returns 12 months of history + distribution + goals
  ↓
DashboardPage owns range state (default: '1Y')
  ↓
points = pointsInRange(history, range, now)  (useMemo in WealthCard)
  ↓
Change = displayed figure − first point of the period
  ↓
User clicks "3 mois" → DashboardPage.setRange('3M')
  ↓
The change, the curve and the pinned accounts' performance follow
  ↓
Distribution and goals: unaffected by range (no range dependency).
In financial wealth mode the distribution donut additionally mirrors the
figure's filter (checking, loans, real estate, physical precious metals, peer
loans and OTHER excluded), so the donut never shows a category the figure
excludes. A peer loan never reaches the donut (the backend keeps it out of
`distribution`); the figure and the curve read `assets`, where the same filter
drops it.
```

## Change over the period

The wealth card shows how the displayed figure moved over the selected period, named with that
period ("over 12 months"):

```typescript
const first = points.length >= 2 ? points[0].total : null
const delta = first != null ? value - first : null
const share = first ? delta / Math.abs(first) : null
```

`value` is the live figure of the selected mode, so the change ends on what the card shows. With
fewer than two readings in the period, no change is shown and no curve is drawn.

## Optional invested data

`DashboardData.netWorthHistory` items have an optional `invested` field. The home curve plots
`total` only; `NetWorthChart`, used on account pages, still draws the dashed invested line and the
signed performance row in its tooltip when `invested` is present.

## Chart row layout

`DistributionPie` keeps both tab panels inside the same bounded content area: the pie legend
scrolls if needed, and the allocation treemap fills the available height, so the card does not
grow when the user switches between "Distribution" and "Allocation".

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Client-side filtering of `netWorthHistory` | Single API call, instant range switching, no extra backend work | Separate API call per range — backend ignores the `range` param anyway, would duplicate requests |
| `range` state in `DashboardPage` | The change, the curve and the pinned accounts must react to the same period | State inside the chart — the change was disconnected from the selected range |
| Default range `'1Y'` | Matches the 12 months of data the backend returns | `'ALL'` — needs `/api/history` on every visit |
| Change measured from the first reading of the period | No backend field needed; the change always matches the visible curve | Add a backend field — redundant since history already has the data |

## Gotchas / Pitfalls

- **Backend always returns 12 months on `/api/dashboard`**: `DashboardService.buildNetWorthHistory()` returns 12 months by default. `'ALL'` switches to `/api/history` with `months=1200`, and `gross`/`financial` wealth modes query `/api/history` for their filtered account set.
- **"Today" is read once per page life**: `DashboardPage` keeps `now` in state, so a page left open across midnight keeps yesterday's period until it is reopened.
- **The change needs at least 2 readings**: with fewer, the card shows neither a change nor a curve rather than the whole figure as a gain.
- **Hooks before the early returns**: `DashboardPage` returns early while loading and on error; every hook sits above those returns (React error #310 otherwise).
- **`invested` is optional in history items**: Some data sources (e.g., bank sync) don't provide invested amounts. Don't assume `invested` exists without checking.

## Tests

Covered by `frontend/src/pages/dashboard/DashboardPage.test.tsx` (range isolation, `netWorthHistory` reuse, the change over the period, `RealEstateSummaryCard` gating), `home-period.test.ts` (period starts in local time) and `frontend/src/features/accounts/hooks.test.tsx` (`usePortfolio` cache deduplication, `useHistory`/`usePnl` range-only `placeholderData`).

## Links

- Related ADR: [Component-local state for UI filters](../decisions/2026-04-05-component-local-state-for-ui-filters.md)
