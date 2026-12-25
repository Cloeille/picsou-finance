# Feature: Manual loans in a crowdfunding account

> Last updated: 2026-12-22

## Context

A crowdfunding platform Picsou has no connector for could only be a
`CROWDFUNDING` account with a value typed by hand: its loans, rates and schedules had nowhere to go.
A member now records each loan by hand in such an account; Picsou generates its schedule and the
member marks the instalments paid. Agreed scope: issue #1495.

## How it works

The loans go in the tables the connectors already fill (`crowdfunding_loan`,
`crowdfunding_instalment`, see the [ADR](../decisions/2026-12-14-crowdfunding-loans.md)) with
`provider = MANUAL`, so the loan list, a loan's sheet, the coming instalments and the monthly
repayments read them like any other loan. No migration: `provider` carries no CHECK.

- **Only in an account no connector imports into**: a `CROWDFUNDING` account that is manual, has
  never been synced and holds no imported loan. Its `provider` is the platform's name as the
  member typed it, not a connector: it is not checked. An import rewrites its account's
  lines and judges its loans `stale` by its last run, so the two never mix: the backend refuses a
  manual loan anywhere else (400), and refuses to edit, mark or delete an imported loan.
- **Terms → schedule** (`ledger::crowdfunding_schedule`): name, amount invested, annual rate in
  percent, start date, maturity, repayment (`BULLET`, `MONTHLY` or `MONTHLY_INTEREST`) and an optional platform bonus.
  - `BULLET`: one instalment at maturity, the capital plus simple interest from the start to the
    maturity, actual/365.
  - `MONTHLY`: a constant instalment (the standard annuity at the annual rate ÷ 12), one a month
    after the start, the last one at maturity (moved to it when the term is not whole months). The
    last instalment takes the capital left, so the capital always adds up to the amount invested.
    A term giving a single instalment is refused: it would read back as a bullet loan.
  - `MONTHLY_INTEREST` (most consumer-loan platforms): the interest on the whole capital
    every month (annual rate ÷ 12), on the same dates, and the capital with the last instalment.
  - The bonus is paid with the last instalment (`bonus_eur`), counted as interest as for any loan.
- **Paid on its due date, without being marked**: the platform pays on its own, so every read
  (`settle_manual`) counts an instalment due by today as paid on its due date, and a write keeps
  it so. The member marks nothing; default and write-off are not in v1, so a manual loan is never
  late.
- **Paid early, in order**: `PUT …/instalments/{number}` marks the first instalment still owed as
  paid ahead of its due date, or the last one paid early back to owed (one already due cannot
  be). The paid instalments are therefore always the first ones. Without a payment date it is
  dated the server's today (its clock, so a browser in another time zone never sends a date it
  refuses). A date in the future, before the loan's start or before the previous payment is
  refused.
- **Editing keeps what was paid**: `PUT …/loans/{loanId}` keeps the paid instalments as they are
  and regenerates the ones still owed from the new terms, on the capital the paid ones left, over
  the due dates after them. Terms the payments already passed are refused (400): an amount below
  the capital repaid, a maturity that leaves no instalment for the capital still owed, or a start
  that puts an instalment still owed on or before one already paid.
- **Capital repaid and `repaid`** follow from the paid instalments on every write. A manual loan
  is never stale (its account has no import). Default and write-off are not in v1.
- **Accrued interest** (`accruedInterestEur`, manual running loans only): simple interest on the
  capital still owed since the last paid instalment's due date (the start before any), up to today
  or the maturity, actual/365. Computed on read, never stored, and **never added to the account's
  value or its history**: the account's value stays the one the member types.
- A manual loan has no line in the account (`ticker` absent).

### Interface

- The account page offers **Add** beside the running loans, or a card to record the first loan,
  only where the backend accepts one: a manual `CROWDFUNDING` account (its platform name is no connector), never
  synced, whose loans are all `MANUAL` (`canRecordLoans` in `AccountDetailPage`). The account's
  lines, if the member typed any, stay in the holdings table.
- The loan's sheet shows the accrued interest under the interest, says it is not in the account's
  value, shows what fell due as paid, offers **Paid early** on the first instalment owed and
  **Undo early payment** on the last one paid before its due date, and has **Edit** and
  **Delete** at its foot. It sends no payment date: the server dates it.
