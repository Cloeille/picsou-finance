# Feature: Price alias (a line follows another instrument's price)

> Last updated: 2026-12-20

## Context

Some lines a bank reports have no price of their own anywhere while they track a listed
instrument one to one: loyalty-bonus shares quoted under their own ISIN (registered shares with a
"prime de fidélité"), an unquoted fund share class next to a quoted one, a delisted share replaced
by its successor. No price source knows them, so the reconstructed securities history had no
price to replay them with: they were missing from every past day, then appeared at once on the
sync day.

## How it works

- **Data.** `price_alias (member_id, ticker, target)`, unique on `(member_id, ticker)`, both keys
  upper-cased; PostgreSQL `V167__price_alias.sql`, SQLite `V14__price_alias.sql`. Keyed like
  `holding_classification`: per member and per line key (ticker or ISIN), so it outlives resyncs
  (`account_holding` rows are replaced from each snapshot) and applies on every account.
  `ticker` is as wide as `account_holding.ticker` (100); a line cannot follow itself
  (`ck_price_alias_not_itself`).
- **One hop.** A line reads its target's own prices, never the price the target would follow in
  turn. Chains are refused when saving: a target that follows another price, or a line that is
  itself followed, is a 400. So two-line cycles cannot be stored either.
- **API.** `GET /api/accounts/{id}/holdings/{ticker}/price-alias` answers
  `{ticker, target?, editable}`: the owner's alias (the one that values the account) and whether
  the caller is the owner. A co-owner only reads the alias of a line the shared account holds
  (404 otherwise), so the owner's member-wide aliases cannot be probed through a shared account.
  `PUT` with `{target}` (owner only) sets it in one upsert; a blank or null target removes it
  (there is no DELETE route, as for the classification). A blank line ticker or one over 100
  characters, and following itself, are a 400; a malformed target (letters, digits, `.`, `-`,
  `=`, `^`, 30 characters at most) is a 422.
- **Prices of the target.** Saving an alias first fetches the target's daily prices from the
  line's first ledger row (a year at least), outside the transaction: by ISIN for an ISIN (Yahoo
  refuses ISINs; stored under the ISIN, #702), by ticker otherwise. The Fortuneo and IBKR
  backfills add the targets of the lines they import, from the line's first operation (its first
  trade for IBKR), the market backfill splits ISINs from tickers the same way, and the startup
  backfill includes every alias target.
- **History.** `reconstruct::securities` reads, for each line with an alias, the target's daily
  prices on the days the line has no price of its own (an own price always wins). A traded line
  is valued with the positions. A line the trades never move (loyalty-bonus shares attributed,
  shares transferred in), which #1032 counts at the bank's value, counts instead today's shares
  at the followed price each day, from the first day the data shows it held: its first own
  ledger row (the grant), else the day the holding was first stored (in the application time
  zone). Never from another instrument's first trade, which would backdate a 2025 grant to an
  account's 2021 days. A connector that rewrites its holdings at each sync moves that stored day
  to its last sync, so without a grant row the line is drawn late rather than early. A day
  without the followed price is not drawn, like a day a held position has no price. The replay
  starts at the account's first trade: on an account without any purchase or sale it does not
  run, and the line is not drawn in the past.
- **Rebuild.** The reconstruction only fills holes, so a new alias would never reach the days
  already drawn. Saving or removing an alias runs `reconstruct::rebuild_securities_history` on the
  member's synced PEA / securities accounts that hold or traded the line (a line sold or
  converted since included). It only rewrites the rows a reconstruction wrote: a DERIVED row
  stored after its own day. A bank sync and the daily job write the day they run, and their rows
  count the cash the securities replay cannot see, so they stay, like MANUAL rows. Over the
  replay's window (first trade to the day before the anchor), a reconstructed row on a replayed
  day takes the new figures, one on a day the replay no longer draws is removed (the next sync's
  reconstruction fills it again once it can), and an empty day is filled. Rows before the first
  trade are outside the window. A replay that cannot run (no trade it accepts, no price at all)
  changes nothing. One savepoint per account; a failure is logged and leaves that account
  unchanged, the alias stays saved.

