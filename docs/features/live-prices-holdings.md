# Feature: Live Prices in Holdings

> Last updated: 2026-12-24

## Context

Holdings (PEA, Compte-Titres, Crypto) display prices that are only updated during a full sync. When a user navigates to an account detail page, the displayed prices may be stale — sometimes hours old. The backend already exposes `GET /api/prices?tickers=...` via `PriceController` which refreshes the cache and returns live EUR prices. This feature integrates those live prices into the holdings table on page navigation, and propagates live portfolio values (with PnL) to Goals progress, Dashboard distribution, and the AccountDetail balance card.

## How it works

The frontend fetches holdings and live prices in parallel, then merges them client-side. The backend also computes live values server-side for Goals and Dashboard.

[Groupama PEE](groupama-epargne-salariale.md) funds use their last imported EUR
valuation. The portfolio, account table and details exclude internal `GES-`
codes from price, history and security lookups. The total is a private amount
and follows the member's hide-amounts setting.

### Frontend data flow (holdings table)

```
User navigates to account detail
        |
        v
useHoldingsWithLivePrices(id)
        |
        +-- GET /api/accounts/{id}/holdings  (DB prices, may be stale)
        |
        +-- GET /api/accounts/{id}  (account type, from the useAccount cache)
        |
        +-- GET /api/prices?tickers=IWDA.AS,AAPL  (live prices; skipped for CRYPTO accounts)
        |
        v
Merge: override currentPrice with live price
Recalculate: currentValueEur, pnlEur, pnlPercent
        |
        v
HoldingsTable renders with live prices
```

If the prices API fails, the hook keeps the backend response. For Bourse Direct
holdings that response can include the last reconciled broker valuation in EUR,
even when Yahoo cannot resolve the native quote.

The two failure modes are deliberately not symmetric. `usePortfolio` fetches
holdings per account in a `Promise.all`, and a rejected holdings call fails the
whole query: the Accounts page's `PositionsCard` renders `ErrorState` with
`formatApiError` and a retry. Swallowing it per account (the previous
`catch { return [] }`) silently dropped that account from the portfolio total,
allocation and P&L, with a "no holdings" empty state as the only hint.

### Live-price recompute formula (single source of truth)

Both `usePortfolio` (portfolio view across all accounts) and `useHoldingsWithLivePrices` (single account holdings table) share a single helper, `recomputeWithLivePrice`, in `frontend/src/features/accounts/hooks.ts`:

```
costBasisEur    = backend costBasisEur         (null if the basis is unknown)
currentValueEur = quantity * livePrice
pnlEur          = currentValueEur - costBasisEur
pnlPercent      = pnlEur / costBasisEur * 100  (null if costBasisEur == 0)
```

The backend cost basis is retained because a broker can provide an authoritative
EUR P&L for a foreign-currency position. Reconstructing it from a native price
would introduce FX errors. Value and P&L are recomputed from the same
`livePrice` snapshot, so the header badge (`pnlPercent`), Gain/Loss display
(`pnlEur`), and total value (`currentValueEur`) cannot drift out of sync.

The previous implementation in `usePortfolio` updated only `valueEur`/`pnlEur` via delta-add (`l.pnlEur + (newVal - oldVal)`) and left `pnlPercent` at the backend's stored ratio, producing badge-vs-display incoherence on every live-price refresh.

### Frontend data flow (AccountDetail balance)

The balance card renders `account.currentBalanceEur`. The backend owns that
aggregate so cash, live EUR prices and the all-or-nothing Bourse Direct fallback
are applied once rather than reconstructed differently in each frontend view:

```
displayBalance = account.currentBalanceEur
```

### Backend data flow (Goals & Dashboard)

The backend computes live balance via `AccountService.liveBalanceEur()`:

```
AccountService.liveBalanceEur(account)
        |
        +-- Load holdings for account
        |
        +-- If no holdings: return stored balance converted to EUR
        |
        +-- If holdings: for each holding:
        |       +-- priceService.getPriceEur(ticker)  (live cache, 15-min TTL — EUR-denominated)
        |       +-- if no live price: never multiply an unqualified native quote as EUR
        |       +-- accumulate qty * livePrice
        |
        v
Return live portfolio value in EUR
```

