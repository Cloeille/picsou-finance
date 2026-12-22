# Feature: La Première Brique connector (`premiere-brique-auth`)

> Last updated: 2026-12-15

## Context

La Première Brique (LPB) is a French real-estate crowdlending platform: members lend to property
operations (and a few rental products) through many small loans, each repaid on its own schedule.
It has no API for members, so a browser sidecar signs in as the member and downloads the two exports
the web app offers: the portfolio (loans and instalments) and the wallet's operations. The backend
connector turns that read into one `CROWDFUNDING` account with a line per loan, and a `CHECKING`
account for the wallet (issue #1045).

## How it works

### Backend connector

`/api/premiere-brique` (see `backend-rs/docs/API.md`): `POST /auth` with the e-mail and password
signs in through the sidecar and stores the session (the browser's cookies, encrypted) in
`sidecar_session` (bank `PREMIERE_BRIQUE`, migration V170 / SQLite V17), then queues the first
import; `POST /sync`, `GET /status`, `DELETE /session`. No password is stored. The scheduled sync
(`premiere-brique` in `member_sync`) reuses the session and never signs in: LPB's form carries a
reCAPTCHA, so an expired session (`SESSION_EXPIRED`, `INVALID_SESSION_STATE`) ends it and waits for
the member. A challenge during sign-in or the required investments export
reports `CAPTCHA_BLOCKED`. A challenge during the optional wallet export
leaves the portfolio partial, with `snapshotComplete=false`.

Picsou saves the refreshed cookies in a separate transaction before decoding
the portfolio. They survive a failed validation or a rollback of the account
writes. A successful wallet read also lets the adapter retain changes to
existing first-party cookies before the exports. If the required export fails,
the adapter can return that renewal with the collection error. An expired
session or an explicit challenge cannot issue a renewal-only response.
The following accounts use the provider "La Première Brique".

| Account | External id | Type | Balance |
|---------|-------------|------|---------|
| The loans | `premiere_brique_loans` | `CROWDFUNDING` | the sum of its lines' values |
| The wallet | `premiere_brique_wallet` | `CHECKING` | LPB's wallet balance (net of the CSG / CRDS and income tax LPB withholds) |

The loans account holds one line (`account_holding`, quantity 1) per project still owing capital
and per subscription to a project still collecting, replaced wholesale at each import through
`sidecar::portfolio::write`, as CORUM does. The first import writes it as soon as the export lists
a loan, even one repaid, or a subscription still collecting, or an old account per loan is left to
migrate: a member whose loans are all repaid has it at 0, with no line. With no loan, no
subscription collecting and no old account to migrate, only the wallet is written. In privacy mode its lines' buy-in and price are masked: they are
the member's own amounts, not public quotes.

| Line | Ticker | Value and cost (`average_buy_in`) | Gain (`provider_pnl_eur`) |
|------|--------|-----------------------------------|---------------------------|
| A loan | `LPB-<OPERATION or RENTAL>-<hash of the project key>` | capital still owed | 0 |
| A subscription | `LPB-SUB-<hash of the project key>` | amount subscribed, net of cancellations | 0 |

A line costs what it is worth, so capital already repaid is never read as a loss: a loan of 1,000
with 400 repaid shows 600 of value, 600 of cost and no gain, and the account's cost basis (and the
day's snapshot's invested amount) is its value. The interest, bonus and penalties the loans pay
are in the wallet's transactions (`revenus-capital`, gross, the withholdings on lines of their
own); the later parts of #1303 add views of each loan's amount invested, capital returned and
interest. A line is a product and a project, never the sidecar's `loanId`: a new subscription to a
funded project adds to its loan (LPB never holds two loans on one project), and the `loanId`
carries the collection date, which then moves. Loans the sidecar lists under one project are
added up into its line, named by `display_name` (no emoji; the provider's name when nothing is
left) while its ticker keeps the project key. A repaid project leaves the account. The `LPB-` prefix keeps every line
away from market quotes (`providers::is_fund_code`) and from the weekly security-profile sweep
(`providers::has_security_profile`), and the provider is in `NEVER_MARKET_PRICED`.

A subscription whose project already has a loan is that loan: the collection closed. When the
sidecar could not read the wallet export, or the wallet's operations do not add up to its balance
(`walletReconciled: false`), the subscription lines already stored are kept as they were, unless
their project has a loan by now. The project key is the name lower-cased, letters, digits and
single spaces only (the wallet's labels carry emoji the loans' names do not).