- **Charts.** `GET /api/prices/{ticker}/history` and `/intraday` take optional `accountId` and
  `line`: the account the line is on and the line's ticker (the holding panel sends both; it asks
  for prices by ISIN when the line has one). The daily history then reads the target's prices on
  the days the line has none of its own, as the reconstruction does (an own price wins, one hop);
  the hourly series draws the target's only when the line has none at all: an ISIN, or a ticker no
  price was ever recorded for. A priced line whose market is closed stays empty ("markets
  closed"), and a line following an ISIN shows no day curve. Borrowed points carry `followed`, the
  target. The alias is the account owner's and is only read for a line the account holds. With
  `line`, that held line's own alias, if the line is listed under the key, as valuation and the
  reconstruction key it, so two tickers of one account sharing an ISIN each draw their own;
  without it, the lines held under the key (ticker or ISIN), their ticker's alias before one keyed
  on the ISIN string. Without `accountId`, nothing is borrowed: a caller that does not say which
  line it draws (an older panel still open during an upgrade) keeps the instrument's own prices.
  Keys are trimmed; a malformed `accountId` is a 400, an account the caller cannot read a 404. The
  panel writes "Price of <target>" under the curve when it draws a borrowed point, in the four
  locales. Demo mode follows its in-memory aliases the same way, with an account and a line (keyed
  by the line's ticker). Saving or removing an alias refreshes the panel's curve.
- **UI.** On the holding detail panel of a PEA or securities line, behind its folded "Advanced"
  section (few lines need it), a "Follows the price of" field (Astryx `TextInput`, ISIN or ticker,
  one-to-one hint), in the four locales; read-only for a co-owner (`editable: false`), locked while
  a save runs, with a retry when the alias cannot be loaded and a save error on the field itself
  (marked invalid and described by the message, which Astryx announces). Demo mode keeps aliases
  in memory.

## Out of scope

- **Live valuation**: unchanged; so is the unit price above the chart and the positions table,
  which come from the line's value (for a synced line, the bank's). A synced line keeps the bank's own value (#690); a line with no
  quote and no bank value is not yet priced through its alias (valuation reads quotes through
  `PriceRead` without the member's aliases; a follow-up).
- A ratio other than one to one, and detecting loyalty-bonus lines automatically.
- Removing an alias on an account where nothing else has a price leaves the days it drew: with no
  price at all, the replay cannot run, so it changes nothing.

## Known limits

- **Charts read access and the held line separately.** A co-owner's chart request checks the
  share, then whether the account holds the line, in two reads. A request that passes the share
  check just before the share is revoked, while the owner adds that line, could return the
  line's alias target once. The alias read route has the same order; a later request is refused.
- **The hourly fallback reads the daily store.** "No hourly series" is taken as "an ISIN, or a
  ticker never priced": an aliased ticker that has a live hourly quote but no recorded daily
  price would draw the target's day instead of its own. The price backfills record a daily
  price for every held ticker a provider quotes, so such a line is not expected in practice.

## Tests

- `tests/integration/accounts/holdings.rs`: storage (upper-cased, blank target clears), refusals
  (itself and a blank or over-long line ticker 400, malformed target 422, chains 400), a co-owner
  reads the owner's alias but cannot set it, and cannot read an alias of a line the shared
  account does not hold.
- `tests/integration/ledger/reconstruct.rs`: a line without a price of its own follows its alias,
  its own price still wins; an untraded line follows its alias instead of dropping out; setting an
  alias rebuilds the replayed days and keeps a MANUAL row; the bank's own daily rows are never
  overwritten, a reconstructed row on a day without a price goes, rows before the first trade
  stay; removing an alias removes the days it drew; a line sold since is rebuilt; a rebuild that
  draws nothing changes nothing; a trade without a quantity changes nothing.
- `tests/integration/accounts/price_alias_chart.rs`: a followed line charts the target's daily
  prices, its own price winning, and a request without `accountId` keeps the own prices; asked by
  ISIN, the alias of the line's ticker applies, and two tickers sharing an ISIN each draw their
  own by `line`, a line the account does not hold none; a co-owner charts the owner's alias only for a line the account holds,
  a stranger gets a 404, a malformed `accountId` a 400; the hourly series of a line without one
  is the target's.
- `frontend/src/features/accounts/api.test.ts` (the chart requests name the line),
  `frontend/src/components/shared/HoldingPriceAliasField.test.tsx`, `HoldingDetailSheet.test.tsx`
  (the panel sends its account, names the followed instrument under the curve in both modes,
  and says nothing when the curve is the line's own or there is no curve).
