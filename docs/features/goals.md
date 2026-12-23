# Feature: Goals

> Last updated: 2026-12-17 (a goal's page in one piece: its state, where its pace leads, and its months as bars; the goals list in Astryx the same day; goals gained a type on 2026-12-02, see goal-recurring-investment.md)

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
- **`POST /api/goals/{id}/history/extend`** → `GoalService.extendHistory()`: decrements the effective start by one year and persists it as the new `historyStartMonth`. The goal's page offers it as "Add the twelve months before" under its months (`useExtendGoalHistory`).
- **`POST /api/goals/{id}/history/extend/month`** → `GoalService.extendHistoryByMonth()`: same mechanism but decrements the effective start by a single month — for fine-grained backfill (e.g. only the earlier months of the current year, before goal creation). The goal's page offers it as "Add the month before" beside the other (`useExtendGoalHistoryByMonth`). Both endpoints coexist: yearly jumps and month-by-month refinement.
- Backfilled months have no snapshot data: each shows its objective's line and no bar until the user enters what they put aside.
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
- `frontend/src/pages/goals/GoalDetailPage.tsx` -- The `/goals/:id` page: the card's summary, where the pace leads, the included accounts, the curve, then the months. `/goals/:id/calendar` and `?tab=calendar` land on the months
- `frontend/src/pages/goals/GoalMonths.tsx` -- `GoalMonthsSection`: one bar a month against its objective, the month's dialog (amount put aside, objective), the backfill buttons
- `frontend/src/pages/goals/goal-months.ts` -- `goalOutlook` (the month the pace reaches the target, or how much short it ends), the months' counts and scale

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
| `isOnTrack` from cumulative past months | Single source of truth with the months on the goal's page; lets the user influence the verdict indirectly via overrides + manual contributions | Snapshot-based 3-month average (decoupled from what the calendar shows; could not be influenced by user adjustments) |
| `null` for no history | Distinguishes "no data yet" from "zero contribution"; `isOnTrack` treats null as "benefit of the doubt" | Return zero (would mark new goals as "not on track") |
| `liveBalanceEur()` for currentTotal | Holding accounts show real portfolio value with PnL, not stale sync-time balance | `AccountResponse.currentBalanceEur` (does not reflect live prices) |
| The included accounts as a list of links, each with its balance (2026-12-17) | The member reads which accounts make the total and how much each holds, and opens one in a click | Neutral `Badge` chips with the name only (2026 to 2026-12-17); per-account pastel spans before that |
| The state in words on each savings card, beside a dot (2026-12-17) | The member opens the list to learn whether each goal is keeping up; the old card showed a bar and left them to work it out. The word comes from `savingsGoalState`, the home page's vocabulary, and the sentence under the bar gives the figures behind it: what is left, by which month, how much a month, and what actually went in | A coloured pill alone (removed 2026-11-21: it read as alarming or reassuring with no figure behind it); no state at all (the 2026-11-21 to 2026-12-17 cards) |
| Save stays enabled; each missing field says so under itself on Save | A greyed-out button gave no reason. An over-allocated split refuses the save the same way, its total saying by how much | Disabling Save until the form is complete |
| A single choice for a plan's funded account (`Selector`), boxes to tick for a savings goal's accounts | A plan funds exactly one account; a list of checkboxes that behaved like radio buttons surprised | Checkboxes for both |
| One page for a goal: summary, outlook, curve, then the months (2026-12-17) | Whether the goal keeps up, where it is heading and how each month went answer one question; two tabs hid the months behind a "Calendar" tab that held a second "Calendar" | Overview and Calendar tabs, the calendar with three views (grid, timeline, calendar) |
| No period to pick on the goal's curve | The curve runs from the goal's first month to its deadline, the only span that answers it; seven periods offered views that cut the goal | The shared range selector |
| The outlook sentence tests the amount at the deadline, `currentTotal + avg × monthsLeft` | It is where the dashed line ends, so the sentence and the curve never disagree | Rounding up `(target - current) / avg` alone, which could name a month past a deadline the line reaches |
| One bar a month against a line at its objective | A month is read as an amount against another; a bar shows how far over or short it is | Twelve rings a year in black, grey and green, which said met or not and nothing of how much |
| One dialog per month, two amount fields, one Save; an empty field keeps the computed amount | The old panel had two forms, four buttons and two resets for the same two numbers | A form per correction with its own Save and Reset |

## Gotchas / Pitfalls

- **A `GoalMonthOverride` changes the month's *objective*, never the amount saved.** `getMonthlyEntries` used to put the override into `effective` (the amount saved) while leaving `objective` at the computed value, so a month whose target was lowered to 200 showed "200 saved of 500" whatever the real contribution. `effective` is now `manualActual ?? actual` and `objective` is `override ?? monthlyNeeded`, the semantics `isOnTrackFromPastMonths` always had.
- **Snapshot deltas are weighted by the goal owner's ownership share.** `balance_snapshot` stores 100% of an account's value ([ownership ADR](../decisions/2026-08-01-account-ownership-shares.md)), so `actual` (and through it `isOnTrack` and the calendar) and `avgMonthlyContribution` apply `access::weigh` with the goal member's share, as `currentTotal` already did. Without it, a goal on a 50%-owned property counted the whole account's monthly delta against a target computed on half its value.
- **`avgMonthlyContribution` is a sum over the linked accounts**, each averaged over its own months. It is compared with the goal-level `monthlyNeeded` (`surplus`), so a per-account mean (three accounts saving 100 each reported 100) understated progress by the number of accounts.
- **Accounts can belong to multiple goals**: If an account is linked to two goals, its full balance counts toward both goals' `currentTotal`. There is no "partial allocation."
- **Monthly actual is computed from snapshots, not transactions**: The actual savings for a month is the delta between end-of-month snapshot balances. If snapshots are missing (e.g. new account, no sync), that month will have `null` actual. The points carried back before a property or a loan was added (`carried_back`, [loans.md](./loans.md)) are left out: the step to its first real value is no month's saving.
- **Override does not recalculate monthlyNeeded**: Setting a month override changes the display value for that month but does not affect the computed `monthlyNeeded`. The auto-computed objective is always based on `(target - current) / monthsLeft`.
- **Effective-start to deadline range**: `getMonthlyEntries()` iterates from the effective start month (`min(createdAt, historyStartMonth)`) to the deadline month. If the goal was created mid-month, the first month's actual may be partial. Backfilled months (before `createdAt`) never have snapshot data.
- **`findAllWithAccounts()` uses a custom query**: Goals are fetched with their accounts eagerly loaded to avoid N+1 queries during progress calculation.
- **Account membership is member-scoped (IDOR guard)**: `create`/`update` resolve `accountIds` via `accountRepository.findByIdInAndMemberId(...)`, never the inherited `findAllById`. A caller can only attach accounts they own; a foreign/nonexistent id fails the size check with a generic 400. Do **not** revert this to `findAllById` — that re-opens a cross-member balance-disclosure IDOR (security audit 2026-06-27, CWE-639).

## Tests

- `GoalServiceTest` -- unit tests for progress calculation, monthly entries, overrides, edge cases (deadline passed, no history)
- `GoalDetailPage.test.tsx` -- the page in one piece, the outlook sentence, the curve's points, the old calendar address landing on the months, deletion
- `GoalMonths.test.tsx` -- the count sentence, the months in words, the tab order, the legend, the dialog saving only what changed
- `goal-months.test.ts` -- `goalOutlook`, the months' counts and scale

## Frontend notes

- **Pace on the cards and the home page**: `isOnTrack` is computed and returned by the API and the MCP `GoalTools`. `savingsGoalState` turns it into one state per target: reached once the total meets the target, late once the deadline month has gone by without it, otherwise the API's verdict, and none without a deadline. The home page's goals card and each card on `GoalsPage` show that state as a word beside a dot, red only for late; the to-do card lists each target behind with the monthly amount that would catch up ([home-page.md](./home-page.md)).
- **What a savings card says**: the current total in whole euros "out of" the target, the percentage, a bar, then a table of two rows the member compares: what to put aside a month until the deadline (`monthlyNeeded`, « Par mois jusqu'en avril 2028 »), or without a deadline what is still missing, then what actually went in on average (`avgMonthlyContribution`), or « Rien ces 3 derniers mois ». The average row is left out once the target is reached and while there is no history. A deadline gone by, or a target reached (and by how much it was exceeded), stays a sentence: it is news, not a figure.
- **The form**: a savings goal's accounts are boxes to tick, filed by asset group as on the Accounts page; a plan's funded account is one choice in a `Selector`. Every field is checked on Save, not before, except the expected return, which is checked as typed. The goal type is a `RadioList` whose items say what each type is; an existing goal keeps its type, so editing does not offer it.
- **The goal's page**: the card's state, figures and bar (`SavingsGoalSummary`, shared with the list), then where the pace leads: "At this pace, you will reach 1 400 € in August 2027", or how much short of the target it ends at the deadline (`goalOutlook`). No sentence when nothing went in lately, the target is reached or the deadline has passed: the pace line already says so. A scheduled investment shows `RecurringPlanSummary` and its account's curve, without months.
- **The months**: every month from the goal's start (or the earlier month it was extended to) to its deadline, one button each, with a bar from zero to what was put aside, green when it met its objective and grey when it fell short, and a line at the objective. A month to come, and the month in progress while nothing is known of it, is the dashed outline of its objective; a past month with nothing known keeps the line alone. A dot marks a month corrected by hand. Hovering or focusing a month says it in words; the row is one tab stop, the arrows moving between months, and scrolls sideways past 24 px a month (the smallest target WCAG 2.5.8 allows between touching neighbours), opening on today. The sentence above counts the months gone by that met their objective, the month in progress aside. The legend names only what the bars show.
- **A month's dialog**: "Put aside" (hidden for a month to come) with what the accounts show under it, and "Month's objective" with the computed one. Save sets or deletes only what changed, one request each; an amount must be zero or more, as the API requires.
- **Icons**: `TrendUp`/`TrendDown` come from `@phosphor-icons/react` in the goals pages.
- **Goal detail chart**: the shared `ValueChart`, without a period to pick. The included accounts' balance from the goal's first month, ending on today's balance, which the page states above; from there a green dashed line at the last three months' pace (`avgMonthlyContribution`) to the deadline, `forecast` on two points only; a grey dashed line at the target (`level`); a "Today" line when the axis runs past it. The deadline ends the axis even without a pace line, so the time left shows. A scheduled investment draws its account's value from its first payment.

## Links

- Related feature: [Bank sync](./bank-sync.md) (provides balance snapshots)
- Related feature: [Price service](./price-service.md) (EUR conversion for account balances)
