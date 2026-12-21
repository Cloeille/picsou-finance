# Feature: Wealth simulations (what-if scenarios)

> Last updated: 2026-12-17

## Context

Picsou shows what the portfolio is worth and projects goals, but could not answer "what would my
net worth and my goals look like after a 30 % equity crash?". Analysis → Simulations applies a
deterministic shock to the member's current data and shows the result (issue #875). The tab is
labelled Scénarios.

## How it works

The tab reads four payloads the app already loads and computes everything in the browser:

- `GET /api/analysis/pyramid`: value per class (`tiers[]`, net of the property loan), per account
  inside each class (`tiers[].accounts[]`, net), the cushion and current-account cash.
  A financed asset also carries `grossValueEur`, the amount exposed to a price change.
- `GET /api/goals`: savings goals, their linked accounts, current total and observed pace
  (`avgMonthlyContribution`).
- `GET /api/analysis/projection?years=20`: the assumed return (the `REFERENCE` scenario's blended
  rate) and the monthly savings (`monthlyInflowEur`).
- `GET /api/analysis/allocation-targets`: monthly essential expenses, used for loss of income.
- `GET /api/dashboard`: the net worth the result starts from (see "Starting from the dashboard").

`simulate()` in `frontend/src/pages/analysis/simulation.ts` is a pure function of those payloads,
the scenario, the assumptions and today's date:

1. Each class value is multiplied by `1 + shock / 100`. Cash (cushion plus current accounts) is a
   class of its own.
2. Property falls on its gross value while the loan stays fixed. The loan is
   `sum(grossValueEur ?? valueEur) - tier.valueEur` and appears as its own row in the per-account table.
3. Loss of income for N months removes N × monthly expenses and pauses savings for N months.
   The expenses appear as their own row in both tables, so each table adds up to the result.
4. Recovery is the number of months for the shocked wealth to reach today's level again, saving
   the monthly amount after the paused months and compounding the assumed return monthly. Capped
   at 600 months, shown as "not reached" beyond.
5. Each savings goal loses what the shock takes from its linked accounts and keeps its observed
   pace, with no return (as the goal page counts it). The expected month before and after the
   shock, and the slip, are shown. A goal with no observed pace has no date. A linked account the
   pyramid does not list (hidden, or a pocket) is shocked by its account type, the same mapping
   as `WealthTier.of`, at the member's `sharePercent`, like the goal's `currentTotal`.

### Starting from the dashboard

The result starts from the dashboard's net worth, the figure the member already knows. The
pyramid's total leaves out non-property loans, credit cards and money lent to relatives (peer
loans), so the tab used to open on "net worth today: 341 700 €" beside a dashboard reading
294 525 €. The difference, `totalNetWorth − pyramid total`, is shown as a row of its own in both
tables ("Other loans, cards and loans to friends and family") and carried over unchanged: a
market shock does not move a car loan. The row is left out when the two figures agree to the
euro. Recovery is still computed on the shocked assets alone: the return applies to what is
invested, not to the debts.

### How the tab says it

- **A selector, not a row of chips.** The presets sit in an Astryx `Selector` (a bottom sheet on
  a phone), grouped as Markets, Past crises and Economy and income, each option described by
  what it does ("Stocks and ETFs −50 %, real estate −15 % and crypto −70 %"). `PRESET_GROUPS`
  lists them, and a test fails if a preset is in no group. Under the selector, the same
  description in a sentence: "Shock applied: …".
- **A table first.** Three rows: the net worth today, after the shock with the change under it
  (−p % beside the euros, in the loss colour), and how long it takes to come back, or "Not within
  50 years". The savings and the return the duration rests on, and the months without income when
  there are some, are behind that row's info icon. Past a year, the duration reads in years and
  months. It was two sentences until 2026-12-17, the figures buried in them.
- **Before and after in one card.** A segmented control switches between the class and the
  account breakdowns, which share one table: today, then after the shock with the change under it
  in whole euros. The change takes the gain or loss colour through `signedAmountClass`; a debt
  that does not move stays in ink. On a phone, today's figure folds under each name. The
  expenses paid without income come last in both, so each table reads down to the total.
