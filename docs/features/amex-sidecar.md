# Feature: American Express France sidecar

> Last updated: 2026-12-16

## Context

Picsou imports French American Express credit-card balances and transactions through an isolated read-only sidecar. It also surfaces the remaining statement amount, debit date, and miles earned during the current AMEX statement period when responses provide them; this is not the Flying Blue balance.

## How it works

### Login: a Firefox the card member drives

Akamai Bot Manager refuses the login POST of any automated browser, Camoufox and Playwright included (#604). The sidecar therefore no longer logs in: the card member does, in a plain Firefox running in the sidecar, shown through VNC. No automation protocol is attached to that Firefox (no Marionette, no remote debugging, no Playwright), which is what Akamai keys on. See [the decision](../decisions/2026-11-26-amex-remote-browser-login.md).

All routes sit behind `X-Picsou-Sidecar-Key`. Authenticated requests with an invalid body return HTTP 400 `{"detail": "INVALID_DATA"}`.

| Route | What it does |
|-------|--------------|
| `POST /remote/start` `{profileKey, viewport?}` | Starts one `Xvnc` display and `firefox --kiosk` on AMEX's login page, with the profile `/data/profiles/<profileKey>`. `profileKey` matches `^[a-z0-9-]{1,64}$` (the backend sends `member-<id>`). `viewport` is clamped to 320..1920 x 480..1200, default 412x860 (a phone). Answers `{processId, status: "WAITING_LOGIN"}`. A start for a profile that already has a live attempt cancels the old one first. At most 1 live attempt at a time, else HTTP 503 `UPSTREAM_UNAVAILABLE`. |
| `GET /remote/status/{processId}` | `WAITING_LOGIN`, `FETCHING`, `DONE` (with `sessionState`, delivered once, then the attempt is forgotten), `FAILED` (with `errorCode`) or `CANCELLED`. Unknown id: 404. |
| `POST /remote/relogin` `{profileKey, login, password}` | Docker installs, opt-in by the member. Starts an attempt like `/remote/start` (viewport 1280x900) on an accessible display (private dbus session and AT-SPI bus, Firefox with `GNOME_ACCESSIBILITY=1`), then types the login and password into AMEX's form over the VNC protocol (trusted key events, 90 to 130 ms apart). Field positions come from Firefox's accessibility tree, read by `a11y_scan.py` under Debian's `/usr/bin/python3`. `login` 1..100, `password` 1..200 characters, no control character (Unicode category Cc: tab, newline, carriage return, DEL...) since each one would be typed as a key press, extra fields refused. The accessibility reader runs with the allow-listed environment of `display.child_env()` plus the display's `DISPLAY` and dbus address, never `APP_SIDECAR_API_KEY`. Answers like `/remote/start`; status and cancel are the same routes. A live manual sign-in on the same profile wins: the relogin is refused with 503 `UPSTREAM_UNAVAILABLE` and the run ends `SESSION_EXPIRED`, while a manual start still replaces a live relogin. Dashboard reached: `DONE` with `sessionState`. New alert with the form still shown: `FAILED` `INVALID_CREDENTIALS`. Code page (one-time-code input, `channel_*` radios, `two-step-verification` URL): `FAILED` `SESSION_EXPIRED`. Nothing in 40 s (form) or 60 s (outcome): `FAILED` `UPSTREAM_UNAVAILABLE`. On the backend, a refused login wipes the stored credentials only while the column still holds the ciphertext the attempt used: a login stored meanwhile is kept. The credentials are never logged and not kept after typing. `AMEX_LOGIN_URL` can replace the login page for a test or a spike, with a `file:` URL only (`display.login_url()` ignores any other value). The shipped Firefox policy (`firefox-policies.json`, `WebsiteFilter`) allows only the AMEX domains and blocks everything else, `file:` included (`test_firefox_policy.py` pins it), so on the shipped image the override loads nothing: it only works in a build whose policy file also exempts the fixture. |
| `POST /remote/cancel/{processId}` | `{cancelled: bool}`. Stops Firefox, then Xvnc. |
| `POST /remote/forget` `{profileKey}` | 204. Cancels a live attempt and deletes the profile directory (called when the member removes the connection). |
| `POST /remote/reconcile` `{keep: [profileKey, ...]}` | `{deleted: n}`. Deletes every profile directory whose key is not in `keep`, except a profile with a live attempt or a start or stop in flight, or one touched within the last 600 s (a login whose session the backend has not stored yet). Only real directories with a valid key name are considered, never symlinks. An empty list is valid. Idempotent: the backend retries missed deletions with it. |
| WebSocket `/remote/view/{processId}` | Byte-for-byte proxy between the client (noVNC, subprotocol `binary`) and the Xvnc unix socket. |

The WebSocket does not go through the HTTP middleware that checks the key (Starlette runs it for HTTP scopes only), so the endpoint checks `X-Picsou-Sidecar-Key` itself and refuses with close code 1008 on a missing or wrong key, an unknown `processId`, or an attempt that has ended. Before the handshake completes, uvicorn answers that refusal as HTTP 403.

**Login detection.** A task per attempt reads, every second, the profile's `sessionstore-backups/recovery.jsonlz4` (Firefox writes it every second, `browser.sessionstore.interval=1000`). It is `mozlz4`: an 8-byte magic, a 4-byte little-endian size, one LZ4 block, decoded by a small pure-Python decompressor (`firefox_profile.lz4_block_decompress`). When the selected tab's URL is on `global.americanexpress.com` with a path starting `/dashboard` or `/overview` (the path only, never the query), the status becomes `FETCHING`. A store older than the attempt is ignored: the profile outlives the attempt, and the previous login's dashboard must not count.

**TTL and the graceful stop.** The 600 s TTL stops counting once Firefox has started its graceful shutdown after a validated session: the 5 s stop window cannot turn a `DONE` into `AUTH_ATTEMPT_EXPIRED`.

**Fetching.** The cookies come from a copy of `cookies.sqlite` (and its `-wal`) merged with the session store's `cookies` (session cookies live only there), keeping `*.americanexpress.com`. The sidecar calls `GET /api/servicing/v1/member` with them. 200 and an account token: `DONE`, then Firefox gets SIGTERM (up to 5 s, then SIGKILL) so the profile is flushed, then Xvnc. 401 or 403: the member is not fully logged in yet, the attempt keeps waiting and tries again 3 s later. The `sessionState` format is unchanged (`{"cookies": [...], "accountToken": "..."}`), so `/accounts` and the Desktop bridge share it.

**Lifetime.** An attempt lives 600 s (the member may leave for a mail or SMS app and come back). After that: `FAILED` `AUTH_ATTEMPT_EXPIRED` and the processes are killed. A Firefox or Xvnc that dies ends the attempt as `FAILED` `UPSTREAM_UNAVAILABLE`. Shutting the sidecar down stops every attempt.

**Firefox preferences.** `user.js` is rewritten before each launch: translations off, password manager off (`signon.rememberSignons=false`), no first-run, welcome or default-browser prompts, no update checks, `browser.sessionstore.resume_from_crash=false`. `--kiosk` shows only the AMEX page. A root-owned read-only `/etc/firefox/policies/policies.json` (`firefox-policies.json`) disables DevTools and file selection dialogs, blocks `about:config`, `about:profiles`, `about:addons` and `about:support`, and turns `WebsiteFilter` into an allow-list (`Block: ["<all_urls>"]`, exceptions `americanexpress.com` and `*.americanexpress.com` only, so `file://`, internal addresses and every other site are refused; the filter applies to top-level navigations, CDN subresources are not filtered), because every member's Firefox runs as the same `amex` UID (see [the decision](../decisions/2026-11-26-amex-remote-browser-login.md)).

**Display and environment.** `Xvnc` runs with `-rfbport -1` (no TCP listener) and `-rfbunixmode 0600`; its socket is `vnc.sock` in a private `mkdtemp` directory (`0700`) removed with the attempt. Xvnc and Firefox get an environment allowlist (`HOME`, `PATH`, `LANG`, `LC_ALL`, `TZ`, `DISPLAY`, `MOZ_*`, `XDG_*`): `APP_SIDECAR_API_KEY` never reaches them. The sidecar process itself is non-dumpable (`hardening.make_undumpable()`, `prctl(PR_SET_DUMPABLE, 0)`, Linux only), so another process of the `amex` UID cannot read `/proc/<pid>/environ` of uvicorn either; it works with `cap_drop: ALL` and `no-new-privileges`.

**One viewer, one profile at a time.** A new `/remote/view` socket for an attempt closes the previous one (1008). `start`, `cancel` and `forget` of one profile are serialized and wait for the previous Firefox to finish stopping before the profile is reused or deleted; `forget` also waits for a start in flight and answers 500 if the directory cannot be deleted (a missing directory is fine).

Cookie values, account tokens, URL query strings and payloads are never logged. A cookie value appears nowhere but in the `sessionState` handed to the backend.

**The view in Picsou.** `RemoteBrowserView` fills the window under a title bar that holds the
instruction on up to two lines and Cancel. Under the screen, a text field forwards the phone
keyboard's keys and five keys (scroll up and down, backspace, tab, enter) send what a soft keyboard
lacks; pressing one leaves the focus in the field so the keyboard stays open. The field stays empty:
typed text is forwarded at once, and only an IME composition stays in it until it ends, then is sent
once. While there is no picture (connecting, or waiting to retry) the state shows over the black
screen, because the bar under it has a fixed height counted once to size the screen.

### Known limits

- **One live attempt per member.** A second start for the same profile cancels the first. At most 1 attempt at once across the sidecar (`MAX_LIVE_ATTEMPTS`): each one is an Xvnc plus a Firefox (about 500 MB) and the container is limited to 1g (Compose) / 1Gi (Helm), so two would not fit. A second member who starts while another login is open gets a 503 and retries.
- **About 6 hours of AMEX session.** The cookies stop working after roughly that long. A scheduled sync after the expiry cannot log in by itself for a member who has not opted in to automatic reconnection: that member logs in again from the Sync page. With automatic reconnection the sync types the stored login once per run, but AMEX can still ask for a code (the run then ends `SESSION_EXPIRED` and waits for a manual login).
- **The profile volume holds the trusted-device cookie.** Keep `/data` on a volume (`amex-profiles`
in Compose, a PVC in the chart): AMEX then usually skips the second factor on the next login. The
profile holds live session cookies, so it is created `0700`, and `POST /remote/forget` deletes it.
The backend calls it when the connection is removed; a failure is logged there and the connection is
removed anyway. The deletion then converges on its own: the backend calls `POST /remote/reconcile`
30 seconds after startup and then every 24 hours, with the profile keys of the members that still
have an AMEX session, and the sidecar deletes every other profile. A profile whose `forget` failed
is gone within a day of the sidecar being reachable again, or at the next backend restart, **unless the member connects again first**: a new session puts the member back in the keep list, so the reconcile leaves the profile alone and its old cookies (trusted-device cookie included) stay until that member disconnects again with a reachable sidecar. The deletion guarantee therefore holds for a member who stays disconnected, not for one who reconnects before the retry; there is no pending-deletion marker (it would need a migration).
The backend never sends a keep list it could not read: if the session query fails, it skips the
call. A later login reuses a kept profile (it keeps the trusted-device cookie on purpose); it does
not delete it.
- **On a manual login the member types the password in the sidecar's Firefox.** The sidecar never sees it as a value: it only reads the session store and cookies once logged in. With automatic reconnection (opt-in, Docker) it does receive the stored login and password: the backend decrypts them and sends them in the body of `POST /remote/relogin`, the sidecar types them over VNC, and neither logs nor keeps them. The backend reads them under the relogin start lock, so a login saved during the run is the one sent, and its sidecar client refuses redirects, so a sidecar answering 307 or 308 cannot have the login or the sidecar key resent elsewhere.
- **Desktop does not use this sidecar.** It serves AMEX natively through its WebView bridge; the desktop manifest excludes `amex-auth` explicitly.

The current card balance is inferred from the servicing balances. When `remaining_statement_balance_amount` is present: balance = remaining + total debits - unapplied credits, where unapplied credits = `max(0, total_payments_credits_amount - (statement_balance_amount - remaining))`. Credits already absorbed into `remaining` are not subtracted twice (e.g. a direct debit not counted in `total_payments_credits_amount`). If the statement balance is absent, no credit is treated as absorbed. When `remaining_statement_balance_amount` is absent, the legacy fallback applies: statement balance + total debits - payments/credits. Known limits: a refund posted after the statement date while `remaining` is already 0 is treated as absorbed by the statement; and when `remaining` exceeds the statement balance (fees/interest added), the formula equals the legacy one. Posted and pending transaction lists are merged, with posted transactions taking precedence when an identifier overlaps.

A parsed balance confirms the cookie session. Both the Python service and
the Desktop bridge normally return a list of cards. When an existing Amex
cookie changes, they can instead return `{accounts, sessionState}` or, after
a later collection failure, `{sessionState, collectionError}`. Picsou checks
the cookie scope and the unchanged account token and enrichment, then saves
the encrypted replacement before importing the cards. An explicit expiry
still requires the user to sign in again. Upgrade the backend and the
adapter together to use the extra response forms.

`/accounts` has one account contract: `amountDue` (positive number or null), `dueDate` (ISO date or null), and `rewardPoints` (integer or null). `amountDue` comes from `remaining_statement_balance_amount`; `dueDate` comes from `GET /api/servicing/v1/financials/payments?status=scheduled` (`direct_debit_date`, falling back to `payment_due_date`), then captured date enrichment. `rewardPoints` is the `EARNED` total from `ReadLoyaltyTransactions.v3` for period index 0: miles earned during the current AMEX statement period. It is not the Flying Blue balance; that balance is unavailable from the current sidecar. AMEX returns this only in the logged-in browser. The removed Camoufox login captured it during the SMS login; the remote Firefox login does not (it stores the session cookies and the account token only), so a new login no longer refreshes it. `/accounts` passes on a value only when the account payload itself carries one, and the backend keeps the latest non-null value it ever received, so an account linked before this change keeps its last known points and a new one shows none. A server-side read at every sync was tried on a live account and refused by AMEX (`ReadLoyaltyTransactions.v3`: 400, `ReadLoyaltyAccounts.v2`: 502); follow-up in #1088. Logs contain URL paths without queries, key/type shape, and numeric non-zero/zero flags only—never response values.

Backend sync persists these optional fields on `account`, exposes them through account responses (`paymentDueAmount`, `paymentDueDate`, `rewardPoints`), and produces a one-off negative budget occurrence when amount is positive and due date is in range. Missing values preserve the latest known enrichment.

### Image

`amex-auth` builds on the shared `python` base like the browserless sidecars (`ARG SIDECAR_BASE=picsou-sidecar-python`), and adds Mozilla's current `firefox` release (from `packages.mozilla.org`, key fingerprint checked at build time), `tigervnc-standalone-server` and fonts with apt. Not Debian's `firefox-esr`: on a real login Akamai never validated its sensor and the submit did nothing. It runs as the non-root `amex` user and starts uvicorn directly: no Xvfb entrypoint. Compose keeps `init: true` to reap Firefox's child processes (the chart sets `shareProcessNamespace`). `/data` is a volume owned by `amex`; the profiles are `/data/profiles/<profileKey>` (`AMEX_PROFILES_DIR`). uvicorn serves the WebSocket through the `websockets` package, pinned in `services/amex-auth/requirements.txt` and installed in this image only, not in the shared base. See [docker-deployment.md](./docker-deployment.md#shared-sidecar-bases--servicesbasedockerfile).

### History recovery

`POST /api/amex/history-recovery` (Sync page → AMEX tab, secondary action) reuses the current session — no new credential prompt — and asks the sidecar for up to 1,000 posted and pending transactions. The result is merged into existing transactions without deleting manual ones; transactions without an AMEX id get a deterministic `amex_tx_` (posted) or `amex_txp_` (pending) identity, so re-running recovery is idempotent. This is an upstream request bound, not a guarantee: AMEX only returns what its transaction API exposes, and the UI says older transactions may be unavailable.

**Connect imports full history automatically.** The first sync right after login/OTP (and after a reconnect) already runs the provider-maximum history request — the same one the recovery action triggers — so a fresh connection backfills months of older transactions without pressing anything. Routine syncs (manual Sync button, daily scheduler) then keep only the trailing 90-day window refreshed, and the recovery action remains available for an on-demand full refresh.

### Account detail UI

A `CREDIT_CARD` account renders one summary card: name + type badge, then a responsive row (1 → 2 → 4 columns) with current debt, amount to pay, direct debit date and miles earned this cycle (not the Flying Blue balance). Each optional metric is omitted when null. Amounts go through `CurrencyDisplay`/`useMoney` (privacy mode applies), dates through `formatLocalDate`, miles through `Intl.NumberFormat`. Transactions render once through `TransactionsList`, whose card header carries the page's add/import actions. Credit cards are grouped under **Debts** on the accounts list.

Demo mode ships a fictional AMEX card (account 12, with history and transactions) so the credit-card UI can be reviewed without a real login.

### Key files

- `services/amex-auth/main.py` — the `/accounts` contract and parsers
- `services/amex-auth/remote.py` — attempts, login detection and the `/remote/*` routes, VNC WebSocket proxy
- `services/amex-auth/display.py` — Xvnc and Firefox processes, graceful stop
- `services/amex-auth/firefox_profile.py` — mozlz4, session store, cookies, `user.js`
- `services/amex-auth/session.py` — the `sessionState` and the httpx client
- `AmexSyncService.java` — account, transaction and history-recovery persistence
- `backend-rs/src/budget/recurring.rs` — budget calendar occurrence
- `backend-rs/migrations/V102__amex_payment_details.sql` — nullable account fields
- `frontend/src/pages/accounts/AccountDetailPage.tsx` and `frontend/src/pages/budget/RecurringTab.tsx` — display;
  the card's figures go two a row from 26rem of card and four from 56rem (container queries), so
  the debt and the amount due never meet
- `frontend/src/components/sync/AmexPanel.tsx` — connection, sync and history recovery
- `frontend/src/demo/data/accounts.ts` — demo AMEX card

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Missing enrichment remains null and latest non-null persisted value wins | Upstream discovery is not guaranteed on every response | Clearing a known value on a sparse sync |
| Account due amount is stored as plaintext NUMERIC(20,8), date and points are ordinary account data | These values are not credentials | Encrypting non-secret amounts |
| Connect runs the provider-maximum history import once | A fresh connection is already the heavy operation (browser login + OTP); routine syncs stay cheap and the daily scheduler keeps the session warm | Fetching full history on **every** sync |
| Login in a Firefox the member drives, no automation | Akamai refuses scripted logins (#604); a plain Firefox passes, 2FA included | Camoufox/Playwright, cookie import, TLS-impersonating HTTP (see the ADR) |
| Sidecar requires `X-Picsou-Sidecar-Key` (= `APP_SIDECAR_API_KEY`) on every path except `/health`, refuses to start without it | Only the backend may drive bank logins; a 401 `WWW-Authenticate: Picsou-Sidecar-Key` is mapped to a key-mismatch error by `SidecarWebClientFactory` | Relying on network isolation alone (other sidecars: #169) |

## Gotchas / Pitfalls

- A regular sync only gets the latest 100 posted transactions, a page cut on the posting date while rows carry the charge date, so a missing posted row proves nothing: a routine sync upserts posted rows by external id inside the 90-day window and never deletes one. Only rows stored as pending can become obsolete. The sidecar labels each transaction with the feed it came from (`status`: `posted` or `pending`) and sends `pendingComplete: false` when the pending call failed (429, 5xx, rejected payload). When it is true, a stored pending row the response no longer returns (settled under its posted identity, or a cancelled hold) is deleted; when it is false, stored pending rows are kept. An empty transaction list touches nothing.
- Pending is persisted in the external id prefix rather than a column: `amex_txp_` for a pending charge, `amex_tx_` for a posted one. A charge that settles changes identity anyway (the posted form is a new row), so the prefix carries the only state the reconciliation needs without widening the shared `transaction` table for one provider.
- Without an AMEX id, a transaction's external id is the prefix + the first 128 bits of SHA-256 over `date|label|amount|occurrence` (amount as `stripTrailingZeros().toPlainString()`), numbered per repeat in the sidecar's order so two identical purchases on the same day stay two rows. Routine sync and history recovery derive the same ids.
- A settling charge keeps the user's edits. Before an obsolete pending row that carries a category or a recurring series is deleted, it is paired with a posted row of the account, either new in this sync or stored by an earlier one (the pending outlives its posted row when the pending feed failed in between, or when a history import stored the posted row): first by identical hash suffix (same date, label, amount and occurrence), otherwise by exact amount within 7 days, closest date first, each row paired at most once, ties broken by date then external id, so the result does not depend on row order. In the fallback, a posted row that already has a category (or, for a pending with only a series, a series) is not a candidate: it is another pending's settlement or the user's own choice. The category (with its manual flag) and the recurring series move onto the posted row only where the posted row has none. Seven days covers AMEX's usual settlement delay plus a weekend and bank holidays; the exact-amount rule keeps it from pairing unrelated charges, so a settlement that changes the amount (a tip) is not paired. An unpaired pending row is deleted as before, including when AMEX drops the pending one sync before it publishes the posted row: no partner exists yet, so those edits are lost.
- A history import (connect, reconnect, recovery) also purges and pairs stored pending rows the same way when its pending feed answered; otherwise it leaves them for the next routine sync.
- Rows stored by the first pushed version of this PR (`amex_tx_` + a base-36 32-bit `Objects.hash`, no pending state) would never match a current id: posted rows would be duplicated and old pending rows never purged. Each sync with a non-empty transaction list re-keys them in code before reconciling (no Flyway migration, since the identity is computed in Java): any non-manual id starting with `amex_tx` that does not match `^amex_txp?_[0-9a-f]{32}$` gets the current identity from its stored date, description and amount, repeats numbered in date then row order. The old format cannot tell a pending row from a posted one, so a legacy row is re-keyed as posted unless the response reports it as pending, or it is dated within the last 7 days and the response does not report it as posted: then it is re-keyed as pending and follows the pending lifecycle above (purged by the next answered pending feed, its edits carried to the posted row it became). A real posted charge that recent is on the latest 100-posting page unless over 100 charges posted since. A legacy row whose new id is already held is merged into the holder, which keeps its own edits and gains the missing ones. Re-keying is idempotent and logs once per account.
- A credit card is a liability everywhere: `AccountType.isLiability()` (the accounts page's Debts group) keeps it out of the dashboard's assets, allocation donut and wealth pyramid, and adds its debt (the balance negated) to the dashboard's liabilities.
- Pending transaction retrieval is best effort; a failure (HTTP error, rejected payload, timeout or connection error) does not invalidate a posted snapshot, it only sets `pendingComplete: false` so the backend keeps the pending rows it already has.
- A manual `CREDIT_CARD` stores its debt negative like the synced card: the account form asks for the amount owed (positive, like a loan's remaining capital) and `AccountService` stores `-abs(amount)` on create, update and the monthly history modal (which also shows the amount owed), and records the initial snapshot of a non-zero debt.
- History, P&L and the positions page use the same liability notion as the dashboard (`AccountType.isLiability()`, `LIABILITY_ACCOUNT_TYPES` in `frontend/src/lib/constants.ts`): a card counts in net worth but never in invested or P&L. A loan's stored balance is positive and negated; a card's is already signed.
- AMEX re-describes a charge between two syncs (`ANTHROPIC PBC` then `ANTHROPIC* CLAUDE SUB   SAN FRANCISCO`, `TICKETNET` then `TICKETNET SITE INTERNET NANTERRE`). The sidecar sends no transaction id, and the derived id hashes the label, so the charge arrived under an id nothing stored held and was inserted beside the row it replaced, without its category (issue #245). `adoptRelabelledCharges` runs before reconciliation and re-keys the stored row instead: a stored posted row the response no longer reports, with the same date and exact amount as a reported posted charge nobody stores, takes that charge's id and label and keeps its category, manual flag and series. It cannot merge two genuine purchases: a row the response still reports is never a candidate (two identical purchases AMEX still lists stay two rows), a pair is made only when its date and amount hold exactly one stored posted row and exactly one reported posted charge, counted before any row is set aside as still reported (with two purchases in a group a derived id says nothing about which is which: two merchants relabelled on the same day, identical purchases numbered by their order in the response, or a purchase relabelled to the label another purchase is stored under would each pair the wrong row and swap categories and series), and a row within the 7-day settlement window of the page's oldest reported charge is skipped because the page is cut on the posting date and such a row may sit past the cut. Pending rows keep their own lifecycle above. If AMEX ever sends a provider id, it is used as is and never paired by date and amount. There is no cleanup migration: copies stored before this fix are left as they are, because without a provider transaction id a copy cannot be told apart from a genuine second purchase on the same day for the same amount (two syncs apart or not). Remove such a copy by hand. Residual risks, accepted: if AMEX drops a charge (a reversal) and a new purchase arrives with the same date and amount, the new purchase takes over the old row and its category; a relabel within the 7-day edge of the page's oldest reported charge still inserts a duplicate; and when two or more purchases share a date and amount, a relabelled one among them comes in as a new uncategorised row beside its stored copy.
- The card balance is written once per sync, verbatim from the sidecar (`AmexSyncService.upsertAccount`): the backend never adds the imported transactions to it, and a payment (`PRELEVEMENT AUTOMATIQUE ENREGISTRE-MERCI`, positive) only appears as a transaction. If the stored debt ever moves by twice the imported total again, the sidecar's `balanceEur` is the thing to check first (the `AMEX balance entry diagnostic` log line names the fields that are zero or not).
- The balance formula is inferred and must be re-checked after a payment/credit appears.
- Existing AMEX sessions may not contain captured enrichment; a new login is needed to observe dashboard responses.
- Debt is shown signed (negative) like every other liability in Picsou; the amount to pay is shown as a positive amount to settle.

## Tests

- `test_remote.py`: profile key validation, `/remote/reconcile` (kept, deleted, live attempt, stop or start in flight, recent directory, symlinks, bad key, key required), viewport clamping, URL-based login detection (dashboard, `FETCHING`, `DONE`, 401 keeps waiting, a store left by an earlier login ignored), session state shape, status consumed once, 600 s expiry (not applied during the graceful stop of a validated session), cancel, 1-attempt cap, forget, SIGTERM then SIGKILL, WebSocket key and process checks and byte relay. Firefox is never started: a fake launcher stands in.
- `test_firefox_profile.py`: the LZ4 block decoder on hand-built blocks, mozlz4, session store, cookie reading from a copy (a database that cannot be copied or a `-wal` that vanishes reads as no cookies / the main file only), `user.js`.
- `test_hardening.py`: `make_undumpable` calls `prctl(PR_SET_DUMPABLE, 0)` on Linux only, reports a failure instead of raising, a real process ends up non-dumpable, `main.py` applies it before the app is built and the Dockerfile ships the module.
- `test_firefox_policy.py`: the policy file disables DevTools, file selection dialogs and the `about:` pages, and allows only the AMEX domains, and the Dockerfile installs it root-owned, not writable, in a traversable directory.
- In `test_remote.py`: `ChildEnvTest` and `LaunchDisplayTest` (no `-rfbport 0`, `0600` socket in a `0700` directory, no `APP_SIDECAR_API_KEY` in either child's environment), `ProfileRaceTest` (start and forget wait for a stopping Firefox, forget waits for a start in flight and raises a real deletion error) and the one-viewer-per-attempt WebSocket test.
- `test_parsers.py`, `test_sidecar_auth.py` inside the built container.
- Real smoke (by hand, not in CI): in the built image, `POST /remote/start`, an `Xvnc` socket and a `firefox` process exist, the WebSocket returns `RFB 003.008`, `POST /remote/cancel` leaves no process.
- `AmexSyncServiceTest`, `AmexAdapterTest`, `AmexControllerTest`
- `RecurringSeriesServiceTest`, `HistoryServiceTest`, `AccountServiceTest` (card sign)
- `TransactionsList.test.tsx` (header actions), `AccountForm.test.tsx` and `MonthEndBalanceModal.test.tsx` (card amount owed), `features/accounts/hooks.test.tsx` (debts out of the cash line), `money-axis.test.tsx` (chart axis masking)

## Links

- [Budget & Cashflow](./budget.md)
- [Encryption at rest](./encryption-at-rest.md)
