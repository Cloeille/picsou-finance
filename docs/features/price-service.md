# Feature: Price Service

> Last updated: 2026-12-24

## Context

Picsou needs EUR prices for crypto assets (BTC, ETH, SOL, etc.) and stocks/ETFs (PEA/Compte-Titres holdings) to display account balances in a unified currency. Prices are fetched from two free providers: CoinGecko for crypto and Yahoo Finance for stocks/ETFs, both rate-limited per IP. The scheduler refreshes prices hourly for everything held, except the tickers of accounts never priced from market quotes (`providers::NEVER_MARKET_PRICED`: Natixis, CMES, La Première Brique), whose fund codes and loans are quoted nowhere.

Because those providers can and do refuse to answer, the service is built so that a refusal degrades the *age* of a price rather than its existence: a 15-minute in-memory cache, then a batched provider call, then the last price recorded in `price_snapshot`. See [ADR 2026-08-01](../decisions/2026-08-01-last-known-price-fallback.md) for why valuing from a dated price beats valuing from nothing.

## How it works

### A page waits two seconds at most

Every `GET` under `/api/` runs in a `PageRead` (`backend-rs/src/market/page_prices.rs`), one
deadline shared by all the prices the request asks for, counted from the first one:

- **After 2 s** (`PAGE_WAIT`), a price still being looked up is answered from `price_snapshot`,
  `live: false` with its own date, exactly as when a provider fails.
- **A line with nothing to stand in** (no recorded price in seven days, no value from the bank)
  and a currency whose rate was never read wait **up to 10 s** (`NO_FALLBACK_WAIT`): leaving one
  out would lower the total, or count dollars as euros. These 10 s count from each question, so one
  asked late is not given up on because of an earlier one. A read that converts row by row must
  therefore ask for its prices together first (`prefetch`, `prefetch_rates`). One that forgets shows
  no wrong amount, but its waits add up past 10 s when the sources are down.
- Sixteen rates, and four lookups of each other kind, run at once, those without a fallback first. When more than four such lines
  are silent together (a portfolio just imported, sources down), the next ones may not be asked in
  time: they are missing from that answer, which is marked pending, and come with a later one.
- **The ticker an account is counted in** waits until its lookup ends, which the timeouts of the
  sources bound, as before this deadline: its balance is a number of units, and without a price the
  page would show it as euros.
- **One answer, one wait**: a request that has such a price to wait for answers as a whole when it
  comes, its other lines included. The other tickers asked with it take a price that arrives
  meanwhile; ISIN lines, coins on crypto accounts and rates keep what they were settled with. An
  account the answer leaves out (hidden, say) counts too when a line shown has the same ticker.
  Other requests are not held back.
- **The lookup goes on** in its own task and fills the usual caches. Lookups were already shared
  per ticker, ISIN and currency, so ten pages asking at once cost one.
- The response carries **`X-Prices-Pending: true`** when it left a lookup running. The web client
  then reads its active views again after 5 s, then 15 s, then 60 s, and stops there or as soon
  as an answer is complete (`lib/pending-prices.ts`). A page opened during one of the longer waits
  starts it over from 5 s, once. A view that polls starts a new round at its next pending answer.
  Views left meanwhile are marked stale.
- Each price is settled once per request, so a response's lines and total agree.
- The last rate of each currency is kept in memory for seven days and stands in for a slow or
  failed one on a page. It is lost on restart: no rate is stored.
- During a Yahoo pause (429), a page does not ask Yahoo for a ticker it has a recorded price for.
  Tickers without one, ISIN lines whose Yahoo listing is known (justETF comes first) and exchange
  rates are still asked.
  `GET /api/prices` asks Yahoo for nothing during a pause: the lines on screen are already priced.
- A page joins a lookup already in flight, the hourly refresh's included. That refresh publishes
  its tickers all at once, so a page that meets a slow one may wait its full time.
- Crypto logos follow the same deadline; a late one comes with the next read.
- **Intraday series are not bounded**: the 24-hour charts (`/api/history/net-worth/intraday`,
  `/api/prices/{ticker}/intraday`) still wait for their provider. No total depends on them.

