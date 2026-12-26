# Feature: The snapshot contract (version 1)

> Last updated: 2026-12-24

> **Experimental.** Version 1 may still change from one release of Picsou to the next, with no
> transition period: see [Experimental](#experimental).

## Context

A snapshot is what a source read of a member's accounts, in one JSON document: accounts and
their positions. It is the document of the connectors that live outside this repository
(#1264): a member's own script pushes it, and an external connector will answer it. The format,
its checks and the reasons for both are settled here, once, for every sender
([ADR](../decisions/2026-12-22-snapshot-contract-v1.md)). The route that receives a snapshot and
writes it is the [push hook](snapshot-hook.md).

## How it works

```json
{
  "contractVersion": 1,
  "snapshotComplete": true,
  "accounts": [
    {
      "id": "portfolio",
      "name": "My Club portfolio",
      "type": "BROKERAGE",
      "currency": "EUR",
      "balance": "18450.00",
      "holdings": [
        { "id": "deal-2041", "name": "Acme Robotics (Series B)", "quantity": "120",
          "value": "12500.00", "pnl": "2500.00", "priceDate": "2026-09-30" },
        { "id": "deal-2188", "name": "Northwind Energy", "isin": "FR0019990001",
          "quantity": "50", "averageBuyIn": "100", "value": "5950.00" }
      ]
    },
    { "id": "wallet", "name": "My Club wallet", "type": "CHECKING", "currency": "EUR",
      "balance": "320.50",
      "transactions": [
        { "externalId": "op-98211", "date": "2026-11-03", "description": "Top-up by transfer",
          "amount": "5000.00", "type": "TRANSFER" },
        { "externalId": "op-98240", "date": "2026-11-04",
          "description": "Subscription Northwind Energy", "amount": "-5000.00",
          "type": "INVESTMENT" }
      ] }
  ]
}
```

A sender wraps it in an envelope of its own, which says who it is; the snapshot is the same
object in every envelope.

### The fields (version 1)

Every field added since revision 1 is optional, and says the revision it came with. A field
left out never blocks a write and never erases what Picsou holds: absent says "this snapshot
does not carry it". One exception: `holdings` is the whole list and replaces the last one, so a
position is what this snapshot says of it, unless its section says that a field left out is kept.

Amounts are decimal strings and nothing else (`"1234.56"`, `"-12"`: no `+`, space, exponent or
separator; below 10^12, at most 8 decimals), dates are ISO, and an account's amounts are in its
own `currency`. A field the table does not list is refused.

| Field | | Notes |
|---|---|---|
| `contractVersion` | required | `1` |
| `snapshotComplete` | required | `false` when the source could not read everything: nothing is written |
| `accounts[]` | required | at most 50 |
| account `id` | required | the source's own id, stable: 1 to 64 of `A-Z a-z 0-9 . _ -`, unique in the snapshot |
| account `name` | required | at most 100 characters |
| account `type` | required | `BROKERAGE`, `COMPTE_TITRES`, `PEA`, `ASSURANCE_VIE`, `PER`, `CRYPTO`, `CROWDFUNDING`, `EMPLOYEE_SAVINGS`, `CHECKING`, `SAVINGS`, `LIVRET_A`, `LDDS`, `LEP`, `LIVRET_JEUNE`, `PEL`, `CEL` or `OTHER` |
| account `currency` | required | `EUR`; another ISO 4217 code only on a type that holds no positions (see "Another currency") |
| account `balance` | required | not negative, except on `CHECKING` (an overdraft) |
| account `cash` | optional | uninvested cash, only with `holdings` and on a type that holds positions |
| account `openedAt` | optional | the day the account was opened, 1901 to today; kept only when the account has none, so a day the member typed, or one already known, stays |
| account `holdings[]` | see below | at most 2,000 |
| account `transactions[]` | optional | its operations, see [Operations](#operations) |
| account `history[]` | optional | its past days, see [Past days](#past-days-revision-3) (revision 3) |
| holding `id` | required | stable, unique in the account, same form as an account id |
| holding `name` | required | at most 255 characters |
| holding `isin`, `ticker` | optional | each instrument once per account; `ticker` is required on a `CRYPTO` account, which is priced by ticker alone |
| holding `quantity`, `value` | required | `value` is the source's own valuation of the position |
| holding `pnl` or `averageBuyIn` | optional | what the position cost, stated once: its gain (at most its `value`), or its average price per unit. Giving both is refused |
| holding `unitPrice`, `quoteCurrency`, `priceDate` | optional | the price the source shows, its currency, its date (1900 to 2100) |
| holding `wealthTier` | optional | where the line sits in the wealth pyramid: `SAFETY_NET`, `REAL_ESTATE`, `EQUITY`, `CRYPTO` or `ALTERNATIVE` (revision 4) |
| holding `sector`, `sectors[]`, `country`, `countries[]` | optional | where the line belongs, see [Sector and country](#sector-and-country-revision-4) (revision 4) |
| holding `logo`, `logoDark` | optional | the position's mark, see [Logos](#logos-revision-5) (revision 5) |

`holdings` absent and `holdings: []` are two things. The list is required on the types that hold
positions (`BROKERAGE`, `COMPTE_TITRES`, `PEA`, `ASSURANCE_VIE`, `PER`, `CRYPTO`) and allowed on
`CROWDFUNDING` and `EMPLOYEE_SAVINGS`; on the other types only the empty list is read. `[]` says the account holds
nothing any more and empties it. Absent says the snapshot carries no positions for the account:
it is then written with its balance alone, and refused if positions are stored for it, since a
new balance beside old positions would show a wrong total.

### Sector and country (revision 4)

A source that knows where a position belongs says it, in the codes the analysis already reads.
Each axis is stated once: as one key, or as a breakdown for a fund.

| Field | Notes |
|---|---|
| `sector` | `technology`, `communication_services`, `consumer_cyclical`, `consumer_defensive`, `healthcare`, `industrials`, `utilities`, `basic_materials`, `energy`, `financial_services`, `real_estate`, or `private_equity` for what sits outside the listed world |
| `country` | an ISO 3166-1 code in two capitals (`FR`; only the form is checked: the United Kingdom is `GB`), or `XU` for what sits outside the listed world |
| `sectors[]` | at most 20 of `{ "key": …, "weight": … }`: a key of `sector`, or `other`; each once |
| `countries[]` | at most 60 of `{ "key": …, "weight": … }`: a key of `country`, or `other`; each once |

A `weight` is a share in percent, above 0, at most 100, with at most 3 decimals. The weights of
a list add up to 101 at most (rounding). What they leave below 100 is read as the analysis reads
any fund: the named shares as they are, the rest as "other" above half, unplaced below.

```json
{ "id": "fund-12", "name": "Harbor Growth Fund II", "quantity": "10", "value": "5000.00",
  "wealthTier": "EQUITY",
  "sectors": [ { "key": "technology", "weight": "60" }, { "key": "healthcare", "weight": "40" } ],
  "country": "FR" }
```

Who wins, for each line:

1. the member's own classification, typed in the analysis: always, field by field;
2. on a position no market quotes (no `isin`, no `ticker`): what the source says. An axis left
   out is left as it is stored;
3. on a listed position: Picsou's own sources. What a source says of its sector and country is
   accepted and not written, and the answer counts it (`skippedListed`): that profile is one row
   for the instrument, read by every member who holds it, and a source writes nothing another
   member would see.

`wealthTier` is the line's own and is written for every position, listed or not; left out, the
line keeps the one it has, and the member's tier still wins. The sector and country breakdown counts the lines of the equity tier, on the
account types of that tier.

A write says what it did with the lines that came with a sector or a country, when there are
some: `classified: { "stored": 2, "skippedListed": 1 }`.

### Logos (revision 5)

A position may come with its mark, `logo`, and the same mark drawn for a dark background,
`logoDark` (only with `logo`). A logo is the bytes of a PNG in base64, never a URL: no browser
ever loads an image from a host a source chose.

The bytes are untrusted and end up served from Picsou's own origin, so they are read in this
order (`connectors::snapshot::logo::read`), and the first rule broken refuses the snapshot with
the field named:

1. the text decodes, as base64, to 48 KB at most;
2. the bytes start with the PNG signature. No other format is read: an SVG, which is a
   document that can carry script, never gets further;
3. the header says 32 to 256 pixels a side. It is read from the first bytes, before anything is
   inflated, so a small file that announces a huge image is refused on its header alone;
4. the image decodes, with what the decoder may allocate capped at 4 MB;
5. it is written again as a plain RGBA PNG, which is what is stored. Nothing of the file the
   source sent is kept: no text chunk, no colour profile, no second frame. An image so detailed
   that it passes 256 KB written this way is refused.

A snapshot carries at most 100 images, a dark one counted apart, and a body of 2 MB like any
other. Since a line sent without a logo keeps its own, a source with more sends them over several
snapshots, and need not send them again.

The stored PNG goes where the marks of shares and funds already are (`instrument_logo`, see
[holding-logos.md](./holding-logos.md)) and is served by the same route, as `image/png`. As for
a sector and a country, it is written for a position no market quotes, under the code that is
its account's own, and accepted without being written on a listed one, whose mark is Picsou's
own for every member. A logo sent again as it was is known as unchanged, so its address, and
the browser's copy, stay. Left out, the stored logo stays; `logoDark` left out stays too while
`logo` is the same, and goes with another `logo`, whose dark version it is not.

A write says what it did with the logos, when there are some:
`logos: { "stored": 1, "unchanged": 0, "skippedListed": 0 }`.

### Operations

`transactions` is read on `CHECKING` and `SAVINGS` accounts and on the regulated savings books
(`LIVRET_A`, `LDDS`, `LEP`, `LIVRET_JEUNE`, `PEL`, `CEL`), the posted operations of the cash a
source holds, and, since revision 2, on the accounts that hold positions: their trades, what
their positions paid or cost, and the cash paid in or taken out (at most 5,000 an account). Absent says the snapshot carries none; a snapshot never removes an
operation.

| Field | | Notes |
|---|---|---|
| `externalId` | required | the source's own id, stable: 1 to 96 printable ASCII characters without spaces, unique in the account |
| `date` | required | 1900 to 2100 |
| `description` | required | at most 255 characters |
| `amount` | required | signed and not zero: money leaving the account is negative, whatever the type |
| `type` | required | one of the seven below on a cash account; on an account that holds positions, `BUY`, `SELL`, `DIVIDEND`, `INTEREST`, `TAX`, `FEE` or `TRANSFER` (see "On an account that holds positions") |
| `counterparty` | optional | at most 255 characters |

| `type` | What it is | How it counts |
|---|---|---|
| `TRANSFER` | money moving between two accounts of the member | filed as an internal transfer, and paired with its other leg when that account is known |
| `INVESTMENT` | cash going to, or coming back from, a position of the same source: a subscription, the capital of a loan | filed as an internal transfer, out of the budget, never paired: no account has the other leg |
| `INTEREST`, `DIVIDEND` | what a position paid | capital income |
| `TAX` | a withholding | a tax, counted as spending |
| `FEE` | what the source charges | a fee; the member's rules file it |
| `OTHER` | anything else | the member's rules decide |

The type is required so that `OTHER` is a choice, not an omission. `TAX`, `FEE` and `INTEREST`
take either sign: a refund or a cancellation is the same type with the other sign. A repayment
that mixes capital and interest is two operations, each with its own `externalId`:

```json
{ "externalId": "rep-41-capital", "date": "2026-12-01", "description": "Repayment Villa des Pins (capital)",
  "amount": "200.00", "type": "INVESTMENT" },
{ "externalId": "rep-41-interest", "date": "2026-12-01", "description": "Repayment Villa des Pins (interest)",
  "amount": "52.50", "type": "INTEREST" }
```

The source knows the split; a receiver does not guess it.

### Trades (revision 2)

An account that holds positions lists what it bought and sold, as `BUY` and `SELL` operations.
A cash account reads no trade.

| Field | | Notes |
|---|---|---|
| `holdingId` | required | the id the position has, or had, in `holdings` |
| `quantity` | required | the units traded, above zero: the type says which way |
| `unitPrice` | required | per unit, in the account's currency, fees left out |
| `fees` | optional | what the trade cost on top, already counted in `amount` |
| `isin`, `ticker`, `name` | optional | what the instrument is, for a position `holdings` no longer lists |

```json
{ "externalId": "ord-7001", "date": "2026-11-05", "description": "Buy Northwind Energy",
  "amount": "-5010.00", "type": "BUY", "holdingId": "deal-2188", "quantity": "50",
  "unitPrice": "100", "fees": "10" }
```

`amount` stays the cash that moved: negative on a `BUY`, positive on a `SELL`. Only its sign is
checked against the type, since taxes and rounding stand between it and quantity times price.

A trade is filed under the line its position is stored as. When `holdings` lists `holdingId`,
that position says what the instrument is, and an `isin` or a `ticker` on the trade must be the
position's own. A position sold out is no longer listed: **name the instrument on every order**, by
the `ticker` the position had, else its `isin`. The order is stored by the same rule as a position
(its `ticker`, else its `isin`, else the `UNLISTED-…` code of that id in that account). An order
without a `ticker` joins the line another one, sent again without it for the same `holdingId`, is
already stored under. Failing that, it takes the `ticker`, else the `isin`, the others give, unless
two of them differ or operations not sent again are under its own. Alone, an order already stored keeps its line, as it keeps its `fees`,
and a new one gets the `UNLISTED-…` code, apart from the purchases. The name is kept on the operation up to 100 characters.

Trades change no position. The lines of an account are the `holdings` of its last snapshot,
never a sum of its trades: a list of trades that starts halfway leaves the lines right. What
reads the trades is the realised gain of the account, which is as complete as the list a source
gives.

### On an account that holds positions (revision 2)

Beside its trades, an account that holds positions lists what its positions paid or cost and
the cash that came in or went out. Everything a source sends counts, and counts as the same
operation read by a built-in broker connector does:

| `type` | What it is | How it counts |
|---|---|---|
| `DIVIDEND`, `INTEREST` | what a position paid: a dividend, a coupon, a distribution | capital income, in the budget; a dividend shows among the dividends received |
| `TAX` | a withholding, a tax on a trade | a tax; out of the budget on a securities account, where it is paid from what is invested |
| `FEE` | custody, management | a fee; out of the budget on a securities account |
| `TRANSFER` | cash paid in from, or taken out to, another account of the member | an internal transfer, paired with its other leg when that account is known |

A securities account is a `BROKERAGE`, `COMPTE_TITRES`, `PEA`, `ASSURANCE_VIE`, `PER` or
`CRYPTO` account. On a `CROWDFUNDING` or an `EMPLOYEE_SAVINGS` account a tax or a fee counts as
on a cash account: as spending. When a source
changes the type of an account, those already booked follow it; a cash account's own are left as they are.

`DIVIDEND`, `INTEREST`, `TAX` and `FEE` may say which position paid or was charged:

| Field | | Notes |
|---|---|---|
| `holdingId` | optional | the id the position has, or had, in `holdings` |
| `isin`, `ticker`, `name` | optional, with `holdingId` | what the instrument is, for a position `holdings` no longer lists |

```json
{ "externalId": "div-9001", "date": "2026-11-20", "description": "Dividend Northwind Energy",
  "amount": "100.00", "type": "DIVIDEND", "holdingId": "deal-2188" }
```

The operation is then filed under the line of that position, by the rule of a trade. Without
`holdingId` it is filed under no line, and a line Picsou recognises by itself for a dividend
stays. Sent again without the `holdingId` it once had, the line it was filed under stays too:
absent never erases. `quantity`, `unitPrice` and `fees` are a trade's, and refused here. A
`TRANSFER` names no position.

None of these operations changes a position or the balance: both are the snapshot's own.
`INVESTMENT` and `OTHER` are not read on an account that holds positions: cash that becomes a
position is a `BUY` there, and an operation the source cannot name has no way to count that
is right on a securities account. Both are refused on `type` (422).

An operation is known by its `externalId`. Sent again as it was, nothing changes. Sent again
with another date, amount, description, counterparty or type, it is corrected in place: the
source is the authority on its own operation, and it is never booked twice (a
`counterparty` left out keeps the one stored). What the member set
by hand stays (a category, a merchant), and an operation a peer loan is built on keeps its
figures. A write says what it did with each account's operations: `created`, `updated`,
`unchanged`, `skippedLinked`.

### Past days (revision 3)

`history` gives what an account was worth at the end of past days, at most 4,000 of them: the
curve before the first snapshot, or the days a source was not read.

| Field | | Notes |
|---|---|---|
| `date` | required | a day before today, once per account |
| `balance` | required | what the account was worth at the end of that day, by the rule of the account's `balance` |
| `invested` | optional | what its content had cost by then; negative only on an overdrawn `CHECKING` day |

```json
"history": [
  { "date": "2018-01-01", "balance": "1000.00", "invested": "1000.00" },
  { "date": "2018-02-01", "balance": "1100.00" }
]
```

The point of today is never in `history`: it is the snapshot's `balance`. For each day given:

- no point is stored: one is created. Without `invested`, the day costs what it is worth, so it
  shows a gain of 0 rather than one nobody stated;
- a point Picsou worked out is stored (a sync, the daily job, a value carried forward): it is
  corrected. Without `invested`, the cost the day already has is kept, unless it was the balance
  itself, which says it was unknown: it follows the new balance;
- a statement the member typed is stored: it is left as it is, and counted.

A write says what it did with each account's days: `created`, `updated`, `unchanged`,
`skippedManual`. Only the days of the accounts the source owns are ever read or written, and no
day is ever removed.

### Another currency

An account that is a balance alone may be in another currency than the euro: a pocket in
dollars at a bank, a savings account in pounds. Its `balance` is in its own `currency`, an
ISO 4217 code in capitals that Picsou knows (`USD`, `GBP`; not a metal such as `XAU`). The
account is stored in that currency with the amount as given, as a bank account in dollars read
by a built-in connector, and the day's point on its curve is its worth in euros at the day's
rate. When no rate is known, the balance is saved and no point is drawn: the next snapshot, or
the daily job, draws it.

Everything else a snapshot writes is stored in euros, and this version converts none of it.
In another currency than the euro:

- an account whose type holds positions is refused on `currency` (422);
- `transactions` and `history` are refused, each by its name (422).

A source that reads such an account converts it itself and sends it in `EUR`, or sends its
balance alone under a type that holds none (`OTHER`).

### The checks

`connectors::snapshot::validate` checks the document alone, the same way whoever sends it, and
gives back the only value a write accepts (`Checked`):

1. Every field that breaks a rule is reported at once, by its path (`snapshot.accounts[0].holdings[2].value`).
2. Then `snapshotComplete: false` refuses the whole snapshot (`PORTFOLIO_INCOMPLETE`): the source
   said its read was partial.
3. Then each account that holds positions must add up: the values of its `holdings` plus its
   `cash` make its `balance`, to a cent a position and never more than 1.00 over the account.
   Otherwise the snapshot is refused the same way.

It also works out what each account cost, for the balance point a write records: `cash` plus the
cost of each position (`value - pnl`, or `averageBuyIn × quantity`). As soon as one position
gives neither, and for an account without positions, it is the balance itself: the account then
shows a gain of 0 until the source gives the missing cost, never a gain it cannot prove. The
valuation computes the same figure from stored positions, so a day with a snapshot and a day
without agree.

A position is stored under its `ticker`, else its `isin`, else a code derived from its member, its
account's key and its id (`UNLISTED-…`) that no price source is ever asked for: the same from one
snapshot to the next whatever the names, and never shared with another account or another member. A
`ticker` that starts with `UNLISTED-` is refused. That code is Picsou's
own key: the app keeps it as the line's key and never prints it (`frontend/src/lib/line-code.ts`),
so such a line shows its name alone, while an ISIN or a ticker a source gave is shown as before.
The account workbook, the data export and the tools an assistant reads keep it, as the key their
rows are joined by: hiding it there would leave two unlisted lines of the same name with nothing
to tell them apart.

### Who sends it

A sender outside Picsou is named by `ExternalSource`: a `source` id (2 to 24 lowercase letters,
digits or dashes), which makes the stored key of each account, `ext_<source>_<account id>`, and
a `provider`, the name shown on the accounts. A `provider` that is the name of a built-in
connector is refused, whatever its case or its blanks: built-in code still finds accounts by that
name. So is one with a character that is not seen (a soft hyphen, a zero-width space, a mark that
turns the text around); what joins an emoji or the letters of a script is accepted.

### Versions

`contractVersion` is required. A change that would break a sender raises it. A field or a value
added within a version raises `revision` (`connectors::snapshot::REVISION`), which a receiver
tells its senders: one that has seen revision N may use every field listed here up to N, and
one that sends a newer field to an older Picsou gets the 422 that names it.

### Experimental

Version 1 is experimental for a few releases, so that what the first real connectors need can
still change it. As long as this section is here:

- the contract may change between two releases of Picsou with **no transition period**: a
  field, a value, a check, an answer or a call of a connector can be renamed, removed or made
  stricter, and `contractVersion` stays 1;
- each change is listed in the changelog of its release, and nowhere else: no release reads
  both the old form and the new one;
- a sender is tested against the Picsou it runs beside, and its author reads the changelog
  before upgrading. A snapshot the new release refuses writes nothing, so the accounts stay
  as the last accepted snapshot left them until the sender is updated;
- the hook's answer carries `"experimental": true`.

The mention is lifted by a release's changelog. From that release on the rules of
[Versions](#versions) hold in full: a change that would break a sender raises `contractVersion`.

### Key files

- `backend-rs/src/connectors/snapshot/model.rs`: the document, declared with `strict_body!`.
- `backend-rs/src/connectors/snapshot/validate.rs`: the rules on the document alone.
- `backend-rs/src/connectors/snapshot/source.rs`: `ExternalSource` and `Target`, whose accounts
  a snapshot may write.
- `backend-rs/src/connectors/snapshot/operations.rs`: the write of an account's operations.
- `backend-rs/src/connectors/snapshot/history.rs`: the write of an account's past days.
- `backend-rs/src/connectors/snapshot/classification.rs`: the sector and country of the lines
  no market quotes, into `security_profile` and its slices.
- `backend-rs/src/connectors/snapshot/logo.rs`: reading a logo a source sends (`read`), and the
  write of the logos of the lines no market quotes, into `instrument_logo`.
- `backend-rs/src/ledger/providers.rs`: `UNLISTED_LINE_PREFIX` in `is_fund_code`, and
  `is_built_in_name`.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Unknown fields refused | A snapshot is a write: a field read as nothing is data lost without a word. Refusing can be relaxed later, ignoring cannot be tightened | Ignoring them, the rule of the other request bodies |
| The currency on the account | A wallet in euros and a pocket in pounds come in one reading | One currency for the snapshot |
| `holdings` absent is not `[]` | A source that could not read the positions of one account must not empty it | Defaulting to an empty list |
| One generic rule for an unlisted position (`UNLISTED-` in `is_fund_code`) | A source is not known to the code, so a list of sources never priced cannot grow with each one | Adding each source to `NEVER_MARKET_PRICED` |
| A cost stated once per position, none for the account | Two figures for one cost can disagree, and the valuation recomputes the account's cost from its positions every day | `invested` on the account, as #1264 first drafted |
| A `provider` equal to a built-in connector's name is refused | Syncs and the valuation still find accounts by that name: the account would be valued, synced or closed as one of theirs | Trusting the sender |

## Gotchas / Pitfalls

- `loans` is a section the contract names but this version does not read: sending it is
  refused, never dropped in silence.
- When a corrected operation was one leg of an internal transfer, its other leg, on another
  account, goes back to the member's rules, and pairing runs again, over the last 90 days and
  what the snapshot booked; older, the two legs wait for a recategorization. With no single candidate for
  that other leg (none, several of the same amount within three days, or another transfer that
  close to it that may be its pair), nothing is changed and
  a warning is logged: the member files the row left as a transfer by hand. The same goes for a leg
  that changed while the snapshot was freeing it, and for a row entered by hand. A leg its own source
  sent as a `TRANSFER` stays one.
- No past day of an account's balance curve is drawn from its operations, whatever its `provider`
  label (`no_sweep_draws_the_past_of_a_pushed_account`): the balance a
  snapshot states makes the day's point, and correcting an operation rewrites no earlier point.
  A source that knows its past states it in `history`.
- A past day is corrected whoever worked it out, since nothing stored tells a value read live
  from one carried forward: a source that sends `history` is taken as the authority on every
  day it names. It should name only the days it knows.
- A currency Picsou finds no rate for leaves the account without a point on its curve, and its
  balance counts unconverted in the totals until a rate is known, as for any account in that
  currency.
- The way an operation was paid (card, direct debit, cheque) is not in this version; it is
  another dimension than the type, and can come as an optional field.
- The list of built-in names (`BUILT_IN_NAMES`) is kept by hand; a unit test fails when a
  sidecar bank or a valuation list names a provider it lacks.
- A `ticker` is trusted as a market symbol: a made-up one that happens to be quoted would be
  priced by the market. Leave it out for a position no market knows. On a `CRYPTO` account a
  position must give one.
- Every struct of the document goes through `strict_body!`: a nested type with a plain derive
  would ignore unknown fields again.

## Tests

Unit tests, in the files they test:
- `connectors/snapshot/validate.rs`: each rule of an account and of a position names the field
  that breaks it; one instrument per account and the caps; the tolerance (a cent a position, one
  unit an account); the derived cost, and the balance when a cost is missing; the savings books
  and the opening day; another currency on a balance alone.
- `connectors/snapshot/model.rs`: the form of an amount; the stored ticker, and the code of an
  unlisted position (its own, stable, never shared with another account).
- `connectors/snapshot/source.rs`: the prefix of an external source, and the names it cannot take.
- `connectors/snapshot/logo.rs`: a PNG stored written again, another type, a truncated file, a
  side too large or too small, a decompression bomb refused on its header.

Through the hook (`backend-rs/tests/integration/mcp/snapshot_operations.rs`):
- `operations_are_booked_once_and_each_type_counts_as_it_says`.
- `an_operation_sent_again_with_other_figures_is_corrected_in_place`: a category chosen by hand
  stays, an automatic one follows the type.
- `a_category_filed_by_hand_while_a_snapshot_corrects_the_row_is_kept`: the member files a row
  the snapshot has already read.
- `an_operation_a_peer_loan_is_built_on_keeps_its_figures`,
  `an_operation_linked_to_a_peer_loan_while_a_snapshot_arrives_keeps_its_figures`,
  `a_repayment_that_has_not_written_the_operation_does_not_hold_the_snapshot`.
- `a_transfer_that_moves_frees_its_other_leg_and_pairs_again_when_it_matches`,
  `a_leg_edited_while_a_snapshot_frees_it_keeps_the_edit`,
  `a_leg_that_changed_while_a_snapshot_frees_it_is_left_alone`,
  `a_corrected_transfer_leaves_the_leg_of_another_row_of_its_account_alone`,
  `a_corrected_transfer_leaves_a_hand_entered_row_as_the_member_filed_it`.
- `an_old_copy_of_a_paypal_purchase_stays_out_of_the_budget_when_its_amount_is_corrected`.
- `operations_need_their_own_scope`, `an_operation_outside_the_contract_names_its_field`.
- `a_trade_is_filed_under_its_position_and_changes_no_line`: the position's key and name, a
  position sold out filed under its own code, the lines left as the snapshot gave them, a trade
  sent again corrected in place.
- `an_order_that_names_no_instrument_joins_the_one_that_does`: once the position is sold out, and
  nothing changes when the same orders are sent again.
- `a_merchant_chosen_by_hand_survives_a_type_corrected_twice`.
- `a_trade_outside_the_contract_names_its_field`.
- One test per type read on an account that holds positions:
  `a_dividend_of_a_position_is_income_filed_under_its_line` (named after the fact, then left
  unnamed: the line stays), `an_interest_of_a_position_is_income_even_once_the_position_is_gone`,
  `a_tax_of_a_securities_account_is_no_spending_of_the_household` (and spending on a
  crowdfunding account), `a_fee_of_a_securities_account_is_no_spending_of_the_household`,
  `a_tax_and_a_fee_follow_the_type_of_their_account`, `a_fee_left_out_of_a_cash_account_stays_out`,
  `cash_paid_into_an_account_that_holds_positions_is_a_transfer`.
- `what_a_position_paid_outside_the_contract_names_its_field`.

Through the hook (`backend-rs/tests/integration/mcp/snapshot_history.rs`):
- `past_days_fill_the_curve_and_correct_only_what_picsou_worked_out`: a day created, a derived
  point corrected with its cost kept, a typed statement left alone, another connector's account
  untouched, and nothing erased when `history` is left out.
- `a_past_day_outside_the_contract_names_its_field_and_nothing_is_written`: today and after.

Through the hook (`backend-rs/tests/integration/mcp/snapshot_currency.rs`):
- `a_balance_in_dollars_is_kept_in_dollars_and_its_point_is_drawn_in_euros`: and the account
  follows when the source gives it in euros again.
- `a_balance_in_dollars_without_a_rate_is_saved_without_a_point`.
- `the_rate_of_a_balance_in_dollars_is_asked_before_the_writer_opens`.
- `what_is_stored_in_euros_is_refused_by_name_in_another_currency`: positions, operations, past
  days, and a code that is no currency.

Through the hook (`backend-rs/tests/integration/mcp/snapshot_lines.rs`):
- `a_line_no_market_quotes_takes_what_its_source_says_and_a_listed_one_does_not`: the sector, the
  breakdown by country and the tier under the line's own code, nothing for the listed line, the
  member's own classification first, and nothing erased by what is left out.
- `what_a_line_says_outside_the_contract_names_its_field`.

Through the hook (`backend-rs/tests/integration/mcp/snapshot_logos.rs`):
- `a_line_no_market_quotes_takes_the_logo_its_source_sends_and_a_listed_one_does_not`: stored
  written again, served as a PNG, kept when left out, known as unchanged when sent again.
- `a_logo_that_is_not_a_small_png_names_its_field`.

## Links

- Related ADR: [The snapshot contract, version 1](../decisions/2026-12-22-snapshot-contract-v1.md)
- Issue: #1264
