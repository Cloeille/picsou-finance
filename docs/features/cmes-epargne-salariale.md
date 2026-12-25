# Feature: Crédit Mutuel / CIC Épargne Salariale sync

> Last updated: 2026-12-25

## Context

Crédit Mutuel Épargne Salariale runs the saver's spaces for Crédit Mutuel and CIC employee
savings, one platform on two hosts: `www.creditmutuel-ere.fr` for Crédit Mutuel savers and
`www.cic-ere.fr` for CIC savers. Their accounts are separate (a cic-ere.fr access code is
"inconnu" on creditmutuel-ere.fr), so the login says which site it is for. Neither has a public API
or is covered by PSD2. The `cmes-auth` sidecar reads it the way a saver's browser does, and Picsou
imports one `EMPLOYEE_SAVINGS` account per plan (PEE, PEG, PERCOL…), with each fund as a holding.

Since November 2026 the site is "Crédit Mutuel Épargne et Retraite Entreprises": the login is
unchanged, and the saver's space moved from `/epargne-salariale/fr/epargnants/` to
`/fr/epargnants/espace-client/epargne-salariale/`. A login lands on a dashboard common to employee
and retirement savings (`/fr/epargnants/espace-client/tableau-de-bord/`); the logout link that
tells a logged-in page is the one with class `ei_tpl_ident_logout`. The page header no longer
shows the employer and the saver number.

Some Crédit Mutuel savers are still served the former space: the site redirects the new situation
address to `/epargne-salariale/fr/epargnants/tableau-de-bord/`. The connector then reads
`mon-epargne/situation-financiere-detaillee/index.html` under that former space, whose plan tables
are the same. The former dashboard may not name the employer: these accounts then carry none.

`www.cic-ere.fr` has the same login (`/fr/identification/authentification.html`, the same
`bloc_ident` form, the same logout class), but as of December 2026 its saver's space is still the
former one, so the connector asks for its situation page and its dashboard there directly, and
reads them with the same parsers. The new prefix there answers with the dashboard, which has no
plan table. A live login and read of one plan confirmed this; whether its dashboard title carries
the employer was not checked, and the plans are imported without one if it does not.

## How it works

### Sidecar (`services/cmes-auth`, browserless)

The pages are server-rendered and the login is a plain form with no captcha, so the sidecar
speaks HTTPS with `httpx`, on the shared `sidecar-python` base.

Every body (`/initiate`, `/complete`, `/positions`) takes an optional `bank`: `CREDIT_MUTUEL`, the
default, or `CIC`. Each site has its own host, saver-space prefix and store of pending second
factors, so a confirmation started at one cannot be completed at the other; any other value is
refused before the site is called. The in-process connector (`backend-rs/src/native_sidecars/cmes.rs`)
takes the same field. `CMES_BASE_URL` and `CIC_ERE_BASE_URL` override the hosts, for tests.

1. **Login**: `POST /fr/identification/authentification.html`, form `bloc_ident` (`_cm_user`,
   `_cm_pwd`, `flag`, `_charset_`). The landing page tells a wrong password, a notice that only
   the saver can clear (`ACTION_REQUIRED`) and a second factor apart. A locked access reads as a
   wrong password (`INVALID_CREDENTIALS`), and so does "Votre code d'accès est inconnu ou votre
   mot de passe est faux.", which the site shows outside any error banner. A refusal the
   connector cannot name -- an unknown banner, the login form shown again with no text it knows
   -- is `ACTION_REQUIRED` too; it no longer reads as `UPSTREAM_FORMAT_CHANGED`. The banner or
   the new text is logged, personal details masked. The rules are shared with CIC: see "Refused
   logins" in [cic-banking.md](cic-banking.md).
