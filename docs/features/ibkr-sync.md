# Feature: Interactive Brokers (IBKR) sync

> Last updated: 2026-12-03

## Context

Interactive Brokers is the reference broker for anyone holding US/global equities and
ETFs, and it was the main gap in Picsou's brokerage coverage (which already had Trade
Republic and Finary). This feature pulls IBKR **open positions** once a day and maps them
onto Picsou accounts + holdings, so an IBKR portfolio shows up in net worth exactly like
any other holdings account.

## How it works

IBKR exposes read-only portfolio data through the **Flex Web Service**: the user builds an
"Open Positions" Flex Query and generates a token in Client Portal, both of which they
paste into Picsou once. Sync is a two-step HTTP flow — `SendRequest` returns a reference
code, `GetStatement` returns the statement XML once IBKR has generated it (polled with
backoff). Data is end-of-day, which matches Picsou's daily snapshot cadence.

Parsed positions become `AccountHolding` rows under one `Account` per IBKR account id
(`external_account_id = "ibkr_<accountId>"`, type `COMPTE_TITRES`). Valuation reuses the
existing live-price path: the dashboard recomputes each holding's EUR value from its ticker
via `PriceService` (Yahoo/CoinGecko, FX-converted). The IBKR-reported prices are **not**
trusted for EUR valuation.

### Key files

- `backend-rs/src/sync/ibkr/` — `/api/ibkr/connect|status|sync|connection`
- `backend-rs/src/sync/ibkr/` — connect/status/sync + position→holding mapping
  (lives in `com.picsou.service` with the other broker sync services)
- `backend-rs/src/sync/ibkr/service.rs` (`sync_with_connection`) and `connection.rs`
  (`mark_error`) — persist the `ERROR` (or `REAUTH_REQUIRED`) status in their own
  `REQUIRES_NEW` transaction so it survives the sync transaction's rollback
- `backend-rs/src/sync/ibkr/` — Flex Web Service HTTP + XML parsing; nests `IbkrPosition` / `IbkrAccountData`
- `backend-rs/src/sync/ibkr/connection.rs`, `backend-rs/src/sync/ibkr/connection.rs` — encrypted token + query id
- `backend-rs/migrations/V59__ibkr_connection.sql` — `ibkr_connection` table (originally `V57`,
  shifted to `V59` when merged into `1.1.0`, which already had `V57`/`V58` published)
- Reuses: `OpenFigiIsinConverter` (ISIN→ticker), `HoldingDedup` (VWAP), `CryptoEncryption`,
  `AccountService.liveBalanceEur` (net-worth valuation), `SchedulerService` (daily auto-sync)
- `frontend/src/components/sync/IbkrFlexGuide.tsx` — collapsible Flex Query setup guide shown under the panel, connected or not (`sync.ibkr.guide.*`): the sections and fields the sync reads, the Last Business Day period without day-by-day breakout.
- `frontend/src/components/sync/IbkrPanel.tsx` — **source of truth** for the IBKR connection UI (token + query id form → connect, status card, sync/disconnect, ConfirmDialog); `sync.ibkr.*` i18n keys in all four locales. Accepts optional `onConnected?: () => void` called on successful connect.
- `frontend/src/pages/sync/IbkrTab.tsx` — one-line re-export: `export { IbkrPanel as IbkrTab }`. `SyncPage` imports unchanged; `onConnected` is left `undefined` on the Sync tab (no-op).
- `frontend/src/components/shared/AddAccountModal.tsx` — imports `IbkrPanel`, exposes it via `ADD_ACCOUNT_SOURCES` (derived from `frontend/src/features/sync/connector-catalog.ts`) between DEGIRO and Amundi; `IbkrPanel onConnected={handleDone}` closes the modal on successful connect.

### Flow

```
Client Portal: build Open Positions Flex Query + generate token
        │  (token + queryId pasted once)
        ▼
POST /api/ibkr/connect ─► IbkrConnection (token + queryId AES-256-GCM encrypted)
        │
POST /api/ibkr/sync ─► IbkrFlexClient
        │   SendRequest?t&q&v=3            → <ReferenceCode>
        │   GetStatement?t&q=refCode&v=3   → poll until <FlexQueryResponse>
        ▼
   parse <OpenPosition> rows  ─► group by accountId
        ▼
   per account: delete+recompute holdings (ISIN→ticker, VWAP de-dup,
                cost basis → base ccy via fxRateToBase)
        ▼
   liveBalanceEur (Yahoo/CoinGecko) ─► currentBalance + daily snapshot
```

