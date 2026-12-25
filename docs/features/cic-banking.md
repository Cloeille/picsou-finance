# Feature: CIC and Crédit Mutuel online-banking sync (livrets)

> Last updated: 2026-12-25

## Context

Enable Banking can return a CIC current account while missing savings accounts such as a
Livret A, LDDS or PEL. Picsou reads current and savings balances directly from the CIC or
Crédit Mutuel customer site. This connector imports balances only.

## Deployment and upgrades

`CIC_AUTH_URL` defaults to `native://cic-auth` in production and development. Docker,
Helm and Desktop use the same Rust connector, even with `APP_NATIVE_SIDECARS=false`.
No separate service, Compose profile or sidecar key is needed for either bank.
Following the [native rollout in 1.3.16](../decisions/2026-12-23-native-banks-by-default.md),
startup warns if `APP_NATIVE_SIDECARS=false` can no longer select Python for CIC
and Crédit Mutuel. An explicit `CIC_AUTH_URL` still takes precedence.

The shared sidecar client resolves the transport at construction. Native URLs accept
mixed-case schemes. An unknown native target or the name of another bank fails locally
without a network retry.
Native responses retain their JSON values through decoding. The 16 MiB response limit
still counts the encoded bytes, including escaped characters.

Remove the `cic` profile and any URL pointing at the removed service. An explicit
`CIC_AUTH_URL` still takes precedence if you run a compatible sidecar yourself. With a
stored session, the [admin check](admin-instance-status.md) calls the external service's
`/health` endpoint. A 2xx response suffices. The session format is unchanged. The native
connector reads the existing encrypted cookie jar and uses the stored bank for
unattended re-login. A bank may still require a new confirmation.

Employee savings (`cmes-auth`) has a separate session and still uses
`services/base/euro_information` when deployed as a Python container.

## How it works

- **Native connector** (`backend-rs/src/native_sidecars/cic/mod.rs`) shares the
  Euro-Information login and session client (`euro_info.rs`) with native CMES.
  CIC and Crédit Mutuel share an account parser and have separate `Site` configurations.
  The connector submits `bloc_ident` on `/fr/authentification.html`. The second factor
  on `/fr/banque/validation.aspx` is either a mobile confirmation (polled on
  `/fr/banque/async/otp/SOSD_OTP_GetTransactionState.htm`, woob's documented path, when the page
  script names none) or an SMS code posted with the form's `_FID_CheckOrDeliverBackup` button. On
  re-login the connector reuses the cookie jar for the same site while it still has stored
  credentials. The connector postpones the "Gestion des pouvoirs" notice with its
  `_FID_DoStopPaciAndRemind` button, as woob does.
