# Pricing by ISIN

## Context

A ticker names one listing of an instrument. The ISIN names the instrument itself. Deriving a
ticker from an ISIN and pricing that ticker can land on the wrong listing: `LU1829219390`
(Amundi Euro Stoxx Banks, 4.41 EUR) was priced through the US grey-market line `MULYF`, at
376 EUR (#683). Epic #698 moves every holding with an ISIN to prices read by ISIN.

This note covers the price sources (#700, #704), the valuation that reads them (#701) and the
history recorded by ISIN (#702).

## How it works

`IsinPriceService` asks each `IsinPriceSource` in order, and the first answer wins:

1. **justETF** (`JustEtfIsinPriceSource`). `GET /api/etfs/{isin}/quote?currency=EUR` for the
   quote and `/performance-chart` for daily closes, both by ISIN, in EUR. It covers listed shares
   and ETFs. The chart request starts on the first of the month so the provider cannot
   infer the exact trade day. The reader keeps only closes in the requested interval.
   An unlisted fund answers `latestQuote: null`, which means no price.
2. **Yahoo by ISIN** (`YahooIsinPriceSource`). Yahoo's own search maps the ISIN to the symbols
   Yahoo lists for it (`/v1/finance/search?q=<ISIN>`), and the price is read from the ISIN's
   **reference listing**: the first match, in Yahoo's order, that trades in the currency of the
   ISIN's market. A `US…` ISIN means USD. A euro-area ISIN, `LU` and `IE` included, means EUR.
   `GB` means GBP, with pence (`GBp`) accepted. A listing in another currency is never taken. An
   ISIN whose market currency is unknown here gets no Yahoo price. At most 3 matches are probed,
   and the symbol found is remembered for the next calls.

3. **Boursorama** (`BoursoramaIsinPriceSource`, #704), for unlisted funds (OPCVM with one NAV a
   day) that the first two do not carry. `/recherche/?query=<ISIN>` redirects to
   `/cours/<symbol>/` only when Boursorama knows the ISIN. The search row of that symbol
   (`/recherche/ajax`) must show its price in euros. The daily closes come from
   `GetTicksEOD?symbol=<symbol>&length=<days>`, asked as an XHR. The quote is the last close of
   the 30-day window.

None of the sources goes through OpenFIGI or a ticker held on the holding.

### Valuation (#701)

A line with an ISIN (`account_holding.isin`, #699) on a non-crypto account is priced by its ISIN
only. The ticker the line also carries is never read for its price (#706), even when the ISIN
sources return nothing: it may name a wrong listing like `MULYF`.

1. The ISIN quote: `PriceRead::isin_quotes`, which asks `IsinPriceService` and then falls back to
   a price recorded under the ISIN itself within the usual 7 days (stale).
2. Else the bank's own line value (`provider_value_eur`), as for any unpriced line. A synced IBKR
   line carries its statement value there (quantity x mark, in EUR) when it has an ISIN.
3. Else the line is unpriced: left out of the value and the cost basis.

Lines without an ISIN, and every line of a crypto account, keep their ticker. The account value,
the holdings page, the dashboard, the daily snapshots and the account export all go through the
same `quotes_for`. Writers announce both the ISINs (on non-crypto accounts) and tickers they will
value in `PriceNeeds`, so the lookups happen before the write transaction opens.

A write announces the same lines through `PriceNeeds::line`, which the connectors (Trade
Republic, Bourso, BNP, DEGIRO, IBKR) and `PriceNeeds::of` use: an ISIN line on a non-crypto
account asks its ISIN, not its ticker, so a sync sends no Yahoo request for a ticker nothing reads.

**Known limit.** `reconstruct::securities` (`backend-rs/src/ledger/reconstruct.rs`) rebuilds a
manual ledger's daily snapshots from `price_snapshot` read by `tx.ticker`, because `transaction`
has no `isin` column. A manual line's reconstructed history is therefore still priced through its
ticker, even when its holding carries an ISIN.

### History (#702)

`price_snapshot.ticker` holds the ISIN itself for a line priced by ISIN. The ISINs are the
distinct `account_holding.isin` on live non-crypto accounts.

- **Daily backfill.** `price_backfill` calls `PriceService::backfill_isin_history`, which fills
  twelve months from `IsinPriceService::daily_series` and skips an ISIN whose recorded series has
  no hole wider than a week, as for tickers. When Yahoo gave the history, the splits its answer
  lists are stored under the ISIN too ([share splits](./share-splits.md)). A range of two weeks or less is always asked (a
  connector's backfill from a recent first trade): the NAV the hourly refresh filed a day or two
  back must not pass for the days before it.
- **Hourly refresh.** `scheduler::refresh_prices` calls `refresh_isin_prices`, which records the
  ISIN quote on the date its source gives it (never later than today, read once the lookups
  finish, so a refresh crossing midnight files the quote under the new day). This feeds the
  recorded fallback of `PriceRead::isin_quotes`.
- **24H chart.** No source has an hourly series by ISIN. An ISIN line is held flat at its current
  value from `quotes_for` (its ISIN quote first, else the bank's value `provider_value_eur`). Its
  ticker's hourly series is never read. `GET /api/prices/{isin}/intraday` answers `[]`.
- **Range P&L.** Both sides of an ISIN line are ISIN prices: the price recorded under the ISIN on
  or before `from`, and the ISIN quote now. A line missing either stays out of the range, never
  completed with a ticker price.
- **Holding chart.** `HoldingResponse.isin` is set on a line priced by ISIN, and the holding
  detail asks `/api/prices/{isin}/history` with it.

### Manual entry and CSV imports (#703)

A manual trade or CSV row entered by ISIN records that ISIN against the ticker it resolved to,
and the line rebuilt from the trades takes the ISIN its ticker is known by. Details in
[manual-transactions.md](manual-transactions.md).

### Rewriting wrong history (#705)

`market::runners::rewrite_isin_history` runs at startup, after `price_backfill` has recorded the
ISIN daily history. On each past DERIVED balance snapshot of a live account with ISIN lines, each
line is priced by its last close on or before that day, within `MAX_FALLBACK_AGE_DAYS` (7 days), as
the snapshot was built, so weekends and holidays are covered. A line whose ticker price that day
contradicts its ISIN price (the #690 factor of two) gives a candidate balance: the line's
contribution swapped, `quantity x (isin price - ticker price)`. The day is rewritten only if its
recorded balance is at least twice off that day's `invested_amount`, either way, and the candidate
is back within twice of it. Only days before a cutoff are examined: the day this instance started
pricing by ISIN, stored once at the first run in `app_setting` (`isin_history.rewrite_cutoff`,
`YYYY-MM-DD`), even when no account holds an ISIN line yet, and never moved after. It is the day,
in the application zone, the migration that shipped with #701 in 1.3.1 was applied: PostgreSQL
V156 (`flyway_schema_history.installed_on`, read in the session zone) or SQLite V3
(`picsou_sqlite_migrations.applied_at`, UTC). When that day is later than the first run, or the
history has no row for it, the day of the first run is used. So an instance that ran 1.3.1 or 1.3.2
keeps every day it valued by ISIN before it got this rewrite, and the day of that upgrade itself
is not examined. Days written since are never moved, even on an account that is never flagged
done: they are valued by ISIN (#701) when an ISIN price exists. With none, the line takes the bank's
value, or is left unpriced (#706), never the ticker price.

- Only the balance and `invested_amount` come from that day. The lines and their quantities are
  today's, so cash paid in or withdrawn since does not sway the test, but a line added since does.
- A day with an ordinary gain or loss is never moved, whichever way the ticker was off. A
  corrected day is no longer suspect, so a rerun changes nothing.
- Never touched: MANUAL snapshots, today's snapshot and any day on or after the cutoff, crypto
  accounts, never-market-priced providers (Natixis, CMES), lines whose quantity is zero or whose
  ticker is blank, days with
  no positive invested amount, and days where any line lacks its ticker or ISIN close: a day is
  corrected whole or not at all, so a retry can finish it once the missing history arrives, as long
  as the day is inside the window below. A day older than that window can be skipped for good once
  the account is flagged. A missing ticker close cannot be told apart from a backfill that failed (a
  Yahoo 429), so it skips the day too.
- The write applies only to a row still DERIVED, so a row marked MANUAL meanwhile (by another
  instance) is left alone.
- Each account is flagged once done (`app_setting` `isin_history.rewrite_done.<account id>`, the
  value is the count of snapshots rewritten). It is flagged only when every line has both its ticker
  and its ISIN close on each examined day of the backfill window that ends at the cutoff (12 months
  before it, less its first week). The window is anchored on the cutoff, not on the day of the run,
  so an incomplete account is still checked a year later. Otherwise, for example when
  `price_backfill` failed for the ISIN (one hourly point only) or for the ticker (a Yahoo 429), it
  is retried at the next boot. An account that is never flagged (an ISIN or a ticker no source
  quotes) only re-examines the same days before the cutoff, and is logged at DEBUG at each run. An
  account with no DERIVED day before the cutoff is flagged at once. One failing account does not stop the others.
- Each rewritten snapshot is logged at INFO: account id, date, old and new balance.
- **The rewrite is irreversible.** The old balances are not kept in the database, only in the
  logs. Back up the database before upgrading. To replay the rewrite for one account, delete its
  flag (`DELETE FROM app_setting WHERE setting_key = 'isin_history.rewrite_done.<id>'`) and restart.
  The cutoff is kept, so the replay examines the same days.
- Limits: today's quantity is used for every past day (a snapshot keeps no per-line quantities), and
  lines sold to zero are not looked at. The backfill fetches 12 months of prices; every DERIVED day
  before the cutoff with its prices is examined, so an older day is corrected only if its prices
  were recorded earlier. `invested_amount` is left as it was, and a day whose real value was already
  twice off its cost (a doubled position) can be read as suspect. Once an account is flagged, a line
  added later is not looked at, and a day skipped stays as it is. A database copied to the other
  engine (`export_pg`, PostgreSQL to SQLite) records its migrations at the copy, so if it never ran
  this rewrite before the copy, days valued by ISIN between the 1.3.1 upgrade and the copy can be
  examined.

## Technical choices

- **Three sources in order.** The justETF API is undocumented. Yahoo by ISIN covers it when
  justETF is down, rate-limited, or has no price. Boursorama sits third for unlisted funds (OPCVM)
  that neither justETF nor Yahoo carries.
- **Reference currency instead of exchange order.** `openfigi::pick_best` documents why no
  ordering of exchanges works for every Irish or Luxembourg fund. The currency of the ISIN's
  market is a property of the instrument, not a guess about which line Yahoo carries.
- **Cache.** 15 min for a quote, 5 min for a miss, so an unlisted fund is not asked on every render.
  A miss met while a source was paused is no verdict: it expires when that pause ends, if sooner (10 s at least).
  The Yahoo source keeps the listing it had found for an ISIN when Yahoo does not answer (a 429, a
  timeout), and forgets it, pause or not, when Yahoo answers without a price in the reference
  currency. The daily closes are stored for the ISIN, so their own answer must be in that currency
  too; otherwise they are refused, and the listing is searched again.
- **429.** justETF pauses itself for 5 minutes. Yahoo arms the existing `YahooCooldown`.
  Boursorama pauses itself for 5 minutes on a 429 or a 403.
- **Boursorama windows.** `GetTicksEOD` answers `[]` for any `length` outside
  30, 90, 180, 365, 730, 1095, 1825, 3650 and 7300 days. History asks the shortest one that
  reaches back to the first day wanted. A plain request (no `X-Requested-With`) answers 410.
  Checked live on 2026-11-25.

## Gotchas

- Yahoo FX converts a USD or GBP listing to EUR at today's rate, as everywhere else in the app.
- Unlisted funds (OPCVM with only a daily NAV) have no price from justETF or Yahoo. Boursorama
  covers those it knows and quotes in euros (#704); any remaining fund without a price takes the
  bank's own figure.
- An ISIN no source quotes (an ISIN domicile outside `EURO_AREA` and `MARKET_CURRENCY`, a fund
  Boursorama does not know, or every source in a 429 pause with no ISIN price recorded in the last
  7 days) takes the bank's value, else is unpriced. Its ticker is never asked (#706).
- The ticker stays on the line for display, logos, profiles and dividends. The hourly refresh
  still records its price, because a logo is fetched only for a ticker with a recorded price.
- Past days valued through a wrong ticker are rewritten once per account at startup, see
  [Rewriting wrong history](#rewriting-wrong-history-705).
- Up to 4 ISIN lookups run at once; each is cached 15 min (5 min for a miss, less if a source was paused).

## Key files

- `backend-rs/src/market/isin_prices.rs`: the `IsinPriceSource` trait, all three sources, the service.
- `backend-rs/src/market/yahoo.rs`: `YahooFinance::listing_quote` (price in the listing's own currency).
- `backend-rs/src/ledger/valuation.rs`: `price_key`, `quotes_for`.
- `backend-rs/src/ledger/prices.rs`: `PriceRead::isin_quotes`, `PriceNeeds::isin`, `PriceNeeds::line`.
- `backend-rs/src/market/prices.rs`: `PriceService::isin_quotes`, `refresh_isin_prices`,
  `backfill_isin_history`.
- `backend-rs/src/accounts/history.rs`: `get_intraday`, `get_pnl`.
- `backend-rs/src/market/runners.rs`: `rewrite_isin_history` (#705), run from
  `backend-rs/src/jobs/startup.rs`.
- `backend-rs/tests/integration/market/isin_prices.rs`
- `backend-rs/tests/integration/accounts/isin_history.rs`
- `backend-rs/tests/integration/market/isin_history_rewrite.rs`

## Tests

`cargo test --test integration market::isin_prices`: justETF bodies captured on 2026-11-22,
Yahoo listings stubbed, Boursorama search and EOD bodies captured on 2026-11-25, and the
service ordering and cache with fake sources and a fixed clock.

`cargo test --test integration accounts::isin_history`: the ISIN backfill and hourly record, the
24H chart and the range P&L of an ISIN line, and the holding's ISIN history route (#702).

`cargo test --test integration ledger::manual_isin`: a manual buy and a CSV row entered by
ISIN keep it, and existing manual lines are linked to the ISIN known for their ticker (#703).

`make integration-backend TEST=market::isin_history_rewrite` (add `DB=sqlite` for SQLite): the #683
PEA recomputed from its ISIN prices once, a manual snapshot kept, a retry when the ISIN history is
missing or holds a single recent point, a day with a line still unpriced left whole for the retry,
weekend days rewritten from Friday's close, a line sold to zero left out, a ticker that agrees with
the ISIN, a day already right with a ticker far below, a never-market-priced account left alone, a
later cash payment that does not sway the rewrite, right days with an ordinary gain or loss left
alone, a day after the cutoff left alone, a ticker history arriving after the ISIN history still
corrected, a second ticker history missing at the first run left whole for the retry, the cutoff
fixed before any ISIN line exists, the cutoff taken from the ISIN-pricing migration's install day
when it is earlier, a blank ticker left out, today's snapshot left alone, and a snapshot turned
MANUAL after the read not written (#705).
