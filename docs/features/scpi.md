# Feature: SCPI shares

> Last updated: 2026-12-16

## Context

A SCPI share is paper property. It has no address and no floor area, so the open-data
estimator cannot price it. Folding it into `REAL_ESTATE` would either refuse it or, worse,
value it like a house.

## How it works

### Integration with 1.1.0 and V82

V82 already defines the PostgreSQL `SCPI` account type alongside `ASSURANCE_VIE`.
It also underpins the existing real-estate classification and wealth pyramid.
This feature extends that same type; it does not replace or recreate it. The
former main-based enum migration is redundant and is not replayed on 1.1.0.
V82 and all other migrations already present on the release branch remain unchanged.

The new `scpi_position` table stores the fractional quantity, the two prices and
the provider links. `ScpiPositionService` computes the existing account balance
from the withdrawal price instead of leaving it as a manually typed amount.
`SCPI` still does not enter `AccountType.isInvestment()`, while `ASSURANCE_VIE`
keeps its investment behaviour. Existing account metadata, translations and
wealth-allocation features from 1.1.0 are retained.

The consolidated change includes the manual slice originally reviewed in #158
and the two connectors in #159; it implements the manual requirements of #157
plus their read-only synchronization follow-up.

One Picsou account per vehicle, typed `SCPI`. The user enters the share count (fractional,
because a scheduled purchase or a reinvested dividend rarely lands on a whole share), the
subscription price and the withdrawal price.

The account balance is the withdrawal price times the share count, in euros. A SCPI
account is always manual and always `EUR`: the figure is not a foreign-currency cash
balance, and converting it again would double-count the exchange rate. Changing an
existing account into `SCPI` is refused while it still has holdings, because those
rows would keep being priced instead of the withdrawal value. The subscription price
is stored and shown beside that figure. It is never used as the balance: entry fees sit
between the two, and substituting one for the other would overstate net worth.

A missing withdrawal price leaves the previous balance alone and returns `PRICE_INCOMPLETE`.

After a manual SCPI save, the frontend invalidates account data, the dashboard, and history,
P&L and intraday queries that include the edited account. Aggregate queries for other accounts
stay cached. In demo mode, these responses read the editable account snapshot, so the new
withdrawal value appears on refetch during the same session. Past monthly values stay fixed.

`SCPI` is not an investment account. Quantity is not rebuilt from BUY/SELL. No holding row
is written in this version, so the hourly price job cannot send the ISIN to Yahoo.

The Immobilier filter lists `SCPI` next to physical property. The property summary reports
it as paper gross, outside the open-data gross and outside that gross's loan-to-value.

The wealth pyramid deducts both the physical-property debt and the SCPI debt
from the real-estate tier exactly once. Loan accounts themselves are skipped
there. Only physical-property debt enters the existing physical loan-to-value
indicator, so financing a SCPI does not change a house's LTV.

### Key files

- `backend-rs/src/ledger/model.rs` — `SCPI`, not included in `isInvestment()`
- `ScpiPositionService.java` — writes the withdrawal value
- `backend-rs/src/accounts/service.rs` — `PUT /api/accounts/{id}/scpi`
- `backend-rs/src/accounts/analysis/property.rs` — paper line, not DVF gross
- `frontend/src/components/scpi/AddScpiModal.tsx` — no address, no floor area
- `frontend/src/components/scpi/ScpiPositionFields.tsx` and `scpi-position-draft.ts` — the
  position's fields, shared by the add dialog and the "Edit position" dialog of the account page,
  so both ask the same things in the same order. Figures are shown with the member's decimal
  separator. Saving checks each field and marks the ones it cannot take: a share count of zero or
  more, prices of zero or more, the annual distribution and its frequency together or neither, a
  12-character ISIN, fund codes of 40 characters at most. The provider fund codes sit behind
  « Avancé », which opens on its own when picking a fund a sync saw fills one in, or when one of
  them is refused. A refused save is said inside the dialog; after a refused position, the add
  dialog completes the account it already created instead of creating a second one. An emptied
  fund code is sent as an empty string on an existing account, which detaches the fund, and as
  `null` on a new one.

### CORUM sync

A CORUM client-space connection fills the share count and both prices of accounts
that are already linked to one of its funds. It writes through
`ScpiPositionService.applySyncedPosition`, the same method the manual form uses, so the
withdrawal-price rule has one implementation and a sync cannot value a share differently.

