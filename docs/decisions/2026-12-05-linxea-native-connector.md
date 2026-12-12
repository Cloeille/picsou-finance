# ADR: Linxea through a native in-process connector, with a remembered device

> Date: 2026-12-05
> Status: ✅ Active

## Context

Linxea distributes life insurance (Linxea Vie with Generali, Linxea Avenir with Suravenir, ...)
and PER contracts (Linxea Spirit PER with Spirica). Its client space
(`espaceclient.linxea.com`) shows every contract a member holds, whatever the insurer, so one
connector covers them all. A live session was explored and then replayed outside the browser,
which established the following:

- The SPA sits on JSON APIs (`contracts-api.linxea.com/api/v2`) behind an OpenID Connect server
  (`identity-api.linxea.com/api/v1`): an authorization code with PKCE from a public client.
  The credentials are a form posted to `connect/authorize`; there is no captcha and no script
  challenge.
- A device Linxea does not know is sent to an e-mail code page (`mfa_verification_token`).
  The code is **not** sent on its own: the client asks for it
  (`mfa/email/send-verification-code`). Verifying it with `rememberDevice: true` sets a
  `.linxea.remember_device.<suffix>` cookie that lasts 30 days, during which a login asks no code.
- The scope includes `offline_access`. The access token lasts 5 minutes; the refresh token is
  **rotated on every use**, its cookie lasts one day, and the SPA handles a "Maximum refresh token
  rotations exceeded" error, so a refresh token alone cannot keep a daily sync alive for long.
- One call lists the contracts. Per contract, `allocations` gives units, unit price and amount per
  support, which add up to the balance exactly; supports carry an ISIN, except the euro fund
  (a 10-letter code, `FONDS_EURO`, whose units times price do not give its amount).
  `balance-entries` gives past valuations and `operations` the payments, fees, SCPI income and
  switches, each with a stable id. Linxea files the PER as `SavingInsurance` too: only the product
  key (`LinxeaSpiritPER`) tells them apart.

## Decision

1. **Native only.** The connector is `backend-rs/src/native_sidecars/linxea`, registered as
   `linxea-auth` and always served in-process. There is no `services/linxea-auth`, no Compose
   service, no Helm entry and no row in `sidecars.tsv`. The backend connector calls it through
   `SidecarHttp::with_native`. It keeps the sidecar contract (`/initiate`, `/complete`,
   `/cancel`, a read route, `{"detail": CODE}` errors), so moving it out of process later would
   change no caller.
2. **The session state carries the device.** It is
   `{v, refreshToken, userId, deviceCookies}`; `userId` is the `sub` of the access token, used
   in API paths and checked against a strict pattern. Only cookies named
   `.linxea.remember_device.*` are kept.
3. **`/initiate` takes the previous session state** (optional). Its device cookie is sent with
   the credentials: while it is valid, the login ends with `{mfaRequired: false, sessionState}`
   and no code is sent. Otherwise the sidecar asks Linxea for the e-mail code and parks the
   attempt (`mfaType: "EMAIL"`); `/complete` verifies it with "remember this device" ticked.
4. **Remembered credentials, opt-in.** As for CORUM, the login form offers an unticked "remember
   my credentials" box; ticked, the backend stores them encrypted and, when the refresh token is
   refused, logs in again once with the stored device cookie. That works without anyone at the
   mailbox for 30 days; after that the member types the e-mail code again.
5. **Modelling follows CORUM Life.** One account per contract: `ASSURANCE_VIE`, or `PER` when
   the product key ends in `PER`. Balances and lines are Linxea's own (provider-valued). The euro
   fund is a holding written as euros at 1. Lines of one support in several pockets are summed.
   Lines must add up to the contract balance (`lines_close`), otherwise the whole read is
   `PORTFOLIO_INCOMPLETE`; each contract carries `valuationLineCount` so the backend repeats that
   check. A contract that is not an active savings insurance is skipped, but a list whose entries
   lack the fields that say so is refused, never read as empty.
6. **The history is imported.** `balance-entries` goes back with each read, so the first sync
   fills the account's past valuations. The operations are optional: a list that fails to read
   or to parse, or does not fit the 20 s budget all contracts share once their valuations are
   read, is `null`, and the valuation still syncs.
7. **Every read is whole.** Lists are paged; the sidecar reads every page and checks the item
   count, so a partial list never passes for the full one. API paths match a fixed allowlist, and
   login redirects are followed only on Linxea's identity server, over HTTPS on port 443; the SPA
   is never fetched, only read from the redirect. A second factor other than the e-mail code is
   `501 MFA_TYPE_UNSUPPORTED`.

## Alternatives considered

### A Python sidecar, like the other pure-HTTP banks

- **Pros**: the same shape as Natixis or Sofidy; testable in its own container.
- **Cons**: the Python pure-HTTP sidecars are deprecated in favour of their native ports
  (`docs/conventions/testing.md`); a new one would mean an image, a Compose service, a Helm
  entry and then a port to Rust for the desktop app. Native only is one implementation.

### Keep only the refresh token, as Natixis does

- **Pros**: no password stored, ever.
- **Cons**: Linxea rotates the refresh token, caps its rotations and its cookie lasts a day.
  The daily sync would lose the session often, and each loss would cost an e-mail code.

### Follow the login in a browser

- **Pros**: closer to what the SPA does.
- **Cons**: nothing needs one; the replay worked with plain HTTPS.

## Reasoning

Everything Linxea asks of a client is plain HTTPS, which is the case the native sidecars exist
for. Storing the device cookie turns the second factor into a monthly event instead of a daily
one, which is what makes the remembered credentials worth having. The modelling reuses the CORUM
Life choices so that both kinds of insurance wrapper look the same in Picsou.

## Trade-offs accepted

- An encrypted password sits in the database for members who opt in (same trade-off as CORUM).
- When a read fails after the refresh token was rotated, the new token is lost: the next sync
  logs in again (no code while the device is remembered, or needs reauthentication otherwise).
- A wrong password and a locked account both come back as an `error` on the login page; the
  sidecar reports `INVALID_CREDENTIALS` for any error other than a server one or an OAuth protocol
  error (`invalid_client`, `invalid_scope`, ...), which is `UPSTREAM_FORMAT_CHANGED` so that an
  upstream change never wipes the remembered credentials.
- Public CI cannot prove the live login: wiremock fixtures follow the replayed flow.

## Consequences

- New: `native_sidecars/linxea/{mod,portfolio}.rs`, `MemoryCookieJar::snapshot`, and the
  `native_sidecars_b/linxea.rs` integration test.
- The backend connector (`connectors/linxea`, `SidecarBank::Linxea`, migrations V167 / SQLite
  V14) and the frontend panel (feature note in `docs/features/linxea.md`).
- Linxea lists only recent operations, so the past invested amount is counted back from today's
  (see the feature note), never forward from zero.
