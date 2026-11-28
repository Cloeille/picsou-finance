# Feature: Saxo sync (SaxoInvestor browser sidecar)

> Last updated: 2026-11-28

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
   second factor. A pending second factor keeps its browser for ten minutes.
3. `POST /api/saxo/auth/complete {processId, code?}`: the code is typed and submitted, or, for an
   app approval, the sidecar waits up to 120 s (every answer stays under the backend's 150 s).
   Without a sign-in, a code field or error still shown is `INVALID_OTP`, the approval prompt
   still shown `APP_VALIDATION_TIMEOUT`, and any other screen `UPSTREAM_FORMAT_CHANGED`.
4. The session stored (encrypted, `sidecar_session`, bank `SAXO`) is Playwright's storage state
   plus the platform's sessionStorage; the first import is queued.

**Sign-in signal.** The login page's own OpenAPI calls carry no Authorization header. A successful
call under `https://gateway.saxobank.com/openapi` or `https://www.saxoinvestor.fr/oapi` that
carries a bearer, or any successful `/port/` call there, means signed in; it gives the base and
the header the data calls repeat (the latest one, as the platform renews its token).

### Import

`POST /api/saxo/sync`, Sync All and the daily run queue the job; the sidecar's `/accounts`:

1. opens `https://www.saxoinvestor.fr/investor/` with the stored state (sessionStorage restored
   once, on the top-level document, by an init script that runs before the platform's own) and
   waits for the signal; still on the login screens is `SESSION_EXPIRED`;
2. from the platform page, `fetch`es (same-origin cookies only, redirects refused)
   `/port/v1/clients/me`, `/port/v1/accounts/me`, then per active EUR account
   `/port/v1/balances?ClientKey&AccountKey` and
   `/port/v1/positions?ClientKey&AccountKey&FieldGroups=PositionBase,PositionView,DisplayAndFormat&$top=500`;
   a `__next` link under either known base is moved onto the platform's base, anything else is
   refused, 20 pages at most. A 401 is `SESSION_EXPIRED`; a 403 (Saxo's edge) is
   `UPSTREAM_UNAVAILABLE` and leaves the session alone;
3. maps each account (`saxo_parser.py`): shares, ETFs, ETCs, ETNs, funds and bonds; quantity
   `Amount`; value `MarketValueInBaseCurrency` (else `MarketValue` for an EUR instrument, else
   `ExposureInBaseCurrency` for a non-bond); cost `MarketValueOpenInBaseCurrency / Amount` (else
   the EUR open price, never a bond's); P&L `ProfitLossOnTradeInBaseCurrency`; the ticker is the
   Saxo symbol in Yahoo form; balance = cash + values. A reportable line without a value fails the
   snapshot.

The backend (`connectors/saxo/sync.rs`) checks the snapshot again (complete, no duplicate,
supported type, lines adding up to balance minus cash), merges lots of one ticker and writes
through `sidecar::portfolio::write`: account `saxo_<AccountKey>` (`COMPTE_TITRES`, or `PEA` when
Saxo names it so), holdings replaced wholesale with Saxo's EUR value, P&L and today's price date,
then today's snapshot. A deleted account is not brought back.

### Key files

- `services/saxo-auth/main.py` — login, second factor, session signal, portfolio reads
- `services/saxo-auth/saxo_parser.py` — OpenAPI answers to the accounts payload, ticker mapping
- `backend-rs/src/connectors/saxo/` — `/api/saxo/*`, queued sync, validation, write
- `frontend/src/components/sync/SaxoPanel.tsx` — the shared `SidecarSessionPanel`, app approval on

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Browser sidecar on SaxoInvestor | No live OpenAPI access for a retail member | Official OAuth with the member's application |
| Read the platform's OpenAPI calls | Same figures, documented shape, no markup | Parse the pages |
| Sign-in signal from traffic | Independent of the login screens | Waiting for a given URL or element |
| Saxo's EUR values, `PROVIDER_VALUED` | No ISIN; Saxo values what it holds | Yahoo quotes alone |
| Fail on a reportable line without value | A silently lower balance is worse than a failed sync | Skip the line |

## Gotchas / Pitfalls

- Debugging a login: `SAXO_DEBUG_ARTIFACTS=true` on the sidecar saves a screenshot and the
  visible text of the login screen it stopped on in `/tmp/saxo-debug` (login screens only); read
  them with `docker cp`, never attach them to an issue.
- The OTP field is found by its attributes (`autocomplete="one-time-code"`, `inputmode="numeric"`,
  `otp`/`code` names), excluding the identifier and password fields.
- A stored session works only as long as Saxo keeps it; then the status turns inactive with
  `SESSION_EXPIRED` and the member signs in again.
- Not imported: accounts not in EUR, derivatives (CFDs, options, futures, FX), transactions,
  dividends.

## Tests

- `services/saxo-auth/test_parser.py` — values, cost, fallbacks, left-out lines, tickers, PEA
- `services/saxo-auth/test_main.py` — sign-in signal, page links, stored state, portfolio reads
  with a fake page, route validation; `test_sidecar_auth.py` — the shared-key contract
- `backend-rs/tests/integration/connectors/saxo.rs` — import, failed reconciliation, login with
  and without a second factor, app approval, refusals, expired session, rate limits, isolation
- `connectors::saxo::sync` unit tests — snapshot validation and lot merging

## Links

- Related ADR: [2026-11-28-saxo-investor-browser-sidecar.md](../decisions/2026-11-28-saxo-investor-browser-sidecar.md)
