# Feature: Finary Import

> Last updated: 2026-12-24

## Context

Finary is a French personal finance app. Picsou supports importing data from Finary via two methods: uploading an xlsx export file, or direct API sync using Finary credentials. Both methods use a two-phase flow (preview then execute) to let users review and map accounts before committing. Once accounts are mapped, a one-click auto-sync skips the mapping UI and syncs in the background, running daily via the scheduler.

## How it works

### Two import paths

**1. XLSX file import** (`FinaryImportService`)

The user exports their Finary data as an xlsx file and uploads it via the API. The file contains sheets per asset category (Checkings, Savings, Investments, Real Estate, Cryptos, Fonds Euro, Commodities, Credits, Other Assets, Startups) plus a Transactions sheet.

- **Preview**: `preview(MultipartFile)` parses the xlsx with Apache POI, extracts accounts and transactions, generates a UUID `fileToken`, stores parsed data in a `ConcurrentHashMap` cache, and returns account previews with suggested types and existing Picsou accounts for mapping.
- **Execute**: `executeImport(FinaryImportRequest)` retrieves cached data by `fileToken`, applies user mappings (SKIP / MAP_EXISTING / CREATE_NEW), creates accounts, reconstructs balance snapshots from transactions, and imports transactions.

**2. Direct API sync** (`FinaryApiSyncService`)

Authenticates directly with Finary via Clerk (their auth provider) and fetches accounts + transactions through the Finary API.

- **Login checks the credentials**: `POST /api/finary/login` runs the Clerk sign-in (environment, client, sign_ins) before it stores anything. Credentials Clerk refuses answer 422 "Invalid Finary credentials…" and leave no session, so the login form stays on screen with the error. A sign-in that stops at `needs_second_factor` has accepted the password: the credentials are stored and the TOTP is asked at preview time. Clerk is unreachable → 502, nothing stored. Before 2026-12-10 login stored unchecked credentials and reported the session as connected, which hid the login form behind a session that could never sync.
- **Refused credentials are forgotten**: on the password step (POST `sign_ins`) only, a Clerk 401, or a 422 whose error code is `form_password_incorrect` or `form_identifier_not_found`, is `Failure::InvalidCredentials`. A 401 on a later step (second factor, session touch, tokens) is about Clerk's sign-in or session: it still answers 422 "Invalid Finary credentials…" but keeps the stored credentials. When a preview or an auto-sync meets it with stored credentials (password changed on Finary, or saved before login checked them), the session is deleted and the 422 is returned; the frontend re-reads `/api/finary/status` and shows the login form again. Any other failure keeps the session. Clerk's 422 codes are read from the error body, which never reaches the message (it can hold auth material).
- **Authentication**: `FinaryApiClient.authenticate()` performs a 6-step Clerk OAuth flow: GET environment, GET client, POST sign_ins, (optionally POST TOTP), POST session touch, POST tokens. Returns a JWT for API calls.
- **TOTP/2FA handling**: When Clerk returns `needs_second_factor`, the backend throws `TotpRequiredException` → HTTP 403. The frontend detects 403 on the preview mutation, shows a TOTP input field, then retries with `?totp={code}` as query parameter.
- **Preview**: `preview(totp)` authenticates, fetches accounts from all 10 portfolio categories **plus the dedicated `/loans` endpoint** (loans are not exposed as a portfolio category), fetches transactions (paginated, 200 per page), caches everything with a `syncToken`, returns previews.
- **Execute**: `execute(syncToken, mappings)` retrieves cached data, applies user mappings, creates/updates accounts, imports holdings (positions) and transactions.

### Account mapping

Both paths present the user with a mapping screen where they choose for each Finary account:

- **SKIP** -- Ignore this account entirely.
- **MAP_EXISTING** -- Link the Finary account to an existing Picsou account (balance is updated). The balance typed when that account was added is no longer its first statement (`snapshots::forget_opening`).
- **CREATE_NEW** -- Create a new Picsou account with user-specified name, type, provider, and color.

Finary rarely has the whole ledger, so the balance it gives a manual cash account (loans excepted) becomes the account's opening statement of that day (`manual_ledger::open_from_source`): a transaction typed afterwards moves that balance instead of replacing it by the sum of the rows. Each sync or import replaces the opening of the previous one, whose day goes back to a plain point. A statement the member typed is left alone, the same day included: typing over an opening makes it theirs (`snapshots::mark_corrected`), and the days before still lead up to it. It counts the rows Finary gives for that day (`manual_ledger::counted_days`). The point keeps what the lines cost, when Finary gives some to an account of another kind (precious metals). Without an exchange rate there is no opening until the next sync.

