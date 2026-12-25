# Feature: Bank Sync

> Last updated: 2026-12-22

> **Status (1.3.0).** Enable Banking is the only provider. The Powens adapter of
> the Java backend was experimental and untested, and was not carried over to the
> Rust backend: the `POWENS_*` variables are ignored. Sections below referring to
> Powens describe that earlier design, which is no longer in the code.

## Context

Picsou syncs bank accounts from Enable Banking's ~29-country EEA coverage — bank search and connection are not restricted to France (see [Country selection](#country-selection)), though France remains the default/primary market. In 1.0.0 the active provider is Enable Banking (PSD2, open banking). A second provider — Powens / Budget Insight (screen scraping) — is implemented behind `BankConnectorPort` but disabled because it has not been tested against a real Powens tenant. The scheduler runs daily auto-sync at 08:00 by default (configurable on the admin page to 1 to 4 distinct local times in `APP_TIMEZONE`, capped at 4 scheduled runs per local day to stay within the PSD2 unattended access quota) for all linked requisitions.

## How it works

### Provider architecture

Both providers implement the `BankConnectorPort` interface: `initiateConnection`, `exchangeCode`, `fetchBalances`, `searchInstitutions`, `listCountries`, and (since 1.1.0) `fetchTransactions`. The service layer (`SyncService`) never imports adapters directly -- it depends only on the port.

### Transaction ingestion (1.1.0)

The Rust importers read only the fields used for matching and insert rows in
batches of at most 32. For sidecars, exact provider ids take precedence over a
legacy content match. A match consumes one stored occurrence.

