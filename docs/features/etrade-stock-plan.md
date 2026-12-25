# Feature: E*TRADE stock-plan sync

> Last updated: 2026-12-24

## Context

Members who hold employer stock through E*TRADE's Morgan Stanley at Work stock-plan
account (ESPP and dividend-reinvestment lots) could not see those holdings in Picsou. The
official E*TRADE developer API lists only retail brokerage accounts, not the stock-plan
account, and its OAuth token expires at midnight US Eastern time. Picsou therefore reads
the stock-plan site through a remote-browser sidecar with the smallest session it can
keep.

## How it works

### Login: a plain Firefox, and only one cookie kept

The participant signs in to `https://us.etrade.com/etx/sp/stockplan` in a plain Firefox
shown through VNC (`services/etrade-auth`). E*TRADE refuses the login when the browser has
remote debugging attached, so the sidecar uses the shared remote-browser machinery with no
automation protocol. After the stock-plan page opens, the sidecar reads the Firefox
profile, keeps **only the `SMSESSION` cookie** from E*TRADE domains (on a live account that
cookie alone opened the page and both JSON endpoints), verifies the session through the
account-list endpoint, hands back `{"cookies":[...]}`, stops Firefox and deletes the
profile. No password, trusted-device cookie, `ETSESSION`, analytics cookie or page token is
stored.

The sidecar keeps no profile between logins: `POST /remote/reconcile` is always called with
an empty keep list, every start deletes any stale profile first, and the profile is deleted
when a login ends for any reason (success, cancel, failure, expiry or shutdown). The login
dialog accepts the standard `POST /remote/start`, `GET /remote/status/{id}`,
`POST /remote/cancel/{id}`, `POST /remote/forget` and `WS /remote/view/{id}` routes, all
behind `X-Picsou-Sidecar-Key`.

### Reading holdings

`POST /accounts` takes the stored `sessionState` and calls, over `httpx` with redirects
disabled and only E*TRADE hosts:

1. `GET /etx/sp/stockplan`, parsing the per-session `pageConfig['uaa_vt']` value as the
   `stk1` header (never stored; fetched fresh on every sync).
2. `GET /webapisp/stockplan/base/getSPAccountList.json` for the plan accounts.
3. `POST /webapisp/stockplan/mspp/sppHoldPlanDetails.json` per account for the active
   ESPP (`espp.list`) and DRIP (`gsps.list`) lots.

Lots are filtered to `isHistorical == 0`, zero-share lots are dropped, and lots of the
same ticker are merged with a quantity-weighted USD cost. Any other holding class (RS,
PS, options, SARs, PSE, cash, OSPC) makes the snapshot fail with `PORTFOLIO_INCOMPLETE`
rather than silently understating the account. The sidecar returns one `BROKERAGE`
account per plan account with `externalId`, `name`, `currency: "USD"`, the merged
positions (`symbol`, `label`, `quantity`, `buyingPriceUsd`, `quoteCurrency`) and `lots`:
one entry per active lot (`externalId`, `symbol`, `acquiredDate`, `quantity`,
`buyingPriceUsd`, `source`). The lot date is E*TRADE's `planDate` (for ESPP the purchase
date, for DRIP the reinvestment date); `externalId` comes from the lot's `planId`.

The backend prefixes `externalId` with `etrade_`, keeps the account and its transactions in
USD, converts average cost to EUR through the shared price service (unknown when no USD rate
is available), values the account from the live Yahoo/CoinGecko EUR price path, and writes
the daily snapshot in EUR. Tickers are used as-is; no ISIN conversion is involved.

### Purchase history

Each active lot is also stored as a budget-neutral USD `BUY` transaction
(`external_id = etrade_lot_<lotId>`, dated `acquiredDate`, quantity `sharesObtained`,
unit price `price`) in the same commit as the holdings. The purchase row is never rewritten:
a partial or full exit keeps its `BUY` and maintains one `SELL` row
(`etrade_sale_<lotId>`) for the missing quantity, dated when the reduction was first seen.
Its proceeds are unknown (no price, amount zero), so realized P&L leaves it out instead of
booking a full-cost loss. A lot that disappears keeps its purchase history and stays
anchored to today's holdings through that sale, even though E*TRADE does not expose the
real sale date.

