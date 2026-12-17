# Feature: Goals

> Last updated: 2026-12-17 (the goals list in Astryx: state and what is left on each card, a form that says what is missing under each field; goals gained a type on 2026-12-02, see goal-recurring-investment.md)

> **Goals now have a type.** This note describes `SAVINGS_TARGET`, which is what every goal was
> and still is by default. The second shape — a monthly investment with no target and no deadline
> — is documented in [goal-recurring-investment.md](./goal-recurring-investment.md), along with
> the removal of `chk_goal_deadline`, a V2 constraint that had been silently blocking every
> update to an expired goal.

## Context

Picsou lets users define savings goals with a target amount and deadline. Goals are linked to one or more accounts (M:N relationship). Progress is computed from the current balances of linked accounts compared to the target. Monthly tracking shows how much has been saved each month versus how much is needed, with optional per-month overrides.

## How it works

### Goal-Account relationship

A `Goal` has a M:N relationship with `Account` via the `goal_account` join table. An account can belong to multiple goals, and a goal can have multiple accounts. When progress is calculated, the balances of all linked accounts are summed.

### Progress calculation

`GoalService.toProgressResponse()` computes:

- **currentTotal**: Sum of `liveBalanceEur()` across all linked accounts. For holding accounts, this uses live prices from `PriceService` (with PnL). For cash accounts, falls back to stored balance converted to EUR.
- **percentComplete**: `(currentTotal / targetAmount) * 100`, rounded to 4 decimal places.
- **monthsLeft**: `ChronoUnit.MONTHS.between(today, deadline)`, minimum 0.
- **monthlyNeeded**: `(target - currentTotal) / monthsLeft`. If deadline has passed, the entire remaining amount is the monthly need.
- **avgMonthlyContribution**: Average monthly balance increase over the last 3 months across all linked accounts, computed from `BalanceSnapshot` history. **Fallback for manually-tracked goals**: when no linked account has snapshot data (`accountsWithData == 0`), the average is computed from the recorded `GoalManualContribution` entries instead (sum ÷ count), so backfilled manual history refines the figure. Returns `null` only when neither source has data. Displayed in the UI but no longer drives `isOnTrack`.
- **isOnTrack**: `Σ effective(past months) >= Σ objective(past months)`. `effective` = `manualActual ?? snapshot-delta` (months with neither are skipped). `objective` = `override ?? monthlyNeeded`. "Past" = strictly before the current month (current month is in progress). Returns `true` when the goal has no `createdAt`, no past month, or no past month with data (benefit of the doubt).

### Monthly tracking

`GoalService.getMonthlyEntries()` generates a month-by-month breakdown from the *effective start month* to the deadline. The effective start is the goal's `createdAt` month, unless `Goal.historyStartMonth` is set to an earlier month (see **History backfill** below). For each month:

- **objective**: The auto-computed `monthlyNeeded`.
- **actual**: The real balance delta for that month (from snapshots: end-of-month balance minus end-of-previous-month balance). `null` for future months.
- **manualActual**: A manually entered contribution amount (from `GoalManualContribution`). Takes precedence over computed actual.
- **override**: A per-month override for the objective (from `GoalMonthOverride`). Stored but tracked alongside the auto-computed value.
- **effective**: `manualActual` if set, otherwise `actual`.

### Overrides and manual contributions

Two separate override mechanisms:

- **GoalMonthOverride**: Overrides the monthly savings *objective* for a specific month. Useful when the user plans to save more or less than the computed target.
- **GoalManualContribution**: Overrides the monthly savings *actual* for a specific month. Useful when the user wants to track contributions that don't appear in account balances (e.g. cash savings).

### History backfill (before goal creation)

Users often start a goal in Picsou after they've already been saving for it. The backfill feature lets them extend the calendar *earlier* than the goal's creation date so they can record that prior history (typically as manual contributions).

