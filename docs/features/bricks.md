# Feature: Bricks.co connector (`bricks-auth`)

> Last updated: 2026-12-15

## Context

Bricks.co sells fractional real-estate project bonds ("bricks"). It has no API for members, so a
browser sidecar signs in as the member and reads the portfolio the web app shows; the backend
connector (`backend-rs/src/connectors/bricks`) turns it into accounts (issue #902). The settings
screen that starts the login is not there yet: until then the routes are API-only.

## How it works

Cloudflare answers a managed challenge to any non-browser client of `api.bricks.co`, and headless
Chromium was challenged intermittently on the sign-in request. The sidecar therefore runs a headful
Camoufox (Firefox) under the shared Xvfb entrypoint, on the `sidecar-camoufox` base, like `amex-auth`
and `bnp-auth`.

The login never drives the form. From `https://app.bricks.co/`, the page itself calls the better-auth
endpoints the app calls, as same-origin-with-credentials `fetch`es:

1. `POST /initiate` (e-mail, password) opens the browser, calls `POST /api/auth/sign-in/email`, then
   `POST /api/auth/two-factor/send-otp` (Bricks e-mails a code), and parks the browser in the shared
   `PendingStore` for five minutes. An account without 2FA gets its session at once; an
   authenticator-app (TOTP) account gets `MFA_TYPE_UNSUPPORTED`.
2. `POST /complete` (process id, code) calls `POST /api/auth/two-factor/verify-otp`. A wrong code
   (400/401) leaves the attempt open (`INVALID_OTP`); a spent one (403) closes it
   (`AUTH_ATTEMPT_EXPIRED`). It returns the browser's cookies as `sessionState`.
3. `POST /portfolio` (`sessionState`) restores those cookies and reads `/investor/portfolio/properties`,
   one `/investor/portfolio/properties/{id}` per ongoing contract,
   `/investor/portfolio/wealth/home-metrics` and `/customers/balances`. It answers every contract
   (refunded ones at 0), the contracts' total and the wallet in euros, with the refreshed
   `sessionState`. One browser runs at a time: a portfolio read took about 980 MiB and
   other sites up to 1.8 GiB of the container's 2 GiB, so a second call while one runs (a
   login waiting for its code included) gets `UPSTREAM_UNAVAILABLE`. The reads after the page opens get 60 seconds in all, inside the
   backend's 150, or answer `UPSTREAM_UNAVAILABLE`.

A session lived 30 days on the account this was verified against (better-auth `expiresAt`).

### Backend connector

The routes follow the other sidecar connectors: `POST /api/bricks/auth/initiate` (`email`,
`password`), `POST /api/bricks/auth/complete` (`processId`, `code`, 4 to 10 digits),
`POST /api/bricks/sync`, `GET /api/bricks/status` and `DELETE /api/bricks/session`. Sign-ins are
limited to 5 per 15 minutes per IP and codes to 10, so a mistyped code can be typed again. The session
lives in `sidecar_session` (bank `BRICKS`, PostgreSQL V172, SQLite V19), encrypted, with no stored
password: Bricks e-mails a code at every sign-in, so an expired or unreadable session
(`SESSION_EXPIRED`, `INVALID_SESSION_STATE`) deactivates the row and waits for the member to
reconnect. The scheduled sync and the MCP sync tools report it as `NEEDS_REAUTH`.

Each sync writes, under the provider `Bricks`:

- one `CROWDFUNDING` account per contract, external id `bricks_property_<propertyId>`, valued at
  `investedCurrentValue` (the capital still invested, so the snapshot's invested amount is the same
  figure). A refunded contract drops to 0; one refunded before Picsou first saw it is skipped
  rather than created empty;
- one `CHECKING` account, `bricks_wallet`, at the wallet's `totalBalance`. Interest and refunds land
  there.

The backend repeats the sidecar's checks (EUR only, `snapshotComplete`, amounts in whole cents, the
contracts adding up to `contractsTotalEur`) and writes nothing when one fails. The refreshed
`sessionState` the sidecar returns replaces the stored one in the same transaction as the accounts.

### Key files

