# Feature: Wealth pyramid (Analysis)

> Last updated: 2026-12-21

## Context

The Dashboard and Accounts pages measure wealth; nothing said whether it was **well built**. The
Analysis section (`/analysis`) places every asset on the investment pyramid — emergency fund,
property, listed equity, crypto, alternatives — compares the result to targets the member owns,
and scores it out of 100.

Two account types were added for it: `ASSURANCE_VIE` and `SCPI`. The pyramid names both, and no
existing type carried them — a life-insurance policy entered as `OTHER` or `SAVINGS` would have
been scored as an alternative asset or as emergency cash.

## How it works

### Classification

`WealthTier.of(AccountType)` is an **exhaustive switch with no `default`**, so a new account type
stops the compilation there rather than falling into a catch-all. (The frontend's `TYPE_TO_GROUP`
documents the opposite failure: a type added to the enum but not to the map made those accounts
silently vanish from a chart. A `Map` cannot have this property; a switch expression can.)

| Tier | Account types |
|---|---|
| `SAFETY_NET` | `SAVINGS`, `LEP`, `LIVRET_A`, `LDDS`, `LIVRET_JEUNE`, `PEL`, `CEL` — and `CHECKING`, which the service then sets aside (below) |
| `REAL_ESTATE` | `REAL_ESTATE`, `SCPI` (and `LOAN`, only so the switch stays total — loans never enter as assets) |
| `EQUITY` | `PEA`, `COMPTE_TITRES`, `BROKERAGE`, `EMPLOYEE_SAVINGS`, `ASSURANCE_VIE`, `PER` |
| `CRYPTO` | `CRYPTO` |
| `ALTERNATIVE` | `PRECIOUS_METALS`, `CROWDFUNDING`, `OTHER` |