The balance a sync or an import gave a cash account stays when the history is rebuilt, up to the oldest transaction Finary gave: it is what Finary said that day, and a transaction the member adds does not say otherwise. The days before it that have a transaction lead up to it, less the transactions of its day already stored when Finary gave it. From that oldest transaction on, Finary's transactions draw the days. Such a point is DERIVED with a `statement_entered_at`, the instant of the sync (`BalanceSnapshot::is_given`); the ones the daily job writes come from the account's own balance, so they have none and are drawn again. V181 marks the points recorded before that, except on an account with a transaction entered by hand. A property and a loan are drawn from their own terms.

What another account is worth (securities, crypto, employee savings) does not follow from its transactions, so the value recorded on a day stays (`manual_ledger::kept_points`), unless it repeats the one before or misses a transaction of that day or earlier that Finary only gave later. The other days with a transaction lead up to the next value kept, or to today's balance after the last. A value written before Finary gave any transaction is passed over: the movements that come after it lead up to the next value kept.

Type suggestions are auto-computed from the Finary category via `FinaryPersistenceHelper.suggestTypeFromDisplayCategory()` or `suggestTypeFromApiCategory()`.

### Holdings (API sync only)

On execute / auto-sync, `FinaryHoldingsImporter` reads positions already nested on each account DTO:

| Finary list | Picsou |
|---|---|
| `securities` | holding; ISIN → OpenFIGI ticker, else ISIN / symbol / slug |
| `cryptos` | holding; ticker = crypto `code` (BTC, REG, RealT slug…) |
| `fonds_euro`, `generic_assets`, `scpis`, `precious_metals` | holding; ticker `FINARY_<sanitized name>` |
| `fiats` + "Solde Espèces" | `account.cash_balance`, not a holding |

Each holding stores Finary's `display_current_value` and `display_unrealized_pnl` (securities: `display_current_upnl`) as `provider_value_eur` / `provider_pnl_eur`, so unlisted instruments still value on the dashboard. Native amounts never stand in for a missing display amount: their currency is not in the payload. When two lines resolve to one ticker and either has no value or no buying value, the merged holding has no provider value or no average cost either.

Holdings and cash are replaced only from a complete snapshot: a payload carrying every list the importer reads (`securities`, `cryptos`, `fonds_euro`, `fiats`, `generic_assets`, `scpis`, `precious_metals`), even empty, with a `display_current_value` on every cash line and a `quantity` on every other position. A payload missing any list cannot tell an emptied group from an omitted one, a cash line without a EUR value cannot state the cash, and a position without a quantity cannot say how much is held, so in each case the account's holdings and cash are kept as they are. An explicit zero quantity still closes the position.

**Display currency.** `display_*` amounts are in the display currency the user picks in Finary, which the payload does not name. `FinaryApiSyncService.displayCurrencyIsEur` proves it is EUR when every EUR account with a non-zero balance has `display_balance == balance` (to the cent) and at least one of them holds €1,000 or more. A small balance proves nothing: €0.01 also reads $0.01 once rounded. Once proven, an account stores `display_balance` in EUR and its holdings are imported. Otherwise every account stores its native `balance` in its native currency (the dashboard converts it), and holdings are left untouched. Preview shows the same amount/currency pair execute stores. Transactions are stored in their own currency. The rebuilt history is in EUR, like every snapshot: the anchor balance and each transaction, retained manual ones included, are converted first with `PriceService.getFxRateEur`, which reads the `{CURRENCY}EUR=X` pair. `getPriceEur` would price an asset instead: `USD` is also an ETF ticker. A missing rate aborts the import instead of writing an unconverted amount as EUR.

**Accounts owned by another connector** (not manual, with an external id: Trade Republic, Bourso…) are never suggested by name. An explicit `MAP_EXISTING` onto one updates its balance but keeps its external id and holdings, so that connector still finds it. Two rows written into one Picsou account are rejected before anything is written. That covers a `CREATE_NEW` row whose external id already belongs to the account another row maps onto, and the XLSX import.