A plan account no longer returned by a complete account list is closed at zero, with its
holdings cleared and its history kept. An empty account list is a valid empty portfolio.
A new, non-empty holding class still fails the whole snapshot with `PORTFOLIO_INCOMPLETE`.

After the commit, the sync backfills daily prices for the held tickers from their first
lot date, then calls the shared securities replay (`ledger::reconstruct`) on the plan's
account. The replay walks the lots from the earliest purchase through yesterday using
historical prices, so the wealth curve shows the position growing over time instead of
starting at the first sync; today's point remains the live sync snapshot. Only E*TRADE
`BROKERAGE` accounts (`etrade_` prefix) take part in the securities replay, alongside the
existing PEA/CTO accounts.

Limitations:
- E*TRADE only returns active lots: shares sold before the first sync, and exact sale
  dates or proceeds for later sales, are not available. A lot that disappears or shrinks
  between syncs is treated as sold on the next sync date, with unknown proceeds.
- The stock-plan session can end quickly (a local check asked to reconnect on a later
  sync); there is no automatic relogin, so the member signs in again from the panel.
- A lot whose acquisition date or unit price changes after its first import fails the
  sync with `INVALID_DATA` rather than rewriting its purchase history.
- `planDate` is trusted as the acquisition date and `sharesObtained` (including blocked
  shares) as the purchased quantity.
- The ledger and account are in USD; the dashboard and snapshots value them in EUR. The
  holding's average cost is converted at the current rate, and historical daily FX rates
  are not applied.
- The curve can only be drawn back as far as the historical price series available for
  each ticker; a missing price day is skipped by the replay.

### Flow

```
Member -> remote logs in at us.etrade.com in a plain Firefox (VNC)
       -> only SMSESSION cookie is captured, profile deleted
       -> backend stores encrypted session; queues sync
       -> sidecar fetches page token, account list, holdings
       -> backend merges lots per ticker, converts USD cost, values from live prices
       -> one BROKERAGE account per plan account, plus one dated BUY per active lot
       -> backfill historical prices, replay the lots into past snapshots
```

### Failure handling

- A redirect to the login page, 401 or 403 from the page or JSON endpoints → `SESSION_EXPIRED`
  (401 from `/accounts`), the session becomes inactive and the panel asks to reconnect.
- `AUTH_ATTEMPT_EXPIRED`, `PORTFOLIO_INCOMPLETE`, `UPSTREAM_FORMAT_CHANGED`, `INVALID_DATA`,
  `UPSTREAM_UNAVAILABLE` and `INTERNAL_ERROR` follow the shared sidecar error contract; the
  previous holdings and snapshot stay untouched on a failed sync.
- No automatic relogin exists; there are no stored credentials.

### Key files

- `services/etrade-auth/main.py` — `/accounts` contract, active lot parsing (dates and ids included) and aggregation
- `services/etrade-auth/session.py` — cookie filter, `stk1` discovery, stock-plan HTTP calls
- `services/etrade-auth/remote.py` — stock-plan URL check, session check, profile deletion
- `services/etrade-auth/Dockerfile`, `firefox-policies.json` — plain Firefox + VNC image,
  allow-list restricted to `etrade.com`
- `backend-rs/src/connectors/etrade/` — routes, remote-login bookkeeping, sync strategy and
  EUR valuation
- `backend-rs/src/connectors/sidecar/remote_view.rs` — shared VNC WebSocket relay
- `backend-rs/migrations/V182__etrade_sidecar_session.sql` and
  `backend-rs/src/db/sqlite/migrations/V29__etrade_sidecar_session.sql` — ETRADE bank/error
  codes in `sidecar_session`
