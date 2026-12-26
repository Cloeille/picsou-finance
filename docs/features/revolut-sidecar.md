# Feature: Revolut Sidecar Connector

> Last updated: 2026-12-23
> Status: ⚠️ Code shipped + unit-tested; live end-to-end coverage still depends on a real Revolut
> approval session.

## Context

Enable Banking (PSD2) only exposes Revolut current accounts (`CACC`) — not vaults, multi-currency
pockets, crypto or investments. Revolut has no personal API, so this connector drives the Revolut
**web app** (`app.revolut.com`) through a browser sidecar and reads its internal `/api/retail/...`
endpoints, to sync all Revolut assets. Phase 1 = `app.revolut.com` (current accounts, pockets,
vaults, transactions); Invest/crypto are separate future phases (endpoints noted under Gotchas).

## How it works

The `services/revolut-auth/` sidecar (Python + FastAPI) logs in through a **plain Firefox the member drives
by hand**, shown in Picsou through VNC (same shape as AMEX, see
[the ADR](../decisions/2026-12-14-revolut-remote-browser-login.md)). Picsou types nothing and no automation
is attached, which is why Revolut shows no hCaptcha. Routes:

- `POST /remote/start {profileKey: "member-<id>", viewport?}` → `{processId, status: "WAITING_LOGIN"}`;
  `GET /remote/status/{processId}` → `WAITING_LOGIN | FETCHING | DONE | FAILED | CANCELLED` (+ `errorCode`,
  never data); `POST /remote/cancel/{processId}`; `POST /remote/forget`; `POST /remote/reconcile {keep}`;
  WebSocket `/remote/view/{processId}`.
- Once the page is signed in (`app.revolut.com`, outside `/start`, `/session-expired`, `/signin`) and
  `GET /api/retail/token/info` answers 200 with the profile's cookies, the sidecar **harvests over httpx
  while Firefox is still open**, then stops Firefox and keeps the result in memory (15 min).
- `POST /sync {memberId}` → the snapshot `{accounts: [...]}` **once**, then `401 SESSION_EXPIRED`.
  The backend sends nothing else: the phone, passcode and `allowLogin` fields of the old login are gone.
- `GET /progress/{memberId}` — phase `HARVESTING` with `accountsFound` during the harvest.
- `DELETE /session/{memberId}` — forgets the profile and the snapshot.


**Live progress + selection (backend as a background job).** The backend no longer blocks the HTTP
request for the whole sidecar call (which nginx killed at its 60 s `/api` read-timeout on a fresh login).
`POST /api/revolut/sync` now starts a background **discovery** and returns `202` + an initial
`SyncProgress`; the frontend polls `GET /api/revolut/sync/progress` (~1.5 s) — the adapter meanwhile polls
the sidecar's `/progress` and relays phase/countdown/count — and once discovery is done the member
**confirms** which accounts to import via `POST /api/revolut/sync/confirm`. Both flows are **additive**:
- **Add account** offers only not-yet-imported accounts and confirms with `voluntary:true` (re-adding a
  trash-deleted account resurrects it).
- **Sync tab / Sync-all** is automatic: it refreshes imported accounts and auto-adds new pockets, confirming
  with `voluntary:false` (a trash-deleted account is NOT resurrected). Deletion happens only via the trash
  icon — never by deselecting. The scheduled sync never calls the sidecar or the Desktop bridge (a
  Revolut session cannot outlive the member), on Docker, server and Desktop alike: it reports Revolut as
  needing the member (`NeedsReauth`) when a `revolut_session` row exists, and as not connected otherwise.
  `POST /api/revolut/sync` takes no body (an absent or `{}` body both work, any field is ignored) and
  `POST /api/revolut/sync/confirm` takes `{selectedExternalIds, voluntary}`. `GET /api/revolut/status`
  answers `{connected, lastSyncedAt, webviewLoginSupported?, remoteLogin?}`; it has no `remembered`.