**Suggestion order.** Every row's external-id match is reserved before any row is matched by name, so an earlier same-name row never takes the account a later row is linked to. The wizard keeps the backend's suggestion for every row it sent one for, `CREATE_NEW` included; its own name match runs only for rows without one, and only against manual accounts.

### Cache and session management

- `FinaryImportService` uses a `ConcurrentHashMap` with 30-minute expiry (cleaned every 60s by `@Scheduled`).
- `FinaryApiSyncService` uses a `ConcurrentHashMap` with 10-minute expiry (cleaned every 60s by `@Scheduled`).
- Cache tokens are UUIDs. The preview+execute must complete within the TTL or the user must re-upload.

### Auto-sync

`FinaryApiSyncService.autoSync(memberId)` is the fast path when all Finary accounts are already known to Picsou (i.e., every account returned by the preview has a matching `externalAccountId` in the DB):

1. Runs the preview phase (authenticate + fetch).
2. Checks `autoMapped` flag: if all accounts have an `externalAccountId` match, auto-generates the `MAP_EXISTING` mappings and calls `execute()` directly.
3. If any new account is found: returns `{ status: "NEEDS_MAPPING" }` — the user must go through the mapping UI.
4. If Finary requires TOTP: sets `FinarySession.status = "TOTP_REQUIRED"` and returns gracefully.

**REST endpoint:** `POST /api/finary/api-sync/auto` → `FinaryAutoSyncResponse { status, accountsSynced, newAccountCount }`

Possible status values: `OK`, `NEEDS_MAPPING`, `TOTP_REQUIRED`, `NOT_CONNECTED`.

**Scheduler:** `SchedulerService.dailyBankSync()` calls `autoSync()` for each family member at 08:00 UTC. If it returns `NEEDS_MAPPING`, a warning is logged and the user must sync manually. If `TOTP_REQUIRED`, the session is flagged and the user must re-authenticate.

**Frontend:** The "Sync Finary" button in `FinaryTab` calls `POST /api/finary/api-sync/auto`. On `OK` it shows a success toast. On `NEEDS_MAPPING` it falls through to the full preview+mapping wizard. On `TOTP_REQUIRED` it shows the TOTP input and the user retries via the preview endpoint.

### Screens

The Sync page (`FinaryTab`) and the add-account dialog (`FinaryWizard`) draw the same steps from
`FinaryImportSteps.tsx`, in Astryx:

- **Steps.** An Astryx `Stepper` (Sign-in, Mapping, Result). The dialog hides its own stepper on
  Finary, so there is one row of steps.
- **Sign-in.** E-mail and password fields with an eye button beside the password, the `.xlsx` drop
  zone under an "or". The dialog focuses the e-mail field; the page does not, as the other
  connectors. The dialog waits for `GET /finary/status` before drawing anything, so the sign-in
  form never flashes before the Sync button of a signed-in member.
- **Code.** While Finary waits for a two-step code (the session's `TOTP_REQUIRED`, or a 403 on the
  preview), the code field and its Validate button take the place of Sync: Validate is the sync,
  and a second Sync would only be answered with the same request. The page does not focus the field
  when it opens on that state, so a phone keyboard does not cover the page.
