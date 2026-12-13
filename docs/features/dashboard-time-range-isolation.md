# Feature: Dashboard Time Range Isolation

> Last updated: 2026-12-13

## Context

The Dashboard displays net worth history, account distribution, and goals. The time range selector (24H, 7D, 1M, 3M, YTD, 1Y, ALL) controls both the chart data and the PnL displayed in the hero card. The `range` state lives in `DashboardPage` and is passed to `NetWorthChart` as a prop.

## How it works

The dashboard fetches its payload once via `useDashboard()` (no range parameter). The backend returns 12 months of top-level net-worth history (`netWorthHistory`, `split=false`).

Both the dashboard and `/api/history` walk the snapshot dates in order. Each account keeps
its latest weighted balance and invested amount until the next observation. Only insurer
contracts can carry a statement in from before the window. A single contract uses a direct
date lookup. Several contracts share one query for their latest statements.
Those statements add no dates to the chart. Live valuations replace any point for today.

- In the default **net worth** mode for `7D`, `1M`, `3M`, `YTD`, and `1Y`, `DashboardPage` passes `data.netWorthHistory` directly to `NetWorthChart` (which filters it client-side) and disables the separate `useHistory` query — eliminating a redundant `/api/history` round-trip on initial load and making range switches instant without unmounting the page.
- `useHistory` is only enabled when the chart needs data outside that 12-month net-worth window: `ALL` (1200 months), or a filtered wealth mode (`gross` / `financial`). Both `useHistory` and `usePnl` preserve previous data across range changes for the same account set (`placeholderData`) so switching ranges never flashes a skeleton or bleeds another account's values.
- In `24H` mode, `useNetWorthIntraday` drives the chart and `useHistory` stays disabled.
- `RealEstateSummaryCard` is gated to members who have at least one visible `REAL_ESTATE` or `SCPI` account, and `usePortfolio` reuses the shared `['accounts']` TanStack Query cache via `fetchQuery` instead of firing a duplicate `GET /api/accounts`.

### Key files

- `frontend/src/pages/dashboard/DashboardPage.tsx` — Page layout, owns `range` state, calculates trend over selected period, passes `range`/`onRangeChange` to chart
- `frontend/src/components/shared/NetWorthChart.tsx` — Chart with `range`/`onRangeChange` props, `filterByRange()` client-side filter
- `frontend/src/components/shared/TimeRangeSelector.tsx` — Time range button controls (1D, 7D, 1M, 3M, YTD, 1Y, ALL)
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
historyForRange = filterByRange(netWorthHistory, range)  (useMemo)
  ↓
Trend = last point of filtered data − first point of filtered data
  ↓
Hero card shows trend for the selected period
  ↓
NetWorthChart receives range + onRangeChange as props
  ↓
User clicks "3M" → DashboardPage.setRange('3M')
  ↓
Both hero trend AND chart update to reflect 3M period
  ↓
