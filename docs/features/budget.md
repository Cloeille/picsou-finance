# Feature: Budget & Cashflow

> Last updated: 2026-12-24

## Context

Picsou tracked *net worth* (balances, goals) but did not pilot *spending*: Enable Banking
synced only account balances, and `Transaction.category` was a free-form string filled by the
Finary import alone. The Budget module turns categorized transactions into the pivot for the
spending views — overview, spending flow, recurring charges, envelopes, and savings payments —
fed by Enable Banking transaction ingestion with a 100% manual fallback (the module works with no
synced bank at all).

The 1.1.0 redesign (see ADR [2026-06-09](../decisions/2026-06-09-merchant-kb-and-budget-ia.md))
makes the module **zero-config and "Apple-like"**: every synced transaction is categorized
automatically by *brand* against an embedded, offline knowledge base — before the user tags a
single thing — and the single 7-tab page became a nested-route section with a clean information
architecture.

## How it works

Everything still hangs off one pivot: the **categorized transaction**. The views are
aggregations over the `transaction` table sliced by the **pay cycle** and the category
**kind** (`INCOME` / `EXPENSE` / `TRANSFER`). What changed in 1.1.0:

1. **Every transaction gets a clean canonical name** (`merchant_label`) and a **brand link**
   (`merchant_brand_id`), stamped on ingestion regardless of whether a category is assigned.
2. **Categorization is automatic by brand**, with a strict, never-inverted precedence.
3. **Categories form a tree** (`parent_id`) and carry a stable `slug` — the join key between the
   global brand KB and a member's own categories.
4. **The UI is a nested-route section** (`/budget/*`) instead of one tabbed page.