- **`Goal.historyStartMonth`** (`VARCHAR(7)`, nullable, format `"YYYY-MM"`): when set and earlier than the `createdAt` month, the monthly calendar starts from this month. `null` keeps the default (`createdAt`-derived) start. Added in migration `V32__goal_history_start.sql`.
- **`GoalService.effectiveStartMonth(goal)`**: returns `min(createdAt month, historyStartMonth)` — the single source of truth for where the calendar begins.
- **`POST /api/goals/{id}/history/extend`** → `GoalService.extendHistory()`: decrements the effective start by one year and persists it as the new `historyStartMonth`. The frontend exposes this via a slim "+ Add {year}" card above the calendar (`useExtendGoalHistory`), where `year = earliestRenderedYear - 1`.
- **`POST /api/goals/{id}/history/extend/month`** → `GoalService.extendHistoryByMonth()`: same mechanism but decrements the effective start by a single month — for fine-grained backfill (e.g. only the earlier months of the current year, before goal creation). The frontend exposes this via a "+ previous month" card prepended to the earliest year's month row in the grid (`useExtendGoalHistoryByMonth`). Both endpoints coexist: yearly jumps and month-by-month refinement.
- Backfilled months have no snapshot data, so they render empty until the user fills them in manually.
- **`isOnTrack` is deliberately NOT affected by backfill**: it stays anchored to `createdAt` (`isOnTrackFromPastMonths` is unchanged). Backfill is history-only — when actuals come from linked accounts, extending the window backwards must not retroactively change the "on track" verdict. Backfilled manual contributions *do* feed `avgMonthlyContribution` (see above), refining the "average monthly" figure for manually-tracked goals.

### Key files

- `backend-rs/src/wealth/goals/` -- Business logic: CRUD, progress calculation, monthly tracking, overrides
- `backend-rs/src/wealth/goals/mod.rs` -- REST endpoints under `/api/goals/`
- `backend-rs/src/wealth/goals/repo.rs` -- JPA entity: name, targetAmount, deadline, M:N accounts, `historyStartMonth`
- `backend-rs/migrations/V32__goal_history_start.sql` -- adds the nullable `history_start_month` column
- `GoalMonthOverride.java` -- Per-month objective override (goal_id, yearMonth, amount)
- `GoalManualContribution.java` -- Per-month actual override (goal_id, yearMonth, amount)
- `backend-rs/src/wealth/goals/repo.rs` -- `findAllWithAccounts()` for eager fetching
- `backend-rs/src/wealth/goals/repo.rs` -- Override lookup by goal + month
- `backend-rs/src/wealth/goals/repo.rs` -- Contribution lookup by goal + month
- `frontend/src/pages/goals/GoalsPage.tsx` -- The list: one section per goal type, each card's `MoreMenu` (named after its goal), the create/edit dialog and the delete confirmation
- `frontend/src/pages/goals/GoalCards.tsx` -- `SavingsGoalCard` and `RecurringPlanCard`
- `frontend/src/pages/goals/GoalForm.tsx` -- The create/edit form inside the dialog; `goal-form-state.ts` holds its state shape
- `frontend/src/pages/goals/plan-math.ts` -- `savingsGoalState` (reached, on track, late), plan status and schedule
- `frontend/src/pages/goals/GoalDetailPage.tsx` -- Dedicated `/goals/:id` detail page with Overview (`NetWorthChart`, pacing stats, linked account links) and Calendar tabs (`/goals/:id/calendar` opens directly on the Calendar tab)
- `frontend/src/pages/goals/GoalCalendarPage.tsx` -- Monthly calendar view (`GoalCalendarSection`) with donut rings, overrides, manual contributions

### Flow