## Trade history (optional)

When the Flex Query also carries the **Trades** section (and `Date Opened` in Account
Information), every sync imports the executed purchases and sales and rebuilds the account's
past balances from them, so the curve starts at the account's opening rather than at the first
sync, and sold lines stay visible.

- **Background.** The sync answers once the positions are committed; the history is then
  imported in a background task, one per connection and credentials generation at a time
  (`service::start_trade_history`, guarded by `state.sync.ibkr.history_running`): after a
  reconnection, the new credentials' import starts even while the previous one still runs (that
  one then writes nothing). A first import takes several Flex requests, rate-limit
  waits and a price backfill (a few minutes for three years); run inside the request, a page
  that gave up on the answer cancelled it with the request.
- **Gate.** A query with the section reports `<Trades/>` even on a day without a trade; the
  positions statement is checked for it, so a query without the section costs no extra call.
- **Range.** The same query is asked again with the `fd`/`td` override (`yyyyMMdd`, `v=3`),
  through the day the positions describe (the positions statement's `toDate`, never today), so
  the replay compares trades and holdings of the same day: a sale missing from the trades would
  otherwise read as shares that left without a trade and be taken off every earlier day. A
  statement without `toDate` (a Flex statement always has one) gets no history. IBKR refuses a range longer than 366 days
  (error 1023), so it is asked a year at a time, 3 s apart.
- **Never a Saturday `td`.** IBKR answers 1003 ("Statement is not available") to any range
  ending on a Saturday, whatever the query's sections; a Sunday, a holiday or a Saturday `fd`
  answer. A window that would end on a Saturday ends the Friday before; a lone Saturday is not
  asked. A history cut at a Saturday is recorded as fetched through the Friday, so an account
  whose positions describe that Saturday waits for a later import. Any other error, 1003 included, fails the whole history rather than taking a window
  as empty, which would lose its trades for good.
- **Where it starts.** `ibkr_trade_history` records, per IBKR account, the last day its history
  was fetched through. An account with progress starts seven days before it (a late trade is
  caught up, one request a day), and never before its opening when `dateOpened` is exported. An account without progress (first
  import, an account added to the query later, a reconnection) starts at
  `AccountInformation.dateOpened`; without it that account alone is left out until the date is
  exported: a partial history would draw its past far too low, and drawn days are never redrawn.
  Once an account has progress, it no longer needs `dateOpened`; when exported, the date
  still bounds the start. Reconnecting clears
  the progress of every IBKR account of the member and bumps
  `ibkr_connection.credentials_generation`: an import started before checks it in its write
  transaction (`still_owned`, a row lock on PostgreSQL) and rolls everything back. A range that
  only partly precedes the opening answers; one entirely before it answers 1003.
- **Holdings of the same statement.** The replay reads the stored holdings. The positions sync
  hands the import the holdings it wrote for each account (quantity per ticker); if they differ
  from the holdings in place when the import writes (another sync changed them meanwhile), the
  trades and the progress are stored but nothing is drawn: the next import, fetched for the
  newer statement, draws the history. A sync that wrote the same holdings changes nothing. An
  account whose statement describes a later day than the trades reach (another account's
  statement ends earlier) is not drawn either.
- **Best effort.** A failed history is logged and changes nothing; the marker is not moved, so
  the next sync asks the same range again. A soft-deleted account is not fetched (restored
  later, it only gets its trades from the marker on, until a reconnection). The import and the
  positions sync both lock the member row, so their writes never interleave.
- **Rate limit.** IBKR allows about ten requests a minute per token; a dated `SendRequest`
  answered 1018 waits and retries (up to three times, 10/20/30 s), `GetStatement` already
  treats it as "try again". The positions request does not wait: a page is waiting for it.
- **Rows.** One `transaction` per `EXECUTION` row, `external_id = ibkr_trade_<tradeID>`, never
  rewritten: a dated request only covers part of the history. A cancellation (`BUY (Ca.)`,
  `SELL (Ca.)`) names the execution it reverses in `origTradeID`, which is dropped, or deleted
  when already stored (a correction is a cancellation plus a new execution); without the
  `Orig Trade ID` column the cancelled execution stays. Order and summary rows, rows without
  an asset category, forex conversions (`CASH`) and derivatives are skipped. Amounts are
  converted with the trade's `fxRateToBase` (the base currency is EUR); `netCash` is the
  amount (commission included), `ibCommission` the fees, left unknown when
  `ibCommissionCurrency` is neither the trade currency nor EUR (a EUR commission on a foreign
  trade is taken out of `netCash`). Without a rate a non-EUR trade stays in its own currency,
  prefetched before the write transaction. The ticker is resolved like the holding's (ISIN,
  then symbol), so the replay and the holdings agree. A row whose amounts would overflow a
  decimal, here or in the replay (a malformed price, rate or quantity), is skipped with a
  warning rather than stopping the import; the account's progress still moves past it, so it is
  not asked again before a reconnection.