`CROWDFUNDING` (issue #902) is a bond on a project, real-estate or business: the risk is the
project's and its developer's, not the property's, so it sits with the alternatives rather than
with `REAL_ESTATE`. It is a valued balance like `SCPI` (`is_ledger()` is false), and its asset
class is `INVESTMENT`, so money paid into it counts as a contribution.

This is **not** `AccountsPage.ASSET_FILTER_MAP`, and PR1 does not touch it: the filters group
accounts the way a user browses them, the pyramid groups them by the role they play. To avoid a
third copy, the mapping lives on the backend and the frontend receives tier membership as *data*.

A wrapper does not determine the asset, so holdings are classified line by line, cheapest test
first and **never a network call** (this endpoint renders a page):

1. the account's tier;
2. `CoinGeckoPriceProvider.supports(ticker)` → `CRYPTO` — an in-memory map lookup, the same first
   test `SecurityInsightService.classify()` uses. This is what puts a bitcoin ETP held in a CTO in
   the crypto tier;
3. `account_holding.provider_wealth_tier`, the tier the provider's own asset-class view gives the
   line (`HoldingResponse.providerWealthTier`), which beats both. Only the
   [CORUM Life](./corum-life.md) sync writes it: an SCPI unit inside the contract is
   `REAL_ESTATE`; bond funds and the euro fund stay null, so they keep the account's `EQUITY`;
4. `holding_classification.wealth_tier` for `(memberId, ticker)`, which beats all three. No sync
   writes it.

Whatever the lines do not account for — cash inside the envelope, and any position the price
providers dropped — stays with the account's own tier as a **residual**. Without it, a
life-insurance euro fund would vanish from the pyramid while still counting in the dashboard's
net worth.

An account without holdings that declares a [tracked fund](./tracked-fund.md) (an ISIN, and not
a liability, peer loan, real estate, SCPI or pocket) is not tiered by its type: its whole value
goes to `tracked_fund::tier`, the member's `wealth_tier` override on the fund's key (linked ticker,
else the ISIN), else `EQUITY`. A recurring plan into such an account is tiered the same way in the
projection.

### Aggregation

Copied from `DashboardService.getDashboard`, deliberately and literally: `readableAccounts` →
`sharesFor` → one `valuation` per account → `AccountAccessResolver.weigh` applied **exactly
once**. Weighting twice is the easy bug, and it would make this page disagree with the dashboard
about the same portfolio. The same accounts as the dashboard, too: hidden accounts are filtered
out and pocket sub-accounts (`parentAccountId` set) are skipped, their balance being already in
the parent wallet's.

Property enters **net of the mortgage financing it**, via `RealEstateSummaryService.summarizeVisible`
rather than a local gross-minus-loans. Re-deriving it would let the Analysis page and the
property card disagree about the same house. `summarizeVisible` is `summarize` over the same
accounts as above: a hidden property is left out, and so is a loan whose account is hidden.
Otherwise a hidden house's mortgage would be subtracted without the house.

Each physical property or SCPI account carries its own equity. The member's share of each
visible loan is deducted once from the member's share of the asset. Financed properties
also carry `grossValueEur` for scenarios that change prices while keeping debt fixed.
The concentration alert
ranks these net amounts alongside the other accounts. For example, a property worth 300,000
with 270,000 outstanding and a 50,000 securities account give the securities account 62.5%.
Negative equity reduces net wealth. Only positive balances, including positive daily cash,
enter the concentration denominator. Nonpositive total wealth still produces no alerts.

### The safety net, and the allocation base

The cushion's target is an **absolute amount** (`monthlyEssentialExpenses × safetyNetMonths`),
not a share — six months of rent is six months of rent whatever the portfolio is worth.

**Only savings passbooks count towards it.** A current account is where this month's money passes
through — rent, groceries, the card — not what stands between the member and a bad month, so
counting it would report a buffer that is largely already committed. Current-account money is
reported separately as `safetyNet.dailyCashEur`, so it is visible rather than silently dropped,
and scored nowhere. The test runs on the account's **resolved** tier: a `CHECKING` account
tracking a fund counts as daily cash only if an override moves that fund to `SAFETY_NET`.

Everything cash-like then sits **outside** the allocation:

```text
allocatable = totalAssets - safetyNetValue - dailyCash
excess      = max(0, safetyNetValue - target)
```

The four investment targets are percentages of `allocatable` and sum to 100 between themselves.
The cushion is **not** one of the bars: it is measured in euros against an absolute target, and a
second line expressing the same money as a share of something else read as a contradiction.

Each line carries `targetEur` alongside `targetPercent` — a gap of "−6.4 points" is not something
a member can act on, and "the target here is 157 450 €" is.

> **Known consequence, deliberate.** Because idle cash no longer enters the allocation vector, a
> portfolio that is overwhelmingly cash scores its small invested remainder on its own merits.
> Over-funding is still penalised, but only through the safety-net sub-score, which floors at 60.
> A member holding 90 % of their wealth in cash can therefore still score in the eighties. If that
> proves misleading in practice, the fix is to scale the over-funding penalty by the share of
> *total assets* sitting idle rather than by the coverage ratio alone — see the sub-score formula
> below.

### Scoring

| Part | Formula | Why |
|---|---|---|
| Safety net | `100·r` for `r ≤ 1`; above, `100 − 40·min(1, idleShare/0.50)` where `idleShare = excess / totalAssets` | Asymmetric: falling short is dangerous and scores in proportion. Over-funding is measured against the **whole patrimoine**, not the coverage ratio — a cushion 7 % over target holds a rounding error, one holding half your wealth is the strategy |
| Allocation | `100 · (1 − ½Σ\|actual − target\|)`, **null when nothing is allocatable** | Half the L1 distance is literally *the fraction of allocatable wealth sitting in the wrong tier*. Null rather than 100 for an all-cash portfolio: having no allocation is not a perfect one |
| Crypto penalty | `10 · w_crypto · max(0, (0.80 − topTenShare)/0.80)`, 0–10 | Scaled by weight: a 2 %-crypto sleeve of small caps loses 0.2 points, a 30 % one loses 3 |
| Leverage bonus | `5 · clamp(ltv/0.60,0,1) · max(0, 1 − max(0,(ltv−0.85)/0.15))`, 0–5 | Rewards borrowing against property, peaks 60–85 % LTV, back to 0 at 100 %. The outer `max` is what keeps an LTV above 100 % at zero rather than negative |

`global = clamp(0, 100, 0.40·safety + 0.60·allocation − cryptoPenalty + leverageBonus)`

**Either term may be absent, and when both are there is no score.** When
`monthlyEssentialExpenses` is null the cushion is unrated, not zero — scoring someone 0/100 for an
unfilled form is a lie. But the reverse fallback was a lie too: whichever term survived used to
carry the whole score, so a member holding everything in a current account with the expenses field
blank scored **100/100**, and stating their expenses could only lower it. `score.global` is now
`null` when neither term exists, and the screen says so.

### What the score cannot tell you, and what does

The score measures distance to targets **the member set themselves**. Aligning the targets with
the portfolio therefore scores full marks whatever the portfolio looks like — 97/100 on a real one
holding 79 % of its allocatable wealth in a single flat. That cannot be repaired inside the score
without Picsou deciding what a good patrimoine is.

So it is answered beside it. `alerts[]` carries observations derived from the portfolio alone,
which no edit to a target can silence:

| Code | Fires when |
|---|---|
| `SINGLE_ASSET_CONCENTRATION` | one account is more than 40 % of positive account balances |
| `EMPTY_TIER` | an investment tier holds exactly zero — an absence, not a small gap |
| `CUSHION_OVERFUNDED` | coverage above 1.20 **and** the excess is more than 1 % of total assets |

Two conditions on the last one, not one: an alert that fires on a thousand euros of surplus on a
quarter-million stops being read.

They are observations, not advice. Picsou states that 71 % of a patrimoine sits in one asset; it
does not say whether that is wrong for this member.

### How the Balance tab says it

The tab is named **Équilibre** (Balance), not Pyramid: the word describes what the member checks,
the pyramid is how Picsou sorts the accounts. It opens on **one sentence**, the most pressing fact
first: no score yet, then a cushion short of its target (« Votre matelas de sécurité couvre 50 % de
sa cible »), then money to move once `misplacedPercent` reaches 5, else « Votre patrimoine suit vos
cibles ». Under it, a table: the score (« 91 sur 100 », how it is computed behind its info icon,
which also says the score cannot judge the targets themselves), then its parts, one a row
(cushion, allocation, and the crypto penalty and the leverage bonus when they bite). The cushion
card gives its amount alone in large, then its target, the excess (explained behind an info icon)
and the money on current accounts as rows.

Each tier is one green bar with its target marked on the same bar, the tier's share, and one
line under the bar: past 5 points, the gap in euros against the target (« 17 200 € en dessous de
la cible de 50 % »), else the target alone. Tiers carry no colour of their own: their names say which is which, and the app's one
saturated colour stays emerald. A cushion short of its target shows in amber, the colour of a risk
to watch; red is kept for failures.

### Essential-expense estimate

There is **no transfer marker in the schema** — `TransactionType` runs
DEPOSIT/WITHDRAWAL/BUY/SELL/DIVIDEND/FEE/INTEREST and `category` is free text only the Finary importer
fills — so internal movements are inferred, and every rule leans towards *over*-estimating: an
over-sized emergency fund costs a little yield, an under-sized one is the failure the figure
exists to prevent.

1. **Window** — the last six *complete* months. Excluding the current month is not optional: a
   partial month drags the mean down by up to a sixth, exactly the direction that under-sizes.
2. **Scope** — visible `CHECKING` accounts only, each month's total weighted by the member's share
   so a couple's joint account is not counted twice. A hidden account's debits are left out, as in
   the budget queries: it is often a second connector's copy of a visible one, and would count
   every debit twice. Its credits still match a visible debit as the other leg of a transfer.
3. **Counterparty matching**, the only reliable rule — a debit is internal when a credit of the
   same amount landed on another readable account within ±3 days. Real double-entry matching,
   so it catches a livret top-up or a PEA funding whatever the wording. A matched credit is
   **consumed**, so one salary cannot excuse six debits that share its amount. A credit on
   another account carrying the debit's own `external_id` is matched first, whatever its
   amount: Revolut books both legs of a currency exchange under one id, and their amounts are
   in two currencies (#251). Both accounts must have the same, non-null `provider`, since ids are
   only unique per provider.
4. **Investment legs** — `BUY`/`SELL`/`DEPOSIT`, or any row with a ticker.
5. **Label heuristic**, explicitly last and explicitly weak, only when matching found nothing.
   It includes Revolut's exact `Exchanged to|from <CODE>` wording: the importer stores only EUR
   legs, so the other leg of an EUR to crypto or foreign-currency exchange is never there to match.
   The code must be upper-case (`Exchanged to BTC`, not `Exchanged to cash`). The pattern is
   English only, the wording Revolut's retail API has been seen to return. Product call: an EUR
   debit spent on crypto or a foreign currency is treated as a move, not as spending, so the
   estimate leans low for a member who funds foreign spending this way.

`estimate = Σ kept debits / monthsObserved` — divided by the months **observed**, never by six.

The figure is offered, never stored: accepting it is a `PUT`.

### Expense suggestion and prefilling

Inside `AllocationTargetsModal`, the monthly essential expenses field uses a single suggestion source, rounded to the nearest euro:

1. **Observed-months estimate first** (`useEssentialExpenseEstimate`, over the last six complete months).
2. **Budget recurring series as fallback** (`useRecurring` + `recurringSummary().monthlyExpenses`), used only once the estimate query has settled with no figure.

- **No saved value (`monthlyEssentialExpenses == null`)**: the field prefills with that single rounded figure as soon as its query resolves (unless the user has already typed in the field), with a provenance note stating whether it comes from the observed months or from recurring expenses and reminding the member to adjust it. Nothing is persisted until the dialog is saved.
- **Saved value present (or user-edited value)**: the saved or typed figure is never overwritten; a single row under the field displays the suggestion with a small secondary `Use` button, applying the value without saving. It stays hidden whenever the current field value already matches to the nearest euro.
- **Neither source available**: the field remains empty with no suggestion.

### The targets dialog

`AllocationTargetsModal` is an Astryx dialog (`DialogForm`) in two sections, the safety net and
the split of the rest, with no subtitle: the section titles say what it sets, and without one it
fits a laptop screen with no scrolling.

- **Each field says what is wrong under itself.** Negative expenses, months that are not a whole
  number from 1 to 24, a share outside 0 to 100. Months are whole because the API stores them as a
  small integer and refused "6,5" only after the save. An empty share counts as 0.
- **The safety net in euros.** Under the months, "Your safety net target: 11 100 €", the product
  of the two fields, or, with the expenses left empty, that the safety net then has no target and
  no rating.
- **The total in words.** Under the shares, a polite live region says they add up to 100 %, how
  much is left to allocate, or how much is over. Only the overrun takes the destructive colour;
  a total under 100 is not an error, only unfinished. Within a hundredth of 100 counts as 100, so
  three thirds typed to the hundredth save.
- **Save is never greyed out.** Pressed while a field is invalid or the total is not 100, it saves
  nothing and each field says what is wrong under itself.
- **Opened from a scenario that needs the expenses**, the expenses field takes the focus
  (`hasAutoFocus`, which Astryx gives priority over the title).

### Key files

Backend:
- `backend-rs/src/ledger/model.rs` — the tiers and the exhaustive mapping
- `backend-rs/src/ledger/model.rs` — `ASSURANCE_VIE`, `SCPI`, `isInvestment()`
- `MemberAllocationProfile.java` — targets; absence means defaults
- `backend-rs/src/accounts/classification.rs` — the user's override
- `backend-rs/src/accounts/analysis/pyramid.rs` — classification and scoring
- `backend-rs/src/accounts/tracked_fund.rs` — the tier of an account tracking a fund
- `backend-rs/src/accounts/analysis/targets.rs` — read/replace, owns the defaults
- `backend-rs/src/accounts/analysis/expenses.rs` — the transaction-derived estimate
- `backend-rs/src/accounts/analysis/mod.rs` — `/api/analysis`
- `backend-rs/migrations/V82__account_type_life_insurance_and_scpi.sql`
- `backend-rs/migrations/V83__wealth_allocation.sql`

Frontend:
- `frontend/src/pages/analysis/AnalysisPage.tsx`, `PyramidSection.tsx`, `AllocationTargetsModal.tsx`
- `frontend/src/features/analysis/{api,hooks}.ts`
- `frontend/src/components/layout/sidebar-nav-items.ts`, `MobileBottomNav.tsx`
- `frontend/src/lib/constants.ts` — `HOLDING_ACCOUNT_TYPES`, `analysis` stale time
- `frontend/src/demo/data/analysis.ts`

### Flow

```text
GET /api/analysis/pyramid
  └─ WealthPyramidService.pyramid(memberId)
       ├─ accessResolver.readableAccounts + sharesFor          (the dashboard's contract)
       ├─ per account, skipping LOAN:
       │    ├─ no holdings → valuation().liveEur() × share → tracked fund's tier ▸ account's tier
       │    └─ holdings    → per line: override ▸ provider tier ▸ CoinGecko ▸ account tier
       │                     + residual (envelope cash, unpriced lines) → account tier
       ├─ visible_property_debt → deduct each loan from its linked property
       └─ assemble(): safety target → allocatable → tier vector → half-L1 → score
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Property equity | Use each property’s share of visible mortgage debt for allocation and report physical loan-to-value separately | Gross property values |
| Absolute safety-net target | Six months of rent does not scale with the portfolio | A percentage target like the other four |
| Passbooks only in the cushion | A current account holds money already committed to this month | Counting every liquid euro |
| Cushion kept out of the allocation bars | It is measured in euros; a second line as a share of something else contradicts it on screen | A `SAFETY_NET` line carrying the excess at target 0 |
| `targetEur` beside `targetPercent` | "You are 15 000 € short here" is actionable; "−6.4 pts" is not | Points alone |
| Half-L1 divergence | The only measure with a plain-language meaning: the fraction of wealth in the wrong place | RMSE (uninterpretable); χ² (explodes when a target is small — 10 % crypto held at 0 % would dominate) |
| Unrated rather than 0 when expenses are unknown | A form the user has not filled in is not a portfolio failing | Treating null as zero coverage |
| Crypto penalty scaled by crypto weight | A 2 %-crypto sleeve of small caps is a rounding error in the wealth, not a 10-point failure | A flat penalty |
| Non-monotonic leverage bonus | 100 % LTV is not a better position than 60 % | A bonus that keeps rising with LTV |
| Static top-ten coin list | CoinGecko's `/coins/markets` works, but that free tier is hostile enough that `CoinGeckoPriceProvider` carries a 429 cooldown for it — a score that flips between two page loads is worse than one slightly stale | A live market-cap ranking on the read path |
| Column-per-tier targets table | Lets `sum = 100` be a database CHECK; a CHECK cannot aggregate across rows | A normalised `(member, tier, pct)` table |
| Override keyed `(member, ticker)`, own table | The sync paths delete `account_holding` rows a provider stops reporting, so an override stored there would evaporate at the first transient gap | A `wealth_tier` column on `account_holding` |
| Provider tier on the holding row, under the override | It is the provider's statement, rewritten with the line on every sync, so losing it with the row is right; the member's verdict stays in its own table and wins | Writing the provider's tier into `holding_classification`, which would overwrite the member's choice |
| `ASSURANCE_VIE` is an investment type | BoursoBank, [CORUM Life](./corum-life.md) and the Caisse d'Epargne ([its funds and euro fund](./caisse-epargne.md)) sync one; for any other insurer manual line entry is the only route to instrument-level detail — without it, that life insurance would be invisible to PR2's sector breakdown | Treating it as a balance |
| `SCPI` is **not** an investment type | SCPI shares have no Yahoo ticker; per-line valuation would take the "held but unpriced" branch and report the account as worth zero | Symmetry with `ASSURANCE_VIE` |
| `VARCHAR` + `CHECK` for the new enums | Only V1/V3/V20 create native PG enums; everything since V24 uses this. It also sidesteps the `ALTERNATE TYPE … ADD VALUE` transaction restriction | `CREATE TYPE`, which `docs/conventions/database.md` still prescribes — see Gotchas |

## Gotchas / Pitfalls

- **`docs/conventions/database.md` and the code disagree about enums.** The doc prescribes
  `CREATE TYPE … AS ENUM` + `@JdbcTypeCode(NAMED_ENUM)`; in practice only `account_type`,
  `requisition_status` and `sharing_level` (all pre-V21) are native, and every enum since uses
  `VARCHAR(n)` + a named `ck_` CHECK. This feature follows the **code**. Correcting the doc is a
  separate, deliberate commit — moving a convention inside the diff that deviates from it is what
  the convention-integrity rule in `CLAUDE.md` forbids.
- **`ALTER TYPE … ADD VALUE` must stand alone in its migration.** PostgreSQL refuses to *use* a
  new enum value in the transaction that added it, so V82 references neither `ASSURANCE_VIE` nor
  `SCPI`. Same reason V69 and V79 are one-liners.
- **`AccountAccessResolver.weigh(amount, null)` returns zero, not the amount.** The real
  `sharesFor` returns an explicit `100` for a wholly-owned account. A test fixture that puts
  `null` in the share map silently zeroes every figure — which is exactly how
  `WealthPyramidServiceTest` failed first.
- **`SMALLINT` maps to `Short`, not `Integer`**, or `SchemaMappingValidationTest` fails. That test
  is **Docker-gated**: without a Docker socket it skips, so an entity/DDL mismatch is a green
  local run and a red CI.
- **`cryptoTopTenShare` is null when no crypto line was seen.** An exchange tracked as a single
  balance has no per-coin detail, and scoring that silence as "holds no majors" would punish a
  portfolio for a breakdown the connector never sent.
- **The residual can be negative** when the lines are worth more than the account's own
  valuation (a provider EUR total that disagrees with per-line prices). It is added as-is rather
  than clamped, so the tier total still reconciles with `totalAssetsEur`.
- **Reading targets never writes a row.** "Never configured" has to stay distinguishable from
  "configured to today's defaults", or a future change to the defaults could never reach anyone
  who never expressed a preference. Same design as `account_ownership`, where no row means 100 %.
- **The 422 for unbalanced targets keys on `summingToOneHundred`**, a derived property, not on a
  field name — cross-field validation on a record has nowhere else to attach. The form maps its
  message off that key, so renaming the method is a breaking change.
- **`HOLDING_ACCOUNT_TYPES` was triplicated** across `AccountsPage`, `AccountDetailPage` and
  `features/accounts/hooks.ts`. It now lives in `lib/constants.ts`; adding a position-bearing type
  means one edit, not three.
- **The mobile bottom bar lost its centre logo.** Five routes left no honest way to keep the
  2-logo-2 symmetry. Its height is unchanged (`size-10` + `py-3` + `bottom-4` = 80 px), so
  `AppLayout`'s `pb-20` still matches. The legacy icon-only logo asset was subsequently removed
  when Picsou adopted the inline `PicsouWordmark` (`picsou-wordmark.svg`).

## Tests

- `WealthTierTest` — every `AccountType` maps; the family placements that carry a decision
- `AccountTypeTest` — `ASSURANCE_VIE` and `PER` hold positions, `SCPI` does not
- `WealthPyramidServiceTest` — classification incl. the crypto-in-a-CTO case, the provider tier
  beating the account tier and the manual override beating the provider tier, envelope cash residual, shares applied once, property net of debt, the three
  safety-net regimes, the excess entering the vector, half-L1 on a known vector, crypto penalty
  scaled by weight, a balance-only crypto account drawing none, the leverage curve at 30/60/85/100
- `EssentialExpenseEstimatorTest` (19) — current month excluded, divisor is months observed,
  counterparty matching and credit consumption, exchange legs paired on a shared id (not on
  the same account), the exact Revolut exchange label, investment legs, label rules firing last and not
  on ordinary wording, share weighting, null rather than zero without history
- `AllocationTargetServiceTest` — defaults without an insert, create, update, clearing expenses
- `AllocationTargetsRequestTest` — pins that `@AssertTrue` on a *record* is picked up at all
- `AnalysisControllerTest` — the member id comes from `UserContext`
- `tests/integration/accounts/analysis.rs` — a tracked account in its fund's tier, daily cash on
  the resolved tier, a recurring plan into a tracked account
- `PyramidSection.test.tsx` — the conclusion's order (cushion before money to move), the score's
  parts folded until asked, a tier gap in euros only past 5 points, the payload without nulls
- `AnalysisPage.test.tsx`, `AllocationTargetsModal.test.tsx`, `e2e/analysis.spec.ts`

## Links

- Related: [Accounts overview](./accounts-overview.md) — `ASSET_FILTER_MAP`, the other grouping
- Related: [Ownership shares](./account-ownership-shares.md) — the weighting contract
- Related: [Tracked fund](./tracked-fund.md) — an account counted as the fund it holds
- Related: [Real estate valuation](./real-estate-valuation.md) — where `loanToValue` comes from
- Related: [Navigation](./sidebar-navigation.md) — the fifth entry and the mobile bar

## Co-owned accounts

A co-owner sees their weighted share of a shared account with holdings, like the owner sees
theirs. The Java backend answered `404` there (it checked that the account was readable, then
loaded the holdings of the owner's accounts only); the Rust backend loads the holdings of every
readable account, and the contract scenario `analysis.isolation` records the new answer.
