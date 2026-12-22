# ADR: Saxo through a SaxoInvestor browser sidecar that reads the platform's own OpenAPI calls

> Date: 2026-11-28
> Status: 🟡 Proposed (run against one real account, see [Live verification](#live-verification))

## Context

Members invest with Saxo (Saxo Banque in France) through the SaxoInvestor web platform and type
their positions by hand. Saxo has an official OpenAPI with OAuth 2.0, but an application for it
is registered by the developer on Saxo's portal: a simulation application is self-service, while
live access was not available to a member who tried it for a personal account. The OpenAPI was
therefore of no use against a real account.

The login page at `www.saxoinvestor.fr/login/` is a single-page application with stable test
hooks (`data-test-id="username"`, `"password"`, `"submit-button"`); its authentication runs on a
ForgeRock tree (`/am/json/realms/root/realms/dca/authenticate`) and Saxo always asks for a second
factor: a code by SMS or from an authenticator app, or an approval in the Saxo app. Once signed in,
the platform reads its own figures from the Saxo OpenAPI (`gateway.saxobank.com/openapi`, or the
same-origin `/oapi` relay) with the session's bearer token. The login page's own OpenAPI calls
carry no Authorization header.

## Decision

1. **A `saxo-auth` Chromium sidecar** on the shared `sidecar-chromium` base, built like Amundi's:
   `/initiate` types the identifier and password, `/complete` takes the six-digit code (or no code
   for an app approval, waited for up to 120 s), `/accounts` reads the portfolio. The identifier,
   password and code are never stored; the session is Playwright's storage state plus the
   platform's sessionStorage, encrypted by the backend in `sidecar_session` (bank `SAXO`, V176).
2. **The sign-in signal is the platform's traffic, not its screens**: a successful OpenAPI call
   that carries a bearer, or any successful portfolio (`/port/`) call, under one of the two known
   bases. It gives the base and the Authorization header the data calls repeat.
3. **No page is parsed.** `/accounts` opens the platform with the stored state, waits for that
   signal, and from the platform's own page fetches `/port/v1/clients/me`, `/port/v1/accounts/me`,
   and per active EUR account `/port/v1/balances` and
   `/port/v1/positions?FieldGroups=PositionBase,PositionView,DisplayAndFormat`. A `__next` link is
   followed only under one of the two known bases (and moved onto the one in use), on the same
   collection and account, so the session never leaves Saxo.
4. **Saxo's own EUR values.** Each line is valued by Saxo (`MarketValueInBaseCurrency`, else the
   EUR instrument's `MarketValue`, else a share's `ExposureInBaseCurrency`); its cost from
   `MarketValueOpenInBaseCurrency`; its P&L from `ProfitLossOnTradeInBaseCurrency`. The balance is
   cash plus those values; the backend reconciles the lines with Saxo's own total of them
   (`NonMarginPositionsValue` from `/balances`). `Saxo` joins `PROVIDER_VALUED`. Only EUR
   accounts are imported, shares, ETFs, funds and bonds only; a reportable line without a value,
   a position without a type or of an unknown type, and a truncated list all fail the snapshot
   rather than lowering the balance.
5. **Tickers from Saxo symbols**: the OpenAPI gives no ISIN, so `MC:xpar` becomes `MC.PA` through
   a MIC-to-Yahoo-suffix table; an unknown exchange keeps the Saxo symbol and is valued from Saxo's
   figure alone.
6. **The backend side is a Bourse Direct-shaped connector**: `/api/saxo/*`, the shared login
   `flow`, a `SyncTemplate` queued import, strict all-or-nothing validation, then
   `sidecar::portfolio::write` (`saxo_<AccountKey>`, `COMPTE_TITRES`, or `PEA` when its
   `AccountSubType` is a PEA or PEA-PME; the account's name is never read).

## Alternatives considered

### The official OpenAPI with OAuth 2.0 and the member's own application

- **Pros**: no password typed in Picsou, a documented contract.
- **Cons**: live credentials are not available to the member for a personal account; a
  simulation application only reaches demo data. Rejected for now; it stays the better route if
  Saxo opens live access to retail developers.

### Parsing the SaxoInvestor pages

- **Pros**: no dependency on the OpenAPI shapes.
- **Cons**: the platform is a client-rendered application whose markup changes with each deploy;
  its own OpenAPI answers are the same figures in a stable, documented shape. Rejected.

### A browserless (httpx) sidecar replaying the ForgeRock tree

- **Pros**: lighter image, no Chromium.
- **Cons**: the tree's callbacks, the device fingerprinting and the second-factor variants would
  have to be reproduced by hand and would break silently; the platform's own login does all of it.
  Rejected, as for Fortuneo.

## Reasoning

The member has no other way to reach their real accounts. Reading the platform's own OpenAPI calls
keeps the one fragile part, the login, to a handful of stable test hooks, and gets the figures in
the shape Saxo documents.

## Trade-offs accepted

- The member's password is typed into the sidecar's browser (never stored), as for Fortuneo.
- An unattended sync works only while Saxo keeps the stored session valid; then the member signs in
  again, second factor included. Whether Saxo keeps the session for hours or days is not known.
- Login screens Saxo adds (a method choice, a device trust question) need a sidecar update; they
  surface as `UPSTREAM_FORMAT_CHANGED`, with one log line naming the step and the known controls
  visible on it (no screenshot or page text is ever kept).
- Accounts not in EUR, derivatives, transactions and dividends are not imported.

## Consequences

- `services/saxo-auth` (Chromium), the `saxo` Compose profile in both stacks, `SAXO_AUTH_URL` in
  `sidecars.tsv` (dev port 8021), the Helm value, the admin instance status.
- V176 (PostgreSQL) and SQLite V23 (table rebuild from the V21 shape) add `SAXO` to the `sidecar_session` CHECKs.
- `SidecarBank::Saxo`, the `saxo` source in the member sync and MCP broker tools, the Saxo page on the
  Connections list, its Add Account entry and Sync All row.

## Live verification

The author ran it against one real account, on a local instance: on 2026-12-09, then on 2026-12-14
with the checks added in review (`PositionId` required, lines reconciled with Saxo's own total). The
login with its second factor and the import passed, read through Saxo's gateway, with the cost and the
P&L of every line; the sidecar's log of that run holds no credential, token or figure.

Still pending: the second factor not used there (a code or an app approval), a bond, an account of
another type, and how long a stored session keeps working.