- **History.** The prices of every line the account traded (this import's trades and the stored
  ones, so a backfill that failed earlier is asked again; a complete series is skipped) are
  backfilled, each from its own first trade. For histories longer than a year, Yahoo
  receives the start of the month and can return prices older than five years.
  Picsou keeps only the requested days. Then `ledger/reconstruct.rs` replays the trades into
  the holes of the balance history, up to the day the trades were fetched through (never a later
  day, which could miss its trades), anchored on today's holdings, on every import (not only when the ledger changed, so a failed rebuild
  or a price that arrived since is retried), in a savepoint; a failed reconstruction is rolled
  back and logged. It only fills holes (the cash of a day, below, aside): a trade cancelled after its days were drawn
  leaves them as they are, and a trade keeps the ticker it resolved to at import (an OpenFIGI
  outage then falls back to the IBKR symbol). A day where a held line has no price (a delisted
  or acquired stock) is skipped. Shares transferred in from another broker have no trade, so
  the days before the transfer undervalue the account.
- **Cash.** With the Cash Report section, today's balance includes the account's cash: the
  `endingCash` of the `BASE_SUMMARY` row (every currency, in the base currency; with "Breakout by Day", the row with the latest `toDate`) is stored as the
  account's `cash_balance`, which the valuation adds to the holdings; an account with no
  position is worth its cash. Without the section the cash is not known (`cash_balance` null).
  The cash needs a known EUR base currency: without AccountInformation it is ignored.
- **Cash in the history.** With the Cash Report's "Breakout by Day" option (and its From Date
  and To Date fields), each dated statement the trade history fetches carries one `BASE_SUMMARY`
  row per business day: its `endingCash` is stored in `ibkr_cash_history` (one row per account
  and day, a later statement of the same day replacing it), through the day the trades were
  fetched through. The replay adds to each day it draws the cash of that day, else the last day
  before it with a row (weekends, holidays), on both the value and the invested amount, as
  today's valuation does; before the first row it adds none. The figure is IBKR's own, exchange
  differences on foreign-currency cash included, so nothing is walked back from cash movements
  (those leave 1 to 2% unexplained a year on a real account). A summary covering several days
  (the section without "Breakout by Day") gives one figure for the whole range and is left out,
  with a warning: the history then values the securities only. Days drawn before their cash was
  stored (a history imported before the day-by-day cash was stored, or one whose query gained "Breakout by Day" later,
  reconnected or not) get it once days of cash are stored, the last one later than the last fetch
  from the opening (`ibkr_trade_history.cash_asked_through`), the proof the query breaks it out by
  day now (one day is no proof: without the option, a one-day window still gives one summary row).
  The history is then asked once more from the account's opening; it counts (`cash_from_opening`)
  only if it brought two days of cash or more, and one that did not is asked again only after later
  days of cash are stored, never in a loop. The days are then drawn again with it, once
  (`cash_drawn`): replayed from the sync's holdings, as a price alias rebuild is, written up to the
  day the trades were fetched through, and only over the rows a reconstruction wrote. A sync's point
  of its day and MANUAL rows stay, and a day the replay cannot draw (its price gone) keeps its row,
  with a warning; it is done once, whatever it could draw, but waits while a stored purchase is
  later than the positions (the replay would read it as shares gone; the holes wait too). The days
  before the usual range are fetched apart from it: one IBKR refuses does not stop the last days,
  and is asked again once later days of cash are stored. An account whose first import came after
  V169, or covered a single business day, is asked and drawn once more for nothing, as the stored
  rows do not say whether its cash reaches its opening. A first import draws its days with the cash
  it stores. An account without `dateOpened` cannot be asked again (a warning says so, at each
  sync). A day a held security has no price is not drawn, cash or not; one when everything
  is sold is worth its cash.
- **Date format.** Keep the Flex Query's default `yyyyMMdd` (or `yyyy-MM-dd`); the day-first
  and month-first formats are ambiguous and the trade is skipped.
