# ADR: Crowdfunding loans stored per account, read under `/api/accounts/{id}`

> Date: 2026-12-14
> Status: 🟡 Proposed

## Context

A La Première Brique account is one `CROWDFUNDING` account with a line per loan still owing capital
([ADR](2026-12-14-premiere-brique-one-account.md)). A line carries the capital still owed as its value and its cost,
no gain, and not what a lender reads a loan by: its rate, its status, its maturity, the interest it has paid and the
instalments still to come. A repaid loan has no line at all. The sidecar already reports all of it
on every import, finished loans and the whole schedule included; nothing kept it.

## Decision

Two tables, named for the account type rather than the platform: `crowdfunding_loan` (one row per
product and project key of an account, the line's identity, with a `provider` column) and
`crowdfunding_instalment` (its schedule, paid and scheduled). `provider` and `product` carry no
CHECK: the Rust enums `Provider` and `Product` validate them, and an unknown product leaves a read
unstored with a warning, so another platform or product is one variant, never a SQLite table
rebuild. `project_key` is a generic string, the platform's own key for the project (La Première
Brique: the project name's key; Bricks would use its `propertyId`). A loan needs no status, rate,
maturity or schedule: another platform may report none of them. A loan
belongs to its account (`account_id`, `ON DELETE CASCADE`), not to a member: the account already
scopes it to its member, and no query needs the member without the account. Each import upserts the
loans it read and rewrites their instalments; a loan a later read omits is kept with its paid
instalments only. The instalments are stored one per rank: the parts two subscriptions to one project
bring for a rank add up when their due date, status, payment date and extension agree, and stay
apart otherwise (a half-paid rank keeps what was paid). Only the
platform's figures are stored; the capital still owed, the interest received, the gain and the
realized amount are computed on read. LPB's export has no late status, so the import judges it:
a running loan is late when an instalment still scheduled is past due and the loan has gone into
extension, which reproduces the list of late loans LPB shows (checked loan by loan on a live
account, 37 of 37; LPB's status counter can differ from its own list). An instalment is overdue
only on a late loan, and never when it is zero (capitalised interest the platform does not ask
for, so never among the coming instalments either); a late loan's `lateSince` is its oldest
overdue instalment, or its first one in extension already due, never a date to come. Bonus and late-payment penalty count as interest: the
interest received is interest + bonus + penalty, the gain equals it, and the realized amount of
a repaid loan is the capital repaid + that interest − the amount invested.

The read API sits under the account, beside `/holdings` and `/realized-pnl`:
`GET /api/accounts/{id}/loans`, `/loans/{loanId}`, `/loans/repayments` (paid back by month) and
`/instalments/upcoming`. A loan there carries its `state` and the `ticker` of its line, so the
screen matches a loan to the account's holdings exactly, and `stale` when the last import did not
write it.

## Alternatives considered

### Routes under `/api/premiere-brique`

- **Pros**: next to the connector's other routes.
- **Cons**: a second platform's loans (Bricks) would need routes of their own for the same page;
  the account's ownership check would have to be redone by hand.

### Keyed by member, named `premiere_brique_loan`

- **Pros**: no account needed before the first loan is stored.
- **Cons**: removing the account or the connection would need code to clean up; a second platform
  would need tables of its own.

### Cumulative columns (interest received, gain)

- **Pros**: a cheaper read.
- **Cons**: two sources for one figure; the schedule is rewritten on every import anyway.

## Reasoning

The loan page and the positions table read one account at a time, whatever its platform, and the
account route already checks who may read it. Deriving the figures on read keeps the stored rows
exactly what the platform said.

## Trade-offs accepted

- With no loans account (nothing lent yet, or the member deleted it), no loan is stored. A member
  whose loans are all repaid still has the account (at 0), so their finished loans are stored.
- A soft-deleted account keeps its loans until it is purged; they are not readable meanwhile.
- A project LPB renames reads as a new loan (the key is the project name's), and the old row stays
  as last read; the read side marks it stale. LPB has not been seen renaming a funded project.
- A loan the platform stops listing stays as last read, its scheduled instalments dropped; a
  read that lists no loan at all leaves every stored loan as it was (an empty export, far more
  likely than a portfolio gone).

## Consequences

- `ledger/crowdfunding_loans.rs` stores, `accounts/crowdfunding_loans.rs` reads, and the
  La Première Brique import writes after its lines (`premiere_brique/loans.rs`).
- Another platform adds a `Provider` variant (and a `Product` one if needed) and writes through
  the same function.

## Bricks

Bricks (#1132, merged) can fill the same tables; its connector stays its author's, and nothing for
it is written here. As merged, it writes one `CROWDFUNDING` account per contract
(`bricks_property_<propertyId>`), and its sidecar answers per contract only `propertyId`, `name`,
`refunded` and `valueEur` (`investedCurrentValue`, the capital still invested). That is not enough
for a `crowdfunding_loan` row: a row needs the amount invested and the capital repaid, from which
the read side derives what is still owed. With them, a row per account would take a `Provider`
variant `Bricks`, the product as a `Product` variant, `project_key` = `propertyId` and `repaid` =
`refunded`. The sidecar would read them, and the rest of a loan, from the contract page it already
opens (`/investor/portfolio/properties/{id}`): the amount invested, the capital repaid, `cumulatedRevenues`
(interest received), `rentalDividends` (rate), `contractOverrunMonths` (late) and `pastRevenues`
(paid instalments with no capital). Bricks gives no future schedule: its loans would have no
scheduled instalment, hence no coming instalment and no `lateSince` from the schedule.
