# Feature: Price alias (a line follows another instrument's price)

> Last updated: 2026-12-02 (issue #1034)

## Context

Some lines a bank reports have no price of their own anywhere while they track a listed
instrument one to one: loyalty-bonus shares quoted under their own ISIN (registered shares with a
"prime de fidélité"), an unquoted fund share class next to a quoted one, a delisted share replaced
by its successor. No price source knows them, so the reconstructed securities history had no
price to replay them with: they were missing from every past day, then appeared at once on the
sync day.

## How it works

- **Data.** `price_alias (member_id, ticker, target)`, unique on `(member_id, ticker)`, both keys
  upper-cased; PostgreSQL `V164__price_alias.sql`, SQLite `V11__price_alias.sql`. Keyed like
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
- **Prices of the target.** Saving an alias first fetches a year of the target's daily prices,
  outside the transaction: by ISIN for an ISIN (Yahoo refuses ISINs; stored under the ISIN, #702),
  by ticker otherwise. The Fortuneo backfill and the startup price backfill split their keys the
  same way, and the startup backfill includes every alias target.
- **History.** `reconstruct::securities` reads, for each line with an alias, the target's daily
  prices on the days the line has no price of its own (an own price always wins).
- **Rebuild.** The reconstruction only fills holes, so a new alias would never reach the days
  already drawn. Saving or removing an alias runs `reconstruct::rebuild_securities_history` on the
  member's synced PEA / securities accounts holding the line: the replay runs as if no DERIVED row
  existed (MANUAL rows are still kept), then each replayed day updates its DERIVED row or is
  inserted. Nothing is deleted: DERIVED rows on days the replay does not draw (weekends,
  holidays, days before the first trade, days without a price) stay as they were. One savepoint
  per account; a failure is logged and leaves that account unchanged, the alias stays saved.

- **UI.** On the holding detail sheet of a PEA or securities line, a "Follows the price of" field
  (ISIN or ticker, one-to-one hint), in the four locales; read-only for a co-owner
  (`editable: false`), locked while a save runs, with a retry when the alias cannot be loaded and
  save errors shown as an alert. Demo mode keeps aliases in memory.

## Out of scope

- **Live valuation**: unchanged. A synced line keeps the bank's own value (#690); a line with no
  quote and no bank value is not yet priced through its alias (valuation reads quotes through
  `PriceRead` without the member's aliases; a follow-up).
- A ratio other than one to one, and detecting loyalty-bonus lines automatically.

## Tests

- `tests/integration/accounts/holdings.rs`: storage (upper-cased, blank target clears), refusals
  (itself and a blank or over-long line ticker 400, malformed target 422, chains 400), a co-owner
  reads the owner's alias but cannot set it, and cannot read an alias of a line the shared
  account does not hold.
- `tests/integration/ledger/reconstruct.rs`: a line without a price of its own follows its alias,
  its own price still wins; setting an alias rebuilds the replayed days and keeps a MANUAL row;
  DERIVED rows on days the replay does not draw (no price, before the first trade) are kept; a
  rebuild that draws nothing changes nothing; a trade without a quantity changes nothing.
- `frontend/src/components/shared/HoldingPriceAliasField.test.tsx`, `HoldingDetailSheet.test.tsx`.