**Writes are not bounded.** Syncs, imports, the hourly refresh and the daily snapshot run outside
a `PageRead` and wait as long as before: a stored figure is never computed from a price the
deadline cut short. Keep it that way: never open a `PageRead` around code that records a balance.
MCP calls are `POST`s and are not bounded either.

### Provider routing

`PriceService` depends only on the `PriceProviderPort` abstraction; the crypto-vs-stock routing lives in `CompositePriceProvider` (the `@Primary` port bean), which picks a provider per ticker:

- **CoinGecko** (`CoinGeckoPriceProvider`): Handles the tickers the `crypto_asset` registry knows (see the *Provider priority* bullet under Gotchas below). Uses the `/simple/price` endpoint with `vs_currencies=eur`. Supports batch queries (all tickers in one request).
- **Yahoo Finance** (`YahooFinancePriceProvider`): Handles everything CoinGecko does not -- stocks, ETFs, indices. Uses the unofficial `/v8/finance/chart/{ticker}` endpoint. Fetched per-ticker (no batch). Tickers like `IWDA.AS`, `MC.PA` are already EUR-denominated; foreign-currency tickers (USD/JPY/GBp/...) are converted to EUR inside the adapter via Yahoo's own `{CURRENCY}EUR=X` chart endpoint, with a 15-minute FX cache mirroring the price cache TTL. See [ADR 2026-05-19](../decisions/2026-05-19-yahoo-fx-conversion.md).

Routing is a deliberate `coinGecko.supports(ticker) ? coinGecko : yahoo` fallback (not a "first provider whose `supports()` is true" scan), so a ticker CoinGecko does not recognise — including a plain ISIN that Yahoo itself reports as unsupported — still falls through to Yahoo.

All three providers (`CoinGeckoPriceProvider`, `YahooFinancePriceProvider`, `CompositePriceProvider`) implement `PriceProviderPort`, which exposes `supports(ticker)`, `getPricesEur(tickers)`, `getHistoricalPricesEur(...)`, `getIntradayPricesEur(...)` and `learnCryptoTickers(tickers)` (a no-op except on the composite).

### Resolution chain

`PriceService.resolve(tickers, cryptoOnly)` answers every on-demand read, in this order:

1. **In-memory cache** — `ConcurrentHashMap<String, CachedPrice>` keyed by uppercase ticker, 900 s TTL. Hits are returned as a live `Quote` dated today.
2. **One batched provider call** for everything still missing — CoinGecko takes the whole crypto set in a single request, Yahoo is per-ticker (it has no batch endpoint). Skipped for a ticker whose last attempt came back empty and is still within the miss TTL (the *negative cache*, below), and skipped entirely while `CoinGeckoPriceProvider` is in its post-429 cooldown.
3. **Last recorded price** — `price_snapshot`, most recent row per ticker within 7 days, one query for the whole set (`findRecentByTickers`). Returned as a `Quote` with `live = false` and `asOf` = the snapshot's date.

Anything still unresolved returns nothing.