Imports before the single account wrote one account per loan (`premiere_brique_loan_<loanId>`) and
per subscription (`premiere_brique_pending_<project key>`), found by external id whatever their
provider label. One the member turned manual, or retyped (no longer
`CROWDFUNDING`), is theirs: it is neither migrated nor deleted, with what its type carries (loan
terms, a loan to a relative's settlement account, a liability); its loan may then count next to the
loans account's line, as the member made it. The next import migrates them into the loans account, in the same transaction as
the rest of the import (`migrate_accounts_per_loan`). They are read without a row lock: one the
member makes manual meanwhile is caught by the guarded `DELETE` (step 5), which rolls the import
back.

1. their history, by the import that creates the loans account only, and only that of the old
   accounts hidden as the loans account is (a hidden one counts in no net worth; one restored
   after the migration is only deleted): one `DERIVED` point a day (`insert_if_absent`, a day already written is kept), from
   their first point to yesterday, each the sum of every old account's latest value on or before
   that day (as `/history` carries values forward), the amount invested equal to the value. One
   point a day because `/history` reads an account only from its first point inside the window it
   shows (#1300). The net-worth curve is the same on every past day, and no day counts LPB twice;
2. all of it runs in the import's transaction: an error leaves the old accounts as they were;
3. on the import that creates the loans account, a goal that counted every old account holding
   money (one at 0, a repaid loan, adds nothing) counts the loans account instead (one statement, so a goal the member took LPB out of meanwhile stays
   without it); one that counted only some loses La Première Brique, logged as a warning, rather
   than count all of it, possibly many times what it counted. With every old account at 0, every goal linked to
   one counts the loans account, unless the loans account holds money (a loan made since): then
   none does. Their
   transactions (typed or imported by the member: the connector writes none there) move to it,
   keeping their ids: a crowdfunding account's balance is its lines', so they stay recorded and
   move nothing, as before. Those from a hidden old account arrive budget-neutral: they counted in
   no budget, and stay out of it whatever the loans account's hiding. One whose external id the
   loans account already holds is the same line twice and goes with the old account;
4. the loans account is hidden when they all were (a crowdfunding account takes no ownership
   shares, so there are none to carry over);
5. they are deleted for good (`DELETE`, only while still the connector's: not manual, same
   external id, else the import fails and rolls back; every foreign key to `account` cascades or
   is set to null):
   none is left in the bin, so none can be restored to count next to the loans account.

A loan whose account the member had deleted comes back as a line. On the first import, a
subscription account is carried over as a line when the read cannot be trusted with the
subscriptions; two of one project add up. When the member deleted the loans account, or made it
manual (it is then never overwritten), the old accounts are left as they are. Not carried over: a
debt's link to an old account, each viewer's list position and dashboard pin. When some old accounts were hidden and others not, the (visible) loans account
holds the hidden loans' lines too, from the migration on: net worth rises that day by their value,
since a line cannot be hidden on its own. Loans are not imported as transactions.

Names are shown without LPB's emoji (`display_name`, public in the module for the next LPB
changes): emoji, pictographs and what only shapes them (variation selectors, joiners, skin tones,
keycaps) go, spaces close up, letters, digits (enclosed ones such as ❶ or 🅐 included, so two
projects stay two names), accents and punctuation stay ("Le Cabas 🎄" → "Le
Cabas"). This applies to the loan and subscription account names and to the wallet's transaction
labels; a name made of emoji only shows "La Première Brique". External ids never depended on it:
`project_key` drops emoji, and the transaction keys hash no label.

Each import also stores every loan the portfolio export lists, finished ones included, in
`crowdfunding_loan` (migration V173 / SQLite V20), on the loans account: product, project key, name,
status, rate (the operation's annual rate or the rental's target yield), collection date, final
maturity, amount invested, capital repaid, repaid and late; and its whole schedule, paid and
scheduled, in `crowdfunding_instalment` (due and payment dates, gross amount, capital owed before,
capital, interest, bonus, penalty, extension). A loan is a product and a project key, like its line:
the sidecar's loans of one project add up (repaid once all are, the first collection date, the
last maturity), and an instalment goes to the loan of its project and product, or nowhere when this
read has no such loan. Two subscriptions to one project are one loan, but LPB schedules each on its own,
so every rank comes once per subscription: the parts of a rank with the same due date, status,
payment date and extension are added up into one stored instalment, and parts that differ (one paid,
the other not) stay apart, so a half-paid rank still counts what was paid. LPB's "Statut" is only "Finalisée" or "Remboursée": a loan is repaid when it
is "Remboursée", or when its capital is all back with nothing left scheduled (LPB marks it later),
and a running loan is late when, on the day of the import, an instalment still scheduled is past
due and the loan has gone into extension (an instalment marked "Prolongation : oui").
`loans::is_late` is the one place that rule lives. It reproduces the list of late loans LPB shows,
checked loan by loan on a live account (37 of 37): a past instalment alone is not late there (a loan
whose interest is capitalised lists zero instalments it does not ask for), nor is an extension
with nothing yet due. LPB's own status counter can differ from that list. A loan's instalments are rewritten at each import; a loan
a later read no longer lists is kept with its paid instalments, not its scheduled ones (they would
turn overdue unread). A repaid loan is never late and owes no instalment, whatever its schedule
still says; an instalment is overdue only on a late loan and when it is not zero (a zero
instalment is capitalised interest LPB does not ask for), and the coming instalments are the
scheduled ones from today on plus the overdue ones of late loans. A zero instalment is never
coming either. A late loan is late since its oldest overdue instalment or, with none, its first
instalment in extension already due. When the loans' details are refused on reading (a field missing, an unknown product,
a negative or out-of-range amount), a warning is logged and the stored
loans stay as they were: the lines, the wallet and the session are still written. A database error
while storing the loans fails the import, as any other write does. A loan the read gives no schedule
row for keeps its stored schedule, its late flag unless LPB now says it is repaid, and its sync time
(the read side shows it stale); its repayment is then taken from LPB's status only. Nothing derived is stored: `GET /api/accounts/{id}/loans`,
`/loans/{loanId}` and `/instalments/upcoming` compute the capital still owed, the interest received,
the gain and, for a repaid loan, the realized amount (capital repaid + interest − invested). Bonus
and late-payment penalty count as interest everywhere: in a loan's interest received and gain, and
in each instalment's interest, with the bonus and penalty also given apart for the detail
([ADR](../decisions/2026-12-14-crowdfunding-loans.md)). With no loans account (nothing lent, or the
member deleted it), nothing is stored.