**Budget-neutral rows** (`transaction.budget_neutral`, V126) are left out of every budget,
cashflow, allocation, recurring-detection and categorisation query in `TransactionRepository`,
like hidden accounts, and the essential-expense estimator never matches one as the other leg of
a transfer (it reads every row of the window itself, so it skips them explicitly). They move money inside an investment wrapper (a CORUM Life coupon, fee or
switch, see [CORUM Life](./corum-life.md#operations); an IBKR trade; a trade, fee or corporate action
in a Fortuneo PEA or CTO, whose dividends and cash transfers still count, see
[Fortuneo](./fortuneo.md#securities-ledger)), or repeat on an immediate-debit card a
purchase its current account already counts (#667, see
[Bank sync](./bank-sync.md#account-type-detection)), or are the bank's PayPal Europe debit or
credit for a PayPal row (#1160, below), and show on their account page only. A
CORUM Life *payment* is not neutral: it is a `TRANSFER` (`investissement`) row and counts as a
contribution.

**PayPal copies** (`ledger::paypal`, #1160): a PayPal purchase funded from a bank account is a row
on the PayPal account, naming the merchant, and a `PRLV SEPA PayPal Europe …` debit on the current
account 0 to 5 days later; a refund, a PayPal credit following a debit of the same amount on the
same PayPal account by up to 180 days (PayPal's buyer protection), is a `VIR SEPA PayPal Europe …`
credit. Nothing but the amount,
the currency and the date ties them. Whenever `transfers::after_import` runs (after a sync, before and
after transfer pairing), a synced row of a visible `CHECKING` account whose label reads
`PAYPAL EUROPE`, spaces and punctuation aside, leaves the budget when it and a row of a visible
account whose provider is `PayPal` (an Enable Banking connection) have the same currency and
signed amount, 0 to 5 days apart, and are each other's single candidate. A pushed snapshot that
corrects operations runs it too, from the oldest one corrected; it gives back the redated rows alone
(`connectors::snapshot::write`). A copy corrected to a label that is not PayPal's stays out, unless
the same correction changes its amount or its type, or moves it by more than 5 days: it cannot
follow the same purchase any more. A copy relabelled first and moved by a later push stays out.
The pass owns the flag on those bank rows and recomputes it both ways over the last 90 days, or the whole history before the
rules and before and after the pairing of `POST /api/categorization-rules/recategorize`, so a bank row whose PayPal row
is gone, or whose PayPal account is hidden, counts again from the next sync. When an import brings
older rows, the pass goes back as far as transfer pairing does, but there it only leaves copies out:
a row an earlier sync left out stays out, unless pairing just took its PayPal row. Never left out:
- a bank PayPal debit with no PayPal row (a PayPal account not linked here);
- the bank credit for money received on PayPal and withdrawn: a PayPal credit followed within 3
  days by another debit of the same amount on its account is no refund (a debit the same day is
  its purchase only when there is no earlier one and it has its bank copy), so the withdrawal
  stays to transfer pairing;
- a bank row in a transfer category, as a top-up of the PayPal balance already paired;
- a bank row typed or categorised by hand (it still makes a match ambiguous): a hand
  categorisation is how a wrong match is put back, at the next sync.

A PayPal row in a transfer category takes no part: a withdrawal, or a row transfer pairing took
first, as when a bank's refund credit syncs before the PayPal refund and pairs with the purchase.
The pass runs again after transfer pairing, in `after_import` and in recategorize, so such a purchase's bank debit
counts from that same run. The two are saved together: if one fails, neither is kept. Enable Banking's PayPal feed holds no row for the bank funding of a
purchase, only the purchase and its refund. The pass owns the flag on the bank rows it reads, whatever set it; nothing else sets it on
synced `CHECKING` rows.

Known gaps:
- Two identical purchases a few days apart stay counted twice, and so do partial refunds and
  debits categorised by hand before this pass existed.
- Amounts that match by coincidence: a PayPal row paid from the PayPal balance can take out a
  genuine debit of the same amount from an unlinked PayPal account, which then counts nowhere;
  money received that repays a purchase of the same amount, withdrawn more than 3 days later,
  reads as a refund, so the withdrawal counts as spending; a top-up of the PayPal balance booked 0 to 5
  days after a purchase of the same amount, both synced at once, takes out the top-up's debit, so
  the top-up counts as income; a refund followed within 3 days by a new purchase of the same
  amount reads as a withdrawal, so its bank credit counts as income. A refund more than 180 days
  after its purchase counts as income.
- A bank that names PayPal only as the creditor, not in the label, is not recognised.
- A sync processes only the last 90 days and what it imports: older rows stay counted twice until a
  recategorize, and hiding or deleting the PayPal account brings back only the last 90 days of its debits.
- A PayPal purchase categorised by hand as a transfer gives its bank debit back at the next sync,
  or the next recategorize when it is older than 90 days; until then it counts nowhere.
- A connection linked for the first time is processed at its next sync.
- A bank account retyped from `CHECKING` keeps the flags the pass last set; a PayPal account
  retyped from `CHECKING` still pairs, but its purchases leave the expense analysis, which reads
  `CHECKING` accounts only. The accounts of two members are never paired.

### Information architecture (`/budget/*`)

`BudgetLayout` puts an Astryx `TabList` of four link tabs under the page title (a `<nav>`, each tab
a link to its own address; on a phone the strip scrolls sideways and keeps the current tab whole)
over an `<Outlet/>` of nested routes (`app/routes.tsx`, tabs in `pages/budget/budget-nav.ts`):

| Tab | Route | Page | Content |
|-----|-------|------|---------|
| This month | `/budget` (index) | `BudgetOverviewPage` | Under the period navigator, the amount left (`OverviewTab`, see [This month](#this-month)), the link to the operations to classify, the four most used envelopes and the cycle's next dues; then where the money went (`SpendingSection`): the ranked category breakdown with its Cycle / Year choice, where the savings went (`SavingsCard`, its own Cycle / Year choice), then the flow diagram, folded until opened (Sankey in a card ≥ 640px, Flow Bars below) |
| | `/budget/spending/:categoryId` | `CategoryDetailPage` | Per-category drill: the amount (a refund-netted total says so) with a Cycle/Year toggle, the sub-categories' shares, then the transactions with `MerchantAvatar`; the This month tab stays current |
| Transactions | `/budget/transactions` | `BudgetTransactionsPage` | Every operation as a table (`OperationsTab`: cycle, year or dates, filters on one line, totals, the category changed in the row; see `transactions-global-view.md`), or with `?show=toReview` the ones still to categorize (`CategorizeTab`), chosen with a `SegmentedControl`; the tab carries their count |
| Recurring | `/budget/subscriptions` | `SubscriptionsPage` | Suggestions to confirm (only when some wait), then the followed series in two groups, expenses and income, each headed by its monthly total, the ignored ones folded under them, and the dues of the next 30 days (`RecurringTab`, `RecurringRow`) |
| Envelopes | `/budget/envelopes` | `EnvelopesPage` | The cycle under way, named by its month, then one row per envelope, the most used first (`EnvelopesTab`, see [Envelopes](#envelopes)); a parent envelope rolls up its whole subtree (M4) |

The budget's own settings (pay cycle, logos, AI categorization, rules, categories: `ManageTab`) are
the **Budget** section of Settings, `/settings?tab=budget`; see [Budget settings](#budget-settings).

The seven tabs of 1.1.0 became these four in the 2026-12 redesign. Their old addresses redirect,
keeping any `#anchor` (`app/KeepHashRedirect.tsx`), so bookmarks and the links in older release notes
still land: `/budget/spending` → `/budget`, `/budget/review` → `/budget/transactions?show=toReview`,
`/budget/settings#rules` → `/settings?tab=budget#rules`.

> The drill route is keyed by **`categoryId`, not slug**: user-created categories have no slug
> (only seeded defaults do), so the id is the only reliable identifier.

Apple principle: **Review is a nudge, not a tab**. The count rides on the Transactions tab, the home
page's to-do list and the This month link to the filter, and in the ideal "grandmother" case
there is nothing to review.

### This month

The tab opens on one figure, the **amount left** (« Reste à vivre »): what the member will still have
on the cycle's last day once the dues they know of are paid. `monthOutlook` in
`pages/budget/month-outlook.ts` adds it up from the cycle's flow (`/cashflow/flow`) and the recurring
calendar (`/recurring/calendar`):

```
left so far = income − expenses − (saved − withdrawn) − (sent to other accounts − received from them)
left at end = left so far + Σ signed recurring dues from today to the cycle's last day
```

`left so far` is the flow diagram's unspent (or shortfall) node, so the figure and the diagram below
it never disagree. The parts are a table (`FactTable`) beside the figure from a 48rem card, under it
below, one a line with its sign; a part that is zero (nothing saved, nothing sent out) is left out.
Under the figure, only its date (« Au 31 décembre 2026 »): how it is reached is behind its info
icon. A past cycle has no dues ahead: it shows what was left
on its last day, and the envelopes and dues cards make way for a note. The home page's This month
card reads the same `useMonthOutlook`, so both pages give one amount.

- **Envelopes**: what the cycle spent of what was planned, as one row (« Dépensé ce cycle »), then
  the four with the highest share spent, green while they hold, red once overspent, each saying
  what is left or by how much it is overspent; the link opens the Envelopes tab.
- **Dues**: the recurring payments and income still due this cycle, by date, six at most. The
  dividends expected by the cycle's end that count in the budget (`countsInBudget`) get one row
  under them, with an info icon: they are gross estimates, often paid into a brokerage account, so
  they stay out of the amount left.
- The savings stock and the 60-day capital income card of 1.3 are gone from this tab: the stock is a
  balance, not money of the month, and lives on Accounts; dividends have their line under the dues.
- **Where the savings go** (`SavingsCard`, after the breakdown): what went into each savings and
  investment account (`/allocation`), the largest first, each row opening its account. It follows
  the navigator's cycle and has its own Cycle / Year choice, like the breakdown. Payments in only,
  as the server counts them, so the cycle shows no total: the amount left already says what was
  set aside, net. The year gives the total paid in since January.

### Envelopes

`/budget/envelopes` scores the cycle under way only: the API counts no other. So the page names it
at the top, by its month (`monthLabel`, from the envelopes' `cycleStart`, or from the settings
before the first envelope), with the days left and what was spent of the caps, and has no
navigator.

- Each envelope is one row (`EnvelopeRow`, an Astryx `ListItem` that opens the category's spending):
  the category and what is left, or by how much it is overspent in red; a bar, green while the
  envelope holds and red once overspent, with no grey step before; then what was spent of the cap,
  and "Sub-categories included" for a parent at the other end of that line. The bar is hidden from screen readers: the row's
  words already say it. The most used come first (`sortEnvelopes`), as on This month.
- **Adding and editing** (`EnvelopeForm`): a category and a cap; editing changes the cap only, the
  category being named in the title. The categories offered (`envelopeCategoryOptions`) are the
  expense ones, each parent followed by its sub-categories, which name their parent. One that has
  its envelope is left out; one the server would refuse, because its parent or one of its
  sub-categories has an envelope, is listed greyed out with the reason, after the others. A cap of
  zero is refused: every euro would read as overspent. With hidden amounts, the saved cap stays
  masked until the eye beside it reveals it (`PrivateAmountField`, shared with the recurring form).
- **Deleting** happens at once, with Undo in the notice for 10 seconds, which creates the envelope
  again with its cap; its spending is read from the operations, so nothing is lost meanwhile.
- The savings allocation that used to share this page has left it: its stock by asset class is on
  the home page and in Analysis, and its payments in moved to This month.

### Budget settings

`ManageTab` stacks three Astryx cards, each owning its queries and dialogs:

- **Preferences** (`BudgetPreferencesCard`): the pay day, a menu of 1 to 28 beside a sentence that
  names the budget month under way; the logos switch; the AI categorization, with how it behaves and,
  for « apply when sure », its confidence threshold. Each change saves at once. One request carries
  every setting, so the controls are held while it runs, and a failure comes back as a notice. Without
  a configured AI, the card says who can set one up; an administrator gets the button to it.
- **Rules** (`RulesCard`, `RuleForm`): one row per rule, its text, how it is recognised and its
  category. A text the bank stored in capitals reads in sentence case (`readablePattern`); the edit
  field keeps it as saved, since matching ignores case. The form offers « Bénéficiaire » and
  « Mot-clé », each explained; a multi-word rule made from an operation keeps its own type when
  edited. A rule pointing at an archived category still names it at the top of the menu
  (`ruleCategoryChoices`). Deleting happens at once, with Undo in the notice, which creates the rule
  again with its priority.
- **Categories** (`CategoriesCard`, `CategoryForm`): one list per kind (expenses, income, savings
  and transfers), each parent followed by its sub-categories, indented (`categoryTree`). Archiving
  happens at once, with Undo; the notice says how many sub-categories went with it. The archived ones
  are folded at the bottom, each with Restore. The form picks a name, a kind, a parent among the
  roots of that kind (`parentOptions`) and a colour; the kind is locked once the category exists,
  and the parent once it has sub-categories, each with its reason under the field.

`#rules` scrolls to the rules card once preferences and rules have loaded, so the links of older
release notes still land on it.

### Zero-config categorization

The elegant lever already existed: `CategorizationService.apply()` **never overrides** an existing
category. The offline brand KB therefore slots in as a pure **fallback** after the rule engine,
touching neither the engine nor its invariant. Precedence, highest first:

```
USER rule  >  learned AUTO rule  >  brand KB fallback  >  uncategorized
```

The pipeline for one transaction is `CategorizationService.autoCategorize`:

1. **`enrich(tx)`** — `MerchantNormalizer.normalize(...)` derives the clean `merchant_label`;
   `MerchantKnowledgeBase.match(...)` stamps `merchant_brand_id`. **Always runs**, even if the
   transaction ends up uncategorized.
2. **Existing category?** → leave it (and the enrichment) alone — the `categoryRef != null` guard.
3. **Member's USER/AUTO rules** (`apply`) — first match by priority wins.
4. **Brand fallback** (`applyBrandFallback`) — resolve the matched brand's `default_category_slug`
   against the member's `categoriesBySlug`. **No per-member `BRAND` rows are ever written** — the
   KB is consulted directly in memory, so a member who never wrote a rule is still fully
   categorized.

`recategorizeUncategorized(member)` (`POST /api/categorization-rules/recategorize`) re-runs the
whole pipeline over everything still uncategorized — useful after a new rule, a fresh sync, or a
**KB version bump** (`budget_settings.kb_version`). It deliberately has no empty-rules early-out:
the brand KB alone categorizes a rule-less member. Because `enrich` runs on every uncategorized
row and dirty rows are persisted even when no category is assigned, running recategorization also
recomputes stale `merchant_label` and `merchant_brand_id` values after a normalizer fix (such as
masked card numbers in #827) without needing a database migration; already-categorized rows are
left untouched.

### Merchant normalization & the knowledge base

- **`MerchantNormalizer`** (`backend-rs/src/ledger/merchants.rs`) — a **pure, static,
  Spring-free** class, the single piece of intelligence behind clean names *and* brand matching.
  `normalize(counterparty, description)` removes masked card numbers (e.g. `123456******7`, `CB*1234`)
  before reading the name around a `*`, so a masked PAN's final `*` is not mistaken for a separator.
  Behind a payment processor, a reseller or an acquirer (`PAYPAL *…`, `SUMUP *…`, `ADEO*…`: the
  `PROCESSOR_CODES` list, and any lone word of up to three letters, as in `WL *…`) it keeps what
  follows the last `*`. SumUp is one of them on purpose: its name would merge thousands of small
  shops. Behind any other name it keeps that name (`ANTHROPIC* CLAU` → `Anthropic`, #959): what
  follows is a reference or a cut-off name. It then removes
  leading transaction-type noise (`CB`, `ACHAT`, `PRLV SEPA`, `VIREMENT`…), card/reference digit
  runs, date fragments and stray punctuation, drops known glued processor prefixes (such as
  Lemonway's `LMW` in `LMWSNCF CONNECT`) when they start the first word and are immediately
  followed by at least three letters, and finally title-cases the result. Only two or more digits
  followed by two or more `*` count as a masked card number, so `****1234` and `Top-up by *6960`
  keep their shape. `matchKey(label)` produces a lower-cased, **accent-stripped**,
  whitespace-collapsed key so matching never depends on casing or accents
  (`MCDONALD'S → mcdonalds`). 100% unit-tested in isolation.
- **`MerchantKnowledgeBase`** (`backend-rs/src/ledger/merchants.rs`, `@Component`) — loads
  `merchant_brand` + `merchant_alias` **once** at startup into an **immutable `Snapshot`**
  published through a single `volatile` reference; `reload()` (also `@PostConstruct`) builds a new
  snapshot and swaps it atomically (a KB-version bump can call it). **Zero per-transaction I/O.**
  `match(matchKey)` tries multi-word **PHRASE** aliases first (longest pattern first, so
  `carrefour market` beats a bare `carrefour`), then single **WORD** aliases against each token,
  using word-boundary containment so `paul` ≠ `paula`.

### Schema (Flyway, member-owned where applicable)

> The redesign migrations start at **V38**: the budget foundation owns V33–V35, while V36
> (`transaction.name`) and V37 (`access_keys` / embedded MCP) were merged in from the 1.0.x line.

- **`V38__budget_categorization_foundation.sql`** — shared foundation:
  - `category` `+ parent_id BIGINT` (self-FK `ON DELETE SET NULL`), `+ slug VARCHAR(60)`; unique
    index `(member_id, slug) WHERE slug IS NOT NULL`, index `(parent_id)`; backfills
    slugs on the seeded default categories.
  - `transaction` `+ merchant_label VARCHAR(255)`.
  - `budget_settings` `+ kb_version INT` (per-member KB gate), `+ logo_fetch_enabled BOOLEAN NOT
    NULL DEFAULT false` (logos are opt-in, off by default).
- **`V39__merchant_knowledge_base.sql`** — **global** (not member-scoped) brand KB:
  - `merchant_brand (id, slug UNIQUE, display_name, default_category_slug, color, monogram,
    logo_domain)`.
  - `merchant_alias (id, brand_id FK CASCADE, pattern, match_type VARCHAR)` — `match_type` is
    `WORD | PHRASE`; patterns are stored **pre-normalized** (lower-case, accent/apostrophe-free).
  - `transaction` `+ merchant_brand_id BIGINT` (FK `ON DELETE SET NULL`) + index.
  - **Seeds 137 FR/EU brands** + a large alias set, mapping each to a `default_category_slug`.
- **`V92__default_category_impots.sql`** — adds `impots` / *Impôts & taxes* (EXPENSE) to
  `CategoryService.DEFAULTS` and backfills it for every already-seeded member. `ensureSeeded`
  only fires for a member with **zero** categories, so any later addition to the default set
  needs its own backfill migration. The row is appended at `MAX(sort_order) + 1` per member
  rather than slotted into the seed position, so a member's own ordering is left untouched.

### Cashflow flow diagram (Sankey)

- Cashflow, the diagram, spending totals and allocation read only the account, date, amount,
  currency, category and external ID of each movement. The external ID links mirrored trade
  legs. Convert and round each foreign amount before summing to preserve the cents. Detail
  views and recurring detection still read complete transactions.
- Allocation loads positions together for the eligible accounts. It prices each account at
  most once, when the pocket rules need its value.
- **`CashflowFlowService`** (`backend-rs/src/budget/flow.rs`) — aggregates income sources
  → a central **hub** → sinks into a node/link graph, excluding `TRANSFER` from income/expense
  exactly as `CashflowService` does (so `income`/`expense`/`net` still equal the cashflow totals).
  - **Transfers are netted, never summed gross.** One query returns every `TRANSFER` leg (both
    signs) on the member's accounts. Why net: counting only incoming legs made a €1,000 out-and-back on
    a Livret A look like €1,000 saved.
    - Per savings/investment account (`AssetClass.tracksContributions()`), `net = Σ signed legs`.
      `net > 0` → a **`SAVINGS`** sink (key `acct:<accountId>`, account name/colour, `assetClass`
      `SAVINGS` or `INVESTMENT`; the UI prefixes "Savings ·" / "Investment ·"). `net < 0` → a
      **`WITHDRAWAL`** source on the left (same `acct:<id>` key, "From · Livret A"): money taken out
      of savings to fund the period. `net == 0` → no node. A Livret A → PEA move is therefore a
      withdrawal source plus a savings sink and does not touch the current balance.
    - **External net** `ext = −Σ(every TRANSFER leg)`. Transfers between two linked accounts have both
      legs and cancel exactly; what remains left or entered the linked perimeter. `ext > 0` →
      **`TRANSFER_OUT`** sink (`__transfer_out__`, "Transferred out"); `ext < 0` → **`TRANSFER_IN`**
      source (`__transfer_in__`, "Transferred in"). This covers a transfer to/from an account Picsou
      does not see (e.g. an external Livret). It is deliberately *not* called savings — we can't know.
    - **Trade Republic trades** book both the cash leg (`<externalId>_cash`) and the mirrored
      investment leg (`<externalId>_inv`) under `investissement` (`TRANSFER`), so buys and sales
      stay out of spending/income, cancel out in external transfers, and appear as `SAVINGS` or
      `WITHDRAWAL` on the target investment account. As a safety net, if a member manually
      reclassifies a `_cash` leg out of `TRANSFER`, `trade_republic_cash_legs` /
      `consume_mirrored_leg` excludes its matching `_inv` transfer leg (same Trade Republic
      provider, external-id stem, date, and opposite amount) from both per-account and external
      transfer sums so the trade is counted once and never invents an external transfer. An
      unmatched investment leg keeps the normal transfer treatment; no counterparty is inferred.
  - **Sources**: income categories, `WITHDRAWAL` nodes (largest first), `TRANSFER_IN`, then a
    **`SHORTFALL`** source (`__shortfall__`, "taken from balance") when `out > in`.
  - **Sinks**: expense categories (top 8 + rollup), `SAVINGS` nodes (largest first), `TRANSFER_OUT`,
    then an **`UNSPENT`** node (`__unspent__`) when `in > out`.
  - With `in = income + withdrawn + transferredIn` and `out = expense + saved + transferredOut`:
    `unspent − shortfall == income − expense + Σ legs on non-tracked accounts`, i.e. the net change of
    the current accounts' balance. Surplus left on the checking account is `UNSPENT`, never "savings".
    When net transfer inflows exceed transfer outflows (`withdrawn + transferredIn > saved +
    transferredOut`, compared in integer cents via `isUnspentFromTransfers`), the frontend labels the
    `UNSPENT` sink "Added to balance" ("Ajouté au solde") instead of "Unspent" ("Non dépensé") across
    the Sankey, its `sr-only` data table, and `FlowBars`, and adds an explanatory hint in the tooltip
    so a deficit month funded by a savings withdrawal never reads as unspent income.
  - `CashflowFlowResponse` carries `saved`, `withdrawn`, `transferredOut`, `transferredIn` (all ≥ 0;
    at most one of the last two is non-zero); `net` stays `income − expense`.
  - Conservation invariant (test-locked): `intoHub == outOfHub == max(in, out)`.
  - **Known limits**: the two legs of one transfer booked on either side of a cycle boundary show up as a
    small transfer in/out in each cycle. Both legs of an internal transfer must be categorised
    `TRANSFER`. After each sync, `transfers::after_import` pairs the legs it can prove
    (see *Internal transfer pairing* below); a leg it leaves alone (ambiguous, manual, more than
    three days apart) still shows as an external transfer or as spending. The allocation view
    (`AllocationService`) keeps its own gross
    rule (incoming legs only) and is not changed here, so its contributions can differ from the Sankey's
    net per-account figures.
- **Endpoints** (member-scoped, under `/api/`):
  - `GET /api/cashflow/flow?period=` → `CashflowFlowResponse` (nodes + links) — `CashflowController`.
  - `GET /api/spending/by-category?period=` → ranked expense list — `SpendingController`.
  - `GET /api/spending/category/{categoryId}?period=` → per-category drill — `SpendingController`.
- **Frontend**: the diagram's card is folded until the member opens it (« Afficher le diagramme »),
  and stays open on that device afterwards (`picsou.budget.flowOpen` in `localStorage`): the
  breakdown above answers where the money went. The year's money in, money out and net show above
  the diagram on Year only; on Cycle the amount left at the top of the tab already breaks them
  down. The « Inclure l'épargne et les virements » switch appears when the period has any.
  Nodes take the money's role, not their category's colour (`flowNodeColor`): green for income,
  savings and money left, a lighter green for money taken back from savings or received from other
  accounts, mid grey for spending and money sent elsewhere, red only for a shortfall. Every node is
  named beside it, so category hues would add colour without meaning. The breakdown's bars are one
  green too, the uncategorized remainder grey.
  `CashflowSankey` measures its card with a `ResizeObserver` and draws the Recharts
  `Sankey` only when it is at least 640px wide: two 200px label columns
  plus a 240px diagram. A narrower card (phones, or a 768px window with the sidebar open, about
  392px) gets `FlowBars` (envelope-style progress bars) instead; with less room than the label
  columns Recharts would lay the columns out right to left. Pure mapping logic lives in
  `components/shared/flow-utils.ts` (unit-tested), keeping the component files Fast-Refresh-clean.
  Every Sankey node except the hub carries its name and amount, in 12 px like the charts' axes.
  A single income feeds each outflow itself (`sankeyGraph`): run into the hub, it drew a flat
  ribbon as tall as itself across half the diagram, a block that said nothing its own node did not.
  The hub is drawn only where two incomes or more meet. A ribbon takes the colour of where its money
  goes. Recharts sizes nodes by `(height − (n−1)·nodePadding) / total`, so the padding stays fixed
  at one label line (20px) and the diagram grows 36px per node in its busiest column past a 360px
  minimum: a long sink list can't squeeze the nodes, and the labels, to nothing; at 30px a row the
  50 € outflows were 2px slivers. The `FlowBars` sink list is titled "Income allocation"
  ("Répartition du revenu"), not "Out": it also holds savings, transfers and money left unspent, so it
  must not share a label with the expense KPI. When `hasTransferMovements(flow)` is true,
  `SpendingSection` shows a "Savings and transfers" switch in the diagram card header (default on);
  turning it off projects the graph client-side onto income and expenses only (`flowWithoutTransfers`,
  re-balanced with the backend's exact `net` via `SHORTFALL` or `UNSPENT` while preserving
  `__expense_more__` order) without refetching, and keeps the switch visible on transfers-only periods
  so the user can turn it back on.
- **Narrow cards never cut a name or an amount.** An envelope row keeps the category name on up to
  two lines beside what is left, which keeps to one line. A spending-breakdown row lets its
  transaction count drop under the name, and a card's title row puts its link or period choice
  under the title when both do not fit (`CardTitleRow`), rather than break the title. Grids take their columns from the tab's width, not
  the screen's, since the sidebar takes 300px of it: the parts of the amount left are a receipt (one
  line each between dividers, amount at the end) at every width, beside the figure from a 48rem
  card. They were blocks side by side until 2026-12-17: five different figures on one line read as
  one run. A part is a label and an amount, nothing more: the dues card beside lists the dues. The
  envelopes and dues cards sit side by side from 48rem, and a to-categorize row puts its controls beside
  the title only from a 54rem list.
  `e2e/narrow-cards.spec.ts` checks these at 360, 768 and 1024px, with a check that no text in the
  page is cut by its card or drawn over other text.
- **`MerchantAvatar`** (`components/shared/MerchantAvatar.tsx`) — initial monogram on a **neutral
  grey tile** (`--color-background-gray`, visible on a card in both themes), fully offline; switches
  to a proxied `<img>` only when `logo_fetch_enabled` (M5). Used across every transaction list. A
  hue hashed from the name used to tint each tile: a list of operations showed a dozen unrelated
  colours that read as categories.

### Internal transfer pairing

The pairing pass in `ledger/transfers.rs` finds the two legs of a transfer between two of a member's own accounts and
categorises both `virement-interne` (#450). `transfers::after_import` runs it once an import has
committed, right after dividend classification: after every member sync (`member_sync`), at the end of
each bank sidecar job, after a Revolut import and after a Finary import run from the Sync page.

- **Window**: the last 90 days of the member's owned, visible accounts, or from 3 days before the
  oldest row stored since the import began when that is earlier: Caisse d'Epargne and BNP read a
  year at once. Past the 90 days, a pair needs a leg this import stored: two older rows are never
  paired, but one can be when its other leg arrives. It is loaded 3 days wider on both sides: a row outside the window is never
  paired, but it still makes its group ambiguous, so a leg at the edge is not taken for unique
  because its rival was not read. Hidden accounts (often a second connector's copy) and loan and
  peer-loan accounts are left out: a repayment stays a `credit` expense.
- **Legs**: a debit and a credit on two different accounts, same currency, exactly opposite
  amounts, booked at most 3 days apart. Only cash legs qualify: no buy, sell, dividend, fee or
  interest (#1309), no Trade Republic `TRADING` row, no budget-neutral row.
- **Manual wins**: a leg with `category_manual = true`, or a hand-entered row saved with a
  category, never takes part, so its partner is not paired either.
- **Ambiguity**: a pair is taken only when each leg is the other's single candidate. Two debits
  for one credit, or two credits for one debit, leave every leg of that group alone. A manual,
  typed or same-account leg counts as a candidate too (a refund on the same account, the real
  partner categorised by hand), so it blocks a guess without ever being paired itself.
- **Idempotent**: a leg already in a `TRANSFER` category (`epargne`, `investissement`, a previous
  pairing) keeps its category, so a second run writes nothing. An `EXPENSE`/`INCOME` category set
  by a rule, the brand base or the AI is replaced, and a pending AI suggestion is cleared.
- **Known limits**: it pairs within one member's owned accounts only, never across family members
  or on co-owned accounts read through sharing. Manual and file imports (CSV, HomeBank, Actual
  Budget) and the first import of an Enable Banking connection are paired by the next sync, over
  its own window: older rows wait for a recategorize. A transfer whose legs differ (fees,
  currency conversion) is not detected. Deferred-debit card settlements (#363) are out of scope.

### Period navigation

All five period-aware budget views — Overview (cycle only), Cashflow/Spending flow, the savings
payments (`SavingsCard`), Spending breakdown, and the per-category drill — expose a **`PeriodNavigator`** component. It sits
next to the Cycle / Year toggle and lets the user step through past periods without leaving the page.

**Backend: optional `anchor` query parameter**

Every period endpoint accepts `?anchor=YYYY-MM-DD` (default: today):

| Endpoint | Cycle window | Year (YTD) window |
|---|---|---|
| `GET /api/cashflow` | `cycleFor(anchor)` | Jan 1 → anchor |
| `GET /api/cashflow/flow` | `cycleFor(anchor)` | Jan 1 → anchor |
| `GET /api/allocation` | `cycleFor(anchor)` | Jan 1 → anchor |
| `GET /api/spending/by-category` | `cycleFor(anchor)` | Jan 1 → anchor |
| `GET /api/spending/category/{id}` | `cycleFor(anchor)` | Jan 1 → anchor |

The computed `from`/`to` dates are echoed in every response; `PeriodNavigator` derives the display
label and step size from them rather than recomputing on the client.

**Year semantics**

- **Current year**: `from` = Jan 1, `to` = today (partial).
- **Past years**: `from` = Jan 1, `to` = Dec 31 (full year).

**Frontend: `PeriodNavigator`**

- **Label** — rendered from response `from`/`to` ("May 2026", "2024").
- **Prev / Next arrows** — step to the immediately preceding or following cycle (month) or year.
- **Jump menu** — the label is an Astryx `DropdownMenu` listing the last 24 months (cycle mode)
  or 6 years (year mode) as radio rows, the period on screen checked, for direct navigation
  without repeated clicking. A period older than the list checks no row.
- **No future periods** — the Next arrow is disabled when the current anchor is at or past the
  current period; the user cannot navigate into the future.
- **Cycle↔Year reset** — switching the Cycle / Year toggle resets the anchor to today so the
  user always lands on the current period after a mode change.
- **`keepPreviousData`** — the prior period's data remains visible while the next one loads,
  eliminating blank-flash transitions during stepping.

**Shared period state across tabs**

Previously each budget page held its own local `useState` for the anchor, lost on tab switch (Outlet
unmount). Since M6 the anchor is **shared and persisted**:

- `BudgetPeriodProvider` (mounted in `BudgetLayout`,
  `frontend/src/pages/budget/BudgetPeriodContext.tsx`) exposes `useBudgetPeriod()` —
  `{ anchor, setAnchor }` — consumed by every nested route page.
- The anchor is backed by `sessionStorage` (key `picsou_budget_anchor`), so it survives tab
  switches within the same browser session and is restored on reload.
- URL `?anchor=` query-param sync is a future enhancement (out of scope).
- On the This month tab one navigator, above the recap, moves the anchor for the whole page. The
  spending section's Cycle / Year choice reads the same anchor (Year means the year to date up to
  that cycle) and never resets it; a category page, which has its own navigator, still does.

### Sub-categories (the category tree)

Categories nest **one level deep** — a parent with leaf children (e.g. *Logement* → *Loyer*,
*Énergie*). Transactions **only ever attach to a leaf**; a parent is a pure grouping node. That
single rule is what keeps every total honest.

- **Settings** (`pages/budget/CategoriesCard.tsx`, `CategoryForm.tsx`) — the form's *parent* menu
  lists same-kind root categories; the list renders children indented under their parent. The menu
  is **disabled once a category already has children** (a parent can't become a child), mirroring
  the server's two-level cap.
- **Structural invariants** (enforced in `CategoryService`, test-locked in `CategoryServiceTest`):
  a parent and its children **share the same `kind`**; a category **cannot become its own ancestor**,
  and a parent that has children cannot itself be re-parented (so there are never grandchildren);
  **archiving a parent cascades to its children** (un-archiving likewise). `parent_id` is a self-FK
  `ON DELETE SET NULL`, so deleting a parent re-roots its children rather than cascade-deleting them.
- **The spending breakdown stays leaf-based** (`CashflowFlowService.spendingByCategory`). The server
  aggregates **strictly per leaf** and annotates each row with `parentId/parentName/parentColor`; the
  **client** (`SpendingSection.buildDisplay`) groups leaves under their parent and ranks each group at
  its rolled-up total. There is exactly one row per leaf, so no euro is ever counted under both a
  parent and a child — this is the double-counting firewall.
- **Parent drill** (`CashflowFlowService.categoryDetail`, `pages/budget/CategoryDetailPage.tsx`) is
  the *one* spending path that sums a subtree: anchored on a single category, it queries
  `category_id IN (parent + children)` and returns a per-child rollup (`children: ChildSpend[]`) above
  the subtree-wide transaction list; each child row drills one level deeper. A leaf drill has no
  children and falls back to the flat list. The page shows spending as a positive amount, as the
  list it is reached from does; a category that took in more than it spent reads as received,
  signed and green. Operations filed on the parent itself get a grey row of their own, without a
  link, so the sub-category rows add up to the total. The query keeps the previous figures only
  while the same category changes period, never from another category.
- **Parent envelopes roll up** (`BudgetService.toResponse`, a line in `EnvelopesTab.tsx`). `rollup` is
  **computed on read** (`!children.isEmpty()`), so an envelope on a parent automatically scores its
  whole subtree the moment a child exists — no stored flag. To stop a child's spend being counted
  twice, `assertNoEnvelopeOverlap` forbids a parent **and** any of its children both holding an
  envelope.

No migration was needed: `category.parent_id` + `slug` shipped in `V38` (M0) as foundation; M4 made
the tree user-facing across Settings, the Spending breakdown, the drill, and Envelopes.

### Recurring v2 — detection, auto-confirm & the activity feed

The pre-1.1.0 detector drifted on the raw `counterparty` and never auto-acted. M3 rebuilds it
around the canonical `merchant_label` identity and lets it **confirm high-confidence series
silently**, with a safety net so silent ≠ unexplained.

- **Recurring detector** (`backend-rs/src/budget/detection.rs`) — `group_by_identity` groups
  transactions by normalized merchant identity resolved in order: `merchant_label`, then
  `counterparty`, then `merchants::normalize(None, Some(&tx.description))` (shared with the
  series display label). Unenriched rows (such as imports or manual entries without a stored
  `merchant_label` or `counterparty`) therefore still group across varying dates and reference
  numbers and merge with later enriched rows; blank descriptions are skipped, while opaque dated
  rows whose stripping removes everything fall back to their trimmed text and stay separate.
  Some banks put a new reference in the text of each payment, so a transfer or direct debit without
  a counterparty gets a new identity every month. `candidates` therefore looks again at the
  identities that share one payee (`merchants::order_payee`: the words before the first reference).
  They are one series when their payments in one direction, taken together, are regular. When two of
  them are regular alone, or one at another cadence, or they already belong to two series, they are
  contracts with one payee, and each identity stands for itself. A series that joins an identity
  regular alone keeps the label of that one, so that it stays the same series when the contracts
  later separate, and confirms itself when that one would. A contract that takes over from another
  with the same payee, amount and rhythm looks like a changed reference: it takes the earlier one's
  series, with the name the member gave it, and can stay ignored when that one was. Internal
  transfers are left out of this second look (`internal_transfers`: a transfer category, or none yet
  and the other leg in another account that is no loan, within `MAX_DAY_GAP` days), and nothing is
  joined when the payee's latest payment is one: both legs bear the member's name, and the incoming
  one would be an income.
  When both directions are regular under one name, only one is listed: the one that already has a
  series, else an identity regular alone, else the income.
  The stored `merchant_label`, the rules and the brands do not change.
  `analyse(transactions)` then scores a `Candidate`:
  `confidence = 0.45·regularity + 0.35·amountStability + 0.20·volume`. Amounts are classified
  `FIXED` (≤ 0.15 spread) / `VARIABLE` (≤ 0.40) / `UNSTABLE` (rejected). A series **auto-confirms**
  only with **≥ 3 occurrences, regular intervals, FIXED amount, and confidence ≥ 0.80**. `assign`
  gives each group its existing series: the one its payments are already linked to, else the one
  with its label and direction, case-insensitively (`recurring::by_label` /
  `(member_id, lower(label))`), or the one with its label in the other direction, when it was typed
  by hand with the wrong sign and an amount within 40%, or was detected, is `STALE` and no longer
  has regular payments in the last 400 days. A series that was renamed, or whose references start to
  change, so keeps its id, label and status. While its payments go on, another payee that happens to
  bear its name neither takes it over nor is listed; once they are `STALE` or no longer regular,
  that payee gets it. One series goes to one group at most.
  A series typed by hand under another name is left alone. When a detected one looks like it
  (`typed_alike`: same direction, cadence and amount, no due day typed or one of the last four
  payments due that day give or take 3, no other counterparty typed), the detected one stays
  `SUGGESTED`, so a salary typed because it was never detected does not count twice. The member
  confirms it and deletes the typed one, whose due date does not advance; once the typed one is
  `STALE`, the detected one confirms itself. Each typed series holds back one at most (`held_back`):
  the one it already does first, even if the member then ignored it, else the closest amount, else
  the last one, as those whose references change, which had to be typed, come last.
  `upsert` **never resurrects an `IGNORED` series**, auto-confirms only what is still `SUGGESTED`,
  and on a price step stamps `previous_amount` + `price_changed_at`, while linking every grouped row
  via `transaction.recurring_series_id`.
- **Price-change detection** — `isPriceChange(prev, curr)` fires only on a step that is **both**
  ≥ 0.01 absolute **and** > 5% relative, so cent-level drift on a "fixed" subscription stays quiet.
- **Runtime status is computed, never stored** — `recurring_status` is a native PG enum
  (append-only), so `LATE` / `DUE_SOON` / `SCHEDULED` / **`STALE`** are derived in
  `RecurringSeriesResponse.from(s, today)` from `nextDueDate` (DUE_SOON window = 7 days). **`STALE`**
  takes precedence over `LATE`: a CONFIRMED series whose `nextDueDate` is ≥ `STALE_MISSED_PERIODS`
  (= 2) cadence steps before today (computed via `Cadence.next()`) is marked STALE — excluded from
  `upcoming()` but still listed in `findAll()` with an "Inactive" badge. It auto-reactivates (reverts
  to the appropriate active status) when the detector refreshes the series on the next sync. Same for
  the DTO-only `RecurringRuntimeStatus` / `RecurringActivityType` enums.
- **Activity feed (the safety net)** — `RecurringSeriesService.activity(member, today)` derives a
  newest-first "what changed" list from series state over a 60-day lookback (no new table): a recent
  `priceChangedAt` emits a `PRICE_CHANGE` entry, else a recent silently-auto-confirmed `CONFIRMED`
  series emits an `AUTO_CONFIRMED` entry (price change preferred; one entry per series). `undo(id)`
  is **context-aware and idempotent**: a price change is *acknowledged* (clear `previousAmount` +
  `priceChangedAt`, keep the new amount); a silent auto-confirm is *rejected* (→ `IGNORED`, so
  re-detection won't re-confirm it).
- **Endpoints** (member-scoped): `GET /api/recurring` (now carries the v2 fields + runtime status),
  `GET /api/recurring/activity`, `POST /api/recurring/{id}/undo`, plus the existing
  detect/confirm/ignore/CRUD.
- **Frontend**: the web page no longer shows the activity feed; what it said is on the rows
  themselves (`RecurringRow`). Since the 2026-12-17 design pass a row says one thing under its
  name, when it is next due: a date, "In 3 days", "Late since …" or "Inactive since …". Its amounts
  sit in one column at the end, the cadence under the amount only when it is not monthly; the range
  of a variable amount and the bank's leftover wording are behind an info icon beside it, and a
  price step is an arrow beside the amount whose tooltip reads "Went from 10.99 € to 13.49 € on
  13 Dec." until the member picks "Stop showing this price change" (`useUndoRecurring`, which
  acknowledges the step). A series the detector confirmed no longer says "Added automatically".
  Ignoring a followed series happens at once, with Undo in the notice for 10 seconds; an ignored
  one can be followed again from its menu. The MCP tools still read `GET /api/recurring/activity`.
- **Editing a series**: the row's menu has **Edit**, which opens `RecurringForm` (the same
  dialog as Add) filled with the series. The list owns the dialog, since an Astryx dialog draws
  where it is mounted. The form asks expense or income as a choice of its own, so the amount is
  typed as the statement shows it, and names a missing name, a zero amount or text that is not a
  date under its field when Save is pressed. Saving sends `PUT /api/recurring/{id}` with every editable
  field: the backend replaces label, counterparty, amount, cadence, next due date and category, so
  an emptied field is sent absent and cleared. The status is left as it was. A new amount,
  due date, cadence or counterparty sets `recurring_series.edited` (V179, SQLite V26): the detection
  leaves the figures alone until a payment that is later than the last one and not linked to the
  series yet, then they follow the payments again. A payment that comes while the series is ignored
  ends the edit too, so one followed again catches up. The expected amount is the median of the last
  ones, late on a new price, so an amount typed here or with a new series (`amount_typed`) stays as
  long as the last payment is nearer to it than to the median. It never makes a price step: only the
  payee changes a price. A new name or category edits no figure. The form is mounted
  only while open, so it always starts from the series as listed, and it keeps an archived
  category listed when the series still points at one. With hidden amounts, the edit dialog
  keeps the saved amount out of the input until you reveal it. You can edit other fields
  without revealing the amount. Closing the form resets the reveal for the next edit.
- **Recurring page layout (2026-12 redesign)**: `groupSeries` (`pages/budget/recurring-view.ts`)
  gives each series one place. Suggestions sit in a "To confirm" card at the top, shown only when
  some wait, with Confirm and Ignore on the row (no Undo: a series never goes back to suggested;
  no delete, which detection would undo). The followed ones come in two groups, expenses then
  income, heaviest monthly weight first, each headed by its monthly total from
  `pages/budget/recurring-summary.ts`, which normalises each cadence to a month and counts only
  `CONFIRMED` series that are not `STALE` (the same set the upcoming calendar projects). Under
  them, the ignored series fold behind their count, what ignoring does behind an info icon. The
  monthly totals open the card as a table whose amounts line up with the rows' (`RowAlignedAmount`
  leaves the menu's width after them). A stale series is greyed and left out of the totals. The
  last card lists the dues of the next 30 days, closed by their total as a row, and
  the home page's "To do" card counts the suggestions with a link here. Labels go through `lib/bank-label.ts` (`formatBankLabel`), which hides SEPA
  creditor / mandate / reference noise and rewords French transfer labels for display only; the raw
  label stays in the `title` attribute, and any synthesized wording comes from
  `budget.recurring.labels.*`, so it follows the interface language.

### Opt-in brand logos (M5)

Logos are a purely cosmetic, **off-by-default** layer over the offline `MerchantAvatar` monogram and
bank institution icons — they **never feed categorization** (ADR
[2026-06-09](../decisions/2026-06-09-merchant-kb-and-budget-ia.md)). The switch lives in the
budget preferences, in the **Budget** section of Settings, and the one
`budget_settings.logo_fetch_enabled` flag governs both merchant logos and bank/institution logos. It
was also in Appearance until the 2026-12 redesign; one place is enough for one flag. When a member flips
`budget_settings.logo_fetch_enabled`, `MerchantAvatar` points its `<img>` at the
proxy and still falls back to the monogram on any load error, so a disabled or broken proxy is
visually indistinguishable from "this brand has no logo".

- **Port/adapter seam.** `MerchantLogoPort.fetch(domain)` is the abstraction; `DuckDuckGoLogoProvider`
  (`adapter/`) implements it against DuckDuckGo's keyless public icon service
  (`https://icons.duckduckgo.com/ip3/{domain}.ico`) — the privacy-aligned choice for a self-hosted
  app. Swap providers (Google s2, Brandfetch) by implementing the port; callers never change.
- **No SSRF surface.** The `logoDomain` always comes from the **seeded, bundled `merchant_brand`
  table** — never from user input — so the proxy can't be steered at an arbitrary host. The fetch is
  defensive regardless: a 5 s timeout, a 1 MB body cap, and a catch-all mapping every failure to
  `Optional.empty()`, so a flaky upstream can't break a page or pin a request thread.
- **In-memory TTL cache** (`MerchantLogoService`, mirroring `PriceService`): keyed by **global brand
  id**, hits cached 24 h, **misses cached 1 h** (so an unknown or temporarily-failing logo isn't
  re-fetched on every render). `brandId → logoDomain` resolves through the in-memory
  `MerchantKnowledgeBase` snapshot — zero DB I/O per request.
- **Three gates in the controller** (`MerchantController`, `GET /api/merchants/{id}/logo`), in order:
  a **per-IP rate limit** (→ 429, so the proxy can't be abused as an open relay), the **per-member
  opt-in** (→ 404 when off, so the avatar falls back exactly as for a missing logo), then the
  cache/fetch (→ 404 for an unknown or logo-less brand). Authentication is enforced upstream by
  `SecurityConfig`; the response carries `Cache-Control: private, max-age=1d` so the browser caches
  per user.

### Key files

**Foundation (ingestion + categorization)**
- `backend-rs/src/ledger/model.rs` (`+ parentId` self-`@ManyToOne`, `+ slug`), `Transaction.java`
  (`+ merchantLabel`, `+ merchantBrandId`), `backend-rs/src/ledger/model.rs`,
  `backend-rs/src/ledger/model.rs`, `backend-rs/src/ledger/model.rs`
- **New**: `backend-rs/src/ledger/model.rs`, `backend-rs/src/ledger/model.rs` (+ Spring Data repos)
- `backend-rs/src/ledger/merchants.rs` (pure), `backend-rs/src/ledger/merchants.rs`
  (`@Component`, in-memory snapshot)
- `CategorizationService.java` — `autoCategorize` (enrich → rules → brand fallback),
  `learnRule`, `recategorizeUncategorized`, `categoriesBySlug`
- `CategoryService.java` — CRUD + `ensureSeeded(member)` (seeds defaults + slugs);
  categories are archived, never deleted
- Ingestion: `backend-rs/src/sync/enable_banking/` (dedup, then `autoCategorize`),
  `backend-rs/src/ledger/manual_transactions.rs`

**Spending / flow:** `backend-rs/src/budget/flow.rs`, `CashflowController.java`
(`/flow`), `SpendingController.java`, DTOs `CashflowFlowResponse`,
`SpendingByCategoryResponse`, `SpendingDetailResponse`.

**Recurring v2** (M3): `RecurringSeries.java` (+ `confidence`, `amountMin/Max`, `variable`,
`previousAmount`, `priceChangedAt`, `autoConfirmed`); `backend-rs/src/budget/detection.rs`
(identity/auto-confirm rewrite), `backend-rs/src/budget/recurring.rs` (activity + undo +
runtime mapping), `backend-rs/src/budget/recurring.rs`; DTOs `RecurringSeriesResponse` (extended),
**new** `RecurringActivityResponse`, `RecurringActivityType`, `RecurringRuntimeStatus`;
`RecurringSeriesRepository.java`; migration `V40__recurring_v2.sql`.

**Envelopes / Allocation** (pre-1.1.0 logic under the new IA; parent-envelope subtree rollup +
overlap guard added in M4): `Budget.java` + `BudgetService` + `BudgetController`;
`backend-rs/src/budget/`; `backend-rs/src/budget/allocation.rs` + `AllocationController`. Frontend:
`pages/budget/{EnvelopesTab,EnvelopeForm}.tsx` + `envelope-view.ts` (order, days left, the
categories offered); `pages/budget/SavingsCard.tsx` and `ShareRow.tsx` (a breakdown row, shared
with the spending breakdown); `pages/budget/CardHeader.tsx` (a card's title, hint and actions,
shared with Recurring); `components/shared/PrivateAmountField.tsx`.

**Sub-categories** (M4): `backend-rs/src/ledger/model.rs` (`parentId` self-FK), `CategoryService.java`
(tree invariants, archive cascade), `CashflowFlowService` (leaf-based annotation + parent drill),
`BudgetService` (rollup); frontend `pages/budget/{CategoriesCard,SpendingSection,CategoryDetailPage,EnvelopesTab}.tsx`.

**Opt-in logos** (M5): `MerchantLogoPort.java`, `DuckDuckGoLogoProvider.java`,
`backend-rs/src/budget/logos.rs` (TTL cache), `backend-rs/src/budget/logos.rs`
(rate-limit → opt-in → fetch gates); `backend-rs/src/http/rate_limit.rs` (`logoBuckets`);
`backend-rs/src/ledger/model.rs` + `BudgetSettingsService`/`-Request`/`-Response` (`logoFetchEnabled`).

**Frontend:** `pages/budget/BudgetLayout.tsx` (mounts `BudgetPeriodProvider`) +
`pages/budget/BudgetPeriodContext.tsx` (`BudgetPeriodProvider` / `useBudgetPeriod()`,
`sessionStorage`-backed anchor, key `picsou_budget_anchor`) + `budget-nav.ts` + the nested pages above;
`pages/budget/{RecurringTab,RecurringRow,RecurringForm}.tsx` + `recurring-view.ts` (groups, due
state, price step) + `recurring-summary.ts` (monthly totals) + `budget-meta.ts` (cadence labels); `lib/bank-label.ts` (display-only label cleanup);
`features/budget/{api,hooks}.ts` (TanStack Query, cascade invalidations rooted at `['budget']`);
`components/shared/{MerchantAvatar,CashflowSankey,FlowBars,flow-utils}.ts(x)`;
`pages/settings/SettingsPage.tsx` (the Budget section, hosting `ManageTab`) and its cards
`pages/budget/{BudgetPreferencesCard,RulesCard,RuleForm,CategoriesCard,CategoryForm}.tsx` +
`manage-view.ts` (readable rule text, the category tree, the menus' choices);
`app/KeepHashRedirect.tsx` (the former tab addresses);
`types/api.ts`; demo mocks in `demo/data/budget.ts` + `demo/index.ts`.

### Flow

```
Enable Banking sync ─▶ SyncService.fetchTransactions ─▶ dedup ─▶ persist (isManual=false)
                                                                      │
                              CategorizationService.autoCategorize    │
                              enrich (label + brand) → rules → KB      │
                                                                      ▼
                  transaction (category_id, merchant_label, merchant_brand_id, counterparty)
                       │            │             │            │             │
                   Overview      Spending      Envelopes   Savings       Recurring
                   (left to     (flow Sankey /  (cycle      (payments in) (detect)
                    spend)       Flow Bars)      spent)
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Embedded **offline** brand KB | Zero-config auto-categorization without ML; privacy-preserving for a self-hosted app | External / ML categorization service (ADR 2026-06-02) |
| KB as a **direct fallback** (no stored `BRAND` rows) | No per-member row proliferation; precedence preserved by run-order + the `categoryRef != null` guard alone | A `RuleSource.BRAND` rule per member-merchant |
| `enrich` always stamps label + brand | Clean names & brand links are universal, even for uncategorized transactions | Stamp only when categorized |
| In-memory KB snapshot, `volatile` swap | Thread-safe, zero per-transaction I/O, hot-reloadable on version bump | Query the DB per transaction |
| Category **tree** (`parent_id`) + `slug` | Sub-categories; stable join key between global brands and member categories | Flat category list / match on names |
| **Leaf-only** spend aggregation + client-side parent grouping | One row per leaf can't double-count under both parent and child; the client groups and ranks by rolled-up total | Server-side subtree rollups for the breakdown |
| Nested-route IA (`BudgetLayout`) | Clean, scalable navigation; Review becomes contextual | Single 7-tab page |
| Sankey from a 640px card, Flow Bars below (by measured card width) | The Sankey needs its two label columns plus a readable diagram; a viewport breakpoint misses the sidebar eating the width | One chart for all sizes / CSS hide / viewport `md` breakpoint |
| Configurable `cycleStartDay` (1–28) | Budgets track the pay cycle, not the calendar month | Fixed calendar month |
| `CategoryKind` pivot (INCOME/EXPENSE/TRANSFER) | Transfers between own accounts must not count as spend/income | Single flat list |
| **Silent auto-confirm** of high-confidence recurring series | Zero-config "grandmother" UX — nothing to triage in the ideal case | Always leave detections as `SUGGESTED` for manual review |
| Safety net: a silent price step said on its row, every silent action reversible from the row and from the notice | Silent ≠ unexplained; every silent action is reversible where the series is. "Added automatically" on every row was dropped in the 2026-12 redesign: it repeated itself down the list | Trust the math with no recourse; a separate feed under the page, which repeated the rows (the MCP tools keep it) |
| Recurring identity = `merchant_label` → `counterparty` → `merchants::normalize(description)`, then one payee whose references change | Stable grouping for enriched rows, while unenriched imports/manual rows with only a `description` still detect and merge cleanly without grouping opaque dated rows | Group only on `merchant_label`/`counterparty` (drops unenriched rows) or on raw bank strings (drifts on dates/references) |
| Runtime status (`LATE`/`DUE_SOON`/`STALE`) computed in the DTO | `recurring_status` is an append-only PG enum; transient states aren't persisted; `STALE` auto-reactivates without a DB write | Store every transient state as an enum value |
| Opt-in logos via a **server-side proxy** (off by default) | Enabling logos never leaks the member's IP or the list of brands they spend at to a third party on every render; lets us cache, gate, and rate-limit centrally | Browser `<img>` straight to a logo CDN |
| **DuckDuckGo** keyless icon service behind `MerchantLogoPort` | No API key or quota to manage in a self-hosted app; privacy-aligned; swappable in a single adapter | Google s2 favicons (routes every brand through Google), Clearbit / Brandfetch (API key + commercial terms) |

## Gotchas / Pitfalls

- **Budgets are in euros.** A transaction in another currency (Enable Banking, SimpleFIN, a manual or imported row) is converted with the current EUR rate before any envelope, cashflow, flow, spending, allocation or recurring-detection total (`budget::repo::amounts_in_eur`, and per-currency SQL sums for envelopes). Without a rate the amount stays unconverted and is logged, like every other ledger total. A category's page lists each row with its own amount and currency: only the totals are in euros. A recurring series is stored in euros, so the detection leaves out a payment without a rate (`repo::known_in_eur`) and takes it on a later run, without taking back what that payment had already moved in its own series: stored unconverted, it would weigh its foreign figure in the calendar, then read as a price change once the rate is back.
- **An automatic pass never overwrites a category chosen by hand while it runs.** Rules and the AI
  write through `repo::save_automatic_categorization`. A bank sync that rewrites rows it read goes
  through `transactions::update_synced`, which writes the category only when the sync itself changed
  it. Transfer pairing and the dividend pass take `transactions::lock_not_filed_by_hand` and leave
  out a row filed meanwhile. They write whole rows, so they also leave out one a sync corrected
  meanwhile (pairing still takes it when only its label changed, say, and keeps that label);
  pairing locks the member first, as every import that locks it does. A row a sync replaces by
  another (an Amex pending charge once posted) hands over the category it read.
- **Lazy seeding writes from a read path — the read method must be writable.**
  `CategoryService.findAll`/`ensureSeeded` and `BudgetSettingsService.get` create default rows on
  first access. The services are `@Transactional(readOnly = true)` at class level, and the seed
  runs via an *internal* call Spring's proxy **cannot intercept**, so it inherits the caller's
  transaction. The read methods are annotated `@Transactional` (read-write) on purpose, and seed
  helpers use `Propagation.REQUIRES_NEW` so external callers in a read-only transaction still get a
  writable one. `CategorizationService.loadContext`/`categoriesBySlug` are `@Transactional` for the
  same reason (they may trigger `ensureSeeded`). Drop an annotation and the first load 500s with
  Postgres `25006 cannot execute INSERT in a read-only transaction`. **H2 (the test profile)
  ignores read-only transactions and hides this — only the Dockerized Postgres stack surfaces it.**
- **The brand KB is read-only at match time** but `recategorizeUncategorized` *writes* — it must
  run in a writable transaction (same Postgres-only failure mode as above).
- **Sub-category totals never double-count because aggregation is leaf-only.** `spendingByCategory`
  returns one row per leaf (annotated with its parent) and the client groups; only single-anchored
  subtree ops — the parent drill (`category_id IN (parent + children)`) and a parent envelope's
  rollup — ever sum a subtree, and `assertNoEnvelopeOverlap` stops a parent *and* its child both
  holding an envelope. Add any new "spending by parent" query the same way (anchored on one node) or
  totals will drift. The tree is **two levels only** (`CategoryService` rejects grandchildren), and a
  transaction always lands on a **leaf** — never a parent.
- **`categoryRef != null` is the only thing protecting a user's choice.** Every categorization path
  goes through `apply`/`autoCategorize`, which short-circuits on an existing category. Don't add a
  path that assigns a category without that guard.
- **KB matching keys are pre-normalized.** Alias patterns in `merchant_alias` are stored
  lower-cased and accent/apostrophe-free; they are matched against `MerchantNormalizer.matchKey`,
  *not* the raw bank string or the display label. PHRASE aliases are tried before WORD so a
  sub-brand (`uber eats`) outranks its parent (`uber`).
- **Transfers are excluded** from cashflow/flow/envelopes but **feed allocation** — a transfer is a
  move between your own accounts, not spending.
- **Allocation stock uses the same EUR valuation as the dashboard (`liveBalanceEur`)**: FX, ticker
  price, live holdings. A sub-account (`parentAccountId != null`: Revolut pocket or money-box) is
  already inside its parent wallet's balance, so it is counted in its own class and the same amount
  is taken out of the parent's, never more than is left of the parent (a sub-account's stored
  balance can be older than its wallet's); a sub-account whose parent is not listed is skipped, as
  on the dashboard. A sub-account in its parent's own class stays in the wallet, a negative one
  moves nothing, and a skipped account is never valued, so its failing lookup cannot break the
  view. Summing `currentBalance` directly mixed currencies, coin quantities and stale holding
  totals.
- The cycle is **not** the calendar month; `cycleStartDay` 28 clamps to a short month's last day.
- Recurring detection needs **≥3 regular occurrences** with a stable amount; auto-confirm
  additionally requires a **FIXED** amount class and **confidence ≥ 0.80**. Identity resolves
  `merchant_label` → `counterparty` → `merchants::normalize(None, Some(&tx.description))`, then
  joins the identities of one payee that differ only by their references. Series are deduped
  case-insensitively per member via `(member_id, lower(label))`.
- **`IGNORED` is durable on purpose.** Re-detection (`upsert`) skips `IGNORED` series so a user's
  rejection — including an undone auto-confirm — is never silently re-confirmed on the next sync.
- **A recurring series follows its transactions out of the budget.** The list, the calendar and the
  activity feed leave out a series whose every linked transaction is budget-neutral or in a hidden
  or deleted account (`recurring::COUNTED`): a second connection's copy would otherwise count the
  same salary twice. Computed on read, so showing the account again brings the series back. A series
  no transaction is linked to counts. While both copies are visible each payment is there twice, so
  the group is not regular; detection then only links the copies (another account, same amount,
  within 3 days, the same label or else the same payee) to the series of the first ones
  (`unlinked_copies`); a copy that fits several series joins none. It also runs just before and just
  after an account is hidden or deleted. Both copies must be visible together for that: when the old
  account is hidden or deleted before the new one is linked, the series comes back once the new one
  holds three regular payments. MCP `get_recurring_series` still finds a series left out by its
  id. Typing the label of a series left out replaces it, an `IGNORED` one included: the member names
  that payment again, which overrides the rejection.
- **A series is written back whole, so whoever writes one locks it first.** The detection
  (`recurring::lock_by_label`) and the member's actions (`lock_series`) read it
  `FOR NO KEY UPDATE`, which still lets a sync that holds its transactions link one to a series.
  Without the lock, an Ignore clicked during a sync was undone, or put older figures back. An edit
  may delete a series left out of the list (`save_typed`), so it locks them all, in the same order.
- **`STALE` is computed, not stored; it auto-heals.** A CONFIRMED series whose `nextDueDate` is ≥
  `STALE_MISSED_PERIODS` (2) cadence steps in the past is shown STALE and omitted from `upcoming()`.
  It reverts to a normal status on the next detection run — no DB write required. STALE takes
  precedence over LATE so a long-lapsed series is not misleadingly flagged as merely late.
- **Activity-feed recency keys on domain `LocalDate`s, not audit `Instant`s.** `AuditableEntity`
  exposes `createdAt`/`updatedAt` as read-only (no setters, populated only by the JPA auditing
  listener), so they can't be set in pure-Mockito unit tests. The feed therefore keys recency on
  `lastSeenDate` / `priceChangedAt` (settable domain fields) — keep it that way or the service tests
  can't construct fixtures.
- **`undo` is context-aware *and* idempotent.** It branches on series state (price change →
  acknowledge; silent auto-confirm → reject), not on a client-supplied action, so a double-tap or a
  stale client can't drive it into a wrong state.
- **The logo opt-in is gated in the *controller*, not `MerchantLogoService`.** The cache is keyed by
  **global brand id** and is identical for every member who has logos on, so the per-member
  `logoFetchEnabled` check lives in `MerchantController` (→ 404 when off). Don't push the gate into
  the service, or you'll either serve the shared cache to opted-out members or fragment it per member.
  A disabled feature returns **404, not 403**, on purpose — indistinguishable from "this brand has no
  logo", so `MerchantAvatar` falls back to its monogram with no special-casing.
- **Logo *misses* are cached too (1 h TTL; hits 24 h).** Adding a `logo_domain` to a brand — or
  recovery from a flaky upstream — won't surface until the miss entry expires or `clearCache()` runs.
  Deliberate (no re-fetch storm on a page full of avatars), but it will surprise you in manual testing.
- **The logo `logoDomain` is never user input.** It is read from the seeded `merchant_brand` table
  via the in-memory KB, which is what makes the proxy SSRF-safe. If you ever let a caller pass a
  domain, you reintroduce the SSRF surface the design specifically avoids — add an allowlist instead.

## Tests

- `MerchantNormalizerTest` — pure, real-world cases (`PAYPAL *SPOTIFY`, `CB CARREFOUR … PARIS`, …)
- `MerchantKnowledgeBaseTest` — PHRASE-before-WORD precedence, word-boundary matching, reload
- `CategorizationServiceTest` — brand fallback **after** USER/AUTO, `categoryRef` guard never
  overridden, `merchant_label` always stamped
- `CashflowFlowServiceTest` — hierarchy, conservation invariant, `TRANSFER` exclusion, UNSPENT /
  SHORTFALL / per-account net SAVINGS sinks and WITHDRAWAL sources, TRANSFER_IN/OUT for unlinked accounts
  (out-and-back and Livret A → PEA covered), **leaf rows
  annotated with their parent**, and **parent-drill child rollup** (incl. a child with zero spend)
- `CategoryServiceTest` — tree invariants: parent attach/reparent, same-`kind` rule, two-level cap
  (no grandchildren), archive/un-archive cascading to children
- `RecurringDetectionServiceTest` (rewritten for v2) — stable identity, confidence math at the
  auto-confirm threshold, FIXED/VARIABLE classification, price-step detection, `IGNORED` never
  resurrected, `recurring_series_id` populated
- `RecurringSeriesServiceTest` — runtime status relative to "today" (incl. `STALE` at ≥2 missed
  periods, STALE precedence over LATE, excluded from `upcoming()`), activity feed (newest-first,
  price-change preferred, stale/user-confirmed excluded), context-aware undo
- `BudgetCycleTest`, `BudgetServiceTest` (incl. **parent-envelope subtree rollup** + the
  **overlap guard** rejecting a parent/child both budgeted), `CashflowServiceTest`,
  `AllocationServiceTest`, `SyncService` ingestion tests
- `MerchantLogoServiceTest` — per-brand TTL cache, hits/misses cached separately, opt-in gate lives
  in the controller (not the service), graceful empty on a failing provider
- Frontend: `flow-utils.test.ts`, `MerchantAvatar.test.tsx`, `features/budget` hooks via
  `make test-frontend`; the tabs in `budget-nav.test.ts` and `BudgetLayout.test.tsx` (links, current
  tab on a category, the count and what a screen reader hears), the former addresses in
  `KeepHashRedirect.test.tsx` and `app/routes.test.tsx`, the to-classify filter in
  `BudgetTransactionsPage.test.tsx`, the month page in `BudgetOverviewPage.test.tsx`,
  `OverviewTab.test.tsx` (the amount left and its parts, past cycles, dues, dividends line,
  envelopes), `month-outlook.test.ts` (the sum, the dues window, rounding) and
  `SpendingSection.test.tsx` (breakdown first, then the savings, one green for every category, Year
  without moving the anchor, the diagram folded then remembered open, the year's totals on Year
  only), `SavingsCard.test.tsx` (order, links, no total for the cycle, the year's total, empty and
  error), the Envelopes tab in `EnvelopesTab.test.tsx` (the month, order, overspent in red, delete
  and Undo), `EnvelopeForm.test.tsx` (missing fields, a zero cap, the categories refused, editing
  the cap only, the masked cap) and `envelope-view.test.ts`, the Budget settings in
  `ManageTab.test.tsx` (the month named beside the pay day, controls held while saving, the AI states,
  rules in sentence case, delete and Undo, the archived category kept in the menu, the tree, archive
  and Undo, the locked kind and parent) and `manage-view.test.ts`, the role
  colours in `flow-utils.test.ts`; in the browser,
  `e2e/mobile-layout.spec.ts` keeps the current tab whole at 375px after the count arrives, and
  checks the focus ring of the settings' Switch and Selector
- **`BudgetSeedWriteOnReadPostgresTest`** — the one Testcontainers integration test (real Postgres
  16, self-skips without Docker): seeding/recategorizing from a read-only caller must escape via
  `REQUIRES_NEW`, a write-on-read trap H2 masks but Postgres rejects with SQLSTATE `25006`. See
  [`docs/conventions/testing.md`](../conventions/testing.md).

## Links

- Related ADRs: [merchant-kb-and-budget-ia](../decisions/2026-06-09-merchant-kb-and-budget-ia.md)
  (1.1.0 redesign), [budget-cycle-and-categorization](../decisions/2026-06-02-budget-cycle-and-categorization.md)
  (original foundation)
- Updated: [bank-sync](./bank-sync.md) (transaction ingestion now included)
- American Express card payments appear as one-off upcoming charges when an amount and due date are available; see [amex-sidecar](./amex-sidecar.md). The amount due on a card in another currency is converted to euros with the current rate, like the calendar's other lines.
