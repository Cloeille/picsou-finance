# ADR: E*TRADE stock plan through a plain-Firefox remote-browser sidecar

> Date: 2026-12-24
> Status: ✅ Active

## Context

Picsou needed to import an employer ESPP / DRIP stock plan held at E*TRADE (Morgan Stanley
at Work). E*TRADE's official developer API only exposes retail brokerage accounts: a live
probe showed the stock-plan account is not in the account dropdown, and the API's OAuth 1.0a
access token expires at midnight US Eastern every day with no refresh token. The stock-plan
site is a React SPA behind an E*TRADE login, with a page-embedded `stk1` header and internal
JSON endpoints. The login refuses a browser with remote debugging attached, while a plain
Firefox a person drives passes.

## Decision

Use a dedicated Python sidecar (`services/etrade-auth`) with the shared remote-browser
machinery: the member signs in in a plain Firefox over VNC, the sidecar reads the profile
and keeps **only the `SMSESSION` cookie** for `etrade.com`, verifies it against the stock-plan
account-list endpoint, and returns it as the session state. The profile is deleted when an
attempt ends for any reason (captured, cancelled, failed or expired) and before a new login;
no password, trusted-device cookie or automatic relogin is stored. The backend calls
`/accounts` with the stored cookie, fetches the page token fresh
on every sync, reads the account-list and holdings JSON, and keeps only ESPP/DRIP lots for
active holdings; unsupported holding classes make the snapshot incomplete. Holdings merge by
ticker, cost basis is converted from USD to EUR, and the account is valued through the
existing live-price path.

## Alternatives considered

### Official E*TRADE API

- **Pros**: app-scoped key, no browser.
- **Cons**: does not list the Morgan Stanley at Work stock-plan account; access tokens expire
  at midnight daily and need the member's browser login again; no refresh token. Confirmed
  by the live probe.

### Store the password and relogin automatically

- **Pros**: no manual reconnect on session expiry.
- **Cons**: stores the highest-value secret and likely needs MFA anyway; E*TRADE may lock
  the account on repeated attempts. Rejected under least privilege.

### Playwright/Camoufox login

- **Pros**: automated login.
- **Cons**: E*TRADE rejects a browser with remote debugging attached; the same anti-bot
  class as the AMEX login. A plain Firefox works.

### Keep the full cookie jar and persistent profile

- **Pros**: more likely to survive site changes and skips MFA on later logins.
- **Cons**: retains analytics, Adobe, Akamai and trusted-device cookies; a wider browser
  session than the read path needs. A live test showed `SMSESSION` alone works for the page
  and both JSON endpoints.

## Reasoning

The API cannot cover the account at all, so the session-based browser route is the only
automatic one. Reading the JSON endpoints directly is less brittle than downloading files
through the UI. Keeping one cookie, deleting the profile after capture and never storing the
page token or password reduces the stored secret and what a leak would carry. The cost is a
manual login when the session expires and a possible MFA prompt on every reconnect.

## Trade-offs accepted

- **Manual re-login when the session expires.** No stored password and no trusted-device
  profile, so the member signs in again and may need an MFA code each time.
- **Read failures on unsupported plans.** RS, PS, options, SARs or cash buckets return
  `PORTFOLIO_INCOMPLETE` instead of silently understating the account. This also applies to
  an unknown non-empty holding class.
- **Unknown sale proceeds.** A disappearing or shrinking lot keeps its purchase and gets a
  zero-proceeds `SELL` for the missing shares; realized P&L omits it instead of reporting a
  fabricated loss.
- **USD ledger, EUR valuation.** The account and its transactions stay in USD, while
  balances and snapshots are valued in EUR. Historical daily FX is not applied to cost.
- **Ticker-only holdings.** The stock-plan JSON does not carry an ISIN; holdings use the
  plan's ticker symbol as-is.
- **Akamai may tighten the read path.** The JSON endpoints responded to plain HTTP with the
  cookie; a future challenge would surface as `SESSION_EXPIRED`/`UPSTREAM_FORMAT_CHANGED`,
  not a false balance.

## Consequences

- New `services/etrade-auth` on the shared python base + Firefox/VNC, with its own Firefox
  allow-list and single-cookie filter.
- New `Etrade` `SidecarBank` variant, `etrade_` account prefix, migrations V182 / SQLite V29,
  connector module, remote-login routes under `/api/etrade/webview/*`, sync/status/clear
  endpoints and `EtradePanel` in the connector catalog.
- Added Compose services (own internal API network and egress network), a Helm sidecar entry
  with a restricted-egress NetworkPolicy, and a desktop exclusion.
- No official API key is needed by the member.