Picsou models one account per vehicle while a CORUM contract holds several funds, so a
fund is matched to its account by `scpi_position.corum_fund_code`, unique per member. A
fund with no linked account is linked or created on the spot (see
[Account creation and linking](#account-creation-and-linking)). A
fund whose withdrawal price is missing still updates the share count but leaves the
balance alone and reports `PRICE_INCOMPLETE`, exactly as a manual entry would.

CORUM displays `quantity × subscription price`, which is not the withdrawal value. The
sync never uses that figure for a balance — see the
[CORUM sidecar ADR](../decisions/2026-09-26-corum-scpi-sidecar.md).

#### CORUM session and remembered credentials

`POST /api/corum/auth` takes `{login, password, remember}`; `remember` defaults to `false`. The
login form shows an unticked "Remember my credentials (encrypted)" checkbox, worded like
Revolut's. Ticked, the credentials are stored encrypted through `CryptoEncryption` in
`sidecar_session.encrypted_credentials` (added to `corum_session` by V127, moved by V142); unticked,
nothing is stored and a login replaces any session (and credentials) stored before. The status
exposes `credentialsRemembered`, a boolean, and never the credentials. The panel says so under
the session badge; "Disconnect" (`DELETE /api/corum/session`) deletes the session with its
credentials, and is the way to forget them. Deleting the member's last CORUM account does the
same: `AccountConnectionService` resolves to the CORUM connection both a `corum_life_*` account
and an SCPI account whose position is linked to a CORUM fund (`scpi_position.corum_fund_code`,
read before the delete clears it; such an account is manual and has no external id). It calls
`clearSession` once no other live account of either kind remains. It takes the member lock
(`lockMemberForAccountDeletion`) before writing the account, the same order as the sync's
`commitPortfolio`, so a deletion and a running sync cannot deadlock.

The sync follows `CmesSyncService`: when the sidecar answers `SESSION_EXPIRED` to the portfolio
read and credentials are stored, `reauthenticateAndFetch` logs in again through the sidecar's
`/initiate` (CORUM has no second factor), replaces the stored session and reads with it. One
re-login per run, never a loop: a fresh session that expires too ends the run as
`SESSION_EXPIRED`. Without stored credentials an expired session turns inactive and the panel
asks to reconnect, as before. `INVALID_CREDENTIALS` on the re-login clears the credentials (so a
rejected password is not replayed daily) and turns the session inactive. Stored credentials that no
longer decrypt or parse are cleared too (nothing could ever log in with them): the run still ends
as `SESSION_EXPIRED` and the status reports `credentialsRemembered: false`. A fresh session that
expires right after a successful re-login keeps them, since the password just worked.

Re-logins are throttled per member on the CORUM login budget (`RateLimitConfig.createCorumAuthBucket`,
5 per 15 minutes), in their own bounded store (`corumReloginBuckets`, keyed by member id), apart
from the per-IP `/api/corum/sync` bucket, so neither the daily sync nor repeated manual syncs can
replay the password faster than a person could type it. A throttled run calls nothing and ends as
`UPSTREAM_UNAVAILABLE`, not `SESSION_EXPIRED`: that code keeps the session active and the
credentials stored, so a later run logs in again once the budget refills instead of asking the
member to reconnect. Neither path logs the credentials or the exception that carried them, only its
type.

CORUM runs in the scheduled member sync (source `corum`). An active session is queued.
An inactive session is reported as
`NEEDS_REAUTH` (`SESSION_EXPIRED`, `INVALID_CREDENTIALS`), `FAILED` (another stored error) or
`SKIPPED_NOT_CONNECTED`, and never retried. A login still waiting on CORUM when the member
disconnects stores nothing: `clearSession` bumps the member's auth generation under the member
row lock, and `authenticate` refuses with `SESSION_EXPIRED` once it sees the change. See the
[addendum to the CORUM Life ADR](../decisions/2026-11-05-corum-life-sync.md#addendum-2026-11-05-remembered-credentials-and-the-daily-sync).

The same login can hold CORUM Life (assurance-vie) contracts. The sync reads them in the same
session and commits them with the SCPI funds, one `ASSURANCE_VIE` account per contract. That
side is not a SCPI and is documented in [CORUM Life sync](./corum-life.md).

### Sofidy sync

A Sofidy Espace Associé connection fills the share count and the withdrawal price of
accounts already linked to one of its funds, through the same
`ScpiPositionService.applySyncedPosition` the manual form and the CORUM sync use.

The login is two steps, not one: Sofidy always emails a six-digit code and refuses the
session until it is typed, so `/api/sofidy/auth/initiate` returns a process id and
`/api/sofidy/auth/complete` opens the session. Neither the password nor the code is
persisted — only the sidecar's cookie jar, encrypted.

The daily job and the optional startup sync use the active session to call
`/positions`. They skip pending email challenges and never start a login. After
`SESSION_EXPIRED` the member must sign in again. How long a real session
survives between imports remains unverified. During a member sync, Sofidy
and CORUM can [retry a portfolio read once](bank-sync.md#recovering-a-snapshot-after-a-brief-outage)
after a brief outage. This never repeats a CORUM login or a Sofidy email challenge.

Funds are matched by `scpi_position.sofidy_fund_code`, Sofidy's own `Code_Produit`
(`DY` for SOFIDYNAMIC), unique per member, with the same two rules as CORUM: a fund with
no linked account is linked or created, and a fund whose withdrawal price is missing still updates
the share count while leaving the balance alone and reporting `PRICE_INCOMPLETE`.

Sofidy publishes no subscription price, so a synced position carries the quantity and
the withdrawal price only; the subscription price stays whatever the manual entry
recorded. See the
[Sofidy sidecar ADR](../decisions/2026-09-27-sofidy-scpi-sidecar.md).

The positions come from the portfolio table in `3,clients.html` on purpose. The portal
loads no data over XHR, and its two Excel exports (fund movements, dividends) carry
neither the withdrawal price nor the list of product codes. The ADR's data-flow
assessment records what was observed (#422).

### Louve Invest sync

A Louve Invest connection reads the SCPI shares bought through that distributor from Louve's
official MCP server, with an OAuth grant limited to `portfolio:read`; there is no sidecar and no
password. Funds are matched by `scpi_position.louve_fund_code` (Louve's `scpiUrlId`, `aurore`),
unique per member, through the same `ScpiFundReconciler` and `applySyncedPosition`. The
withdrawal price is the fund sheet's, cross-checked with the line's own value (the lower one
wins when they disagree), the subscription price, the management company and a valid ISIN are
filled in, and the distribution per share is the published rate times the subscription price.
A line held in nue-propriété or usufruct is not valued (`UNSUPPORTED_OWNERSHIP`). See
[louve-invest.md](./louve-invest.md).

### Account creation and linking

Since [#232](https://github.com/Cloeille/picsou-finance/issues/232), a sync does not need a
pre-made account. `ScpiFundReconciler` takes each fund of a complete snapshot:

1. ignored by the member → nothing written, `IGNORED`;
2. already linked → updated, `UPDATED` (or `PRICE_INCOMPLETE` without a withdrawal price). An
   account the member turned into another type is kept by hand: nothing written, `IGNORED`, and
   the other funds still sync. Turning it back into a SCPI resumes its sync;
3. one manual SCPI account, linked to no fund, named like the fund label after
   normalization (case, accents, punctuation) → linked, `LINKED`; two or more → `AMBIGUOUS`,
   nothing linked or created. For a distributor (Louve Invest only), a name made of the
   distributor and the fund label ("Louve Invest - Aurore") matches too, and counts towards
   `AMBIGUOUS` like the bare label;
4. otherwise → a new SCPI account named after the label, `CREATED`.

A fund the member had and the provider no longer lists is reported `MISSING_AT_PROVIDER`;
its account is kept. Sofidy still writes such a linked fund at zero shares (its ADR, point
8); CORUM and Louve Invest leave it untouched. A Louve line in dismembered ownership is
reported `UNSUPPORTED_OWNERSHIP` and writes nothing, not even to an account already linked. Positions linked by hand before V115 count too, so the first
sync after the upgrade can report an old fund as missing; it only reports it.

A snapshot whose currency is not `EUR`, or that has none, is refused as `INVALID_DATA`
before any account is created or updated: the reconciler stores every figure as euros.

`scpi_provider_fund` (V115) keeps one row per member, provider and fund code: the
`ignored` tombstone and the latest outcome. Deleting the account of a linked fund, clearing
its code on the form, or "Ignore this fund" on the SCPI detail sets the tombstone, so the
next sync does not bring the account back. Typing or picking the code again lifts it.
`GET /api/scpi/funds` returns these rows. The sync panels read them to show "3 funds
found — 2 accounts created, 1 updated", and a run that applied nothing is shown as a
warning. `AddScpiModal` offers the unlinked funds as a pick list.

See the [ADR](../decisions/2026-10-16-scpi-sync-creates-accounts.md).

### Flow

```
PUT /api/accounts/{id}/scpi   (or the MCP tool set_scpi_position)
  └─ withdrawal price present?
       ├─ yes → balance = withdrawal price × share count, status OK
       └─ no  → previous balance kept, status PRICE_INCOMPLETE
```

An MCP client records a position with `set_scpi_position` (`accounts:write`), which calls the
same `ScpiPositionService.save` and never sends a CORUM or Sofidy fund code. See
[mcp-server.md](./mcp-server.md).

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Own account type | A share is not a house | `PropertyKind.SCPI`, which the estimator would have to special-case forever |
| Withdrawal price as the balance | That is what could be sold | Subscription price, which includes entry fees |
| No `account_holding` yet | The price job quotes every holding ticker | A holding keyed by ISIN, which Yahoo would then be asked to price |

## Gotchas / Pitfalls

- A transaction on a SCPI account (a dividend noted by hand) is recorded but never moves the
  balance: `AccountType.isLedger()` is false for `SCPI`, so `ManualTransactionService` skips its
  cash-ledger recomputation and snapshot rebuild, and the Actual Budget and HomeBank imports
  refuse it as a target. Summing the transactions would replace the withdrawal value with the
  dividends.
- `CORUM_AUTH_URL` is bound in both backend configurations. The development default
  uses loopback port 8006, avoiding BoursoBank's 8004 and Fortuneo's 8005. Compose uses
  the internal service name on port 8001; no new sidecar port is published to the host.
  `SOFIDY_AUTH_URL` defaults to `native://sofidy-auth` everywhere: the app serves Sofidy
  in-process. An explicit `http://` value still routes to an external container.
- The backend and CORUM share the `APP_SIDECAR_API_KEY` every
  `*-auth` sidecar requires. See
  [docker-deployment.md](./docker-deployment.md#sidecar-shared-secret--app_sidecar_api_key)
  for the contract: startup refusal, the `/health` exemption, and the 401
  challenge that separates a key mismatch from a provider login or session
  failure.
- `V82` already adds `SCPI` and `ASSURANCE_VIE` on 1.1.0; do not add the enum twice.
  The appended migrations are `V104` (`scpi_position`), `V105` (`corum_session`)
  and `V106` (`sofidy_session`), both folded into `sidecar_session` by `V142`, above the base branch's `V103`. `V115`
  (`scpi_provider_fund`) follows V114 (`account_holding_provider_price_date`) on the base branch.
  `V127` adds `corum_session.encrypted_credentials`, which `V142` copies into `sidecar_session`.
  `V153` adds `louve_fund_code`, the `LOUVE` provider and the `UNSUPPORTED_OWNERSHIP` outcome.
- Deleting a SCPI account tombstones its funds. Without that, the next sync would
  recreate it, since a sync now creates the account of any fund it has not linked.
- Adoption is unique-match only and never fuzzy. An account renamed away from the
  portal label gets a second, synced account rather than a guessed link.
- A generic account edit does not overwrite a SCPI balance. `ScpiPositionService` owns it.
- A linked loan on a SCPI reduces paper net, not the physical property's net.
- A CORUM contract holds several funds, so one client-space session writes to several
  accounts. They are matched by fund code, not by contract.
- A Sofidy fund row carries no subscription price, so `subscription_price_eur` keeps
  whatever the manual entry recorded. The portal has no such column.
- A Sofidy login is always two steps. A single-call flow would show the user a
  connected panel while the portal was still waiting on a verification code.
- The empty unit-value cell in the Sofidy portfolio prints its `€` mark, so an
  empty-string check reads a missing price as a parse failure.
- A positive, negative or unreadable portfolio total with missing lines is refused,
  not stored as an empty portfolio. CORUM also refuses a fund whose displayed value
  is missing, and the Java sync repeats the envelope check so a stale sidecar cannot
  skip it. A Sofidy row with too few cells is a format change, not a row to skip.

## Tests

- `ScpiPositionServiceTest` — fractional shares, withdrawal value, missing price, wrong type
- `AccountToolsTest#setScpiPosition_*` — the MCP tool delegates to the form service, never
  sends a fund code, keeps omitted distribution fields and rejects what `@Valid` rejects
- `ManualTransactionServiceTest#*_valuedAccount_*` — adding, editing or deleting a transaction
  on a SCPI, a property or an employee-savings plan keeps its value and its snapshot history
- `ScpiFundReconcilerTest` — first sync creates, second updates without a duplicate,
  same-name manual account linked, two matches ambiguous, ignored fund not recreated,
  vanished fund reported and kept, missing price reported
- `CorumSyncServiceTest` / `SofidySyncServiceTest#queueSync_refusesASnapshotNotInEuros` — a
  snapshot in another currency, or with none, writes nothing
- `ScpiFundServiceTest` — ignore unlinks but keeps the account, restore lifts the tombstone
- `ScpiSyncSessionPostgresTest#corumSyncCreatesTheAccountOnceAndDoesNotRecreateADeletedOne`
  — the same rules on the real schema
- `ScpiSyncSummary.test.tsx` — per-fund counts, a run with nothing applied is a warning
- `ScpiDetailSection.test.tsx` — the position without the value the page already states, a
  fund code only once a sync set one, the distribution label without its input's unit, the date
  of entitlement formatted; editing, linking and ignoring a fund; the distribution pair marked
  when half set; a refused save said in the dialog; an account with no position asked for one
- `AddScpiModal.test.tsx` — the two prices and no address; the funds a sync saw, the name and
  code filled from one; missing name, share count and frequency marked; a 12-character ISIN; a
  decimal comma sent as a number; a refused position said in the dialog, the retry completing
  the same account
- `ScpiPositionServiceSyncTest` — a synced share is valued at the withdrawal price, not
  CORUM's displayed figure
- `RealEstateSummaryServiceTest` — a share stays out of the open-data gross
- `SofidyAdapterTest` — the two-step login, a rejected verification code, a fund
  without a withdrawal price, a complete empty portfolio, an untrusted flag
- `backend-rs/tests/integration/native_sidecars_a.rs`
  (`sofidy_positions_parser_covers_all_validation_rules`) — the real page shape, a row
  with no product code refused, a missing unit value, a total that does not reconcile,
  a truncated row refused rather than read as an empty portfolio
- `services/corum-auth/test_positions_parser.py` — a missing displayed value, a
  negative envelope, and a positive total with no lines are refused
- `CorumSyncServiceTest` — a stale sidecar whose displayed values miss the envelope
  writes nothing; entry fees do not fail the envelope check
- `ImpersonationControllerTest` — an activated member cannot be impersonated, a
  managed-member override is the id passed downstream, a co-owner can read ownership
  but cannot replace it
- `backend-rs/tests/integration/native_sidecars_a.rs`
  (`sofidy_contract_outcomes_retry_and_redirect_security`) — the routes, the 2FA
  handshake, the codes the connector depends on, and redirects off the portal refused
- `services/corum-auth/test_sidecar_auth.py` — missing, empty and wrong keys,
  authenticated dispatch, public health and fail-closed configuration

Sofidy runs in-process (`native://sofidy-auth`), so it has no shared-key boundary and
no request log of its own.

## Links

- Related ADR: [A SCPI share is not a property](../decisions/2026-09-23-scpi-not-a-property.md)
- Related ADR: [CORUM client space fills existing SCPI accounts through a browser sidecar](../decisions/2026-09-26-corum-scpi-sidecar.md)
- Related ADR: [Sofidy Espace Associé fills existing SCPI accounts through a browserless sidecar](../decisions/2026-09-27-sofidy-scpi-sidecar.md)
- Related ADR: [CORUM and Sofidy syncs create and link their SCPI accounts](../decisions/2026-10-16-scpi-sync-creates-accounts.md)
- Related ADR: [CORUM Life contracts sync as one assurance-vie account each](../decisions/2026-11-05-corum-life-sync.md)
- Related ADR: [Louve Invest through its official MCP server and OAuth, not a sidecar](../decisions/2026-11-17-louve-invest-official-mcp.md)
- Related feature: [Louve Invest SCPI sync](./louve-invest.md)
- Related feature: [CORUM Life sync](./corum-life.md)
- Ticket: https://github.com/Cloeille/picsou-finance/issues/157
- Ticket: https://github.com/Cloeille/picsou-finance/issues/232