- **Goals in words.** Each savings goal says when it was due and when it would be, with an amber
  badge for the delay. A goal already at its target says so ("already reached, then reached
  again in …") instead of "still expected this month": `GoalImpact.reached` carries it.
- **Amounts in whole euros.** A what-if has no use for cents.

### Presets

The labels say the shock in plain words (French: "Bourse en baisse de 20 %", "Crise financière de 2008", "6 mois sans revenus"), with a non-breaking space before the percent sign.

| Preset | Shocks |
|---|---|
| Stocks down 20%, 35% or 50% | equities −20 %, −35 % or −50 % |
| 2008 financial crisis | equities −50 %, property −15 %, crypto −70 % |
| 2020 Covid crash | equities −34 %, crypto −50 % |
| Interest rates rise | equities −10 %, property −15 % |
| 6% inflation for 3 years | cash loses its real value at 6 % a year for 3 years (−16.04 %) |
| Crypto down 75% | crypto −75 % |
| 6 months without income | 6 months without income |

### Custom scenario

Choosing Custom opens a form: one shock per class (−100 % to +200 %), months without income
(0 to 120), and the monthly savings and expenses, empty by default so the detected figures apply;
each says so under its label ("Leave empty to keep 300 €"). No placeholders: Astryx draws one
nearly as dark as a typed value, and "300" in an empty field read as an amount already entered.
`parseDraft()` turns the typed text into a scenario; while any field is invalid, that field says
what is wrong under itself, with its bounds, and the result gives way to "Fix the highlighted
fields to see the result", rather than a figure computed from half the input. The shock columns
are only as many as keep every label on one line, so the fields line up by their tops and an
error pushes nothing beside it.
Amounts are strict: digits with `.` or `,` separators, so `100abc` is invalid rather than read as 100.
The separators must also form a reading `parseAmount` does not have to guess: one decimal separator
(`12,50`), one kind repeated between groups of three (`1.000.000`), or one kind grouping the digits
before the other as decimal (`12.500,50`). `1,2,3`, `1..2` and `1,,2` are invalid rather than read as 1.23.
An expenses field filled in with `0` states zero expenses and overrides the detected figure: the
months without income then cost nothing. Only an empty field with no detected expenses, or a preset
without expenses, shows the missing-expenses prompt.

### Key files

- `frontend/src/pages/analysis/simulation.ts`: the engine and the presets
- `frontend/src/pages/analysis/SimulationSection.tsx`: the tab
- `frontend/src/pages/analysis/CustomScenarioForm.tsx`: the custom scenario form
- `frontend/src/pages/analysis/AnalysisPage.tsx`: tab registration

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Computed in the browser from existing payloads | A simulation never writes anything, needs no new endpoint and works in demo mode with the existing fixtures. Same approach as the custom projection rate (`custom-projection.ts`). | A `POST /api/analysis/simulations` endpoint: a second copy of the aggregation for no new data. |
| Classes are the pyramid tiers plus cash | The pyramid already values every account once with the member's share applied, and splits wrappers line by line. | Re-deriving the class from the account type: wrong for a PEA holding a bond ETF. |
| Goals keep their observed pace, with no return | Matches what the goals page shows ("on track" uses the same average). | Applying the projection return to goals: two different dates for the same goal. |

## Gotchas / Pitfalls

- Nothing is persisted: the tab only reads queries. No snapshot, goal or account is changed.
- Loss of income needs the monthly essential expenses (Analysis targets). Without them the tab
  asks for them instead of showing a result with no impact.
- A failed goals, projection or targets query shows an error with a retry, never a result built
  on the fallback values (no goals, no return, no expenses).
- The Analysis page opens as soon as some account carries a value, even at zero net wealth: a
  property fully offset by its mortgage still loses money under a property shock.
- Changes under one euro count as no change, since the tables show whole euros. With no
  recurring investment the savings are 0, the recovery sentence says the return alone brings the
  net worth back, and with no return either it says it does not come back.
- "Bonds" is not a class of the pyramid: bond funds count as equities there. A per-region or
  bond shock needs the diversification payload and is out of scope of this first version.
- Monte Carlo and historical backtests are out of scope (issue #875).

## Tests

- `simulation.test.ts`: preset crash by class and account, a custom multi-shock scenario with
  expected figures on synthetic holdings, goal slips, a goal already reached, unreachable goals,
  inputs left unchanged, every preset in one group.
- `CustomScenarioForm.test.ts`: field parsing, fallbacks, invalid input, the bounds each field
  message states.
- `SimulationSection.test.tsx`: the dashboard's net worth as the start with the rest carried
  over, the recovery sentence and its "never", the account view and its coloured change, the
  goal slip and the reached goal, each preset described in the list, missing expenses, the
  income loss last in both tables, the custom scenario with a per-field error, privacy masking.
- `AnalysisPage.test.tsx`: the page opens for a property its mortgage cancels.