For a provider-valued account (`providers::PROVIDER_VALUED`: Bourse Direct,
BoursoBank, BNP Paribas, Hello bank!, Fortuneo and the employee savings plans;
synced CORUM and Yomoni life contracts that state their own cost keep their total),
if any position lacks a live EUR price, the method starts from the last complete
broker account total instead of a partial `cash + priced symbols` sum, and moves
it by how far each quoted position has gone from the broker's EUR value for it
(`quantity x quote - provider_value_eur`). The account follows the market between
syncs, and keeps everything the total holds that no line reports: the sync's
rounding gap, an idle cash pocket, a typed statement. With no quote it is the
total to the cent; a manual account keeps the total. `HoldingResponse` follows the same rule per
position: Yahoo EUR value when available, otherwise the broker's reconciled EUR
value. `currentPrice` remains tagged with its explicit `quoteCurrency`.

Used by:
- `GoalService.toProgressResponse()` — sums `liveBalanceEur()` across linked accounts for `currentTotal`
- `DashboardService.buildDistribution()` — uses live values from pre-loaded `holdingsByAccount` map for distribution percentages
- `DashboardService.getDashboard()` — already computed live total/invested inline (pre-dates `liveBalanceEur()`)

### Historical net-worth chart (`HistoryService.buildHistory`)

For each past date, both `total` and `invested` are read from `balance_snapshot` and forward-filled per account from the latest row on or before that date. Loans contribute their negative balance to `total` and zero to `invested`. Today's point is replaced with live values from `liveBalanceEur()` and `calculateInvestedAmount()` so intraday changes are visible immediately. The `invested_amount` column (added in V18, `NOT NULL`) is written by both the daily scheduler and every sync path via `AccountService.upsertSnapshot`.

### Key files

- `frontend/src/features/accounts/api.ts` — `prices(tickers)` API function
- `frontend/src/features/accounts/hooks.ts` — `useHoldingsWithLivePrices(id)` hook
- `frontend/src/pages/accounts/AccountDetailPage.tsx` — uses the hook; `displayBalance` for holding accounts
- `AccountService.java` — `liveBalanceEur()` method
- `backend-rs/src/wealth/goals/` — uses `liveBalanceEur()` in `toProgressResponse()`
- `backend-rs/src/accounts/dashboard.rs` — `buildDistribution()` uses live values from `holdingsByAccount`

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Two separate API calls (holdings + prices) | Prices API is reusable and navigation can refresh a cached backend value | A dedicated enriched-holdings endpoint |
| Client-side merge | Refreshes the existing currency-explicit `HoldingResponse` without another domain DTO | New dedicated endpoint returning enriched holdings |
| Graceful degradation on price failure | Better UX than showing errors for non-critical price data | Throwing error / blocking page render |
| Holdings failure propagates instead | A missing *price* leaves the position visible with a stale value; a missing *holdings* response removes the position from every total | Returning `[]` for the failed account |

## Gotchas / Pitfalls