Auth (established by live recon): the retail API needs the session cookies of the profile (all of
`revolut.com` and subdomains) **plus** header `x-device-id` (= the `revo_device_id` cookie) +
`x-browser-application: WEB_CLIENT` + `x-client-version: 100.0`. Access tokens live 280 s and the page
renews them itself; the sidecar never calls `PUT /api/retail/token`.

Java maps pockets → `CHECKING` sub-accounts (parent = wallet), money-boxes → `SAVINGS`, dedups
against Enable Banking by IBAN, currency, and member, and ingests transactions (feeds Budget). **Pocket nesting:** the sidecar
emits one synthetic **wallet parent** account per wallet (`externalId = wallet_id`, IBAN, `balance = sum
of its same-currency children`); pockets/vaults carry `parentExternalId = wallet_id` and become children.
This matters because `DashboardService`/`AccountsPage` **exclude children** (`parentAccountId != null`)
from net-worth totals — the parent must carry the sum, or balances are lost. Cross-currency pockets stay
top-level (the sidecar has no FX). The phone and passcode are never collected or stored, on any install:
the member types them in the Firefox shown through VNC (or the Desktop WebView), not in Picsou. A
migration cleared `revolut_session.credentials_enc` and `remember_credentials`; the columns stay in the
schema, unread and unwritten. Revolut is the **primary** source; Enable
Banking stays as a fallback for the current account.

