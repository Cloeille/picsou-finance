# ADR: Sofidy Espace Associé fills existing SCPI accounts through a browserless sidecar

> Date: 2026-09-27
> Status: ✅ Active — point 5 superseded by [SCPI syncs create and link their accounts](2026-10-16-scpi-sync-creates-accounts.md); point 1's Python container replaced by the in-process Rust port (#1334)
> Depends on: [#159 — the CORUM SCPI sidecar](2026-09-26-corum-scpi-sidecar.md)

## Context

A SCPI share in Picsou is entered by hand: the user types the share count and the two
prices. That is fine until a scheduled plan or a reinvested dividend moves the quantity
every quarter, which is exactly the case on a savings plan at a real-estate manager.

Sofidy exposes no public API. Its client space is server-rendered PHP behind a six-digit
associate code. The portal was spiked against a real account before any code was written,
and the shape that came back decides this ADR.

Three findings from that spike shaped it:

1. **The withdrawal price is in the portfolio page.** `3,clients.html` prints a
   "Valeur unitaire" column whose footnote states it is the withdrawal price for a
   capital-variable SCPI. This is the figure the balance may be built from — and it
   is what made the connector worth writing at all. Had it not been there, a sync
   could only ever fill quantities.
2. **No browser is needed.** Unlike CORUM there is no Cloudflare bot wall: the page
   is plain Apache-served PHP with a `PHPSESSID` cookie, and the whole portfolio
   table is in the initial response. This is the BoursoBank shape, not the CORUM one.
3. **A second factor is always required.** After the password, Sofidy emails a
   six-digit code and refuses the session until it is typed. The login is therefore
   a two-step handshake, like Amundi, not a single round trip like CORUM.

## What the spike corrected before any line was written

Two assumptions the reconnaissance made were wrong, and both would have produced a
connector that reads an empty portfolio while looking healthy:

- **The portfolio page is not `2,patrimoine.html`.** The site answers that path with
  "the page you want no longer exists". The real page is `3,clients.html` ("Mon
  Portefeuille"), reachable only from the connected menu. The list of `N,name.html`
  paths that answer 200 without a session is not a list of live pages: each returns the
  login form.
- **The fund row is not identified by its CSS class.** The served HTML spells it
  `line_marron` and the live DOM reports `line_maroon` back. Keying on either spelling
  reads a full portfolio as empty. The row is therefore selected on the product code it
  carries, which is the thing it is matched on downstream anyway.

The empty unit-value cell is a third shape that matters: a fund whose withdrawal price
Sofidy has not published yet still prints the `€` currency mark, so an empty-string
check reads it as a parse failure instead of a missing price. A cell with no digit in it
is the missing value, and `0.00` is a price.

## Data-flow assessment (2026-11-02, #422)

Issue #422 asks every connector that reads page markup to look for the data flow
underneath it first. Sofidy was reassessed against a real account: one login with the
e-mail code, read only, with every XHR and fetch the pages made recorded, and a
[REA](https://github.com/morluto/rea) `inspect-web-page` run over `3,clients.html`
that clicked through its tabs.

- **No data request exists.** `3,clients.html` loads no JSON, opens no WebSocket and
  keeps nothing in browser storage. Its three tabs are already in the served HTML; a
  tab click only posts `savechartimage.php`, which uploads a chart image.
- **The inline chart script is not a source.** It sets `patrimoine[N] = [name, amount]`
  for Google Charts: no product code and no share count, so it cannot be matched to
  an account or checked against the table.
- **Two structured exports exist, neither carries a valuation.** Both are legacy
  binary Excel files (BIFF), served in two steps: a first GET returns an HTML page
  whose script redirects to the same URL with `next=1`, which returns the file.
  - `scripts/ajax/rapportdetail.php?Code_Produit=XX`: the fund's movement history
    (operation, share count, dates, purchase unit price) and a total share count.
    Its unit price is the purchase price, not the withdrawal price.
  - `scripts/ajax/dividende_export_xls.php`: distributed dividends (fund, year,
    label, amount, validation date).
- **The withdrawal price and the list of product codes exist only in the table.**
  They are the two figures a synced balance is built from.

The connector therefore keeps reading the table. Replacing it would trade the only
source of the withdrawal price for files that do not carry it. Cross-checking the
share count against `rapportdetail.php` was considered and rejected: it costs two
requests per fund (about 2.5 s each), a BIFF reader in the image, and its own HTML
interstitial, to re-check a figure the table's total row already reconciles. The
dividend export is a separate feature, tracked in [#425](https://github.com/Cloeille/picsou-finance/issues/425).

The same session showed that every cookie is host-only on `moncompte.sofidy.com`,
`httpOnly` and `secure`. `PHPSESSID` is a browser-session cookie, and the
`user` cookie expires after 12 hours. That bounds how long a stored session can be
expected to sync without a fresh login. Multi-day survival stays unverified.

## Decision

1. A dedicated internal-only FastAPI sidecar, `services/sofidy-auth`, on the
   browserless image BoursoBank already established. No Playwright, no Chromium: the
   page needs no JavaScript challenge, so plain HTTPS is enough and the image stays a
   tenth the size of the Playwright sidecars.
2. Credentials are ephemeral. Only the sidecar's opaque session blob — the cookie jar
   — is persisted, encrypted through `CryptoEncryption`. Neither the password nor the
   verification code is stored, and neither is ever logged.
3. The login is two steps. `POST /initiate` returns a pending process id and holds the
   httpx client; `POST /complete` submits the code and hands back the session. This is
   the Amundi shape, because a code that only exists in an inbox cannot be a
   single round trip.
4. The balance is always `quantity × withdrawalPrice`, written through
   `ScpiPositionService.applySyncedPosition` — the same method CORUM and the manual
   form use, so the withdrawal-price rule has one implementation.
5. *Superseded by [2026-10-16](2026-10-16-scpi-sync-creates-accounts.md): a sync now creates
   or adopts the account of an unseen fund.* A sync does not create accounts. A fund is matched to an account through
   `scpi_position.sofidy_fund_code`, Sofidy's own `Code_Produit` (`DY` for
   SOFIDYNAMIC). A holding with no linked account is skipped: account creation
   belongs to the manual flow.
6. A portfolio whose rows do not sum to the total Sofidy itself prints is refused
   wholesale, in the sidecar and again in the service. The last known-good balances
   are kept. A page carrying fund rows but no readable total row is refused as
   well: without that total nothing is left to catch a partial read, and reading
   it as "nothing to check" would pass a smaller portfolio as a complete one.
7. A missing figure never overwrites what the user entered. Sofidy quotes no
   subscription price, so every sync passes null for it and the stored value
   stays; clearing a price stays a manual action. Zero shares is a value, not an
   absence, so a sold position is written at a zero balance even when no
   withdrawal price is quoted for it -- `0 x anything` is 0, and reading it as
   unknown would leave the sold balance standing in the net worth.
8. A complete snapshot is authoritative in both directions. A fund Sofidy no
   longer lists was sold, so its linked position goes to zero instead of keeping
   a balance the member no longer holds. This is what makes a full exit -- an
   empty portfolio, which Sofidy reports as complete -- syncable at all.
9. A fund row that cannot be matched — no product code, malformed figures — is
   refused rather than skipped. A silently dropped row understates a portfolio that
   still adds up.
10. Upstream I/O happens outside any transaction; the write is then one short
   transaction per position.

## Alternatives considered

### Drive the portal with a browser, as CORUM does

- **Pros**: one pattern across the SCPI connectors.
- **Cons**: Chromium in the image for a portal that has no bot wall. The browser is
  paid for on every run to solve a problem Sofidy does not have, and it multiplies
  memory use per pending second factor. The BoursoBank precedent already covers the
  browserless case, so the cost is a copy of an existing Dockerfile.

### The sync creates the accounts

- **Pros**: no manual linking step.
- **Cons**: a product code is not an account, and creating one silently bypasses the
  Immobilier flow a share is supposed to go through. It also makes a mis-read row
  create a phantom account.

### Match the fund on its marketing name

- **Pros**: no new column, and the name is what the user sees in the portal.
- **Cons**: names change, and a name is not a key. `Code_Produit` is the two-letter
  identifier the portal's own "Rapport détaillé" link carries, so it is already on the
  row we parse.

### Key the rows on their CSS class

- **Pros**: the shortest possible selector.
- **Cons**: the served HTML and the live DOM disagree on the spelling. This is the
  bug the spike caught before it was written, and a refonte would reintroduce it
  silently: a full portfolio would read as an empty one, and the empty portfolio is a
  legitimate state the parser accepts.

## Reasoning

Choosing the browserless sidecar is a direct consequence of the spike, not a
preference. The CORUM connector needed Chromium because Cloudflare fingerprinted the
client; Sofidy has no such wall, so the browser would be pure overhead. Writing the
parser against a live capture first also means the unit tests encode the real page's
shape, including the two traps above.

Failing closed is inherited from the SCPI model rather than invented. A SCPI position
is long-horizon money whose history matters more than intraday accuracy; a fund
silently missing from a sync would corrupt the net-worth series permanently, whereas
a refused sync costs a retry.

## Trade-offs accepted

- An unofficial integration needing maintenance whenever Sofidy ships a PHP change.
  The page paths and the row shape are the fragile parts, and both are asserted by
  `test_live_contract.py`, so a change surfaces as a failed contract test rather than
  as an empty portfolio.
- One more container.
- Public CI cannot prove the live login, so the sidecar's contract is tested against
  fixtures whose figures are invented. `test_live_portal.py` is the live check and is
  deliberately not mounted in CI: it costs a real login and a real verification e-mail.
- Multi-day session survival is unverified on a real account. A daily sync is the test,
  and an expired session deactivates itself and asks for a fresh login.
- The portal publishes no subscription price, so a synced position carries the
  withdrawal price and the quantity only. The subscription price stays whatever the
  manual entry recorded.

## Consequences

- New: `services/sofidy-auth/`, `SofidyPort` / `SofidyErrorCode` / `SofidyAdapter`,
  `SofidySyncService`, `SofidyController`, `SofidySession` / `SofidySyncStatus`,
  `SofidySessionRepository`, `SofidySyncConfig`, migration `V106`.
- `scpi_position` gains `sofidy_fund_code`, unique per member, and
  `ScpiPositionRequest` gains the matching field.
- `docker-compose.yml`, `docker/docker-compose.yml`, `.env.example` and the CI
  workflow gain the new sidecar.
- `SidecarSessionPanel` gains the four error codes only Sofidy can return
  (`MFA_INVALID`, `FIRST_VISIT_PENDING`, `EMAIL_UNREACHABLE`, `ACCOUNT_INACTIVE`)
  and the `RATE_LIMITED` mapping, so the panel can show what happened.

## Update (#1334): the sidecar runs in-process only

The Rust port (`backend-rs/src/native_sidecars/sofidy.rs`) keeps point 1's contract
(routes, two-step login, error codes, parser checks) inside the app. After a real-account
run on a fresh Docker install, which imported the same account, fund code, share count,
withdrawal price and balance as the Python sidecar and kept a session the Python sidecar
had opened (all the same day: reuse of a session stored the day before depends on how long
Sofidy keeps it open, and was not measured), `SOFIDY_AUTH_URL` defaults to
`native://sofidy-auth` and `services/sofidy-auth` is deleted. The decisions above stand; only where the code runs changed.
