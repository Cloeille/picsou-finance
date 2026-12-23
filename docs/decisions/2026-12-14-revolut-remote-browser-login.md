# ADR: Revolut login through a remote Firefox the member drives

> Date: 2026-12-14
> Status: ✅ Active

## Context

The `revolut-auth` sidecar logs in with Camoufox driven by Playwright: it types the phone number and
the passcode, then waits for the approval in the Revolut app. On Docker, Revolut answers the phone
step with an hCaptcha Enterprise puzzle (#241, and the `HUMAN_VERIFICATION_REQUIRED` reports #1152,
#1176, #1231, #1240). The puzzle is a pointer drag, so the sidecar cannot solve it and fails fast
with a 403. The same container also runs out of memory at 1g (#1206). Picsou Desktop has no such
problem: its WebView bridge opens the system browser engine, the member signs in, and the bridge reads
the data right after (`desktop/src-tauri/src/webview_bank/revolut.rs`).

A live spike on 2026-12-13, on a personal account from a Docker host, measured the following:

- A Firefox 160 with no automation attached, shown through noVNC, signed in with no hCaptcha.
- The cookies read from that Firefox profile worked from a plain HTTP client, with `x-device-id` set
  to the `revo_device_id` cookie: `/api/retail/token/info`, `/api/retail/wallets` and
  `/api/retail/user/current/transactions/last` all answered 200, and one `PUT /api/retail/token`
  answered 200.
- The access token lives 280 s (`lifetime` in `token/info`). The Revolut page renews it.
- After Firefox stopped, every call answered 401. A Firefox restarted on the same profile was signed
  out.
- A new login on the same profile skipped the phone step but still required the approval in the
  Revolut app.
- A signed-in page left open with no activity was signed out in under 10 minutes
  (`/session-expired`, "logged out due to inactivity").

Two consequences follow. A browser with nothing automated attached passes. And no browser choice
gives an unattended sync: a Revolut session cannot outlive the member's presence by more than a few
minutes, and opening a new one needs their phone.

## Decision

Revolut follows the AMEX remote-browser login
(`docs/decisions/2026-11-26-amex-remote-browser-login.md`). The member signs in on a real Firefox
in the sidecar, shown in Picsou through VNC. Picsou types nothing. The sidecar reads the data right
after the login.

- **Shared remote browser.** The pieces of `services/amex-auth` that do not depend on the bank move
  into the shared `picsou_sidecar` package: the Xvnc and Firefox pair, the session-store and cookie
  readers, the attempt lifecycle (`start`, `status`, `cancel`, `forget`, `reconcile`, the sweeper),
  and the authenticated WebSocket relay. A bank supplies its domain, its "signed in" URL test, and a
  coroutine that turns the profile's cookies into the result of the attempt. AMEX moves first,
  with no behaviour change.
- **Routes.** `revolut-auth` serves the same `/remote/*` routes as `amex-auth`: `POST /remote/start`,
  `GET /remote/status/{id}`, `POST /remote/cancel/{id}`, `POST /remote/forget`,
  `POST /remote/reconcile`, WebSocket `/remote/view/{id}`.
- **Detection.** The selected tab is on `app.revolut.com` outside `/start` and `/session-expired`,
  and `GET /api/retail/token/info` answers 200 with the profile's cookies.
- **Harvest during `FETCHING`.** Once the login is detected, the accounts are read over httpx while
  Firefox stays open: the session dies when Firefox stops, and the page renews the 280 s token
  itself. The harvest reuses `harvest_accounts` with an httpx caller in place of the in-page
  `fetch`, re-reads the cookies Revolut rotates, and never calls `PUT /api/retail/token`. Firefox
  stops once the harvest ends. The snapshot stays in memory for the member.
  `POST /sync` returns it once, like the Desktop bridge does, then answers
  `401 SESSION_EXPIRED`.
- **No stored credentials.** The phone number and passcode are no longer collected. A migration
  clears `revolut_session.credentials_enc` and `remember_credentials`. The scheduled sync never calls the
  sidecar: it reports Revolut as needing the member (`NeedsReauth`) when a `revolut_session` row exists,
  and as not connected otherwise. `/api/revolut/status` carries `remoteLogin: true` on Docker and server
  installs, and the Sync tab and the Sync-all dialog send a connected member to sign in again.
- **Image.** `revolut-auth` moves from the `camoufox` base to the `python` base, plus Mozilla's
  Firefox release, `tigervnc-standalone-server` and fonts, like `amex-auth`. Its Firefox policy
  (`services/revolut-auth/firefox-policies.json`) blocks everything with `WebsiteFilter` and excepts
  `revolut.com`, `*.revolut.com`, `hcaptcha.com` and `*.hcaptcha.com`. The filter applies to frames as
  well as top-level pages, so an embedded host that is not listed shows a blocked page.
- **Network isolation.** `revolut-auth` gets the same isolation as `amex-auth`. Compose puts its API
  on `revolut-auth-net`, an internal network shared only with the app, and gives it `revolut-egress`
  for outbound traffic. The chart adds a NetworkPolicy egress rule (DNS and public HTTPS only, private,
  link-local, CGNAT and loopback ranges blocked; `networkPolicy.revolutEgress`, same keys as
  `amexEgress`).
- **Attempt deadline.** On the first `FETCHING` poll the backend extends the attempt deadline once, by
  960 s (the sidecar's 900 s harvest bound plus a minute), and the UI shows the fetching state
  instead of the remote view.
- **Profiles.** Profiles live under the existing `revolut_profiles` volume, keyed `member-{id}`. The
  first reconcile deletes the old Camoufox profiles, which are named by the bare member id.
- **Desktop** keeps its WebView bridge and does not ship this image.

## Alternatives considered

### Keep Camoufox and show its window through VNC

- **Pros**: the smallest change to `main.py`. A member already passed the hCaptcha by hand in the
  sidecar's own window (#241).
- **Cons**: the browser stays automated, so the login still depends on how well Camoufox hides it.
  Picsou keeps two remote-browser stacks, and the Camoufox one is the one that runs out of memory
  (#1206).

### Hand the hCaptcha to the member (#248, merged into `1.1.0-leg` only)

- **Pros**: the login stays automatic until the puzzle shows up.
- **Cons**: Picsou still types the passcode. The phone approval is still needed on every login.
  The automated login is what triggers the puzzle in the first place.

### Keep the browser open and the session alive

- **Pros**: scheduled syncs could keep working between two logins.
- **Cons**: Revolut signs out an idle page in under 10 minutes. Keeping it alive means faking
  activity to defeat a security control of the bank, with the risk that the account gets flagged.

### Read in the page instead of over HTTP

- **Pros**: the page renews the token by itself.
- **Cons**: it needs an automation protocol attached to Firefox, which is what this decision removes.
  The spike showed that HTTP reads work.

## Reasoning

The spike shows that an unautomated Firefox passes where an automated one gets the puzzle, and that
the read path needs no browser. AMEX already ships this exact shape, so sharing the code costs less
than keeping two stacks, and it removes the Camoufox base from one more image.

The scheduled sync loses nothing real. The current unattended path reuses a Camoufox profile whose
session is gone a few minutes after the last login, so it almost always ends in `SESSION_EXPIRED`
(inferred from the measured lifetimes, not observed on a 08:00 run).

## Trade-offs accepted

- Every Revolut import needs the member: they open the remote view, sign in, and approve in the
  Revolut app. The daily sync never refreshes Revolut.
- Firefox stays open for the whole harvest, so the page keeps renewing the 280 s token: the session
  dies when Firefox stops, and the HTTP client never renews it with `PUT /api/retail/token`.
- One attempt at a time per sidecar, as for AMEX, within the 1g memory limit and a 512m `/dev/shm`.
- The profile on the volume keeps Revolut's device cookies (`revo_device_id`, a year) and SSO cookies
  (90 days). They skip the phone step, not the approval. The same directory modes, Firefox policy,
  environment allowlist and non-dumpable sidecar as AMEX protect them, with the same limits.
- Members who sign in to Revolut with Google cannot use the remote view: the policy blocks
  `accounts.google.com`.

## Consequences

- PR 1 (refactor, no behaviour change): the shared remote browser moves into
  `services/base/picsou_sidecar`, and `amex-auth` uses it. The AMEX tests stay green unchanged.
- PR 2 (sidecar): `revolut-auth` is rewritten on the shared remote browser with an httpx harvest. It
  keeps `/sync` (snapshot once, then `SESSION_EXPIRED`), `/progress/{memberId}` and
  `DELETE /session/{memberId}`. The Camoufox, Playwright, Xvfb and captcha code goes, with its tests.
  Compose and the chart change the image base, add `shm_size`, and keep the volume.
- PR 3 (backend and frontend): `backend-rs/src/connectors/revolut` uses `/remote` when the sidecar
  is not native. The `remote_view` relay is shared with AMEX. A migration drops the stored
  credentials, and the scheduler stops calling the sidecar (it reports `NeedsReauth` when a session
  exists). `RevolutTab` shows
  `RemoteBrowserView`, and the phone and passcode form goes away.
- PR 4 (cleanup, done): the request fields (`phoneNumber`, `passcode`, `allowLogin`, `remember`), the
  `remembered` status field and the stored-credentials code are deleted from the backend, the
  frontend and the sidecar's compat comment. The columns stay in the schema, unread and unwritten.
  The scheduled sync reports `NeedsReauth` for a connected member on Picsou Desktop too.
- `docs/features/revolut-sidecar.md` is rewritten in PR 2 and PR 3. This ADR becomes Active with
  PR 2.
- Issues #241, #1152, #1176, #1206, #1231 and #1240 close with PR 3.