- **Validated against a live account (2026-12-03),** on a copy of a real database: three and a
  half years imported from the opening in a few minutes, the positions answered in two
  seconds, a second sync asked the last week only; past calendar years answered, an 18-month
  range answered 1023, a range before the opening or ending on a Saturday answered 1003.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Flex Web Service | Read-only token, no gateway/desktop process to run, EOD data fits daily snapshots | Client Portal API (needs a running gateway + daily 2FA re-auth); TWS API (needs TWS/IB Gateway desktop open) |
| JDK DOM parser | Zero new dependency; mirrors the raw-`HttpClient` style of `FinaryApiClient` | `jackson-dataformat-xml` / JAXB (extra dependency for a flat, simple document) |
| Value live in EUR via ticker | Net worth stays correct regardless of the user's IBKR base currency | Trusting IBKR `markPrice`/`positionValueInBase` (base-currency dependent) |
| Store `averageBuyIn` as `costBasisPrice × fxRateToBase` | Best-effort EUR cost basis for the invested/PnL figures | Leaving it null (loses PnL for the common EUR-base case) |

See the [ADR](../decisions/2026-07-19-ibkr-flex-web-service.md) for the full API-choice rationale.

## Gotchas / Pitfalls

- **Base currency requirement (enforced).** `fxRateToBase` converts a position's native
  currency to the user's **IBKR base currency**, not necessarily EUR. `averageBuyIn` (and
  therefore the "invested" and PnL figures) is correct only when the IBKR base currency is
  EUR. **Net worth is unaffected** — it is recomputed live in EUR from tickers, never from
  the stored cost basis or IBKR prices. Since plan 003 (issue B), `IbkrSyncService`
  actively guards this instead of silently trusting it: it reads the account's base
  currency from the Flex statement's optional `AccountInformation` section (`currency`
  attribute — a section the user must enable on the Flex Query alongside Open Positions);
  if present and not `EUR`, the sync **throws `SyncException`** with a message telling the
  user to change the IBKR account's base currency in Account Settings, and **no holdings
  are persisted** for that account. If the statement has no `AccountInformation` section at
  all (not enabled on the query), the base currency is unknown — sync proceeds assuming EUR
  as before, logging one WARN per account per sync so this is visible on day 1. **Owner
  operational note:** choosing EUR as the IBKR account base currency at account opening
  neutralizes this entirely.
- **Positions without Account ID.** The Account ID column of Open Positions is optional on the
  query: a row without it belongs to the `FlexStatement` it sits in, which always names its
  account (`flex::parse_open_positions`). An older parser keyed such rows to an empty id, which
  emptied the real `ibkr_<accountId>` account and created an `ibkr_` account with no number.
  Once every statement account is written in the same transaction, the sync empties that `ibkr_`
  account like a liquidated one (no holding, worth zero from today) so it no longer counts twice;
  it is not deleted, so its history, name and goal links stay and the connection is never at
  stake. While a real account is not written (for example soft-deleted by the user, who kept the
  numberless one), the numberless account is left as it is: restore the real account to move the
  positions. No IBKR account has an empty id.
- **LOT vs SUMMARY rows.** If the Flex Query has lots enabled, IBKR emits both a `SUMMARY`
  row and per-tax-lot `LOT` rows. The service keeps `SUMMARY`/absent and drops `LOT` to
  avoid double counting (`IbkrSyncService.isReportable`).
- **Asset coverage.** `isReportable` allowlists `assetCategory` in `STK` (covers stocks
  *and* ETFs — IBKR has no separate ETF category), `FUND`, `BOND`, `CRYPTO`, or absent
  (case-insensitive). Everything else — options (`OPT`), futures (`FUT`), future options
  (`FOP`), CFDs, warrants, ... — is skipped with a WARN log naming the category and
  symbol, so day-1 real data surfaces any category the allowlist got wrong. This replaced
  an over-long-ticker guard alone, which does **not** catch derivatives: a standard OCC
  option symbol like `"SPY 240119C00470000"` is 19 chars, under the 30-char
  `account_holding.ticker` column limit, so it used to pass through as a mispriced stock
  holding (per-share cost basis with the contract multiplier ignored, live value null).
  The ticker-length guard is still kept as a backstop for whatever slips through the
  allowlist. Cash lines (`assetCategory = CASH`) and zero-quantity positions are skipped
  silently (expected, not a day-1 finding). Equities/ETFs price well (ISIN→ticker→Yahoo);
  instruments without a usable ISIN fall back to the IBKR symbol and may not price — they
  then contribute 0 to the live balance (logged), same graceful degradation as Trade
  Republic. A resolved ticker longer than the `account_holding.ticker` column (30 chars)
  is skipped rather than crashing the whole account's sync; the display name is clipped
  to 100 chars for the same reason.