Each loan the API lists also carries its `state` (`ONGOING`, `LATE` or `FINISHED`, the one word the
loan sheet shows), the `ticker` of its line in the loans account while capital is still owed (a
loan is in the account's positions when that ticker is among its holdings), and `stale` when its
details are older than the account's last import (not in that export, or its details unread).
`GET /api/accounts/{id}/loans/repayments` adds up the paid instalments by month of payment (of the
due date when LPB gave no payment date), capital and gain (interest, bonus, penalty) apart, for the
account page's repayments chart; only months with a payment appear, never one to come (a line paid
ahead of a due date to come counts in the current month). A part a paid line left out (no capital,
or no interest, bonus nor penalty) is never counted as 0: its month says `capitalPartial` or
`gainPartial`, its bar is drawn faded with "partial" in its tooltip, and the interest over the period
reads "—" when one of its months misses an interest amount.

The loans account's page shows these loans in place of the generic lines
(`frontend/src/components/crowdfunding/`): the running ones in a positions table (project, our state
of it, rate, invested, capital repaid, outstanding, interest received, gain and gain %), the state
being "Running", "Late" (flagged as late badges are, and counted in the header) or "Finished", from
the API's `state`, never LPB's own wording; a subscription still in collection (an `LPB-SUB-` line,
which no loan carries yet) is a row of its own, "Collecting", with what was put in and dashes
elsewhere; a line entered by hand stays in the holdings table under "Other lines"; a running loan is a position only while the account holds the line its `ticker` names (the lines
make the account's value; a platform without lines, Bricks, shows every running loan); a loan whose
details are older than the account's last import (`stale`) is kept and marked "data of <date>"; the
account's summary leaves out the generic gain (a loan's cost equals its value, so it reads 0) and
the change since the period's start, which counted the money lent as a gain: in its place, what the
loans earned over the period (the interest they paid, gross, over the months the period touches,
"+X € in interest since <its first month>", whole months, never "over the period"); it keeps its value and its curve, beside which a toggle
offers what the loans paid back each month (stacked bars: capital repaid, then gross gains; past
months only, the months without a payment at 0, from `GET /api/accounts/{id}/loans/repayments`;
over the card's own period, every month its window touches, so 1M on 3 January shows December too;
a failed read says so, never "no repayment"); the summary card takes both as optional props, which
no other account sets; the repaid ones in "Finished loans", with the total realized,
negative after a default. Every figure is gross, said once on the page. The two tables are the
holdings table's and the realized gains' (Astryx `Table`, sortable, their columns following their
width: beside a sidebar what was invested, repaid and received goes, the gain saying what it made;
on a phone the state and the rate move under the name and the gain under what is still owed). A
crowdfunding account with no stored loan (entered by hand, or never read) keeps the generic lines.
Crowdfunding has a tab of its own on the Accounts page. Its positions card lists a loan's line like
any other, with La Première Brique's mark (bundled `public/providers/la-premiere-brique.svg`,
matched on the `LPB-` ticker prefix and on the provider for its accounts) read as the platform's
name, its account instead of its internal ticker, and the loan's own gain (interest, bonus and
penalty included, over what was invested, from its account's loans): worth the capital it still
owes, a platform's line reads 0 % by construction. The card has no total, so nothing is counted
twice with the interest the wallet received. Touching it opens the loan's sheet, as from its
account's positions; a subscription still in collection opens the position's. A status or rate
the platform does not give reads "—".

