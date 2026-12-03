# Feature: Goal Calendar — Grid View (donuts)

> Last updated: 2026-12-02 (full month names, localized objective label, WCAG AA destructive text, 0% ring cap fix, container-driven calendar & timeline views)

## Context

The "Grid" view of `GoalCalendarPage` displays past months as interactive donut cards. Each donut shows the effective amount and the percentage of the monthly savings objective achieved. The original 52px SVG rings (6-column grid, percentage only) were replaced with 80px cards showing amount + percentage, overflow support (>100%), and compact formatting for large amounts.

## How it works

### Key files

- `frontend/src/pages/goals/GoalCalendarPage.tsx` — entire component: `ProgressRing`, `getProgressColor`, `YearGridView`, skeleton, `MonthDetailPanel`
- `frontend/src/pages/goals/GoalCalendarPage.test.tsx` — title, whole-euro labels, current-month scroll, legend

### Page title

`PageHeader` gets `surtitle={t('goals.calendar')}` and `title={goal.name}`, as on `AccountDetailPage`. A sentence template ("Calendrier de {{name}}") cannot elide in French ("de Apport") and pushed the H1 past the mobile width, where `PageHeader` truncates it.

### Components

**`ProgressRing`** — 80px SVG, stroke 8px, rotated -90° so the arc starts at the top:
- Background track: `var(--muted)`, stroke 8px
- Base arc: `min(pct, 1) × circumference`, `stroke-linecap="butt"` on overflow or `0%` (prevents a stray rounded dot at 12 o'clock when `baseFilled === 0`), `"round"` otherwise
- Bonus arc (overflow > 100%): color `var(--foreground)` (`COLORS.overshoot`, Ledger Ink), same stroke width as the track so it never spills over the ring, `min(pct−1, 1) × circumference`, `stroke-linecap="round"` except when full circle → `"butt"` (avoids bump at junction)

**`getProgressColor`** — returns `color` (arc/bar), `textColor` (percentage ink), `pct` (raw ratio), `label` (`string | null`):

| Condition | Arc / bar color | Percent text color |
|-----------|-----------------|--------------------|
| Future / no data | `var(--muted)` | `var(--muted-foreground)` |
| ratio < 60% | `oklch(from var(--destructive) calc(l + 0.15) c h)` | `var(--destructive)` (WCAG AA) |
| 60% ≤ ratio < 100% | `var(--muted-foreground)` | same as arc |
| ratio ≥ 100% | `var(--chart-4)` | `var(--primary)` |

When `objective === 0`, non-negative savings count as achieved (`ratio = 1`), while negative savings stay unachieved (`ratio = 0`).

**Amounts** — every ring amount and objective goes through `money.amount(value, 'EUR', { maximumFractionDigits: 0 })`: whole euros (`985 €`, `1 373 €`), masked in privacy mode. One unit for the whole grid, so a row never mixes `984,72 €` with `1 k €`, and the objective matches the header's `1 373,33 €` to the euro.

**`YearGridView`** — one `<Card>` per year, a wrapping `grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-3` so full month names and localized `Objectif XXX €` labels breathe cleanly without truncation at any container width. No horizontal scroll. Each month is a `<button type="button">` with:
1. Full capitalized month name (`text-sm font-semibold`, `text-primary` on the current month)
2. `ProgressRing` + absolute text overlay: amount 12px bold in `text-foreground` (Ledger Ink), percent 12px semibold in the status text color
3. Localized `{t('goals.objectiveShort')} XXX €` (`Objectif` / `Target` / `Ziel` / `Objetivo`)

**`CalendarGridView` & `TimelineView`** — share `@container` on the left column so layouts respond to the actual column width beside the 360px side panel:
- `CalendarGridView` uses `grid-cols-[repeat(auto-fill,minmax(10.5rem,1fr))]` with uniform-height cards showing full month names, the standard `h-2` pill progress bar, saved amount (or `goals.noData`), and the monthly objective on past, current, and future months (no `···` placeholders).
- `TimelineView` stacks vertically on narrow containers and switches to horizontal rows at `@xl:`, showing both saved and objective amounts with `tabular-nums`.

The current month carries `aria-current="date"` and is scrolled into view once on mount (`scrollIntoView({ block: 'nearest' })`). Its `scroll-mb-28` keeps the year card's bottom edge and the legend above the mobile bottom nav.

A legend below the cards shows two 16px `ProgressRing`s: `goals.legendProgress` (share of the month's objective reached, `94%`, neutral `var(--muted-foreground)` arc) and `goals.legendOvershoot` (above the objective, `+8%`, `var(--foreground)` overshoot arc over `var(--chart-4)` base arc).

### Inner text — cases

| Situation | Line 1 | Line 2 |
|-----------|--------|--------|
| No data | `–` (13px muted, centered) | — |
| 0–100% | whole-euro `effective` | `XX%` |
| > 100% | whole-euro `effective` | `+XX%` |

### Indicator dots

- Ledger Ink dot (`bg-foreground`) at `top-[3px] right-[3px]`: monthly objective manually overridden (`entry.override != null`)
- Emerald dot (`bg-primary`): manually declared contribution (`entry.manualActual != null`). Takes priority over the override dot when both are set.

### Selection state

- Selected: `border-primary bg-primary/5`
- Unselected: `border-border hover:bg-accent/50`

### Page layout — edit panel placement (responsive)

The selected month's `MonthDetailPanel` is shown *beside* the calendar, not stacked below it:

- **Desktop (`≥ lg`)**: a 2-column grid `grid lg:grid-cols-[1fr_360px] items-start` — active view on the left (`min-w-0`), a `lg:sticky lg:top-4` right column on the right. The right column always renders (panel when a month is selected, a hint card otherwise) so the grid never collapses → no layout shift.
- **Mobile/tablet (`< lg`)**: the panel renders in a `Sheet side="bottom"` (shadcn). A local `matchMedia('(min-width: 1024px)')` flag (`isDesktop`) gates `open={!!selectedEntry && !isDesktop}` so the sheet never opens on desktop (where the overlay would otherwise darken the screen behind the visible side panel). An `sr-only` `SheetTitle`/`SheetDescription` satisfies Radix Dialog a11y.
- `MonthDetailPanel` takes an optional `className` (the sheet passes `border-0 bg-transparent shadow-none` to avoid a nested-card look) and uses a single-column inner grid — Tailwind media queries are viewport-based, so `md:grid-cols-2` would have split inside the narrow 360px panel.

### History backfill card

A slim `<Card>` above the 2-column layout offers "+ Add {year}" (`goals.addYear`), where `year = earliestRenderedYear - 1`. It calls `useExtendGoalHistory()` → `POST /goals/{id}/history/extend`, extending the calendar one year earlier. See [goals.md](./goals.md) → *History backfill*.

Additionally, a dashed **"+ previous month"** card (`goals.addPreviousMonth`) is prepended to the *earliest* year's month row inside `YearGridView` (gated on `year === years[0].year`). It calls `useExtendGoalHistoryByMonth()` → `POST /goals/{id}/history/extend/month`, extending the calendar one month earlier per click — for fine-grained backfill of the months before goal creation (e.g. the earlier months of the current year). Crossing January makes a previous-year card appear. Same grid cell as the month buttons; shows a `Plus` icon (or `Loader2` while pending).

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Custom SVG (two `<circle>`) | Full control over the bonus arc, no dependency | `recharts` (no access to `stroke-dasharray` for overflow) |
| `var(--chart-4)` arc + `var(--primary)` text + `var(--foreground)` overshoot | Keeps the achieved base ring and overshoot arc ≥ 3:1 against the card, track, and each other in both light and dark modes (enforced in `theme-contrast.test.ts`), while achieved percentage text uses `var(--primary)` for AA contrast | Hardcoded hex colors or lightening `--primary` (off-palette or lower contrast) |
| Wrapping `auto-fill` grid, 8.5rem minimum cell | Every month visible at any width; full month names, the 80px ring, and the localized objective label all fit without truncation | `overflow-x-auto` single row (hid the recent months behind a scroller with no affordance, #282); cramped 6rem cells (forced abbreviated months and `obj.`) |
| Whole euros via `money.amount` | One unit per row, objective matches the header | `money.compact` (precision follows each value's magnitude, so `984,72 €` sat beside `1 k €`) |
| Bonus arc capped at 100% bonus | Beyond 200% total, the visual doesn't change; the real % stays readable in the text | Multi-turn arc (complex and unreadable) |

## Gotchas / Pitfalls

- **Tailwind v4 + CSS vars**: `hsl(var(--primary))` is invalid in Tailwind v4 (vars are in `oklch`). Use `var(--primary)` directly in SVG `stroke` attributes or inline styles. `color-mix(in oklch, ...)` works; wrapping oklch vars in `hsl()` renders as transparent.
- **`stroke-linecap="butt"` at 100% bonus**: if the bonus arc reaches exactly the circumference with `"round"`, the rounded endpoints overlap and create a visible bump at the top. Detect `bonusFilled >= circ - 0.1` to switch to `"butt"`.
- **`var(--border)` in dark mode** = `oklch(1 0 0 / 10%)` (white at 10% opacity) — nearly invisible as a background track. Use `var(--muted)` instead.
- **`textColor` vs `color`**: achieved months (`≥ 100%`) pair a `var(--chart-4)` arc with `var(--primary)` text, low-progress months (`< 60%`) pair a lightened destructive arc with `var(--destructive)` text for WCAG AA contrast, mid-range months (`60%–99%`) use `var(--muted-foreground)` for both, and missing/future months pair a `var(--muted)` track with `var(--muted-foreground)` text. The amount above it always stays `text-foreground` (Ledger Ink).
- **`TimelineView` / `CalendarGridView` are independent** — they do not share `ProgressRing`; edit the donut grid without affecting them.
- **`MonthDetailPanel` is now rendered in two places** (sticky desktop column *and* mobile bottom sheet) from the same `selectedEntry`. Its inner grid must stay single-column (viewport-based media queries break inside the narrow panel) and all amount inputs use the shared `NumericInput` (comma/point tolerant).

## Tests

`GoalCalendarPage.test.tsx` renders the page with mocked goal hooks and a fixed date. It checks that the goal name is the H1, ring amounts and objectives are whole euros with no `k`, the current month is `aria-current="date"` and scrolled into view, and the legend renders. Layout (wrapping, label sizes) is checked by screenshots of the demo build at 1440×900 and 390×844. In `e2e/goals.spec.ts`, Playwright opens demo goal 2's calendar at 390×844 with a pinned clock and checks that all 12 past/current month buttons sit inside the viewport.

## Links

- Feature backend: [goals.md](./goals.md)
- ADR: [2026-04-08-css-relative-color-syntax.md](../decisions/2026-04-08-css-relative-color-syntax.md)
