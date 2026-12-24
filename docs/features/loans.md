# Feature: Loan accounts (LOAN type)

> Last updated: 2026-12-22

## Sign convention

**LOAN balances are stored POSITIVE** (`account.current_balance`, `balance_snapshot.balance`)
and negated only at aggregation time:

- `AccountService.liveBalanceEur(account)` returns the remaining capital as a **positive**
  value for LOAN accounts (`LoanAmortizationService.computeRemainingBalance` returns positive;
  the fallback to the stored balance is positive too).
- `AccountService.signedLiveBalanceEur(account)` is the single helper for net-worth-style
  summations: it negates LOAN balances and passes every other type through. Any new code that
  sums balances across account types MUST use it — reviewers should reject new unsigned
  `liveBalanceEur` sums.
- Negation sites: `DashboardService` and `HistoryService` (inline LOAN branches, kept until
  plan 005), `FamilyViewService` and `GoalService` (via `signedLiveBalanceEur`).
- The Finary API sync (`FinaryApiSyncService.toLoanAccountDto`) stores the outstanding amount
  positive. It briefly stored it negative — migration `V52__fix_negative_loan_balances.sql`
  repaired the corrupted rows and snapshots (existing users saw their net worth *drop to the
  correct value*: the data was wrong before, not after).

## Context

`LOAN` accounts represent debts (mortgage, consumer loan, etc.). Until this feature, a LOAN
account only exposed a static balance and a lender name. Users wanted a Finary-style detail
view: monthly payment broken down into capital / interest / insurance, paid vs remaining
installments, end date, total cost summary, an amortization curve, and a balance that decreases
month after month automatically.

All required values can be derived from a small set of persisted fields (the `Debt` table) using
the standard French amortization formula. The schedule itself is **never persisted** — it is
recomputed on the fly from the borrowed amount, interest rate, optional monthly payment, and
start/end dates. See ADR
[2026-04-26-loan-amortization-on-the-fly.md](../decisions/2026-04-26-loan-amortization-on-the-fly.md).

## How it works

A `LOAN` account is paired 1:1 with a `Debt` row that holds the loan parameters. Two endpoints
are involved:

1. `PUT /api/accounts/{id}/debt` (already existed) — saves the loan parameters
2. `GET /api/accounts/{id}/loan-summary` (new) — returns the full computed schedule + summary

The daily snapshot job (`SchedulerService.dailySnapshots`) calls
`AccountService.liveBalanceEur(account)`, which for LOAN accounts is now branched to compute the
remaining capital from the formula. As a result, the historical balance chart shows the natural
"décote" — the balance steps down each month as installments are paid.

The loan form creates the account with the typed balance, then saves the schedule: `PUT /debt` on a
manual loan brings the day's DERIVED point to the remaining capital
(`valuation::refresh_today_point`), in the same transaction. A synced loan keeps the bank's figure,
and terms that never repay, whose capital outgrows a stored balance, leave the point as it was.

**The days before the loan was added (#1490).** The daily job only writes from the day the account
exists. A scheduled loan is also carried back to its start date (`ledger/purchase_history.rs`):
one DERIVED point at `start_date` with `borrowedAmount`, then one per instalment date with the
schedule's remaining capital. History is read by changes, so a point per instalment is enough: a
property's or a loan's last point before the displayed window seeds it (`history_changes`), as any
account's does, so a purchase older than the window still counts in it.

- **Only before the account's own history.** The points stop before its first other point (a typed
  statement, the creation-day or daily snapshot, a synced day, a history rebuilt from transactions
  or imported: Finary and HomeBank write days before the account's creation) and before today: after
  a typed statement the curve holds its figure until the next point, not the schedule. A
  rebuild that leaves a manual loan no earlier point gets the schedule up to today.
- **Never without its property.** A loan linked (`linked_account_id`) to a property that has no
  purchase date or price is not carried back, however it is redrawn: alone, the debt would weigh on
  days the property is missing from. Saving the property redraws its loans, so filling the date in
  draws them and clearing it removes their points. So does turning the financed account into a
  property, or back. A loan with no linked property is not concerned.
- **Not a saving.** Savings goals skip the carried-back points (`wealth/goals/progress.rs`): the
  step from the purchase price to the first real value is no month's contribution.
- **Redrawn wherever they could change.** `purchase_history::refresh` reloads the terms and redraws
  the points after saving the loan form (`PUT /debt`), after a BPCE sync writes the terms, after a
  manual loan's rebuild from transactions (`manual_ledger::reconstruct_snapshots_from_db`, which
  replaces every DERIVED row) and after a Finary import rebuilds a mapped loan. The result does not
  depend on whether the terms or the transactions came first, and a deleted transaction gives its
  days back to the schedule.
