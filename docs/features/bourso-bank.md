# Feature: BoursoBank sync

> Last updated: 2026-12-18
> Status: ✅ **Validated end-to-end against a live BoursoBank account**
> (2026-08-11) — login, dashboard, PEA with 9 positions, reconciled exactly.
> See "Verification boundaries" for what that run did and did not exercise.

## Context

Enable Banking covers BoursoBank's payment accounts but cannot reach the **PEA
or the compte-titres**: PSD2 does not cover securities accounts, so the envelope
that often holds the largest balance was invisible to Picsou. This connector
signs in to BoursoBank's customer website and imports, per account: the current
accounts, the livrets, and the PEA/CTO with their cash, their total and every
open position.

It is unofficial, read-only, and fails closed.

### A note on the previous attempt

A BoursoBank connector shipped dormant in 1.0.0 and was rewritten wholesale in
August 2026. It had been written against markup that does not exist: the virtual
keyboard was parsed as if the digit were the button's text (it is a base64 SVG),
the account list was parsed from `data-account-*` attributes (there are none),
the trading path was `_user__{hash}__` (it is `_user_/_{hash}_/`), and every
failure was swallowed with `return []`. None of it could ever have worked. If
you are looking at git history and wondering why the diff is a rewrite, that is
why.

## Scope

| Imported | Not imported |
|---|---|
| Current accounts → `CHECKING`, with 90 days of transactions | Loans (`data-summary-loan`), insurance, `Bourso Protect` (`data-summary-insurance` / `data-summary-assurance`), accounts held for a minor (`data-summary-child`, "Comptes de mes enfants") |
| Livrets → `LIVRET_A`, `LDDS`, `LEP`, `LIVRET_JEUNE`, `PEL`, `CEL`, else `SAVINGS`, with 90 days of transactions | Accounts BoursoBank aggregates from **other banks** |
| PEA, PEA-PME → `PEA` | Securities-account transactions |
| Compte-titres → `COMPTE_TITRES`, with positions | Orders, statements |
| Assurance-vie → `ASSURANCE_VIE`, unit-linked supports as positions, euro fund as cash | |
| PER → `PER`, supports as positions (merged across compartments), pending payments as cash; an unreadable PER is skipped, not fatal | |

**PEA-PME folds into `PEA`**: Picsou has no separate envelope for it, and the
two share a tax regime and a reporting shape.

**Each regulated passbook keeps its own type.** `account_type()` matches the
label BoursoBank prints against `_SAVINGS_PATTERNS` (deaccented and uppercased
first), in order, and falls back to `SAVINGS` for anything unmatched — a house
passbook such as Livret Bourso+ is not a regulated product. The word boundaries
are load-bearing: they are what keep "Livret Leplus" from reading as an LEP and
"Livret Avenir" from reading as a Livret A.