After upgrading from an Enable Banking version that did not import IBANs, a separate legacy
Enable Banking row can already coexist with a sidecar row for the same wallet. Enable Banking
now prefers its exact uid and leaves its IBAN unset when the sidecar owns that IBAN and currency.
It preserves both rows and their history without moving the uid onto the sidecar row or making
Revolut's IBAN lookup ambiguous. If the legacy Enable Banking row is deleted, its uid blocks
Enable Banking's IBAN fallback, so later syncs leave the sidecar row and its transactions alone.
See [bank-sync.md](./bank-sync.md#account-matching-resilience-enable-banking-0164).

Discovery and persistence use the same currency-aware IBAN match, then fall back to the external
account id and member. The stored `external_account_id` carries a stable **`revolut_` prefix**
(`revolut_<externalId>`), so source identity never depends on the user-editable `provider`
label — the member-wide history sweep allow-lists the prefix, not the label (#1447). Rows synced
before the prefix existed keep the raw id; lookups match both forms, and the next sync rewrites the
stored id to the prefixed form. EUR and GBP accounts imported by Enable Banking can share an IBAN without
breaking Revolut's selection preview or overwriting each other's balances. Missing or blank Revolut
currencies default to EUR; other values are trimmed and uppercased before matching and creation.
The IBAN-based soft-delete guard also includes currency. Deleting one currency leaves other
currencies eligible for import. Voluntary selection restores only the selected external id or
IBAN and currency, so selecting EUR leaves a deleted GBP wallet deleted.
When this guard skips a deleted account, its INFO log contains only
`LogSanitizer.fingerprint(iban)` for correlation, never the full IBAN.

Accounts keep their native balances. Snapshot balances and invested amounts are stored in EUR,
using `AccountService.upsertSnapshotFromNative`. Confirming a GBP wallet with an unchanged balance
of GBP 200 at a synthetic GBP/EUR rate of 1.20 keeps both snapshot amounts at EUR 240, including
when Revolut matches an account previously imported by Enable Banking.

### Transactions for pockets and vaults

Both parsers look for mirrored legs only among possible transfers. A third
occurrence of the same id, even a card payment, disqualifies the pair. The
desktop parser borrows the ids until classification finishes. Requests through
the shared browser session remain sequential.

The harvest fetches the existing bounded 90-day transaction window for every real
fiat pocket, including money-boxes/vaults. A vault keeps its persisted money-box
`externalId`; a private harvest mapping uses its nested `pocket.id` for
`internalPocketId`. Synthetic wallet parents are never queried. A real pocket
whose ID equals its wallet ID is still queried.

The cursor and the 90-day window follow `createdDate`, the field `transactions/last`
pages on: `to` is an exclusive bound on it and the newest created row comes first. A
row's booking date still comes from `completedDate`, else `startedDate`. The two differ
whenever a card payment settles after it was made. Moving the cursor with the booking
date made the next page overlap the previous one, the cursor stopped, and the sync
ended in `PORTFOLIO_INCOMPLETE`.

Each next page asks again for the instant the last one ended on (`to` = oldest
`createdDate` + 1), so two rows created in the same millisecond, such as the legs of an
exchange, are not lost when a page cuts between them. `seen` drops the rows read twice.
When one instant may hold more rows than a page and older rows exist, the read fails
closed. With one-row pages the bound stays exclusive. A row without `createdDate` pages
on its booking timestamp and the sidecar logs it. A `createdDate` that is not a positive
number fails closed.

The page size is Revolut's choice: 3 rows a page in one live session, 120 in another,
and `count` or `limit` changed nothing. The page cap is therefore 500. At three rows a
page, one of them read again, that is about 1,000 rows for one pocket.

Transaction collection fails closed with HTTP 502 if an upstream request fails,
the response is malformed, the cursor stops advancing before the 90-day cutoff,
or the page cap is reached. A valid empty transaction list remains a successful
empty history. A failed harvest is not presented as a complete partial import.
This rejects the whole sync, including balance updates for other accounts, if a
very active pocket exhausts the page limit inside the window. Per-account partial
success is not implemented. Until FX conversion is available, non-EUR accounts
keep their balances but their transactions are not imported into EUR Budget and
Cashflow totals. The same rule applies per transaction: a leg whose own
`currency` is not EUR is skipped even on an EUR pocket, and a stored row's
`native_currency` is the leg's currency when it has one, else the pocket's. A foreign leg
that arrives without a currency (a debit `Exchanged to EUR` or a credit `Exchanged from
EUR`) is dropped by `RevolutSyncService`, because the pocket fallback would book it as EUR
at the wrong scale. In one pocket's feed, two rows with the same id and different
currencies are both kept: they are the two legs of one exchange.

Before #251 the foreign leg of an exchange was stored as EUR at the wrong scale
(units x 10^6, so 10x to 20x its euro value for BTC, 10^7x for a 0.10 EUR coin).
`V118__revolut_exchange_leg_repair.sql` deletes it, row by row, from the wording and
the sign. `Exchanged to EUR` means EUR was received, so the EUR leg is the credit and a
debit with that description is the foreign leg. `Exchanged from EUR` means EUR was spent,
so the EUR leg is the debit and a credit with that description is the foreign leg. The
row goes when its account is a Revolut account (soft-deleted ones included), it is not
manual, it has an `external_id`, it matches one of those two cases (case and spacing
ignored), and either it is stamped `EUR` or another Revolut account of the same member
holds a row with the same `external_id` and the opposite sign. It works whether Revolut
gives each leg its own description or both legs the same one.

An EUR-stamped row needs no partner. The old sidecar never read crypto pockets, so both legs
came from the EUR pocket's feed under one id, and the per-pocket dedup kept only the first.
When the foreign leg came first, it is the only row of that exchange. The EUR leg of the same
wording has the opposite sign, so it never matches. A row stamped in another currency (a USD
pocket's real leg) still needs a partner.

The rule ignores amounts, because the gap depends on the asset's price. It ignores
`external_transaction_id` and the number of rows per exchange, because legacy rows have no
`external_transaction_id` and an exchange can span duplicate Revolut accounts, so it can
hold more than two rows. A pair between two non-EUR currencies is left alone. The wording is
English only; a row in another language is not repaired.

The deleted rows are first copied to `transaction_v118_backup`, so a manual category stays
recoverable. To undo, run `INSERT INTO transaction SELECT * FROM transaction_v118_backup;`,
then drop the table once the result is checked. The undo works while `transaction` has not
lost a column, and it does not restore `ai_call_log.transaction_id` (set to NULL by the
delete). Recurring series are only refreshed by the
next detection run (any sync, or `POST /api/recurring/detect`). `docker/deploy.sh` takes a
`pg_dump` before migrating; any other deployment should take one first.

The source's generic `TRANSFER` type alone does not prove an own-account move.
Both legs are classified as `TRANSFER` only when exactly two distinct harvested
accounts share a transaction ID, date and currency, with opposite nonzero
amounts and source type `TRANSFER` on both legs. Source-type bookkeeping is
removed before serializing the response. Unmatched, ambiguous and different-ID
legs are not classified by this detector. This conservative contract is covered
by synthetic parser fixtures, not a captured live bank response; real-account
confirmation remains necessary for Revolut payloads using other identifiers.

An unused account with no recent activity can validate login and empty-history
handling only. It cannot validate pocket/vault activity or mirrored transfers.
The remaining live acceptance needs a maintainer with existing recent activity;
do not generate financial activity just to exercise this connector.

Run the Python tests with real installed dependencies:
`PYTHONPATH=../base python -m unittest discover -v` from `services/revolut-auth/`.
CI's `sidecar` job runs the same command inside the built image, on AMD64 and on native
ARM64, and image publishing waits for it (see
[testing conventions](../conventions/testing.md#sidecar-tests)).

The sidecar uses `services/base/picsou_sidecar` for app creation, shared-key
authentication, `/health`, and sanitized logging.

### Key files

- `services/revolut-auth/main.py` — routes: `/sync` (snapshot once), `/progress/{memberId}`,
  `DELETE /session/{memberId}`, plus `/remote/*` from `remote.py`.
- `services/revolut-auth/remote.py` — Revolut's side of the shared remote-browser login
  (`services/base/picsou_sidecar/remote_browser/`, see [amex-sidecar.md](./amex-sidecar.md)): one `Bank`
  (log name `revolut-auth`, `REVOLUT_PROFILES_DIR`, socket prefix `revolut-vnc-`, start URL, the signed-in
  URL rule, the `*.revolut.com` cookies) and an `Attempts` subclass whose `complete` hook checks
  `token/info` (`Retry` until it answers 200), then harvests (`Failed("SESSION_EXPIRED")` /
  `Failed("UPSTREAM_UNAVAILABLE")`) and stores the snapshot, answering `Done()` without a result. It
  extends `forget`, `expire` and `close_all` to drop the snapshots and the progress.
- `services/revolut-auth/session.py` — httpx caller on the profile's cookies (read-only, one cookie re-read
  and retry on a 401). `harvest.py` — the account harvest: transaction paging, synthetic wallet-parent
  emission (`_with_wallet_parents`), internal-transfer classification, through any caller with the
  `api_call` contract.
- `services/revolut-auth/firefox-policies.json` — Firefox policy: DevTools, `about:config`, file dialogs off;
  `WebsiteFilter` allows `revolut.com`, `*.revolut.com`, `hcaptcha.com`, `*.hcaptcha.com` only.
- `services/revolut-auth/Dockerfile` — non-root `revoauth` (UID 999, existing volumes) on the `python` base,
  plus Mozilla's Firefox release, `tigervnc-standalone-server`, `matchbox-window-manager` and fonts, like
  AMEX; copies `main.py`, `remote.py`, `session.py` and `harvest.py` only; profiles in
  `/data/revolut-profiles` (`REVOLUT_PROFILES_DIR`), port 8002 (`SIDECAR_PORT` tells the shared health check), `uvicorn main:app`.
- `backend-rs/src/connectors/revolut/adapter.rs` — `SidecarWebClientFactory` client → sidecar `/sync` (480 s
  timeout) + a best-effort `/progress` poll side-channel relayed into `SyncProgressService`; maps
  `401`/`408`/`409`/`503`. A 401 carrying the `Picsou-Sidecar-Key` challenge is a key mismatch
  (`SIDECAR_UNAUTHORIZED`), never `SESSION_EXPIRED`.
- `backend-rs/src/connectors/revolut/progress.rs` — per-member+provider live progress (single-flight
  guard, phase/countdown/count, + Revolut's harvested-but-unpersisted discovery held in memory between
  discover and confirm). `dto/{SyncProgress,DiscoveredRevolutAccount}.java`, `service/sync/{SyncProvider,
  RevolutSyncPhase}.java`, `backend-rs/src/connectors/sidecar/jobs.rs` (`revolutSyncExecutor`).
- `backend-rs/src/connectors/revolut/sync.rs` — `discover` (background harvest, refused at once
  when the install has no Revolut login), `resync_reporting` (the scheduler: never calls the sidecar), `confirmSync(selected, voluntary)` (additive upsert of the selection), IBAN-first upsert.
- `backend-rs/src/connectors/revolut/mod.rs` — `/api/revolut/{sync→202,sync/progress,sync/confirm,status,session}`.
- `backend-rs/src/accounts/dashboard.rs` — excludes pocket children from net-worth AND from the
  history account-id set (the latter fixes a double-count once real pocket balances flow).
- `FamilyViewService.java` (shared net worth) and `backend-rs/src/mcp/tools/insights.rs` (default
  account ids) — leave out a pocket whose parent wallet is in the same list; a pocket without it still counts.
- `RevolutSession.java`; `backend-rs/migrations/V48__revolut_session.sql`, `V49__…credentials.sql`,
  `V161__revolut_session_member_cascade.sql` (and SQLite `V8__revolut_session_member_cascade.sql`,
  cascading `revolut_session` deletion when its owning `family_member` is removed;
  `V178__revolut_forget_stored_credentials.sql` (SQLite `V25__…`) clears `credentials_enc` and
  `remember_credentials`).
- `frontend/src/pages/sync/RevolutTab.tsx` — auto-sync tab (live phase → auto-confirm all, no selection),
  built from the shared connector parts: it names an open session only, and the last sync is a line under it.
- `frontend/src/components/sync/RevolutSelectionCard.tsx` — Add-account selection (only not-imported;
  child-check implies parent-check, unticking a wallet unticks its pockets). *Select all* is partly
  ticked while some accounts are. Import pressed with none ticked says so under the list. The add-account wizard waits
  for the Revolut status before it draws a way in. `features/sync/revolut-phase.ts` — shared phase and error labels.
- `frontend/src/features/sync/{api.ts,hooks.ts}` (`useSyncProgress`/`useStartRevolutSync`/`useConfirmRevolutSync`),
  `types/api.ts`, `components/shared/AddAccountModal.tsx` (RevolutWizard), `components/sync/SyncAllModal.tsx`.
- `SyncAllModal` has no quick sync for Revolut on Docker and server installs: a connected member's row
  sends them to the Revolut tab to sign in again, since no session can be reused
  ("Sync all" never navigates by itself). `GET /api/revolut/status` carries `remoteLogin: true` there;
  the Sync tab and the modal use it to pick the sign-in flow. Desktop keeps its WebView sync.
- While the sidecar is `FETCHING` the UI shows the fetching state, not the remote view: the member is
  done, and Firefox stays open only so the page keeps the session fresh until the harvest ends. The backend extends the attempt deadline once, on the first `FETCHING` poll (by 960 s, the
  sidecar's 900 s harvest bound plus a minute), so a
  long harvest is not cut off by the login timeout.

### Flow

Manual (Add account / Sync tab) — background job + poll + confirm:
```
member opens the remote view ──> backend POST /remote/start {profileKey: member-<id>} ──> sidecar: Xvnc + Firefox
   member signs in by hand (phone, passcode, approval in the Revolut app); backend relays WS /remote/view/{id}
   sidecar watches the profile: app.revolut.com signed in + GET /api/retail/token/info 200
     → harvests over httpx WHILE Firefox is open (wallets, pockets, vaults, IBANs, transactions),
       then stops Firefox → status DONE; snapshot cached in memory (15 min), progress at GET /progress/{id}
backend POST /sync {memberId} ──> snapshot once (else 401 SESSION_EXPIRED)
   → SyncProgressService.setDiscovered (in-memory) → frontend picks accounts →
POST /api/revolut/sync/confirm {selectedExternalIds, voluntary}
   → persistSelected (parents-first upsert, IBAN-first dedup vs Enable Banking, ingestTransactions → Budget;
     additive — deselect never deletes; voluntary=true lifts trash tombstones, false leaves them)
```
Unattended: a Revolut session cannot outlive the member's presence, so the scheduled sync does not call the sidecar
(nor the Desktop bridge). On every install it reports Revolut as needing the member (`NeedsReauth`) when a `revolut_session` row exists, and as not connected otherwise.


## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| **Plain Firefox through VNC, driven by the member** | Revolut serves an hCaptcha to an automated browser (Camoufox, #241) and none to a Firefox with nothing attached (spike 2026-12-13); same shape as AMEX | Camoufox + Playwright auto-login (puzzle, 1g OOM #1206); a Camoufox window shown through VNC (still automated) |
| **Harvest over httpx while Firefox is open** | The session dies when Firefox stops (every call 401) and an idle page signs out in under 10 min; the page renews the 280 s token itself | Harvesting after Firefox stops; `PUT /api/retail/token` from httpx (once a 422) |
| **One-shot `/sync` from an in-memory snapshot** | A Revolut session cannot outlive the member by more than minutes, and a new one needs their phone | Stored-session unattended sync, keep-alive (fakes activity against a bank security control) |
| No stored credentials | The member signs in in the browser, Picsou never sees the phone or passcode, and a stored passcode would be useless without the phone approval | Optional remembered credentials (removed with their request fields, and a migration cleared them) |
| **Same network isolation as `amex-auth`** | A member drives a real browser in the pod: Compose gives it `revolut-auth-net` (internal, shared with the app only) plus `revolut-egress`; Helm adds an egress policy (DNS and public HTTPS only, `networkPolicy.revolutEgress`) | Sharing `default` with the other sidecars and the database |
| Guard PSD2 reconstruction on `RevolutSession.lastSyncedAt` | Stand down ONLY once the sidecar produced real pockets | `provider='Revolut'` account check (matches EB-synced wallets too → breaks EB-only users) |

## Gotchas / Pitfalls

- **The sidecar requires `APP_SIDECAR_API_KEY`.** It refuses to start without it and answers every
  route except `/health`, `/progress` included, with a 401 `Picsou-Sidecar-Key` challenge unless the
  backend presents it. See [docker-deployment.md](./docker-deployment.md#sidecar-shared-secret--app_sidecar_api_key).
- **Don't hammer logins.** Many rapid logins get the account flagged (captchas, "Mauvais code" on web
  while the mobile app still works, short-lived sessions). Sessions are a rare, deliberate action.
- **Session longevity (measured 2026-12-13).** The access token lives 280 s; after Firefox stops every call
  answers 401, an idle signed-in page is signed out in under 10 minutes, and a new login on a known device
  skips the phone step but still needs the approval in the Revolut app. No unattended sync is possible.
- **Balances are integer MINOR units** (cents): `12345` == `123.45` → `_minor_to_major` divides by 100.
- **Transaction amounts use their own currency's scale.** A transaction carries its own
  `currency`, which can differ from its pocket's: the source leg of an `Exchanged to EUR` is in
  the source asset. `_fetch_transactions` emits that `currency` and divides a fiat leg by 100
  and any other (crypto) leg by 10^8. The 10^8 scale comes from a community client
  (tducret/revolut-python), not from a captured payload. A malformed `currency` fails closed
  with `502 INVALID_DATA` for the whole sync, like a malformed amount; an absent one means the
  pocket's (#251). Every fiat leg is read as cents, which is wrong for 0-decimal (JPY) and
  3-decimal (KWD, BHD) currencies. It does not matter while only EUR legs are booked. The
  Desktop WebView parser (`desktop/src-tauri/src/webview_bank/revolut_parsers.rs`) scales each
  fiat amount by its currency's ISO 4217 minor units instead (0, 2, 3 or 4 decimals).
- **`/api/retail/wallets` is a dict keyed by account type** (`{PERSONAL:[...], PERSONAL_JOINT:[...],
  YOUTH:[], ...}`), NOT a list, and NOT under a `wallets` key. Each wallet has a `pockets` list.
- **Money-box balance is nested**: `{"amount": <cents>, "currency": "EUR"}` (not a flat number).
- **Pocket filtering**: money-box pockets are excluded by their `pocket.id` (else vaults appear twice —
  once CHECKING, once SAVINGS); `MERCHANT`/`REVX_FIAT` and non-fiat (crypto) pockets are dropped.
- **The login is a plain Firefox the member drives** (Xvnc + kiosk Firefox on a per-member profile,
  `picsou_sidecar.remote_browser.display`; no Marionette, no Playwright). Revolut serves an hCaptcha Enterprise puzzle to an
  automated browser (#241) and none to this one (spike of 2026-12-13). The Firefox policy allows
  `revolut.com`, `*.revolut.com` and `hcaptcha.com` only: `WebsiteFilter` blocks top-level pages **and
  iframes**, so a sign-in step that embeds another host would show a blocked page (add it to
  `firefox-policies.json`). Signing in with Google is not possible (`accounts.google.com` is blocked).
- **The session does not outlive the member.** The access token lives 280 s; the page renews it and
  rotates the cookies in the profile. After Firefox stops every call answers 401, and an idle page is
  signed out in under 10 minutes. So the harvest runs **while Firefox is still open**, then Firefox
  stops. The caller never sends `PUT /api/retail/token` (once a 422, and it may break the page's own
  session); on a 401 it re-reads the profile's cookies once and retries that call, and a second 401
  fails the attempt with `SESSION_EXPIRED`.
- **One attempt at a time per sidecar** (about 500 MB for Xvnc + Firefox, 1g container limit).
  Profiles are keyed `member-{id}`; `/remote/reconcile` deletes the others, which includes the old
  Camoufox profiles named by the bare member id.
- **The snapshot lives in memory only**, keyed by profile, for 15 minutes. `POST /sync` returns it once
  and deletes it; `forget`, `DELETE /session/{id}` and shutdown drop it too. Nothing else about the
  session is kept, and `/remote/status` never carries data.
- **Backend and UI carry the code, not the sentence.** `RevolutAdapter` maps `401`/`403`/`424` to
  `SyncException` with the code as both message and `getCode()` (`SESSION_EXPIRED`,
  `HUMAN_VERIFICATION_REQUIRED`, `UPSTREAM_FORMAT_CHANGED`); `RevolutSyncService.friendly()` turns
  them into English sentences, and `discover` passes the code to `SyncProgressService.error`, which
  exposes it as `SyncProgress.errorCode`. The three Revolut surfaces (Sync tab, Add-account wizard,
  Sync-all row) render `revolutErrorLabel` (`features/sync/revolut-phase.ts`), which translates the code
  (`sync.revolut.errors.*`) and falls back to the English sentence for any other failure. The
  scheduled sync never reaches the sidecar, so it has no sidecar error to report.
- **On Picsou Desktop, `connected` means a session row exists.** `GET /api/revolut/status` counts
  already imported wallets as connected in server mode only. On Desktop (`webviewLoginSupported`)
  the WebView login is the only way in, so after **Forget** the tab must return to the connect
  card even though the wallets stay; an expired WebView session after a restart reports
  `SESSION_EXPIRED` and the tab asks to reconnect in the user's language.
- **Future phases (Invest / Revolut X)** are separate surfaces with stricter auth: `invest.revolut.com`
  (`/api/retail/trading/accounts`, `/trading-access/portfolios/<id>`, `/trading/v2/users/<id>/SECURITY/allocation`,
  `/trading/transactions`) and `exchange.revolut.com` (Revolut X crypto). Both need extra in-memory headers
  (`x-registered-identity`, `browser-session-id`, a longer `x-device-id`) captured via the browser.

## Tests

- `services/revolut-auth/test_profile_owner.py`, run inside the built image, checks that it
  runs as UID 999 and owns the profiles directory, preserving ownership of existing profiles.
- `services/revolut-auth/test_remote.py` — attempts with a fake display and a mocked `app.revolut.com`:
  signed-in detection, `token/info` 401 keeps waiting, the harvest runs while Firefox is still open,
  `SESSION_EXPIRED` after a second 401, typed harvest errors, the TTL never cutting a harvest, snapshot
  delivered once and expired by its TTL, `forget`/`close_all`/the sweeper dropping it, and the routes
  mounted behind the key. The VNC websocket relay and the Xvnc/Firefox launch are tested in `services/base`.
- `services/revolut-auth/test_session.py` — the httpx caller: browser headers and cookies, the one
  cookie re-read and retry on a 401, a second 401 raising, read-only (no `PUT /api/retail/token`).
- `services/revolut-auth/test_main.py` — `/sync` returns the snapshot once, then `401 SESSION_EXPIRED`;
  `/progress`, `DELETE /session`, the sidecar key on every route, the shared hardening applied before
  the app is built, and the Dockerfile shipping only the Revolut modules.
- `test_firefox_profile.py` (signed-in URL rule, cookie filter), `test_firefox_policy.py`,
  `test_harvest_shape.py`, `test_transaction_harvest.py` (the parsers, unchanged). The attempt lifecycle,
  display, profile readers, hardening and routes are tested once in `services/base`.
- `RevolutAdapterTest` (`403`/`424` mapping), `RevolutSyncServiceTest` (code + friendly message on
  `discover`/`sync`), `SyncProgressServiceTest` (`errorCode`), and `features/sync/revolut-phase.test.ts`
  plus `SyncAllModal.test.tsx` (translated captcha message, no countdown).
- `RevolutSelectionCard.test.tsx` (pocket implies wallet, partly ticked *Select all*, no import with
  nothing ticked) and `RevolutWizard.test.tsx` (no form before the status is known).
- `RevolutSyncServiceTest.java` — sync mapping (pockets/vaults), IBAN dedup vs
  Enable Banking, transaction dedup, always-upsert session marker row.
- `SyncServiceCurrencyMatchTest` persists synthetic Enable Banking accounts with a shared IBAN,
  then runs Revolut discovery and confirmation for EUR, GBP, and missing-currency wallets. It
  checks currency-specific updates, EUR snapshot balances and invested amounts, deletion guards,
  and voluntary restoration against real repository queries on H2.
- Live end-to-end (login + harvest against a real account) is still pending the account cool-down.
- Note: 3 tests are red independently of this feature (`CashflowFlowServiceTest` ×3 — pre-existing
  budget NPE issues; verified via `git stash`). `RevolutPocketServiceTest` and
  `SyncServicePocketTest` no longer exist — the PSD2 pocket-guess reconstruction they covered was
  removed on 2026-07-14 (see [Links](#links) below).

## Links

- Precedent ADR: [tr-auth slim sidecar](../decisions/2026-04-25-tr-auth-sidecar-slim-image.md)
- Related: [Bank Sync](./bank-sync.md), [Trade Republic](./trade-republic.md),
  [Encryption at rest](./encryption-at-rest.md), [Budget](./budget.md)
- Supersedes: [Revolut pockets reconstruction](../decisions/2026-06-28-revolut-pockets-reconstruction.md)
  — the PSD2 heuristic reconstruction was fully removed on 2026-07-14, this connector is now the
  only source of pocket data
