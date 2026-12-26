# Feature: Caisse d'Epargne sync

> Last updated: 2026-12-14
> Status: sidecar, backend and frontend are in the codebase. `docker/docker-compose.yml` runs the `caisse-epargne-auth` sidecar; `application.yml` gives the backend its URL. The user connects from the Sync page (Caisse d'Epargne tab) or the add-account modal: the bank's virtual keypad replaces the sign-in form, the user clicks their own digits, then approves in Sécur'Pass. There is no keypad table: the sidecar never maps a key image to a digit. Scheduled imports reuse the approved session while it remains valid. Tested offline only: no test covers a full login against the real bank, and the card-transaction `accountIds` is still unverified live (see the sidecar README).

## Scheduled imports

The [daily job](scheduler-catch-up.md), optional startup sync and full member sync
queue the same account import as the Sync button. The worker sends the saved
session to `/accounts`. It never starts the keypad or Sécur'Pass flow.
Temporary failures leave the session available for the next slot. If the
session expires or becomes unreadable, reconnect from the Sync page.

At the start of an import, the [shared BPCE reader](bank-sync.md#bpce-session-renewal)
requests a fresh access token if the cached one could expire during the read.
Picsou keeps cookie changes confirmed by the bank even if the subsequent
account import fails. The bank still decides when to require Sécur'Pass.
Synthetic tests cover these transitions, including retention of the last
successful import. A real session may expire before the next slot.

## Context

The sidecar logic lives in the shared `services/base/bpce` package and the sync logic in `BpceSyncEngine`; Banque Populaire uses both with its own `Site` and bank descriptor ([ADR](../decisions/2026-11-05-bpce-shared-sidecar-and-engine.md), [banque-populaire.md](banque-populaire.md)). This connector keeps its table, `ce_` prefix and REST paths. The shared code logs under the `bpce` logger name.

The `caisse-epargne-auth` sidecar drives the browser login (`POST /initiate`, `POST /keypad`, `POST /complete`), then replays the stored bank session to a bearer token and reads accounts and transactions (`POST /token-check`, `POST /accounts`). The backend stores that session encrypted, calls the sidecar on demand and at scheduled times and writes the result. It mirrors the BoursoBank connector with the differences below.

## How it works

**PER detail:** the sidecar reads the insurer detail the way the bank's insurer app does
(observed live 2026-10-15): `prepareRouting` for the insurer's own contract id, a third OAuth
token from the same stored session, the insurer's `clientToken` JWT, then
`etna-web/rest/v2/contratVie/load`. See the sidecar README. A PER whose
detail cannot be read is listed in `unavailable` and keeps its last values; it never fails the
other accounts. Mixed euro-fund/support classification is still tested with synthetic fixtures
only (the observed contract held no euro fund). A real end-to-end sync is still required
before claiming a successful PER import.

- `POST /api/caisse-epargne/sync` queues one sync (202). It is rate-limited like the other sync endpoints (10 requests/min per IP, shared `syncBuckets`).
- `GET /api/caisse-epargne/status` returns `isActive`, `syncStatus`, timestamps, `lastSyncError`, `unsupportedCount` and the `unsupported` list (`externalId`, `familyCode`, `subFamilyCode`; the last is null when the bank sends no sub family and on a list stored before it was recorded). The Sync tab shows each as `family/sub`, never its id. Known codes are named before the code, e.g. "Revolving credit (2/11)" (`6/12` personal loan and `6/13` home loan are named too for the shared panel, though Caisse d'Epargne never lists them: it imports both, and `LOAN` is not a provisional kind here, so an unreadable loan entry fails the synthesis instead of being listed), and while the session is active the success line adds how many contracts were not imported.
- `DELETE /api/caisse-epargne/session` deletes the stored row and answers `{removed, bankSessionRevoked: false, message}`. **It does not revoke the bank session**, which may stay active until it expires. The UI must say so and must not claim a logout.
- The sync fetches outside any transaction, validates the whole snapshot, then writes every account and its transactions in one transaction. A failure on any account rolls all of them back.

### Storage (session cookies and identifier, never the password)

Its session is a `sidecar_session` row with `bank = 'CAISSE_EPARGNE'` (table `caisse_epargne_session` from `V109` until `V142`). The password and the Secur'Pass are never stored. The session state is encrypted with `CryptoEncryption`. Since `V145`, `encrypted_credentials` holds the identifier of the last successful login (`{"customerId": …}`, encrypted with `CryptoEncryption`) so a reconnect does not ask for it again (see "Remembered identifier" below). It never holds the password, so it cannot drive an unattended login. A session the bank rejects (`SESSION_EXPIRED`) or Picsou cannot read (`INVALID_SESSION_STATE`) becomes inactive and the user must reconnect: it cannot be renewed silently. `last_sync_error` is a CHECK listing exactly `SidecarBank.CAISSE_EPARGNE.codes()`. `unsupported_contracts` holds the last list of contracts the bank reported but Picsou does not import.

### Supported products

- **Current account** (`CURRENT_ACCOUNT` → `CHECKING`), with its transactions. A family-`1` contract carrying an explicit `identification.contractPfmId: null` has no PFM feed and is listed in `unsupported` (keyed by `contract:<contractId.id>`, with its cards skipped) so every other account still imports; an absent `contractPfmId` key or a malformed non-null id still fails the synthesis. A synthesis parse error logs `synthesis unreadable: code=<code> rejected=<field path>` (field names and positions only, never account values) before failing with `UPSTREAM_FORMAT_CHANGED`.
- **Livret A** (`LIVRET_A` → `LIVRET_A`), with its transactions.
- **Livret Jeune** (`LIVRET_JEUNE` → `LIVRET_JEUNE`), with its transactions. The bank files it under the Livret A's code (`3/01`); the product label tells them apart (`JEUNE` in the label). A `3/01` product labelled like a LEP (`LEP`, `EPARGNE POPULAIRE`, whole words) is imported as a `LEP`. An account first imported as a Livret A is re-typed on the next successful import of that account (same external id, history kept). Until then it keeps its type and balance: a run where its transactions cannot be read leaves it out, like any other savings account, except for a LEP (below), which is imported without its transactions.
- **LDDS** (`LDDS` → `LDDS`), with its transactions. It is a product of its own: it shares the Livret A's regulated rate, never its ceiling. The bank sends each account's own ceiling (`ceiling` in the sidecar contract); nothing hardcodes an LDDS ceiling or reuses the Livret A's.
- **PEL** (`PEL` → `PEL`; sub code `3/04`) and **LEP** (`LEP` → `LEP`; sub code `3/27`), each with its balance and transactions, read like a Livret A (observed live 2026-11-06: both carry a `contractPfmId`). Their ceiling is carried by the port, not persisted (see gaps). A PEL or LEP the sidecar cannot read (no integer `contractPfmId`, no balance, a negative balance) is listed in `unsupported` instead of failing the sync, since only one live run backs that shape (the sidecar log says which field, see its README). A PEL or LEP whose transactions cannot be read is still imported from the synthesis, without transactions that run, rather than dropped. A synced PEL or LEP that later turns up unreadable keeps its last values (rows are never deleted or flagged) and appears in the unsupported list as well.
  **Upgrading.** Update the sidecar and the app together: an older backend refuses the whole snapshot, current account included, as soon as it holds a PEL (an unknown kind); the `LEP` kind is already known to it, so a snapshot with a LEP and no PEL syncs on either. The `caisse-epargne-auth` image is tagged `:latest` in `docker/docker-compose.yml`, so skew is easy to hit if the app is pinned. An older sidecar with this backend is fine (PEL and LEP stay unsupported). A PEL or LEP the user created by hand before this version is not adopted by the first sync, which creates its own: delete or archive the manual one first, or net worth counts it twice (adoption by IBAN or name is the cross-connector "LINK / CREATE / SKIP" gap below). Rolling back the app alone is not safe for a PEL holder (same refusal): roll the sidecar back with it. The stored unsupported list itself is read tolerantly; an older backend that cannot read the new field shows an empty list until its next sync.
  An unreadable PEL or LEP *transaction* feed (a LEP filed under `3/01` included) is the one exception to the general rule below: the plan is imported from its synthesis entry with no transactions that run (balance updated, a sidecar warning with the code), not left in `unavailable`. If the feed is permanently unreadable (for example rows filed under another account id) the plan keeps an empty history with no status to show it; the sidecar warning is the only trace.
- **PER** (`PER` → `PER`): owned unit-linked positions (ISIN, quantity, bank NAV, NAV date and line value) and the separate euro-fund pocket when complete insurer details are available. EUR market quotes update each resolved line between bank syncs; other lines retain their bank value, marked stale with the bank NAV date. The euro fund stays fixed until another sync. No transactions are read, no IBAN. Negative or unreconciled details refuse the sync. Legacy payloads without PER details preserve existing positions rather than clearing them. Lines are updated in place by ticker, never deleted and recreated, so a buy-in the member entered by hand survives a sync (the insurer reports no cost); only a fund the insurer no longer reports is removed.
- **Personal loan and home loan** (`LOAN` → `LOAN`; sub codes `12` and `13`): the bank shows the outstanding capital as a figure <= 0; Picsou stores it positive (like any `LOAN`) and applies the liability sign itself. A positive outstanding refuses the sync. No transactions are read on the loan itself. See "Personal loan" below.
- **Card** (`CARD` → `CREDIT_CARD`): liability; balance = outstanding, stored <= 0 like the Amex card; a positive outstanding refuses the sync. Its nature (`IMMEDIATE_DEBIT`, `DEFERRED_DEBIT`, `CREDIT`) is stored in `account.card_nature` (migration `V111`), with `paymentDueAmount` (the outstanding) and `paymentDueDate` (next due date). An `IMMEDIATE_DEBIT` card's operations are left out of the budget (see below).
- **Assurance vie** (`ASSURANCE_VIE` → `ASSURANCE_VIE`; sub code `4/05` like the PER, told apart by the product code `ESSEN` in the bank contract id, observed live 2026-11-06 on Millevie Essentielle): the same insurer detail as the PER, so the owned unit-linked lines (ISIN, quantity, NAV) show as holdings and the euro fund as the cash pocket labelled "Euro fund (last sync)". Repriced between syncs, snapshotted and charted by the same rules as a PER (`providers::is_insurer_contract`, one definition shared across valuation, holdings edits, history, intraday, P&L, daily snapshots and `AccountResponse.isInsurerContract`: non-manual `PER` or `ASSURANCE_VIE` classified from its `ce_` or `bp_` `external_account_id` prefix whenever an external id is stored, with a legacy provider-name fallback only when `external_account_id` is absent). Because `PUT /api/accounts/{id}` permits editing `provider` on synced accounts (which the next on-demand sync overwrites), keying on sync provenance preserves insurer history, valuation and the frontend euro-fund display (`hasSyncedEuroFund` reading `isInsurerContract`, while keeping pre-#485 compatibility for existing `PER` accounts) even after a rename, and prevents manual accounts or foreign synced accounts (such as CORUM Life) from being misclassified. The insurer leaves the unit-price date out for this contract, so a line without one takes the contract's valuation date. A `4/05` contract with any other product code stays a PER and the reader refuses it visibly: it is also listed under `unsupported` (a new insurer product), as is a `4/05` entry whose `identification` is missing or unreadable (its kind cannot be told, so it never fails the sync). A contract whose synthesis entry cannot be read is listed in `unsupported`, and so is one whose insurer detail no longer parses or comes back without its detail object (it is also left out of `accounts`, so it keeps its last values; malformed JSON counts as a transport failure and is not listed); a network or session failure on the insurer chain is not listed; one that was already synced keeps its last values meanwhile (rows are never deleted or flagged), so a changed insurer format shows as a stale figure plus an entry in that list, with the sidecar warning naming the field. The fallback price date can be later than the insurer's real price date, so a fund can read as priced on the valuation date. A contract first imported as a PER and now recognised as an assurance vie is retyped on its next sync (same row, history kept); its holdings are rewritten from the insurer's lines. These kinds are enabled per bank by `Site.provisional_kinds`: Banque Populaire enables Compte sur Livret (`3/02`), PEL (`3/04`), LEP (`3/27`, and `3/01` labelled LEP), term deposits (`4/09`), cooperative shares (`4/10`), PER (`4/05`, issue #524) and loans (`6/12`, `6/13`) while keeping `ASSURANCE_VIE` off (not observed there). **Upgrading:** update the sidecar and the app together (an older backend refuses the snapshot on the unknown kind). An assurance vie created by hand is not adopted: delete or archive it first, or net worth counts it twice.
- **Not supported:** home insurance and any other contract family or sub code (PEA, other savings). The sidecar lists them in `unsupported` by id, family and sub-family code only; they never become accounts and never fail the sync. The codes are short and plain or `?`, and the backend bounds them again (`[A-Za-z0-9_-]{1,8}` or `?`, id cut at 128 characters). The sidecar also logs one line per such contract with its codes and the length shape of its id (the letters of the id and the bank's catalogue name only with `CE_LOG_PRODUCT_DETAILS=1`, see the sidecar README), so the codes of a new product can be read from a real sync before it is supported.

### Personal loan

- **Second token.** The loan detail is refused to the main token. The sidecar mints a second OAuth token from the same stored SSO session (another client and scope), cached apart from the main one and only when the synthesis holds a loan. Nothing new is stored by the backend: the same encrypted session serves both.
- **Loan → Debt.** When the sidecar could read the detail (`loan` not null and every field usable), the sync creates or updates the loan account's `Debt`: borrowed amount, nominal rate, monthly payment (insurance included), monthly insurance, lender `Caisse d'Epargne`, `startDate = firstDueDate − 1 month` (the amortization schedule dates installment *i* at `startDate + i months`, so the first lands on the first due date; when the first due date is the last day of its month and the last due date falls on a later day, the first was clamped, so `startDate` takes the last due date's day: a loan from 2042-02-28 to 2042-05-31 runs Feb 28, Mar 31, Apr 30, May 31; when the anchor month is itself shorter, as for a loan from 2042-03-31 whose `startDate` can only be 2042-02-28, the schedule takes the due day from `endDate`, see `docs/features/loans.md`), `endDate = lastDueDate`. Only these fields are written: file fees and anything else the user typed stay. A missing or odd detail never fails the sync; the account is still imported and an existing `Debt` is left as it was. An amount the `debt` columns (`NUMERIC(20, 8)`) cannot hold, from 999 999 999 999.999999995 up, counts as odd: its insert would roll back every account of the import.
- **Home loan.** Same import, read from the home-loan app with a third token on the BPCE hosts (see the sidecar README). Its detail gives no debit IBAN: the sync never sets or clears the `Debt`'s linked account, so a property the user linked the mortgage to stays linked across syncs and still counts in that property's equity. The installment rows are not tagged.
- **Duration limits.** Both loan parsers accept integer durations from 1 through 600 months (50 years). The ceiling bounds the cost of the exact annuity fallback. Longer durations raise `INVALID_LOAN_DETAIL` before date or insurance calculations. A home loan within the limit whose computed first due date falls before year 1 raises the same error. Only the affected loan is listed in `unavailable`; all other accounts remain importable.
- **Insurance.** For both loan types, monthly insurance is the installment minus the nominal-rate annuity, rounded to the cent with half-cent ties rounded up. The annuity divides the borrowed amount by the sum of discounted payments. Binary doubling computes that sum in logarithmic time without subtracting nearly equal numbers. Its Decimal precision grows with the rate's negative exponent. Directed rounding bounds the exact annuity from below and above. If those bounds round to different cents, exact rational arithmetic determines the rounded annuity. A synthetic loan of 100.50 over two months at 12 percent has an exact annuity of `51.005`, rounded to `51.01`, leaving insurance of `28.99` from a payment of 80. A loan of 12,000.24 over 48 months with a payment of 280 and a nominal rate of `2e-100` percent retains its annuity of `250.01` and insurance of `29.99`. With a principal of 12,000 at `1e-56` percent, insurance remains `30.00`.
- **Debited account.** When the bank sends a debit IBAN, `Debt.linkedAccount` is the member's EUR account with that IBAN: the one in this import when the bank shows that IBAN exactly once, else an account already stored with it, else none. The connector accepts only EUR, so the stored-account lookup includes currency. EUR and GBP accounts imported by Enable Banking can share an IBAN without making loan linking ambiguous or aborting the sync. The IBAN itself is still never stored on a Caisse d'Epargne account.

### Budget tagging of the deferred-debit card settlement

A `DEFERRED_DEBIT` card's operations count once as expenses on the card account. The monthly debit that settles it on its current account is therefore tagged `virement-interne` (internal transfer), so it is not counted twice. Strict on purpose: the current account is the card's parent as the bank reports it (`parentExternalId`) and must be in this import, the due date must be reached, the debit must fall on that day for exactly the sum of the card's operations for that due date, with a settlement type code (or none), exactly one candidate and no category yet. Anything else stays untouched; re-running changes nothing. A member with no `virement-interne` transfer category gets no tagging. The card account itself is never given a `parentAccountId` (see gaps).

### Budget of an immediate-debit card

Each operation of an `IMMEDIATE_DEBIT` card is also debited, line by line, on its current account, and that line is the one counted. Every sync therefore marks the card's synced rows `budget_neutral` (#667, shared with Enable Banking, see [Bank sync](./bank-sync.md#account-type-detection)): they stay on the card's page and leave every budget query. Only when the sync also wrote the card's parent current account (`parentExternalId`), and only the card's rows dated from the parent's oldest synced row on: when the parent is missing from the import, deleted here or has no row yet, the card's rows are the purchases' only trace and keep counting. The flag is recomputed on every sync, so deleting the parent brings the card's rows back on the next one. Rows the member typed on the card keep counting.

### Budget tagging of loan rows

On the current account the loan is debited from, two kinds of rows are categorized. The rules match the card settlement tagging:

- The debited account must be **in this same import** under an IBAN the bank shows once. A matching account stored outside the import is not tagged (none of its rows are in the import).
- **Disbursement:** a credit equal to the borrowed amount (±0.01), whose label contains `FINANCEMENT` (case-insensitive), dated from the signature date − 5 days to the first due date → `virement-interne` (internal transfer, not income). Skipped when the bank gives no signature date.
- **Installment:** for each due date `firstDueDate + k months` up to the last due date, a debit equal to the monthly payment (±0.01), dated within ±5 days → `credit` (expense, named *Crédit*). That default category is created for the member on first need; an archived one is never revived, and the rows then stay untagged.
- Rows are matched only among this import's transactions. The 365-day window limits paging, not rows: every row on a page that is read is imported, and the account is paged to the end unless rows are seen newest first (see below). A disbursement or installment dated before the window is therefore tagged when its row is imported and matches the rules above. With newest-first paging, only the last page read reaches past the window, so a loan signed more than about a year before the first sync usually gets no disbursement tag and most of its older installments stay untagged.
- Exactly one candidate per expected event, else nothing is tagged. A row that already has a category is never overwritten. Re-running the sync changes nothing. Only counts are logged.

- External account ids and transaction ids are prefixed `ce_`. Transactions are upserted by `(account, externalId)`; rows are never deleted, manual rows are never touched. Each sync reads at least the last 365 days of current-account, Livret A, LDDS, PEL and LEP transactions (whole pages), so a long-held account imports at least its last year on the first sync and older stored rows stay untouched. They are requested ordered by accounting date; the direction is not confirmed live. Paging stops early only after rows are seen newest first, otherwise the account is paged to the end. More than 60 pages before the window is reached (or to the end) fails with `UPSTREAM_FORMAT_CHANGED` `cause=page-cap`. Cards have no window and are paged to the end under the same cap. All reads share the 100 s `/accounts` deadline, so a heavy combination can fail as `UPSTREAM_UNAVAILABLE` (`accounts deadline exceeded`) before any page cap.
- Anything unexpected refuses the whole snapshot with `UPSTREAM_FORMAT_CHANGED`: unknown `kind`, non-EUR, missing balance, duplicate account, `snapshotComplete=false`, empty list, id over 100 characters.
- A positive computed card outstanding refuses the whole sync (`UPSTREAM_FORMAT_CHANGED`) on purpose: the sign of the amount is unconfirmed, and it stays refused until a live run confirms it.
- `unsupported` contracts are only counted in the status. They never become accounts.
- Only the synthesis and the current account can fail the whole sidecar import. Any other account the sidecar cannot read (Livret A, LDDS, card, loan detail, PER detail) is left out of `accounts` and listed in `unavailable` (`externalId`, `kind`, `code`). The backend ignores that key: the account is simply not updated this run, and nothing is deleted. A PEL or LEP whose synthesis entry is unreadable is the exception: it is listed in `unsupported` (with the failing field path in the sidecar log), not in `unavailable`.
- The IBAN is **not stored** and the card account is **not linked** to its current account (see gaps).

### Error codes

`SESSION_EXPIRED`, `UPSTREAM_UNAVAILABLE`, `UPSTREAM_FORMAT_CHANGED`, `INVALID_SESSION_STATE`, `INTERNAL_ERROR`, plus the login codes `INVALID_CREDENTIALS`, `KEYPAD_CHANGED`, `APP_VALIDATION_TIMEOUT`, `AUTH_ATTEMPT_EXPIRED`, `KEYPAD_EXPIRED`, `INVALID_POSITIONS` (the last two added to the `last_sync_error` CHECK by `V110`). Same RFC 7807 `detail` scheme as Bourso.

### Configuration

`app.sidecars.caisse-epargne-auth.url` (env `CAISSE_EPARGNE_AUTH_URL`, default `http://caisse-epargne-auth:8001`). The shared sidecar key and URL validation come from `SidecarWebClientFactory`.

## Authentication

Login is three backend calls that drive the sidecar's browser login (`POST /initiate`, `POST /keypad`, `POST /complete`). The bank's password page is a virtual keypad whose ten key images are shuffled at every connection. The sidecar does not read them: it sends the images to the UI, the user clicks their own digits on the keypad drawn in place of the form (`ConnectorKeypad` in `BpceSessionPanel`), and only the clicked positions come back. The human then approves the sign-in in the Sécur'Pass app: nothing automates that step. The completion request stays open while they do; when the approval happens in the bank's app on the same iPhone, iOS drops Safari's pending request (nginx logs a 499) while the backend carries on and stores the session. The panel then keeps the Sécur'Pass card and polls the session status every 3 s for up to 180 s: as soon as it is live it queues the first sync, as a direct answer would have. The bank's session lives a few minutes only, so a sync started by hand much later finds it expired.

| Endpoint | Body | Answer |
|---|---|---|
| `POST /api/caisse-epargne/auth/initiate` | `{customerId}` | `{processId, keypad: {images: [10 PNG data URIs], columns: 5}, expiresInSeconds}` |
| `POST /api/caisse-epargne/auth/keypad` | `{processId, positions}` | `{processId}` |
| `POST /api/caisse-epargne/auth/complete` | `{processId}` | `{connected: true}` |

- Bodies are read strictly: an unexpected field (a password, typically) is refused, never ignored. `customerId` is 1 to 20 digits, or empty to reuse the remembered identifier; `positions` is 6 to 12 indexes, each 0 to 9, in the user's click order. Anything else is a 4xx before the sidecar is called and before an attempt is consumed.
- **No password reaches Picsou.** It only exists in the user's browser, as clicks on key images. The positions are the password in disguise: they are never stored, logged, echoed or put in an error, and the adapter's request bodies redact the identifier and the positions in `toString`. Only the session cookies and the identifier are stored, both encrypted.
- The keypad the sidecar returns is checked before it is shown: exactly 10 images in 5 columns, each a PNG data URI of at most 16 KB with a plain base64 payload. Anything else is `KEYPAD_CHANGED` and the process is never registered. The UI renders the images with `<img src>`.
- **No retry anywhere.** A wrong password consumes a bank attempt and can lock the account. The adapter has no retry filter (asserted against a real HTTP server), the service calls the sidecar once per request, and each step takes the process id out before calling the sidecar, so a failure cannot be replayed from the backend. `/keypad` is accepted once per process.
- Rate limits per IP: `/auth/initiate` **3 per 15 minutes** (`caisseEpargneAuthBuckets`, stricter than Bourso's 5); `/auth/keypad` 5 per 15 minutes in its own bucket, so it never eats a login attempt. A refused call answers 429 with `Retry-After`. `/auth/complete` takes no secret and draws from no bucket.
- The service keeps the pending login (`processId`, member, identifier, deadlines) in memory only: the keypad deadline is the sidecar's `expiresInSeconds`, the approval window 180 s after the keypad step. An unknown, used, expired or other member's process id is refused with `AUTH_ATTEMPT_EXPIRED` (or `KEYPAD_EXPIRED` when the user took too long to click) without contacting the sidecar. A restart drops the attempt and the user starts again. The identifier therefore stays in plaintext in process memory while its attempt is pending: a completed or refused step removes it, an expired one is swept at the next `initiateAuth`, and disconnect drops the member's. There is no scheduled eviction (unlike CIC/CMES), so an abandoned attempt can linger until the next login or a restart; accepted, since the identifier alone cannot log in.
- On success `completeAuth` stores the encrypted session and the encrypted identifier through `storeSession` and does **not** queue a sync. A failed login never deactivates or deletes an existing session; only a sync that ends `SESSION_EXPIRED` or `INVALID_SESSION_STATE` does.
- Timeouts: `/initiate` 90 s, `/keypad` 70 s, `/complete` 170 s (above the sidecar's 150 s wait for the phone).
- No proxy timeout sits in front of them (Tomcat has none): the sidecar's own deadlines (80 s, 60 s and 160 s, `services/base/bpce/login.py`) end each call before the backend's wait above.

### Remembered identifier

The session lives a few minutes, so the user reconnects often. Like Bourso, the identifier is kept server side so it is not typed every time:

- A successful login stores its identifier (encrypted, `encrypted_credentials`) with the new session. A login replayed through `storeSession` without an identifier keeps the one already stored.
- `GET /status` answers `remembered: true` only when the stored identifier decrypts to a non-blank value; an unreadable one reports `false`. The read never writes (it is a GET): the panel then asks for the identifier, and the next successful login replaces the unreadable value. The value itself is never sent back to the UI.
- The panel then shows "Identifier remembered" instead of the field and sends `customerId: ""`; the service reads the stored identifier. "Use another identifier" brings the field back and "Use the remembered identifier" hides it again; a successful login with another identifier does not replace the stored one, it adds a connection (see [Several connections](#several-connections)); only a login with the same identifier replaces it.
- An empty `customerId` with nothing stored (or an unreadable one, which is then cleared) is refused with `INVALID_CREDENTIALS` without calling the sidecar. It shares the code of a bank refusal on purpose: the panel sends an empty identifier only after `/status` said `remembered: true`, so this case is a race (a disconnect or a forget in between), and the panel does the same in both cases: it re-reads the status and shows the field. A separate code would change no behaviour.
- If the bank rejects the remembered identifier at `/initiate` (`INVALID_CREDENTIALS`), it is forgotten so it is never sent again, and the panel re-reads the status to show the field. Only the ciphertext that was read is cleared: an identifier stored meanwhile by another successful login survives. A transient failure keeps it.
- Disconnect (`DELETE /session`) deletes the row, so the identifier goes with it. It also cancels a login in flight (a per-member generation, as in CMES): an approval on the phone after the disconnect is refused with `AUTH_ATTEMPT_EXPIRED` and stores neither the session nor the identifier.

### Recovering a lost completion response

The backend must carry on for this to work: axum drops a handler whose client went away, so
`http::finish_login_completions` runs every `POST …/auth/complete` as its own task. Only the
answer is lost; the session is still stored and `/status` finds it.

The panel queues the first sync once after login. Both a successful `/auth/complete`
response and an active session discovered through `/status` use the same first-sync path.
A bank session can expire after a few minutes, so the panel starts this sync as soon as
login is confirmed. The parent view is notified only after that first sync succeeds.

If the completion response is lost (no HTTP response, 502 or 504), the panel keeps the
Sécur'Pass approval card. It polls `/status` every 3 seconds for up to 180 seconds after
the loss, covering the backend's 170-second completion window with a margin.
Each tick sends an independent status read with a 10-second timeout. Slow reads
can finish without the next tick cancelling them, and a stalled read cannot
block subsequent checks. Overlapping live responses still queue only one sync.
If no active session appears, the panel shows the approval timeout and returns to the
login form. Other completion errors are shown immediately.

Recovery never replays `/auth/initiate`, `/auth/keypad` or `/auth/complete`.
Polling stops after 180 seconds. A read sent before that deadline can still confirm
the session within its 10-second limit and clear the timeout message.
Responses from expired reads, an earlier login attempt, or an unmounted panel
cannot queue a sync.
The approval countdown starts at the sidecar's 150-second human wait. If the
completion response is lost, it restarts at 180 seconds to show the recovery window.

### Sidecar to backend error mapping

| Sidecar | Backend code |
|---|---|
| 401 `INVALID_CREDENTIALS` | `INVALID_CREDENTIALS` |
| 409 `KEYPAD_CHANGED` | `KEYPAD_CHANGED` |
| 408 on `/keypad` | `KEYPAD_EXPIRED` |
| 408 on `/initiate` or `/complete` | `APP_VALIDATION_TIMEOUT` |
| 422 on `/keypad` | `INVALID_POSITIONS` |
| 410 `AUTH_ATTEMPT_EXPIRED` | `AUTH_ATTEMPT_EXPIRED` |
| 429 `TOO_MANY_PENDING` | `UPSTREAM_UNAVAILABLE`, "too many pending" message |
| 502 / 5xx / timeout | `UPSTREAM_UNAVAILABLE` (or `UPSTREAM_FORMAT_CHANGED` when the sidecar says so) |

The login codes are in `SidecarBank.CAISSE_EPARGNE` and in the `last_sync_error` CHECK (`V109`, extended by `V110` for `KEYPAD_EXPIRED` and `INVALID_POSITIONS`).

## Several connections

A member can hold several Caisse d'Epargne connections, one `sidecar_session` row each (`V185`, SQLite `V32`, turns the unique constraint into a partial index that skips CE and BP; other sidecar banks stay single).

- A login with an identifier that a connection already holds replaces it; any other login adds one. The match uses a keyed fingerprint of the identifier (`identifier_fingerprint`, HMAC-SHA256 scoped to member and bank), so it still works after the bank rejected the remembered identifier and it was forgotten. The fingerprint cannot log anyone in. A row whose identifier was already unreadable has no fingerprint: remove it with `DELETE /session?sessionId=<id>`. A blank identifier reuses the member's only connection; with several it is refused (`INVALID_CREDENTIALS`, no sidecar call).
- Panel: when the answer to the completion call is lost, the panel polls `GET /sessions` and takes the login as stored only once it lists a connection id that was not listed when the attempt started (an already active connection makes the aggregate `/status` active before the new login is stored). The add dialog closes (`onConnected`) once the aggregate is `SUCCESS` or the new connection's own sync succeeded, and the account views refresh on each connection's own completion, so a connection that stays `FAILED` blocks neither. That holds in the Sync all dialog too, which reads the list next to the aggregate status. The panel starts no login before it has read that list (a pending or failed read disables Connect, and the error card retries it), and removing the connection the login waits for cancels the `onConnected` notification, while removing another connection leaves it.
- `POST /sync` queues every active connection. `DELETE /session?sessionId=<id>` removes one connection of this bank (an id of another bank or member removes nothing: `removed` is false and the message says no stored session was found, `bankSessionRevoked` stays false), without it all. A blank, malformed or repeated `sessionId` is a 400, never a delete-all. Pending logins are cancelled only once a row was deleted (always for the delete-all form).
- `GET /sessions` lists the connections with their `id` and `identifierHint` (last 3 characters, none for an identifier under 6). `GET /status` is the aggregate: with several connections it carries no `id` or `identifierHint` and `remembered` is false. Its sync state is `RUNNING`, then `QUEUED`, then `FAILED`, then `SUCCESS`. An unreadable connection fails alone (`INVALID_SESSION_STATE`) while the others sync. When the sync executor accepts some connections and refuses others, `POST /sync` still answers 202 with `scheduledCount` and `refusedCount`; it fails only when nothing was queued and nothing was already running.
- The scheduled resync and the MCP sync tool queue every active connection that is not already in flight, each as its own job, like `POST /sync`. A connection that cannot be read fails alone, and the reported outcome is the best of the connections: queued, then a failure, then "needs a new login" (only when no connection is active), then "not connected".
- Known limits: external ids stay `ce_<pfmId>` (a joint account converges; a cross-caisse id collision was not observed, to verify live). Disconnecting one connection cancels the member's logins in flight at that bank.

## Not in this slice

- A live end-to-end login: everything above is tested offline only (the sidecar README lists the selectors not yet observed live).
- Preview LINK / CREATE / SKIP at first sync.
- Matching with Enable Banking accounts by IBAN (the IBAN is deliberately not stored, so the EB sync cannot adopt these accounts by accident).
- Card account link to its parent current account (`Account.parentAccountId` is documented for Revolut pockets only, and the dashboard skips any account with a parent, which would drop the card liability).
- Livret A, LDDS, PEL and LEP ceiling, remaining deposit capacity, filling ratio and the current account overdraft: carried by the port, not persisted. Each account keeps its own ceiling from the bank; nothing is shared between them.
- PER contributions and historical unit counts, and other insurance contracts. Current PER quantities are never used to reconstruct past ownership; portfolio history uses actual balance observations, not a backfilled series multiplied by today's quantities. Investment P&L is unavailable when acquisition cost is unknown: `/history/pnl` leaves such a contract out of `invested` and `pnl` and lists it in `excludedAccountIds`, so the other accounts of the selection keep their P&L (#1198). With no other holding in the selection, `invested` and `pnl` stay absent. Scheduled snapshots can update today's PER observation using current prices.
- Best-effort bank logout on delete.

## Verification boundaries

Loan regressions cover acceptance at 600 months and rejection at 601 months in both parsers. The home-loan boundary cases use a subscription date early enough that the date-order check cannot reject 601 months first. Separate home-loan cases cover calendar underflow at 600 months. Fetch tests verify that both an oversized duration and calendar underflow leave only the affected loan unavailable, with every other account imported.

Covered offline: sidecar login and read path against canned pages and responses, adapter against canned responses, session state machine, service mapping and atomicity (rollback with a real `TransactionTemplate`), controller rate limits, login service/adapter, the sync tab and login panel (vitest, including recovery and timeout after a network error, 502 or 504, recovery with slow or stalled status responses, and rejection of stale responses), the Caisse d'Epargne migrations on real PostgreSQL (Testcontainers) and the entity/schema validation. `SyncServiceCurrencyMatchTest` imports synthetic EUR and GBP accounts sharing an IBAN, then persists a Caisse d'Epargne loan and its debt through real H2 repositories. It checks that the sync succeeds and links the debt to the EUR account. Not covered: any call to the real sidecar or bank, the real `/accounts` payload beyond the contract in the slice spec, and card `accountIds=<cardPfmId>` (marked UNVERIFIED in the sidecar).
