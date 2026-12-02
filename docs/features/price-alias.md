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
  (`account_holding` rows are replaced from each snapshot) and applies on every account. A line
  cannot follow itself (`ck_price_alias_not_itself`).
- **API.** `GET /api/accounts/{id}/holdings/{ticker}/price-alias` (any member who can read the
  account) answers `{ticker, target?}`. `PUT` with `{target}` (owner only, like the
  classification) sets it; a blank or null target removes it. A target is a ticker or an ISIN
  (letters, digits, `.`, `-`, `=`, `^`, 30 characters at most; else 422); following itself is a
  400.
- **History.** `reconstruct::securities` reads, for each line with an alias, the target's daily
  prices under the line's key, on the days the line has no price of its own (an own price always
  wins). The Fortuneo price backfill also fetches the targets' history.
- **Rebuild.** The reconstruction only fills holes, so a new alias would never reach the days
  already drawn. Saving or removing an alias calls `reconstruct::rebuild_securities_history`: for
  each of the member's synced PEA / securities accounts that holds the line and has synced trades,
  its DERIVED rows before its anchor are deleted and replayed in one savepoint (a failure restores
  them). MANUAL rows are never touched; an account the replay cannot rebuild is left alone. A
  rebuild failure is logged, the alias stays saved.
- **UI.** The holding detail sheet has a "Follows the price of" field (ISIN or ticker) with a
  one-to-one hint, in the four locales; demo mode keeps aliases in memory.

## Out of scope

- **Live valuation**: unchanged. A synced line keeps the bank's own value (#690); a line with no
  quote and no bank value is not yet priced through its alias (valuation reads quotes through
  `PriceRead` without the member's aliases; a follow-up).
- A ratio other than one to one, and detecting loyalty-bonus lines automatically.

## Tests

- `tests/integration/accounts/holdings.rs`: storage (upper-cased, blank target clears), refusals
  (itself 400, malformed 422), a co-owner reads but cannot set.
- `tests/integration/ledger/reconstruct.rs`: a line without a price of its own follows its alias,
  its own price still wins; setting an alias rebuilds the derived days already drawn and keeps a
  MANUAL row.
- `frontend/src/components/shared/HoldingPriceAliasField.test.tsx`.