Distribution and goals: unaffected by range (no range dependency).
In financial wealth mode the distribution donut additionally mirrors the
hero filter (checking, loans, real estate, physical precious metals, peer
loans and OTHER excluded), so the donut never shows a category the figure
excludes. A peer loan never reaches the donut (the backend keeps it out of
`distribution`); the hero and the curve read `assets`, where the same filter
drops it.
```

## Trend calculation

The dashboard hero shows net worth change over the selected time range. The frontend filters `netWorthHistory` by the selected range, then computes:

```typescript
const startValue = historyForRange[0].total
const endValue = historyForRange[historyForRange.length - 1].total
const trend = endValue - startValue
const trendPct = (trend / startValue) * 100
```

This replaces the previous approach that compared against an arbitrary second-to-last point. The trend now always reflects the chart's selected period.

## Optional invested data

`DashboardData.netWorthHistory` items have an optional `invested` field. When present, the chart renders:
- A dashed `invested` line alongside the `total` area
- A signed, color-coded `pnl` row in the tooltip (green/red amount only, no visible "Gain / Loss" label, with a screen-reader-only `dashboard.portfolioPerformance` label)
- A custom legend with solid (total) and dashed (invested) indicators

When `invested` is absent or undefined, the chart and tooltip show only the `total` line. The `NetWorthTooltip` component uses a `hasInvested` flag to conditionally render invested-related sections.

## Dashboard chart row layout

The dashboard chart row uses fixed-height cards (`420px`) for the PnL chart and
the distribution/allocation card. `DistributionPie` keeps both tab panels inside
the same bounded content area: the pie legend scrolls if needed, and the
allocation treemap fills the available height. This prevents the whole grid row
from growing when the user switches between "Distribution" and "Allocation".

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Client-side filtering in `NetWorthChart` | Single API call, instant range switching, no extra backend work | Separate API call per range — backend ignores the `range` param anyway, would duplicate requests |
| `range` state in `DashboardPage` (lifted from `NetWorthChart`) | Both hero trend and chart must react to range changes — single source of truth | State inside `NetWorthChart` only — trend was disconnected from range selection |
| Default range `'1Y'` | Matches the 12 months of data the backend returns. Consistent with user expectations. | `'ALL'` — identical to 1Y given backend data window |
| Responsive `TimeRangeSelector` buttons | Smaller padding/font on mobile (`px-1.5 text-[11px]`), larger on `sm:` breakpoint. `flex-wrap` for overflow. | Fixed size — overflows on small screens |
| Derive trend from filtered history array | No backend field needed; trend always matches the visible chart period | Add backend field — redundant since history already has the data |
| Fixed-height chart cards | Tab content has different natural heights; a fixed row prevents card resizing on tab switches | Let the grid auto-size each tab panel — causes the PnL card to jump too |

## Gotchas / Pitfalls

- **Backend always returns 12 months on `/api/dashboard`**: `DashboardService.buildNetWorthHistory()` returns 12 months by default. `'ALL'` switches to `/api/history` with `months=1200`, and `gross`/`financial` wealth modes query `/api/history` for their filtered account set.

- **`filterByRange()` uses `new Date()` at filter time**: The cutoff date is computed on each range change relative to "now". If the page stays open across midnight, the filtered window shifts accordingly.

- **`NetWorthChart` is used elsewhere**: It's a shared component in `components/shared/`. The `TimeRangeSelector` is now always rendered inside it. If another page uses `NetWorthChart`, it will also show the range selector.

- **Trend needs at least 2 history points**: If `historyForRange` has fewer than 2 entries, `startValue` defaults to `0`, and the trend shows the full net worth as "gain." This is acceptable — a single data point means the account was just created.
- **`useMemo` must be before conditional return**: In `DashboardPage`, the `historyForRange` memo is computed before the `if (isLoading) return` guard. React requires hooks to be called in the same order on every render. Placing hooks after an early return causes error #310 (too many re-renders).

- **`invested` is optional in history items**: Some data sources (e.g., bank sync) don't provide invested amounts. The chart and tooltip handle the absence gracefully. Don't assume `invested` exists without checking.

## Tests

Covered by `frontend/src/pages/dashboard/DashboardPage.test.tsx` (range isolation, `netWorthHistory` reuse, `RealEstateSummaryCard` gating) and `frontend/src/features/accounts/hooks.test.tsx` (`usePortfolio` cache deduplication, `useHistory`/`usePnl` range-only `placeholderData`). Manual verification:

1. Open Dashboard
2. Click range buttons in the chart → only chart data changes, hero/distribution/goals stay static
3. Toggle Distribution / Allocation → chart row card heights stay fixed
4. Verify range buttons are usable on mobile viewport (no overflow)
5. Refresh page → chart defaults to 1Y

## Links

- Related ADR: [Component-local state for UI filters](../decisions/2026-04-05-component-local-state-for-ui-filters.md)