- **Accounts**: `/fr/banque/comptes-et-contrats.html`, one `table.ei_comptescontrats` per category,
  captioned "Liste des comptes liés à la catégorie : …". "Comptes courants" rows are `CHECKING`;
  "Livrets et comptes d'épargne" rows are typed from their label (Livret A, LDDS, LEP, Livret Jeune,
  PEL, CEL, else `SAVINGS`). Product labels ignore accents and typographic apostrophes. Category
  names accept straight and typographic apostrophes, including `&rsquor;`. Grouped balances
  accept named spaces such as `&numsp;`, `&NonBreakingSpace;` and `&hairsp;`.
  Thousands must use consistent groups of three separated by spaces or dots. A comma
  introduces one or two decimal places. An ambiguous balance such as `12.34 EUR`
  rejects the entire listing before any account or history is changed.
  The connector recognizes the exact normalized captions "Crédits" and "Épargne financière"
  and skips those tables even when their rows carry balances. Loans and investments stay
  outside the import. Neither caption counts as a current or savings table, so its presence
  alone cannot close an existing account. A missing table boundary, a second caption or
  account data outside rows still invalidates the page.
  Other unknown tables are skipped only when their rows contain no account-number markers
  or balance data. A product title alone, such as "Vos contrats et nos offres", can be a
  contract or offer link without a balance, including when accompanied by an empty `ei_sdsf_solde` cell.
  An actual `doux` account-number
  marker or any visible non-whitespace text in an `ei_sdsf_solde` element fails closed, including
  bare numeric balances without a currency. Product-title text requires decimal punctuation,
  a currency symbol, or a whole number with grouped thousands (at least four digits) to count as
  money. A name such as "Contrat 2024 USD" is not a balance, while nested text such as
  "1 234 EUR" or "1 234,56 EUR" is. Amount markers
  still count even inside titles. Balance elements can be cells, spans, divs, or other
  containers. Unbalanced title markup cannot suppress balances in following cells;
  an unterminated title is also scanned for whole-number balances, even if an enclosing end tag
  or a new `td` or `th` implicitly closes it. Empty balance cells remain
  account markers in supported
  tables and unrecognized table or row blocks, preserving strict completeness checks.
  An unnamed or unrecognized table with a balance fails the whole page. Diagnostics report
  a fixed reason for an unknown category and only a count for skipped categories. Captions
  and product titles can contain holder names, account numbers or balances. Balance
  detection collects element class tokens, balance-element text, and text with and without
  titles in one HTML parse per fragment. Unknown rows also fail on visible French decimal
  amounts (a comma and two decimal digits) or a numeric amount followed by the whole currency
  word `euro` or `euros` (case-insensitive) outside the title,
  even without a currency symbol or balance class. Other plain-text money requires an uppercase ISO currency code
  (except `EUR`, which remains case-insensitive) or a `€`, `$`, or `£` symbol on either side of the amount,
  including whole-number amounts. Numeric runs are tokenized once so long text without a
  currency does not trigger quadratic regex retries.
  Balance-free offer text such as "Découvrez nos offres en Europe" or "Montants en euros"
  remains skippable; `1 EURO` and `1 234,56 euros` still fail closed.
  Explicit percentages such as "À partir de 2,99 % TAEG" or "Taux annuel : 3,50 %"
  are excluded only from the bare-decimal fallback, with or without whitespace before `%`.
  Account markers, populated balance elements, currency amounts, and other bare monetary
  decimals in the same row still fail closed, including a balance before a percentage.
  The percentage exclusion applies to each decimal token, even when text from separate cells
  joins into one numeric run.
  Outside supported contract tables, the ambiguous currency prefixes `TOP`, `ALL`, and `SOS`
  require decimal punctuation or at least four digits in the amount. Uppercase prose such as
  `TOP 3`, `ALL 4 YOU`, or `SOS 112` therefore preserves the accounts in layout tables,
  unknown-category captions, and offer subtitles. Other recognized currency prefixes count
  even for small whole-number balances such as `EUR 0`, `EUR 12`, `eur 999`, and `USD 500`.
  Number-first amounts and currency symbols still fail closed, as do decimal amounts such as
  `EUR 12,34` and larger whole-number balances such as `ARS 2026` or `EUR 1 234`.
  Supported contract tables retain strict whole-number prefix detection. Class-marked account
  numbers, amounts, and nonempty balance elements fail closed regardless of these text rules.
  Arbitrary visible text outside a title remains allowed so help text does not block imports.
  Alphabetic currency prefixes must be whole words, so a date such as `31 mars 2026`
  in a layout table is not mistaken for an `ARS` balance. Lowercase words such as
  `ils`, `top`, `mur`, or `all` are not currency tokens. A number immediately
  followed by a unit, as in `SOS 24h/24`, is not a balance.
  Alphabetic currency tokens must belong to the local ISO 4217 code set, taken from
  [SIX List One](https://www.six-group.com/dam/download/financial-information/data-center/iso-currrency/lists/list-one.xml)
  published on 2026-09-17. Ordinary text such as `© 2026 CIC` does not count as money. Scanning
  continues after nonmonetary text, so a later visible balance still fails the page.
  An HTML parser identifies comments and script and style bodies before table discovery and
  marker detection, preserving the remaining source markup. A fake `<script>` or `<style>`
  opening inside a comment or quoted attribute cannot consume visible contract tables up to
  a later closing tag. Account parsing and category discovery use the same preprocessing. JavaScript
  replacement strings such as `"$1"`, `"$1$2"`, and `"$1 $2"`, CSS selectors, and markup inside these
  bodies cannot be mistaken for accounts or balances. Account titles, account numbers, and balances
  are detected in leftover `<table>` or `<tr>` blocks through parsed element class tokens. Marker
  names in text, unrelated attributes, partial class names, or comments do not count as element classes.
  Plain-text balances are read from parsed HTML text nodes, excluding comments, attribute values,
  and script and style bodies. A `>` inside a quoted attribute cannot expose a hidden amount as text.
  Visible balances and actual account markers in those leftover table or row blocks still fail
  the page. Summary amounts, promotions, and grey-text (`doux`) elements outside tables or rows
  are ignored, as are unrelated tables without account data.
  Before certifying `snapshotComplete`, the page must end with an explicit `</html>` tag and
  every recognized contract table must have a closing tag, even an empty one. Account data
  outside a complete row within a contract table also fails with `UPSTREAM_FORMAT_CHANGED`.
  Cuts between tables, inside table openings, or within account rows cannot certify a partial
  snapshot. Supported categories require exactly one title, number, and readable euro balance
  per account row, including when only a title remains. A missing row end cannot merge two accounts
  into one. Header and action rows without account or balance markers
  are skipped. A complete checking-only page remains valid.
  `/accounts/listing` returns the accounts and `categoriesRead` (`CHECKING` / `SAVINGS`),
  distinguishing a present empty table from a missing category. This evidence is returned only
  after parsing succeeds. Both account endpoints collect categories during account validation,
  preprocessing the full page once instead of parsing it again for category discovery.
  `/accounts` keeps its existing bare-list response for older backends.
  The wire id stays `cic_<account number digits>` for both transports.
  The pure parser in `cic/parser.rs` returns the accounts, skipped categories and validated
  categories together. Its typed errors map to `UPSTREAM_FORMAT_CHANGED` at the adapter.
  Both sites share two parsing slots on the blocking pool. A parse holds its slot until
  the CPU work ends, even if the request times out first.
- **Backend** (`backend-rs/src/connectors/cic/mod.rs`) serves `/api/cic/*`, stores
  encrypted credentials and imports balance snapshots under the daily source `cic`.
  Migration V121 created `cic_session` and V142 folded it into `sidecar_session`.
  `/auth/initiate` and `/auth/reconnect` share 5 password checks per IP per 15 min; `/auth/complete`
  has its own 10, so retyped SMS codes do not use them up. An account a complete fetch no longer
  lists is closed at zero (balance 0, zero snapshot), not soft-deleted, so it can come back; only
  when the table of its category (current or savings) was read. `/accounts/listing` answers
  `{accounts, categoriesRead}`, `categoriesRead` naming the in-scope tables the page carried, an
  empty one included: closing the last livret leaves an empty savings table and closes the account,
  while a table missing from the page leaves its accounts as they were. Page validation completes
  before `/accounts/listing` reports any accounts or categories. An incomplete or malformed page
  returns `UPSTREAM_FORMAT_CHANGED` without a partial listing. `/accounts` still serves
  the bare list for backends that predate it, and the adapter falls back to that list when an older
  sidecar answers 404 on `/accounts/listing`; without the tables, a category counts as read when
  another account of it came back.
  Savings labels are typed with accents and typographic apostrophes folded.
- **Frontend**: `CicPanel` (`SidecarSessionPanel` + app push / SMS), tab `cic` on `/sync`. While
  the user approves the push in the CIC app, iOS drops Safari's pending `/auth/complete` request; the
  backend finishes regardless: `http::finish_login_completions` runs the completion as its own task,
  since axum drops a handler whose client left. A
  completion lost without an answer (network error, 502/504) keeps the waiting card and polls the
  session status for up to 150 s instead of reporting a failure.

## Crédit Mutuel

Crédit Mutuel's customer site (`www.creditmutuel.fr`) is the same platform as CIC's on another
host: same login form, same second factor, same accounts page. The connector serves both, and the
login says which site it is for.

- **Login**: `POST /api/cic/auth/initiate` takes an optional `bank`, `CIC` (the default) or
  `CREDIT_MUTUEL`, by its exact name; another value is refused (422) before the login budget and
  the sidecar. `CicPanel` adds the choice to the login form (`sync.cic.bank`).
- **Stored with the credentials**: the encrypted credentials are `{login, password}` for CIC, as
  before, and `{login, password, bank: "CREDIT_MUTUEL"}` for Crédit Mutuel. No schema change. A
  reconnection and the unattended re-login of a sync read the site there, so stored credentials
  only ever go back to the site they were typed for; credentials naming another site are
  unreadable: nothing is sent, and a sync of that session fails with `SESSION_EXPIRED`.
  A new login can reuse an expired session for the same site. When a sync or reconnect clears
  rejected credentials, it also loses the site information. The next login starts without
  those cookies, even when the member selects CIC.
- **Site selection** applies to `/initiate`, `/complete` and `/accounts/listing`.
  Requests for Crédit Mutuel include `bank: "CREDIT_MUTUEL"`. CIC requests omit `bank`.
  Each site has a separate client and pending second factors. A confirmation started at one site
  cannot be completed at the other. Tests override the hosts with `CIC_BASE_URL` and
  `CREDIT_MUTUEL_BASE_URL`. Invalid bank origins stop backend startup even with an explicit
  `CIC_AUTH_URL`. Leave these overrides unset outside tests or provide HTTPS origins.
  Loopback HTTP is allowed for local tests. Errors name only the variable.
- **Accounts**: a `LIVRET BLEU`, the name Crédit Mutuel gives its Livret A, is typed `LIVRET_A`.
  `account.provider` is `Crédit Mutuel`, which also names the connection (`connectionLabel`).
  Stored external ids use `cic_cic_<number>` and `cic_credit_mutuel_<number>`. Each site has
  its own balances, closure rules and deletion history for the same member and number.
  The form shows the bank read-only when the server sends `providerLocked`. A loan's
  separate lender field remains editable. A manual account that was never synced, or
  an account converted to an SCPI or a peer loan, keeps its balance. If the member
  switches a previously synced account back to a bank type, the next matching listing
  resumes the same account unless it is paused. An old manual flag alone never causes
  a missing account to be closed at zero.
  If the member entered a balance earlier that day, resuming sync updates both the EUR
  and native amounts on the same statement. The same applies to a closure at zero.
  A matching import clears a ticker left on a reclassified account so that its quote
  cannot multiply the bank balance. Earlier snapshots and transactions stay in place.
- **Existing history**. The first successful listing upgrades a matching legacy `cic_<number>`
  in place using its stored provider. The internal account id, transactions, ownership,
  preferences and historical snapshots stay attached. Other members, the other bank and
  deleted rows keep their keys. A deletion under either key prevents reimport at that site.
  Restore checks both key formats under the same lock as sync. A live duplicate at that
  bank returns `ACCOUNT_RESTORE_DUPLICATE`. A number already in use at the other bank
  does not prevent restoration.
  Converting a legacy account to an SCPI or a peer loan can replace its bank label.
  If the original bank is unknown, Picsou skips that number at both sites and
  continues with the remaining accounts. It leaves the manual history untouched.
  A matching bank-managed legacy account with an unknown bank or two live histories for the same bank
  and number stop the whole import with `INVALID_DATA`. Check the original bank and restore
  a custom provider label to `CIC` or `Crédit Mutuel` before retrying. Do not delete a row
  to resolve a conflict. See the [account identity decision](../decisions/2026-12-19-cic-account-identity.md).
- **Before upgrading**, back up the database and retain the matching image and encryption
  keys. As soon as the account selection migration commits, the previous release rejects
  the new history, even before any account is imported. It also cannot match upgraded
  account keys. Follow the [recovery procedure](release-deployment.md#backup-rollback-and-api-verification)
  if the upgrade fails.
  **Never start a version that predates Crédit Mutuel support on a backup containing
  a Crédit Mutuel session.** It ignores the stored `bank` and could send Crédit Mutuel
  credentials to `www.cic.fr` on its next unattended login. Check the restored copy itself.
  Disconnecting after taking the backup leaves that session in the backup.
- **One connection per member**: a member is connected to CIC or to Crédit Mutuel, not both, as a
  Banque Populaire member is connected to one regional bank.
- **Not covered**: the federations whose customer space lives under a sub-path of
  `www.creditmutuel.fr` instead of `/fr/banque/`, and Crédit Mutuel Arkéa (Bretagne, Sud-Ouest),
  which runs another platform.

## Choosing accounts

Open **Sync → CIC / Crédit Mutuel** to review a connection. A bank may show accounts
for which the member has only a mandate. Picsou cannot infer ownership from a name.
The bank supplies the whole page. The choice controls what Picsou imports.

- New web logins request `selectAccounts: true`, including those with a second factor.
  The first successful listing offers new accounts unchecked. Check the ones to add
  and save. Their first snapshots use the listing date. No bank request is made on save.
- Existing connections keep syncing as before until the first save or a new web login.
  If the first listing failed and no accounts have been imported yet, enable account
  selection on the bank tab before retrying. The next sync will offer accounts for review.
  Accounts already tracked are checked, including manually hidden ones. Saving the
  unchanged list also turns on approval for future additions. Reconnecting with stored
  credentials preserves the setting. Older API clients cannot turn it off.
- Unchecking an existing account pauses it and hides it using the ordinary
  [visibility setting](./account-visibility.md). Its id, transactions and snapshots stay
  in place. Listing updates, zero-on-closure and nightly balance copies skip it.
  Checking it again restores the visibility recorded at pause time, even if the
  member changed it while paused. Updates resume at the next sync. Changing visibility
  alone does not resume a paused import. Before and after hiding an account, Picsou
  checks recurring payments so copies in other visible accounts still count.
- Unapproved balances stay in process memory for at most ten minutes of availability.
  Expiry removes proposals and keeps unsaved edits to accounts still on the same list.
  Sync again after expiry or a server restart to see proposals. An expired bank session
  with stored credentials still allows changes to existing accounts. A failed refresh
  invalidates the previous proposals. Changing sites, clearing a session or submitting
  an obsolete list cannot approve a different balance.

PostgreSQL V185 and SQLite V32 add two empty tables. The policy belongs to one member
and bank. Pauses refer to existing account ids. No account is rewritten during migration.
See the [selection decision](../decisions/2026-12-19-cic-account-selection.md)
and [API contract](../../backend-rs/docs/API.md#16g-cic-and-crédit-mutuel-account-selection).

**Testing an older draft.** If the database already recorded `cic_account_selection` at
PostgreSQL V173, V174, V179, V182 or V184, or SQLite V20, V21, V26, V29 or V31, these versions now refer to
different migrations on the main branch. A direct upgrade fails checksum validation.
Keep the original database, encryption keys and matching build together. Before changing
builds, back up the database offline. Validate any recovery on a separate copy, including
account ids, transactions, balance history, approval revisions and paused accounts.
Keep migration checks enabled. These steps concern draft installations only.

## Connection lifecycle

Deleting the member's last `cic_` account removes the stored session and encrypted credentials.
Another live CIC account keeps the shared connection. CMES accounts belong to a separate connection.
Disconnect also revokes pending logins. A completion requires the same member's unexpired pending
attempt, and checks revocation and expiry again after the bank answers. Session writes and
disconnects share a lock, so an approval arriving after disconnect cannot recreate the connection.
A stored-credentials reconnect captures the cancellation generation before reading or decrypting
the credentials and keeps it through initiation and completion. Disconnect therefore also revokes
a reconnect paused before its request to the bank. A new login started after disconnect can create
a new connection.

A rejected stored password is forgotten and makes the session inactive with `INVALID_CREDENTIALS`,
including rejection during an explicit reconnect. That reconnect clears credentials in a locked
transaction only if they still match the rejected value and the connection has not been removed
since it started. A newer login's credentials survive an older rejection. The member must enter
new credentials after rejection. `SESSION_EXPIRED` also makes the session inactive but keeps the
credentials for reconnect, and so does an `ACTION_REQUIRED` answered to the stored password (see
below). Other sync failures leave the session active for retry.

**Refused logins** (shared with Crédit Mutuel Épargne Salariale, in `euro_info.rs` and the
Python `euro_information` client alike). Every error banner of the refused page (`blocmsg err` or
`blocmsg alerte`) is read, a notice above the refusal included, except a banner the login page
already showed: a standing notice is not why this login was refused, and a "bloqué" in it must
not make the backend forget a password. A banner that names a wrong password or a locked access
itself (`accès est bloqué`…) counts even when the login page showed it: a remembered device can
make the login page carry the lock. A wrong login or password, or a locked access (`bloqué`,
`pas autorisé à accéder à ce service`), is `INVALID_CREDENTIALS`, worded "rejected the …
password, or locked the access": the stored password is forgotten, never replayed against an
access the site locks. Past the first banner, `bloqué` counts only in a banner that also names the
login (`accès`, `compte`, `identifiant`, `mot de passe`, `code`, `connexion`, `espace`): "Votre carte
est bloquée" below another refusal says nothing of the password (#1494). Any other banner
is `ACTION_REQUIRED`: the member logs in once on the bank's website to see why.

When the login form comes back without a banner of its own, the visible text the refused page
shows that the login page did not is read the same way, with a locked access matched only as the
access itself (`accès est bloqué`, `accès bloqué`…), since a help panel can say "carte bloquée".
Text naming a wrong password or a locked access counts even if the login page carried it hidden,
or shows a piece of it that a tag splits off (`<b>Mot de passe</b> est faux`). The bare
`accès bloqué` is the exception, its pieces count only when new: a login page whose menu reads
"Demande d'accès" then "Bloqué ?" would otherwise forget the password at each refusal.
Crédit Mutuel Épargne Salariale answers a wrong code this way, with "Votre code d'accès est
inconnu ou votre mot de passe est faux." in no banner at all: `INVALID_CREDENTIALS`. No such
text, or text the connector does not know, is `ACTION_REQUIRED`. These cases used to read as
`UPSTREAM_FORMAT_CHANGED` and sent "broken connector" reports (#1170) for what was the bank
refusing. Answered to a sync that logs in again with the stored password, `ACTION_REQUIRED` ends
the session but keeps the password (#1378): it may be a wrong password in words the connector does
not know, and every scheduled sync replaying it would lock the access. The member reconnects once
the bank's website lets them in. A login the member starts leaves the session as it was. A redirect back to the
login form without a banner of its own stays `INVALID_CREDENTIALS`, the way the site answers a
wrong password once the form is accepted. Only a page with no banner that is neither the login
form nor the customer space is `UPSTREAM_FORMAT_CHANGED`.

The banners reach the log, truncated to 200 characters, and the new text of a refused page
without one, truncated to 300. The login and password the member typed (spaced the way page text
is), e-mail addresses and digits (a customer number) are masked; another name is not. A message
holding a typed value shorter than four characters is withheld whole, since masking each place
it occurs would show it. Visible text leaves out script and style bodies and comments, an
unclosed one included, reads a `>` inside a quoted attribute value as part of the tag, and an
apostrophe outside one (`alt=l'aide`) as a plain character. The Rust client decodes fewer named
HTML entities than the Python one, so a typed value with an unusual accented letter echoed as an
entity is masked by the sidecars only.

Every `UPSTREAM_FORMAT_CHANGED` of the in-process connector logs its reason ("Euro-Information
site format changed: …"), as the Python sidecars already did: the messages name a step, a status
or a row label, never the customer's data. Before, the desktop log only said the sync failed.

Pending second factors hold plaintext credentials in memory for ten minutes. A task runs every
minute to remove expired entries even without another login. Completing an expired attempt also
removes its credentials immediately. Unexpired attempts remain available for SMS correction.

An incorrect SMS code keeps the attempt and code form available, so the member can correct it
without another login. An expired session stays in **Sync all** even when its first import created
no accounts. Its reconnect action uses stored credentials when available.

MCP `get_sync_status` reports CIC alongside full synchronization, including queued, running,
completed, and failed imports. `SESSION_EXPIRED` and `INVALID_CREDENTIALS` report `NEEDS_REAUTH`.
Transient upstream failures report `FAILED` without requiring another login.

Terminal phone-confirmation polling failures withdraw the confirmation request. HTTP 429 and 5xx
report `UPSTREAM_UNAVAILABLE`. Redirects and authentication errors report `AUTH_ATTEMPT_EXPIRED`.
Unexpected responses or states report `UPSTREAM_FORMAT_CHANGED`; an unknown state is named in
the log (`state=...`).

**Daily sync limit**: CIC asks its customers to confirm on the phone again every 24 hours, with
no remembered device. The daily 08:00 re-login therefore only gets through within a day of the
last confirmation; otherwise it withdraws the request at once (no notification left on the phone)
and the session turns inactive until the customer reconnects. Savings balances move rarely, so
reconnecting now and then is enough. Crédit Mutuel, observed on one account: a re-login 8 minutes
after a confirmation was asked for a new one, and the scheduled sync 16 hours after another
confirmation ended as expired too, so its daily sync may need a reconnection every time.

**Confirmation polling and closed connections**: the phone confirmation is polled every 2 s, and
CIC closes a keep-alive connection after about 2 s idle, so a poll regularly goes out on a
connection the bank is closing (hyper's `IncompleteMessage`; httpx, which the Python sidecar
used, checks a pooled connection before reusing it). The in-process connector sends a failed poll,
and the withdrawal, again once on a fresh connection (`euro_info::post_resending_once`), but not a
timed-out one. A login or SMS-code submission is never sent twice; after the long idle of typing a
code the closed connection is already out of the pool, so only the 2 s poll cadence races it.

If Enable Banking already provides the current account, leave it unchecked in the CIC
selection to avoid tracking the same balance twice.

## Regression coverage

- `backend-rs/tests/integration/native_sidecars_a.rs` exercises first login and account
  imports through the default configuration, site isolation, second factors, remembered
  devices, renewal of a Python-format session and scheduled reuse the next day.
  It also checks incomplete pages, hidden markup, unknown balances and privacy of parser errors.
- `backend-rs/tests/integration/connectors/cic.rs` uses an explicit HTTP override.
  It covers legacy listing fallback, category-aware closure, failed imports, login
  quotas, member isolation and session revocation.
- `backend-rs/tests/integration/connectors/cic/selection.rs` checks approval, expiry, member
  and site isolation, pause and resume, nightly snapshots and a pre-existing history.
  `frontend/src/components/sync/CicPanel.test.tsx` checks the saved choices, privacy mode
  and stale submissions.
- `backend-rs/tests/integration/admin.rs` checks that an external `CIC_AUTH_URL` is
  probed only with a stored session. It covers an outage and a working service with a
  different image. Employee savings (`cmes-auth`) keeps its own image check.
