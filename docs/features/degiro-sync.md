# Feature: DEGIRO sync

> Last updated: 2026-12-22
> Status: ✅ **Active — validated end-to-end against a live DEGIRO account**
> (login incl. TOTP, portfolio sync, holdings resolution). Wired into both
> the DEGIRO tab in `SyncPage` and the unified "Add account" modal
> (`AddAccountModal` → `DegiroPanel`, mirroring `BourseDirectPanel`).
> `degiro-auth` runs as a service of `docker/docker-compose.yml`.
> See "Known limitations" below for the couple of things still worth
> double-checking, and "Fixed during live testing" for what a first real
> account run actually caught.

## Context

DEGIRO is a compte-titres-only broker (no PEA envelope in France) with no
official public API. Picsou imports its valuation and open positions through
`services/degiro-auth`, an isolated FastAPI sidecar that speaks DEGIRO's
unofficial, reverse-engineered trading API — the same pattern already used for
Trade Republic and Bourse Direct.

## How it works

### Architecture

```text
Client → DegiroController → DegiroSyncService
      → DegiroAdapter → degiro-auth (FastAPI, httpx — no browser needed) → trader.degiro.nl
```

Unlike `tr-auth`/`bourse-direct-auth`, `degiro-auth` does **not** use
Playwright: DEGIRO's undocumented API is JSON-over-HTTPS with a session
cookie, closer in shape to BoursoBank's `httpx`-only sidecar than to a
browser-automation one.

### Auth flow

1. `POST /api/degiro/auth/initiate {username, password}` → sidecar attempts
   `POST /login/secure/login`. If DEGIRO requires TOTP (the common case),
   responds `{totpRequired: true, processId}`.
2. `POST /api/degiro/auth/complete {processId, code}` → sidecar retries with
   `POST /login/secure/login/totp` plus the 6-digit code, then
   `GET /pa/secure/client` to resolve `intAccount`. Returns an opaque
   `{sessionId, intAccount}` blob, which the backend encrypts in
   `degiro_session.session_blob` without inspecting its contents.
   The sidecar does: both values end up in the portfolio URL path, so
   `/portfolio` coerces `intAccount` to an `int` and only accepts a `sessionId`
   made of characters that stay inside a path segment (no `/ ? # % ; @`);
   anything else is a 400.