- `frontend/src/components/sync/EtradePanel.tsx` — remote login + sync panel
- `frontend/src/components/sync/SidecarSessionPanel.tsx` — shared session UI

### Security / least privilege

- Only `SMSESSION` is kept. The `stk1` page token and all other cookies are discarded.
- The Firefox profile is deleted immediately after the session is captured; no
  trusted-device cookie survives between logins.
- The sidecar only calls the page, account-list and holdings endpoints; there is no
  generic proxy route and no order/election endpoint.
- The sidecar is internal, requires `X-Picsou-Sidecar-Key`, runs non-root with dropped
  capabilities and no-new-privileges, sits on its own internal API network in Compose (with a
  restricted-egress NetworkPolicy in Helm, like the other remote-browser sidecars), and the
  backend stores the session encrypted with `CryptoEncryption`.
- See [the decision](../decisions/2026-12-24-etrade-stock-plan-sidecar.md).

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Plain Firefox + VNC for login | E*TRADE refuses a login from a browser with remote debugging attached; a plain Firefox passes with its own MFA | Camoufox/Playwright, stored password / automatic relogin |
| Keep only `SMSESSION` | Verified live: this single cookie opens the stock-plan page and both JSON endpoints | Keeping every etrade.com cookie (analytics, Adobe, Akamai, extra session cookies) |
| Fetch the page token each sync | The `stk1` header is short-lived and derived from the page; never persisted | Storing `uaa_vt`/`stk1` with the session |
| Delete the Firefox profile after login | No trusted-device or long-lived browser state remains on the sidecar volume | Keeping profiles between logins to skip MFA |
| Fail on unsupported holding classes | Never silently omit options, RSUs, cash or other plan holdings | Ignoring non-ESPP/DRIP buckets |
| Value through the shared price service | Reuses Yahoo quotes, EUR conversion and fallback rules | Asking the sidecar for a second quote source |

## Gotchas / Pitfalls

- E*TRADE's OAuth API is **not** used: it does not expose the stock-plan accounts, and its
  access token expires at midnight US Eastern with no refresh token.
- The stock-plan page token `stk1` is extracted from `pageConfig['uaa_vt']`; changing that
  page shape returns `UPSTREAM_FORMAT_CHANGED`.
- `sharesObtained` includes blocked shares and is the quantity used; `sellableShares` and
  `blockedQty` are subsets and must not replace it.
- Cost basis is `price` per lot (USD); if no USD→EUR rate is available the average cost is
  stored as unknown rather than as unconverted dollars.
- The sidecar's `complete` hook only returns `Done` after the account-list endpoint
  succeeds, so a half-logged-in page never becomes a stored session.

## Tests

- `services/etrade-auth/test_main.py` — synthetic stock-plan JSON, lot merging, dated lot
  contract, malformed/duplicate lot rejection, unsupported classes, session errors, format
  changes and upstream faults
- `services/etrade-auth/test_remote.py` — remote login detection, single-cookie capture,
  profile deletion on success/cancel/failure/expiry/close and fresh starts, session-check
  retries, logs without secrets, routes behind the key
- `services/etrade-auth/test_firefox_profile.py` / `test_firefox_policy.py` — cookie filter,
  URL detection and Firefox allow-list
- `backend-rs/tests/integration/connectors/etrade.rs` — remote login through the API,
  encrypted session, holdings + EUR valuation + snapshot, dated lot transactions +
  replayed balance history, partial and disappeared-lot sales, empty/closed plans,
  changed-lot rejection, expiry, member scoping, profile cleanup on disconnect

## Links

- Decision: [2026-12-24 — E*TRADE stock plan through a remote-browser sidecar](../decisions/2026-12-24-etrade-stock-plan-sidecar.md)
- Shared remote-browser code: [services/base/picsou_sidecar/remote_browser](../../services/base/picsou_sidecar/remote_browser)
- Similar precedent: [AMEX sidecar](./amex-sidecar.md)