- The edit form fills the bonus from the instalments (the loan's `bonusEur` counts paid ones only).

### Key files

- `backend-rs/src/ledger/crowdfunding_schedule.rs` — schedule generation (pure, unit tested)
- `backend-rs/src/ledger/crowdfunding_loans.rs` — `save_manual`, `delete_manual`, `has_imported`
- `backend-rs/src/accounts/crowdfunding_manual.rs` — the write routes, account checks, validation
- `backend-rs/src/accounts/crowdfunding_loans.rs` — the read side, `accrued_interest`
- `frontend/src/components/crowdfunding/ManualLoanDialog.tsx` — the terms form
- `frontend/src/components/crowdfunding/LoanSheet.tsx` — accrued interest, mark paid, edit, delete

### API

| Method | Route | Answer |
|--------|-------|--------|
| POST | `/api/accounts/{id}/loans` | 201, the loan's detail |
| PUT | `/api/accounts/{id}/loans/{loanId}` | 200, the loan's detail |
| DELETE | `/api/accounts/{id}/loans/{loanId}` | 204 |
| PUT | `/api/accounts/{id}/loans/{loanId}/instalments/{number}` `{paid, paidOn?}` | 200, the loan's detail |

Another member's account answers 404, as every account route does.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Reuse the connectors' tables with a `MANUAL` provider | One read side for every loan, no migration | A table of manual loans |
| Instalments paid strictly in order | An edit can regenerate "the ones after the paid ones" without guessing | Paying any instalment, then reconciling the schedule |
| Monthly rate = annual ÷ 12, bullet interest actual/365 | What platforms quote for an amortising loan; a bullet loan's interest depends on its length in days | One day-count for both |
| Accrued interest on read, outside the account's value | Agreed in #1495: the value stays what the member types | Adding it to the account's history |

## Gotchas / Pitfalls

- A generated instalment's status is `SCHEDULED` or `PAID`; `InstalmentRecord::is_scheduled`
  accepts `SCHEDULED` beside La Première Brique's `Programmée`.
- A manual loan's stored instalments and capital repaid lag behind until the next write: what is
  due is paid by `settle_manual` on every read (list, detail, upcoming, repayments) and before
  every write, never by a background job.
- The repayment type is not stored: one instalment reads as bullet; several with capital only in
  the last one as monthly interest; any other as monthly. This is a guess, not always right: a
  tiny monthly loan whose capital parts round to 0.00 reads as monthly interest, and an edit that
  keeps a paid annuity instalment before interest-only ones reads as monthly. An editor shows the
  guess as the member's choice and sends back the one the member confirms. Storing the type (a
  migration) would end the guess.
- Undoing an early payment after an edit leaves that instalment at the terms it was paid under
  until the next edit regenerates it: the repayment type is not stored, and reading it back from
  a schedule an edit has mixed would guess wrong. Storing it (a migration) would lift this.
- Every write locks the account first (`accounts::lock_or_throw`) and reads the loan inside the
  same transaction, so an edit and a payment never overwrite each other with a stale copy.
- A read takes the loans and their instalments in two queries, not one snapshot: a write by the
  same member in between can show a loan beside its next schedule for that one response. The
  interface refetches after its own writes; a snapshot (`Db::begin_read`) is kept for long reads
  such as the export, since on SQLite each one opens a reader of its own from four slots.
- A bonus still owed is never dropped by an edit. With no capital left but instalments still to
  come (the amount invested brought down to what was repaid, or capital parts rounded away) they
  stay at no capital and the last carries the bonus; with every instalment paid (a bonus raised on
  a repaid loan) the edit is refused, since no instalment is left to pay it.

## Tests

- `ledger::crowdfunding_schedule::tests` — bullet and monthly schedules, uneven terms, zero rate,
  bonus, edits after paid instalments, refused terms
- `tests/integration/accounts/crowdfunding_manual.rs` — create, accrued interest, mark paid in
  order, edit keeping the paid instalments, finished loan, delete, refused accounts, another
  member, validation; both engines
- `LoanSheet.test.tsx`, `CrowdfundingLoansSection.test.tsx` — the manual loan's actions, and none on
  an imported loan or in an imported account

## Links

- Related ADR: [Crowdfunding loans stored per account](../decisions/2026-12-14-crowdfunding-loans.md)
- Issue: #1495