Since 1.1.0 the sync also ingests **transactions**, not just balances. After upserting balances, `SyncService` calls `BankConnectorPort.fetchTransactions(sessionId, externalAccountId, from)` for each Enable Banking account (`GET /accounts/{id}/transactions`, mapping creditor/debtor → `counterparty`, remittance → `description`). Transactions are deduplicated by `(account, externalId)` plus content, then by the same id, date, amount and effective currency when one description extends the other, as Boursorama re-sends a movement with its reference suffix added or removed (#1096); the rest overlaps by content (date, amount, description and effective currency), one for one, and asymmetrically: an incoming row without a usable id may match any stored row still unclaimed, while an incoming row with a stable id only matches a stored row without one. A positional reference, one that only says where the entry sits in the bank's answer, counts as no id (`bank_import::is_positional_reference`): La Banque Postale numbers each day's entries in the order of the current answer (`2026-11-30.1`), Caixa Geral sends `9__15` then `13__15` (#442), so the same movement comes back under another reference on the next sync. Banks with stable references are not affected: a new movement identical to a stored one with another stable id is always imported. New rows pass through `categorize::auto_categorize` before insertion with `isManual=false`. Enable Banking and SimpleFIN load the member’s rules and merchant data once per sync transaction. The creditor on a debit or debtor on a credit supplies the exact counterparty even when remittance text is present. Resync preserves manual choices. When a deferred card statement arrives, a matching settlement can replace a reproducible automatic category with an internal transfer so the purchases count once. Ingestion is incremental on `lastSyncedAt`; the first attach pulls the maximum available window (≈90 days). This feeds the entire Budget module — see [budget.md](./budget.md).

`BankTransactionImportService` also stores SimpleFIN's transactions, which arrive with the
balances (`importProvided`); see [simplefin-sync.md](./simplefin-sync.md). For both providers it
keeps each row in the currency the bank reported: a non-euro account imports its own rows, and the
Budget converts them to euros when it totals (`budget::repo::amounts_in_eur`, see
[budget.md](./budget.md)). A row the bank sends without a currency takes its account's as stored
after the sync, or its own statement's when an older statement of a card published statement by
statement lists it, then `EUR`. It clips description and category to their column widths, skips an
amount that does not fit `numeric(20,8)`, and hashes an external id longer than 128 characters
into an `id:` key. The fingerprint covers the date, amount, description and effective native
currency (the account's when the bank sends none) and rounds the amount to 8 decimals before
hashing, so it matches the stored value.
Rows on an investment-typed account (PEA, compte-titres, brokerage...) are stored budget-neutral for
both providers, so they stay out of budgets and cashflow; rows stored before an account was retyped
keep their status.

**Enable Banking** (`EnableBankingBankConnector`): Uses the PSD2 Bank Account Data API. Auth is JWT-based (RS256 signed with an RSA private key). Sessions are created via OAuth redirect. After the user authorizes, Enable Banking populates the `session.accounts` list **asynchronously** — some ASPSPs take seconds, others hours (Boursorama). The adapter polls `GET /sessions/{id}` up to 8 times with 2-second delays (≤ 16 s total, configurable via `app.enablebanking.session-poll-attempts` / `session-poll-delay-ms`). If the session still has no accounts, it returns an empty list rather than throwing — the requisition is marked **FAILED** (preserving the session id) so the scheduler can retry the next day without going back through OAuth.

**Powens** (`PowensBankConnector`) — ⚠ experimental in the Java backend, removed with it in 1.3.0. Used screen scraping via the Budget Insight API. Auth is an OAuth webview that handles bank selection and credential entry. The OAuth code is exchanged for a permanent access token. Gated behind `@ConditionalOnExpression` (so it only registers when `POWENS_CLIENT_ID` is set), but `@Primary` was removed for 1.0.0, so Enable Banking remains injected even when the bean is registered.

### Account-matching resilience (Enable Banking 0.16.4)

Enable Banking 0.16.4 (released 2026-05-30) changed the account identification hash for ASPSPs that
do not expose a per-account currency (e.g. Boursorama) — the account `uid` is now derived from the
account number alone, breaking the uid-based match used by the previous upsert logic.

Picsou now handles this with a two-pronged strategy:

1. **Uid-first account matching.** `SyncService.upsertAccount()` matches an incoming account against
   stored accounts by **uid and member** first, falling back to **IBAN, currency, and member**
   only when the current uid has no active match and the member has not deleted that uid.
   A deleted uid wins over an active IBAN match. Deleting a legacy Enable Banking row without
   an IBAN stops its balance updates and transaction imports even when another connector's
   row has the incoming IBAN and currency. A rotated uid without a deletion record can still
   recover through the IBAN fallback. This preserves a legacy Enable Banking row
   without an IBAN when a Revolut sidecar row already has the incoming IBAN and currency.
   Updates write the incoming IBAN only if no other active or soft-deleted account for that
   member has the same IBAN and currency. A deleted sidecar still reserves that key because
   an explicit Revolut reconnect restores its original row. Both rows keep their identities
   and history; the sidecar's IBAN lookup remains unambiguous after reconnect and on later syncs.
   Different currency subaccounts can share an IBAN, so IBAN alone does not identify an account.
   On a successful IBAN and currency match, the stored `uid` is refreshed in place.
   A missing currency defaults to `EUR` before matching, account creation, and updates.
   The soft-delete guard uses the same IBAN, currency, and member key alongside the exact uid check.
   Deleting one currency subaccount
   does not block another currency sharing its IBAN. Each account keeps its native balance;
   its snapshot is converted to EUR using that account's currency.
   When the guard skips a deleted account, the INFO log contains only the IBAN's
   `LogSanitizer.fingerprint` value so logs can be correlated without exposing the IBAN.
   Updates reconcile the stored currency with the incoming balance currency before saving
   and converting the snapshot. This repairs legacy accounts found by uid whose currency
   was misparsed before IBANs were imported. Their original rows remain separate on later
   syncs, and the current day's snapshot is corrected using the reconciled currency.
   The provider supplies only the current balance, so this step writes no history itself; the days
   before the sync are rebuilt from the synced ledger afterwards for the sources on the
   allow-list (see [Balance-history reconstruction by source](#balance-history-reconstruction-by-source)).
   Revolut discovery, persistence, and IBAN-based deletion checks use the same currency-aware
   identity when matching accounts previously imported by Enable Banking.
   - New column: `account.iban VARCHAR(34)`, added by `V46__account_iban.sql`.

2. **Per-account failure isolation in `fetchBalances()`.** Previously, a single failing account
   would surface an exception that zeroed the entire balance batch. Expected per-account failures
   are now caught: a `SyncException` (every provider-call failure, such as the 404 after a uid
   rotation, is mapped to it) and a `NumberFormatException` from a malformed balance amount. The
   adapter logs the error and skips that account, letting the rest of the batch succeed. Any other
   exception is a bug and propagates, so the scheduled resync marks the requisition `FAILED` instead
   of saving a partial result. When every account fails, the first failure is rethrown instead: that is a bank- or
   consent-level outage (5xx, 429, expired consent), and an empty list would read upstream as
   "accounts still linking".

3. **Missing currency tolerance.** Some ASPSPs omit the per-account currency field. The adapter now
   defaults to `EUR` rather than throwing, matching the most common case for French current accounts.

### Enable Banking account details and balance selection

`GET /accounts/{uid}/details` returns a flat `AccountResource`, as described in the
[Enable Banking API reference](https://enablebanking.com/docs/api/reference/#accountresource).
The adapter reads the IBAN from `account_id.iban`. The display name is the first
nonblank value in `details`, `product`, and `name`, with `Account` as the fallback.
`name` identifies the holder, so it is less useful than the account description.
A card (`cash_account_type = CARD`) whose `details` is a known technical token
(Boursorama: `immediat_debit`, `delayed_debit`) is the exception: its order is `name`,
`product`, with `Card` as the fallback, because `name` is then the label the holder sees,
which also tells apart two cards of one joint account (#664). Any other card keeps the usual
order, where `details` describes the card better than the holder's name.
On a card, a currency of `XXX` (ISO 4217 "no currency", sent by Boursorama) counts as absent; on a
transaction too, whatever the account.
A card's balance is what it owes, stored negative as on the BPCE and La Banque Postale cards.
Only an account-scoped balance list can say what a card owes: in the fallback (shared-list) path
a `CARD` resource is imported as before, as `CHECKING`. "Available" balances (`ITAV`, `CLAV`,
`OPAV`, `FWAV`: credit left, not an amount owed) are left out before the usual selection. A card
left with no other balance, or whose selected balance is positive, is still
synced as a card with its transactions, but with `AccountData.balance` null: `upsertAccount`
leaves the stored balance and currency as they are and writes no snapshot (a new card starts
at 0; a `CHECKING` account holding a positive balance is not turned into a card until a readable
balance arrives, since that figure is credit left, not owed). Whatever the path, an account
already stored as a card never takes a positive balance, and a tie between owed balances counts
as unreadable.
Nothing is stored with a guessed sign. A malformed or ambiguous balance list still skips the card,
as it skips any account. The usual priority applies (`CLBD` before `XPCD`); Boursorama's cards
send `OTHR` and `XPCD` only.
After balance selection, the adapter truncates the display name to 100 characters
to fit `account.name`. Balance matching always uses the full account description,
so descriptions that share the first 100 characters remain distinct matching keys.
Existing-account names remain unchanged on sync to preserve user edits, with one
exception: a card whose stored name is still exactly the one the earlier order produced
(`AccountData.legacyName`, e.g. `delayed_debit`) takes the card name, since the user never
chose it. An existing
generic `Account` label can be renamed in the account form. Balances and IBANs refresh
through the usual upsert path, including currency-aware IBAN matching after a uid rotation.

Some ASPSPs, including the Qonto response shape reported in issue #317, return the
organization's balances for every account uid. The adapter fetches each session account's
details before collecting balance candidates, then selects balances after all requests finish.
Each endpoint is called at most once per uid to respect Enable Banking's daily call limits.
Successfully fetched details retain their label claims even if the balance request fails.
The same session response supplies
the ASPSP name. Enable Banking documents the balance endpoint as account-scoped and
uses `Booked balance` as an example generic label. A named ASPSP other than Qonto follows
that contract unless its response names a sibling with a different account description.
Accounts can share their own description, such as two `LIVRET A` accounts. That shared label
alone does not override established account scope; each endpoint keeps its own balance.
Balance labels can describe types,
such as `Solde comptable` for `CLBD` and `Solde instantane` for `ITAV`; they need not match
each other or the account description. Those responses rank balances independently, so
generic labels can overlap across accounts, including independent zero balances.
Qonto is treated as shared regardless of country. Missing or blank ASPSP metadata leaves
scope unproven. Without a unique description match, a distinct sibling's description keeps
the shared-response safeguards, even for another named ASPSP.

For shared or unproven responses, the adapter trims descriptions and counts them without
case sensitivity. A matching `details` description establishes ownership only when every
session account's details were fetched successfully and the description is unique.
Unavailable or null sibling details cannot make a shared description appear unique.
A description shared by several session accounts cannot establish ownership, even when
their IBANs differ. Holder and product names are not matching keys because several
accounts can share them.

For shared or unproven responses, attribution follows these rules:

- **Own label.** When an account's `details` label is unique in the session and some
  entries carry that name, only those entries are candidates.
- **No own label.** When the label is blank or matches no entry, entries named after
  another session account's label are dropped. An unlabelled account can only take an
  entry that no sibling can claim. If none remains, the account is skipped.
- **Shared label.** When two accounts have the same label, neither can tell which entries
  are its own, so entries with that name and those named after other siblings are
  dropped. Both accounts are skipped unless an unattributed entry remains.

Within the candidates, the adapter prefers the following
[ISO balance types](https://enablebanking.com/docs/api/reference/#balancestatus) in order:

1. `CLBD`, closing booked.
2. `XPCD`, expected.
3. `ITBD`, interim booked.
4. `ITAV`, interim available.
5. `CLAV`, closing available.

Exception: when the selected `CLBD` is exactly zero and the same candidates hold exactly one
non-zero `ITAV`, the `CLBD` can be a placeholder some banks send (#1159) and the next balance in
this order is used: `XPCD`, then `ITBD`, zero included since they count no credit, then that `ITAV`.
A zero `CLBD` with no non-zero `ITAV`, with several, or with two balances of the type to use, is
kept. So is the zero of an account whose `ITAV` is exactly its declared `credit_limit` (the whole
authorised overdraft of an empty account), and the zero of a `CARD` in the fallback path, whose `ITAV`
is the credit left (#1443). Any other `ITAV` is used: nothing in the answer says whether it counts an
overdraft, and a zero would hide the member's money.

Other or missing types have lower priority. For shared or unproven responses, when the
description is missing, shared, or matches no balance, fallback first excludes entries
claimed by any session description.
This includes entries with a shared description and claims from accounts whose balance
request fails. If no entry remains, that account fails with a `SyncException`.
Before selecting any fallback, the adapter compares its remaining labels with every other
account that also needs fallback. Overlapping labels make every contender ambiguous,
regardless of response size, balance types, currencies, or amounts. A shared list can contain
only one normalized label, so that shape alone cannot establish account ownership. The provider's
[`HalBalances`](https://enablebanking.com/docs/api/reference/#halbalances) and
[`BalanceResource`](https://enablebanking.com/docs/api/reference/#balanceresource) schemas supply
no account identifier to resolve the overlap.
Generic responses with overlapping labels therefore fail closed for Qonto or an unknown
ASPSP. A description match with complete sibling details still syncs, including genuine
zeros, and does not compete for fallback. Established account-scoped responses also do
not compete for fallback.
Every response retains its label claims until selection finishes. A later failure caused by
inconsistent labels, tied preferred types, or an invalid amount cannot grant ownership to
a sibling. Selection is independent of session order and changes in amounts between requests.
Shared fallback also requires complete session ownership information. Unavailable or null
sibling details prevent both description matching and fallback for shared or unproven
responses. A missing or structurally invalid sibling balance response prevents fallback,
but its successfully fetched description still claims its entries. Such a balance failure
does not block another account's unique description match. Established account-scoped
responses can still sync after a sibling request fails.
Shared or unproven fallback then requires a single entry or remaining labels that are all
the same after trimming and case normalization. Null and blank labels form one unnamed group.
This preserves generic-label fallback, such as repeated `Booked balance` labels, and
wholly unnamed responses when their candidates do not compete across scopes. Distinct labels
require established account scope or a positive account-description match before type ranking.
A unique best type cannot establish account ownership for shared or unknown responses.
With only one linked uid, no sibling descriptions are available to identify another
account's entries in an organization-wide list. A previously unknown ASPSP that violates
the account endpoint contract with a shared response cannot be distinguished
from an ordinary account-scoped response using labels or amounts alone.
Without an account identifier on balance entries, non-overlapping fallback labels also cannot
prove ownership of balances belonging to accounts outside the linked session.
Several entries at the best priority are ambiguous and cause a `SyncException`, even
when their names match. The adapter never adds balances together or chooses an arbitrary
entry from a tie. An absent balance, null entry, or missing selected amount also fails
explicitly. A malformed numeric amount follows the existing per-account failure path.
These failures leave that account unchanged, allow other accounts to sync, and propagate
when every account fails. A genuine zero remains a valid balance.
The `BalanceResource` schema has no flag indicating whether an individual balance includes
a credit limit. The account-level `credit_limit` cannot identify which tied entry excludes it,
so it does not provide a safe tie-break. Unlisted types such as `OPBD` and `PRCD` retain equal
priority and also fail closed when tied.

Residual limit: sibling labels only exist for accounts linked in the same session.
For Qonto or an unknown ASPSP, a single linked uid still rejects distinct unclaimed
labels, but cannot detect a shared list whose entries all have the same generic label.
A named account-scoped provider ranks its response by type unless a distinct sibling
claim contradicts that scope.

The selected amount supplies the currency. If it omits the currency, the adapter uses
the account-details currency, then `EUR`.

`EnableBankingAccountDataTest` serves synthetic responses over loopback HTTP and calls
`fetchBalances` through the production WebClient and JSON decoder. It covers shared
balance lists, flat details, type priorities, ordinary single-account and multi-account
responses with distinct balance-type labels, named-bank accounts sharing their own description,
named-bank responses containing distinct sibling claims,
unmatched lists with different balance types, missing or unmatched descriptions with only
sibling-claimed balances, unclaimed fallback, duplicate session descriptions with different
balance types, competing fallback assignments with changing amounts, shared lists with one
generic label, overlapping generic nonzero and zero balances for account-scoped providers,
conservative handling of missing ASPSP metadata, independent empty accounts with unique
description matches, failed sibling details with a shared description,
oversized display names, full-description matching before truncation,
ambiguous or missing data, and per-account failure isolation for details and balance requests.
It also checks that a three-account shared-list sync makes exactly one details request
and one balance request per uid. `EnableBankingBankConnectorTest` verifies that an earlier
request failure remains the reported error after a later amount-conversion failure,
and that unexpected exceptions propagate from either stage.

`SyncServiceCurrencyMatchTest` persists accounts and snapshots through real repositories
against an isolated H2 database. Synthetic EUR and GBP accounts sharing one IBAN stay
separate across repeated syncs and uid rotation. Snapshot conversion uses a fixed synthetic
FX rate. Currency-specific soft deletion and the missing-currency EUR default are also covered.
The legacy-upgrade regression starts with two EUR accounts without IBANs and same-day EUR 100
snapshots. Two successive syncs preserve their ids, reconcile the GBP account's currency and
shared IBAN, and replace its snapshot with EUR 240 for a GBP 200 balance at a fixed 1.20 rate.
Another upgrade regression starts with a legacy Enable Banking row without an IBAN alongside
a Revolut sidecar row with that IBAN and currency. Repeated Enable Banking syncs preserve both
uids and update only the legacy row, for both matching and differing provider names. A following
Revolut discovery and sync still finds and updates only the sidecar row.
A deleted sidecar row with the same member, IBAN, and currency blocks IBAN backfill onto
the active legacy row. Regressions exercise both a direct Revolut reconnect with explicit
credentials and voluntary discovery confirmation after repeated Enable Banking syncs.
Each reconnect restores the sidecar's original row and updates its balance and snapshot;
the legacy row keeps its uid, balance, and snapshot on the following Enable Banking sync.
A deleted row in another currency or belonging to another member does not block backfill.
Deleting the legacy Enable Banking row instead leaves the surviving Revolut or Boursorama
row's uid, connection, balance, sync timestamp, and snapshots unchanged on repeated syncs,
and prevents Enable Banking transaction imports. A deleted uid belonging to another member
does not block IBAN recovery for the current member.
Live bank behavior remains unverified.

### Country selection

The Enable Banking picker ignores case and accents. For example, `credit agricole`
finds regional entries spelled `Crédit Agricole`. The first 30 distinct results keep
their original names and IDs. Logo and consent lookups still use the catalog spelling.

**N26: pick Germany to get the Spaces.** For the same N26 customer, opened in France, Enable Banking's
France entry (`N26::FR::personal`) shares the account with an IBAN alone, and its Germany entry the
Spaces too, which have none (#921). Picsou only receives what the session lists, so the picker says it
under the France entry when Germany is among the countries. Whether Enable Banking or N26 makes the
difference is not known, and the other countries have not been compared.

Bank search is not restricted to France — `GET /api/sync/institutions?query=...&country=CC` accepts any ISO 3166-1 alpha-2 code, and `GET /api/sync/countries` lists what the active provider actually supports. It has its **own** rate-limit bucket, separate from `POST /api/sync/initiate`'s (`SyncController.checkSyncRateLimit` keys buckets by `ip + endpoint name`) — sharing one bucket would let a passive, auto-fetched read (the picker populating on every "Add Account" open) exhaust the budget meant for an explicit user action like connecting a bank. The frontend's `BankCountrySelect` (`frontend/src/components/shared/BankCountrySelect.tsx`) populates its options live from that endpoint rather than a hardcoded list, so it never drifts from real coverage; it snaps back to the first available option if the current selection isn't in the loaded list (e.g. a provider without France coverage), and a visible error — while staying functional on the France-only fallback — is shown whenever it's genuinely stuck there (in bank search, `InstitutionSearch` passes `silentFallback` to the select and renders that error full-width below the search row, since the narrow select column wrapped it): the request failed, *or* it succeeded but came back empty (both cases are indistinguishable from "no other countries exist" without an explicit message). That error is intentionally **not** shown just because a background refetch failed while good data from a prior fetch is still being rendered — the message would then be false ("showing France only" while the full list is on screen). `BankConnectorPort.DEFAULT_COUNTRY` ("FR") is the single named fallback used by the controller's `@RequestParam defaultValue` and by every caller that needs a concrete country — previously this was scattered across independent `"FR"` string literals, one of which could silently mis-resolve a bank with a blank country field.

`BankConnectorPort.parseInstitutionId()` is the shared, provider-agnostic parser used by `SyncService.parseCountry` (which backs logo backfill). It reads the **country as the second segment** of the id, which is the position it occupies in both the current `name::country::psuType` form and the legacy `name::country` one (see [PSU types](#psu-types-retail-vs-business-banks)) — reading the *last* segment instead would silently return `"business"` as the country for every three-segment id. It returns a blank name/country (rather than throwing) for a `null` input. Callers decide their own fallback for a blank/absent country: `parseCountry` returns `null`, so an unknown-country logo lookup searches unfiltered across all countries rather than narrowing to France and possibly missing the real institution, while `EnableBankingBankConnector.initiateConnection` needs a concrete value to send upstream and therefore uses its own PSU-aware `parseInstitutionId`, which falls back to `DEFAULT_COUNTRY`. `SyncController.InitiateRequest`'s fields are `@NotBlank`-validated (422 on a missing `institutionId`/`institutionName`), so the parser's null-safety is defense in depth, not the primary guard.

When Enable Banking is not configured, `/countries` and `/institutions` fail with the `ENABLE_BANKING_NOT_CONFIGURED` error code (`EnableBankingBankConnector.ERROR_CODE_NOT_CONFIGURED`). `InstitutionSearch` then shows one configuration notice instead of the countries fallback error and the raw search error: an admin gets a Configure link to Administration > Banks & integrations, a member is told to ask the administrator. Older servers that send no code are recognised by the detail text.

`EnableBankingBankConnector.listCountries()` never caches a null/empty result from `GET /application` for the full 6h TTL — a transient blip serves (and keeps) the last good cached value instead, matching the same "don't negative-cache" principle used elsewhere in this file.

`EnableBankingBankConnector.listCountries()` calls Enable Banking's `GET /application`, which returns the countries this specific application is registered/active for — a small, near-static payload, and more correct than deriving coverage from the full ASPSP catalog (which could list countries this particular app isn't licensed for). The result is cached in-memory for 6 hours (`CachedCountries`, a single-record TTL cache in the same spirit as `PriceService.CachedPrice`, though simpler — no invalidation hook, since app-country coverage essentially never changes at runtime). `PowensBankConnector.listCountries()` fetches its `/connectors` catalog uncached (Powens is disabled by default in 1.0.0; revisit if it's ever re-enabled).

**Aside, found and fixed while building this:** `EnableBankingBankConnector`'s `WebClient` used the default 256 KB in-memory buffer limit, which `searchInstitutions()` could already exceed on a single large country (Germany alone is ~1.4 MB across ~1100 institutions) — a latent bug independent of the country picker. Both Enable Banking's and Powens' `WebClient`s now raise this to 8 MB.

### PSU types (retail vs business banks)

Enable Banking partitions its ASPSP catalog by **PSU type** — `personal` for
retail customers, `business` for professionals. `GET /aspsps` takes it as an
optional filter and returns each ASPSP's own `psu_types` array; `POST /auth`
takes it as a required field that decides which login page the bank presents.

Picsou originally hardcoded `personal` in both places, which made every
business-oriented institution invisible in the bank picker — a user with a
Swan.io account searched "Swan", got nothing, and had no way to tell that from a
misconfiguration. Swan, like other BaaS providers, is published under `business`
only.

The catalog is now fetched **unfiltered** and `EnableBankingBankConnector`
resolves one PSU type per ASPSP (`resolvePsuType`): `personal` whenever the bank
offers it — so every retail bank behaves exactly as before — otherwise the
bank's first declared type, passed through verbatim rather than coerced to
`business`, so an unrecognised provider value can't turn into an `/auth` the API
rejects. The resolved type is carried on `InstitutionData.psuType`, surfaced in
both bank pickers (a "Business accounts" line under the name, on the Connections page
as in the Add account dialog), and echoed back on `/auth`. The mark is
keyed on `business` exactly, not on "not `personal`": the pass-through above means
an unrecognised value can reach the picker, and it is not evidence that the bank is
a professional one — so it stays unmarked.

**Institution id format.** The id is an opaque round-trip token the client never
parses, so the PSU type rides along inside it rather than as a second field the
client would have to remember to send back:

```
"Swan::FR::business"     name::country::psuType   (current)
"BoursoBank::FR"         name::country            (written before this change)
```

`parseInstitutionId` and `SyncService.findInstitution` both accept the legacy
two-segment form — existing requisitions predate business support and are
therefore `personal`. `findInstitution` gained a middle matching tier
(name+country, ignoring the PSU segment) so those rows keep their country
preference instead of degrading to a bare name match.

### Requisition lifecycle

**Consent length (#909).** `/auth` asks `access.valid_until` from the bank's catalog entry
(`maximum_consent_validity` in `GET /aspsps`, seconds): the bank's own maximum less 10 minutes,
capped at 180 days (EBA RTS 2022/2360 lets account information run 180 days without a new strong
authentication). Without a usable maximum, or when the catalog cannot be read, it asks 90 days as
before. The same lookup gives the logo at `initiate` and the length at `reconnect`.

1. **CREATED** -- `SyncService.initiateConnection()` calls the port and stores a `Requisition` with `authLink`.
2. **LINKED** -- `SyncService.completeConnection()` exchanges the OAuth callback code, fetches balances, upserts at least one account, and marks the requisition as LINKED. Immediately after a successful exchange, `RequisitionLifecycleWriter` commits the `session_id` and clears the spent OAuth nonce in an independent `REQUIRES_NEW` transaction. A later fetch or account-upsert rollback therefore cannot restore the stale authorization id.
3. **FAILED** -- If the code exchange, balance fetch, or account upsert fails, or if Enable Banking returns zero accounts after polling, the requisition is marked FAILED (preserving the session id when the code was already exchanged) so `retrySync()` can retry later. When the session is `AUTHORIZED` with zero accounts after the polling window (`SESSION_ATTEMPTS = 3`), on completion or on retry of a non-`LINKED` requisition, the requisition is instead marked `FAILED` with `error_code = 'ENABLE_BANKING_NO_ACCOUNTS'` (`V158__requisition_error_code.sql` / SQLite `V5__requisition_error_code.sql`), and the endpoint answers HTTP 422 with that typed error code. Automatic retries skip it until the user reconnects.
4. **Reconnect** -- `POST /api/sync/{id}/reconnect` (`SyncService.reconnect()`) re-initiates the OAuth flow **on the existing requisition** for the cases a retry can never fix: a failed code exchange (the stored id is an authorization id, not a session), an expired/revoked PSD2 consent (up to 180 days, see below), or an `ENABLE_BANKING_NO_ACCOUNTS` connection after linking accounts in the Enable Banking Control Panel. Status returns to CREATED with a fresh `authLink` and `error_code` is cleared; accounts survive because `upsertAccount` matches on `externalAccountId`. **Refused for LINKED requisitions** — overwriting a working session id with an unconsumed authorization id would break scheduled syncs if the user abandons the new OAuth flow. Exposed in the UI as a "Reconnect" button on FAILED, EXPIRED and `ENABLE_BANKING_NO_ACCOUNTS` connections (`BankSyncTab`, where an expired consent offers neither a retry nor a problem report, and `SyncAllModal`). Rate-limited like `/initiate` (it triggers an outbound EB `/auth` call), on its own `ip + endpoint` bucket — as is `/complete`, whose `exchangeCode` + `fetchBalances` also hit the provider.

Every public method of `EnableBankingBankConnector` maps **all** provider failures (HTTP errors, timeouts, connection errors) to `SyncException`, keeping the external-error contract stable. `completeConnection()` additionally catches arbitrary runtime failures from account persistence, marks the requisition retryable through the independent lifecycle writer, and lets its main transaction roll back partial account/snapshot work.

### The European banks page

`BankSyncTab` shows the connected banks first, then "Add a bank" with the PSD2 note and the
search, as wide as the other connectors' sign-in panels. With no connection the search stands
alone. Each connection row gives its state in words
beside a dot (red only for a failure or a bank that shared no account, the theme's grey warning
for an expired consent) and a quiet delete button that asks first. Under the name come the named actions the
state allows: Retry and Reconnect for a failure, Reconnect for an expired consent or a bank that
shared nothing, and the problem report for the two failures. Coming back from the bank shows a
waiting card; a failed return, a failed connection start or a failed retry shows one error card
whose Retry clears it.

### Automatic retry of FAILED sessions

`SchedulerService.dailyBankSync()` calls `retry_failed_reporting(memberId)` (after `resync_all_reporting`) for every member. It finds all retryable FAILED requisitions — excluding those with `error_code = 'ENABLE_BANKING_NO_ACCOUNTS'`, since an authorized session that shares no accounts cannot succeed on retry until the member acts in the Enable Banking Control Panel (or re-consents) and reconnects — and calls `retry_sync()` for each. If accounts are now populated, the requisition transitions to LINKED (clearing `error_code`) and accounts are upserted. If a previously pending session is now `AUTHORIZED` with zero accounts, `retry_sync()` persists `error_code = 'ENABLE_BANKING_NO_ACCOUNTS'` so background retries stop from that point on. Enable Banking sessions are valid for the consent length asked at `/auth` (`valid_until`), so there is ample time for banks that take hours to asynchronously populate accounts while still pending (observed: Boursorama ~4 h+). An already-`LINKED` requisition keeps `LINKED` on a transient empty resync.

### Direct connector controls

The [shared controls](../decisions/2026-12-14-connector-controls.md) cover identifiers,
passwords, phone numbers, one-time codes, submit buttons, sync and disconnect.
Numeric inputs keep leading zeroes. A bank can still require a virtual keypad,
a masked code, an app approval or a browser window. The provider owns those steps.

In **Sync all**, a queued request stays busy until the job finishes. A failed
first import stays visible even if it created no accounts. For a failed sidecar
job, the completion time is the last attempt. The row explains what happened
and what to do. **Technical code** reveals only an allowlisted code. A rejected
session needs a new login and is skipped by the batch. A temporary outage leaves
a live session available for retry. If the first status check fails for an
existing account, Retry reads the status again without submitting credentials
or starting an import. This UI does not schedule imports or replay credentials.

Linxea, Sofidy and Euro-Information keep the original login deadline while
checking a code or approval. If that deadline passes before a retry can be
saved, the same request returns `AUTH_ATTEMPT_EXPIRED` (410); so does a Linxea
login that is cancelled meanwhile, the only one of the three with a cancel
route. A full store still reports the connector's temporary error (503).

Linxea checks the page count and item count across the entire portfolio read.
If either changes, the import fails with `PORTFOLIO_INCOMPLETE` so a partial
list cannot replace the last complete one.

#### Last successful import

The 16 connectors with a job status share two timestamps. A job that commits
the accounts sets `lastSuccessfulSyncAt` in the same transaction. Queueing
another job clears `lastSyncCompletedAt`, which records the end of that
attempt whether it succeeds or fails. Renewing a token can change
`lastValidatedAt` without updating either import timestamp.

**Sync all** shows the last known success while a job runs. After a failure
it shows the time of the failed attempt separately. With an older server,
only a `SUCCESS` result can establish a date from the completion time.
MCP reports the successful import as `lastSync` for the same sessions.

PostgreSQL V171 and SQLite V18 initialise the new column on
`sidecar_session` and `lbp_session` only for rows that still show `SUCCESS`.
An earlier success is unknown if a later failure already replaced it.
A disconnected or replaced session takes its own history with it.

#### Removing a connection while its connector works

Disconnecting, or deleting the last account of a connection, wins over a login the bank is
still answering or that waits for a code: that login ends with `AUTH_ATTEMPT_EXPIRED` and stores
nothing.
`connectors/sidecar/removals.rs` counts the removals per bank and member; `SyncTemplate::sign_in`
reads the count before the bank is asked and `replace_and_queue` compares it last, just before the
commit. When the bank asks for a code, `wait_for_code` keeps that first count for the request that
brings the code. DEGIRO, which has its own table, uses the same count and answers without an error
code. A removal records itself before its `DELETE`, never between that comparison and the commit
(`Removals::storing`): either the login stores nothing, or the `DELETE` finds what it stored. BNP
Paribas, La Banque Postale, Crédit Mutuel, CIC and Natixis keep a login attempt between two requests
and drop that attempt instead.

A sync locks its connection's row, then writes the accounts. Some lock the family member before
both: Yomoni, Louve, Interactive Brokers, and the connectors built with
`SyncTemplate::new(.., true)`. An account deletion takes the same locks in the same order
(`ConnectionRemoval::lock_connection`, `ledger/locks.rs`), otherwise PostgreSQL ends one of the
two as a deadlock.

Connections made with a token or an API key (Wise, SimpleFIN, the crypto exchanges) have no login,
but follow the same two rules: `Removals::commit_unless_removed` stores the connection only if it
was not removed since the provider was asked, and their syncs lock the connection before the
accounts. A sync that finds its connection gone writes nothing. Both cases answer 422 without an
error code.

#### Starting an employee savings connector

Run `make new-connector NAME=example-savings` from the repository root.
Use lowercase words separated by hyphens. The generator rejects Rust
keywords such as `self` because the name also identifies a Rust module.
It writes a new directory under `connector-starters/` and refuses to replace
an existing draft. Read its `README.md` before moving files. The generator
leaves the service list, bank registry, database and scheduler untouched.

The [starter](../templates/connector/README.md.in) uses the shared Python
app and its authentication tests, a six-digit SMS challenge, a Rust
`SavingsImport` and the React `SidecarSessionPanel`. Its sample bank exists
only in the adapter tests. Run those tests offline before implementing
the provider. The generated Rust and React tests exercise the sync and
sign-in paths once the bank is registered.

`SavingsImport` accepts a nonempty list of complete employee savings plans
in EUR. It checks each plan against its positions and writes the accounts
and holdings in the job transaction. A new draft disables automatic retries.
A portal that rotates sessions during a read or exposes a different product
needs its own `SyncStrategy`. Keep the shared controls, error contract and
session lifecycle. See [the registration steps](../conventions/frontend.md#adding-a-browser-sidecar-provider).

#### Registering a connector for background sync

Use the [shared import path](../decisions/2026-12-14-scheduled-sidecars.md).
Define the source id and session-ending errors on `SidecarBank`. Register the
handler in `ConnectorSidecars` and add a supported source to `CANONICAL_ORDER`.
Use `template().resync_reporting(state, member_id)` for a standard stored session.
The [scheduler](scheduler-catch-up.md) and MCP status reader use that order.
Check the source's behaviour with an active, pending and expired session before
enabling background imports.

Caisse d'Épargne, Banque Populaire and DEGIRO can import with an active session
even though a new login requires the member. Their daily job never submits
credentials or requests approval. The next slot may fall after session expiry.
See [scheduled imports](scheduler-catch-up.md#direct-bank-connectors).

#### Recovering a snapshot after a brief outage

During member sync, `job.read_snapshot(state, || ...)` can repeat a read once
after five seconds. Wrap only the first read with an existing session. Keep
credential submission, challenges, token renewal and writes outside the
closure. The [shared import decision](../decisions/2026-12-14-scheduled-sidecars.md)
lists the eligible transport errors. The public error code alone is ambiguous.

Python adapters use `picsou_sidecar.upstream_unavailable` with the original
status and the presence of `Retry-After`, or the connection exception. Native
adapters use `NativeSidecarError::unavailable` or `request_failed`. Keep the
delay unknown when a browser hides response headers. A rate limit, unknown
delay or unmarked error response cannot trigger the extra read.

Amex, Amundi, Bourse Direct, BoursoBank, CIC, CMES, CORUM, Fortuneo and
Sofidy opt in. BNP, Bricks, Natixis, Première Brique and Trade Republic can renew or
open a session during a fetch. They keep a single attempt in the template.
La Banque Postale and Revolut have separate sync paths. Enable Banking keeps
its own policy.

When adding a connector, include it in the request-count test in
`backend-rs/tests/integration/connectors/sidecar.rs`. Check that a failed
renewal never sends the credentials twice.

#### Keeping a replacement session when an import fails

BNP Paribas (including Hello bank!), Natixis and La Première Brique use
`SyncTemplate::read_rotating_snapshot`. A successful JSON response can
contain a new `sessionState`. The template encrypts a nonblank string and
commits it before decoding the portfolio. A rejected balance or a failed
database write can then roll back the financial import without losing the
replacement. The job still reports the import failure. HTTP failures, error
envelopes and missing or unusable replacements leave the stored state alone.

Natixis can also [return a renewed session when plan collection fails](../decisions/2026-12-14-natixis-renewal.md).
American Express, BNP Paribas, Hello bank!, La Banque Postale and La Première Brique can report the same outcome
after a successful signed-in check, bank page or balance read. The response must contain
exactly a validated replacement and a recognised `collectionError`. Natixis
checks the employee and device. The cookie adapters can update only existing
cookie values and expiry dates within the same scope. The job reports the
error without importing a portfolio. Yomoni commits a rotated token directly
against the member's connection revision before requesting the portfolio.

BoursoBank, CIC, CMES and CORUM also use `SyncTemplate::save_renewal` after
their existing authorised sign-in flow. The write requires the same member,
bank and active running session. If stale recovery has already queued the
next attempt, the previous worker cannot fail that attempt. Neither path
retries a login, stores new credentials or prolongs a revoked session.

#### BPCE session renewal

Caisse d’Épargne and Banque Populaire share `bpce.accounts.AccountRead`.
A cached bearer must cover the 100-second import budget. With 100 seconds
or less left, the reader requests a fresh one using the saved session.
A data call that rejects the bearer allows one retry. A refused bank sign-in
ends the attempt immediately. The access token stays in memory.

A successful token exchange may replace existing cookie values. The reader
uses the latest values for subsequent requests in the same import. The
backend verifies the bank domain, cookie names, paths and unchanged login
parameters before saving the session encrypted. If collection then fails,
only `sessionState` and `collectionError` come back. The next sync can reuse
the new cookies without treating the failed import as an empty portfolio.

The bearer expiry gives no deadline for the underlying bank session. No
request runs between imports to keep the session open. Overnight acceptance
still needs testing with each bank.

#### Checking a connector with your own account

1. On your own instance, check the fields in Add account and the bank's tab.
   Use the normal login flow once. Keep all codes and credentials private.
2. Check that the first import finishes, that the accounts appear only once
   and that a manual sync updates the existing accounts. A queued job is still pending.
3. For a connector included in your daily schedule, check Sync all after the next
   run before trying a manual sync. If the bank asks for approval, complete it
   yourself. Do not trigger failed logins to test a limit.
4. If reporting a problem, use the built-in report preview. Share only the
   connector slug, technical code, app version and runtime. Keep logs, screenshots,
   session data, holdings and identifiers out of issues and fixtures.

### Reporting a broken bank connector

When a sidecar connector (`SidecarSessionPanel`, `BpceSessionPanel`, `BoursoPanel`, `FortuneoPanel`, `LbpPanel`, `BnpPanel`, `DegiroPanel`, `TradeRepublicTab`/`TradeRepublicLogin`, `RevolutTab`/`RevolutWizard`) or Enable Banking (`BankSyncTab`, `BankWizard`) displays a connector/server sync failure (excluding local client-side validation or CSV import errors), a **Report this problem** action (`ReportConnectorIssueButton`) lets the user file a GitHub issue with one click and no telemetry server.

- Before opening GitHub, a dialog shows the exact `title` and `body` text that will be prefilled. Picsou sends nothing itself; the primary action is a plain `target="_blank"` link to `https://github.com/Cloeille/picsou-finance/issues/new` with `title` and `body` query parameters (no `.github/ISSUE_TEMPLATE` exists on `release/1.4.0`).
- Only four strictly allowlisted technical fields are included (`frontend/src/lib/connector-report.ts`): the canonical connector id (e.g. `bourso`, `enable-banking`), the typed error code (from the `SidecarErrorCode` / typed connector code allowlist, falling back to `UNKNOWN` or `SYNC_FAILED`), the frontend build version (`APP_VERSION`), and the runtime (`desktop` or `web`). Any free-text bank error message, account name, institution name, amount, IBAN, or username is excluded.
- The action is hidden in demo mode.
- The trigger is an Astryx button (secondary, or a ghost icon with a tooltip on dense rows) and
  the preview an Astryx dialog. The dialog stays open when the link is followed: closing it would
  unmount the anchor before the browser or the desktop WebView has opened GitHub.

### Account type detection

The connector reports the type in `AccountData.type`. Enable Banking maps the ISO 20022
`cash_account_type` `CARD` to `CREDIT_CARD` and `SVGS` to `SAVINGS` (a passbook; Wise sends it
for each jar), both case-insensitive. Every other value (`CACC`, `LOAN`, `TRAS`…), a missing one
and every Powens account stay `CHECKING`. `SVGS` is read on every balance path, the fallback
(shared-list) one included: unlike a card's, a savings account's balance needs no sign
convention. There is no `detectType()`: the dual-bank-providers ADR describes an earlier intent.

A card's nature comes from its `details` token, case-insensitive: `immediat_debit` is
`IMMEDIATE_DEBIT`, `delayed_debit` is `DEFERRED_DEBIT`, anything else leaves it unknown. Enable
Banking has no standard field for it.

On an existing account, `SyncService.refreshCardIdentity()` turns a still-`CHECKING` account into a
card when the bank says `CARD` and fills in an unknown card nature. A type other than `CHECKING`
and a known nature are never changed; `CHECKING` cannot be told apart from the old default, so a
card the user set back to it by hand is upgraded again. Accounts are never turned back from a card
into `CHECKING`.

`SyncService.refreshSavingsType()` (`refresh_savings_type`) does the same for savings: a
still-`CHECKING` account the bank declares `SVGS` becomes `SAVINGS`, any other stored type is the
user's choice and is kept, and a savings account set back to `CHECKING` by hand is upgraded
again. An account the bank stops declaring `SVGS` is never turned back into `CHECKING`.

Known gaps:
- **A Wise jar invested in stocks is typed `SAVINGS`.** Enable Banking sends it as `SVGS` with its
  market value and nothing that tells it from a cash jar, so it lands in the safety net. Only the
  Wise API says a jar is invested (#685).
- **A bank that sends `SVGS` for a current account** gets it typed `SAVINGS`, and it stays so on
  every sync even after the user sets it back to `CHECKING`; its debits then leave the expense
  analysis, which reads `CHECKING` accounts only. Setting another type (e.g. `OTHER`) sticks.

### Deferred-debit cards published statement by statement

Some ASPSPs publish a deferred-debit card through Enable Banking as one `CARD` resource per monthly
statement, each with its own uid. Observed at La Banque Postale; nothing below depends on the bank,
only on these signals: `details` ends with the statement's debit date as an ISO
local date-time (`HOLDER/NAME-2026-11-30T00:00:00`), `product` names the card (`CARTE VISA ...
DEBIT DIFF`), the balance (`OTHR`, "L'encours de votre carte") is that statement's amount, and
`identification_hash` is the same for every statement of one card. Only closed statements are
published (about three months), never the running outstanding, and a statement that leaves the list
answers `ASPSP_ACCOUNT_NOT_ACCESSIBLE`. Imported as they came, every statement became an account,
its debt counted after the current account had paid it, and two accounts appeared each month.

`balances::statement_of` recognises such a resource (a `CARD` with an identification hash whose
`details` ends with a parseable date-time) and records `AccountData.statement`: the card key (the
hash) and the debit date. For it, a product containing `DEBIT DIFF` (La Banque Postale's wording) gives
the `DEFERRED_DEBIT` nature, and the product is the name (without a product, the resource's `name`,
then `Card`); a card published statement by statement
is debited later by construction, so the fold does not depend on that nature. `statements.rs` then folds the statements of one card before
the upsert:

- **One account per card.** The folded entry is the latest statement's (latest debit date, uid as
  tie-break) and the account follows its uid. Accounts an earlier sync stored for other statements
  of the card (found by any of their uids) are merged into the oldest one, which keeps the user's
  settings: operations are moved (one the card already holds, by `external_transaction_id` or
  `external_id`, is dropped), the duplicate's snapshots are deleted, its uid cleared, and it is
  soft-deleted, so it never reads as a card the user deleted. A card counts as deleted by the user
  only when a deleted account holds its latest statement's uid or was already a folded card (it
  carries the deferred-debit nature): an account a release before this fold made for a single
  statement, deleted by hand, does not hide the card. A deleted latest statement wins over an older
  statement account still live. A card with an account taken over by hand (#560) is left alone:
  nothing is merged, re-pointed, renamed nor created next to it. Moving operations drops one the card already holds only
  when its reference, date, label and amount match (references can be reused, V88), keeping a
  category the user set by hand on the copy that goes unless the one that stays was also set by
  hand (an automatic category gives way), and moving a peer loan lent or repaid through the copy
  to the one that stays; a debt linked to the merged account follows it to the
  card. A peer loan, which may only link a cash account, is unlinked once the account is written
  as a card, not while it waits as a current account (no readable balance yet); operations two
  statements both list are kept once.
- **Balance = what is still to be debited**: the sum of the statements whose debit date is after
  today; a settled statement owes nothing. A pending statement without a readable balance leaves the
  stored balance as is.
- **Payment due = the latest statement**: its amount and debit date, when that statement is in the
  account's currency (the due is shown in the account's, and the bank sends no rate from a
  statement's). When that date is already past, the dashboard liabilities card and the account page
  call it the last statement ("Dernier relevé · Prélevé le …") rather than an amount due.
- **Operations** of every statement are imported into the card account, each in the currency the
  bank reports. A currency-less operation of an older statement takes that statement's currency, so
  it is not re-denominated in the latest one's; one of the latest statement (the folded account)
  takes the account's. When two statements list the same operation, the copy that stays keeps the
  currency the other one reports (a currency-less copy matches a reported one); when neither
  reports one, the copy that stays follows its own statement's rule.
- **Settlement tagging.** Only for a card written this sync (not one skipped as deleted or taken
  over by hand), and once the statement's purchases are imported (its transactions answered this
  sync with at least one operation; tagging the debit while they are missing would drop both from
  the budget). For each settled statement, the candidates are the debits of exactly the
  statement's amount in the statement's currency on a current account (`CHECKING`) of the same
  requisition, synced, not already taken by another statement of the same pass, on the debit day
  or the nearest day within three days of it (a weekend or holiday debit date is booked a day or
  two off). They must
  be one debit: a single operation, or copies of one (same account, label and bank reference);
  two debits that only share an amount, a day and a label are left alone. The candidates still
  uncategorised are then tagged with the `virement-interne` transfer category, as the BPCE
  connector does: the card operations already count as expenses. A categorised debit on the
  nearest day stays as it is and still counts as that day's candidate.
- **The name** is replaced only while the stored one was generated (`Account`, or the statement's
  `details`); a name the user typed is kept. A known nature is never overwritten.

Known gaps: the card is found by the statement uids the bank lists now, so a card the user
deleted can come back once all its listed statements have left the list (about three months),
and a statement whose details or balances fail to load for one sync is left out of that sync's
fold (the card owes less, or a second card is created and merged on the next sync); storing the
card key on the account would close both. The API reply of the sync that first links the card
still carries the statement's generated name. Statements that left the list before this fold existed (already
`ASPSP_ACCOUNT_NOT_ACCESSIBLE`) cannot be tied to their card and stay as they were; the user deletes
them. The unpublished running outstanding of the current month is not counted: the card owes only
the published statements still to be debited. A card whose statements are in a currency no current
account of the connection holds cannot match its funding debit either: its operations and that debit
both count until such a current account is linked.

### Deferred-debit cards published as one resource

Other ASPSPs publish a deferred-debit card as one `CARD` resource (observed at Boursorama) and
book every operation, pending (`OTHR`) ones too, on its statement's debit date, so the operations
of one booking date are one statement (`entries::fetched`; `avis-` authorisations, without a
booking date, are in none). For a deferred-debit card stored as `DEFERRED_DEBIT` and not
published statement by statement, a statement is settled (`statements::settled_of`) when the
answer also holds an operation booked on a future date, its debit date is before today (on the
day the forecast still shows the payment to come), its operations are all `BOOK` in one currency,
so all imported, and they were bought (`transaction_date`) on at least two days, the last at least
five before the debit (Boursorama: six). A bank booking each purchase on its day, or a weekend on
Monday, has none.

- **Settlement tagging** as above, for each settled statement in the answer.
- **Payment due = the latest settled statement whose debit was found**, uncategorised or tagged
  `virement-interne` (untagged without that category), shown as the last statement. A statement
  whose operations mix currencies, or one without an amount, cannot be summed into a debit and is
  not settled, and an answer whose paging stopped early (page cap, empty page) has none; a debit
  the member put in another category is no settlement; the stored due is never replaced by an
  older statement. A statement in another currency than the card account's settles its debit but
  is not its due: the due is shown in the account's currency, and the bank sends no rate from the
  statement's.
- **Transactions are asked 40 days further back** than the usual window, never before a first
  sync's 90 days: the latest row is a debit date, and Boursorama reads `date_from` as the purchase
  date, so the usual window would cut the statement debited on that date short.

Known gaps: only booked operations are imported, dated by their booking date, so the card shows
nothing between two statements and a statement's purchases are dated on its debit date. An
operation the bank moves to the next statement after it was imported leaves the first untagged
(due unchanged) and counts twice once booked again. Without a current account in the same
connection, or for a statement bought on a single day, there is no payment due. A statement in a
currency no current account of the connection holds cannot match its funding debit either: its
purchases and that debit both count until a current account in the statement's currency is linked.

An immediate-debit card's purchases are each debited on its current account too: Boursorama lists
each one both on the card and on the current account (observed: 177 of 178 rows). The current
account's line is the one counted, so every sync leaves the card's synced rows out of the budget
(`budget_neutral`, see [Budget](./budget.md)), new rows and rows stored before the card was
recognised alike, even when the sync brings no new row (`leave_card_copies_out_of_budget`, #667).
Only when the sync also wrote a current account of the session with synced rows: Enable Banking
does not say which account a card draws on, so any account in the card's currency (or stored
without a real one, `XXX`) that both the bank and Picsou call `CHECKING` stands for it, a card the
shared-list fallback imports as `CHECKING` included. A card consented alone, beside a current account deleted here or taken over by hand (both skipped by the
sync), or beside a card the sync recognises but that is still stored as `CHECKING`, keeps its
rows counted, since they are then the purchases' only trace. A hidden current account still
stands for it: it is often a second connector's copy, whose visible twin counts. Only the card's
rows dated from the day every such current account holds synced rows leave the budget (the latest
of their oldest rows): the one the card draws on may be the one with the shortest history, and
older purchases, from a card synced alone before, may have no copy there, so they keep counting.
The flag is recomputed on every sync, both ways: once no such current account remains (deleted or
taken over by hand), the card's next sync brings its rows back into the budget. A current account
whose rows the bank refuses this time still stands for the card by the rows stored before (one
with none does not).
They stay on the card's page and in its export; rows the member typed on the card keep counting.
Categories put on the card's rows leave the budget with them.

Known gaps (#664 follow-ups):
- **Some purchases count nowhere.** Until the card's next sync after its current account is
  deleted; until the current account's first or next read for the card's purchases a sync brings
  while the bank refuses that account's rows (another current account of the session then sets the
  date); for good once the card is no longer an immediate-debit card while its rows keep the
  flag: a Caisse d'Epargne or La Banque Postale sync that reports it as another type, or the member
  retyping it to a type other than `CHECKING` on Enable Banking (Enable Banking never retypes a
  stored card, and turns a card set back to `CHECKING` into a card again on its next sync); after
  hiding a current account that is not a copy, or for a card drawn on an account outside the
  session while another current account is in it.
- **Some purchases count twice:** those between two current accounts' oldest rows, when the card
  draws on the one with the longer history; and, from the card's next sync on, those a current
  account taken over by hand already holds, since it keeps its rows but no longer stands for the
  card.
- **A card whose consent expired, or taken over by hand (#560),** keeps the flags its last sync
  set. A card read from a shared balance list has no nature and stays `CHECKING`: its rows count
  until a later sync recognises it.
- **Deferred-debit cards** have no link to their current account: Enable Banking does not say
  which account a card is debited from (#668). Their payment due and settlement tagging come from
  their statements (see the two sections above), and a settlement is found by amount among the
  requisition's current accounts. The balance of a card published as one resource is its `XPCD`
  balance (the real-time amount still owed); a card published statement by statement owes the sum
  of the statements still to be debited (`OTHR`).
- **A card never stores or matches an IBAN**: a card may carry its current account's IBAN, and
  matching on it would turn that account into the card, while storing it would leave two accounts
  sharing `(iban, currency)` and break the current account's own uid-rotation fallback. An IBAN
  stored before the card was recognised is cleared on its next sync. A rotated card uid therefore
  creates a second card. This predates #664 (the rows were `CHECKING` without an IBAN too).

### Balance-history reconstruction by source

After a sync commits, past balance snapshots are rebuilt from the synced ledger (see
[fortuneo.md](./fortuneo.md) for the securities replay). Participation is an **affirmative
allow-list**, not a default: a feed that silently drops rows would offset every earlier day,
and since `ON CONFLICT DO NOTHING` keeps written rows for good, only feeds proven complete
over their window are reconstructed. The lists live in `ledger/providers.rs`
(`COMPLETE_LEDGER_PREFIXES`, `COMPLETE_LEDGER_PROVIDERS`), each entry with the doc line that
proves it:

- **Enable Banking** (identified by the requisition id, never by the institution name in
  `provider`): bank-sync.md:28 — the first attach pulls the maximum available window (≈90 days)
  of booked rows, so the walk-back from today's balance is exact within that window. The first
  connection (callback, replayed callback, manual retry) and the scheduled cycle all reconstruct it
  the same way; days before the window are never invented. Covered by the once-per-cycle member
  sweep (`member_sync::after_import`).
- **Revolut**: revolut-sidecar.md:96 — the bounded 90-day window is fetched for every real
  pocket; non-EUR pockets import no transactions at all, so their ledger is empty and nothing
  is drawn for them. Covered by the member-wide sweep, and right after a first import is
  confirmed.
- **BoursoBank** (`bourso_` prefix, per-job sweep): bourso-bank.md:34,59-60 — 90 days of
  transactions per account from its own `/mouvements` page; aggregated third-party accounts are
  excluded entirely, so they have no account row and no ledger to walk.
- **Fortuneo**: its own post-commit pass (`ft_` prefix), scoped to accounts whose ledger was
  reconciled in full.
- **IBKR**: excluded from the shared sweep; its guarded trade-history importer
  (`fetched_through`, holdings revision) is the only writer of its history, with the cash it
  reports day by day.
- **Pushed accounts** (`ext_` prefix): never. Their past is what
  their source states ([snapshot-contract.md](snapshot-contract.md)).

Every other source (Trade Republic, whose ledger is "deliberately partial",
trade-republic.md:159; Wise, SimpleFIN, Finary, Louve, the exchanges and wallets; and the
sidecar banks not yet listed above) stays out of the sweeps until its doc proves a complete
window — adding one is a one-line entry plus its proving doc line.

Safety guards: backfill inserts never overwrite a stored snapshot, on the cash and the securities
path alike (`ON CONFLICT DO NOTHING` — a same-day sync upsert can still update that day's stored
row, only the backfill is fill-only). Two further checks exist on the **cash path only**
(`reconstruct.rs::cash`): derived days that already have a stored snapshot are reconciled against
it within 0.01 EUR (a mismatch skips the whole account), and the opening balance is checked
against the last snapshot before the first movement. The securities replay has neither check.

### Key files

- `backend-rs/src/sync/enable_banking/connector.rs` -- PSD2 adapter (RSA JWT, async account linking)
- `backend-rs/src/admin/mod.rs` (`EnableBankingCallLog`) -- In-memory log of raw Enable Banking responses, read by the admin page (see [admin-page.md](./admin-page.md#enable-banking-call-log))
- `PowensBankConnector.java` -- Scraping adapter (experimental, OAuth webview; `@Primary` removed in 1.0.0)
- `backend-rs/src/sync/enable_banking/entries.rs` -- Port interface with `AccountData`, `InstitutionData` records, `DEFAULT_COUNTRY`, and the shared `parseInstitutionId()` static parser
- `backend-rs/src/sync/enable_banking/` -- Orchestration: initiate, complete, retry, resync, type detection
- `RequisitionLifecycleWriter.java` -- Independent transaction checkpoints for consumed OAuth sessions and retryable failures
- `backend-rs/src/sync/enable_banking/` -- REST endpoints under `/api/sync/`
- `backend-rs/src/sync/enable_banking/requisitions.rs` -- Tracks connection lifecycle (CREATED/LINKED/FAILED)
- `frontend/src/components/shared/BankCountrySelect.tsx` -- Country picker, an Astryx `Selector` (a bottom sheet on a phone) populated from `GET /api/sync/countries`; its label hides with the search's in the add-account dialog, and a list it could not load shows as a warning under the field
- `frontend/src/features/sync/bank-countries.ts` -- `useBankCountryOptions`, the ordered countries and the snap to the first one, shared by `BankCountrySelect` and the account form's Astryx country field

### Flow

```
User initiates connection
        |
        v
SyncController.initiate() --> SyncService --> BankConnectorPort.initiateConnection()
        |                                         |
        |                          Enable Banking: POST /auth (RSA JWT)
        |                          Powens: build webview URL
        |
        v
User authorizes in browser --> redirect to /sync/callback?code=xxx&state=yyy
        |                      (frontend POSTs code + state to /api/sync/complete,
        |                       then lists the accounts it returns with a switch each
        |                       and goes to /accounts on Done;
        |                       the requisition is resolved by its stored state nonce;
        |                       http::finish_login_completions runs it as its own task,
        |                       so it ends even when the phone's browser drops it, #920)
        |
        v
SyncController.complete() --> SyncService.completeConnection()
        |                         |
        |                         v
        |               BankConnectorPort.exchangeCode() --> session_id
        |                         |
        |                         v
        |               RequisitionLifecycleWriter.checkpointSession()
        |                         |  (REQUIRES_NEW commit)
        |                         v
        |               BankConnectorPort.fetchBalances(session_id)
        |                         |
        |                         v
        |               upsertAccount() with detectType()
        |                         |
        |                         v
        |               AccountService.upsertSnapshot()
        |
        v
SchedulerService.dailyBankSync() --> SyncService.resyncAll()   (LINKED only)
                               --> SyncService.retryAllFailed() (FAILED: retry until LINKED or 90d expiry)
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Dual providers with `@Primary` | PSD2 can't access LEP/PEA/livrets; scraping covers all French account types | Single provider only |
| `@ConditionalOnExpression` for Powens | No-code activation: set env var, adapter appears; unset, it disappears | Feature toggles, profiles |
| Keyword-based type detection | Banks rarely expose a standardized type field; product name is the most reliable signal | Hardcoded institution-to-type mapping |
| Async polling for Enable Banking accounts | EB links accounts asynchronously after OAuth; polling (3 x 1.5 s) handles the delay | Webhook (EB does not provide one) |
| Permanent access token for Powens | Powens tokens do not expire; stored directly as the requisition ID | Refresh token rotation (not needed) |
| Independent requisition lifecycle checkpoint | OAuth codes are single-use; the exchanged session id and FAILED status must survive rollback of account/snapshot writes | `saveAndFlush` in the outer transaction (flushes SQL but still rolls back with that transaction) |
| PSU type encoded in the composite institution id | The id is already an opaque token the client round-trips untouched, so no new request field, no DTO change — and legacy two-segment ids stay parseable | A separate `psuType` field on `POST /sync/initiate` (one more thing the client must send back, plus a nullable column on `requisition`) |
| One PSU type resolved per bank, `personal` preferred | A personal-finance app should not ask retail users to pick a login flavour; only business-only banks need the other one | A Particulier/Pro toggle in the search UI |

## Enable Banking onboarding caveats

The setup wizard follows Enable Banking's browser-generated PEM path. Registration guidance
covers all required application fields, Production mode, and **Activate by linking accounts**
before the credentials form. **Request activation** is the commercial path. The Application ID
is the downloaded PEM filename without `.pem`. Import that application's private key instead
of generating an unrelated server key. See [setup-wizard.md](./setup-wizard.md).

In restricted mode, the application can access only the Control Panel holder's own accounts
linked to that specific application in the Enable Banking Control Panel. Because Enable Banking
credentials are instance-wide, linking accounts in a separate Enable Banking account does not
expose them to this Picsou instance; syncing individually owned accounts of other family
members requires lifting the restriction with Enable Banking (or using a dedicated integration
or manual entry). Link another eligible bank's accounts there before adding that bank in Picsou.
If a bank is authorized before its accounts are linked there (or if no account was selected on
the bank's consent screen), Enable Banking returns an `AUTHORIZED` session with `accounts: []`:
after polling, Picsou marks the requisition with `error_code = 'ENABLE_BANKING_NO_ACCOUNTS'`,
stops background retries, explains the likely cause in `BankSyncTab` and `SyncAllModal` (with a
direct Reconnect action and typed error code for the broken-connector report button), and reminds
members of per-bank linking in `InstitutionSearch` and Admin → Integrations → Enable Banking.
`BankSyncTab` gives the restricted-mode explanation to an administrator in advanced mode, who set
Enable Banking up; anyone else reads what to do: reconnect and tick the accounts on the bank's
screen.
The setup test checks application credentials and connectivity. It does not create a bank
connection or import accounts into Picsou.

Two pitfalls cost real users a lot of time during 1.0.0 testing — both are surfaced in the wizard now (`EBStep1Explain`, `EBStep2Credentials`):

- **PRODUCTION vs SANDBOX**: The Enable Banking developer dashboard defaults to SANDBOX, which only exposes fictitious test banks. A user who creates a SANDBOX application will reach the bank picker, see a list of unfamiliar test banks, and never find their real one. The wizard now shows a warning encart on step 1 and forces the user to tick a "my application is in PRODUCTION mode" checkbox before submitting credentials on step 3.
- **PSD2 scope is cash accounts**: PSD2 standardises consent for payment accounts (`CACC`). A bank may also share savings accounts (`SVGS`, such as a passbook), which are imported too (their type: see [account type detection](#account-type-detection)); whether it does depends on the bank. PEA, Assurance Vie and other investment products are out of scope — Enable Banking has no API for them. This is a permanent product limitation, not a Picsou bug. Users should be directed to the dedicated integrations (Trade Republic, BoursoBank sidecar, Finary) or manual entry. The wizard surfaces this on step 1, and `BankSyncTab` repeats the note under "Add a bank", above the search: current accounts, and savings accounts when the bank shares them.

## Enable Banking configuration: the configured pieces

Enable Banking needs the following, stored/loaded in **two different places** — a distinction that has confused operators:

| Piece | Stored in | Set via |
| --- | --- | --- |
| Application ID | DB (`app_setting`) or `ENABLEBANKING_APPLICATION_ID` | Setup wizard / Administration → Banques et intégrations |
| Redirect URI | DB (`app_setting`) or `ENABLEBANKING_REDIRECT_URI` | Setup wizard / Administration → Banques et intégrations |
| **RSA private key** | **Filesystem** (`/data/keys/enablebanking-private.pem` in Docker, `backend/.local/keys/enablebanking-private.pem` in dev), or `ENABLEBANKING_PRIVATE_KEY_PATH` / inline `ENABLEBANKING_PRIVATE_KEY` | Setup wizard keypair step / **Administration → Banques et intégrations, key step** |

**Application ID == Key ID.** Per Enable Banking's [quick-start spec](https://enablebanking.com/docs/api/quick-start/) the JWT header `kid` *is* the application's ID and the private key file is named `<applicationId>.pem` — so the "Key ID" is never a distinct value. Picsou therefore collects **only the Application ID** (in both the wizard and the admin page) and derives the Key ID from it: `EnableBankingConfigProvider.keyId()` returns an explicitly-configured value if present (legacy `ENABLEBANKING_KEY_ID` env / `key-id` DB row, kept for backward compatibility), otherwise falls back to `applicationId()`. `SetupService.writeEnableBankingConfig(applicationId, redirectUri)` writes the `key-id` row in lock-step with `application-id` so a later app-id change can't be shadowed by a stale DB key-id (which, being DB-first in `resolve()`, would otherwise win).

`EnableBankingConfigProvider.isConfigured()` requires app id + key id + redirect URI + a parseable private key; `isConfiguredLenient()` / `privateKeyPresent()` are cheap, **non-parsing** checks used by status surfaces and the admin integration toggle (so a malformed key reports as "present" rather than 500-ing the page — the parse error surfaces at real use in `privateKey()`).

Because the text fields (Application ID + Redirect URI) live in Postgres while the key is a file, they can be "saved" while the key is absent — e.g. configuring via the Admin page, abandoning the wizard after the credentials step, or losing the `/data/keys` volume while the DB survives. Symptom: institution search / sync fails with a `SyncException` (HTTP 502).

**Recovery / management:**
- The **Administration → Banques et intégrations → Enable Banking** card shows a readiness banner and two steps, each checked once the server has it: the application (ID and redirect URI) and its key. Choosing the `.pem` Enable Banking downloaded imports it; behind « Avancé », the key can be pasted, or **generated** on the server (idempotent — the stored pair's public part comes back, never a new key, so an uploaded public key stays valid). Endpoints: `POST /api/admin/settings/enablebanking/keypair` and `/keypair/import` (mirror the wizard's but without the setup-complete guard, so they work post-setup). `GET /api/admin/settings` returns `enableBanking.privateKeyPresent`.
- Connector errors are **field-specific**: `EnableBankingBankConnector` names the single missing piece (e.g. *"Enable Banking private key is missing on the server…"*) instead of a blanket "not configured", so the operator knows exactly what to fix.

## Gotchas / Pitfalls

- **Powens is gone in 1.3.0**: the adapter existed only in the Java backend. Setting `POWENS_CLIENT_ID` does nothing.
- **Enable Banking RSA key**: The private key must be PKCS8 PEM format. The `ENABLEBANKING_PRIVATE_KEY` env var can contain literal `\n` characters -- both formats are handled in `parsePem()`. The key lives on disk, **not** in the DB — see "Enable Banking configuration" above; setting only the text fields (Application ID + Redirect URI) leaves searches failing until a key is generated/imported.
- **Local dev key path**: the `dev` Spring profile stores the generated key under `backend/.local/keys/enablebanking-private.pem` so bare-metal macOS/Linux runs do not try to create Docker's `/data/keys` directory at filesystem root.
- **The callback URI must be HTTPS — a plain-HTTP deployment cannot sync banks.** Enable Banking rejects `http://` redirect URLs for PRODUCTION applications, and PRODUCTION is the only mode that lists real banks (see the SANDBOX pitfall above), so there is no HTTP escape hatch. Docker deployments must therefore terminate TLS: add `tls` to `COMPOSE_PROFILES` for the bundled Caddy proxy (see [docker-deployment.md](./docker-deployment.md)) or use an existing reverse proxy. Note that Enable Banking never *fetches* the callback URL — the redirect is browser-side only (`window.location.href = authLink`, then the SPA POSTs the `code`) — so a certificate from Caddy's internal CA works fine on a LAN, as long as the family's browsers trust its root.
- **Enable Banking redirect URI must be registered**: `ENABLEBANKING_REDIRECT_URI` defaults to `https://localhost:5173/sync/callback` for local development, matching Vite's HTTPS dev server. In production, set it to the public frontend callback URL (for example `https://picsou.example.com/sync/callback`). The exact same URL must be registered in the Enable Banking developer portal under the application's Redirect URIs. A mismatch causes a `REDIRECT_URI_NOT_ALLOWED` 400 error at auth initiation — it surfaces in the Add Account modal bank wizard.
- **ALREADY_AUTHORIZED**: If the OAuth code is reused (e.g. browser back button), `SyncService.completeConnection()` catches the error and falls back to refreshing the latest linked session **of the same institution** instead of failing (a replayed Revolut callback must not resync BNP).
- **OAuth `state` correlation**: each initiation stores a random single-use nonce on the requisition; the callback resolves the requisition by it (member derived from the row — this is what makes admin-impersonated connections complete correctly). See [ADR 2026-07-08](../decisions/2026-07-08-oauth-state-requisition-correlation.md).
- **Session identifiers stay out of logs**: Enable Banking session ids are opaque references that still identify a long-lived PSD2 consent. Use the internal requisition id and institution name for log correlation; never print the raw session id.
- **One bank-status query key**: bank-sync feature hooks own `syncKeys.banks()`, and every complete/retry/reconnect/delete mutation invalidates it. Components must use those hooks rather than introducing a parallel key such as `['sync', 'connections']`, or another sync surface can remain stale until its polling interval elapses.
- **Type upgrade on resync**: an account the bank reports as a card is upgraded from `CHECKING` to `CREDIT_CARD` on the next sync. Manual user changes are preserved (only `CHECKING` is upgraded), so an account the user set back to `CHECKING` by hand is upgraded again.
- **Both providers are optional**: The app starts fine without either. No `BankConnectorPort` bean is required at startup.
- **Enable Banking uid instability.** EB 0.16.4 changed the account uid derivation for ASPSPs that
  don't expose per-account currency. Picsou first matches the current uid, then uses currency-aware
  IBAN matching and uid refresh after a rotation; if neither key matches, it may be treated as a new
  account after an EB provider upgrade. This is tracked by `V46__account_iban.sql`.
- **A business bank in the list can still fail at authorization**: Enable Banking
  lets an ASPSP declare `required_psu_headers` that must accompany `/auth`.
  Picsou does not send them, so a business bank may now be *findable* yet fail
  when connecting. That is a different failure from "the bank isn't listed" —
  don't re-diagnose the search path for it.
  This caveat does not exclude all business banks. Restricted-mode account linking also
  applies to business accounts.
- **`IntegrationsHealthService` queries `/aspsps` unfiltered too**, deliberately:
  it is a JWT/connectivity probe (`toBodilessEntity()`), and leaving a lone
  `psu_type=personal` there would read as an oversight.
- **Bank logos**: `InstitutionData.logoUrl` (Enable Banking only — Powens hardcodes `null`) is captured at connection time and copied onto each `Account`. See [bank-logos.md](./bank-logos.md) for the capture/backfill flow and the account card fallback to `color`.
- **Deleting the last account on a requisition deletes the requisition** (see [the account-deletion ADR](../decisions/2026-08-11-account-deletion-removes-its-connection.md)). `upsertAccount` refuses to resurrect a soft-deleted account, so a requisition whose accounts are all deleted can never produce one again — it would sync forever, cost an outbound call per run, and still appear in "Sync accounts" offering to sync something the user removed. `AccountConnectionService` removes it once no live account is left; a requisition backing several accounts survives until the last one goes. The confirmation dialog names the bank first (`GET /accounts/{id}/deletion-impact`), because getting it back means a full OAuth round trip through the bank — unlike a wallet, which is re-added by pasting an address.
- **`account.requisition_id` is what makes that possible, and it is nullable on purpose**: every other connector is recognisable from `external_account_id` (`wallet_`, `amundi_`, `tr_`, `bd_`, `ibkr_`, `sfin_`, `wise_jar_`, `degiro-portfolio`), but an Enable Banking account holds the bank's own opaque id and carries no namespace. V76 adds the column and `upsertAccount` sets it on **both** the create and the update path, so rows that predate it link themselves on their next sync. The V76 backfill matches `provider` against `institution_name` and deliberately skips members holding several requisitions for one institution — a name cannot say which one, and those rows keep their connection rather than risk removing the wrong one. Do not read `NULL` as "not a bank account".

## Tests

- `SyncServiceCardAccountTest` -- a new card is created as one with its nature and name; an account imported as `CHECKING` becomes a card and loses its technical name; a type, nature or name the user chose is kept
- `EnableBankingAccountDataTest` -- card resources (type, nature per `details` token, name order, `legacyName`, `XXX` currency); a current account keeps its type and name order; a whole session shaped like a redacted live Boursorama capture (three current accounts, immediate cards with a lone `OTHR`, a deferred card with `OTHR` and `XPCD`)
- `SyncServiceTest` -- unit tests for upsert logic, retry flow, checkpoint ordering on fetch/upsert failures, and logo matching for both the current and the legacy institution id format
- `RequisitionLifecycleWriterTest` -- session/nonce transitions and `REQUIRES_NEW` propagation invariant
- `AddAccountModal.test.tsx` -- the "Business accounts" line shows for a business-only institution, and not for a retail one nor for an unrecognised PSU type; the bank's link is asked for only after the authorize screen's Continue
- `EnableBankingConfigProviderTest` -- DB/env resolution precedence, and `keyId()` falling back to the Application ID vs honoring an explicitly-configured value
- `EnableBankingBankConnectorTest` -- JWT build / institution search against a mocked provider, plus the pure catalog helpers: `resolvePsuType` (business-only banks, the Swan regression), `toInstitutions` (composite id, de-duplication, country fallback) and `parseInstitutionId` (three-segment, legacy two-segment, unexpected PSU segment)
- `BankConnectorPortTest` -- `parseInstitutionId` cases (name+country, three-segment id with a PSU type, blank country segment, no separator, name containing `"::"`, `null` input)
- `SyncControllerTest` -- `GET /countries` returns the service result; rate-limit-exceeded returns 429 without calling the service; `/countries` and `/initiate` use independent buckets
- `ReportConnectorIssueButton.test.tsx` (frontend) -- prefilled GitHub URL contains only connector id, typed error code, app version, and runtime; free-text bank errors and PII are dropped; dialog shows exact prefilled text with no network calls; hidden in demo mode; wired on sidecar panels and Enable Banking failed rows
- `BankCountrySelect.test.tsx` (frontend) -- loading fallback (no error shown), live options with default-country-first ordering, `onChange` on selection, visible error on a failed fetch with no prior data, visible error on an empty-but-successful response, error suppressed when stale-but-real data is still shown during a failed background refetch, snap-to-first-available when the current value isn't in the loaded list
- `InstitutionSearch.test.tsx` (frontend) -- the not-configured notice replaces the countries error and the search error (admin link, member wording), a transient countries error is rendered full-width, the restricted-mode note shows to an administrator only, an empty search says no bank of that name serves the country, and N26's France entry names Germany for the Spaces
- `BankSyncTab.test.tsx` (frontend) -- back from the bank, only the accounts it shared are listed with their switches, and Done goes to Accounts; a failed return clears with Retry; an expired consent offers Reconnect only; the restricted-mode explanation goes to the administrator
- `AdminControllerTest` -- `getSettings` reads the resolved provider; `updateEnableBanking` delegates the 2-arg writer
- `IntegrationsServiceTest` -- `isEffectivelyEnabled` = stored flag OR detected config (env/DB/session presence)
- Manual integration testing against real provider APIs

## Links

- Related ADR: [Dual bank providers](../decisions/2026-03-01-dual-bank-providers.md)
- Related ADR: [Ports and adapters](../decisions/2026-01-01-ports-and-adapters.md)
- Downstream feature: [Budget & Cashflow](./budget.md) (consumes ingested transactions)
- Related: [bank-logos.md](./bank-logos.md) — logo capture/backfill and account card rendering