2. **Mobile confirmation**: on `premiers-pas/authentification-forte` (or `validation.aspx`), the
   page script carries a `transactionId` and the URL of `SOSD_OTP_GetTransactionState.htm`.
   `/complete` polls it until `VALIDATED`, then submits the page form. This is the choreography the
   platform uses on its banking sites, as documented by woob's `creditmutuel` module; it is
   reimplemented, not copied. A request not approved within 120 s is withdrawn from the phone
   (`SOSD_OTP_CancelTransaction`).
   **Code by SMS** (seen live on a CIC saver's access): the same page instead holds a form with
   `otp_password`. `/initiate` answers `mfaType: "SMS"`, `/complete` posts the code with the
   page's hidden fields and its named submit button, `_FID_CheckOrDeliverBackup`, as the browser
   sends it. That button is what checks the code: a post without it only refreshes the page, and
   the site answers it by sending a new SMS. A wrong code brings the same form back with an error: `INVALID_OTP`, and the attempt
   stays open for another try (if the pending pool is full it cannot be kept, and is disposed of).
   Digipass and Safetrans answer `MFA_TYPE_UNSUPPORTED`. A polling request that fails, or that
   answers without a state (an HTTP error status, or a redirect elsewhere), withdraws the
   confirmation from the phone before reporting the error, like the timeout does. HTTP 429 and
   5xx read as `UPSTREAM_UNAVAILABLE`; any other answer without a state as `AUTH_ATTEMPT_EXPIRED`.
   An unknown polling state is also withdrawn before it is reported as
   `UPSTREAM_FORMAT_CHANGED`.
3. **Remembered device**: once the second factor is passed, the site sets `auth_client_state`,
   which spares the confirmation for a while (90 days on the banking sites of the same platform).
   `/initiate` accepts the previous session and replays that cookie only, so a re-login with
   stored credentials completes without anyone at the phone.
4. **Positions**: the employee-savings dashboard (`tableau-de-bord/index.html`) gives the
   employer, in its title "Mon épargne salariale <employer>". A title worded otherwise, or a
   dashboard the site does not serve, gives no employer, as the old header could. An expired
   session or an unavailable site there fails the read like any other page, rather than
   renaming every account until the next sync.
   `mon-epargne/situation-financiere-detaillee/index.html` lists each plan's total
   and each fund's value and gain percentage. Units, unit value and gain in euros are only on the
   fund's own pages: posting the page form with the fund's
   `_FID_GoFundSummary_selectedFundIndex:<n>` button lands on its "Synthèse" tab
   (`synthese-du-support.html`, which carries the fund code, usually no ISIN), whose "Mon épargne"
   tab (`epargne-sur-le-support.html`) holds the rest. Each fund starts from a fresh situation page,
   since the form carries the page state, and the button is sent with the value it was served
   with. A fund page that lands on the login or strong-authentication page reads as
   `SESSION_EXPIRED`, so the backend logs in again.
5. **Plan ids**: `cmes_<label slug>-<digest>`, where the digest is the first 16
   hex characters of the SHA-256 of the plan's full label. The id depends on that label only,
   never on the other plans listed beside it, so a plan keeps its id when
   another plan opens or closes. The slug (40 characters at most) is for a human reading the
   table; the digest keeps apart labels that slug alike ("ACME+A" and "ACME A"). The page never
   lists one label twice, and `/positions` refuses a fetch where two plans would share an id
   (`UPSTREAM_FORMAT_CHANGED`). The site shows no plan identifier of its own: the plan rows only
   carry positional ids. Builds before the move of November 2026 put the saver number after the
   prefix (`cmes_<number>_<label slug>-<digest>`); the site no longer shows it, so the backend
   compares ids with that number taken out (see below).
   Earlier builds used `cmes_<number>_<KIND>` (or the name slug for a plan without a kind),
   adding the name slug (`cmes_<number>_<KIND>-<name slug>`) when another plan of the same fetch
   shared the kind. That id changed as plans came and went, and "Plan d'épargne entreprise" and
   "Plan d'épargne interentreprises" could take each other's. Which of the two a plan got hung on
   the plans listed at its last old sync, which the current fetch cannot know, so each plan
   carries `legacyExternalIds`, both ids those builds could have given it, without the saver
   number (`cmes_<KIND>`, `cmes_<KIND>-<name slug>`). The ids alone prove
   nothing; the backend also checks the name (see below). The field can go once every deployment
   has synced on this version.

Every read is reconciled: the funds must add up to the plan total, units × unit value must give
the fund value, and the fund page must agree with the situation page. Anything else fails the
sync and keeps the last good snapshot. Unexpected pages are logged by path and field names only,
never values.

### Backend

The site is stored with the credentials: a Crédit Mutuel login stores and sends `{login, password}`
as before (so a session stored by an earlier version reads as Crédit Mutuel), a CIC login stores
`{"cic": {login, password}}`, where a version without CIC support, which reads the top-level pair
only, finds no credentials. A re-login and every read go to the site of the stored credentials;
credentials naming a site this version does not know are never sent anywhere, and the sync ends as
`SESSION_EXPIRED`. A login does not replay the stored session of the other site: its cookies mean
nothing there. No schema change. Both sites' plans keep the `cmes_` ids and the
`Crédit Mutuel Épargne Salariale` provider: the platform and its operator are the same, and a member
still has one CMES login. A member who moves that login to the other site keeps the account of a
plan whose label is the same on both (the id comes from the label alone); the first site's other
plans close at zero on the next sync, as unlisted plans. A plan deleted by hand stays deleted for
both sites: the other site's plan with the same label has the same id and is skipped too, until the
deleted account is restored from **Deleted accounts** in the settings. A rejected stored password
clears the credentials, and with them the stored site: the saved session is then replayed by no
later login, at either site, and the next login asks for the second factor again.

A version without CIC support finds no credentials in a CIC session, so it never sends them to
Crédit Mutuel; it reads the session at Crédit Mutuel, though, where it expires. Disconnect CIC
Épargne Salariale savers before downgrading to such a version.

`CmesSyncService` follows `AmundiSyncService` for the import and `BoursoSyncService` for the
session: credentials are stored encrypted (`sidecar_session.encrypted_credentials`, added to `cmes_session` by V117 and moved by V142), and a
sync whose session expired logs in again with them, passing the previous session for its
remembered-device cookie. The site's sessions last minutes, so this is the normal path of the
daily 08:00 sync (`MemberSyncService`, source `cmes`). The session turns inactive and the UI asks the saver to reconnect when the site asks for a new
confirmation, or refuses the stored login for a reason the connector cannot name (`ACTION_REQUIRED`,
#1378): replaying the password every day could lock the access. The credentials
are kept for that reconnection. A rejected password clears them, so it is not replayed daily, and
turns the session inactive too.

During a second factor the password waits in memory (`pendingCredentials`, 10 min) until the
attempt completes; expired entries are evicted every minute. `/auth/complete` is refused with
`AUTH_ATTEMPT_EXPIRED` when no live entry exists for the attempt (expired, or lost to a backend
restart), so it can never replace the stored session and its credentials with a session that
could not log in again. Rate limits per IP: `/auth/initiate` 5 per 15 min (each call sends the
password to the site, which locks an access after a few failures); `/auth/complete` has its own
budget of 10 per 15 min.

An account still carrying the plan's own id with the saver number
(`cmes_<number>_<label slug>-<digest>`) moves to the new id on the first sync whatever its name:
that id names one label exactly and a member has one CMES login, while the name carries the
employer, read from another page since the number went away. A plan deleted under that id stays
deleted, unless a live account carries the same id under another saver number. An account
carrying one of the plan's `legacyExternalIds` once the saver number is taken out
(`cmes_<number>_<rest>` reads `cmes_<rest>`; the number runs to the last `_`, since what follows
it never holds one) moves to the new id too, but only if its name
carries the plan's label: the label alone or "<label> — <employer>", whatever the employer (it
may be worded otherwise since it moved page), and a name cut at 100 UTF-16 units (99 before a
character of two units) counts if what is left of it is the start of "<label> — ". Those builds cut the id, number included, at 100
characters; such an id is compared as a prefix. Same row, so its snapshots and history stay with the plan, and the
close-at-zero below does not see it as unlisted. The name check is what keeps a closed plan's
history from passing to another plan of its family (it is now a label check): when a PEE synced alone as `cmes_<n>_PEE`
has closed and an interentreprise plan now names that id too, the old account is closed at zero
and the new plan starts its own. The matches are resolved before any write. An old account several
plans match goes to the one whose own numbered id it carries, else to the one named exactly like
it, else to the one with the longest label ("PEE — X" over "PEE"); a deletion under a legacy id
is assigned the same way. Only a tie fails the sync with `INVALID_DATA`, every account left as it
was. A plan two old
accounts match (it already changed id once) takes the one carrying its own numbered id, else the
one synced last, else at an equal sync time the one with a non-zero balance; the other closes at
zero. An old account renamed since its last sync matches nothing: it closes at zero and the
plan starts a new account, splitting its history rather than risking another plan's. A plan
whose account was soft-deleted under its new id, or under an earlier id with its label, is not
imported again, whatever the provider of the deleted account. A deletion under the new id wins even when an earlier account still matches:
an upgrade that found two old accounts moves one and leaves the other at zero, and deleting the
moved one must not let the other bring the plan back. That leftover account closes at zero with
the unlisted plans, as does any earlier account a plan matched but did not take over (it has an
account under its new id already).

Without the saver number, two CMES logins of one member (one replacing the other) whose plans
share a label also share their ids: the second login's plan takes over the first one's account.
The session table allows one CMES login per member, so this only happens on a change of login.

Imported accounts are found by their `cmes_` external id, since the member can edit the provider.
A plan that a complete fetch no longer lists (closed or transferred) is closed at zero, unless the
member converted its account to a manual one: balance 0, holdings removed, a zero snapshot for the
day. One converted to an SCPI or a peer loan is left alone while CMES still lists its plan too (of
another type, it is synced again and stops being manual), and a plan listed under a new identifier
does not inherit it: it gets an account of its own. A closed account is not soft-deleted,
since a soft-deleted account reads as removed by the user and is never imported again; a plan that
reappears is updated normally. Only complete fetches get there: an empty list or a plan flagged
incomplete fails the sync first.

Fund tickers are the ISIN when there is one, else `CMES-<fund code>`, else the label slug. They are
never priced from market quotes: the provider is in `providers::NEVER_MARKET_PRICED` (as Natixis),
so valuation, the 24H chart and the range P&L never use a market quote for them, not even by ISIN,
and the holdings keep the site's valuation (including after editing a line's buy-in). The hourly
price refresh and the price backfill leave out their tickers: a `CMES-` code is quoted nowhere, and
asking Yahoo for it only got a 404 on every read. A fund's ISIN is still refreshed and backfilled,
for the price history its holding chart shows. The weekly security-profile and dividend passes and
the prefetch before a write on the account still list the tickers, and so does the holdings page,
which asks `/api/prices` for live prices of every line. None of them asks Yahoo for a
price: `YahooFinance::supports` refuses the `CMES-` and `NATIXIS-` codes (`providers::is_fund_code`),
and the price, history, intraday, profile and logo paths check it. The weekly dividend pass leaves
them out too, so neither Yahoo nor Nasdaq is asked for their dividends. The composition lookup
(Boursorama) and the crypto probe are other paths, left as they were. A fund with neither an ISIN
nor a code keeps its label slug as ticker and can still be asked.