- **Mapping.** One row per Finary account: its name, the institution, Picsou's name for its type
  (never Finary's category code) and its number of transactions, then a segmented control Skip /
  Match / Create. Match opens a picker of Picsou accounts, each with its type and balance on a
  second line; Create opens name, type, institution, currency and colour. Import pressed while
  every row is skipped or a row is incomplete (`incompleteMapping`: a match without an account, a
  new account without a name), which the backend would refuse, imports nothing and says why.
- **Result.** The four counts in one ink, then the imported accounts with their colour, type in
  words and balance.

Errors show in the connector error card (`ConnectorErrorCard`) on both screens.

### Key files

- `backend-rs/src/transfer/finary/` -- XLSX file import (Apache POI parsing, two-phase flow)
- `backend-rs/src/sync/finary/service.rs` -- Direct API sync (Clerk auth, two-phase flow, cache, `autoSync()`)
- `backend-rs/src/sync/finary/client.rs` -- Finary/Clerk HTTP client (6-step auth, TOTP, pagination, `fetchLoans()`)
- `FinaryLoanDto.java` -- a loan/mortgage entry from the dedicated `/loans` endpoint
- `TotpRequiredException.java` -- Thrown when 2FA is required but no TOTP provided (returns 403)
- `FinaryServiceUnavailableException.java` -- Thrown when Clerk/Finary APIs are unreachable (network, timeout, DNS); returns 502
- `FinaryPersistenceHelper.java` -- Shared helper: account creation, snapshot reconstruction, transaction import (preserves manual transactions), type suggestion
- `backend-rs/src/sync/finary/holdings.rs` -- Maps Finary `securities` / `cryptos` / `fonds_euro` / generic assets onto `account_holding`, records leftover cash on `account.cash_balance`
- `FinaryPositionDto.java` -- One Finary position line (`display_*` = EUR)
- `FinaryImportController.java` -- REST endpoints for xlsx upload
- `backend-rs/src/sync/finary/` -- REST endpoints for API sync (`/preview`, `/execute`, `/auto`)
- `backend-rs/src/sync/finary/upstream.rs` -- the shapes of the Finary API responses (loans included)
- `SyncSessionData.java` -- Cache record for API sync session
- `backend-rs/src/sync/finary/api.rs` -- Response DTO for `/api/finary/api-sync/auto`
- `frontend/src/components/sync/FinaryImportSteps.tsx` -- the steps both screens share: stepper, sign-in, code, drop zone, mapping, result
- `frontend/src/components/shared/FileDropZone.tsx` -- the drop zone with its file button, shared with the HomeBank import
- `frontend/src/pages/sync/FinaryTab.tsx` -- the Sync page panel: status, auto-sync, disconnect
- `frontend/src/features/sync/use-finary-import.ts` -- the wizard state both screens drive
- `frontend/src/features/sync/finary-mappings.ts` -- initial mappings, the targets a row may still take, and when a row is complete

### Flow

```
XLSX Import:
User uploads xlsx file
        |
        v
FinaryImportService.preview(file)
        |
        +-- Apache POI: parse account sheets (10 categories)
        +-- Apache POI: parse Transactions sheet
        +-- Cache parsed data (UUID fileToken, 30-min TTL)
        +-- Return: account previews + existing Picsou accounts
        |
        v
User reviews + maps accounts (SKIP / MAP_EXISTING / CREATE_NEW)
        |
        v
FinaryImportService.executeImport(fileToken + mappings)
        |
        +-- Retrieve cached data
        +-- For each mapping:
        |       +-- SKIP: skip
        |       +-- MAP_EXISTING: take the Finary balance and currency
        |       +-- CREATE_NEW: create account, set externalAccountId
        |       +-- Reconstruct balance snapshots from transactions
        |       +-- Import transactions (xlsx has no holdings payload)
        +-- Return result (counts + imported accounts)

API Sync:
User triggers sync (no TOTP first attempt)
        |
        v
POST /api/finary/api-sync/preview
        |
        +-- FinaryApiClient.authenticate() via Clerk (6 steps)
        |
        +-- If Clerk returns "needs_second_factor" and no TOTP provided:
        |       throw TotpRequiredException → HTTP 403
        |
        v
Frontend receives 403 → shows TOTP input
        |
        v
User enters 6-digit TOTP code
        |
        v
POST /api/finary/api-sync/preview?totp={code}
        |
        +-- Clerk completes second factor with TOTP
        +-- Fetch accounts from all 10 categories
        +-- Fetch loans from the dedicated /loans endpoint  -> LOAN accounts
        +-- Fetch transactions (paginated, 200/page)
        +-- Cache with syncToken (10-min TTL)
        +-- Return: account previews + existing Picsou accounts
        |
        v
User reviews + maps accounts
        |
        v
FinaryApiSyncService.execute(syncToken + mappings)
        |
        +-- Retrieve cached session
        +-- Apply mappings
        +-- Reject two rows written into one Picsou account (explicit targets and upserts)
        +-- Store display_balance in EUR once the display currency is proven EUR, native balance otherwise
        +-- Persist holdings (ISIN → OpenFIGI ticker, crypto code as ticker), not on accounts another connector owns
        +-- Import transactions (in their own currency, else the Finary account's native one, else reject), rebuild the history in EUR
        +-- Remove from cache
        +-- Return result

Auto-sync (button or daily at 08:00):
        |
        v
POST /api/finary/api-sync/auto
        |
        +-- FinaryApiSyncService.autoSync(memberId)
        +-- preview() -- authenticate + fetch (no TOTP)
        |
        +-- If TOTP required:
        |       status = TOTP_REQUIRED, session flagged
        |
        +-- If new accounts found (autoMapped = false):
        |       status = NEEDS_MAPPING → user goes through mapping UI
        |
        +-- All accounts already mapped (autoMapped = true):
                execute() -- MAP_EXISTING for all
                status = OK, accountsSynced = N
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Two-phase preview+execute | Lets users review accounts and fix mappings before committing data | Direct import (no review, risk of duplicates/wrong types) |
| ConcurrentHashMap cache | Simple, no Redis dependency, single-user app | Redis or DB-backed cache (overkill) |
| Apache POI for xlsx | Standard Java library for Excel; Finary exports in xlsx format | CSV parsing (Finary does not export CSV) |
| Clerk auth flow reimplemented | Finary uses Clerk for auth; no official API; must reverse-engineer the 6-step flow | Finary API key (does not exist) |
| `TotpRequiredException` → 403 | Frontend already checks for 403 on preview mutations; 401 would trigger the Picsou JWT refresh flow which is wrong | Using 401 (conflicts with Picsou auth refresh), using 502 (frontend can't distinguish from real errors) |
| `FinaryServiceUnavailableException` → 502 | Distinguishes upstream outage (Clerk/Finary unreachable) from data sync issues; frontend shows "service unavailable" message | Returning 502 for all sync errors (confusing, cannot distinguish cause) |
| `SyncException` → 422 | Data/sync issues (bad response, mapping failures) are client errors, not gateway errors | 502 BAD_GATEWAY (semantically wrong for data processing failures) |
| Retry with exponential backoff | Transient HTTP 5xx and network errors from Clerk/Finary are common; retry reduces false failures | No retry (fails on first attempt even for transient issues) |
| Per-account mapping suggestions | Match by current `finary_{category}_{id}`, then legacy slug id, then unique name+type. One new Finary row must not wipe the rest | Fail-all on first miss (old behaviour: wizard defaulted every row to CREATE_NEW) |
| Legacy slug id keeps the XLSX sheet name | The XLSX import wrote `finary_{sheet}_{slug}` with the sheet's display name (`finary_Checkings_checking`, `finary_Real Estate_paris_flat`), so `FinaryAccountMatcher` maps each API category (`checkings`, `real_estates`) back to its sheet before comparing | Lower-casing the stored ids (a data migration for a lookup the matcher can do) |

## Gotchas / Pitfalls

- **`autoSync` is `@Transactional` in its own right.** It calls `execute()` on `this`, past the Spring proxy, so `execute`'s annotation never applies on that path; without its own transaction the daily and the manual auto-sync ran deletes, snapshot rebuilds and imports as auto-committed statements, and a failure halfway left a half-imported account.
- **Mapping a Finary account onto a connector-owned account keeps that account's `externalAccountId`.** The other connector (Enable Banking, a broker) finds the account by that id; taking it over made it create a duplicate at its next sync. Only a manual account, or one with no external id, takes the Finary id.
- **The XLSX preview row key is not the account's identity.** The wizard keys a row by `slug(category_name)`, but the import persists `finary_{sheet}_{slug(name)}`. The matcher adds the category itself, so the XLSX preview hands it `slug(name)`. Passing the row key built `finary_Savings_savings_emergency` for a row named "Emergency" and selected the account named "Savings Emergency", whose balance and synced transactions the import then replaced.
- **A rebuilt snapshot holds the end-of-day balance.** Both reconstructions walk transactions newest first and record, under a day's date, the running balance before that day's transactions are subtracted (once per day). Subtracting first stored the balance before the day's movements, one day's transactions off on every rebuilt point.
- **The snapshot rebuild reads the whole stored history.** Loading it from 2000-01-01 only hid older rows: a second import of a file with a transaction before 2000 failed on `UNIQUE (account_id, date)`, and a hand-entered statement before 2000 was neither skipped nor used as the oldest bound.
- **TOTP must be disabled for background auto-sync**: `autoSync()` passes `null` for TOTP. If 2FA is enabled on the Finary account, auto-sync returns `TOTP_REQUIRED` and the session is flagged. The user must re-authenticate interactively (via the preview endpoint with TOTP). For interactive sync via the frontend button, the TOTP input is shown and the user retries through the preview flow.
- **Manual transactions survive Finary re-syncs**: `transactions::replace_synced` only reads and deletes the rows a sync stored. Manually-added transactions are preserved across any number of re-syncs.
- **A row Finary still reports is never recreated**: Picsou stores no id for Finary's rows, so both imports find the stored one again by date, amount and label (`transactions::StoredByContent`) and update it in place. It keeps what Finary knows nothing of: its category, chosen by hand or by a rule, its recurring series, its dividend. A row Finary renamed or corrected is a new one, to categorize again.
- **An import run from the Sync page ends like a sync**: `/execute` and `/auto` call `transfers::after_import` themselves. Since the rows are no longer recreated, the next sync finds nothing new in them and would only pair the transfers of the last 90 days; an account with a second factor has no next sync at all.
- **TOTP is a query parameter**: The TOTP code is sent as `?totp={code}` on the POST preview request. This avoids body parsing complexity but means the code is visible in server access logs.
- **Preview tokens expire quickly**: XLSX tokens expire after 30 minutes, API sync tokens after 10 minutes. Users must complete the mapping within that window or re-upload.
- **A valid TOTP can still be refused with a 403 (#899, open)**: Finary turned on Clerk Protect (its public `GET /v1/environment` lists a `protect_config` loader), and clerk-js 6 knows a `protect_check_required` error, a check a browser passes by running Clerk's script. Picsou does not work around such a check. Whether it is the cause is not confirmed: the log now names Clerk's error codes for each refused step (never the body), and the status of a sign-in that ends without a session.
- **Clerk API version is hardcoded**: The `__clerk_api_version` and `_clerk_js_version` query parameters are hardcoded in `FinaryApiClient`. If Clerk updates, these may need to be updated.
- **Account name matching is case-insensitive, trimmed, and type-aware**: a Finary `investments` row can map to PEA / CTO / épargne salariale with the same name; `fonds_euro` maps to SAVINGS/livrets, not the CTO of the same label. Two Coinbase wallets of type CRYPTO stay unmatched (ambiguous). After the first successful MAP_EXISTING, `externalAccountId` is written so the next auto-sync skips the wizard.
- **Transactions are per-category**: API sync fetches transactions only from checkings, savings, investments, and credits categories. Other categories (real estate, cryptos) do not have a transactions endpoint.
- **Holdings come from the account payload, not a separate endpoint**: `/portfolio/{cat}/holdings` is 404. Positions live on each account as `securities`, `cryptos`, `fonds_euro`, `fiats`, `generic_assets`, `scpis`, `precious_metals`. `FinaryHoldingsImporter` reads those lists on execute/auto-sync. XLSX import still has no holdings.
- **Never label an amount EUR without proof**: USD crypto wallets report `balance` / `current_value` in USD, and `display_*` is in whatever display currency the user chose. Storing either as EUR unchecked is what used to inflate those wallets. See **Display currency** above. The same goes for a transaction without a currency: its `value` is in the Finary account's native currency, never the Picsou account's, which may just have switched to EUR. And when a holding has no cost, `AccountService.valuation()` uses the balance converted to EUR as the neutral baseline, because a native balance read as EUR invents a gain or loss. The 24H chart takes that same baseline from `valuation()` for such an account.
- **A crypto code is not a stock symbol**: Finary crypto codes such as `REG` (RealToken) are also listed equities (Regency Centers). A `CRYPTO` account resolves its quotes through `PriceService`'s crypto-only paths, which check `PriceProviderPort.supportsCrypto` and never fall back to Yahoo, so a code CoinGecko does not map keeps Finary's `provider_value_eur`. The 24H chart asks `getCryptoIntradayPricesEur` for the same reason, and keys each hourly series by ticker *and* crypto-ness, so a `REG` token and a `REG` share held side by side never share a series.
- **Cash is not a holding**: fiats and "Solde Espèces" (`symbol`/`isin` `000000000000`) go to `account.cash_balance`. Everything else is replaced on each sync (same wipe-and-write as Bourse Direct / TR).
- **Many Finary instruments have no Yahoo ticker**: Yomoni fonds, RealT tokens, fonds euros, Amundi `QS…` employee-savings codes. `provider_value_eur` / `provider_pnl_eur` keep the Finary valuation so the live balance does not collapse to cash-only.
- **Ticker column is VARCHAR(100)** (`V119__widen_holding_ticker.sql`): RealT property codes exceed the old 30-char limit. Names widened to 255.
- **External IDs use Finary category + ID**: Format is `finary_{category}_{finaryId}`. This means the same Finary account always maps to the same external ID, preventing duplicates across imports.
- **Loans come from a separate endpoint (issue #11)**: loan/mortgage accounts are *not* returned by the portfolio `credits`/`credit_accounts` categories — they live on the dedicated `/loans` endpoint. The API sync fetches them via `FinaryApiClient.fetchLoans()` and adapts each entry to the common `FinaryAccountDto` under a synthetic `loans` category (external ID `finary_loans_{id}`), so they flow through the normal preview/mapping/execute pipeline and map to `AccountType.LOAN`. The outstanding amount is stored as a **negative** balance (a loan is a liability). Only the balance is imported — the loans payload does not expose the original principal or interest rate, so **no `Debt` row is created**; the imported LOAN account shows a static balance until the user fills in the loan parameters for the amortization view (see [loans.md](loans.md)). The exact `/loans` JSON shape and path are best-effort from the issue's sample (`type`, `name`, `outstanding_amount`, `monthly_repayment`, `start_date`, `end_date`); `FinaryLoanDto` maps the snake_case keys explicitly and accepts camelCase aliases as a fallback.
- **Import mapping wizard type dropdown includes all account types (fix #17)**: The `CREATE_NEW` type selector in `FinaryTab` now uses `ACCOUNT_TYPES` from `@/lib/constants` instead of a hard-coded subset. This ensures `LOAN` and `REAL_ESTATE` are available in the dropdown, so loans imported from `/loans` are no longer forced into `OTHER` when the user overrides the backend suggestion.
- **Error status codes are differentiated (fix #27)**: `FinaryServiceUnavailableException` returns 502 (Clerk/Finary unreachable), `SyncException` returns 422 (data/sync issue), `TotpRequiredException` returns 403. Previously all sync errors returned 502. The frontend uses a `getFinaryError()` helper to show localized messages per status code.
- **HTTP calls retry transient failures (fix #27)**: `FinaryApiClient.sendWithRetry()` retries up to 3 times with exponential backoff (1s, 2s) on HTTP 5xx and network errors from Clerk/Finary.

## Tests

- `FinaryImportServiceTest` -- unit tests for xlsx parsing, type suggestion, mapping
- `FinaryAccountMatcherTest` -- external-id vs name+type, external ids reserved before name matches, duplicate names, Fortuneo AV vs fonds euros
- `FinaryApiSyncServiceTest` -- unit tests for API sync flow, incl. loans appearing in the preview and being created as LOAN accounts on execute
- `FinaryLoanDtoTest` -- unit tests for parsing the `/loans` payload (snake_case + camelCase aliases)
- `FinaryHoldingsImporterTest` -- securities / crypto / fonds-euro mapping, cash skip, ticker sanitizing, omitted, partial vs empty snapshot (every imported group), cash line without a EUR value, position without a quantity, unproven display currency, null lines, partial merged values and costs
- `FinaryAccountHoldingsDtoTest` -- Jackson parse of `display_balance` + nested positions
- `FinaryApiSyncServiceTest` -- preview and execute agree on the balance with and without a proven EUR display currency (a too-small EUR witness proves nothing), transactions keep their own currency (the account's native one when they omit it, rejected when neither names one), connector-owned accounts keep their id and holdings, shared targets are rejected (upserts included), `autoSync` stays transactional
- `FinaryPersistenceHelperTest` -- rebuilt history records each day's end-of-day balance, in EUR, and aborts on a missing rate
- `frontend/src/components/sync/FinaryImportSteps.test.tsx` -- the target picker's balance in its own currency and masked, the type in words, the action control, Import held with its reason
- `frontend/src/pages/sync/FinaryTab.test.tsx` -- auto-mapped sync through the API endpoint, native currency, a target taken by another row, the password eye, the code in place of Sync without focus
- `frontend/src/features/sync/finary-mappings.test.ts` -- suggestions, available targets, incomplete rows
- `frontend/src/components/shared/AddAccountModal.test.tsx` -- the dialog's Finary cases, its wait for the status, one Back during mapping
- Manual integration testing with real Finary accounts

## Links

- Related ADR: [Ports and adapters](../decisions/2026-01-01-ports-and-adapters.md)