- **Accounts saved before this existed.** The daily job carries back each property and loan that has
  no carried-back point (`purchase_history::fill_missing`), and leaves the others to the redraws
  above, so a foreign currency's past is not converted again every day.
- **Never anyone else's row.** The points are marked `balance_snapshot.carried_back` (V177/V24);
  only marked DERIVED rows are ever deleted. A day a sync writes in place (`snapshots::upsert`)
  loses the mark and is kept; a statement typed over a carried-back day stays MANUAL. The forms
  of the account, the loan and the property, a typed statement and a manual transaction lock the
  account and read it under that lock (`accounts::lock_or_throw`), then write its days, debt or
  property: of two at once on one account, the second waits for the first, sees its figures, and
  neither blocks the other for good. The first save of a loan or a property and
  an estimate first take the member's row (`members::lock_shared`), as the row they insert does. An
  estimate and a ledger rebuild take the lock before they write (`accounts::lock`); a rebuild keeps
  the balance its caller computed, so a caller that has not locked the account can pass a stale one,
  as the CSV, HomeBank and Actual imports still can.
- **Account changes.** Changing the account's type or currency deletes its carried-back points
  (before a take-over could turn them into statements), then redraws them for what the account is
  now: none for another type, none until the next redraw if the new currency has no rate yet. When a
  sync sets another type back, the daily job deletes them.
- The points are converted at today's rate of the account's currency, as a rebuild converts, to 8
  decimals. When a point is due and no rate is known, a redraw only deletes the old ones, which may
  come from another date, schedule or currency; so does a schedule that grows past what a balance
  can hold. A loan without a schedule carries nothing back.
  Ownership shares apply when the history is read.

### Key files

- `backend-rs/src/ledger/loans.rs` — entity (now includes `insuranceMonthly`, `fileFees`)
- `backend-rs/src/ledger/loans.rs` — formula + records
  (`LoanInstallment`, `LoanSummary`, `LoanScheduleResponse`)
- `AccountService.java`
  - `liveBalanceEur` — branched for LOAN to return the (positive) remaining capital
  - `signedLiveBalanceEur` — applies the liability sign (LOAN → negative) for net-worth sums
  - `getLoanSummary(id, memberId)` — loads the Debt, validates type, delegates to amortization service
- `backend-rs/src/accounts/service.rs` — `GET /accounts/{id}/loan-summary`
- `backend-rs/migrations/V27__loan_extra_fields.sql` — adds `insurance_monthly`, `file_fees`
- `frontend/src/pages/accounts/account-facts.ts` (`loanFacts`) — the loan page's summary: what is
  still owed, in plain ink, then the monthly payment and the interest in it, the end date and the
  payments left, the cost still to pay (interest and insurance not yet paid) and the capital
  repaid. From the schedule's summary, so a co-owned loan reads the member's share and says so
- `frontend/src/components/loan/LoanDetailSection.tsx` — under the summary, the schedule (the
  capital left from the first installment to the last, `ValueChart` with a "Today" marker whose
  label stays inside the card) and "The loan": amount borrowed, rate as the bank writes it, start,
  term in years and months, interest, insurance and fees when there are any, their sum only when
  it adds two, what has been paid, and the account the loan is tied to, named "Property financed"
  or "Paid from" by its type. The old page showed the remaining capital twice, once large and
  red, and nested three cards in a fourth
- `frontend/src/components/shared/AccountForm.tsx` — extended form for LOAN
- `frontend/src/pages/accounts/AccountDetailPage.tsx` — replaces holdings/transactions with the loan section