### Frontend

`CmesPanel` is a `SidecarSessionPanel` with `appPush`: login form with a site choice (Crédit
Mutuel by default, or CIC; brand names and hosts, not translated), then either a waiting state
while the saver confirms on the phone or a field for the SMS code, depending on `mfaType`. Tab `cmes` on `/sync`.
With `otpRetryable`, a wrong SMS code keeps the attempt and the panel stays on the code form.

The "Sync all" modal lists CMES: a live session syncs in place (`POST /cmes/sync`), also from
the "Sync all" button. An expired session routes to the `cmes` tab, including one whose first
sync expired before any account was created (a stored session is never `IDLE`). Demo mode
answers every `/cmes/*` call with the disconnected status (`frontend/src/demo/index.ts`), so the
modal lists no CMES row there.

### Other surfaces

- **Account deletion** (`AccountConnectionService`): `cmes_` accounts resolve to the member's
  CMES connection. Deleting the last one also deletes the session and its stored credentials
  (`clearSession`), so the scheduled sync stops; while another plan remains, the session stays.
  `clearSession` also cancels a login still waiting on the bank: it bumps the member's auth
  generation, which `initiateAuth` read before calling the sidecar, and the session is stored
  only if the generation is unchanged. The check and the insert share one lock with
  `clearSession`, so a phone approval or a remembered-device login that lands after the removal
  stores nothing and answers `AUTH_ATTEMPT_EXPIRED`. A login that lands after the removal asking
  for a second factor is refused the same way before its password is put in `pendingCredentials`.