- **Async statement generation.** `GetStatement` can answer "still generating" (IBKR error
  code 1019); the client polls with backoff (matched on code *and* message text so a code
  change does not turn a transient wait into a hard failure).
- **Token expiry.** Flex tokens live 6h–1y. IBKR answers an expired token with error code
  1012 ("Token has expired.") and a revoked or unknown one with 1015 ("Token is invalid.").
  Both fail the sync with the `SESSION_EXPIRED` code the other connectors use for a session
  only a new login clears, and flip the connection to `REAUTH_REQUIRED`: the member-wide sync
  reports `NeedsReauth`, the Sync All row says to reconnect and opens the IBKR tab, and the tab
  shows "Token refused" with the form to paste a new token and query id
  (`/api/ibkr/connect` sets the status back to `CONNECTED`). The panel blocks token replacement
  and removal while either request is pending, even if the member closes the confirmation
  dialog. Before writing positions or trades, the sync locks the same credentials
  generation it used to request the statement. A disconnect removes the connection.
  A reconnect or refusal advances the generation and invalidates outstanding replies,
  even from the same token. Other failures set `ERROR` unless a refusal is already
  recorded. Only a reconnect or a successful sync started after that refusal can clear
  the prompt. After rollback, `connection::mark_error` checks the generation and writes
  the status independently. If that write fails, the API reports the refusal
  while the stored status may stay stale until the next sync.
  A token refusal during the background trade-history import stops that import and is
  logged. The next positions sync reports it.
- **`GetStatement` `q` parameter.** Uses the **reference code** returned by `SendRequest`
  (not the query id). Confirmed against a live statement on 2026-07-21.

## Tests

- `IbkrFlexClientTest` — XML parser against a realistic fixture (exact IBKR attribute
  names, SUMMARY/LOT distinction, empty statement)
- `IbkrSyncServiceTest` — mapping: cost-basis → base-currency conversion, LOT filtering,
  "not connected" error, error-status persistence, derivative asset-category filtering,
  zero-net-quantity positions
- `HoldingDedupTest` — VWAP merge (shared with TR/Bourso), including the sign-aware
  cases IBKR can trigger (opposite-sign netting, netting to exactly zero)

## Links

- Related ADR: [Flex Web Service for IBKR](../decisions/2026-07-19-ibkr-flex-web-service.md)
- IBKR Flex attribute reference: [csingley/ibflex](https://github.com/csingley/ibflex)
- **Frontend:** `IbkrPanel.tsx` is the single source of truth for the IBKR connection UI — shared between the Sync page tab (`IbkrTab` = one-line re-export) and the Add account modal (step `'ibkr'`). `sync.ibkr.*` keys in fr/en/de/es, `addAccount.desc.ibkr` in all four locales. Verified by typecheck, ESLint, `IbkrTab.test.tsx`, `AddAccountModal.test.tsx` (IBKR wizard flow), and a Playwright spec (`e2e/ibkr-add-account.spec.ts`).
- **Deliberately skipped:** the `SetupService.INTEGRATIONS` / `IntegrationsService` registry
  entry (`"ibkr"`). The Sync-page tab is not gated on it (like the TR/Finary tabs), and
  adding it would surface an unlabeled toggle in the setup wizard.
- **Validated against a live IBKR account (2026-07-21).** Full flow exercised on a real
  Flex statement (dev instance, real credentials): `SendRequest` → reference code →
  `GetStatement` returned the statement on the first poll; parsed 1 open position
  (fractional `STK` share) into one `ibkr_<accountId>` account. `AccountInformation`
  was present with `currency="EUR"`, so the base-currency guard took its happy path
  (no WARN). Cost basis matched (`invested = quantity × averageBuyIn` to the cent),
  live EUR valuation resolved via Yahoo, the daily `balance_snapshot` row was written,
  and an immediate re-sync was idempotent (same account row, still one holding, no
  duplicate snapshot thanks to the `(account_id, date)` unique constraint). Not yet
  observed live: the 1019 "still generating" poll path (fixture-tested only). Token
  expiry (1012) was seen in production on 2026-12-20, before it was mapped to
  `REAUTH_REQUIRED`.
