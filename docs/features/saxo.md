# Feature: Saxo sync (SaxoInvestor browser sidecar)

> Last updated: 2026-12-21

## Context

Saxo's official OpenAPI needs a live application that a retail member could not obtain, so Picsou
signs in on the SaxoInvestor web platform like the member does and reads the figures the platform
itself reads from the OpenAPI. Decision:
[2026-11-28-saxo-investor-browser-sidecar.md](../decisions/2026-11-28-saxo-investor-browser-sidecar.md).

## How it works

### Login

1. `POST /api/saxo/auth/initiate {login, password}` → sidecar `/initiate`: Chromium opens
   `https://www.saxoinvestor.fr/login/`, dismisses the cookie banner (necessary cookies only),
   types the identifier and password into `data-test-id="username"` / `"password"` and submits.
2. The sidecar then watches for, whichever comes first: the platform's sign-in signal (below), a
   code field (`mfaType: "OTP"`, SMS or authenticator) or an instruction to approve in the app
   (`mfaType: "APP_PUSH"`). While the login form still shows, only its error counts
   (`INVALID_CREDENTIALS`): the form's own text (the app download badges) is never read as a
   second factor. Both outcomes share one deadline (80 s, under the backend's 90 s): a second
   factor found later is not parked, so no browser is left waiting for an answer nobody reads, and
   a direct sign-in keeps the last five seconds to capture its session. A login form too slow to
   leave 25 s is `UPSTREAM_UNAVAILABLE` with nothing submitted, so Saxo sends no useless code. Every
   answer waits for the browser to close until four seconds past its budget at most; a slower one
   closes on its own and keeps its slot. A
   pending second factor keeps its browser (and its slot, out of four) for ten minutes at most. The
   slot is taken before the browser driver starts: a start that hangs keeps it, so it cannot pile up,
   and four of them need a restart of the sidecar.
3. `POST /api/saxo/auth/complete {processId, code?}`: the code is typed and submitted, or, for an
   app approval, the sidecar waits up to 120 s (every answer stays under the backend's 150 s).
   Without a sign-in, a code field still shown is `INVALID_OTP`; for a code, an error without that
   field is `AUTH_ATTEMPT_EXPIRED` (no other code can be typed); the approval prompt still shown is
   `APP_VALIDATION_TIMEOUT`, and any other screen `UPSTREAM_FORMAT_CHANGED`. After a wrong code
   with the code field still shown, the attempt is parked again under the same
   `processId` (its ten minutes unchanged) and the panel (`otpRetryable`) stays on the code form;
   the third wrong code, or one with under 30 s left on the attempt, disposes of it and is
   answered `AUTH_ATTEMPT_EXPIRED` so the panel goes back to the login form. The panel sends only
   six-digit codes (`otpLength`).
4. The session stored (encrypted, `sidecar_session`, bank `SAXO`) is Playwright's storage state
   plus the platform's sessionStorage; the first import is queued.

The backend keeps each pending login (`processId`, member, no credentials) in memory for the same ten
minutes: an unknown one, or another member's, is `AUTH_ATTEMPT_EXPIRED` without calling the sidecar,
and a backend restart drops it. Disconnecting, or deleting the last Saxo account, voids the member's
logins under way: an approval that comes afterwards stores nothing (`AUTH_ATTEMPT_EXPIRED`).

A login that ends on another page without loading the platform opens `/investor/` once, in the last
twelve seconds of the wait, unless that page still asks for a code or an approval. During the first
step the page must also have stayed the same for two seconds without asking for either, and a second
factor it shows late, outside `/login` included, is still found until the wait ends.

**Sign-in signal.** The login page's own OpenAPI calls carry no Authorization header. A successful
call under `https://gateway.saxobank.com/openapi` or `https://www.saxoinvestor.fr/oapi` that
carries a bearer, or any successful `/port/` call there, means signed in, and gives the header the
data calls repeat (the one of the latest call sent, as the platform renews its token). The first
base seen that way is the sign-in base; the portfolio is read from the base of a successful `/port/` call, else
Saxo's gateway, else the relay, and only a 404 there moves on to the next one.

### Import

`POST /api/saxo/sync`, Sync All and the daily run queue the job; the sidecar's `/accounts`, given
140 s in all (then `UPSTREAM_UNAVAILABLE`, the browser closed):

1. opens `https://www.saxoinvestor.fr/investor/` with the stored state (sessionStorage restored
   once, on the top-level document, by an init script that runs before the platform's own) and
   waits for the signal; still on the login screens is `SESSION_EXPIRED`;
2. from the platform page, `fetch`es (same-origin cookies only, redirects refused)
   `/port/v1/clients/me`, `/port/v1/accounts/me`, then per active EUR account
   `/port/v1/balances?ClientKey&AccountKey` and
   `/port/v1/positions?ClientKey&AccountKey&FieldGroups=PositionBase,PositionView,DisplayAndFormat&$top=500`;
   a `__next` link under either known base, on the same collection and `AccountKey`, is moved onto the
   platform's base, anything else is refused, 20 pages at most. Only an absent or `null` `__next`
   ends a list (any other non-link value is `UPSTREAM_FORMAT_CHANGED`), and when Saxo gives
   `__count` on any page, the items read must match it and no page may give another one (else
   `PORTFOLIO_INCOMPLETE`), as is a `PositionId` listed twice; a reportable position without one is
   `INVALID_DATA`. A figure out of any plausible range (`1e1000000`) is `INVALID_DATA`. An account row that is
   not an object, or has no readable `Currency`, is `INVALID_DATA`: only rows Saxo marks inactive
   and rows in another currency are left out. A 401 is `SESSION_EXPIRED`; a 403 (Saxo's edge) is
   `UPSTREAM_UNAVAILABLE` and leaves the session alone;
3. maps each account (`saxo_parser.py`): shares, ETFs, ETCs, ETNs, funds and bonds; quantity
   `Amount`; value `MarketValueInBaseCurrency` (else `MarketValue` for an EUR instrument, else
   `ExposureInBaseCurrency` for a non-bond); cost `MarketValueOpenInBaseCurrency / Amount` (else
   the EUR open price, never a bond's); P&L `ProfitLossOnTradeInBaseCurrency`; the ticker is the
   Saxo symbol in Yahoo form; balance = cash + values. A reportable line without a value fails the
   snapshot; so does a position without `AssetType` (`INVALID_DATA`) or of a type that is neither
   reportable nor a known margin product (CFDs, FX, futures, options), such as a warrant
   (`PORTFOLIO_INCOMPLETE`). The balance must be in EUR (`Currency`), and its
   `NonMarginPositionsValue`, Saxo's own total of those lines, is sent as
   `providerPositionsValueEur` (missing from Saxo's answer, the sidecar fails with
   `PORTFOLIO_INCOMPLETE`).

The backend (`connectors/saxo/sync.rs`) checks the snapshot again (complete, no duplicate,
supported type). A snapshot without Saxo's own total (`providerPositionsValueEur`) is
`INVALID_DATA`; one whose lines do not add up to it is `PORTFOLIO_INCOMPLETE`; a balance that is
not cash plus lines is `INVALID_DATA`. It then merges lots of one ticker (each lot's cost kept, and
the average derived from it when Saxo gives none; lots that cancel out leave no holding, but their
cost stays in the amount invested, and more than 1% of their gross value left on a ticker is
`PORTFOLIO_INCOMPLETE`) and writes through `sidecar::portfolio::write`: account `saxo_<AccountKey>`
(`PEA` when Saxo's `AccountSubType` is `Pea` or `PEA_PME`, never from the member's nickname;
`COMPTE_TITRES` otherwise), holdings replaced wholesale with Saxo's EUR value, P&L and today's
price date, then today's snapshot. A deleted account is not brought back.

### Key files

- `services/saxo-auth/main.py` — login, second factor, session signal, portfolio reads
- `services/saxo-auth/saxo_parser.py` — OpenAPI answers to the accounts payload, ticker mapping
- `backend-rs/src/connectors/saxo/` — `/api/saxo/*`, queued sync, validation, write
- `frontend/src/components/sync/SaxoPanel.tsx` — the shared `SidecarSessionPanel`, app approval and
  code retry on
- `backend-rs/migrations/V176__saxo_sidecar_session.sql`, SQLite `V23__saxo_sidecar_session.sql` —
  `SAXO` in the `sidecar_session` CHECKs (the SQLite rebuild keeps every column, including
  `skipped_accounts` and `last_successful_sync_at`)

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Browser sidecar on SaxoInvestor | No live OpenAPI access for a retail member | Official OAuth with the member's application |
| Read the platform's OpenAPI calls | Same figures, documented shape, no markup | Parse the pages |
| Sign-in signal from traffic | Independent of the login screens | Waiting for a given URL or element |
| Saxo's EUR values, `PROVIDER_VALUED` | No ISIN; Saxo values what it holds | Yahoo quotes alone |
| Fail on a reportable line without value | A silently lower balance is worse than a failed sync | Skip the line |
| Reconcile with `NonMarginPositionsValue` | Saxo's total of exactly the line types Picsou keeps | `TotalValue`, which also counts margin P&L |

## Gotchas / Pitfalls

- Debugging a login: when the sidecar stops on an unexpected screen it logs one line with the
  step and which known controls are visible (`username`, `password`, `code`, `app_prompt`,
  `error`). No screenshot, page text or identifier is ever written, the masked phone of the code
  screen included.
- `NonMarginPositionsValue` and the subtype names come from Saxo's OpenAPI reference; if a real
  account answers otherwise, the sync fails closed (`PORTFOLIO_INCOMPLETE`) rather than importing
  a partial portfolio.
- The OTP field is found by its attributes (`autocomplete="one-time-code"`, `inputmode="numeric"`,
  `otp`/`code` names), excluding the identifier and password fields.
- A stored session works only as long as Saxo keeps it; then the status turns inactive with
  `SESSION_EXPIRED` and the member signs in again.
- Not imported: accounts not in EUR, derivatives (CFDs, options, futures, FX), transactions,
  dividends.

## Tests

- `services/saxo-auth/test_parser.py` — values, cost, fallbacks, left-out lines, missing and
  unknown position types, unreadable currencies, the EUR balance and its lines total, tickers, PEA
- `services/saxo-auth/test_main.py` — sign-in signal, page links, strict pagination (`__next`,
  `__count`, same collection), the 404-only base fallback, stored state, the browser slot freed
  after the browser, portfolio reads with a fake page, a wrong code retried on the same attempt,
  route validation; `test_sidecar_auth.py` — the shared-key contract
- `backend-rs/tests/integration/connectors/saxo.rs` — import, lines short of Saxo's total, login
  with and without a second factor, app approval, refusals, expired session, rate limits, isolation
- `connectors::saxo::sync` unit tests — snapshot validation, reconciliation with Saxo's total, lot
  merging and the cost of a lot known only by its P&L
- `frontend/src/components/sync/SaxoPanel.test.tsx` — the code form kept after a wrong code, six
  digits only;
  `SyncAllModal.test.tsx` — a session whose first sync failed stays listed

## Links

- Related ADR: [2026-11-28-saxo-investor-browser-sidecar.md](../decisions/2026-11-28-saxo-investor-browser-sidecar.md)