```
Create goal (name, targetAmount, deadline, accountIds)
        |
        v
GoalService.create() --> save Goal with linked accounts
        |
        v
GoalService.toProgressResponse()
        |
        +-- sum liveBalanceEur() per account --> currentTotal
        +-- compute monthsLeft, monthlyNeeded
        +-- calculateAvgMonthlyContribution() from snapshots
        +-- determine isOnTrack
        |
        v
Get monthly entries:
        |
        v
GoalService.getMonthlyEntries(goalId)
        |
        +-- for each month from creation to deadline:
        |       +-- calculateActualForMonth() from snapshots
        |       +-- lookup GoalManualContribution
        |       +-- lookup GoalMonthOverride
        |       +-- build GoalMonthEntryResponse
        |
        v
Set month override:
GoalService.setMonthOverride(goalId, yearMonth, amount)
        --> upsert GoalMonthOverride
        --> return updated entry
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| M:N goal-account relationship | A savings goal often spans multiple accounts (checking + savings + PEA) | One account per goal (too restrictive) |
| Snapshot-based actual calculation | Uses existing BalanceSnapshot data; no need for a separate transaction import | Dedicated savings transaction table |
| Separate override + manual contribution | Different semantics: override changes the target, manual contribution changes the actual | Single override field (loses information) |
| 3-month average for `avgMonthlyContribution` | Short enough to reflect recent behavior, long enough to smooth out noise | 6-month or 12-month average (too slow to reflect changes) |
| `isOnTrack` from cumulative past months | Single source of truth with the `/goals/:id/calendar` view; lets the user influence the verdict indirectly via overrides + manual contributions | Snapshot-based 3-month average (decoupled from what the calendar shows; could not be influenced by user adjustments) |
| `null` for no history | Distinguishes "no data yet" from "zero contribution"; `isOnTrack` treats null as "benefit of the doubt" | Return zero (would mark new goals as "not on track") |
| `liveBalanceEur()` for currentTotal | Holding accounts show real portfolio value with PnL, not stale sync-time balance | `AccountResponse.currentBalanceEur` (does not reflect live prices) |
| `<Badge variant="secondary">` for account chips | Uses theme semantic tokens (luma preset); consistent with rest of the UI | Per-account pastel `<span>` with `style={{ background: a.color }}` |
| The state in words on each savings card, beside a dot (2026-12-17) | The member opens the list to learn whether each goal is keeping up; the old card showed a bar and left them to work it out. The word comes from `savingsGoalState`, the home page's vocabulary, and the sentence under the bar gives the figures behind it: what is left, by which month, how much a month, and what actually went in | A coloured pill alone (removed 2026-11-21: it read as alarming or reassuring with no figure behind it); no state at all (the 2026-11-21 to 2026-12-17 cards) |
| Save stays enabled; each missing field says so under itself on Save | A greyed-out button gave no reason. Only an over-allocated split greys it out, because the member is looking at the total that went past | Disabling Save until the form is complete |
| A single choice for a plan's funded account (`Selector`), boxes to tick for a savings goal's accounts | A plan funds exactly one account; a list of checkboxes that behaved like radio buttons surprised | Checkboxes for both |

## Gotchas / Pitfalls

- **A `GoalMonthOverride` changes the month's *objective*, never the amount saved.** `getMonthlyEntries` used to put the override into `effective` (the amount saved) while leaving `objective` at the computed value, so a month whose target was lowered to 200 showed "200 saved of 500" whatever the real contribution. `effective` is now `manualActual ?? actual` and `objective` is `override ?? monthlyNeeded`, the semantics `isOnTrackFromPastMonths` always had.
- **Snapshot deltas are weighted by the goal owner's ownership share.** `balance_snapshot` stores 100% of an account's value ([ownership ADR](../decisions/2026-08-01-account-ownership-shares.md)), so `actual` (and through it `isOnTrack` and the calendar) and `avgMonthlyContribution` apply `access::weigh` with the goal member's share, as `currentTotal` already did. Without it, a goal on a 50%-owned property counted the whole account's monthly delta against a target computed on half its value.
- **`avgMonthlyContribution` is a sum over the linked accounts**, each averaged over its own months. It is compared with the goal-level `monthlyNeeded` (`surplus`), so a per-account mean (three accounts saving 100 each reported 100) understated progress by the number of accounts.
- **Accounts can belong to multiple goals**: If an account is linked to two goals, its full balance counts toward both goals' `currentTotal`. There is no "partial allocation."
- **Monthly actual is computed from snapshots, not transactions**: The actual savings for a month is the delta between end-of-month snapshot balances. If snapshots are missing (e.g. new account, no sync), that month will have `null` actual.
- **Override does not recalculate monthlyNeeded**: Setting a month override changes the display value for that month but does not affect the computed `monthlyNeeded`. The auto-computed objective is always based on `(target - current) / monthsLeft`.
- **Effective-start to deadline range**: `getMonthlyEntries()` iterates from the effective start month (`min(createdAt, historyStartMonth)`) to the deadline month. If the goal was created mid-month, the first month's actual may be partial. Backfilled months (before `createdAt`) never have snapshot data.
- **`findAllWithAccounts()` uses a custom query**: Goals are fetched with their accounts eagerly loaded to avoid N+1 queries during progress calculation.
- **Account membership is member-scoped (IDOR guard)**: `create`/`update` resolve `accountIds` via `accountRepository.findByIdInAndMemberId(...)`, never the inherited `findAllById`. A caller can only attach accounts they own; a foreign/nonexistent id fails the size check with a generic 400. Do **not** revert this to `findAllById` — that re-opens a cross-member balance-disclosure IDOR (security audit 2026-06-27, CWE-639).

## Tests

- `GoalServiceTest` -- unit tests for progress calculation, monthly entries, overrides, edge cases (deadline passed, no history)

## Frontend notes

- **Account chips** use `<Badge variant="secondary">` — theme-aware, no per-account color. The `ACCOUNT_COLORS` palette is still used elsewhere (ColorPicker, AccountCard, FinaryTab) but not in goal cards.
- **Pace on the cards and the home page**: `isOnTrack` is computed and returned by the API and the MCP `GoalTools`. `savingsGoalState` turns it into one state per target: reached once the total meets the target, late once the deadline month has gone by without it, otherwise the API's verdict, and none without a deadline. The home page's goals card and each card on `GoalsPage` show that state as a word beside a dot, red only for late; the to-do card lists each target behind with the monthly amount that would catch up ([home-page.md](./home-page.md)).
- **What a savings card says**: the current total in whole euros "out of" the target, the percentage, a bar, then one sentence: what is left by which month and how much that is a month (`monthlyNeeded`), or that the deadline has passed, or that the target is reached and by how much it was exceeded. A second line gives the average contribution (`avgMonthlyContribution`), or says nothing went in lately; it is left out once the target is reached and while there is no history.
- **The form**: a savings goal's accounts are boxes to tick, filed by asset group as on the Accounts page; a plan's funded account is one choice in a `Selector`. Every field is checked on Save, not before, except the expected return, which is checked as typed. The goal type is a `RadioList` whose items say what each type is; an existing goal keeps its type, so editing does not offer it.
- **Calendar badges**: "manu." uses `variant="secondary"`, "modif." uses `variant="outline"` — no raw Tailwind color overrides.
- **Icons**: `TrendUp`/`TrendDown` come from `@phosphor-icons/react` in the goals pages.
- **Goal detail chart**: `GoalDetailPage` reuses the shared `NetWorthChart` with the optional `target`, `projection`, and `todayMs` props. The chart draws:
  - A dashed `var(--chart-3)` ideal trajectory from `(goal.createdAt, balanceAtCreation)` to `(goal.deadline, goal.targetAmount)`, where `balanceAtCreation` is the first history point at or after `goal.createdAt`. Using the baseline (not zero) keeps the trajectory in the same reference frame as the live area, so the visual matches the `isOnTrack` verdict the API returns.
  - A dotted `var(--muted-foreground)` "at current pace" projection from `(today, currentTotal)` to `(goal.deadline, currentTotal + avgMonthlyContribution * monthsLeft)`, rendered as an `Area` with a faint left→right gradient so the chart fades into the future rather than cutting net at today. Skipped when `avgMonthlyContribution` is null (no history yet).
  - A vertical "today" reference line marking the boundary between past data and future projection. Only drawn when a target/projection extends past the data.
  - When `target` is set, history is cropped on the left to `target.startDate`. On the `ALL` range, the X axis is stretched right up to the deadline so the projection beyond today is visible.
  - The goal detail page passes `showInvested={false}` to declutter the legend (capital-invested is irrelevant for a savings goal).
  - The `target`/`projection`/`todayMs` props are opt-in: Dashboard / Accounts / AccountDetail don't pass them and remain unchanged.

## Links

- Related feature: [Bank sync](./bank-sync.md) (provides balance snapshots)
- Related feature: [Price service](./price-service.md) (EUR conversion for account balances)