While a loan is running, "Upcoming instalments" shows what is to come first, laid out like the
upcoming dividends (a short Astryx `List`, the next four then the rest on demand): one row per
instalment due within the chosen period (3 months by default, 6 or 12 on demand in a
`SegmentedControl`, remembered on the device), with the project, LPB's mark, the due date, its
product or "Extended", the amount and its interest; the header totals the period and its interest.
Below, the
late loans, one line each, the longest late first, counted in loans in the header ("3 loans
late"), five until asked for the rest: "N instalments unpaid since <month>" when some past
instalments with an amount are unpaid (`overdueCount`, `lateSince`), else "Late since <month>", the
month the extension began. A 0 € instalment pays nothing and is never shown there; nothing is
estimated, the dates are LPB's.

Any loan, from the positions, the finished loans or an instalment, opens its sheet, in the panel a
position's opens in (`DetailPanel`: at the side from 768 px, from the bottom on a phone): what it
still owes and what it made, then the capital it owed over a position's periods but the day
(`ValueChart`, `stepped`), what the loan owed after each payment,
past only, ending today at what it still owes, a short period opening at what was owed then; the
schedule lists what is to come. A loan with nothing paid yet (an in-fine loan, or one late from its
first instalment) owes what was invested: a flat line from its collection to today. Then come its rate, state, dates and figures, and the whole schedule, each instalment
"Paid", "Upcoming", late or capitalised interest, extensions marked. A past instalment left unpaid
at 0 € reads "capitalised interest", on a late loan as on any other: LPB keeps an in-fine loan's
interest "Programmée" at 0 € past its date. It is neither overdue nor to come, and stays out of the
12-month total. A line neither paid nor "Programmée" (a cancelled one) keeps LPB's own word; one with
no status reads "Upcoming". The finished loans' total is rounded to the cent before its sign: a sum
of 0 reads 0, with no arrow.

The wallet's successful operations become transactions on the wallet account, gross: the
transactions add up to the operations. Each is keyed (`premiere-brique:<key>`) by a hash of its
amount and execution instant (in UTC, so the offset the sidecar writes does not matter), numbered
when several operations share both, in an order that does not depend on the export's (the
successful ones first, then kind, project, instalment rank and the sidecar's id): an operation
already stored is not written again, and a pending or failed one, appearing or changing, moves
no stored key. When a pending one later succeeds, it may take the number of a stored twin of
another kind or project (same amount and second). A number written under any of its forms (the
key, `:capital`, `:interest`) is never written again, whatever operation holds it now, so the
gross amounts are always right; but the labels, categories and a split repayment's capital and
interest (so capital income) may then follow the other operation. LPB has shown no pending
operation so far; hashing the kind, project and rank into the key would settle it, at the price of
importing a project's whole history again if LPB renames it. A repayment written as
interest only is keyed `<key>:interest`, so a later read tells it from one stored whole. The key
leaves out the label, unlike the sidecar's `operationId`: a label LPB rewords (a project renamed,
an emoji added) does not make the whole history new again (at most it could reorder operations
sharing an amount and a second).