- `services/bricks-auth/main.py` — endpoints, browser plumbing, request guard
- `services/bricks-auth/portfolio_parser.py` — pure checks and cents-to-euros conversion
- `backend-rs/src/connectors/bricks/mod.rs` — routes, sync strategy, account writes
- `backend-rs/migrations/V172__bricks_sidecar_session.sql`,
  `backend-rs/src/db/sqlite/migrations/V19__bricks_sidecar_session.sql` — `BRICKS` in
  `sidecar_session`
- `backend-rs/src/sidecars.tsv`, `docker/*.yml`, `charts/picsou/values.yaml` — wiring (`BRICKS_AUTH_URL`,
  Compose profile `bricks`)

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Camoufox, headful | Headless Chromium's sign-in POST was intermittently answered with Cloudflare's challenge | Chromium with the `corum-auth` settings |
| Calling better-auth from the page | Same TLS session and cookies as the app, no dependency on its markup | Filling the login form |
| Reconcile to the cent | The contracts must add up to `portfolioCurrentValue` and to the list's `total.value`, or nothing is written (`PORTFOLIO_INCOMPLETE`) | Writing whatever the list holds |

## Gotchas / Pitfalls

- Cloudflare's challenge has no CORS header: the page only sees "Failed to fetch". `_call` watches the
  response in Playwright and answers `CAPTCHA_BLOCKED` when it carries `cf-mitigated: challenge`.
- Only Bricks saying there is no session expires one: `get-session` answering 200 `null` or 401 is
  `SESSION_EXPIRED`, any other answer is `UPSTREAM_FORMAT_CHANGED`, so the member is not sent back to
  the e-mailed code by a hiccup. `_call` refuses redirects (`redirect: 'error'`), a body that stalls
  past the timeout stays `UPSTREAM_UNAVAILABLE`, and a page that closes during the challenge wait is a
  browser failure, not `CAPTCHA_BLOCKED`.
- Firefox's routing lets some sub-resource loads past the route handler. The route aborts every
  off-list request and `route_web_socket` closes every WebSocket; afterwards, an off-list request
  that could carry secrets (navigation, write verb, body, or a query on anything but a script or
  stylesheet) closes the browser, while a passive script load (Bricks loads
  `static.cloudflareinsights.com` and `cdp-eu.customer.io`) is only logged by host. A request the
  guard cannot read is judged by the strictest rule and closes the browser.
- The browser slot is freed only once Firefox is closed. The teardown runs in its own shielded task,
  so a client that hangs up mid-close cannot free the slot while the old browser still holds its
  memory and let a second one start.
- Each `propertyId` goes into a URL path. The parser refuses `.`, `..` and ids over 100 characters
  (`UPSTREAM_FORMAT_CHANGED`) before any detail read: percent-encoding keeps `.` and `..` as they are,
  and the browser would resolve them as dot segments with the member's cookies. The backend trims the
  id and applies the same rule, nothing stricter, so one unusual id cannot stop every contract's sync.
- A stored session is restored from its cookies only. Restoring its `origins` (localStorage) makes
  Playwright intercept a throwaway page with `bypassServiceWorker`, which Camoufox's Firefox refuses
  while the context blocks service workers: every sync then failed with `UPSTREAM_UNAVAILABLE`.
- Amounts are integer cents; a refunded contract is worth 0 and the wallet is outside the portfolio
  total.
- A contract missing from a complete answer drops to 0: Bricks lists refunded contracts, so one it
  no longer lists (a resale, for example) is no longer held. Missing contracts are found by their
  external id prefix, because the member can edit an account's provider. An account the member
  converted to an SCPI or a peer loan is manual and is left alone.
- Picsou Desktop does not ship Camoufox sidecars, so `bricks-auth` is Docker/Kubernetes only.

## Tests

- `services/bricks-auth/test_portfolio_parser.py` — reconciliation and amount checks on synthetic data
- `services/bricks-auth/test_main.py` — URL allow-list, request guard, challenge detection, endpoint
  status mapping
- `services/bricks-auth/test_sidecar_auth.py` — shared sidecar-key contract
- `backend-rs/src/connectors/bricks/mod.rs` (unit) — the backend's portfolio checks
- `backend-rs/tests/integration/connectors/bricks.rs` — sync writes, refunded and missing
  contracts, session refresh and expiry, login mapping, against a stubbed sidecar