**Failures are cached too**, in that same map, as a `CachedPrice` with a `null` price and a shorter TTL of 60 seconds (`MISS_CACHE_TTL_SECONDS`). Without this, a ticker the provider cannot resolve was re-fetched on *every* read: the dashboard, the account cards, the holdings table and the history chart each iterate the same holdings, so one permanently-unresolvable ticker produced dozens of identical Yahoo 404s per minute (GH issue #76). The miss TTL is deliberately shorter than the hit TTL — a miss is more likely to be transient (rate limiting) than a hit is to be stale, so recovery stays fast while the storm collapses to one call per ticker per minute. Simultaneous first reads of an uncached ticker are also coalesced in memory via per-ticker single-flight (`in_flight` watch channels in `PriceService::fetch_live_coalesced`), and concurrent Yahoo Finance FX lookups for the same currency are coalesced via `fx_in_flight`, so parallel boot requests hit each upstream provider at most once per uncached ticker or currency pair. A cached miss does not end resolution: step 3 still runs, so an outage degrades a price's *age* rather than its existence. `refreshPrices` honours a remembered miss the same way (no network call) but leaves the ticker out of its result instead of returning a `null` price: returning the null wrapped it in a `Quote`, hid the last-known-price fallback from `refreshCryptoQuotes`, and let an exchange sync engrave a partial total into the net-worth history.

`Quote(price, asOf, live)` is the shape callers get from `getQuote`/`getCryptoQuote`/`getQuotes`/`getCryptoQuotes`. `getPriceEur`/`getCryptoPriceEur` delegate to it and drop the freshness, so existing callers gained the fallback without changing.

`refreshPrices(Set<String> tickers)` is the *write* path: it serves still-fresh cache entries (hits and remembered misses alike), fetches only the expired or unknown tickers, partitioned into metals, crypto and stock sets queried concurrently (`tokio::join!`), updates the cache, and ensures today's `price_snapshot` rows are recorded (including for warm cache hits that lack a snapshot for `today`). `refreshCryptoQuotes` layers the last-known-price fallback on top for sync paths — but only live prices are ever written back to `price_snapshot`, or a stale price would be laundered into a fresh-looking one and the fallback would walk itself forward indefinitely.

### Currency conversion

`PriceService.toEur(balance, currency, ticker)` converts an account balance to EUR:
- If currency is EUR and no ticker is set, returns the balance as-is.
- If a ticker is set (an account that is itself one asset), fetches that ticker's EUR price and multiplies.
- Otherwise the balance is plain cash in `currency`: it is multiplied by the `{CURRENCY}EUR=X` rate from `YahooFinancePriceProvider.getFxRateToEur`, never by a chart symbol. Yahoo resolves a bare currency code as whatever instrument trades under it (`chart/USD` is the ProShares Ultra Semiconductors ETF), which used to value a 1 000 USD account at ~76 000 EUR.
- `valuation()` reports that converted figure as both the value and the cost basis of a holdings-less account, so cash never shows an FX gain or loss.
- A failed FX lookup is remembered for 60 s in `YahooFinancePriceProvider` (`FX_MISS_CACHE_TTL`), the way a failed price is: without it, every holdings-less valuation of a USD account (dashboard, account cards, history, one after the other) sent its own synchronous chart request, each able to wait the full timeout, for as long as Yahoo was down.
- `balance_snapshot.balance` is EUR whatever the account's currency: `AccountService.upsertSnapshotFromNative` converts a hand-typed balance (account form, manual snapshot) and a bank-reported one (Enable Banking) with the same `toEur` before storing it, so the history chart and the `HistoryService` totals read the figure the dashboard shows. A back-dated manual snapshot converts at today's rate: the provider has no historical FX, and an approximate EUR figure beats a USD one read as EUR.

### Scheduler

`SchedulerService.refreshPrices()` runs every hour (`fixedDelay = 3600000`). It builds **one** global set — `account.ticker` for accounts that are themselves one asset, **union** `AccountHoldingRepository.findDistinctTickers()` for everything held inside brokerage/exchange/wallet accounts — and calls `PriceService.refreshPrices()` once. Prices are global (no member scoping anywhere in the cache, the table or the providers), so iterating members would only re-fetch shared tickers once per member.

Both halves are split by account type before the call: `AccountRepository.findDistinctTickersByType(CRYPTO)` joins the crypto holding tickers, and `findDistinctTickersExcludingType(CRYPTO)` feeds the rest. A manual crypto account tracking one coin carries its symbol on the account row and has no holdings at all, so reading only holdings sent it down the Yahoo Finance branch — the exact contamination the split below exists to prevent. Both are repository projections rather than `findAll()`: one column is read, and loading every account entity hourly to reach it is waste.

### Key files

- `backend-rs/src/market/prices.rs` -- Caching, EUR conversion, snapshot persistence (routing delegated to the port)
- `backend-rs/src/jobs/scheduler.rs` -- Hourly price refresh cron
- `backend-rs/src/market/coingecko.rs` -- CoinGecko `/simple/price`, plus `resolveBySymbol` (`/coins/markets?symbols=`) for learning a coin
- `backend-rs/src/market/coingecko.rs` -- the `crypto_asset` table, cached in memory; `supports()` reads it
- `backend-rs/src/market/yahoo.rs` -- Yahoo Finance `/v8/finance/chart/{ticker}`
- `backend-rs/src/market/prices.rs` -- `@Primary` port bean; routes crypto to CoinGecko and everything else to Yahoo
- `PriceProviderPort.java` -- Port interface: `supports()`, `getPricesEur()`, `getHistoricalPricesEur()`, `getIntradayPricesEur()`

### Flow

```
Account page loads --> needs EUR prices for its holdings
        |
        v
AccountService.valuation(account)  --> ONE call with the whole ticker set
        |
        v
PriceService.getQuotes({BTC, SOL, ATOM, ...})
        |
        +-- in cache, not expired ------------> Quote(price, today, live=true)
        |
        +-- missing
                |
                +-- attempted < 60s ago, or CoinGecko cooling down --> skip the network
                |
                +-- otherwise: ONE batched call
                |       GET /simple/price?ids=bitcoin,solana,cosmos&vs_currencies=eur
                |               |
                |               +-- answered --> cache + Quote(price, today, live=true)
                |
                v
        PriceProviderPort.getPricesEur({"BTC"})  (CompositePriceProvider routes: supports("BTC") --> CoinGecko)
                |
                +-- found  --> Quote(price, snapshotDate, live=false)   [UI marks it]
                |
                +-- none   --> no quote; asset excluded from BOTH value and cost basis
                                and remembered as a miss for 60s

Scheduler (every hour):
        |
        v
SchedulerService.refreshPrices()
        |
        v
account tickers UNION holding tickers  (one global set)
        |
        v
PriceService.refreshPrices(tickers)   --> serves fresh cache (hits/misses), fetches only expired/unknown
        |
        v
PriceProviderPort.getPricesEur(missing)  (partitions metals, crypto, stocks concurrently via tokio::join!)
        |
        v
Update cache + upsert fetched price_snapshot rows + insert-if-absent for warm cache hits lacking today's row
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| CoinGecko free tier | No API key needed, supports batch queries, reliable | CoinMarketCap (requires key) |
| Yahoo Finance (unofficial) | Free, covers European tickers (.PA, .AS) | Alpha Vantage (key required, limited) |
| 15-minute cache TTL | Balance between freshness and API rate limits | No cache (too many requests) or 1-hour cache (stale prices) |
| Hourly scheduler refresh | Keeps cache warm; ensures dashboard loads fast | Fetch on every dashboard request (slow) |
| Provider partition by `supports()` | Clean separation: CoinGecko gets crypto, Yahoo gets everything else | Hardcoded crypto ticker list (duplicated, harder to maintain) |
| `price_snapshot` as the fallback store | Already written daily, already durable, already the right shape (one EUR price per ticker per day) | A second cache table, or persisting the in-memory cache |
| 7-day fallback ceiling | A day-old crypto price is slightly wrong; a month-old one is fiction | Unbounded (silently valuing on ancient prices) |
| 60-second negative cache | One failed attempt per minute per ticker instead of one per read | Retrying every read (the behaviour that sustained a 429 for hours) |

## Gotchas / Pitfalls

- **`supports()` enforces a symbol shape**: beyond rejecting 12-char ISINs, `YahooFinancePriceProvider.supports()` accepts an optional leading `^` for indices, then alphanumerics and the separators Yahoo uses for exchange suffixes, share classes and FX pairs (`IWDA.AS`, `BRK-B`, `USDEUR=X`), with a 20-character limit for the complete symbol. Anything containing whitespace or a slash is not a symbol. This matters because OpenFIGI returns Bloomberg *bond descriptions* in its `ticker` field (`AIRBAL 14.5 08/14/29 REGS`): WebClient percent-encodes the spaces but **not** the slashes, so the request lands on `/v8/finance/chart/AIRBAL%2014.5%2008/14/29%20REGS` — a different API path entirely — and 404s forever.
- **`GET /api/prices` honours both caches**: `PriceController` calls `refreshPrices()`, which serves a fresh hit, skips a ticker whose miss is younger than 60 s (leaving it out of the response rather than answering `null`), and only asks the providers for the rest. The frontend polls this endpoint, so a bypass here would turn every open tab into a steady stream of Yahoo/CoinGecko calls.
- **Yahoo Finance is unofficial**: The Yahoo Finance API is undocumented and can break or get rate-limited without notice. FX conversion is now applied inside `YahooFinancePriceProvider` using the `{CURRENCY}EUR=X` chart endpoint; `GBp`/`GBX` is treated as `GBP / 100`. If the FX call fails the ticker is omitted from the result map (no fabricated rate) — downstream consumers must tolerate a missing key.
- **CoinGecko rate limits, and how they used to sustain themselves**: the keyless free tier is throttled per IP. A 429 was previously answered with *more* traffic — nothing was cached on failure, so every holding of every account re-issued a single-ticker request on every page render, and the provider counts the calls it rejects. On 2026-08-01 that turned a startup burst into two hours of missing prices. Three things now prevent it: reads are batched (one request per set, not per holding), a failed ticker is left alone for 60 s, and `CoinGeckoPriceProvider` refuses to send anything at all until its post-429 cooldown expires (`Retry-After` when sane, else 60 s, capped at 15 min). If you add a price call, batch it and route it through `PriceService` — a direct adapter call bypasses all three.
- **Read paths must resolve the whole set at once**: `AccountService.valuation` and `CryptoExchangeSyncService.getPositions` build their ticker set first and make one call. Reverting either to a per-holding lookup re-creates the amplification above, and the tests that pin it (`aSetOfTickersCostsOneProviderCall`, `aFailedLookupIsNotRetriedOnEveryRead`) are the only thing that will say so.
- **Call `valuation()` once per account, never `liveBalanceEur` then `calculateInvestedAmount`**: both accessors run the whole pass, so the pair costs twice the work — and, worse, the two runs can straddle a cache expiry or the end of a 429 cooldown, so the value excludes an asset the cost basis then includes. That is the -85% disagreement rebuilt from two calls that were each individually correct. `SchedulerService.dailySnapshots` and both `HistoryService` live points take a single `Valuation`.
- **Nothing priced is not a small balance**: `Valuation.anyPriced()` is false only when an account holds assets and none could be valued, and every caller that *persists* a valuation must refuse rather than record it — `dailySnapshots` skips the day, `CryptoExchangeSyncService` throws, `WalletSyncService` throws. A zero written into `balance_snapshot` is permanent: no later sync revisits a past date.
- **A holding with no ticker is priced only if the connector valued it**: there is no lookup to fail, so it is not an unpriced asset in the outage sense — but `anyPriced()` must never outrun an actual figure. With a `providerValueEur` (reported by the brokers and aggregators that value each line in EUR) the line is added to the value *and* its cost basis counted, and the account is priced: leaving the flag false there turned the refusal above into a permanent one, and such an account stopped receiving snapshots altogether. Without one, nothing can put a number on the line, so it leaves both sides — marking the account priced anyway would let `dailySnapshots` record a cash-only balance for an account holding real assets. `AccountServiceTest.aHoldingTheProviderValuedItselfCountsAsPriced` and `aHoldingWithNoTickerAndNoProviderValueLeavesBothSidesAlone` pin the two halves.
- **A quote the bank contradicts is another listing's**: OpenFIGI can resolve an ISIN to a listing that Yahoo quotes at a price unrelated to the position (`LU1829219390` to the US grey-market `MULYF`, 376.28 EUR for an ETF trading at 4.41, issue #683). On a synced provider-valued account (`!account.is_manual`, `providers::PROVIDER_VALUED` or synced CORUM Life) each line carries the bank's own `provider_value_eur`, so `valuation::provider_overrules_quote` drops a quote whose `quantity x price` overflows `Decimal` or is more than twice or less than half that value, and the line falls back to the provider value exactly as when no quote exists. The account then starts from its stored total, moved by its quoted lines' change from their provider values, so it keeps following the market (`live-prices-holdings.md`). The factor is 2, not a day's move, because the provider value dates from the last sync. The same rule applies to the holding detail (`accounts/holdings.rs` `to_response`) and the Excel account export (`transfer/account_export/workbook.rs` `holding_row`) via the shared `valuation::value_holding` helper (shown stale with the provider's price date), as well as the 24H chart and the range P&L in `accounts/history.rs`. Manual accounts and accounts outside that set keep the quote: their imported values (Finary imports — which are manual even when their `provider` is a bank name such as `BoursoBank` — or Trade Republic) are not refreshed with the position. `valuation::tests::quote_contradicts_provider_value_only_beyond_a_factor_of_two`, `valuation::tests::quote_contradicts_provider_value_treats_overflow_as_contradiction`, and the integration tests `valuation_provider_valued_quote_far_from_the_bank_value_keeps_the_bank_value`, `valuation_provider_valued_quote_close_to_the_bank_value_keeps_the_quote`, `valuation_not_provider_valued_keeps_the_quote_even_far_from_the_imported_value`, `valuation_manual_account_with_provider_valued_name_keeps_the_live_quote`, `a_quote_the_bank_contradicts_shows_the_bank_value_stale_and_dated_by_the_provider`, `a_quote_the_bank_contradicts_keeps_the_bank_value_on_the_positions_sheet`, `intraday_keeps_the_bank_value_when_the_hourly_quote_contradicts_it` and `pnl_range_leaves_out_a_quote_the_bank_contradicts` pin it.
- **The in-memory cache dies on restart, the fallback does not**: `PriceService` holds prices in the heap only, and `StartupSyncService` replays the whole daily sync on every boot. That combination is why a restart used to blank the interface — the cache was empty and the burst got rate-limited. `price_snapshot` is now consulted whenever the providers come back empty, so a cold JVM values from yesterday's row instead of showing nothing.
- **The fallback is keyed by ticker alone, exactly like the cache**: so it inherits the crypto/equity symbol ambiguity. `getCryptoQuote` checks `CoinGeckoPriceProvider.supports()` **before** touching either, which is what stops an unmapped symbol (`STX`, `SNX`, `SEI`, `APT`) from reading a row a same-named stock wrote. Keep that check first.
- **`backfillHistoricalPrices` skips tickers whose history is already there — but it scans, it does not probe**: it runs at every boot, once per held ticker, and used to re-request twelve months only to discard every row as a duplicate, exhausting the rate limit seconds after startup. Coverage is now decided by walking the whole range and rejecting any hole longer than 7 days (a weekend is 2, an Easter or Christmas week reaches 5). Checking only the two ends is the tempting simplification and it is wrong: an instance offline for three months has history on *both* sides of the hole, so every boot would declare it covered and `HistoryService` would flat-line the chart across those months forever. A ticker whose history simply starts late (an asset younger than the range) reads as uncovered and is re-requested each boot — we cannot tell "the provider has nothing earlier" from "we never asked" without asking. A range of two weeks or less is never read as covered: the quotes the hourly refresh writes (today's, or a fund NAV dated a day or two back) would otherwise pass for the history of a line first traded a few days ago, inside the 7-day tolerance, and the days before them would never be asked. The cost is one small request per sync for each line first traded in the last two weeks (IBKR, Fortuneo). A range that starts after today is skipped.
- **The hourly refresh keeps crypto and everything else apart**: `refreshPrices` routes whatever CoinGecko cannot map to Yahoo Finance **and records what it fetches** in `price_snapshot`, so feeding it a coin whose symbol is a listed equity would write that company's share price into the very table the fallback reads from — poisoning it for every account, not just the crypto one. `SchedulerService.refreshPrices` therefore resolves `AccountType.CRYPTO` holding tickers through `refreshCryptoPrices` and the rest through `refreshPrices`. Before holding tickers were warmed at all, no crypto symbol ever reached this method; adding them without splitting would have introduced the hazard.
- **Ticker collection must exclude soft-deleted accounts**: `AccountService.delete` only stamps `deleted_at`, and holdings stay behind, so a query over `AccountHolding` alone keeps returning a deleted account's tickers forever — refreshed hourly, against a rate-limited free tier. `AccountHoldingRepository.findDistinctTickers` joins `Account` and filters on `deletedAt`.
- **Provider priority is `supports()`-based, and the registry is learned**: CoinGecko supports a ticker exactly when the `crypto_asset` table has a row for it. Curated rows are seeded by `V122__crypto_asset.sql`. A ticker held in a CRYPTO account that the table lacks is offered to `CompositePriceProvider.learnCryptoTickers` before the `supportsCrypto` filter by the crypto-only *write* paths of `PriceService` only: the hourly price refresh, the startup backfill and the exchange sync (`refreshCryptoPrices` / `refreshCryptoQuotes` / `backfillHistoricalPrices(…, true)`). GET reads (`getCryptoQuotes`, `getCryptoQuote`, `getCryptoIntradayPricesEur`, so account valuation, the exchange positions view and `/net-worth/intraday`) never learn, per the repo rule *Never change state on a GET*: learning inserts a row and calls Yahoo and CoinGecko. A newly held coin therefore stays unpriced on those reads until the next hourly refresh or exchange sync registers it. It is learned (row `source = AUTO`) only if:
  1. Yahoo answers a definitive "no such symbol" (404 or empty chart). A chart with no positive price counts as undecided, not free. A symbol Yahoo quotes belongs to a listed equity (STX, FET, CAKE) and is refused for 24 h. A Yahoo that cannot be asked (cooldown, 5xx, timeout) leaves the ticker undecided for 15 min.
  2. CoinGecko `/coins/markets?symbols=` has one dominant ranked coin under that symbol: candidates without a `market_cap_rank` are ignored (bridged and fake-cap homonyms, e.g. ETC's `ethercoin`), and the best-ranked one must be alone or worth at least 10x the runner-up. ONE (3.6x) is refused for 24 h with a WARN; a CoinGecko cooldown leaves it undecided for 15 min. The rule needs every ranked candidate, since a runner-up cut off by the page limit would let the leader skip the dominance check. The lookup therefore pages through `/coins/markets` in `market_cap_desc` order (250 per page). It stops on a short page, or on a page that ends on an entry with no market cap, because every entry after that one is unranked. A batch whose ranked homonyms still fill 4 pages (1,000 entries) is undecided (15 min), never judged on a partial list. CoinGecko answers HTTP 400 to more than 50 symbols with `include_tokens=all`, so the candidates are queried in groups of at most 50 (one lookup per group, sharing the same 10 s deadline); a group left undecided stops the lookup, keeps the coins earlier groups accepted, and leaves every other candidate undecided (15 min).

  The Yahoo guard is what keeps the ticker-keyed cache and `price_snapshot` safe: when a ticker is learned, no stock prices under that symbol on Yahoo. A listing created later under the same symbol is not re-checked, and Yahoo answers 404 for a delisted symbol too, so a delisted stock symbol held in a crypto account can be learned if CoinGecko has a dominant coin under it. `price_snapshot` is keyed by ticker alone and, until the moment of learning, the ticker was routed to Yahoo (the crypto-only paths filter on `supportsCrypto` and never wrote a row for it), so any rows it has are that delisted stock's closes. Left in place they would count as coverage for `backfillHistoricalPrices`, which only fills dates that have no row, and would block the CoinGecko history. Learning therefore deletes every `price_snapshot` row of the ticker in the same transaction as the `crypto_asset` insert, and only when that call inserted the row: a crash cannot leave a learned ticker with stock rows. The history is rebuilt from CoinGecko by the startup backfill (`PriceBackfillRunner`) at the next restart; until then the coin's history (range P&L, charts) starts at the day it was learned. Runtime backfill was left out on purpose: it would add a 12-month CoinGecko history request to the hourly refresh and the exchange sync, which share the free-tier rate limit and the 429 cooldown. A row that already existed (curated, or learned earlier, possibly by another instance) is never purged: its snapshots are genuine CoinGecko prices. A learned row is crypto everywhere (prices, history, intraday, logos, Trade Republic crypto names), like a curated one. The write runs in its own transaction (`REQUIRES_NEW`, `INSERT … ON CONFLICT DO NOTHING`), so that it commits independently of the caller: a failed learn cannot mark the exchange sync's transaction rollback-only, and a learned row survives if that sync later rolls back. The coin enters the in-memory registry only after that transaction commits, so a failed write leaves the ticker unknown and the 15 min retry writes it. When a ticker becomes crypto, `PriceService` drops its `priceCache` entry: the cache is keyed by ticker alone and may still hold the Yahoo answer from a mixed path. A ticker longer than 30 characters is never probed nor sent to CoinGecko: `crypto_asset.ticker` and `price_snapshot.ticker` are `VARCHAR(30)` (unlike `account_holding.ticker`, 100), so its insert would fail on every pass. The retry windows live in memory, so a restart re-asks once. Yahoo is probed serially (3 s timeout each), so one call stops probing after a 5 s budget; the tickers left over get no retry window and are asked on the next call. The CoinGecko symbol lookup is bounded the same way: all its pages share one 10 s deadline (not 10 s per page), measured on the monotonic clock (`System.nanoTime`) so a wall-clock adjustment cannot stretch or spend it, and the 429 cooldown is re-checked before every page, since a price call on another thread can arm it between two pages. A lookup that runs out of budget, times out or meets the cooldown is undecided (15 min), never a refusal.
- **The startup backfill is split by account type**, like the hourly refresh: `PriceBackfillRunner` sends the tickers held in CRYPTO accounts to `backfillHistoricalPrices(tickers, from, true)`, where a coin CoinGecko cannot map is left without history rather than fetched from Yahoo under a symbol that may be a listed company's (STX: Stacks in the wallet, Seagate on Nasdaq). Twelve months of the wrong instrument's closes under a coin's symbol would feed the range P&L and the fallback until deleted by hand.
- **`toEur()` returns raw balance on failure**: If no price is available for a symbol, `toEur()` logs a warning and returns the unconverted balance. This can lead to incorrect dashboard values if a price provider is down. A sync and the daily job
  never store that figure: they go through `to_eur_if_known` (`upsert_synced_snapshot`,
  `Valuation::any_priced`) and leave the day without a point. A stored one would stay on the curve,
  and the history rebuild, which must agree with every stored point, would skip the account for good.
  A balance the member types follows the same rule, and is refused where it would be kept as a
  statement. Taking a synced account over by hand allows for the missing point
  ([manual-transactions](manual-transactions.md)).
- **A long Yahoo history uses a date range**: `historical_prices_eur` uses a named range (`5d`, `1mo`, `3mo`, `1y`) up to a year, and past a year `period1`/`period2`, local midnight on the first of the month and on the day after the last requested day. Yahoo and justETF both receive a month boundary to keep the exact date of a first trade local. Each reader drops quotes outside the original interval. The same request asks for `events=split`, and the backfill stores the splits listed (`price_split`, see [Share splits](./share-splits.md)); the prices are stored as before. A named range stops at `5y`, so a ledger replayed from a first trade older than that (IBKR, Fortuneo) would never read as covered and would be re-requested on every sync.
- **Historical/intraday series use today's FX**: `getHistoricalPricesEur` and `getIntradayPricesEur` fetch the FX rate once per call and apply it to every candle in the series. Per-day FX would multiply API calls ~250× for a one-year backfill with marginal accuracy gain — see [ADR 2026-05-19](../decisions/2026-05-19-yahoo-fx-conversion.md) for the trade-off.
- **Snapshots from before the FX fix were wiped**: `PriceFxCleanupRunner` purges `price_snapshot` once at boot (guarded by the `price.fx_fix_cleanup_done` app_setting flag from `V31`) so `PriceBackfillRunner` rebuilds 12 months of history with FX-corrected prices.

## Tests

- `PriceServiceTest` -- unit tests for caching, conversion, backfill guard; learning happens on refresh and backfill and never on the GET reads
- `CompositePriceProviderTest` -- unit tests for crypto/stock routing and batching
- `CoinGeckoPriceProviderTest` -- unit tests for the price calls and the symbol-resolution accept rule (NEXO, CRO, ONE, ETC), the paged lookup, the cooldown re-check between pages and the shared lookup deadline (the budget is spent by advancing a fake monotonic clock, not by sleeping)
- `CompositePriceProviderTest` -- learning guard: Yahoo-quoted, Yahoo unavailable, learned then routed to CoinGecko, registry failure
- `CryptoAssetRegistryPostgresTest` -- learning commits in its own transaction even when the caller's is read-only, on real PostgreSQL; a seeded row is never overwritten; learning drops the ticker's `price_snapshot` rows, a seeded ticker keeps its own
- `CryptoAssetRegistryTest` -- the purge runs after the insert only when this call inserted the row (not when another instance did, nor for an already-known ticker)
- `YahooFinancePriceProviderTest` -- unit tests for response parsing

## Links

- Related ADR: [Ports and adapters](../decisions/2026-01-01-ports-and-adapters.md)
- Related feature: [Crypto tracking](./crypto-tracking.md)
- Related feature: [Trade Republic](./trade-republic.md)