### Flow

```
User opens /accounts/{id}  (account.type === 'LOAN')
   │
   ▼
useLoanSummary(id)  ─▶  GET /api/accounts/{id}/loan-summary
                              │
                              ▼
                       AccountService.getLoanSummary
                              │
                              ▼
                  LoanAmortizationService.compute(debt, today)
                              │
                              ▼
              { summary, schedule[]: every installment }
                              │
                              ▼
   AccountsSummaryCard (loanFacts) ─▶ LoanDetailSection ─▶ schedule curve · terms


Daily 08:05 cron
   │
   ▼
SchedulerService.dailySnapshots
   │
   ▼
AccountService.liveBalanceEur(account=LOAN)
   │
   ▼
LoanAmortizationService.computeRemainingBalance(debt, today)  → positive BigDecimal
   │
   ▼
BalanceSnapshot persisted  →  historical balance chart steps down monthly
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Compute schedule on demand | Source of truth = a few `Debt` fields; the schedule itself is large and rarely viewed | Persist the schedule as `loan_installment` rows |
| Branch `liveBalanceEur` for LOAN | Reuses the existing daily snapshot pipeline → free monthly "décote" | New scheduler dedicated to loan recomputation |
| Pass the user-entered interest rate as a percentage from the UI, decimal in DB | Mirrors how Finary asks for it ("1.5 %") | Decimal everywhere — confusing in the form |
| BigDecimal w/ `MathContext.DECIMAL64` + scale 2 | Matches the rest of the monetary code (no IEEE drift) | `double` — accumulates rounding error over 240+ installments |

## Gotchas / Pitfalls

- **`GET /api/accounts/{id}/loan-summary` weighs money fields by the viewer's ownership share.**
  Co-owners can read the endpoint (`access::require_readable`) and `LoanScheduleResponse::weigh`
  scales every monetary figure in both `summary` and `schedule` (installment, capital, interest,
  insurance, remaining balance, fees and totals) via `access::weigh` rounded to 2 decimal places
  (`HALF_UP`), while keeping installment counts, dates and `capitalRepaidPct` unchanged. Each
  field is weighed on its own, as the dashboard and real-estate summaries do, so weighed parts
  can differ from a weighed total by 0.01. A 100%
  share returns the computed schedule unmodified; a 0%-share owner still reads `200` with zeroed
  money amounts and intact progress metadata. Changing the split via `useUpdateOwnership`
  invalidates `['loan-summary', id]` so the loan detail cards refresh immediately.
- **A computed monthly payment includes the insurance.** `monthlyPayment` is the whole installment; the schedule subtracts `insuranceMonthly` from it before amortising. A user-entered payment already includes the insurance, a computed annuity does not, so `LoanAmortizationService` adds it when it computes the payment itself. Before that, every installment under-amortised the capital by the insurance and the last installment absorbed the shortfall. `resolveMonthlyPayment` follows the same rule, so the dashboard's liabilities card and the XLSX export's monthly total show the same installment as the loan page.
- **A `Debt` without a start and an end date has no schedule.** `computeRemainingBalance` then answers the borrowed amount, not what is owed, so `AccountService.valuation` and `RealEstateSummaryService` check `LoanAmortizationService.hasSchedule` first and fall back to the balance stored on the loan account.
- **Multi-currency loans compute in native currency and convert once to EUR.** `Debt` fields (`borrowedAmount`, `monthlyPayment`, `insuranceMonthly`, `fileFees`) and `account.current_balance` are stored in the loan account's currency (e.g., `USD`, `CHF`, `GBP`). `valuation::valuation` and `valuation::valuation_from_batch` compute any scheduled remaining capital in native currency first, then convert both `live_eur` and `invested_eur` via `PriceRead::to_eur` (so initial and daily balance snapshots persist EUR values). `PriceNeeds::account` / `PriceNeeds::of` include the loan account's currency so FX rates are prefetched before opening write transactions. On the dashboard, `monthlyPayment` and `totalMonthlyPayment` are converted to EUR before share weighting, while `percentPaid` is computed directly in native currency (`(borrowedAmount - remainingNative) / borrowedAmount`) so FX rates cannot skew repayment progress.
- **Installment *i* falls *i* months after `startDate`, each clamped to its own month.** The due
  day is `startDate`'s, except when `startDate` is the last day of its month and `endDate` falls on
  a later day: `startDate` was then clamped (a loan due on the 31st whose first installment is
  31 March can only start on 28 February), and the due day is `endDate`'s. Chaining `plusMonths`
  from 28 February dated every installment on the 28th.
- **The last installment absorbs the rounding residue.** With BigDecimal precision and scale 2,
  240 monthly capitals do not sum exactly to the borrowed amount; the service forces the
  last installment to bring `remainingBalance` to zero.
- **A schedule has at most 1,200 installments (100 years).** Terms above that, or a negative
  amortisation (a payment below the interest) whose balance outgrows `Decimal`, answer `400` on
  `PUT /api/accounts/{id}/debt` and `GET /api/accounts/{id}/loan-summary` instead of building an
  unbounded schedule or failing with a `500`.
- **`liveBalanceEur` returns POSITIVE for LOAN; only aggregation negates.** See the
  "Sign convention" section above — the dashboard "Total liabilities" card adds the positive
  value to liabilities and subtracts liabilities from assets.
- **`paidInstallments` is computed from "today", not from a count of payments.** An installment
  counts as paid from its due date (the installment date the schedule shows), not from the 1st
  of its month. From the end date on, every installment counts as paid, even when the end date
  falls before the due day of its month. No transaction is required against the LOAN account — the formula assumes
  payments occur on schedule. If a user pays late or makes prepayments, the model does not
  capture that (out of scope).
- **`monthlyPayment` is optional** in the form. If null, the service computes it from the
  standard formula `M = P · r / (1 − (1 + r)^-n)`.
- **Holdings, transactions, and the manual snapshot history dialog are hidden** for LOAN
  accounts in `AccountDetailPage` — the loan section is the canonical view.
- **Deleting the linked account unlinks the loan.** Account deletion is a soft-delete
  (`deleted_at`), so the `ON DELETE SET NULL` of `debt.linked_account_id` (and of
  `peer_loan_terms.linked_account_id`) never fires, and `@SQLRestriction` then hides the row the
  loan still points to: reading the loan threw `EntityNotFoundException` and every page listing it
  answered 500. `AccountService.delete` now clears both links first (`unlinkAccount`), and
  `V154` clears the links left on already-deleted accounts.
- **Finary-imported loans have no `Debt` row.** The Finary API sync imports loan/mortgage
  accounts from the dedicated `/loans` endpoint (see [finary-import.md](finary-import.md), issue #11)
  as `LOAN` accounts with the outstanding amount stored as a positive `currentBalance`. The
  loans payload does not expose the original principal or interest rate, so no `Debt` is
  created — `liveBalanceEur` gracefully falls back to the stored balance when no `Debt` exists,
  and the rich amortization view only appears once the user fills in the loan parameters via
  `PUT /api/accounts/{id}/debt`.

## Tests

- `backend-rs/tests/integration/ledger/loans.rs` — schedule formula, paid installments from `asOf`,
  insurance split, file fees, month-end due dates, overflow/term caps, and `LoanScheduleResponse::weigh`
  (100% identity, 50%, fractional HALF_UP rounding, 0%)
- `backend-rs/tests/integration/accounts/reads.rs` — `GET /api/accounts/{id}/loan-summary` error cases
  and ownership-share weighting (50/50 owner & co-owner reads, stranger 404, 100% restored, 0%-share owner)
- `frontend/src/components/loan/LoanDetailSection.test.tsx` — the curve's points on their calendar
  days west of Greenwich, today marked only inside the schedule, the terms without the summary's
  figures, a rate to two decimals, a term in years and months, no cost in all for interest alone,
  the linked account named by its type and left out once unlisted, nothing while loading or failing
- `frontend/src/pages/accounts/account-facts.test.ts` (`loanFacts`) — the four facts uncoloured, the
  insurance named in the payment, none for an interest-free loan, a co-owned loan's footnote
