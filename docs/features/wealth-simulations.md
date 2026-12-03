# Feature: Wealth simulations (what-if scenarios)

> Last updated: 2026-12-01

## Context

Picsou shows what the portfolio is worth and projects goals, but could not answer "what would my
net worth and my goals look like after a 30 % equity crash?". Analysis → Simulations applies a
deterministic shock to the member's current data and shows the result (issue #875).

## How it works

The tab reads four payloads the app already loads and computes everything in the browser:

- `GET /api/analysis/pyramid`: value per class (`tiers[]`, net of the property loan), per account
  inside each class (`tiers[].accounts[]`, gross), the cushion and current-account cash.
- `GET /api/goals`: savings goals, their linked accounts, current total and observed pace
  (`avgMonthlyContribution`).
- `GET /api/analysis/projection?years=20`: the assumed return (the `REFERENCE` scenario's blended
  rate) and the monthly savings (`monthlyInflowEur`).
- `GET /api/analysis/allocation-targets`: monthly essential expenses, used for loss of income.

`simulate()` in `frontend/src/pages/analysis/simulation.ts` is a pure function of those payloads,
the scenario, the assumptions and today's date:

1. Each class value is multiplied by `1 + shock / 100`. Cash (cushion plus current accounts) is a
   class of its own.
2. Property falls on its gross value; the loan does not fall with it. The loan is
   `sum(accounts) - tier.valueEur` and appears as its own row in the per-account table.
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

The Custom button opens a form: one shock per class (−100 % to +200 %), months without income
(0 to 120), and the monthly savings and expenses, empty by default so the detected figures apply.
`parseDraft()` turns the typed text into a scenario; while any field is invalid the form says so
(in the destructive colour, with each invalid field pointing at the message through `aria-describedby`)
and no result is shown, rather than a figure computed from half the input. The message states the
bounds: shocks between −100 % and +200 %, months without income a whole number from 0 to 120.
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
- The result shows no assumptions line and no notice: the change under "After the shock" reads
  like the dashboard's net worth change (arrow, signed amount, share of today's wealth in
  parentheses, coloured by sign), and in the class and account breakdowns only the lines the
  scenario moves take a colour, the others stay in ink. Differences under one cent count as no
  change. With no recurring investment the savings are 0 and recovery can only come from the
  return.
- "Bonds" is not a class of the pyramid: bond funds count as equities there. A per-region or
  bond shock needs the diversification payload and is out of scope of this first version.
- Monte Carlo and historical backtests are out of scope (issue #875).

## Tests

- `simulation.test.ts`: preset crash by class and account, a custom multi-shock scenario with
  expected figures on synthetic holdings, goal slips, unreachable goals, inputs left unchanged.
- `CustomScenarioForm.test.ts`: field parsing, fallbacks, invalid input.
- `SimulationSection.test.tsx`: rendering, preset switch, the coloured change and moved lines,
  error with retry, custom scenario and its invalid state.
- `AnalysisPage.test.tsx`: the page opens for a property its mortgage cancels.
