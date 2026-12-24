# Feature: Accounts Overview (type tabs, summary card, grouped list)

> Last updated: 2026-12-23 (a balance entered for a past month keeps that day's invested amount)

## Context

The Accounts page (`/accounts`) lists the member's accounts grouped by asset type. Tabs narrow it
to one type (stocks, savings, crypto, etc.). Above the list, a summary card gives the selection's
amount, how it moved over a period the member picks, its curve, and the unrealised gain when the
selection has a cost basis: the same card as the home page's net worth, so the two read alike.

## How it works

### Header actions

One main action, an Astryx `Button`: "Add an account", "Add a property" under Real estate, "Create
a loan" under Receivables. Everything else is in a `MoreMenu` beside it ("More actions"): "Reorder"
under All, "Add an SCPI" under Real estate, "Show / Hide closed loans" under Receivables when one
is closed, "Connections" on every tab, and "Export data" outside the demo (the demo has no export
route, and an unhandled one would download a corrupt workbook). Four buttons used to wrap onto
two rows on a phone. While arranging, the header holds a single primary "Done".

The buttons sit beside the title only once the header itself is 40rem wide (a container query on
`PageHeader`); below that they go under it. A viewport breakpoint put them beside the title from
640px, and from 768px the sidebar leaves the content column about 420px: an account page's
buttons then crushed its title to a letter a line.

### Account list

The page lists accounts as rows, not cards: one Astryx `Card` per asset group, in
`ASSET_GROUP_ORDER` (everyday money first, debts last), each with a heading, the group's total
and one `ListItem` per account (`AccountGroupList`, `AccountRow`). A click anywhere on the row,
padding included, opens the account. Under a type's tab only one
group is left, so the heading and its total are dropped: the summary card above already says both.
From a 65rem-wide container the groups flow into two CSS columns, so a row does not stretch
its name and its amount 1,200px apart. A single group takes the whole width: alone in the first
column, it left the second one empty.

| Part | Bank / broker / crypto account | Property (`REAL_ESTATE`) |
|---|---|---|
| Mark | wallet logo key, connector logo, bundled brand asset, then the bank behind a bridge — see [bank-logos.md](./bank-logos.md); else a neutral disc with the group's glyph | the property-kind glyph on the same neutral disc |
| Name | `name`, wrapping instead of being cut, then a "Your share: 50 %" badge below 100 % and a "Closed" badge for a settled peer loan | same |
| Subtitle | type (only in a group that mixes several), bank (left out when the name already contains it): two words at most, so the bridge behind a bank is left to the account's page | property kind and city, joined by ` · ` |
| Amount | `listedAmount`: the member's share, a debt read positive under "Debts" | same |
| Age | on a connected account, always: "Synced 3 hours ago" in muted ink, a `Warning` glyph once `stale` or `old` | only when the valuation is `stale` or `old` |

A `LOAN` row adds what was borrowed under its subtitle, in whole euros, so how far along the
loan is reads beside what is left. A `PEER_LOAN` row adds how much is repaid ("43 % repaid"),
from the peer-loans overview the page already fetches; the day it is due back is on the loan's
page, since joined to the share by « · » the two read as one run. A loan behind its plan says "5 instalments behind"
in red on a line of its own above that (a badge cut it to "5 échéances de ret…" at 360px); one on
time says nothing, one settled says "Closed". Pockets stay under their parent account, indented, in their
own currency, and count nowhere in the group's total, since the parent's balance already holds them.

**Colour is not the signal.** The cards used to print every sync date in green, which said
nothing until it went wrong; a group of categories told apart by hue said nothing to a
colour-blind reader. The mark is neutral. A connected account says when it last synced in muted
ink beside an `ArrowsClockwise` glyph; a stale one swaps it for a `Warning` glyph in body ink
("Synced 3 days ago"), red (`FRESHNESS_TEXT_CLASS.old`) past a week. 1.3.14 showed no line while
the sync was fresh, so a healthy connected account read like a balance typed by hand and members
could not tell which accounts sync (#1421). A manual account has no line: it has no session to
lose. A debt being repaid is never red.

The warning has no tooltip: the whole row is a link, and a tab stop inside a link is a second,
nested control. The account's page, one click away, has the reconnect button.

`freshnessLevel(date, bounds, now)` (`frontend/src/lib/utils.ts`) buckets the age against a
bounds object. **Two scales, because the two dates are produced on entirely different
cadences** — a scale that cries wolf is one users learn to ignore:

| Level | `lastSyncedAt` (daily jobs) | `lastValuedAt` (monthly job) | Row |
|---|---|---|---|
| `fresh` | < 24 h | < 35 d | sync: muted line; valuation: nothing |
| `recent` | < 48 h | < 60 d | sync: muted line; valuation: nothing |
| `stale` | < 7 d | < 90 d | warning, body ink |
| `old` | beyond | beyond | warning, red |

Both live in `frontend/src/lib/constants.ts` as `SYNC_FRESHNESS_BOUNDS_MS` and
`VALUATION_FRESHNESS_BOUNDS_MS`. The valuation scale is month-shaped because
`SchedulerService.monthlyPropertyValuation` runs on the 1st of each month against sources that
themselves refresh twice a year: a 40-day-old estimate is the system working as designed.

A missing date is `unknown`, not `old`: never synced is not the same as very stale, and must not
read as an alarm. A manual account never warns: the sentence is about a sync, and a figure the
member types in has none.

The row re-reads the clock every 5 minutes, so a tab left open crosses a boundary without a
remount, and `now` is a parameter of `freshnessLevel` rather than a `Date.now()` call inside it,
which keeps the helper pure and its tests free of fake timers.

The property glyphs come from `frontend/src/lib/property-icons.ts` (`PROPERTY_KIND_ICONS`), which
`AddPropertyModal`'s kind picker shares so a property looks the same wherever it is shown.
They are keyed on `RealEstateMetadata.propertyKind` — the backend's `PropertyKind.parse` of
the free-text `property_type` column — never on the raw string.

#### Arranging

"Reorder" turns the rows into controls: the links go, and each row gets up and down buttons and
an eye that collapses the account. An account moves within its group only (`moveInGroup`), and
the full order is saved through `PUT /accounts/display-order`. Collapsed accounts leave the list
under "All" for a recap card with their count and total, whose "Manage" button opens the same
mode; while arranging they stay listed, faded, so they can be expanded again.

### Positions

Under the list, `PositionsCard` lists what the open tab's accounts hold, one Astryx `ListItem` per
line from `usePortfolio`, largest first: every position under All, the funds and shares under
Stocks, the coins under Crypto, nothing (no card) under a tab whose accounts hold no position. A
wallet's pockets go with it, and a collapsed account's positions stay listed, as every total counts
them. It replaces a "Patrimoine" card shown under All only, which had its own type pills over the
page's tabs, "Value" written on every row, a coloured dot and a type badge per line, and a "Euros"
line adding up the current and savings accounts the list above already shows.

| Part | A holding | A euro fund (PER, synced assurance vie) |
|---|---|---|
| Mark | the issuer's or the coin's logo; else the account family's glyph on a neutral disc, as an account's, never two initials ("AI" was Amazon and Apple) | a piggy bank: no issuer, no logo looked up |
| Name | wrapping, never cut | its translated label |
| Line under | two words: `NVDA · PEA BoursoBank`; a coin by its count in its own unit, `0.032 BTC · Wallet`. A share's count is in its sheet: a third word made a run | the account |
| Figures | the value, then the unrealised gain coloured by sign | the value |
| Warning | "Last known price: 12/12/2026" when the price is not today's (`priceStale`) | none |

The header names the two figures once ("Value and unrealised gain") and wraps under the title as a
whole where it does not fit beside it (German on a phone); each gain also carries a visually hidden
label, since a screen reader reaches a row without its header. A live price says nothing: the green
"live" dot only told that all was well. A search appears from nine lines, by name, translated label,
ticker or account; a tab too short for it ignores a query typed on a longer one. Rows off screen
skip layout (`content-visibility: auto`): an exchange can list a hundred coins.

A holding opens `HoldingDetailSheet` in the operations' panel (`DetailPanel`: a 560 px Astryx
drawer from 768 px, a bottom sheet on a phone), named after the line, its ticker and account type
under the name. Its curve (`ValueChart`) shows one share's price, or the whole line beside what
went in, dashed. Seven periods: 24 hours (hours on the axis and in the tooltip), 7 days, 1 and 3
months, the year to date labelled with the year ("2026"), 1 year and everything; a phone's row
shows the short marks of a stock app ("1M", "1A"). The change under the figure (`PeriodChange`)
runs from the curve's first point to its last, never from the line's own value, which can come
from another source, and names its period. Then the facts: quantity, what went in with the price
per share, the unrealised gain with its share under it, the account (a link, plain text on that
account's own page), the kind and the last update. A fund's composition follows; behind a folded
"Advanced", the price alias of a PEA or securities line and "Classify", whose dialog opens over
the panel. Closing gives the focus back to the row.

### Connections

The connections are part of Accounts: they feed it, and a stale row sends the member to them.
"Connections" in the "More actions" menu opens them; the account menu's "Sync" row is gone, and
the menu and the tab bar keep Accounts current there (`NavEntry.nested`). The page keeps its
`/sync` address, because the providers' OAuth callbacks (`/sync/callback`,
`/sync/louve/callback`) are registered there.

`SyncPage` has two views, and the URL alone picks one, so Back, deep links and the callbacks land
right:

- **The list** (`/sync`): a search, then one card per group of `CONNECTOR_CATALOG`, in
  `SYNC_CATEGORIES` order: banks, brokerage and savings, crypto and wealth, "Import from another
  app" (Finary, Actual Budget, HomeBank), and "Your accounts" (which accounts are shown). Each
  connector is a row with its one-colour emblem on the neutral disc of the account rows, its name
  wrapping rather than cut, a caret, and an "Unavailable" badge in the desktop app for a bank it
  does not ship. From 42rem of width the groups flow into two columns. A group with no match is
  left out; with none at all, the page says so.
- **A connector's page** (`connectorPath(id)`, `/sync?tab=bnp`): its name as the title, Back to
  the list, and its panel at full width. An unknown `?tab=` shows the list.

It replaces a page with two filters (category chips over a search), a column of 30 tabs beside the
open panel, and on a phone a strip of tabs to swipe through. Generic "Banks" (Enable Banking) is
now "European banks", so it no longer repeats its group's heading.

### Account page

`/accounts/:id` is laid out by what the account is, `accountTemplate(type)` in
`account-template.ts`: cash (current accounts, livrets, other), investment (every
`HOLDING_ACCOUNT_TYPES` type, crowdfunding included: its money moves in the platform's wallet), SCPI, card, property, loan and loan to a relative. One page for all
of them called a house's value a "current balance", repeated it under three more labels, drew two
curves of the same estimate and listed an empty ledger and monthly statements under it.

- **Header.** The type and bank above the name; for an owner, "Edit" (an Astryx `Button`), then a
  `MoreMenu`: "Pin to Home" or "Unpin from Home" (`usePinToDashboardItem`; a co-owner has it too,
  as pinning is the viewer's own display), "Monthly snapshots" (not on a loan to a relative),
  "Close the loan" on an open loan to a relative (`useClosePeerLoanItem`) and "Delete", the
  owner's. The pin was a star button of its own whose fill alone said its state.
- **A balance entered in "Monthly snapshots"** (`POST /api/accounts/{id}/history`) is stored with
  the invested amount of its day, not today's, which would draw a gain or a loss that never
  happened. An account without lines invests the balance entered, so its gain is 0 (on a manual
  ledger this holds today too: its balance is computed after the write). On a past day, one with
  lines, or a synced insurer contract that reports its cost basis (CORUM Life, Yomoni, Linxea),
  keeps the invested amount of the point already there that day while it is known (an invested
  amount less than a cent from its balance means unknown), else the amount its two neighbours share when the
  points just before and just after, both written by a sync or the daily job (not typed), know the
  same one: nothing was paid in or out between them. A day a history rebuild drew after the fact
  counts as neither, since it leaves the cash out while the balance entered counts it. Otherwise it invests the balance entered and
  claims no gain, as it does when a line has no cost basis (its stored amounts are
  stand-ins), even the day before today, so the gain curve can dip to 0 on that day rather
  than show a gain that was made up. Correcting an old balance on an account whose lines have all
  been sold sets that day's gain to 0. A loan keeps its own cost basis. A point stored before this
  fix with today's invested amount stays as it is: on an account without lines, entering the same
  balance again for the same month repairs it (`valuation::upsert_statement_from_native`). On one
  with lines it cannot: its wrong invested amount differs from its balance, so it reads as known.
- **Summary card.** Every account opens on `AccountsSummaryCard`, the
  Accounts page's card: the figure under its name, its curve over a period from the account's own
  line of `GET /api/history` (1200 months, filtered by the period instead of fetched again), and
  its facts (`account-facts.ts`). An investment account's are its gain and what went in, from the
  same history, and its cash or euro fund; an SCPI has none, being its own basis; a card's are its
  statement, due date, kind and miles, the date with its month abbreviated so two facts share a
  phone's row. A property's figure is its "Estimated value" and its facts (`propertyFacts`) come
  from its line of the real-estate summary, share-weighted in euros as on the Accounts page: the
  gain over its cost, what is still owed and its share of the value, the net value, the rent, and
  for a co-owned property what the share is worth, with a footnote saying the figures are that
  share. A loan's figure is what is still owed, from its schedule, with no curve of its own: the
  schedule below is the page's curve. The page waits for the schedule rather than show the whole
  loan's balance and jump to the member's share; without one, the balance alone. A loan to a
  relative's figure is what is still owed too, with what was lent and when, the capital back, the
  interest and the planned return (`peerLoanFacts`, see [peer-loans.md](./peer-loans.md)); one
  without its terms has no summary, only its section asking for them. A converted
  account adds its balance in its own currency. The card's name, colour dot and
  type badge are gone: the title already says them.
- **No curve for a saw.** A current account's balance rises with each pay and falls through the
  month, and a card's debt resets on each statement: `drawsBalanceCurve` leaves their curve, period
  and change out, and a current account shows instead what came in and went out this month
  (`monthFlows`), counted in the account's currency once its ledger holds a transaction. Rows in
  another currency have their own line, and are never added to the account's.
- **Sections under the summary.** A loan has no ledger; under its summary come its schedule and
  its terms (`LoanDetailSection`, see [loans.md](./loans.md)). A loan to a relative has none
  either: its capital against the plan, its terms and its repayments (`PeerLoanDetailSection`).
  It used to open on a section of its own that repeated its figures in two grids. A property has
  no ledger either; under its summary come its loans (`PropertyFinancingCard`, a link each, a balance only
  when there are several, since one would be the "still owed" above), how its value is estimated
  (`PropertyValuationCard`: typed by the owner, or the last estimate's date and reliability, and
  "Re-estimate"), its characteristics and its owners. The estimate used to be stated three times
  and drawn twice, the second curve from the monthly valuations.
- **Ownership.** `OwnershipEditor` lists who holds the property or the loan and in what share;
  "Edit" opens the split in an Astryx `Dialog` with its own Save. The form used to sit open on the
  page with a Save of its own. Shares are written by `formatShare`: "100 %", "33,3 %".
- **SCPI position.** The shares, the two prices, the dividends and the distribution, in an Astryx
  `MetadataList`; the value at the withdrawal price is the figure above and is not repeated, a
  provider's fund code shows only once a sync set one, and the date of entitlement is formatted.
- **Order.** The summary, an assurance-vie's contract figures, the positions, the dividends, the
  realised gains, then the ledger.
- **Positions and realised gains.** Tables whose columns follow the card's width
  (`useWidthTier`, measured rather than hidden by CSS, so a figure is never in the page twice):
  every column on a wide card; beside the sidebar or on a tablet, the quantity and the average
  price go, the quantity moving under the name; on a phone, the name and the value, the gain under
  the value. The ticker and the name share the first column, sorted by name. Eight columns used to
  scroll sideways on a phone, three of them visible. A row's edit, classify and delete are an
  Astryx `MoreMenu`, a bottom sheet on a phone. Quantities are written in the reader's language
  (`formatQuantity`): `money.quantity` only masks, and the tables printed "0.5" in French.
- **Dividends.** A short list (`AccountDividendsSection`): the next four payments, when each is
  paid, by whom, how much and whether that amount is announced or estimated, then "Show the next
  2". A PEA says once, on a line under the total, that they stay in the envelope; a row that
  stays in it says so on a line under its date. "Detached on" is not followed by "payment date
  unknown", which is said only when there is no date at all. It replaces a carousel of cards with four
  badges, two dates and a per-share amount each.
- **Ledger.** `TransactionsList` with `singleAccount`: it opens on the latest month that has a
  transaction, named above its first day, and "Show November 2026" adds the month before that has
  one; a search looks through every month. Rows leave the account name off. A current account's
  whole history ran past 8,000px.
- **Livrets.** The ledger and the rate settings are two Astryx tabs, "Transactions" and "Rate and
  interest" (`?tab=config`); under the first, the card leaves its own title to the tab.

The month's "still to come" the audit asked for is not there yet: a recurring occurrence does not
carry the account it will be paid from.

### Sorting the position tables

Every column of the three tables on the account detail page — `HoldingsTable`,
`PositionsByProduct` and `RealizedPnlSection` — is a sort key. `useTableSort`
(`frontend/src/hooks/use-table-sort.ts`) holds the state locally, per the
[UI-filter ADR](../decisions/2026-04-05-component-local-state-for-ui-filters.md).

The three are Astryx Tables. A column's label is a `SortHeader` (`components/shared/SortHeader.tsx`),
a button over the whole label whose arrow is bound to the last word, so a long label ("Prix moyen
d'achat") wraps under itself without a word being cut for the arrow. It is not the Astryx sortable
plugin: that plugin's first press always sorts ascending, and its hidden description says so, where
a figure column here starts with its largest line. `useAriaSort` (in `use-table-sort.ts`) puts
`aria-sort` on every sortable header cell, `none` on those not in use.

Column widths are shares with low floors. An Astryx Table's minimum width is its largest floor
scaled up to the whole row of shares, so one generous floor widens every column with it and the
table scrolls sideways well above the width it was planned for. A figure column keeps the 60px
floor; on a phone the value, alone beside the name, takes a fixed 120px, enough for a six-figure
amount on one line in the phone's larger type. Amounts never wrap inside themselves.

In `HoldingsTable` the position's name is a button that opens its detail, the way in for a
keyboard and a screen reader; the rest of the row is a wider target for a pointer. A press on the
actions menu, or on anything it draws in a portal (its phone sheet included), never reaches the row.

Three rules the comparator carries, each of which was a way to get this wrong:

- **Nulls sink to the bottom in both directions.** A dash means "we could not price this line",
  not zero — the same distinction `PositionsByProduct` already makes when it refuses to publish a
  subtotal over an unpriced row. Ordering null as the smallest value would float the lines we know
  least about to the top of an ascending sort.
- **The sort is stable and never in place.** Rows that tie keep the order the API sent them in, so
  sorting on a column that is empty for every visible row is a no-op rather than a shuffle.
- **Text compares through an `Intl.Collator`.** "Élan" starts at U+00C9, above `Z` in code-point
  order; a raw `<` would file every accented fund name after "Zeta".

The default is **value, descending** — the biggest line first is what the reader is nearly always
after. `PositionsByProduct` keeps **one** sort for its three product sections and applies it inside
each: the SPOT/STAKING/LENDING sequence is editorial, not data, and survives any column picked.

`AccountDetailPage` passes `key={accountId}` to all three, which is what resets the sort when the
reader moves to another account — React Router keeps the same component across a change of `:id`,
so without the key a sort chosen on one portfolio would silently carry over to the next.

### Opening date

`account.opened_at` (V91) records when a wrapper was opened, as the member states it. The account
form offers it for the types whose taxation turns on the plan's age — `PEA`, `ASSURANCE_VIE` and
`PER`, listed in `OPENING_DATE_TYPES` — and the xlsx export prints it under the account's type.

**It is not `created_at`.** That column dates the Picsou row; a PEA opened in 2014 and typed in
last month has ten years between the two, and the ten years are the point. Nothing backfills it
for the same reason: no existing row can know its own opening date, and deriving one from
`created_at` would put a fabricated fiscal anniversary in an export.

**A null in `AccountRequest.openedAt` means "leave it alone", not "clear it"** — the same rule
`logoKey` carries, and for the same reason: the MCP `update_account` tool has no such parameter
and sends null on every call, so treating it as a clear would wipe the date the first time an
agent renamed the account. The cost is that the form can change the date but not blank it.

One sync fills it: the [CORUM Life](./corum-life.md) sync writes the contract's `creationDate`,
and only while the column is null. A date the member typed is never overwritten, because it may
be the one their paperwork carries.

The column is deliberately general rather than `pea_opened_at`: a PER, a PEA-PME and an
assurance-vie all have the same shape of rule at different thresholds. Extending the field to
another type is one entry in `OPENING_DATE_TYPES`.

### Receivables tab

When the **RECEIVABLES** tab is open, the header's main action is **"Create a loan"**: it
opens the manual form with the peer-loan type preselected, then lands on the account detail
where "Configure the loan" is waiting. The tab reads like any other: the summary card's figure is
what relatives still owe ("Owed to you"), its change uncoloured as a debt's is, the interest
accrued on top is a fact under the curve, and each borrower is a row with its progress and, when
late, its badge.

It used to show a peer-loans overview card instead: the same total, the open-loan count, a second
curve of the same figure, and a table repeating every row's amount. Each figure is now shown once.
**"Show closed loans"**, in the header's "More actions" menu, reveals closed loans in the list.
When every loan is closed the tab would be empty, so it says so ("All your loans are closed")
and offers that action, rather than the "no account yet" state. Who owes what is deliberately
here rather than on the Dashboard or Analysis: it is operational, not a wealth-allocation view.

### Life-insurance contract figures

A synced assurance-vie (CORUM Life) carries `AccountResponse.contract` — `paidInEur` (gross
payments), `netInvestedEur`, `scheduledPaymentEur` and `scheduledPaymentCadence` — null when the
insurer reports none of them. They come from the `account` columns `provider_paid_in_eur`,
`provider_invested_eur`, `scheduled_payment_eur` and `scheduled_payment_cadence` (V125), mapped by
`AccountContractResponse.from`; the cadence is a `RecurringCadence`. `AccountDetailPage` renders `LifeContractSection` for an
`ASSURANCE_VIE` whose `contract` is non-null: the opening date, the date the eight-year tax
advantage starts (`openedAt` + 8 years, computed on the date string so no timezone shifts the
day; a 29 February lands on the 28th in a non-leap year), gross payments, net invested (the gain is not repeated: the page's portfolio
performance already shows it against the same net invested amount), and
the scheduled payment as amount plus cadence suffix (`150 €/mois`). A row whose value is null is
left out rather than shown as a dash. That portfolio performance uses the contract's net invested —
never a sum over the fund lines — for the reason in [corum-life.md](./corum-life.md). Amounts render in
the foreground ink, like every other figure on the page.

### Summary card

`AccountsSummaryCard` sits under the tabs, on every tab. Its label says what the figure is: net
worth under All, "Total" under a type, "Still owed" under Debts, where the amount and its curve
read positive, and "Owed to you" under Receivables. Below the figure, the change since the first
reading of the chosen period (1 month, 3 months, 1 year, all), named after it ("over 12 months");
a debt's or a receivable's change is not coloured (`neutralChange`), since either going down is
money being repaid. The period control and the curve are the home
page's (`ValueChart`, `lib/periods.ts`). The period starts at 1 year and is the card's own state;
the card is keyed by the tab, so a new tab starts on its own figures.

The card replaced a "Total" whose variation named no period and was in fact the unrealised gain,
beside a "Gain" chart with one colour per account family and no legend. Below the curve, the card
now names the selection's own figures (`facts`, built by `pages/accounts/summary-facts.ts`), each
a label over its amount, with an `InfoTip` where the term needs one:

| Tab | Facts |
|---|---|
| All, a type with a cost basis | unrealised gain ("loss" when negative) and its share, counted since the money went in, so it is never read as the period's change |
| Real estate | still owed and its share of the value, net value, the gain over the purchase price with its fees, the monthly rent; a note when a property company share has no withdrawal price |
| Receivables | interest accrued |

A fact shows only when it adds something: with no loan left, "still owed" and "net value" would
both repeat the total, and a gain without any purchase price would be the whole value. The Real
estate facts come from `GET /api/real-estate/summary`, asked for as soon as the member holds a
property, so they are there when the tab opens rather than pushing the list down after it. They replace a
property card below the summary that repeated the total and listed the loan twice. Its gain is
summed over the properties that have a purchase price, not taken from the server's total: the
server counts a property without one at its whole value.

The facts sit two to a row on a phone and four from a 34rem-wide card; a fact alone on its row
takes the row, so its label does not wrap beside an empty column, and a help icon stays with the
label's last word when the label wraps.

The gain's test is `hasPnl`, and it covers two different sources of a basis:

- **an investment account** — `HOLDING_ACCOUNT_TYPES` (PEA, COMPTE_TITRES, CRYPTO,
  EMPLOYEE_SAVINGS, ASSURANCE_VIE, PER, CROWDFUNDING), whose basis is the sum of its holdings'
  cost (a crowdfunding account without lines falls back to its balance, so its gain is 0)
- **a property** — `hasMeasurableGain(account)`, i.e. a `REAL_ESTATE` account whose
  `realEstate.costBasis` is positive

Cash-only tabs (Savings, Current accounts) have no gain line: their PnL is 0 by construction.

#### Where a property's gain comes from

A property holds nothing, so `AccountService.valuation()` falls back to
`invested = currentBalance` and the snapshot's `pnl` is structurally 0 — the Immobilier filter
showed a total and no gain line for exactly that reason. Its real basis is the purchase price plus
every acquisition fee, already on the wire as `RealEstateMetadataResponse.costBasis`, and already
what the Real estate facts and a property's own gain measure against.

`frontend/src/features/accounts/pnl.ts` substitutes it. Two pure helpers, used for the summary
card's gain:

| | `accountInvestedAt` | `accountPnlAt` |
|---|---|---|
| not `REAL_ESTATE` | `point.invested` | `point.pnl` |
| property, basis > 0 | `costBasis × sharePercent / 100` | `point.total - costBasis × sharePercent / 100` |
| property, no basis | `point.total` | `0` |

The basis is weighted by the viewer's `sharePercent` (absent means 100), because `point.total` is
already the viewer's share of the value. Comparing the full basis with the share-weighted value
reported a co-owned property as a large fake loss (issue #1203).

The third row is the one that matters. A property described but never given a purchase price
contributes its own balance to the denominator, so it reports no gain. Leaving it out of the
denominator while its balance stayed in the numerator is the partial-basis mismatch
`AccountService.valuation()`'s javadoc warns about — it would report a gain the size of the whole
property.

This is a **frontend-only** substitution, on purpose. Making `calculateInvestedAmount` return the
cost basis for a property would be the tidier fix, but existing `balance_snapshots` rows carry
`invested = balance` for properties, so the curve would step at the deployment date — and it would
silently move the dashboard's net-worth PnL too.

### The selection over time

The curve draws the figure above it, and comes from the history the page already holds: one
`useHistory(allAccountIds, 1200, true)` query, whose `split` breakdown gives each account's
reading. A tab sums the readings of its own non-pocket accounts at each date; nothing is fetched
again on a tab or period change. Each reading is that account's share of net worth (share-weighted,
a loan counted against it), as the page total is, so the curve ends on the figure; under Debts both
are negated to read as what is owed. While the history loads the card shows a skeleton; with fewer
than two readings in the period it says so and claims no change.

### Type tabs

An Astryx `TabList` (`role="tablist"`) over one panel: the summary card, the category cards and
the list. A tab is offered for "All" and for each type the member has an account of, in the list's
order (`ASSET_GROUP_ORDER`); an empty type has none. It used to have a filter chip behind a "More"
menu, but everything it led to (a property, a loan to a relative) is in "Add an account". A tab
that loses its last account hands over to "All". The tabs scroll sideways when the row is too
narrow, and are hidden while arranging, which covers every account.

`edge="outsetStart"` puts the first label on the page title's line. Astryx reads the gutter from a
container that publishes `--container-padding-inline-start`; the page's is a plain div, so the
tab list sets it itself (1rem, the smallest gutter: the move stops at a tab's own 12px anyway).

| Tab | Account types |
|-----|---------------|
| STOCKS | PEA, COMPTE_TITRES, BROKERAGE, EMPLOYEE_SAVINGS, ASSURANCE_VIE, PER |
| METALS | PRECIOUS_METALS |
| SAVINGS | LEP, LIVRET_A, LDDS, LIVRET_JEUNE, PEL, CEL, SAVINGS |
| CHECKING | CHECKING |
| CRYPTO | CRYPTO |
| REAL_ESTATE | REAL_ESTATE, SCPI |
| CROWDFUNDING | CROWDFUNDING |
| RECEIVABLES | PEER_LOAN |
| DEBTS | LOAN, CREDIT_CARD |
| OTHER | OTHER |

The types come from `features/accounts/asset-groups.ts`. Crowdfunding has a tab of its own rather
than sitting under OTHER: a platform account such as La Première Brique carries dozens of loans, no
longer a marginal "other"; its accounts take the group's mark (`GROUP_ICON`) like any other.

### History fetching

The page issues one `useHistory` query, `GET /api/history` over every non-pocket account, 1200
months, `split=true`: each `NetWorthPoint` carries an `accounts` map of per-account
`{ total, invested, pnl }`. The summary card's curve and its gain read that breakdown for the
selected accounts. The backend builds it from the stored balance snapshots, with ownership-share
weighting and EUR conversion, and appends a live point.

### Key files

- `frontend/src/components/shared/AccountForm.tsx` — `OPENING_DATE_TYPES` and the date field
- `frontend/src/components/accounts/LifeContractSection.tsx` — an assurance-vie's contract figures on the detail page
- `backend-rs/migrations/V91__account_opened_at.sql`
- `frontend/src/pages/accounts/AccountsPage.tsx` — header, type tabs, summary, category cards and the grouped list
- `frontend/src/pages/accounts/AccountsSummaryCard.tsx` — the selection's figure, change, curve and facts; `showsCurve`
- `frontend/src/pages/accounts/AccountDetailPage.tsx` — an account's page, laid out by its template;
  an account the server answers 404 for is said missing, with no retry, and only a failed load
  offers one
- `frontend/src/pages/accounts/account-template.ts` — `accountTemplate`, `drawsBalanceCurve`, `monthFlows`
- `frontend/src/pages/accounts/account-facts.ts` — an account page's facts: in its currency, the month's flows, an investment's, a card's
- `frontend/src/components/accounts/usePinToDashboardItem.tsx` — the page menu's pin entry
- `frontend/src/hooks/use-width-tier.ts` — `useWidthTier`, the narrow, medium and wide tables
- `frontend/src/components/shared/HoldingsTable.tsx`, `PositionsByProduct.tsx`, `RealizedPnlSection.tsx` — an investment account's tables
- `frontend/src/components/dividends/AccountDividendsSection.tsx` — the upcoming dividends' short list
- `frontend/src/pages/accounts/summary-facts.ts` — the facts: the gain, the property position, the interest owed
- `frontend/src/components/shared/ValueChart.tsx` — the one-amount curve shared with the home page
- `frontend/src/lib/periods.ts` — the periods and their first day, shared with the home page
- `frontend/src/pages/accounts/AccountGroupList.tsx` — one card per asset group, the arrange controls
- `frontend/src/pages/accounts/AccountRow.tsx` — one account row, its mark, subtitle and staleness warning, a loan's progress and late badge; `PocketRow`
- `frontend/src/pages/accounts/PositionsCard.tsx` — the open tab's positions, their marks, search and detail sheet
- `frontend/src/pages/sync/SyncPage.tsx` — the connections list and each connector's page
- `frontend/src/features/sync/connector-catalog.ts` — the connectors, their groups and `connectorPath`
- `frontend/src/components/layout/sidebar-nav-items.ts` — `NavEntry.nested`, Accounts current on `/sync`
- `frontend/src/features/accounts/hooks.ts` — `usePortfolio`, every account's holdings and euro funds as lines
- `frontend/src/pages/accounts/account-list.ts` — grouping, group totals, the member's share, moves within a group
- `frontend/src/features/accounts/asset-groups.ts` — `ASSET_GROUP_ORDER`, the order the groups are listed in
- `frontend/src/components/shared/AccountCard.tsx` — the older card, still used by the home page's favourites and the savings-rate summary
- `frontend/src/lib/property-icons.ts` — `PROPERTY_KIND_ICONS`, shared with `AddPropertyModal`
- `frontend/src/features/history/hooks.ts` — `useHistory` hook (`GET /api/history`)
- `frontend/src/demo/index.ts` — mock history data (12 months per account)

### Flow

```
AccountsPage
  ├─ useAccounts()                          → list of all accounts
  ├─ useHistory(allAccountIds, 1200, true)  → split time series for the summary card
  ├─ usePeerLoansOverview()                 → each loan's progress and state, the interest accrued
  ├─ useRealEstateSummary(under Real estate) → the property position
  │
  ├─ tabs                                   → All + each type with an account
  ├─ filteredNonPockets (useMemo)           → non-pocket accounts of the open tab
  ├─ summaryHistory (useMemo)               → their readings summed per date (negated under Debts)
  ├─ hasPnl / pnl                           → the gain, when the selection has a cost basis
  ├─ summaryFacts (useMemo)                 → gainFact / realEstateFacts / receivableFacts
  │
  ├─ <TabList> (when more than one tab)
  ├─ <AccountsSummaryCard facts>
  ├─ <AccountGroupList peerLoans> (groupAccountEntries → one card per asset group)
  └─ <PositionsCard accountIds>             → usePortfolio, the tab's accounts and their pockets
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Client-side PnL computation in `useMemo` | PnL = balance - invested; both already available from the hook | Backend PnL endpoint |
| One curve of the selection's amount, the gain as a named line | The page's figure and its curve say the same thing; a period change and a gain since the start are different numbers, so each is named | A PnL chart with one coloured line per account family, which needed a legend and repeated the gain |
| A category's figures as facts under its summary, a loan's state on its row | Each figure once: the total is the card's, what is specific to the category under it, what is specific to an account on its row | A card per category under the summary, which repeated the total and every row's amount |
| A tab's curve summed from the split history | One query for the page: a tab or a period only reads it differently, and each reading is already share-weighted and signed as in net worth | A summed query per tab (`split=false`), which refetched on every tab and counted a loan positive |

## Gotchas / Pitfalls

- **A new `PropertyKind` needs an entry in `PROPERTY_KIND_ICONS`.** The map is typed
  `Record<PropertyKind, Icon>` (Phosphor), so a missing key fails the build rather than silently
  dropping the glyph — but the enum lives in the backend, and adding a value there without
  adding it to `PropertyKind.parse` leaves `propertyKind` null and the row back on the group glyph.
- **A new asset group needs a place in `ASSET_GROUP_ORDER`.** A group missing from it is never
  listed, whatever its accounts.
- **Never derive an account type's label key from its name.** `accountTypeLabelKey()` in `lib/constants.ts` is the only mapping; a local `type.toLowerCase()` renders the raw key (`accountTypes.livret_a`) for any type whose key isn't simply its lowercased value. See [add-account-modal.md](./add-account-modal.md#account-type-labels).
- **This grouping is not the investment pyramid's.** `WealthTier.of()` answers a different question (the role an asset plays, not how a user browses it) and lives on the backend — see [wealth-pyramid.md](./wealth-pyramid.md). Do not collapse the two without deciding which answer to lose.
- **`HOLDING_ACCOUNT_TYPES` lives in `lib/constants.ts`**, not in this page. It used to be duplicated here, in `AccountDetailPage` and in `features/accounts/hooks.ts`, so a new position-bearing type meant three chances to forget one.
- **`currentBalanceEur` is the account's full value, not the viewer's share.** Co-owned accounts carry `sharePercent` alongside it (see [account-ownership-shares.md](account-ownership-shares.md)); anything summing balances on this page must apply it, because the server only weights its own aggregates. `memberBalance` and `netWorthContribution` in `account-list.ts` do; the page total and the collapsed recap go through them.
- **A curve whose last reading is not the figure** — the server appends a live point to the history,
  so the curve ends on the current amount. A tab that summed `currentBalanceEur` for the figure but
  raw readings for the curve would end apart from it on a co-owned account or a loan; both go
  through the net-worth contribution.
- **`totalInvested` relies on the last invested point** — if an account has no snapshots at all, its invested amount is 0 and PnL equals its full balance. This is correct for newly created accounts where balance = invested.
- **Cash accounts have `investedAmount = balance`** — set by `AccountService.calculateInvestedAmount()` which returns `currentBalance` for accounts without holdings. This means their PnL = 0.
- **Demo mock history** — `generateHistory()` in `frontend/src/demo/index.ts` creates 12 monthly points. The last point should match the account's `currentBalance` to stay consistent.

## Tests

- `frontend/src/pages/accounts/AccountGroupList.test.tsx` — group headings and totals, two columns
  for several groups and one for a single group, the type
  and bank left out where heading or name already say them, the share badge with the halved
  amount, a debt read positive with what was borrowed, the stale warning (a connected account
  past 48h, never a fresh or manual one; a valuation past 60 days, never a recent one), pockets in
  their own currency and out of the total, a loan's progress with its badge only when late or
  closed, and the arrange mode (no links, edge buttons disabled, move and collapse callbacks).
- `frontend/src/pages/accounts/account-list.test.ts` — group order, debts positive, the share
  counted, pockets out of totals, and `moveInGroup` swapping within a group and refusing at its edges.
- `frontend/src/components/shared/AccountCard.test.tsx` — the older card: kind glyph, kind and
  city line, valuation date, stale badge.
- `frontend/e2e/narrow-cards.spec.ts` — at 360px, account names wrap instead of being cut and the
  group headings stay whole.
- `frontend/src/hooks/use-table-sort.test.ts` — direction flips, a new column starting at its
  natural direction, nulls last both ways, collator ordering, stability, and that the caller's
  array is never mutated.
- `HoldingsTable.test.tsx` — opens on the largest position, a column flips, the position sorts
  by name while P&L sorts numerically, an unpriced line stays at the bottom either way, and
  `aria-sort` follows the active column; the name is a button and the row opens the position, an
  inert row and a text name when nothing opens; the columns at each width, the gain once under the value
  on a phone, a quantity in French, a coin in its unit. `use-width-tier.test.ts` checks the tiers'
  edges. `PositionsByProduct.test.tsx` adds the one-sort-three-
  sections case.
- `AccountsWorkbookServiceTest` — the opening date is written on the account sheet, and the line
  is absent rather than blank when none is stated.
- `frontend/src/components/accounts/LifeContractSection.test.tsx` — the eight-year date (and the
  29 February case), payments and net invested without a repeated gain row,
  the scheduled payment with its cadence, rows hidden when null, nothing without a contract.
  `AccountDetailPage.test.tsx` shows the section on an assurance-vie with contract figures and
  leaves it off otherwise.
- `frontend/src/pages/accounts/AccountsPage.test.tsx` — one main action with the rest behind
  "More actions", the property and SCPI actions under Real estate, a tab only for the types held and
  the hand-over to All, the unrealised gain (a property against its cost basis, a loss named as
  such, none for a basis-less property or a partial basis), the property position asked for under
  fetched for a member who holds a property only, what is owed and the net value once each, the curve under All, under a type
  (pockets left out, one history query) and under Debts (positive), the empty and loading states,
  the period switch, loans to relatives (summed as "Owed to you" with the interest, no overview
  table, the late badge on its row only, every loan closed offering to show them), arranging (a
  single Done, no tabs, no panel), the groups in order with no heading under a tab, and a page
  total weighted by the member's share.
- `frontend/src/pages/accounts/AccountsSummaryCard.test.tsx` — the change since the period's first
  reading and its name, a debt's change left uncoloured, no change and no curve with one reading,
  and the facts: labelled, a loss in its colour on the amount and its share, a debt uncoloured,
  the help button, the note, none when the selection has no figure of its own.
- `frontend/src/pages/accounts/PositionsCard.test.tsx` — only the given accounts' lines, largest
  first, no card without one; the figures named once in the header and per row for a screen
  reader; the search from nine lines, dropped on a shorter tab; a holding opening its sheet and a
  euro fund not; an old price flagged with its date and a live one silent; quantities in the
  interface language and a coin in its unit; the gain's colour by sign; the mark, the dark mark,
  the kind glyph in place of initials; the error state with retry. `AccountsPage.test.tsx` checks
  which accounts each tab hands it. `HoldingDetailSheet.test.tsx` checks the drawer and the
  bottom sheet, the focus going back to the row, the seven periods and their short marks, the
  markets closed over 24 hours, the price or the line beside what went in, the change over the
  chosen window only, the gain shown once, the kind, and "Advanced" with the classification
  opening over the panel. `e2e/accounts.spec.ts` opens that classification centred on screen.
- `frontend/src/pages/sync/SyncPage.test.tsx` — the groups in order with Finary among the imports,
  links rather than tabs, no panel loaded before one is chosen, an unknown connector falling back
  to the list, the search (aliases, descriptions, empty groups dropped, no result), a connector's
  page (title, Back to the list, the callbacks, `?tab=`), Back from the list, the desktop app's
  unavailable banks. `connector-catalog.test.ts` checks the groups; `AccountsPage.test.tsx` the
  "Connections" item under every tab.
- `frontend/e2e/sync.spec.ts`, `navigation.spec.ts`, `narrow-cards.spec.ts` — every connector
  listed, a page opened and left, the way in from Accounts, names whole at 360px.
- `frontend/src/pages/accounts/AccountDetailPage.test.tsx` — Edit beside the title and the pin,
  statements and delete in the menu, a co-owner left the pin only; an investment account's value
  from its whole history with its gain beside what went in; a current account's month in and out
  instead of a curve, none without a transaction, its ledger by month; a loan to a relative
  under what is still owed with its facts, closed from the menu, without a ledger, and no summary
  while its terms load or before they are entered; a loan under what is still owed from its schedule, without a
  ledger, waiting for its schedule, its balance alone without one; a property under its estimated value with its line's
  figures and no ledger, the real-estate summary asked for on its page only; the livret tabs from
  `?tab=`; the loan's split read on the page and changed from "Edit".
  `account-template.test.ts` checks each type's template, the curves left out and the month's
  sums; `account-facts.test.ts` each fact, a property's without its value, with its share when
  co-owned, without a gain when it has no purchase price; `AccountsSummaryCard.test.tsx` a card without a curve;
  `usePinToDashboardItem.test.tsx` the pin's label, call, error and wait.
- `frontend/src/pages/accounts/summary-facts.test.ts` — what is owed and its share of buildings and
  shares together, the net value, both left out without a loan, a property without a purchase
  price left out of the gain, the rent and the note; the gain signed once; the interest owed.
- `frontend/e2e/accounts.spec.ts`, `mobile-layout.spec.ts` — a type tab selected and back to All;
  the tabs on one swipeable row with an uncut focus ring.

## Links

- i18n keys: `accounts.lifeContract.*`, `accounts.total`, `accounts.stillOwed`, `accounts.owedToYou`, `accounts.allLoansClosed`, `property.summary.*`, `peerLoan.row.*`, `accounts.unrealisedGain`, `accounts.unrealisedLoss`, `accounts.unrealisedGainHelp*`, `accounts.positions.*`, `accounts.moreActions`, `accounts.filters.*`, `accounts.lastSync`,
  `accounts.lastValuation`, `property.kind.*`
- Related: [home-page.md](./home-page.md) — the same figure, period control and curve for net worth
- Related: [live-prices-holdings.md](./live-prices-holdings.md) — per-holding PnL calculation
- Related: [bank-logos.md](./bank-logos.md) — account card avatar (bank logo, falls back to `color`)
- Related: [real-estate-valuation.md](./real-estate-valuation.md) — where `propertyKind` and `lastValuedAt` come from