**Third-party accounts are deliberately excluded.** BoursoBank's dashboard also
lists accounts it aggregates from other banks, tagged with their real bank in
`c-info-box__account-sub-label`. Importing them would duplicate an Enable Banking
connection with worse freshness, so anything whose sub-label is not BoursoBank is
skipped — and *counted*, logged and listed in the Sync tab (see
[Skipped accounts](#skipped-accounts)), because a connector that quietly drops
accounts is indistinguishable from one that is broken.

**Current-account and livret transactions** are fetched from each dashboard
card's own `/mouvements` page, for the last 90 days, and its IBAN from the RIB
page at `/compte/<id>/rib`.
Every synced current-account and livret card (the banking and savings sections)
gets both; loan, insurance, children's and third-party cards are skipped earlier,
by `parse_dashboard`, and get neither request. Within what is synced the gate is
the dashboard section, not a list of types, so a new passbook kind cannot
silently lose its history. Until #167 only `CHECKING` and `LEP` were read, and a
Livret A, LDDS or Livret Bourso+ synced its balance with no operations. The
sidecar preserves the card's exact URL and follows continuation tokens, capped
at 20 pages. Booked rows carry their provider ID, date, signed amount and label;
securities accounts and assurance-vie contracts remain holdings-only. The HTML selectors
follow the public Woob Boursorama connector, which reads livrets through
the same history page as current accounts. The RIB page answers on the untyped
`/compte/<id>/rib` only: the card's typed form, `/compte/cav/<id>/rib` or
`/compte/epargne/csl/<id>/rib`, answers 404, though `/mouvements` accepts it. Until
#772 the sidecar, and its in-process port the desktop app runs
(`backend-rs/src/native_sidecars/bourso`), asked the typed form, so no account ever
got an IBAN. An IBAN the sidecar cannot read (failed request, or no IBAN on the page) leaves the field empty
and logs the fixed code `IBAN_UNAVAILABLE`, one line per account, with no URL or
page content. New operation fixtures are explicitly
synthetic, not a live BoursoBank capture. The CSV importer still accepts
BoursoBank's own export.

The movements page, not the CSV export, is the sync source on purpose: the
export moved behind a protected POST in July and its columns vary with the
operation category, whereas each movement row carries the same `data-id`, date
line, amount and label whatever the category.

A failed operation read does not discard balances or holdings: the response
carries `TRANSACTIONS_UNAVAILABLE`; hitting the page cap carries
`TRANSACTIONS_INCOMPLETE`. These fields are sidecar diagnostics only: the backend
currently ignores them and does not display a warning in the sync result. The
sidecar also logs a fixed warning code without bank URLs or account data.
Missing optional IBAN metadata must not be treated as
proof that a legacy aggregator account can be merged by its name.

Balances and holdings are read first; the `/rib` and `/mouvements` reads of every
account then only use what is left of a 60 s budget
(`ACCOUNTS_HISTORY_DEADLINE_SECONDS`) counted from the start of the accounts
read, however long the balances took. That leaves 30 s of margin under the
backend's 90 s `/accounts` timeout, which would drop every balance. An account the
budget does not reach, or cuts off mid-read, reports `TRANSACTIONS_UNAVAILABLE`,
keeps its balance, and triggers no further request.

**Overlap with Enable Banking.** The sidecar passes an optional verified IBAN.
The backend first matches the sidecar external ID, then the IBAN on an active
account in the explicit BoursoBank/Boursorama/Boursorama Banque provider family
owned by the same member. It never matches account names or unrelated providers,
and respects soft-deletion guards. A deleted sidecar external ID stops the
account there: the sidecar does not take over another row with the same IBAN, as
Enable Banking does not for a deleted uid. A sidecar account whose IBAN read
failed (`IBAN_UNAVAILABLE`) matches nothing by IBAN and gets its own row, and an
Enable Banking connection cannot adopt that row either. Without a matching IBAN or
external ID, existing separate account rows are not automatically merged: two
copies created before #772, one per connection, stay two rows once the IBAN
arrives. Deleting one copy settles it, whichever is deleted: the deleted copy is
not resurrected. If Enable Banking later rotates the account's uid, the new uid is
not a deleted one, so that connection can still match the surviving row by IBAN.

`SharedSidecarTransactionImportService` is reused by Bourso and Revolut. It
checks the existing transaction IDs and the bounded provider-prefixed V88 key.
Legacy overlap is a strict multiset comparison of date, signed amount and
case/whitespace-normalized description. Each old row can match only one incoming
row; fresh rows with distinct provider IDs remain distinct. Historical IDs and
manual categories are preserved. Different labels cannot safely be inferred as
the same transaction, so live legacy reconciliation still needs verification.
Comparisons use the persisted 255-codepoint description and PostgreSQL's
eight-decimal amount precision (`HALF_UP`), so database round-trips do not create
new operations. Enable Banking references may be reused: identical rows retain
their snapshot multiplicity and consume stored rows one-for-one on replay.
Without a distinct source identifier, identical page overlap cannot be
distinguished from two real identical purchases; the importer preserves the
provider's multiplicity rather than silently dropping an operation.
The label `VIR` alone does not classify an own-account transfer: salaries and
external payments remain available to ordinary Budget categorization rules.

`SidecarBudgetPostgresTest` exercises the real PostgreSQL repositories and
Flyway migrations with explicitly synthetic payloads. It verifies strict
multiset overlap, stable historical IDs/manual categories, duplicate-free
re-syncs, member/provider-scoped IBAN matching, soft-delete guards, and the
persisted transactions read by Budget and Cashflow in a frozen pay cycle.
This proves the storage path, not the live Bourso HTML or equivalence of
labels from two providers.

Before declaring the live acceptance complete, a maintainer with an active
Bourso current account and livret (an LEP and at least one other passbook)
must compare recent operations with the bank,
sync twice, check the current Budget cycle, and inspect any overlap with
legacy aggregator transactions. Different provider labels remain an explicit
reconciliation risk; do not infer equality from date and amount alone.

## How it works

```text
BoursoPanel (Sync tab + Add-account modal)
  → /api/bourso/*  → BoursoController → BoursoSyncService ──(executor)──▶ job
                                              │
                                        BoursoAdapter
                                              │ HTTP :8001
                                        bourso-auth  (FastAPI + httpx, no browser)
                                              │ HTTPS
                                        clients.boursobank.com + BRS_CONFIG.API_URL
```

**Default transport.** BoursoBank's one anti-bot token, `__brs_mit`, is handed out by
the server inside the page body and echoed back as a cookie — there is nothing
to execute. That keeps this sidecar a tenth the size of the Playwright ones.

### Authentication

1. `GET /connexion/` → read `__brs_mit` out of the body, set it plus
   `brsDomainMigration=migrated`, re-request the page.
2. Scrape `form[_token]`, then `GET /connexion/clavier-virtuel?_hinclude=1`.
3. **Decode the virtual keyboard** (see below) and encode the password.
4. `POST /connexion/saisie-mot-de-passe` — a *multipart* form with eight fields.
   Anything but a 302 is a failure; the two known French error strings map to
   `INVALID_CREDENTIALS`.
5. `GET /` — `href="/se-deconnecter"` means signed in, `/securisation` means a
   second factor.

#### Mobile approval in the default connector

The home page may look signed in while the account list redirects to
`/securisation`. During login both sidecars check the account list and start
the app push on that same-origin redirect. During a sync, the redirect reports
`SESSION_EXPIRED` before account parsing. If interactive validation is still
needed, the panel offers reconnection while preserving the previous import.

`GET /securisation/validation` must carry `brs-otp-webtoapp`. The sidecar reads
`resourceId` and `formState` out of the HTML-escaped
`data-strong-authentication-payload`, fires
`POST {API_URL}/fr-FR/_user_/_{hash}_/session/challenge/startwebtoapp/{id}` to
send the push, then polls `checkwebtoapp` for up to 120 s exactly as
BoursoBank's own page does, and finally re-submits `/securisation/validation`.

An SMS or e-mail prompt surfaces as `MFA_TYPE_UNSUPPORTED` — a typed, translated
error telling the user to switch to app validation — rather than as a
wrong-password accusation. Only the app path is proven upstream, and a
half-working OTP path that silently burns login attempts is worse than a clear
refusal.

#### Proximity verification on a local computer

When the mobile app asks the account holder to scan a proximity QR code, the
bank must show the matching challenge in the browser that started the sign-in.
The optional local companion opens a fresh, visible browser on the official
BoursoBank site. The account holder signs in there, scans the bank's code with
the mobile app, and waits for the account dashboard to appear.

1. Run the Picsou backend and the companion on the same personal computer.
   Set `BOURSO_LOCAL_BROWSER=true` and `BOURSO_LOCAL_BROWSER_URL=http://127.0.0.1:57154`
   for the backend. Give both processes the same private `BOURSO_LOCAL_BROWSER_KEY`,
   generated specifically for the companion.
   The standard connector continues to use its own `BOURSO_AUTH_URL`.
2. In a Python environment with the pins in `services/base/requirements.txt`
   and `services/base/requirements-chromium.txt`, set `PYTHONPATH` to the
   absolute path of `services/base`. From the repository root, start
   `python services/bourso-auth/local_browser.py --channel chrome` in a local
   terminal. Use `--channel msedge` for an installed Microsoft Edge browser.
3. Finish the sign-in on BoursoBank's site. Confirm in the companion terminal
   once you see your accounts. Enter the companion's one-time pairing code
   in the BoursoBank panel in Picsou. This code authorizes the signed-in Picsou
   member to import the accounts visible in that browser.
4. Keep the companion and its bank window open for subsequent syncs. To
   replace an expired or lost pairing code, press Enter in the companion again.
   This also revokes the previous pairing. After closing the window, restart
   the companion and pair again.

The browser handles the bank credentials and renders the proximity challenge.
The backend receives a local session reference and feeds the imported data
through its usual account matching and portfolio reconciliation. A remote
web server cannot complete a QR challenge on the user's computer with this
local mode. Regular mobile approvals still use the standard connector.

### The virtual keyboard

This is the part a wrong guess makes expensive: BoursoBank counts failed logins
and locks the account, so a pad decoded to the wrong digits does not fail
politely.

Ten buttons each carry a three-letter `data-matrix-key` that rotates per session
**and** an `<img src="data:image/svg+xml;base64,…">`. The digit is only
recoverable from the image — that is the whole point of the design. The ten SVGs
are fixed, so `virtual_pad.py` holds the SHA-256 of each one's base64 payload and
maps it back to its digit; the password is submitted as those key codes joined by
`|`.

It never guesses. A pad that does not yield all ten distinct digits raises rather
than falling back to DOM order, which is shuffled.

### Reading the accounts

`GET /dashboard/liste-comptes?rumroute=dashboard.new_accounts&_hinclude=1`
returns HTML grouped into `data-summary-bank` / `-savings` / `-trading` /
`-loan` / `-insurance` / `-assurance` / `-child` / `-others`. Balances come out of each card's `aria-label` (`Solde : 11 010,00 €`),
negatives use U+2212 rather than an ASCII hyphen. Insurance sections and the
children's section ("Comptes de mes enfants", accounts the holder manages for a
minor, which belong to the child rather than to the holder's net worth) are
recognized so their cards can be skipped explicitly, the same way loans are:
an unparsed card inside a known section still fails the sync, while a card in
an unknown section keeps failing it too.

The `data-summary-others` list can contain both current accounts and livrets
([#346](https://github.com/Cloeille/picsou-finance/issues/346)). The Python and
Rust parsers read the entire list, including accounts after a nested card list.
They classify BoursoBank cards by their link prefix (`/compte/cav/` for current
accounts and `/compte/epargne/` for livrets) so they get the same IBAN and
transaction reads as accounts in the usual sections. Aggregated third-party
cards are still counted and skipped. A BoursoBank card with an unknown product
path still raises `UPSTREAM_FORMAT_CHANGED`.

Every text field goes through `text_value()`, which strips tags, then decodes
HTML entities once, then collapses whitespace. BoursoBank escapes apostrophes
(`&#039;`) and ampersands in card labels; without the decode, `LIVRET D'EPARGNE`
was stored and displayed as `LIVRET D&#039;EPARGNE`. Existing rows need no
migration: `upsertAccount` rewrites `account.name` on every sync, so the next
sync cleans them.

#### A notice in place of the dashboard

BoursoBank can park the dashboard behind a notice under `/infos-profil/` (a
card renewal offer, for instance), served again on every login until the account
holder answers it on the website. The dashboard request then answers
`302 → /infos-profil/`, which redirects to `/infos-profil/{notice}/{id}/{step}`.
When the notice can be postponed, its "Voir plus tard" link points to
`/ignorer-bloquante/{notice}`, which leads back to the home page.

The sidecar follows that link once per `/accounts` call, same origin only, then
requests the dashboard again. It never follows any other link of the notice (the
offer itself). A notice without a link under `/ignorer-bloquante/` (the
fraud-prevention notice is a legal acknowledgment, see `FRAUD_ACK_REQUIRED`), or
one served again after postponing, fails with `UPSTREAM_FORMAT_CHANGED` and a
message naming the notice, instead of `Dashboard carried no account section`.
The page shape comes from a real card renewal notice; the tests use a synthetic
one.

#### Several identities on one access

An access that holds a personal and a business identity (a sole trader, for
instance) does not get the dashboard straight away
([#153](https://github.com/Cloeille/picsou-finance/issues/153)). The dashboard
request answers `302 → /connexion/lister-identites`, a page linking each identity
to `/connexion/changer-identite/{token}`. Following the personal link chains
through `/feature-redirect?featureId=customer.dashboard_home` back to the normal
dashboard.

The sidecar does exactly that, once per `/accounts` call:

1. read the selector and pick the personal identity (`choose_personal_identity`);
2. follow its switch link, redirects included;
3. request the dashboard again, then re-read `BRS_CONFIG` from the home page, in
   case `USER_HASH` differs per identity.

A selector served a second time after the switch fails with
`UPSTREAM_FORMAT_CHANGED` instead of switching again. The switched identity is not
written back to the stored session, so every sync switches anew.

**How the personal identity is recognised is an assumption.** The page has only
been described in the issue, never captured. Each identity is assumed to be an
`<a href="/connexion/changer-identite/…">` whose text is its label. A label
carrying a business marker (`EI`, `Pro`, `Professionnel`, `Entreprise`,
`Entrepreneur`, `SARL`, `SAS`, `SIRET`…) is business; the personal identity is
the only one without. Markers match whole words only, inflected forms included
(`Professionnelle`, `Sociétés`, `Libéraux`…), so a personal name such as
"Dominique Liberali" or "Camille Partisan" is not read as `Libéral` or `Artisan`. The reporter's page showed exactly that shape: one
unmarked personal identity beside one sole-trader identity.

Everything else is refused rather than guessed, with
`IDENTITY_SELECTION_UNSUPPORTED`: a selector holding only business identities,
two or more unmarked identities, or a lone unmarked one with no business identity
beside it. A business marker missing from the list therefore fails safe: the
business identity stays unmarked beside the personal one, and the choice is
refused. The opposite mistake is not safe. A marker matching a personal label
can leave the business identity as the only unmarked one and pick it, which is
why markers are whole words. A switch link written outside a plain
`<a href>`, a selector with no link at all, or a token that could leave the
switch path fails with `UPSTREAM_FORMAT_CHANGED`, so an identity cannot drop out
of the choice unnoticed.

The token is per-session and never logged, persisted or put in an error message.
That is also why the `httpx` logger is held at `WARNING`: at `INFO` it prints
every request URL, token included.

Business identities are not synced. Supporting them means letting the user pick an
identity, which is a follow-up.

Securities accounts then get:

```text
GET {API_URL}/_user_/_{hash}_/trading/accounts/summary/{accountId}
    ?_host=tradingboard.boursobank.com&position=ACCOUNTING&responseFormat=true
```

**The response is a list of view sections, not one object per account**, and the
figures are split across them:

```text
[ {id, label, headings[], account:{cash, valuation, total, gainLoss, …}, actions[]},
  {id, label, headings[], actions[], positions:[…], count},
  {id, funds:[…]} ]
```

Reading `positions` off the same section as `account` finds a funded account with
no lines — which is exactly how this first failed in the wild. Managed/profiled
PEA accounts also return an empty `positions` list and place their holdings in a
separate `funds` list using the same position fields (with `gainLoss` optional,
[#398](https://github.com/Cloeille/picsou-finance/issues/398)). Every `positions`
and `funds` list is therefore collected across sections, and the richest list
wins (a section can carry an empty one, which would look just like a cash-only
account). Some accounts split their lines across several populated sections (or
across `positions` and `funds`); when the richest list does not reconcile with
`valuation`, the union of all lists is tried. Before reconciling, repeated
holdings are identified by ISIN (or the case-insensitive broker symbol when no
ISIN is usable). Equal normalized rows count once; conflicting rows for the same
identity raise `INVALID_DATA`.
The union also rejects rows sharing a case-insensitive broker symbol when only
some have a usable ISIN. Missing or malformed ISINs must not give a repeated row
a second identity, even if the backend would resolve the ISIN-bearing row to a
different ticker. A standalone row without a usable ISIN remains valid.
The union is kept only if its unique holdings reconcile, so repeated partial
sections cannot hide missing holdings and short reads still raise
`PORTFOLIO_INCOMPLETE` (#361). The richest-list path is unchanged when it already
reconciles. Every money field is shaped `{value, decimals, currency}`, and `amount`
is the line's **market** value — confirmed live, since `Σ amount` reconciled to
the broker's own `valuation` to the cent.

`API_URL` and `USER_HASH` are re-read from the inline `window.BRS_CONFIG` on
every sync rather than persisted, so a session blob can never go stale against
them.

#### Single-fund contracts

Some investment contracts are invested in exactly one fund and have no cash
pocket. Their trading summary has neither `cash`/`valuation`/`total` nor a
`positions` list ([#154](https://github.com/Cloeille/picsou-finance/issues/154)):

```text
[ {account:{name, currency, balance, gainLoss, …}},
  {fund:{isin, label, quantity, priceDate, price, …}} ]
```

A `fund` section is what identifies this shape. `balance` does not, because PEA
and CTO accounts carry one too (at zero). The contract is read as fully invested:

- `totalEur = balance`, `cashEur = 0`, so the backend's
  `Σ lines ≈ total − cash` check still runs and holds;
- the fund becomes one position valued at `balance`, with its ISIN as the
  symbol, because a fund has no BoursoBank symbol to fall back on, and
  `account.gainLoss` as its P&L;
- `quantity × price` is **not** reconciled against the balance: the price is
  dated `priceDate`, and a lagging NAV would refuse a correct contract.

Refusals:

- `UPSTREAM_FORMAT_CHANGED`: a payload mixing both shapes, zero or several `fund`
  nodes, or a fund with a missing or malformed ISIN, label or quantity. Mixing
  means a `cash`, `valuation` or `total` key beside the fund, even a null one, or
  a non-empty `positions` or `funds` list. An empty `positions` or `funds`
  section is tolerated, as it is for PEA and CTO accounts.
- `INVALID_DATA`: a negative quantity or balance, or a `balance`, account or
  `gainLoss` currency other than EUR. A foreign gain would corrupt the cost basis
  the backend derives as `value − gain`. A node without a currency is read as EUR.
- `PORTFOLIO_INCOMPLETE`: a balance left with zero units, or units with a zero
  balance. The line is valued at the balance, so the backend's reconciliation
  cannot catch either. An emptied contract (zero balance, zero units) syncs with
  no line.

### Fail-closed rules

A partial read must never overwrite a correct portfolio. In order of how likely
each is to bite:

- **Reconciliation**, in the sidecar *and* again in `BoursoSyncService`:
  `total ≈ cash + valuation` and `Σ position.amount ≈ valuation`, tolerance
  `max(0.05 €, 0.1 %)` (Bourse Direct's). A truncated position list still looks
  like a valid, smaller portfolio — this is the check that catches it.
- **Completeness of the dashboard**: every `/compte/…/{32-hex}/` link on the page
  must be accounted for. Counted over the whole page rather than per section on
  purpose — the section regexes stop at the first closing tag, so a card gaining
  a nested list would truncate its section and silently drop everything after it.
- A card that matches but whose id/name/balance/sub-label fails to parse fails
  the **whole sync**, rather than being skipped.
- A position valued in anything but EUR → `INVALID_DATA`. A native `last`
  currency is carried through as `quoteCurrency`, but a cost basis in a foreign
  currency is dropped to null rather than recorded as EUR: it would report a gain
  the size of the FX spread.
- A position whose `gainLoss` is in anything but EUR → `INVALID_DATA`. It is not
  dropped like a foreign cost basis: the backend derives a line's cost basis as
  `amount − gainLoss` first (`AccountService`), and as a fallback when
  `buyingPrice` is missing (`BoursoSyncService`), where a null gain would fall the
  whole account's invested amount back to its balance. A gain with no currency is read as EUR.
- Positions on a cash account, a missing cash balance on a securities account,
  duplicate accounts, an unsupported type → `INVALID_DATA`.

### ISIN comes with the position

Each position row carries its own `isin` alongside BoursoBank's internal symbol:

```text
{symbol, label, isin, permalink, exchangeCode, delay, quantity, alerts,
 buyingPrice, currency, amount, last, gainLoss, …}
```

`OpenFigiIsinConverter` turns it into a Yahoo ticker, exactly as Bourse Direct and
DEGIRO do. An earlier revision looked the ISIN up through a separate instrument
feed; that endpoint was never needed and has been removed, along with one upstream
request per instrument. The contract test asserts the sidecar makes **no** call
beyond the home page, the dashboard and one trading summary per securities
account, so it cannot creep back.

A missing or malformed ISIN is **not** fatal: the position keeps its BoursoBank
symbol as its ticker.

The reverse also holds. An unlisted instrument (real-estate crowdfunding on a
PEA-PME) comes with `symbol` and `exchangeCode` set to `null` but a valid
`isin`. The sidecar then uses the upper-cased ISIN as the line's symbol, and the
reconciliation against the account valuation still applies. A line with neither
a symbol nor a valid ISIN is still refused as `UPSTREAM_FORMAT_CHANGED`.

That is what puts `BoursoBank` in `AccountService.PROVIDER_VALUED`. A line with
no resolvable ticker is unpriceable *by construction* here rather than by
accident, so without the provider-valued fallback a PEA would read as its cash
sleeve alone and the dashboard would book the rest as a loss.

The sidecar refuses two ISIN-less positions sharing a fallback symbol
(`INVALID_DATA`) instead of merging two different instruments into one holding.
`BoursoSyncService` applies the same rule after ticker resolution: lines that
land on one ticker merge only when both carry the same ISIN. Two ISINs on one
ticker (OpenFIGI giving two share classes the same symbol), an ISIN-less line
whose symbol equals another line's resolved ticker, or two ISIN-less lines on
one symbol fail the sync with `INVALID_DATA` and keep the last good portfolio.
Merged, the holding would be recorded under only one of the ISINs, so fund
facts and composition would describe the wrong fund for part of it.

### Asynchronous import

Authentication only queues. Manual `POST /api/bourso/sync` returns `202` and the
UI polls `GET /api/bourso/status` while `QUEUED` or `RUNNING`.

```text
IDLE -> QUEUED -> RUNNING -> SUCCESS
                         -> FAILED
```

Jobs carry the session id that created them, so a session cleared or replaced
mid-flight cannot be committed over. Jobs interrupted by a restart are failed at
boot by `SidecarSyncRecovery`. Upstream I/O happens outside any transaction; one
short transaction then replaces every account's holdings and writes the daily
snapshot. The daily scheduler queues active sessions through the shared import template.

Both the native and Python connectors check the home page's HTTP status
before looking for the sign-in marker. A 408, 429 or 5xx response reports
`UPSTREAM_UNAVAILABLE` and keeps the session active. A scheduled read can
retry once after five seconds for a 502, 503 or 504 without `Retry-After`.
The retry uses the same session and never submits credentials.

If encrypted customer credentials
were saved after a successful login, an expired session triggers one unattended
re-login; it is accepted only when the bank does not require MFA. Invalid
credentials are erased to avoid repeatedly submitting a changed password, and
disconnect removes saved credentials with the session.

BoursoBank sends an expired session from the home page to `/se-deconnecter?expire=1`, whose next
hop leaves for `clients.boursorama.com`. The in-process connector follows redirects on the base
origin only and never requests the logout page: a redirect there, from any page, is
`SESSION_EXPIRED`, not `UPSTREAM_FORMAT_CHANGED` (seen live on 2026-11-27).

## Key files

- `services/bourso-auth/main.py` — FastAPI + httpx sidecar: `/initiate`,
  `/complete`, `/accounts`, `/health`
- `services/bourso-auth/virtual_pad.py` — the SVG→digit table and password encoding
- `services/bourso-auth/accounts_parser.py` — dashboard and trading-board parsing
  plus reconciliation, kept free of FastAPI and httpx so the rules that silently
  break are unit-testable
- `services/bourso-auth/fixtures.py` — the real SVGs and a real captured dashboard
- `backend-rs/src/ledger/sidecar.rs`, `backend-rs/src/ledger/sidecar.rs`
- `backend-rs/src/connectors/bourso/sync.rs` — 45 s auth / 150 s validation / 90 s accounts
- `backend-rs/src/connectors/bourso/sync.rs` — job state machine, validation, atomic persistence
- `backend-rs/src/connectors/bourso/mod.rs` — `/api/bourso/*`
- `backend-rs/src/connectors/sidecar/session.rs`, `backend-rs/src/connectors/sidecar/session.rs` (shared, see the [ADR](../decisions/2026-11-02-one-sidecar-session-table.md))
- `backend-rs/src/connectors/sidecar/jobs.rs`, `backend-rs/src/jobs/startup.rs`
- `backend-rs/migrations/V78__bourso_session.sql`, `V159__bourso_skipped_accounts.sql`
- `frontend/src/components/sync/BoursoPanel.tsx` (serves the Sync tab and the
  Add-account modal), `frontend/src/pages/sync/BoursoTab.tsx`
- `frontend/src/features/sync/{api,hooks}.ts` — `boursoApi`, the `bourso` entry of `providers.ts` (`useProvider*('bourso')`)
- `frontend/public/providers/boursobank.png` + `lib/provider-logos.ts` — every
  BoursoBank account carries the brand mark rather than a color circle
- i18n namespace `sync.bourso.*` in all four locales

Reuses: `CryptoEncryption`, `AccountService.upsertSnapshot`,
`AccountHolding.providerValueEur` / `providerPnlEur`, `OpenFigiIsinConverter`,
`SyncException` + `GlobalExceptionHandler`, `RateLimitConfig`, `SchedulerService`.

## Technical choices

| Choice | Why | Rejected alternative |
|---|---|---|
| `httpx` sidecar, no Playwright | `__brs_mit` is handed out by the server and echoed back; there is no JavaScript challenge to execute | Playwright, like Bourse Direct and Amundi — a browser for nothing |
| Decode the pad by SVG digest | The digit exists only as an image, and the buttons are shuffled per session | Assuming DOM order is 0–9 — what the previous attempt did, and always wrong |
| App push only | It is the only second factor proven upstream | Best-effort SMS/e-mail — untestable, and each failed attempt counts toward a lockout |
| Store cookies only, re-read `BRS_CONFIG` each sync | Nothing persisted can go stale; the session blob stays opaque to Java | Persisting `API_URL`/`USER_HASH` alongside |
| Exclude aggregated third-party accounts | They duplicate Enable Banking with worse freshness | Importing everything and letting the user prune |
| ISIN failure is non-fatal, provider valuation covers it | Each position ships its own `isin`, but a missing or unresolvable one only costs the Yahoo quote — the line keeps BoursoBank's symbol as its ticker and the account is still valued | Failing the sync, or dropping the line |
| Reconcile in both sidecar and service | A total that disagrees with its lines means a partial read | Trusting the payload |

See [the ADR](../decisions/2026-08-11-boursobank-httpx-sidecar.md).

## Gotchas / Pitfalls

- **The sidecar requires `APP_SIDECAR_API_KEY`.** It refuses to start without
  it and answers every route except `/health` with a 401 `Picsou-Sidecar-Key`
  challenge unless the backend presents it. That 401 is not a bank rejection;
  see [docker-deployment.md](./docker-deployment.md#sidecar-shared-secret--app_sidecar_api_key).
- **The pad digit is an image, not text.** `<button data-matrix-key="XYZ">` wraps
  an `<img src="data:image/svg+xml;base64,…">`. Do not "simplify" the digest
  lookup back into reading the button's text — there is no text.
- **The served data URI has a space after `base64,`.** Whitespace is stripped
  before hashing so a formatting change does not read as a new image.
- **The challenge token is written by JavaScript**, not carried as an attribute:
  `jQuery("[data-matrix-random-challenge]").val("…")`. The attribute form is kept
  only as a cheap fallback.
- **The login POST is multipart**, not urlencoded, and is only recognised as
  successful by its `302`.
- **Negative balances use U+2212**, not ASCII `-`. Parsing a loan as positive
  would flip a debt into an asset.
- **The section regexes stop at the first closing tag.** That is why the
  completeness check counts account links across the whole page — a savings card
  that gained a nested `<ul>` would truncate its section silently.
- **The trading board is authoritative over the dashboard tile** for a securities
  account: its `total` is the figure the reconciliations ran against.
- **`API_URL` in `BRS_CONFIG` has escaped slashes** (`https:\/\/…`).
- **The trading summary splits `account` and `positions` across sections.** Do
  not read them off the same list entry; that is the bug that reported a funded
  PEA as empty on the first live run.
- **`describe_payload` fires only when an account is funded but reports no
  line**, and prints key names and collection sizes — never a value. It is what
  located the split above; keep it that way rather than dumping the response.
- **Single replica.** Pending app-push validations live in the sidecar's process
  memory with a 600 s TTL, exactly as for Bourse Direct and Amundi.
- **`V78` drops and recreates `bourso_session`.** The V23 table held a
  `session_cookies` column that no longer exists, for a connector that never
  shipped enabled. The migration header says so.
- **The error-code CHECK constraint must track `SidecarBank.BOURSO`.** A code
  missing from it turns a diagnosable failure into a 500 at write time.
- **A fraud-education interstitial is not a wrong password.** After a 302 login
  POST, BoursoBank can park the session on
  `/infos-profil/pedagogie-fraude/…` until the holder ticks the notice on the
  real website. The sidecar reports `FRAUD_ACK_REQUIRED`, never auto-ticks the
  notice, and the frontend tells the user to validate it and retry.
- **A multi-identity access is redirected away from the dashboard.** The 302 to
  `/connexion/lister-identites` is not the dashboard and not an expired session;
  see "Several identities on one access". Never follow a business identity's
  switch link to "get past" the selector: that would sync a business's accounts
  as personal wealth.
- **`AccountPayload.type` is `accounts_parser.AccountKind`, not its own list.**
  A kind the parser emits but the contract omits is not a type quibble: pydantic
  rejects that account and `_collect_accounts` fails the *entire* sync, so one
  unrecognised passbook loses the whole portfolio. That is how the regulated
  passbooks first shipped — `_SAVINGS_PATTERNS` learned `LDDS` while the model
  still allowed five kinds. The alias is single-sourced in the parser and
  `test_every_kind_the_parser_emits_is_in_the_sidecar_contract` asserts the two
  agree, because CI runs the tests but no type checker.

## Verification boundaries

`services/bourso-auth` — 183 tests run inside the built image in CI, including the
9 movement-parser tests of `test_transactions.py`: pad decoding
against the real SVGs (and its refusal on an unknown one), password encoding, the
dashboard parsed from a real captured page including the third-party filter and
the loan exclusion, a card that stops parsing failing the sync, reconciliation
accepted and refused either side of the tolerance, the ISIN read off the position and its
absent/malformed fallbacks, the account and positions found in either section,
the single-fund contract and each of its refusals, the identity selector (personal
identity chosen, inflected business markers recognised, a marker inside a
personal name ignored, business-only and ambiguous selectors refused, a selector that
comes back after the switch refused, the token kept out of the logs), cookie
round-tripping with per-cookie domains, pending TTL, the HTTP contract, and the
history and IBAN read for the current account and every livret kind (LDDS,
Livret A, LEP, Livret Jeune, PEL, CEL and the house passbook), and the history
deadline: a stalled `/mouvements` read still returns every balance and the PEA
holdings, flags the accounts without history, and logs no URL, amount or IBAN.
The mocked RIB page answers on `/compte/<id>/rib` only, 404 on the typed form, as
the live site does (#772); an unread IBAN logs `IBAN_UNAVAILABLE` and nothing else.

Backend — `BoursoAdapterTest` (18), `BoursoSyncServiceTest` (29),
`BoursoControllerTest` (11), `BoursoAdapterWiringTest`, `BoursoSyncRecoveryTest`,
plus the BoursoBank cases added to `AccountServiceTest`,
`AccountConnectionServiceTest` and `IntegrationsServiceTest`.
`SchemaMappingValidationTest` is what proves the entity matches V78.

Frontend — `BoursoTab.test.tsx` (6): the app-push wait, the direct sign-in,
numeric-only credentials, error-code translation, a failed background sync read
from the polled status, and disconnect.

**Validated against a live account (2026-08-11).** End to end: the `__brs_mit`
bootstrap, the virtual keyboard (decoded correctly on the first attempt — the
login returned its 302 with no retry), the dashboard, and a PEA whose 9 positions
all resolved through ISIN → OpenFIGI → a Yahoo ticker. Both reconciliations held
**exactly**: `cash + valuation` matched `total` at `rel_diff = 0.0000`, and the
sum of the lines matched the broker's valuation to the cent.

That run is also what corrected two things this note previously got wrong: the
two-section payload shape, and the existence of a separate ISIN feed.

**Not observed, still defensive rather than proven:**

- the **app-push second factor** — the validated account was on a trusted device,
  so `/initiate` returned without a second factor and `checkwebtoapp` never ran.
  Its polling loop remains inferred from BoursoBank's own page doing it;
- **`MFA_TYPE_UNSUPPORTED`** — no SMS prompt was seen;
- the **ISIN-less fallback** and its **collision refusal** — every line on that
  account carried a valid ISIN;
- **livret transactions** — the `/mouvements` page of a livret is assumed
  to share the current account's markup, as Woob reads it (its RIB page was
  observed parsing on a live instance in #772); a
  livret whose page differs keeps its balance and reports
  `TRANSACTIONS_UNAVAILABLE`;
- a **livret** and a **compte-titres ordinaire** — the account held a current
  account and a PEA only, so `COMPTE_TITRES` and every passbook type
  (`SAVINGS`, `LEP`, `LIVRET_A`, `LDDS`, `LIVRET_JEUNE`, `PEL`, `CEL`) are
  mapped but unexercised against *live* markup. The LDDS the parser tests assert
  on comes from `DASHBOARD_HTML`, which is transcribed from the `bourso-api`
  reference implementation rather than captured from the validated account;
- a **foreign-currency line**, which is why the EUR guard is written to refuse
  rather than convert.
- a **single-fund contract** — its shape comes from the anonymised payload in
  [#154](https://github.com/Cloeille/picsou-finance/issues/154), whose reporter
  synced one successfully with an equivalent normalisation. Whether `quantity`
  always arrives as a bare value rather than a `{value, decimals}` node is taken
  from that report; a node fails closed with `UPSTREAM_FORMAT_CHANGED`.
- a **managed PEA with holdings under `funds`** — modelled on the redacted shape
  reported in [#398](https://github.com/Cloeille/picsou-finance/issues/398) with
  synthetic fixtures; not verified against a live managed PEA login.
- the **identity selector** — modelled on the
  [#153](https://github.com/Cloeille/picsou-finance/issues/153) description with
  synthetic HTML. The anchor shape, the label text and the business markers are
  inferred, and the switch has not been run against a real multi-identity access.

⚠️ **One limit worth stating.** The completeness check proves every account link
*of the expected shape* (`/compte/…/{32-hex}/`) was accounted for. It cannot prove
BoursoBank does not render some account category through a different link shape
entirely — such a card would be invisible to both the parser and the check. Eyeball
the imported list against the BoursoBank dashboard after the first sync.

## Links

- ADR: [2026-08-11 — BoursoBank via a browserless sidecar](../decisions/2026-08-11-boursobank-httpx-sidecar.md)
- Related: [bourse-direct.md](./bourse-direct.md) — the fail-closed discipline this follows
- Related: [degiro-sync.md](./degiro-sync.md) — the other `httpx`-only sidecar
- Related: [encryption-at-rest.md](./encryption-at-rest.md)
- Upstream reference: [azerpas/bourso-api](https://github.com/azerpas/bourso-api)

## Assurance vie (2026-10-24)

Assurance-vie contracts sit in the dashboard's `data-summary-trading` section, next to the PEA,
but their cards link to `/compte/assurance-vie/<id>` with **no trailing slash**. The card and link
patterns now accept that, so the contracts are parsed and counted instead of silently missing
(the completeness check never saw them either). A contract is typed `ASSURANCE_VIE` from its link,
its label being only "Contrat N° …". Contracts in the children's panel stay skipped.

Positions come from the contract's server-rendered page `/compte/assurance-vie/<id>/positions`, not
the trading board: the "Valorisation au <date>" box gives the total, and
`table[data-table-trading-operations]` one row per support (label, ISIN in `.c-table__mention`,
Boursorama symbol from the quote link, quantity, buying price, price, amount, latent gain). A
unit-linked line becomes a position; the euro fund becomes `cashBalance`. A row is the euro fund
only when it has no units (blank or `0,0000`), no ISIN, no quote link, no price (blank or `0,00 €`)
and a label naming the euro as a whole word: "Euro Stoxx 50" with a quote link or a price is a
fund, and without units it is refused, not read as cash. Any `/cours/` link in the label cell counts
as a quote link, even one whose symbol cannot be read. The symbol is read from the path of the
HTML-unescaped `href` alone (`urlsplit`), so a query string (`/cours/1rTXYZ/?foo=1`) does not hide
it, and a `/cours/MSFT/` inside a `returnUrl` or a fragment cannot replace it: without an ISIN the
backend would keep that ticker and value the support as another instrument. A link without a
readable symbol, or two links naming different symbols, is refused as `FORMAT_CHANGED` rather than
given a guessed ticker. A blank or dash cell is an absent
value; any other text that does not parse as an amount (`n/a`) is refused as `FORMAT_CHANGED`, so an
unreadable quantity can never pass for the euro fund's empty one. Any other row shape is refused.

The lines must reconcile with the valuation within a cent per line (floor 0.05 €), in the sidecar
(`lines_close`) and again in `BoursoSyncService` (`linesClose`). Each support amount is rounded to
the cent, so that is all the rounding can add up to. The sidecar counts every table row, and sends
that count as `valuationLineCount` because the backend cannot rebuild it: rows of one fund merge into
a single holding, zero-unit rows are dropped and all euro-fund rows are summed into one cash figure.
The backend refuses an assurance vie without that count, or with fewer rows than positions, as
`INVALID_DATA`. The 0.1 %
tolerance of the other envelopes is deliberately not used: it scales with the valuation, so a
support missing from a large contract would pass inside it. A position's ticker is, in order: the
quote-link symbol (dropped if over 30 characters, the backend's ticker limit), the ISIN, the label
when it fits in 30 characters, else the first 21 characters of the label, a dash and the first 8
hex digits of the SHA-256 of the full label (lengths counted in UTF-16 units, like the backend's
`String.length()`, and the digest taken on the whole label, not on its 200-character display cut).
The digest depends on the label alone, never on the
position in the list, so the ticker is the same at every sync (the backend keys holdings by ticker)
and two labels sharing only a prefix stay apart. Two identical labels are still refused by
`guard_symbol_collisions`.

## PER (2026-11-20, #351)

**Vocabulary.**

- **PER** (*plan d'épargne retraite*, individual retirement plan): a locked investment
  wrapper, typed `PER` in Picsou like the BNP, BPCE and Caisse d'Epargne ones.
- **Compartment** (*compartiment*): a PER holds up to three, by origin of the money and its
  tax treatment — Épargne Volontaire Déductible, Épargne Volontaire non Déductible, Épargne
  Retraite Obligatoire. Picsou does not model them: they exist only while the page is parsed.
- **Pending payment** (*En cours*): money paid into the plan that BoursoBank has not converted
  into units yet. It shows a `Montant` but "En cours" for its units, cost price and percentage.

A PER card sits in `data-summary-trading` and links to `/compte/per/<id>` with no trailing slash,
like an assurance-vie. Before 1.2.2 it was typed `COMPTE_TITRES`, sent to the trading board, which
answers 404 for a PER, and that 404 failed the whole sync. It is now typed `PER` from its link
and never touches the trading board.

Positions come from the server-rendered `/compte/per/<id>/positions` (`parse_per`):

- A "Solde au <date>" box gives the total. It is read from the page's whitespace-normalised
  text (a `−` sign is read); if it appears more than once, every copy must show the same amount.
- One `table[data-table-trading-operations]` per compartment, told apart by its 7 column
  headers (another table with the attribute is left out), 7 cells per line: Valeur (label,
  ISIN in `.c-table__mention`, quote link), Quantité, Px. Revient, Cours, +/- Latentes, +/- %,
  Montant. Each table ends with a `Total` row: a first cell reading "Total" or "Total :" alone,
  the amount in its last cell, whatever its cell count. No row may follow it.
- The lines of a compartment must reconcile with its `Total`, the totals with the Solde, and
  all lines with the Solde, within a cent per line (floor 0.05 €) — the assurance-vie rule, for
  the same reason. The last check is the backend's own: without it, the gaps of the first two
  could add up past it, and a backend refusal fails every account.
- A fund held in several compartments becomes **one position**: lines merge on their ISIN alone,
  units and amounts added, cost price weighted by units and rounded to 8 decimals (the backend's
  scale), gain added when every line has one. A line without an ISIN never merges, as in the
  backend. Tickers follow the assurance-vie order, and two holdings left on one ticker are
  refused (`INVALID_DATA`) in the sidecar, so that only the PER is skipped: the backend would
  refuse them for the whole sync. This only covers the sidecar's tickers: two ISINs that the
  backend resolves to one ticker still fail the whole sync, as on an assurance-vie.
- A **pending payment** goes to `cashBalance`, and so does a euro fund, told apart by the
  assurance-vie rule (no units, ISIN, quote link or price, a label naming the euro). Only its units, cost price and percentage may say
  "En cours"; "En cours" anywhere else, or any other unreadable cell, is refused.
- A line with zero units and a zero amount is dropped; units missing, or zero with an amount, is
  refused. Negative units are refused (`INVALID_DATA`), as on a single-fund contract, so a fund merged
  across compartments can never net to zero units while still holding value.
- `valuationLineCount` is the number of lines over all compartments, pending ones included. The
  backend accepts `PER` with the assurance-vie checks: line count required, per-line allowance.

**An unreadable PER is skipped, not fatal.** Only one live layout backs this reader, so a page
that answers another status than 200, does not parse (an amount out of range included), or does
not reconcile drops this one
account from the response: the other accounts still sync, the PER keeps its last stored values,
and the sidecar logs the failing check and a count of skipped PERs, never an amount. A failed
reconciliation names the page's shape: which compartment of how many, the number of lines and of
pending payments, and the gap as a ratio. This
follows ADR [Provisional kinds per bank](../decisions/2026-11-07-provisional-kinds-per-bank.md).
An expired session (401/403, a login redirect) and an outage (429, 5xx) still end the sync,
as on every other account: they say nothing about the page. A reporter saw the Solde
reconciliation fail now and then with a gap of a few percent, then pass on the next sync; the
check stays strict, and such a sync now only leaves the PER stale. The logged shape is there to
explain that gap when it shows up again; three live syncs in a row (2026-11-21) did not hit it. The Sync tab
lists the skipped PER (see below).

### Skipped accounts

A **skipped account** is one the dashboard lists that the sync neither imports nor refreshes. Two
kinds are reported (#632); loans, insurance and children's accounts are out of scope by rule and
are not:

| `kind` | `reason` | `externalId` |
|---|---|---|
| `PER_UNREADABLE` | the code that skipped it: `UPSTREAM_FORMAT_CHANGED` (status or layout), `PORTFOLIO_INCOMPLETE` (reconciliation), `INVALID_DATA` | `bourso_<id>` |
| `THIRD_PARTY` | `OUT_OF_SCOPE` | none |

- Both sidecars (Python and the native port) answer `POST /accounts` with
  `{accounts, skipped}`, never an amount or a label. The backend still accepts the bare account
  list of an older sidecar image, read as nothing skipped.
- A response whose only account is an unreadable PER is a successful sync: the PER keeps its
  values. With no account and no skipped PER, the sync fails `PORTFOLIO_INCOMPLETE` as before (the
  sidecar refuses a dashboard without an own account, so third-party ones alone mean a misread). An unknown kind, a
  PER without an id or more than 100 entries refuse the sync (`INVALID_DATA`).
- A successful sync stores the list in `sidecar_session.skipped_accounts` (V159), replacing the
  previous one; a failed sync leaves it, a disconnect deletes it with the session.
- `GET /api/bourso/status` returns `skipped`, each entry `{kind, reason, accountName,
  lastSyncedAt}`: a PER is named from the member's own account, looked up when the status is read,
  and its BoursoBank id never reaches the browser. `accountName` is `null` when the PER is not in
  Picsou.
- While the session is active and its last sync succeeded, the Sync tab adds the count to the success line and lists each
  PER ("… shows the values from <date>") and one line counting the other banks' accounts.
