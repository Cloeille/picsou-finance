# Feature: Fortuneo sync

## Status

Fortuneo is available as an opt-in connector for cash and securities accounts.
The integration imports accounts, positions and transactions through a dedicated
Playwright sidecar. Authentication requires the customer's normal credentials
and, when requested by Fortuneo, a one-time code.

The connector is intentionally fail-closed: an incomplete account list,
portfolio or transaction page does not replace previously imported data.

## Scope

Supported data:

- current accounts and savings accounts;
- PEA, PEA-PME and CTO securities accounts;
- life insurance and PER, with their funds when the contract page lists them (see [Life insurance and PER](#life-insurance-and-per));
- current balances and securities positions;
- cash-account transactions returned by Fortuneo;
- securities operations from the legacy history page;
- cash movements of securities accounts from the page next to it;
- reconstructed daily balance history from the imported ledger.

Out of scope:

- transfers or trading actions;
- storing plaintext credentials or one-time codes;
- claiming history older than the provider makes available;
- guessing balances, instruments or partial portfolios.

## Architecture

The integration follows Picsou's ports-and-adapters structure:

1. The React client starts or resumes the authentication flow through the
   backend.
2. `FortuneoController` delegates orchestration to `FortuneoSyncService`.
3. `FortuneoAdapter` calls the private `fortuneo-auth` sidecar.
4. The sidecar drives the provider UI and returns a typed, minimal payload.
5. The backend validates the complete payload before changing accounts,
   holdings, transactions or snapshots.

The architectural boundary, completeness rules and accepted trade-offs are
recorded in the [Fortuneo ADR](../decisions/2026-07-26-fortuneo-isolated-atomic-history-sync.md).

The sidecar is not exposed publicly by Docker Compose. Its inbound interface is
on a dedicated internal network shared only with the backend; a separate
sidecar-only egress network lets Chromium reach Fortuneo without making the
credential-bearing API reachable by the rest of the stack. `FortuneoAdapter`
builds its client through `SidecarWebClientFactory`, like every other sidecar
adapter; the factory lets a response buffer up to 16 MB, since an account with a
long history is past Spring's 256 KB default (#460). A custom remote sidecar URL must use HTTPS; plain HTTP is accepted
only for a single-label Compose service name or loopback development. Every
call carries the shared `APP_SIDECAR_API_KEY`, and the sidecar answers any other
call with a 401 challenge; see
[docker-deployment.md](./docker-deployment.md#sidecar-shared-secret--app_sidecar_api_key).

## Authentication and session security

`POST /api/fortuneo/auth/initiate` creates a short-lived pending flow. The sidecar
submits the provider login form and returns either:

- a pending context when a one-time code is required; or
- an authenticated session when the provider completes without MFA.

`POST /api/fortuneo/auth/complete` consumes the pending context and the one-time
code. Pending contexts are single-use, expire quickly and are removed on
failure. Credentials and one-time codes are never returned by the API, written
to logs or persisted.

If neither the authenticated page nor the one-time-code form appears before the
login deadline, the attempt is reported as an upstream availability failure.
A timeout is not treated as proof that the submitted credentials were invalid.

The login is detected when the SPA's `/oauth-pkce/token` request fires, but the
SPA writes the tokens the `api.fortuneo.fr` calls need to web storage only once
that request's response is back. The sidecar therefore waits for the response,
then for sessionStorage and localStorage to stop changing, before it saves the
session (both waits are bounded). A snapshot taken earlier lacked the tokens and
the first `/accounts` call got a 401 right after a successful login.
`wait_for_load_state("networkidle")` does not cover this: the SPA does not
navigate, so it returns at once. When `/accounts` reopens the session, the saved
sessionStorage is installed by an init script before any page script runs, so the
SPA boots signed in instead of finding no session.

The authenticated browser state is encrypted by the backend before it is
stored. Session status lookups are scoped to the current member. Startup
recovery enumerates members at the system boundary, then repairs interrupted
jobs through one explicitly member-scoped update per member before scheduled
work starts. Scheduled syncs then reuse only valid stored sessions. Provider
rejections are mapped to stable error codes so the frontend can distinguish
reconnect, retry and investor-profile actions.

The backend rate-limits initiate and complete endpoints separately from normal
API traffic. Its standard CSRF, authorization and ownership checks still apply.

## Account discovery and mapping

The provider's equipment response is merged before mapping accounts. Pagination
or multipart gaps invalidate the whole response.

| Provider product | Picsou type |
|---|---|
| Current account | `CHECKING` |
| Savings account | `SAVINGS` |
| PEA | `PEA` |
| PEA-PME | `PEA` |
| CTO | `COMPTE_TITRES` |
| Life insurance | `ASSURANCE_VIE` |
| PER | `PER` |

PEA-PME intentionally shares Picsou's `PEA` type because the domain has no
separate type. Its provider subtype remains available to select the correct
legacy route.

A linked Equipment cash pocket is folded into its parent CTO only when the
relationship is unambiguous. It is an optional cross-check, not the source of
the final balance: unmatched or ambiguous pockets are discarded, and each
securities account later receives its cash from its own legacy portfolio page.

Every provider account uses a stable external identifier. The backend upserts
within the current member and provider scope and never matches accounts by
display label alone.

## Life insurance and PER

Fortuneo reports both products through the Equipment query, with a balance and
no cash leg. They are therefore stored with that balance, no cash balance
(`NULL`) and the same colour as other balance-only products.

**Life insurance funds.** The sidecar opens each contract's valuation page on
`mabanque.fortuneo.fr` (`/mon-espace/patrimoine/assurance-vie/<webId>/valorisation`,
keyed by the `webId` already returned by `Equipment`) and reads its valuation table
by header name. A row with a share count and a net asset value is a fund in units
(ISIN, quantity, price, value, gain). A row without them is a euro fund: a plain
amount, modelled as a quantity equal to its amount at a price of 1, with no gain
unless the page gives one. "Prix de revient" is read as a total when it equals the
amount minus the gain and as a per-unit price when units times it does; otherwise
it is ignored rather than guessed.

The sidecar sends the funds only when their sum matches the contract balance
(5 cents). Any failure, bounce to the login page or mismatch sends `positions: null`
so previously imported holdings and their cost basis stay intact (or the account
stays balance-only on first import). The backend re-checks the same 5-cent sum and
rejects the snapshot with `PORTFOLIO_INCOMPLETE` when it fails. With funds, the
invested amount is their cost basis; without them it is derived from the ledger
(and any preserved holdings), as other balance-only connectors do.

**PER.** No page is known for its funds or history: it stays a balance.

**History.** Operations of both products are not imported: no source is
established for them.

## Portfolio collection

Securities positions come from the provider's legacy portfolio view after the
sidecar establishes the corresponding legacy session. The legacy site keys each
account by its own `ca` id, read from the legacy home page's account links
(`mes-comptes/<segment>/situation/?ca=…`, or `situation/portefeuille-temps-reel.jsp?ca=…`,
the only form the PEA link still takes). The id is 31 or 32 lowercase hex
digits: a PEA id can be 31. The parser reads:

- the provider instrument label and identifier;
- quantity, current price and average purchase price;
- the broker valuation;
- the page's securities, cash and total summaries.

French numbers may contain normal spaces, non-breaking spaces or thin spaces.
The parser normalizes all of them before decimal conversion. Missing required
columns, unreadable decimals or a declared total inconsistent with parsed rows
invalidate the snapshot.

The legacy page is authoritative for a securities account's positions, cash and
total. The sidecar verifies that the position rows match the securities summary
and that securities plus cash match the total before returning this single
snapshot. The separately fetched Equipment total is diagnostic only, because a
normal market move between the two requests must not reject valid data. Public
market data may not cover unlisted or provider-specific instruments. A fully
quoted account follows its quotes. When some lines have no quote, Picsou starts
from the broker total and moves it by how far each quoted line has gone from the
EUR value Fortuneo reported for it: the account follows the market between syncs,
and with no quote at all it is the broker total to the cent. A manual account
keeps the broker total.

Cash is accepted only when it can be derived from or checked against the same
complete portfolio snapshot. Picsou does not default a securities account's
full balance to cash.

## Cash transactions

Cash accounts use the provider transaction endpoint. The product-specific
`CAV` filter is sent only for `CHECKING` and `SAVINGS` accounts; pending entries
are excluded because the current booked balance does not include them and they
would shift every reconstructed historical balance. Securities accounts use
their separate legacy ledger.

The provider response can extend beyond Picsou's former rolling window. Picsou
therefore reconciles every returned entry. Stable provider IDs are stored as
external IDs and make repeated imports idempotent.

When stable IDs are present, reconciliation removes only provider-owned rows in
the response's observed date span before inserting the new response. Manual
rows and other providers' rows are preserved. If a future response omits IDs,
the compatibility path remains bounded to the same recent window for both
deletion and insertion. There, and when an entry comes back with an ID it lacked,
the stored row is found again by date, amount and label and updated in place, so
its category and its recurring series stay (`transactions::StoredByContent`).

An empty response does not clear existing history because the endpoint exposes
no trustworthy completeness marker. Invalid dates or amounts reject the full
account payload.

## Securities ledger

PEA and CTO operations come from the legacy history page. The sidecar submits
the page's own search form, requests the earliest supported start date and
paginates until the declared total is collected. A missing total or partial
page rejects the ledger. The declared count, rather than a fixed 4,000-row
client limit, controls pagination; implausible totals and pages that stop making
progress fail explicitly without returning a partial or deceptively empty list.

Operation labels map to Picsou transaction types as follows:

| Provider operation | Picsou type |
|---|---|
| Cash purchase | `BUY` |
| Cash sale | `SELL` |
| Coupon or dividend payment | `DIVIDEND` |
| Financial-transaction tax | `FEE` |
| Dividend entitlement | ignored; the cash leg is imported |

Cancellation rows retain the type of the operation they reverse and carry the
provider's signed amount. Any other label is imported without a type; the
connector does not invent accounting meaning.

Operations that only move money or shares inside a PEA or CTO are stored
**budget-neutral** (see [Budget](./budget.md)): they stay in the account's ledger
but leave the budget and its list to categorise. The type decides
(`writer::is_internal`):

| Row of a PEA or CTO | In the budget |
|---|---|
| `BUY`, `SELL`, `FEE` (financial-transaction tax) | no |
| Untyped, and it names an instrument, moves a quantity or has a zero amount (corporate action, exchange, compensation) | no |
| `DIVIDEND`, `INTEREST` | yes, as income. A dividend's cancellation counts too, so the total nets to zero, but it is not filed under capital income automatically |
| `DEPOSIT`, `WITHDRAWAL`, untyped cash naming no instrument (a custody fee under a label the sidecar does not know would be one) | yes: it may be a cash transfer, and transfer pairing, which skips neutral rows, must be able to match it with the current account |

Dividends must not be neutral: the dividend views read the type and would keep them,
but the dividend classifier, which files them under capital income, skips neutral
rows. This rule never marks a row of a current or savings account; the PayPal copies
of a current account (see [Budget](./budget.md)) keep their own flag.

Rows imported before this rule are corrected by the next sync that returns them with
stable ids; no migration is needed. That correction never takes a row filed by hand out of the
budget and never clears a flag the rule itself did not set; filing an operation already left out does not
bring it back. Manual rows are never read. A row
found again by its content (the id-less 90-day fallback, or an id it lacked) follows the same rule as
one found by its id. An operation the provider renamed, moved to another day or corrected under a new id
is a new row: it gets the rule afresh and is categorised again.

The page's instrument referential maps normalized labels to ISINs. Matching is
exact after accent, case and whitespace normalization. Unknown labels remain
unattached instead of being fuzzily assigned to the wrong holding. Known ISINs
use the shared OpenFIGI conversion path, with the ISIN itself as a stable
fallback when no quoted ticker is available.

Duplicate HTML rows can occur across pagination boundaries. The sidecar removes
only exact duplicates of one rendered row; distinct economic operations on the
same date remain distinct. The backend additionally enforces provider external
IDs for idempotent reconciliation.

## Balance-history reconstruction

After the import commits, `Fortuneo::Strategy::after_commit` calls
`ledger::reconstruct::reconstruct_accounts` on the Fortuneo accounts whose
ledger was reconciled in full (skipping accounts that fell back to the id-less
90-day rolling window and never touching accounts synced by other connectors).
The sweep runs in its own transaction serialized with Fortuneo's commit through
the member row lock (`family_member FOR UPDATE`), so a reconstruction failure
never rolls back the import.

Other sources are swept only when their feed is proven complete over its window
(the affirmative allow-list `COMPLETE_LEDGER_PREFIXES` / `COMPLETE_LEDGER_PROVIDERS`
in `ledger/providers.rs`, each entry with the doc line that proves it): the
member-wide sweep after a sync cycle covers Enable Banking accounts (requisition id)
and the allow-listed providers, and a sidecar bank's own job sweeps its accounts
post-commit only when its prefix is allow-listed. The opening-balance and
per-stored-day reconciles skip accounts whose ledger contradicts a stored
snapshot, but an anchor-only history (no older snapshot to compare against)
cannot prove completeness, which is exactly why unproven feeds stay out.

For cash accounts, each transaction amount is reversed from the anchor -- the
latest stored snapshot on or before today, using its balance and its date (the
provider's current balance only when that snapshot holds it; ledger movements
newer than the anchor belong to later snapshots and do not change the earlier
reconstructed balances) -- to recover earlier closing balances. Days without activity carry the prior
closing balance. Existing snapshots for the ledger range are loaded once before
the replay, so long histories do not issue one repository query per movement.

Only the synced ledger is walked: manual rows on a synced account are annotations
and never move the balance. Account types whose balance is not a ledger sum, and
liabilities (whose rows include pending card lines that are not settled
movements), are skipped -- with one exception: PEA and CTO accounts are
non-ledger accounts too, but they are handled by the securities replay described
below. A foreign-currency account is walked in its native
currency (converting any row booked in another currency through EUR at the same
rate) and each derived day is converted to EUR once, so the anchor and the
derived days share the same rate basis. Before any row is written, the walk is
reconciled against the snapshots already stored (0.01 EUR tolerance, allowing a
past day's snapshot to reflect an intraday balance before that day's movements
settled): the account is skipped when the walk disagrees with an existing
snapshot. This check detects only inconsistencies exposed by existing snapshots
-- with only the anchor stored it cannot establish ledger completeness -- and
existing rows are never overwritten, so a wrong derived day would persist.

For securities accounts, quantities are replayed forward from the first trade in
the ledger and valued day by day against `price_snapshot`. A day where any held
instrument has no price is skipped rather than valued at a stale one, so a gap
in the curve means "not established", never "worth nothing".

A conversion the provider reports as untyped, zero-amount movements (the old
shares out under one ticker, a new line in under another, the same day: e.g.
shares turned into a loyalty-bonus line under its own ISIN) is replayed as a sale
of the old line on that day and, when the new line is priced over the days the
replay actually values it (up to the day before its position closes, else the
day before the anchor, with no gap longer than a week), a purchase of it with no
execution price. A line closed by the end of its conversion day or converted on
the anchor day is never valued by the replay and keeps its synthetic purchase
without needing a price, so a same-day sale stays balanced. Its basis is then
unknown, so on valued days the priced positions' basis falls back to their value
(no gain claimed for those lines). Only movements whose stored provider operation
label (`transaction.type`, populated by Fortuneo's `Opération` column) names an
exchange or conversion (`Echange`, `OST de mutation - Echange automatique`,
`OST d'échange`, `Fusion`) are eligible; cancellations
(`ANNUL. ...`), a change of form (`Conversion forme de titre`), transfers, bonus-share attributions, splits and unlabelled rows
are ignored, and an exchange group is not replayed at all when a later or same-day
`ANNUL. <exchange label>` row names one of its tickers. Eligible movements are grouped by `(date, normalized_label)` so
unrelated operations on the same day cannot mix, and within each group only the
unambiguous shape is read: exactly one movement whose quantity (signed negative
exits take precedence when present, else positive unsigned quantities) is the
whole position the trades hold in that ticker that day, and at least one
movement with a positive quantity under another ticker. An "out" that does not
match the position (a restructuring the ledger only partly shows) is left as it
was. A group of exactly two movements under the same ticker, one of them the
whole position held that day and the other another count, is a split or a
reverse split: the line takes its new count on that day and keeps what was paid
for it. Left unread, the old shares would stay in the replay and the holdings
anchor below would take them off every day of the line's history, the holdings
sold long before included. The same count twice (a share-form conversion, or a
movement the statement writes twice) changes nothing. Conversion detection does not consult today's live holdings, because later
splits, transfers or anchors older than the last sync can legitimately diverge
from a past conversion's quantities. A provider exchange label outside the
recognised prefixes is left un-replayed (falling back to the holdings anchor),
and an unsigned group where two held tickers both match their whole position is
skipped as ambiguous. A new line priced only partly is not bought: held without
a price, it would blank every day it lacks one for the whole account. The
candidate tickers join the replay's single price load, which stops the day
before the anchor.

The replay is anchored to the holdings the account reports today. A reverse
split, a conversion or a delisting reaches the ledger as movements that are
neither BUY nor SELL (the old shares out, new ones in), so a forward replay never
sees the old shares leave and would value them at the new line's price for every
later day. For each traded ticker, the shares the replay still counts beyond
today's holding are taken off every day, and the day's cost basis follows at the
position's average. The date of such a movement is unknown, so the history before
it understates rather than invents value. Shares held beyond the replay (a
transfer in) are left alone, and an account that reports no holdings is replayed
as before, unless its cash is known: none then means none.

The prices the replay values a past day with are the stored ones, and the source
restates them for every later split, reverse split and rights issue, without
listing all of them, while the ledger keeps the shares and the prices as they
were traded. The price paid is the proof of the basis: for a holding that is
closed (the replayed shares back to zero, by a sale or a conversion, or a split
replayed under the same ticker), each purchase or sale in
euros with a stored price of its day gives a ratio, stored over paid
(`ledger/price_basis.rs`). An order whose row carries its cash amount counts
only when that amount is its shares at its unit price, within a quarter: a row
may give the unit price in the currency of the listing, or in pence, without
saying so, and its ratio would be an exchange rate. A line bought at 2.00
on a day the source now shows at 50.00, because of a rights issue it never
listed, gives 25; when the orders of the holding agree, its days are valued at
the stored price divided by their median ratio (the mean of the two middle ones
for an even count), so 100 shares are worth 200 that day, not 5,000. An order is
compared with the middle ratios themselves, so two orders are compared with
each other. The stored prices are not modified, and the invested amount,
which never came from them, does not change.

| Orders with a stored price of their day | Median ratio | Outcome |
|---|---|---|
| none | — | stored prices |
| one | within 2/3 and 3/2 | stored prices |
| one | beyond | stored prices divided by the ratio |
| several | within 0.8 and 1.25, each order within 1.8 times | stored prices |
| several | within 0.8 and 1.25, one order further | days left out |
| several | outside, each order within 3/2 of it | stored prices divided by the median |
| several | outside, one order further | days left out |

With an even count whose two middle ratios are not both within 0.8 and 1.25, 3/2
is the limit whatever their mean; when no order is further and the mean is within
0.8 and 1.25, the stored prices stay. An order "further" counts when it is the
first or the last of the holding: a basis that changed while the line was held
leaves the orders of before on one side. Between two orders that agree, it is one
price that is off, and it is ignored. A day left out is a day the replay does not draw: its orders contradict
each other, most likely a split in the middle of the holding. A figure an earlier
reconstruction drew on such a day stays, even through a rebuild, and the day is not
listed among those a line without a price keeps undrawn
([price alias](./price-alias.md)). The days drawn before this rule are corrected once
([below](#days-drawn-before-1651)). The cash of the account does not depend on
the basis: it is added once, to the corrected value, and a day left out follows
the rules of a day without a price (below). A line whose orders contradict the
instrument it follows, without any price of its own, is itself a line without a
price. Two cases keep
their stored prices: the holding still open (what is held is valued on today's
basis, and a fraction of a share left is held), and an order in another
currency (its ratio would mix in the exchange rate). The days before a split
replayed under the line's own ticker are a closed holding like another, the
orders of the day of the split included; without any order to go by (shares
that came in by a conversion), they take the ratio of the split itself, the
shares before over the shares after, times the ratio of the holding the split
begins (another split without an order, a later rights issue), and are left out
with it when its orders contradict each other. Apart from that, each
holding is judged on its own orders: the ratio of another holding of the same
line is not used, even when it has more orders to go by. A
holding valued on another basis, or left out, is logged in one line with its
ticker, dates and ratio, at info level by a rebuild and at debug level by the
replay after a sync.

What the replay cannot price joins the history at today's figure, so the history
meets today's live point instead of stepping up to it on the sync day. A line
held today that has never been priced, at any date and under its ticker or its
ISIN (an unlisted share, a loyalty-bonus line quoted under its own ISIN), counts
at the value the provider reports (else quantity x current price when quoted
explicitly in euros); holdings of one ticker add up. Its basis follows the live
valuation (`valuation::cost_basis_of`): the provider's value minus its reported
P&L, else the average buy-in, else its value. A line the trades move counts at
today's unit value times the shares replayed as held each day minus any
unrecorded exits (nothing before its first trade); a line no trade moves (shares
transferred in) counts whole from the first ledger row naming it. When the
replay finds no price data at all over the replay window (an empty
`price_snapshot` or a failed backfill), it draws nothing for that range, so the
next sync can fill the days instead of freezing flat ones. The fixed lines
describe today's holdings, so an anchor older than the account's last sync
(compared in the application timezone) carries none back. Days drawn by an
earlier version keep their figures.

Prices for every traded or held ticker and existing account snapshots are loaded in
two range queries before the daily replay. The day loop performs no repository
lookup, keeping long-lived accounts from generating a query per ticker and day.

The cost basis is replayed alongside the quantities and written to the
snapshot's `invested_amount`: a purchase adds `quantity x execution price` plus
its fees, a sale removes cost at the position's average, and the day's basis is
the sum over the very same lines the day's value came from. This is what the
P&L curve subtracts (`HistoryService.buildHistory`), so the alternative --
storing the day's own value there to satisfy the NOT NULL column -- reports
every reconstructed day as a gain of exactly zero and leaves the account's whole
gain to appear as one vertical step on today's live point. A purchase the
provider reported without an execution price makes that day's basis unknowable;
the day is still drawn, at a basis equal to its value, claiming no gain rather
than a wrong one.

Because the reconstruction reads `price_snapshot`, the sync fills it first, for
every instrument in the portfolio *and* every instrument the ledger traded (a
line bought and sold last spring is held on the days in between, and its missing
price would drop them). Before that, the only thing that ever wrote that table
was `PriceBackfillRunner`, an `ApplicationRunner` covering the tickers held at
startup -- which by construction knows nothing about an account connected
afterwards, so a newly connected PEA reconstructed nothing at all until the app
was restarted and the account synced a second time. The backfill runs outside
the commit transaction and a failure only shortens the curve: it never fails the
import.

Like the IBKR sync, each instrument's prices are asked from its first operation,
not from a trailing year. The operations read are the ones the response carries
(the whole history the provider shows) and the ones already stored for the account
(cash accounts are skipped: they hold no instrument). An empty answer leaves the
stored ledger in place and is not reconstructed after the commit (`after_commit`
only rebuilds accounts whose answer carried operations, all with stable ids), but
its prices are still fetched, so the next sync that returns operations draws those
days. Each account dates its positions from its own operations. A position without
a matching trade uses the first trade in the account or, if there are none, a year
of history. Instruments with the same first day share one backfill call. The price
service checks coverage and fetches missing data separately for each instrument.
For ranges longer than two weeks, coverage gaps of at most a week are acceptable.
A range of two weeks or less always triggers a fetch, since a recent quote alone
cannot tell us the prices on the days before it. For periods longer than a year,
Picsou uses a date range to get past Yahoo's five-year limit on named ranges.
Requests to Yahoo and justETF that need a start date use the first of the month
to avoid disclosing the exact trade day. Picsou drops earlier quotes locally and
keeps prices already stored (insert-if-absent). The
reconstruction that follows only fills empty days: MANUAL rows, the rows earlier
syncs wrote and the days an earlier reconstruction drew keep their figures. So a
history cut a year before the first sync fills its older days at the next sync.

A delisted line (a share cancelled in a restructuring, for example) is often missing
from the public sources before some date, or entirely. The request still starts at
its first operation, but each source returns only what it has, so every day the line
is held without a price stays undrawn for the whole account. A gap in the curve
there means "not established", never "worth nothing". The exception is a line held
today that no source has ever priced: when the provider reports its value, it is a
fixed line (see above) and its days are drawn at that value. A delisted line never reads as
covered, so the sync asks for its whole range again each time, as the IBKR sync
does; that is the only cost. The same holds for any series that starts after the
line's first operation or has a hole wider than a week (a long trading suspension). Once the
line has been sold, the following days are drawn as usual.

### Days drawn before #1651

Versions up to 1.3.17 valued a closed holding at the stored prices, and did not read a
split reported under the line's own ticker: its old shares stayed counted, then were taken
off every past day with what they were paid. The replay after a sync only fills holes, so
those days would stay wrong. `reconstruct::correct_drawn_history`
(`ledger/reconstruct/drawn.rs`) corrects them once, in the background maintenance that
follows a start, on every synced PEA and securities account, whatever its bank (not a
pushed one, `ext_`, whose past is what its source states).

Each account is replayed twice from the same trades, prices and cash: by the rules of then
(`Purpose::AsBefore1651`) and by those of now. On a day they value otherwise, a stored
row that is the figure of then moves by the difference, value and basis; the rest of the
row (the cash, the other lines) stays as it was drawn.

| Stored row | Outcome |
|---|---|
| Worth what the rules of then give, within a cent | moved by the difference |
| Same, beside a line without any price (it counts at the bank's figure of the day the row was drawn, or not at all before it did) | moved, when that line's value today and half the difference both exceed the gap |
| Any other figure: the point a sync wrote on its day, `MANUAL`, another import's total, a day already corrected | left alone |
| Day left out now, its orders contradicting each other | left alone |

- Nothing is removed and no hole is filled: the next sync does that.
- `app_setting` `history.closed_holdings_corrected` is set once every account was read. When
  one fails (no FX rate for one of its orders), the others are corrected and the next start
  runs again: a corrected day is no longer the figure of then, so it does not move twice.
- One line per account corrected is logged at info level, with the days and no amount. The
  figures of before are not kept: back up the database before upgrading, as for any upgrade.
- Limits: a row matches neither figure, and stays as it is, when a trade of that period was
  stored after it was drawn, when shares left without a trade since, or when the ISIN rewrite
  ([ISIN pricing](./isin-pricing.md#rewriting-wrong-history-705)) moved it. Setting or
  removing the instrument a line of the account follows still rebuilds the whole history.

### Cash of the past days

A sale moves money from the shares to the cash of the same account, so the
securities alone would make the curve fall. The securities history never reports
the transfers funding the account, but the page next to it does:
`historique-especes.jsp` lists every movement of the cash (trades, dividends,
taxes, `versement`, `retrait`). The sidecar reads it from the same start date as
the securities history and returns it as `cashMovements`.

- **One figure per day.** The connector walks back from the cash of the portfolio
  page: the cash at the end of a day is today's minus every later movement
  (`cash::by_day`). The figures are stored in `account_cash_history`, and the
  replay adds the last known one to the day's value and to its basis, so it is
  never a gain. IBKR keeps its own table.
- **Value date.** A movement counts on its value date, not on its operation date
  (usually a day later): it is the date the securities history gives the same
  trade, so the cash leaves on the day the shares arrive.
- **Never invented.** The cash is known from the eve of the oldest operation date
  read; an earlier day counts the securities only. The curve steps by the cash held
  where the known days begin, on value and basis alike. The page
  gives the last two years, whatever start date is asked (the securities history has
  no such limit): when that window slides, the
  older days and transfers already stored are kept. The oldest operation date bounds what it covers, since a movement it leaves
  out is operated before it and valued no later (were a value date to come after its
  operation date, the first known day moves by as much).
- **Idle cash.** A page without any movement over its window says nothing about when
  that cash came in: the days before stay the securities only.
- **All sold.** A day when nothing is held is worth its cash. It stays undrawn when the
  account may have held shares the replay cannot see: its ledger has a movement of
  shares that is no trade, a trade without a known instrument, or more shares sold than
  bought.
- **All or nothing.** `cashMovements` is `null`, "not read", when the page is
  missing, unreadable, slow or shorter than it declares, or when the cash it announces
  is not the portfolio page's (it can lag behind a trade of the day). The import
  goes on without it: stored cash and transfers stay. An account whose cash is
  known then keeps its missing days for the next sync, since a drawn day is not
  drawn again. An account without any securities operation has no history to draw,
  and its cash page may come without a declared total: that is logged as
  information, not as a warning. The pages the import needs report an expired session. The cash
  pages are read last, within what is left of the sync's time.
- **Days already drawn.** When a day's cash becomes known (the first read, a longer
  history), the day moves by it, value and basis alike: its securities are right as they
  were drawn, and no price is needed. When a known cash changes, an operation was posted
  late, moved or withdrawn, and shares may have moved with it: the day is drawn again from
  the ledger and today's holdings, as is a day drawn before one of its trades was stored
  (a trade Fortuneo renamed counts as one, since its row is stored anew). So is a day
  whose cash becomes known when neither it nor any day written at the same moment, whose cash
  was not known yet either, shows a gain or a loss: they may be the totals of a Finary import, which writes them all at once, cash
  included, and adding the cash would count it twice. Such a day keeps
  its figure when it cannot be drawn, or when shares it held have left since without a
  trade (a reverse split the replay does not read) and the replay, which only knows today's count, values it
  otherwise, the basis of the prices apart. No day is ever removed.
- **Kept days wait.** The cash stored for a day is the one its figure counts: a day kept
  is stored with the cash known before, so each sync finds the difference again and
  retries it until its price is back (a day left out for contradicting orders waits the same way). Days of ours written
  together without any gain nor loss (no cost known, for instance) look like Finary totals:
  they take today's replay too, and wait without a price or after such a reverse split, instead of
  moving by their cash at once. So does a day worth exactly its cost that the former Java
  backend drew, since it dated each row apart. Three cases are left out. A day whose cash is zero
  before and after, with a late trade or a Finary total and no price, shows no difference and
  is not retried. After such a reverse split a day keeps its figure as long as the replay does not
  agree with it. A price alias changed meanwhile draws the day with the cash known before;
  the next sync completes it.

What one sync does to each past day (`ledger::reconstruct::sweep`):

| Past day | Its cash becomes known | Its known cash changes | Its cash does not change | Page not read |
|---|---|---|---|---|
| Drawn by a reconstruction | moved by the cash | drawn again, or keeps its figure, with a warning | left alone | left alone |
| Same, a trade up to that day stored since | drawn again even when that cash is zero, or keeps its figure, with a warning | same | left alone | left alone |
| No row yet | drawn when every held line has a price | same | same | waits when the cash is known, else drawn without cash |
| Nothing held, proven by the ledger | worth its cash | same | same | as "no row yet" |
| Nothing held, not proven | no row; one already drawn follows the lines above | same | same | same |
| Before the first trade | left alone | left alone | left alone | left alone |
| Point a sync wrote on its day, `MANUAL` row | left alone | left alone | left alone | left alone |
| Past total stored by another import (Finary), or days written together, their cash not known yet, without any gain nor loss | drawn again, or keeps its figure, with a warning | same | left alone | left alone |

Only the transfers (`versement`, `retrait`, the whole label) become transactions,
`DEPOSIT` or `WITHDRAWAL` by their sign; most other movements are already in the
securities ledger. One that is not (such as an outflow that comes before the deposit of
unlisted shares, which the securities history shows without an amount) counts in the
cash but gets no transaction. The transfers have their own id prefix (`ft_c_`) and are
reconciled apart from that ledger: one the page no longer reports is deleted only when
the page covers more than a week before it. They stay in the budget and are filed under
the member's `investissement` transfer category when inserted, as
[CORUM Life](./corum-life.md#operations) payments are: the current account that funds
the PEA is often unknown to Picsou, and an uncategorised deposit would read as income.

The normal snapshot scheduler may later replace the current day, but older
reconstructed days remain available.

## Asynchronous sync and atomic persistence

The manual sync endpoint starts work asynchronously and returns a status that
the frontend polls. A fenced running state prevents stale workers from
overwriting a newer attempt. Rejected executor submissions and startup recovery
transition sessions out of `SYNCING` instead of leaving them stuck.

One validated sidecar response is persisted in a single backend transaction.
Account discovery completes before deletions or replacements begin. If any
account, holding or ledger fails validation, the transaction rolls back and the
previous imported state remains intact.

Removing a Fortuneo account also removes its provider connection when no other
Fortuneo account depends on it. The sidecar session, provider-owned holdings and
scheduled work cannot recreate a deliberately deleted account.

## Deployment

`docker/docker-compose.yml` includes the `fortuneo-auth` service and its isolated
inbound and egress networks. Relevant settings are documented in `.env.example`
and use non-secret defaults where possible. Secrets remain runtime environment
values and must not be committed. Compose forwards
`APP_SIDECAR_API_KEY` to the sidecar, which refuses to start without it.

The standard health check verifies the sidecar process. CI builds the sidecar
image, runs its unit tests and validates both Compose configurations.

## Verification and privacy

Automated coverage includes:

- sidecar parsing, pagination, navigation fallback and lifecycle tests;
- backend adapter, controller, encryption, recovery and synchronization tests;
- PostgreSQL reconciliation tests for provider-owned transaction replacement;
- frontend API, state, error and rendering tests;
- Playwright smoke coverage for setup, sync and account deletion;
- frontend type checking, linting and production builds;
- Docker Compose configuration and sidecar health checks.

Repository fixtures retain only the provider's response structure, operation
vocabulary and number/date formats. Names, identifiers, dates, quantities and
amounts are synthetic. Screenshots, HAR files, page dumps, account composition,
balances and account-level measurements must never be committed.

Optional diagnostic artifacts can contain private information. They are
disabled by default, written only inside the sidecar container and require an
explicit `FORTUNEO_DEBUG_ARTIFACTS=true` setting for an isolated local run.
They must be deleted after diagnosis and must not be attached to public issues.

## Key files

- `services/fortuneo-auth/main.py` — sidecar API, browser lifecycle and fetches.
- `services/fortuneo-auth/fortuneo_parser.py` — response and legacy-page parsers.
- `backend-rs/src/connectors/fortuneo/sync.rs` — sidecar
  adapter and its typed transport records.
- `backend-rs/src/connectors/fortuneo/sync.rs` — sync
  orchestration and persistence.
- `backend-rs/src/ledger/reconstruct.rs` — shared
  historical balance reconstruction.
- `backend-rs/src/ledger/price_basis.rs` — the basis of the
  stored prices of a closed holding, from the prices it was traded at.
- `backend-rs/src/ledger/reconstruct/drawn.rs` — the one-time
  correction of the days drawn before that basis was read.
- `frontend/src/components/sync/FortuneoPanel.tsx` — configures the shared
  `SidecarSessionPanel` with Fortuneo’s six-digit code and investor-profile guidance.
- `frontend/src/pages/sync/FortuneoTab.tsx` — dedicated sync page.

## Related documentation

- [Architecture](../ARCHITECTURE.md)
- [Docker deployment](docker-deployment.md)
- [API documentation](../../backend-rs/docs/API.md)