- **MCP**: `get_sync_status` reports a `cmes` line, with `INVALID_CREDENTIALS` read as
  `NEEDS_REAUTH` like `SESSION_EXPIRED` (the rejected password was cleared, only the saver can
  give it again). `trigger_broker_sync` includes `cmes`.
- **Instance status**: `cmes-auth` is probed on the `sidecar-python` base whenever a CMES session
  is stored; `/health` reports the base from `PICSOU_SIDECAR_BASE`.

## Key files

- `services/cmes-auth/{main.py,situation_parser.py,fund_parser.py}` and their tests; shared
  Euro-Information login and second-factor handling in
  `services/base/euro_information/{client.py,forms.py}`.
- `SidecarBank.CMES`, `CmesAdapter.java`,
  `CmesSyncService.java`, `backend-rs/src/connectors/cmes/mod.rs`, `backend-rs/src/connectors/sidecar/session.rs`,
  `backend-rs/migrations/V117__cmes_session.sql`, `V120__cmes_session_invalid_otp.sql`.
- `frontend/src/components/sync/CmesPanel.tsx`, `features/sync/{api,hooks}.ts`.
- No proxy timeout applies since #342 (Tomcat has none): the confirmation of
  `/api/cmes/auth/complete` can take two minutes, and the backend bounds its own wait.

## Deployment

The `cmes-auth` image is built on `services/base` (target `python`) like the other browserless
sidecars and published as `ghcr.io/cloeille/picsou-finance/cmes-auth`. It serves only with
`APP_NATIVE_SIDECARS=false`: by default the app runs the connector itself. Compose starts it with no
published port; the backend then reaches it at `http://cmes-auth:8001` with
the shared `APP_SIDECAR_API_KEY`. See `docs/features/docker-deployment.md`.

## Not covered yet

- Operations history, and the per-maturity breakdown (availability dates) of each fund.