- **A CRYPTO account never takes a `/api/prices` quote**: `GET /api/prices` is keyed by bare ticker and sends a symbol CoinGecko does not map to Yahoo Finance, so a Finary wallet's 10 REG (RealToken, 10 EUR) came back at Regency Centers' share price and showed as 600 EUR. The holdings endpoint already prices a CRYPTO account crypto-only (`AccountService.quotesFor`), so both `useHoldingsWithLivePrices` and `usePortfolio` keep that value. A stock with the same ticker in another account still takes the live quote.
- **`usePortfolio` has no cash line**: it lists holdings and euro funds only. Its "Euros" line added up the current and savings accounts the Accounts page lists right above the positions, so the same money appeared twice on one screen; it also had no single account, so a sync of any of them had to be traced back through a list of ids to refresh the history. The euro fund of a PER or a synced assurance vie stays a line of its own: it is part of an investment account's value, not a bank balance.
- **Prices are not persisted**: Live prices are only used for display. The DB `current_price` in `account_holding` is not updated — that still happens during sync.
- **`useAccountHoldings` still exists**: The old hook is kept for the `usePortfolio` hook which fetches holdings for all accounts (portfolio view). Switching it to live prices would trigger many price API calls at once.
- **Refresh cadence**: Prices refresh on navigation, every 2 minutes while a holdings or portfolio screen stays mounted (`refetchInterval`), and when the app comes back to the foreground if their 2 min `staleTime` has elapsed. The dashboard summary and P&L (5 min), account lists (1 min), and account detail/positions (2 min) queries also refetch on that foreground return, gated by their stale times; fresh data is not fetched again. Focus refetching stays opt-in per query because the global default is off, so unrelated queries and form drafts are not refetched by focus. If a dashboard refresh fails, the page keeps the last figures and open forms mounted and offers a retry.
- **Yahoo Finance is unofficial**: See [price-service.md](./price-service.md) gotchas. A stored quote is displayed only with its explicit `quoteCurrency`; it is never multiplied as EUR when that currency is unknown.
- **Brokers and aggregators write an EUR fallback**: `provider_value_eur` is accepted from a broker/aggregator that quotes in EUR — Bourse Direct, Fortuneo, BoursoBank and BNP Paribas as part of a fully reconciled snapshot, Trade Republic because its portfolio stream is EUR-denominated, Finary from `display_current_value` once its display currency is proven EUR. Connectors that expose native-currency values without an explicit `quoteCurrency` still return `null`.
- **`liveBalanceEur()` falls back per holding**: when Yahoo has no live price, the holding is valued at `provider_value_eur` before being dropped. Dropping it is the last resort, and it is what makes the dashboard P&L wrong (see the asymmetry gotcha below).
- **Value and invested must cover the same holdings**: `liveBalanceEur` may drop an unpriced holding, but `DashboardService` and `AccountService.calculateInvestedAmount` still count its full cost basis. Any holding dropped from the value side while its cost basis remains understates P&L by exactly that cost basis (GH issue #76). The `provider_value_eur` fallback closes this for the connectors that report it; a connector that populates neither can still hit it.
- **`AccountService.toResponse()` computes a live balance**: for a provider-valued broker it starts from the complete stored broker total if even one Yahoo price is unavailable, moved by the quoted positions' change from the broker's line values; the bare total would freeze the account at its last sync.
- **`liveBalanceEur()` triggers price lookups**: Each call fetches holdings then queries `PriceService` per ticker. Don't call in tight loops. The Dashboard pre-loads holdings into a map to avoid N+1; Goals calls it per-account in the goal's account list (typically small).
- **The account detail page does not re-sum holdings**: it displays the backend's `currentBalanceEur`, avoiding disagreement with cash and broker fallback rules.

## Tests

- `AccountServiceTest.liveBalanceEur_usesBrokerPositionValue_whenLivePriceIsUnavailable`
- `hooks.test.tsx` covers a crypto token and a stock sharing the `REG` symbol, in both `useHoldingsWithLivePrices` and `usePortfolio`
- `hooks.test.tsx` checks that `usePortfolio` adds no line for current or savings accounts, and that a PER's lines add up to its own total
- `frontend/src/features/foreground-refresh.test.tsx` covers the `visibilitychange` refetch of the dashboard, account and holdings queries, the fresh-data no-op, and an unrelated form draft left untouched
- `DashboardPage.test.tsx` checks that an open account draft survives a failed refresh and a manual retry.
- Manual: navigate to a PEA/CT account, verify `/api/prices` call in network tab and live prices in table
- Manual: navigate to a Crypto account, verify no `/api/prices` call
- Manual: navigate to a checking/savings account, verify no `/api/prices` call

## Links

- Related feature: [Price Service](./price-service.md)
- Related ADR: [Ports and adapters](../decisions/2026-01-01-ports-and-adapters.md)