LPB credits a repayment gross, then debits the CSG / CRDS and the income-tax advance (12.8 %) as
operations of their own; each is a transaction of its own, in the taxes category (`impots`), typed
as a fee so transfer pairing never retypes it (the expense views still count it). The gross
interest (a repayment's, the wallet's) is typed `INTEREST` (#1309): it stays in capital income,
transfer pairing leaves it alone and the dividend views do not read it (interest stored before
that keeps no type: nothing is backfilled). Only
the withholdings in the export are written, no rate
is ever computed: a non-resident has none, a member exempted from the income-tax advance has no
income-tax line, and neither is an error.

The withholdings name no project. They are tied to their repayment by time, only to say in their
label which repayment they were taken on (`CSG/CRDS · Remboursement mensualité nº3 liée au
projet …`):
LPB writes them a second after it on a live account, at worst hours later, always the same day.
Taken in time order, each goes to the latest repayment of the same Paris day that has none of its
kind yet; one with no such repayment (past midnight, or a second one of its kind), or with two
repayments of one instant to choose from, keeps LPB's label alone. Only operations that went
through ("Réussi") are paired and written: when the latest repayment of the day still waiting for
a withholding is pending (it may yet fail), or a pending one shares its instant, the withholding
names none, rather than an earlier repayment (a late withholding behind a pending repayment of
another project then keeps LPB's label alone). Only "Réussi" and "Échec" have been seen on
a live account.

Most of a repayment is the member's own capital coming back. A repayment takes the schedule's loan
instalment (not a rental one, not seen on a live account yet) of its project (by project key) and
rank for exactly its gross amount, paid or not yet marked so; when that line is the only one at its
project and rank, also within 5 cents of it (LPB rounds an extended instalment on one side). A project
has one loan, a later subscription adding to it, so one line per rank is the rule, and a repayment
paid in two parts is far more than 5 cents from its line. With a line:

- its capital is a transaction of its own (`<key>:capital`), an internal transfer, like the
  subscription that lent it, and the rest (interest, bonus, penalty: LPB adds the penalty) is
  gross, in the capital-income category (`revenus-capital`) (`<key>`), unless that rest is 0;
- a capital of 0 is an interest-only instalment (a loan repaid in fine, or one paying interest
  first): the whole repayment is interest, with no capital line.

Without one (no rank in the label, no line, several lines and no exact amount, or more than 5 cents
off), it stays one gross transaction, an internal transfer: it is mostly capital, and its
withholdings are still written as taxes, so its interest is missing from capital income (on a live
account, no repayment was left without a line). Gift codes and unknown operations are left to the
member's rules. Each line
serves one repayment, a repayment already stored whole is never split later, nor one stored split
written whole, so none is counted twice. A split rounded from a line within 5 cents also stays as
stored when LPB later corrects the schedule and gives the exact line (#1342). That repayment keeps its
right gross amount, the capital of the earlier line and the rest as interest: off by what LPB corrected,
usually a few cents. The import only adds rows, and nothing on a stored row says that it was rounded:
correcting it would take a column to mark it, too much for that gap.

Subscriptions, their cancellations, top-ups and withdrawals are moves between the member's own
accounts and get the internal-transfer category; the wallet's own interest is capital income.
These categories win over the member's rules, as Revolut's transfers do. A move to or from a loan
(a subscription, its cancellation, a repayment's capital) has no other side to pair with, the
loan's account holding no transactions: it is budget-neutral, so transfer pairing never ties it
to an unrelated bank row of the same amount. A top-up or a withdrawal keeps pairing with the
bank's side. When the operations do not
add up to the balance within the sidecar's 5 cents (`walletReconciled` not true), none is written and
a warning is logged: a missing line would shift the numbered keys of the identical lines after it.

#### History

A sync writes one point dated today; the days before it are rebuilt at the import, so the net-worth
curve is not flat since the first one. Both only when the wallet's operations add up to its balance
in that import:

- the wallet: `ledger::reconstruct`, walking its transactions back from the balance, as Fortuneo;
- the loans account, which holds no transactions (`premiere_brique/history.rs`): its value on a day
  is the subscriptions less their cancellations up to that day (wallet operations, at their exact
  date), less the capital the paid instalments returned, less what a finished loan lent and never
  returned (on its last payment, else at its maturity). A paid instalment is dated by the wallet's
  repayment of its project and rank, the day the money reached the wallet, else (when two loans
  share the project, or the rank was paid on several lines or days) by its payment date. The loans
  are the stored ones, those a later read omits included (they keep their paid instalments). Its
  invested amount equals its value, as the import writes it. Nothing is written, and a warning is logged, when a loan's paid instalments
  miss the capital LPB says it returned by more than a cent (capital returned outside the
  schedule), when the curve misses today's value by more than a cent (a subscription the export
  missed would shift every day before it), or when it goes below zero. The loans' details must
  have been stored by the same import.

Both accounts then get a point on every day from their first movement to yesterday that has none,
the value at the end of that day (the loans' curve; the wallet's transactions walked back from its
balance), as DERIVED: the net-worth history reads an account only
from its first point inside the window it shows, so a sparse history would count as nothing at the
start of a window falling between two of its points. That is a general limit of `/history`
([#1300](https://github.com/Cloeille/picsou-finance/issues/1300)), worked around here. Nothing is
filled when the rebuild was refused, nor any of the wallet's days (its reconstruction included) when
its walk-back does not start from an empty wallet or goes below zero (a stored transaction edited or deleted by hand would shift every
day before it). A point already stored must fit the rebuilt values: its
day's closing value, or, for a point read live on a day that moved, anything between that day's
opening and closing values. One that does not is replaced by the closing value when it was
written after its day (a reconstruction, an earlier fill, the per-loan accounts' history copied at
the migration to one account); when it was read live (typed by hand, or written on its own day by a
sync or the daily snapshot, which are DERIVED too), nothing is written and a warning is logged. A
loss LPB states later is dated on the loan's last payment: the days after it are rewritten lower.
A point a sync or the daily snapshot read live there still counts the lost capital, so it is
replaced too when it falls back in its day's range once the sum of some of the losses dated before
that day is taken off (a cent of tolerance); each such replacement is logged with its day and both
values. A point typed by hand (`MANUAL`) is never replaced, nor deleted (the delete only takes a
point still `DERIVED`): one that does not fit stops the rebuild, as does any other live point no
loss explains.

### Sidecar

`app.lapremierebrique.fr` is server-rendered Rails (Devise sign-in, Hotwire Turbo) behind Cloudflare.
Its sign-in form posts a reCAPTCHA v3 token (action `login`); with a low score LPB answers "La
vérification ReCaptcha a échoué" and shows a v2 checkbox. Headless Chromium was refused, so the sidecar
runs a headful Camoufox (Firefox, `humanize=True`) under the shared Xvfb entrypoint, on the
`sidecar-camoufox` base, like `amex-auth` and `bnp-auth`. Nothing else is done about the reCAPTCHA.

1. `POST /initiate` (e-mail, password) opens `/fr/users/sign_in`, types both fields at human speed,
   ticks "Se souvenir de moi", waits for the page's reCAPTCHA token and sends the form. Leaving the
   sign-in page is success: the browser's cookies come back as `sessionState`. LPB asks for no second
   factor, so there is no `/complete`. Staying on the page with the reCAPTCHA message is
   `CAPTCHA_BLOCKED`; with "E-mail ou mot de passe incorrect.", `INVALID_CREDENTIALS`; with any other
   message, `UPSTREAM_FORMAT_CHANGED` (an unknown refusal is not reported as a wrong password).
2. `POST /portfolio` (`sessionState`) restores the cookies, reads the wallet balance ("Solde") on the
   dashboard, then clicks the export button on `/fr/investissements` (`#export-button`). LPB answers
   that `POST /fr/investissements/exports` with 204, builds the `.xlsx` and pushes a short-lived signed
   S3 URL over ActionCable (`/cable`, `ExportChannel`, `message.export_url`) to the channel's current
   listeners, so the sidecar clicks once the page's subscription is confirmed (or after 15 s). It reads
   that frame from the page's WebSocket, downloads the file outside the page (no redirect, only from LPB's
   bucket under `/store/export/`) and parses it. It then does the same on `/fr/mon-compte/portefeuille`,
   whose export form (`POST /fr/mon-compte/portefeuille/exports`) yields every wallet operation since
   the account opened. A redirect back to the sign-in page is `SESSION_EXPIRED`.

The export has three sheets, each a note line, a header line, then rows; columns are found by header:

- **Mes prêts - Opération** and **Mes prêts - Locatif**: one row per loan. A loan's balance is the
  capital still owed, `Montant investi` less the capital repaid, and 0 once LPB marks it repaid.
- **Mes revenus**: every instalment, paid or scheduled. A loan whose project has a scheduled instalment
  already past due is late (LPB keeps the status "Finalisée" on such a project). For every other
  running loan, the capital owed must equal the "Capital restant dû avant paiement" of its project's
  next scheduled instalment, or nothing is returned (`PORTFOLIO_INCOMPLETE`). Only loans with capital
  still owed and a scheduled instalment to compare with are checked: a loan whose capital is back but
  that LPB has not marked repaid yet has nothing left to check. Rental loans are not checked yet: their
  schedule (coupons) has not been seen on a live account.

`/portfolio` returns every loan, every instalment of the schedule (paid or scheduled, gross, with
its capital, interest, bonus and penalty parts; LPB's schedule is per project, so an instalment names
its project and rank, not a loan), the wallet balance and every wallet operation. The portfolio is
read and checked first; if the wallet export then fails, `walletOperations`, `walletOperationsTotalEur`
and `walletReconciled` are null and the rest is still returned (an expired session still fails the
read). An operation keeps LPB's own `status` next to `succeeded` (only "Réussi"), and `executedAt`
carries the Paris offset LPB's wall-clock time leaves implicit. Each
operation has a kind read from its label: `SUBSCRIPTION`, `SUBSCRIPTION_CANCELLED`, `REPAYMENT` (with
its project and instalment number), `CSG_CRDS`, `INCOME_TAX`, `TOP_UP`, `WALLET_INTEREST`, `GIFT_CODE`,
`WITHDRAWAL` or `OTHER`. LPB credits a repayment gross, then debits the CSG / CRDS and the income-tax
advance as two operations: the net is their sum. `walletReconciled` says whether the successful
operations add up to the dashboard balance within 5 cents: LPB rounds each withholding line to the
cent, and on a live account with about 500 of them the sum was one cent short of the balance, read in
the same session. A larger gap (a movement landing between the reads, a missing line) is reported, not
refused; `walletOperationsTotalEur` carries the sum. `operationId` hashes the label, amount and execution time (numbered when
several lines share all three), since the export has no id either.

LPB lists a loan in its portfolio export only once the project's collection closes. Until then the
subscription is only a wallet debit, so `pendingSubscriptions` lists, per project with no loan yet, the
successful subscriptions less their cancellations (a fully cancelled project drops out), with the
first subscription time and the operations behind it. Names are matched without emoji and case: the
wallet's labels carry emoji ("🎄") the loans' names do not. An emoji's variation selector (U+FE0F in
"🏗️") goes with it, and accents are composed first, so a combining accent matches the letter. It is null when the wallet operations are.

`snapshotComplete` is true only when both exports were read. If the browser closes after the loans
are read, the adapter returns the wallet's verified cookies, or the original session if unchanged.

The export carries no loan id: `loanId` is a hash of the product, the project name and the collection
date (the member's own subscription date, set on every row), so it is stable from one export to the
next. Two subscriptions to one project on one day are one
loan. One browser runs at a time.

### Key files

- `backend-rs/src/connectors/premiere_brique/` — routes, sign-in, import strategy, account mapping;
  `wallet.rs` turns the wallet operations into transactions, `loans.rs` reads each loan and its schedule,
  `history.rs` rebuilds the loans account's past days
- `backend-rs/src/ledger/crowdfunding_loans.rs` — the loans and schedules, on
  `backend-rs/migrations/V173__crowdfunding_loan.sql` / SQLite `V20__crowdfunding_loan.sql`
- `backend-rs/src/accounts/crowdfunding_loans.rs` — the loans' read API under `/api/accounts/{id}`
- `backend-rs/migrations/V170__premiere_brique_sidecar_session.sql`, `backend-rs/src/db/sqlite/migrations/V17__premiere_brique_sidecar_session.sql`
- `frontend/src/components/sync/PremiereBriquePanel.tsx` — the shared sidecar panel, no second factor
- `frontend/src/components/crowdfunding/` — the loans account's positions, finished loans, upcoming
  instalments and loan sheet

- `services/premiere-brique-auth/main.py` — endpoints, browser plumbing, request guard, export socket
- `services/premiere-brique-auth/export_parser.py` — loans, instalments, late detection, schedule check,
  wallet operations and balance text
- `services/premiere-brique-auth/xlsx.py` — bounded, standard-library `.xlsx` reader
- `backend-rs/src/sidecars.tsv`, `docker/*.yml`, `charts/picsou/values.yaml` — wiring
  (`PREMIERE_BRIQUE_AUTH_URL`, Compose profile `premiere-brique`)

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Camoufox, headful, `humanize` | Headless Chromium's sign-in was refused by the reCAPTCHA | Chromium; solving or bypassing the reCAPTCHA |
| The app's own `.xlsx` export | Complete (every loan and instalment), stable columns, no pagination | Parsing the HTML and Turbo Stream cards |
| Export URL read from the socket | Does not depend on how the page triggers the download | Waiting for a browser download |
| Standard-library `.xlsx` reader | No new dependency in the shared base image | `openpyxl` |
| Capital owed, checked against the schedule | The figure the member gets back; two of LPB's sheets must agree | Invested amount, or capital plus accrued interest |
| One account, a line per project ([ADR](../decisions/2026-12-14-premiere-brique-one-account.md)) | A member holds dozens of loans; lines keep the detail without crowding the account list. Reverses decision 3 of #1045 | One account per loan (the first version) |
| A line costs its value, no gain | Value minus invested reads every repaid euro as a loss; the interest is already in the wallet's transactions | `provider_pnl_eur` = value − invested, as CORUM; the schedule's interest as the gain (a negative cost once it passes the capital still owed) |

## Gotchas / Pitfalls

- The service is `premiere-brique-auth`, not `lpb-auth`: `lbp-auth` is La Banque Postale.
- The reCAPTCHA score varies between attempts from the same address: a sign-in may need a retry later.
  The sidecar never retries on its own.
- LPB withholds CSG/CRDS and the income-tax advance on every interest payment: the wallet only ever
  keeps the net amount. The portfolio export holds gross figures only; the wallet export has the
  withholdings as their own operations.
- On the wallet page the export is a real form: it is submitted (`requestSubmit`), not clicked.
- The export link sits in a `max-md:visually-hidden` block: in Camoufox's window it can be 1 px, and
  Playwright refuses to click it. The sidecar dispatches the click event instead (rails-ujs handles it
  from the document).
- The session is read with `context.cookies()`, never `storage_state()`: once LPB has written to
  localStorage, `storage_state()` opens a throwaway page with `bypassServiceWorker`, which Camoufox's
  Firefox refuses while the context blocks service workers (`bricks-auth` met the same refusal).
- The browser is launched with the outbound proxy (`proxy_from_env`): the export download runs in
  Playwright's driver, outside the page, and would not follow `HTTPS_PROXY` otherwise.
- The cookie banner (Cookiebot) is not on the allowed hosts, so it never covers the form.
- LPB's own script follows the pushed export URL to download the file, as a navigation Firefox does
  not hand to the route handler. The request guard would close the browser on that off-list hop and
  fail the export at random (whichever of the page and the sidecar's download came first). A plain
  GET of the exact URL pushed over the page's socket is therefore logged, not an escape: the browser
  goes nowhere the sidecar is not going itself. Every URL LPB pushes is registered, compared by
  host, path and query (host case and an explicit `:443` aside), within the redirect cap; any other
  off-list hop still closes it. The context refuses downloads, so the page's own copy of the file is
  cancelled rather than saved in the container.
- The app's scripts come from a CloudFront distribution: `*.cloudfront.net` is allowed for passive
  script, stylesheet and image loads only.
- Picsou Desktop does not ship Camoufox sidecars, so `premiere-brique-auth` is Docker/Kubernetes only.

## Tests

- `backend-rs/tests/integration/connectors/premiere_brique.rs` — sign-in, the loans account and its
  lines and their cost, removal of the accounts per loan, a new subscription to a funded
  project, subscription becoming a loan,
  cancelled and unknown subscriptions, totals, expired session, refused reCAPTCHA,
  wallet transactions written gross and once, withholdings as taxes, every loan and its schedule
  stored and read through its account (another member gets 404), a loan a later read omits keeping only its
  paid instalments, unreadable details holding up nothing, the loans' and the wallet's history
  rebuilt (subscriptions, cancellations, a collection, repayments, a loss, a finished loan a later
  read omits), never over a point read live, nor when it misses today by more than a cent or the
  wallet is not reconciled, the days between two imports given their closing values, none after
  a refused import
- `backend-rs/src/connectors/premiere_brique/history.rs` (unit) — the loans account's curve and its checks
- `backend-rs/src/connectors/premiere_brique/portfolio.rs` (unit) — one line per project and product,
  its cost, tickers
- `backend-rs/src/connectors/premiere_brique/loans.rs` and `backend-rs/src/accounts/crowdfunding_loans.rs`
  (unit) — one loan per project and product, its schedule; remaining, gain, gain %, realized, late
- `backend-rs/src/connectors/premiere_brique/wallet.rs` (unit tests) — pairing withholdings with
  repayments, withholdings present or not, unsettled operations, the capital split
- `frontend/src/demo/premiere-brique.test.ts` — demo-mode endpoints
- `frontend/src/components/crowdfunding/CrowdfundingLoansSection.test.tsx` — positions, late flag, order,
  finished loans and their total, a loss, the gross note written once, the sheet opened from each
- `frontend/src/components/crowdfunding/UpcomingInstalmentsCard.test.tsx`, `LoanSheet.test.tsx`,
  `loan-capital.test.ts` — interest total, overdue, the sheet's figures and schedule, the capital curve
- `frontend/src/pages/accounts/AccountDetailPage.duplicateSections.test.tsx` — loans instead of the
  generic lines, the lines kept without loans, no flash while loading

- `services/premiere-brique-auth/test_export_parser.py` — balances, late loans, schedule check, ids,
  `.xlsx` limits, wallet text, on synthetic workbooks (`xlsx_fixture.py`)
- `services/premiere-brique-auth/test_main.py` — allowed hosts, request guard, export frame, endpoint
  status mapping
- `services/premiere-brique-auth/test_sidecar_auth.py` — shared sidecar-key contract