An account without an authenticator is approved in the DEGIRO app instead (#1042). Statuses, token and
pace come from DEGIRO's own login page:

- `/login/secure/login` answers HTTP 202 without a session cookie, with `status` 12, `statusText`
  `inAppTOTPNeeded` and an `inAppToken`. `/initiate` returns `{totpRequired: false, approvalRequired: true,
  processId}`.
- `/complete {processId}`, without a code, then posts the credentials and that token to
  `/login/secure/login/in-app` every 5 seconds, for two minutes at most. `inAppTOTPDeclined` and
  `inAppTOTPInvalid` end the wait; an HTTP 200 carries the session; anything else, an outage included,
  means "not yet".
- The panel shows "approve in the app" while that request is open. When the phone drops it, the panel
  polls the session status (`use-lost-confirmation.ts`), because the backend finishes the login on its own,
  then runs `POST /api/degiro/sync`: the session is stored before the first import ends.
- The token opens the session once approved, so it is never logged. Asking for an SMS code instead, as the
  page offers, is not supported.

### Scheduled portfolio reads

The [daily job](scheduler-catch-up.md), optional startup sync and full member
sync call `/portfolio` once for an active session. They never call `/initiate`
or `/complete`. Earlier testing found sessions could expire after about
30 minutes of inactivity. A scheduled slot can therefore arrive too late.
The saved session contains an account number and a session id. It provides
neither a renewal token nor an expiry time. Picsou cannot schedule a refresh
from that historical observation. It stores no password or TOTP secret and
does not send requests between imports to keep the session alive.

An explicit session expiry sets `REAUTH_REQUIRED`. Further runs skip the
portfolio until the member signs in again. A temporary outage leaves the
session active and the last successful import intact. The status update
checks the member and the encrypted blob used for the read. The account
write shares that transaction so a late response from a previous login
cannot overwrite the new portfolio or invalidate the new session.

The scheduled path has synthetic coverage on both database engines. The
live observations below concern the interactive flow.

### Sync scope (v1)

Account valuation (all non-zero cash pockets converted to EUR) + open positions
only — one `Account` (`type = COMPTE_TITRES`, `provider = "DEGIRO"`, fixed
`externalAccountId = "degiro-portfolio"`, one per member) and its
`AccountHolding` rows. Order and transaction history are deliberately out of
scope, same exclusion Bourse Direct made — a user who wants historical trades
can backfill them through the generic CSV importer ([csv-transaction-import.md](csv-transaction-import.md))
using DEGIRO's own transaction export.

Multi-currency portfolios are converted to EUR during sync: `native_sidecars/degiro.rs`
preserves each product's trading `currency` (including case-sensitive `GBp`) and
emits all non-zero `cashFunds` pockets in `cashBalances` alongside `cashEur`;
`connectors/degiro/mod.rs` prefetches required FX rates via `PriceRead` before
opening the DB transaction, converts cash pockets and position `buyingPrice` /
`currentPrice` to EUR (handling `GBp`/`GBX` as `GBP / 100`), sets
`quote_currency = "EUR"`, and fails the sync without writing if any rate is
unavailable. Legacy payloads omitting `currency` or `cashBalances` fall back to
`EUR` and `cashEur`.

Position ISIN resolution reuses the existing `OpenFigiIsinConverter` pipeline
(shared with manual transactions, CSV import, Bourso) — the sidecar resolves
DEGIRO's internal `productId` to an ISIN via
`POST /product_search/secure/v5/products/info` before Java ever sees the
position. Holdings that resolve to the same ticker are merged with
`HoldingDedup.vwapMerge` (shared with Bourso/IBKR/TR).

### Key files

- `services/degiro-auth/main.py` — FastAPI sidecar: `/initiate`, `/complete`, `/portfolio`, `/health`
- `services/degiro-auth/portfolio_parser.py` — dependency-free parsing of DEGIRO's
  `{"value": [{"name", "value"}, ...]}` row shape, unit-tested in isolation
  (mirrors `services/bourse-direct-auth/portfolio_parser.py`)
- `backend-rs/src/connectors/degiro/mod.rs` — authentication, session checks and portfolio import
- `backend-rs/src/sync/member_sync.rs` — scheduled and full member sync
- `backend-rs/migrations/V71__degiro_session.sql`
- `frontend/src/pages/sync/DegiroTab.tsx` — the DEGIRO tab in `SyncPage`
- `frontend/src/components/sync/DegiroPanel.tsx` — uses the shared connector controls in both the tab and the wizard. The submit button requires all six TOTP digits.
- `frontend/src/components/shared/AddAccountModal.tsx` — `degiro` wizard step, renders `DegiroPanel`
- `frontend/src/features/sync/{api,hooks}.ts` — `degiroApi`, `useDegiroSessionStatus` etc.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| `httpx`-only sidecar, no Playwright | DEGIRO's unofficial API is plain JSON-over-HTTPS; no browser fingerprinting known to be required | Playwright, matching TR/Bourse Direct |
| Session-only storage, no stored TOTP secret | See [ADR](../decisions/2026-08-05-degiro-session-only-no-stored-totp.md) | Storing the TOTP secret for unattended daily sync |
| [Scheduled portfolio read](../decisions/2026-12-14-scheduled-sidecars.md) | Reuse an active session without prompting for a code | Keeping the session alive with extra requests |
| Single fixed-ID account per member | DEGIRO's unofficial API exposes one portfolio per login | Per-sub-account modeling (not exposed by the API used here) |
| Sidecar resolves ISIN before Java sees positions | Reuses the sidecar-owns-provider-quirks pattern; Java stays a typed contract | Passing raw `productId` to Java and resolving there |
| Shared `APP_SIDECAR_API_KEY` on every route except `/health`, checked before routing; missing key refuses startup | Same contract as every `*-auth` sidecar, see [docker-deployment.md](./docker-deployment.md#sidecar-shared-secret--app_sidecar_api_key) | Trusting the Compose network alone |

## Known limitations

- **The daily snapshot is taken after the holdings are replaced.** The 3-arg `AccountService.upsertSnapshot` derives the day's `investedAmount` from the holdings in the table; taken before `deleteByAccountId` + re-insert it costed today's snapshot with the previous sync's positions. Same rule in `TradeRepublicSyncService`.
This integration has had a first live smoke test (login, TOTP, portfolio
fetch, account/holding upsert all completed successfully), which confirmed the
overall design but surfaced real DEGIRO API quirks the original
public-reference-based guesses got wrong or missed entirely:

**Confirmed during live testing:**

- **DEGIRO's `portfolio.value` rows are not all real instruments.** A cash
  sub-position (`id: "FLATEX_EUR"`, the EUR balance held at DEGIRO's partner
  bank Flatex) is mixed in among real security rows. `parse_raw_positions`
  now filters to numeric product ids only (`is_real_product_id`) — DEGIRO's
  `cashFunds` rows already carry that balance, so including it as a
  "position" would have double-counted cash as a phantom holding. This one
  bad id previously crashed `_fetch_product_info` for the **entire** batch
  (a single `int(pid)` call outside a try/except), silently losing ISIN/name
  resolution for every position in the sync, not just the cash row — now
  handled per-item so one bad id costs only that id.
- **DEGIRO's product-info endpoint returns the literal string `"NULL"`** for
  a missing `isin`/`symbol` field on at least one real observed instrument,
  rather than omitting the key or returning JSON `null`. `sanitize_product_info`
  now treats `"NULL"` (any case) and blank strings as absent.
- **Product info has no `breakEvenPrice` field at all** — a real captured
  response (ETF and stock entries) confirmed the field set is `id`, `name`,
  `isin`, `symbol`, `contractSize`, `productType(Id)`, `tradable`, `category`,
  `currency`, `active`, `exchangeId`, `onlyEodPrices`, order types, `closePrice`
  + `closePriceDate`, `isShortable`, `feedQuality`, `vwdId`/`vwdModuleId` — no
  average-cost field anywhere. Average cost (`breakEvenPrice`) actually lives
  on the **portfolio row itself** (`parse_raw_positions` now reads it from
  there), and current price now prefers product info's `closePrice` over the
  portfolio row's own `price` field, which is closer to DEGIRO's own notion of
  a reference price for `onlyEodPrices`-flagged instruments.
- **The actual root cause of every "NULL" ticker/name seen in testing, found
  after the two fixes above still didn't clear it**: `_fetch_product_info`
  keyed its returned map by `int(pid)`, while `build_positions` (and
  `parse_raw_positions`, which produces `productId`) always deals in strings —
  JSON object keys are strings, and DEGIRO's response itself confirmed
  perfectly clean data (valid ISIN, symbol `IB01`, `closePrice` 121.36) for
  the exact holding that still showed up as `ticker=NULL, name=15690087` in
  Postgres. The int/string mismatch meant `products.get(p["productId"])`
  *always* missed, regardless of how good the upstream response was — a type
  bug in the sidecar's own glue code, not a DEGIRO quirk. Root-caused by
  correlating exact sidecar-restart and Java-persist timestamps with a direct
  Postgres query, which also ruled out stale pre-fix holdings surviving a
  resync (`DegiroSyncService` deletes all holdings before reinserting, so a
  holding's `last_synced_at` matching the fresh sync's timestamp proves it
  came from *that* run). Fixed by extracting the map-building step into a pure,
  unit-tested `build_product_info_map()` in `portfolio_parser.py` instead of
  leaving it inline in `main.py`, with an end-to-end regression test
  reproducing this exact case.
- **`Account.currentBalance` was set to cash only, not cash + positions.**
  Confirmed live: the dashboard total matched exactly the sum of position
  values and silently excluded the cash sitting in the account (~1,700€ on
  the test account) — Bourse Direct's `balanceEur`/`cashBalance` split showed
  this was wrong: `currentBalance` must be the *total* account value.
  `DegiroSyncService.upsertAccount` now computes
  `totalValueEur = cashEur + Σ(quantity × currentPrice)` and sets
  `Account.currentBalance` to that total while `Account.cashBalance` keeps
  just the cash portion, matching every other broker integration's contract.
- **Some holdings resolve to a Yahoo ticker with no live quote** (shows as a
  missing "Valeur" rather than a wrong one) — a pre-existing, shared
  limitation of `OpenFigiIsinConverter.pickBest()` (used by every
  ISIN-resolving integration, not just DEGIRO), surfaced here because so many
  DEGIRO holdings are Irish/Luxembourg-domiciled UCITS ETFs. An exchange-
  priority reordering was tried and **reverted** the same day — it fixed one
  holding but broke two others on this same test portfolio. Full account in
  [ISIN_TO_TICKER_CONVERSION.md](./ISIN_TO_TICKER_CONVERSION.md) — this
  remains a known, accepted gap, not something DEGIRO-specific to fix.

**Still unconfirmed / open:**

- The exact JSON shape DEGIRO returns when 2FA is required. Live testing saw
  two different unanticipated shapes on the same `/login/secure/login` call
  across attempts: an HTTP 200 with a session cookie that turned out not to
  be fully authenticated yet (no account behind it), and a plain **HTTP 202**.
  The 202 is the approval in the DEGIRO app described above; that flow is read from
  DEGIRO's login page and has not been run against a live account yet. `_login()` logs
  the response (status, cookie presence, redacted JSON body) on every call.
- The exact request/response envelope of `/product_search/secure/v5/products/info`
  beyond the `isin`/`symbol`/`name`/`closePrice` fields read so far (confirmed
  live — see the `closePrice`/`breakEvenPrice` entry above).
- Whether other non-numeric pseudo-position ids besides `FLATEX_EUR` exist
  (e.g. for other currencies or account types) — `is_real_product_id`'s
  numeric-only filter should catch any of them the same way, but none besides
  `FLATEX_EUR` have been observed yet.

These remaining items are minor relative to the confirmed end-to-end success —
the status banner at the top of this file already reflects that — but worth
keeping an eye on across future syncs, especially the 2FA response shape.

## Tests

- `services/degiro-auth/test_portfolio_parser.py` — pure parsing logic
  (value-pair flattening, cash/position extraction, product-info merge with
  graceful fallback, `FLATEX_EUR`-style pseudo-position filtering, `"NULL"`
  literal sanitization, `closePrice`/`breakEvenPrice` sourcing, and an
  end-to-end regression test for the int/string product-id key mismatch that
  caused every "NULL" ticker seen live), run with `python3 -m unittest` —
  30/30 passing.
- `DegiroSyncServiceTest.java` —
  auth flow, sync upsert + holding dedup, expired-session → `REAUTH_REQUIRED`
  transition (asserted through `DegiroSessionStatusWriter`, since an
  in-transaction write would be rolled back by the rethrow), the non-expiry
  failure path leaving the status alone, and the status/clear endpoints. Run
  with `make test-backend TEST=DegiroSyncServiceTest` — 10/10 passing. The full
  backend suite (`make test-backend`) is the CI gate; no absolute count is recorded here
  because it drifts with every unrelated PR.
- Frontend: `tsc --noEmit` and `eslint .` both clean; no dedicated
  `DegiroTab.test.tsx` yet (matching `BoursoTab`'s own untested precedent).
- First live smoke test completed (real account, real 2FA) — login, sync, and
  account/holding upsert all completed end-to-end. See "Known limitations"
  above for what that test surfaced.

## Links

- ADR: [Session-only, no stored TOTP secret](../decisions/2026-08-05-degiro-session-only-no-stored-totp.md)
- Related ADR: [Ports and adapters](../decisions/2026-01-01-ports-and-adapters.md)
- Related ADR: [Bourse Direct isolated sidecar](../decisions/2026-07-21-bourse-direct-isolated-atomic-sync.md) (the "fail closed, never overwrite last known good" discipline this integration follows)
- Sibling integration: [bourso-bank.md](bourso-bank.md) (closest architectural analog — `httpx`-only sidecar, no browser)
