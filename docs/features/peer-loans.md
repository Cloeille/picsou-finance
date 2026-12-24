# Feature: Peer loans (receivables between individuals)

> Last updated: 2026-12-17
> Status: ✅ v1 implemented. See
> [the ADR](../decisions/2026-11-05-peer-loans-receivable.md).

## Context

Money lent to family or friends is not a bank loan: the installments are irregular, the
rate is usually zero, there is no contract, no provider to sync from, and the borrower may
never repay. Picsou's `LOAN` account models the opposite direction — a liability with a
fixed amortization schedule — so these loans had no honest place in the app.

A peer loan is tracked as a **receivable**: an asset whose value is the nominal capital
still owed, reduced by real repayments and, at closure, by a dated write-off. The app also
keeps a factual history per borrower, so a second loan can be decided on what actually
happened rather than on a guessed risk score.

## How it works

### Account type

A peer loan is an `Account` of type `PEER_LOAN`. The account is always `isManual = true`
(no connector) and carries the receivable into net worth, snapshots, history, the accounts
list, visibility and exports.

`PEER_LOAN` stays **positive** in `AccountService.signedLiveBalanceEur` and is **not** part
of `AccountType.isLiability()`. `isLedger()` returns false for it, because its balance
derives from the principal and the repayment ledger, not from transactions — a manual
transaction must never rewrite it. A symmetric `PEER_DEBT` (money borrowed from a person)
is a follow-up and would be the only peer type negated in the balance summation.

The account is created by the generic account form; the terms are entered on the detail
page, the way a `SCPI` position is.

### Data model

```sql
-- V135: ALTER TYPE account_type ADD VALUE 'PEER_LOAN' BEFORE 'OTHER';
-- V136: tables below.  V137: the two cash-leg links.  V138: cash_leg_owned.
-- V139: rate_period.  V140: widen annual_rate for high short-term rates.
-- V141: drop the 100 % cap so the widened column is usable.

peer_counterparty (id, member_id, name, note)
    UNIQUE (member_id, lower(name))

peer_loan_terms (
    id, account_id UNIQUE, counterparty_id,
    principal, lent_at, expected_back, annual_rate,
    rate_period,                              -- ANNUAL | MONTHLY, display only
    planned_monthly_amount, planned_months,   -- forecast only, both or neither
    linked_account_id, note, closed_at,
    lending_transaction_id                    -- the outflow we own or linked
)

peer_loan_repayment (
    id, account_id, paid_on, amount,
    kind,                                     -- PRINCIPAL | INTEREST | WRITE_OFF
    note, cash_transaction_id,
    cash_leg_owned                            -- false when linked from an existing row
)
```

Only facts are stored. Remaining capital and accrued interest are derived on read,
following [ADR 2026-04-26](../decisions/2026-04-26-loan-amortization-on-the-fly.md).

### One account, one loan

The account's own name **is** the borrower. There is no second "counterparty" field:
the `peer_counterparty` row is created from the account name so the future borrower
grouping has a stable key, but the account page never aggregates another loan's figures.
Two loans to the same person are two accounts ("Jean — voiture", "Jean — caution"), each
with its own summary and ledger.

### Derivation

`PeerLoanCalculator.compute(terms, repayments, asOf)` replays the timeline:

1. Start at `lent_at` with `outstanding = principal` and `accrued = 0`.
2. For each event in date order:
   - accrue simple interest on `outstanding` from the previous event date,
     `outstanding × annual_rate × days / 365`, `actual/365`;
   - `PRINCIPAL` and `INTEREST` are payments: the accrued interest is paid first, then
     the remainder reduces the capital (the banking convention);
   - `WRITE_OFF` reduces the capital only — it is a decision, not a payment.
3. Accrue to `asOf` and return the computed figures.

A payment is **one amount**. The split is derived, not entered: the calculator returns
`interestPart` and `capitalPart` for each row, so the ledger can show "dont X € d'intérêts"
under the row's amount while the dialog asks for a single amount. The row's kind, the member's
note and "No cash movement" each take a line of their own under the date. `kind` now only distinguishes a write-off (and
an explicit interest-only entry remains possible through the API).

Because the cash leg is one movement with one budget category, the interest part is tracked
in the loan ledger but not booked as budget income. That is the deliberate trade-off for a
single repayment entry: the budget stays a transfer, the loan knows how much of it was
interest.

Edge cases:

- a payment smaller than the accrued interest amortises nothing; the dialog shows the
  accrued figure so the user sees why;
- a manually written repayment must not create cash the ledger cannot absorb: the excess
  would be written in full to the cash account while the ledger drops it, inflating net
  worth. The rule is checked against the **whole** ledger, not only the rows dated before
  the new one. The service replays every other row with and without the candidate and
  refuses it when it leaves more unabsorbed cash (amount − interest part − capital part,
  summed over the payments) than there already was. A backdated payment therefore cannot
  slip under the cap on its own date while pushing a later row over it (principal 1 000,
  500 paid on 1 March: a 700 payment dated 1 February is refused), and on an
  interest-bearing loan it cannot shift interest onto a later payoff. The same check runs
  when a row is edited, with that row excluded from the ledger. The message names
  the interest accrued at the payment's date plus the capital left after every other row.
  (Open to debate: capping the cash leg at the applied amount instead of rejecting was
  considered; rejection won because a silent partial write hides money just as badly.)
  A linked transaction is exempt: its row already exists in the cash account, so linking
  creates no money and the ledger simply clamps. Comparing with the existing figure also
  means an earlier linked overpayment never blocks a later, valid edit.
- a friendly round-up is recorded in two steps: if 348 € are owed and 350 € come back,
  record 348 € as the repayment (the loan closes itself), then the 2 € surplus as a
  separate manual deposit categorised as a gift or income. The error message names the
  maximum so nobody has to compute it; splitting keeps the loan ledger and the gift
  in their own rows instead of inventing a mixed movement.
- an explicit `INTEREST` repayment cannot exceed the interest accrued at its own date:
  with nothing accrued the row would be capital wearing the wrong label. (Open to
  debate: zero-rate loans never accrue, so this forces the honest `PRINCIPAL` label;
  the alternative is accepting the label and letting the calculator apply it to
  capital anyway.)
- a zero rate short-circuits the interest branch and the whole payment amortises;
- the linked cash account must be in EUR, and so must the transaction a loan or a repayment is
  made from (a bank can send a euro account a row in another currency), because the principal
  and the ledger are EUR figures that are never converted a second time;
- a repayment date cannot be in the future: the ledger records completed payments, and the
  forecast belongs to `planned_*`; it cannot predate 1900 either, the lower bound of the
  lending date, because the date seeds the snapshot repair and the curve (add, edit and
  link-from-transaction all go through the same check);
- the lending date cannot be in the future either: the receivable would count before the
  money left, and it cannot predate 1900 (a backdated plan would draw tens of thousands of
  curve points).

### Closure

Closing writes a `WRITE_OFF` row for the residual (if any) and stamps `closed_at`:

- `AccountService.valuation()` returns zero from that date, so the daily snapshot records
  the loss on the closure date — the past is never rewritten;
- the account stays visible with a "closed" badge so the history remains readable;
- the written-off amount appears in the summary as a realised loss, outside the monthly
  budget (there is no cash movement and it is not consumption);
- unpaid accrued interest is dropped: it was never received, so it was never counted.

The closure date cannot precede the lending date, be in the future, or predate
1900: a future write-off would claim a loss before it happened, and an ancient
one would seed the snapshot repair from that date.

A **backdated** close writes off the residual as of the closure date. Repayments dated
after it stay in the ledger (the write-off must not erase a payment that did arrive), so
they are clamped to what the loan can still absorb, which is nothing: the page can show
"repaid 0 / written off X" next to rows with a positive amount. Net worth stays correct,
because the receivable is zero from the closure date and the later deposits sit in the cash
account as real cash.

Deleting the closing write-off reopens the loan automatically: the marker is cleared when
the recomputed capital is positive again. No separate "reopen" action can drift from the
ledger.

### Interest and cashflow

| Movement | `kind` | Budget category | Effect |
|---|---|---|---|
| Money lent (cash out) | — | `TRANSFER` | none |
| Payment (cash in) | `PRINCIPAL` | `TRANSFER` | none; the interest part is in the ledger, not the budget |
| Explicit interest-only entry | `INTEREST` | uncategorised | counts as income by sign, however it was recorded |
| Write-off | `WRITE_OFF` | none | net worth only |

`CategoryKind.TRANSFER` is already excluded from cashflow. An **uncategorised** credit
counts as income by its sign, which is why an explicit interest payment is deliberately left
uncategorised: interest is real income, not a transfer.

### Cash-flow neutrality

The receivable only balances the cash movement if that movement exists exactly once.
The linked cash account is **required** when the terms are saved, and the service applies
one rule:

- **manual linked account** → the service writes the leg: `WITHDRAWAL` of the principal
  when the terms are saved, `DEPOSIT` for each capital repayment, both under the
  `virement-interne` TRANSFER category. Net worth is neutral immediately.
- **synced linked account** → the service writes nothing. The provider already imported
  the row; the member categorises it once as "Internal transfer".
- **no linked account** → the request is refused, because a repayment would otherwise
  reduce net worth with no cash counterpart.

An interest repayment is an `INTEREST` row left uncategorised: a positive amount counts as
income in the cashflow, which is correct — interest is real income, not a transfer — and
transfer pairing, which only retypes untyped, `DEPOSIT` and `WITHDRAWAL` rows, never turns
it into one (#1309).
That holds however the row was recorded: a transaction assigned as `INTEREST` keeps
the same treatment as a typed one, so both entry paths report the same income.

An incoming transaction can be **assigned** to an open loan instead of typing a
repayment. It is linked (`cash_transaction_id`, `cash_leg_owned = false`) and never
copied, so a synced account never receives a second row. Deleting that repayment only
unlinks the transaction; the member's or provider's row stays. Editing a linked
repayment is refused for the same reason: delete it and assign the transaction again.
A linked row carries its loan (`peerLoanLink`) in the API: the transaction sheet hides
the link actions, which could only fail, and points at the loan instead.

A repayment row reports both `hasCashLeg` and `cashLegOwned` in the API. The delete
confirmation words itself by the pair: an owned cash leg is deleted with the row, a linked
transaction (`hasCashLeg` and not `cashLegOwned`) stays in its account and is only unlinked,
and a row with no cash leg (a compensation) says nothing about a cash movement.

The principal and the linked account cannot change once `lending_transaction_id` exists:
the cash movement is a fact. Deleting and recreating the loan is the honest path.

### Forecast (editable, non-binding)

`planned_monthly_amount` / `planned_months` are a simulation, editable at any time (the
terms dialog is also the plan editor). They never generate repayments, never mark anything
as paid and never drive the balance.

`POST /api/peer-loans/simulate` answers both directions:

- duration → monthly payment: `M = P·i / (1 − (1+i)^−n)`, `i = rate/12`, `P/n` at zero rate;
- monthly payment → duration: `n = −ln(1 − P·i/M) / ln(1+i)`, refused when `M ≤ P·i`
  (the payment never amortises).

Both answers compute `totalCost` and `totalInterest` from the schedule they describe: the
last instalment clears the remaining balance (plus its interest) instead of repeating a
full monthly payment, so a payment-driven simulation does not overstate the cost.

`planned_months` is capped at **1 200** (a century): the forecast curve draws one point per
month, and an unbounded count would let one request build an arbitrary array.

The maths lives in `PeerLoanCalculator` and mirrors `LoanAmortizationService`'s annuity, so
the forecast and the bank-loan schedule cannot disagree. The detail draws the actual
capital as a solid step line and the plan as a dashed line, and reports the drift in
installments. The same card compares the total interest the plan implies
(`plannedInterest`) with the interest actually produced so far
(`interestAccrued + interestReceived`). This is information, not a verdict: no automatic
"late" state, no scoring.

The rate can be entered **per year or per month**. `annual_rate` always stores the
normalized annual fraction the calculator uses; `rate_period` only remembers how the
member stated it, so a loan agreed at 0.5 %/month reopens as 0.5 %/month rather than 6 %/year.
There is **no low cap**: a short-term loan may carry a high nominal rate (10 %/month is
120 %/year), and the column stores it with six decimals. The API still bounds the input
(rate ≤ 1 000, six integer digits, and a loose 30-fraction-digit guard so doubles like
`0.011000000000000001` pass while tiny exponents like `1E-100000000` are rejected
before they can pin the calculator, then rounded to six decimals by the backend;
amounts ≤ 12 integer digits) so the annuity cannot be exponentiated into a CPU sink
or overflow the `NUMERIC` columns.

### REST endpoints

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/accounts/{id}/peer-loan` | detail: terms, summary, ledger |
| `PUT` | `/api/accounts/{id}/peer-loan` | upsert the terms (and the forecast plan) |
| `POST` | `/api/accounts/{id}/peer-loan/repayments` | add a repayment (201) |
| `POST` | `/api/accounts/{id}/peer-loan/repayments/from-transaction` | link an incoming transaction |
| `PUT` | `/api/accounts/{id}/peer-loan/repayments/{repaymentId}` | edit |
| `DELETE` | `/api/accounts/{id}/peer-loan/repayments/{repaymentId}` | delete (204) |
| `POST` | `/api/accounts/{id}/peer-loan/close?date=` | write off the residual and close |
| `POST` | `/api/peer-loans/simulate` | duration ↔ monthly payment preview |
| `GET` | `/api/peer-loans/open` | open loans, for the repayment picker |
| `GET` | `/api/peer-loans/overview?months=12` | every configured loan, the totals and the outstanding curve |
| `POST` | `/api/peer-loans/from-transaction` | create a loan from an existing outflow |

Every account-scoped route resolves the account with `findByIdAndMemberId` before touching
a child row: the ledger is scoped through its account, never through an unvalidated id.

Every method that writes a loan's ledger (add, add from a transaction, edit, delete,
close) starts by reading the terms row with a `PESSIMISTIC_WRITE` lock
(`PeerLoanTermsRepository.findForUpdateByAccountId`). The cap check reads the whole ledger,
so two concurrent writers must not validate against the same snapshot and both commit a row
the other made unabsorbable; the lock serializes them per loan, and the second one's check
sees the first one's row. Editing the terms does not write the ledger and does not lock.

The overview reads every configured loan of the member, including closed ones, and derives
the same figures as the detail one loan at a time. Its curve reuses `HistoryService` on the
same accounts, so it cannot disagree with the net-worth chart about a loan's balance.
Unconfigured accounts are left out: they have no terms to describe.

### MCP tools

`get_peer_loan` (`accounts:read`) returns the same detail as the REST `GET`, and
`add_peer_loan_repayment` (`accounts:write`) records one repayment through the same service,
including the cash leg on a manual linked account; `withCashLeg=false` records a compensation
with no bank movement. `get_peer_loans_overview`
(`accounts:read`) returns every configured loan, **closed ones included**, with its last
payment and plan drift: the full history an advisor needs. `close_peer_loan`
(`accounts:write`) writes off the residual on a date and closes the loan. A loan is a
`PEER_LOAN` account, so the account scopes cover all four and the consent surface does not
change. The repayment tool refuses `WRITE_OFF`: closing a loan stays an explicit action,
not a side effect of a payment.

### Frontend

- The account page leads with the summary every account has: what is still owed, then
  `peerLoanFacts` (`pages/accounts/account-facts.ts`): what was lent and when, the capital
  repaid and its share of the loan, the interest received and still running, the planned
  return with how the repayments keep to the plan ("5 payments behind"), and what was written
  off. In plain ink: money coming back is neither a gain nor a loss. A closed loan's footnote
  says why: written off, which deleting the write-off undoes, or repaid in full. A loan without
  its terms has no summary.
- `components/peer-loan/PeerLoanDetailSection.tsx`, under the summary, renders in
  `AccountDetailPage` where `LoanDetailSection` does for `LOAN`:
  - "Capital left": `ValueChart` with the capital stepping on each repayment up to today, the
    plan dashed in grey to its end, a legend naming both and a "Today" marker. The server
    carries the last capital into the months to come; the page cuts it at today, since what is
    not repaid yet is not a fact;
  - "Terms": the amount, the dates, the rate as agreed (monthly reads monthly), the planned
    payment, term ("1 year and 1 month", `loanDuration`) and interest, the linked cash account
    and the note, with "Edit" until the loan is closed. A loan with no cash account says how to
    keep it out of spending, one with no plan how to get a forecast;
  - "Repayments": newest first, each its date, kind, note, interest part and "No cash
    movement", the amount green and prefixed `+`, a write-off red and prefixed `−`, and a menu
    with edit (until closed) and delete (always: removing the write-off is how a loan is
    reopened). "Add a repayment" is the page's one primary button. The write-off created by
    "close the loan" stores the note `PeerLoanService.CLOSURE_NOTE` ("Closure write-off");
    the ledger shows it translated (`peerLoan.ledger.closureWriteOffNote`).
  - The old section repeated the figures in two grids of boxes, the second labelling what was
    still owed "repaid to date", and lined three buttons and two more on every repayment.
- `useClosePeerLoanItem.tsx` puts "Close the loan" in the page's menu, beside "Delete", with
  the residual amount in the confirmation.
- The four dialogs below are Astryx `Dialog`s drawn by `DialogForm`: each opens from the saved
  values (it is mounted only while open), marks a missing or wrong value on its own field and
  moves the focus there, and says a refused save under the fields while it stays open. The
  callers no longer toast the refusal.
- `PeerLoanTermsDialog.tsx` — terms plus the forecast, in the order a member tells the loan:
  amount and date, the linked account ("Linked account", with a line saying it is the one the
  money left from and where repayments arrive), then the rate beside its period (a segmented
  "Annual / Monthly"; switching converts the visible value), the expected return beside the
  note, and the forecast. A duration fills the monthly amount and a monthly amount the
  duration; **saving with only one of them typed runs the calculator first** rather than
  refusing. Figures show in the member's notation ("2,9" in French). The linked account is
  required; the borrower is the account name. **On the first configuration of a manual
  cash account**, a checkbox can skip the lending outflow when the typed balance already
  includes it (a loan recorded after the fact); a synced account greys it out and says why.
- `PeerLoanRepaymentDialog.tsx` — one date and one amount; what is still owed sits under the
  title, the accrued interest deducted first in the line above the fields, and the calendar
  stops at today, as the server does. **"The money arrives in {linked account}" is ticked by
  default**; unticked, it records a compensation (the receivable falls, no bank deposit), says
  so, and the ledger marks the row "No cash movement". A row linked to an existing transaction
  or a write-off offers no "Edit": the server refuses both.
- `CreatePeerLoanDialog.tsx` — opened from an outgoing transaction's detail sheet ("Create a
  loan from this transaction", the transaction and its amount under the title); prefills the
  borrower from the merchant label and links the transaction as the lending leg.
- `AssignRepaymentDialog.tsx` — opened from an incoming transaction ("Record as a
  repayment"); picks an open loan in an Astryx `Selector`, each with what is still owed on
  it, then links the transaction as the repayment's cash leg (interest first, capital next).
- `AccountForm` hides the balance, currency, bank, ticker and manual fields for a peer
  loan and labels the name "Borrower".
- `AccountsPage` gains a `RECEIVABLES` filter and a **"Create a loan"** header action:
  it opens the manual form with the peer-loan type already selected, then lands on the
  account detail where **"Configure the loan"** is waiting. A loan recorded after the fact
  can skip the lending outflow there.
- **Accounts → Créances** is the member-wide view, read from the overview: the summary card
  sums what relatives still owe ("Owed to you") with its curve, the interest accrued is a
  figure under it, and each borrower is a row with the remaining capital, the share repaid
  and the expected return; a row opens the loan. A loan behind its plan counts the missing
  instalments in red, on a line of its own under the borrower's name: facts only, it does not
  score the borrower. Closed
  loans are listed, with a "Closed" badge, once "Show closed loans" is chosen; when every
  loan is closed the tab offers that action, so their ledger and their deletion remain
  reachable. See [accounts-overview.md](./accounts-overview.md#receivables-tab) for why the
  former overview card, which repeated the total, the curve and every row's amount, was
  folded into the page.
- i18n keys in all four locales (`fr`, `en`, `de`, `es`).

### Key files

Backend:

- `backend-rs/src/ledger/model.rs` — `PEER_LOAN`, `isLedger()` exclusion
- `PeerCounterparty.java`, `backend-rs/src/ledger/model.rs`, `backend-rs/src/ledger/model.rs`,
  `backend-rs/src/ledger/model.rs`, `backend-rs/src/ledger/model.rs`
- `PeerCounterpartyRepository.java`, `backend-rs/src/ledger/liabilities.rs`,
  `backend-rs/src/ledger/liabilities.rs`
- `backend-rs/src/ledger/peer_loans.rs` — pure arithmetic (remaining, interest,
  plan, simulation)
- `backend-rs/src/wealth/peer_loans/` — terms, ledger, closure, cash legs,
  creation from a transaction
- `backend-rs/src/wealth/peer_loans/mod.rs`
- `backend/.../dto/PeerLoan*.java`
- `AccountService.java` — `valuation()` branch
- `HistoryService.java` — receivable excluded from invested/PnL
- `backend-rs/src/accounts/analysis/pyramid.rs` - receivable skipped
- `backend-rs/src/accounts/dashboard.rs` - receivable excluded from the allocation
  distribution; the response also carries an `assets` list (receivable included) that the
  wealth modes, history and gross figure use
- `frontend/src/pages/dashboard/DashboardPage.tsx` - `EXCLUDED_FINANCIAL` leaves the
  receivable out of the "financial" wealth mode (figure and curve): it counts in net and
  gross wealth only
- `AssetClass.java`, `backend-rs/src/ledger/model.rs` — exhaustive switches
- `backend-rs/migrations/V135__account_type_peer_loan.sql`,
  `V136__peer_loans.sql`, `V137__peer_loan_cash_leg.sql`,
  `V138__peer_loan_linked_repayment.sql`, `V139__peer_loan_rate_period.sql`,
  `V140__widen_peer_loan_rate.sql`, `V141__peer_loan_rate_no_upper_bound.sql`

Frontend:

- `frontend/src/types/api.ts`, `frontend/src/lib/constants.ts`
- `frontend/src/features/peer-loans/{api,hooks}.ts`
- `frontend/src/components/peer-loan/*` (detail, terms, repayment, create/assign dialogs,
  forecast chart)
- `frontend/src/pages/accounts/AccountRow.tsx` (a loan's progress and late badge),
  `frontend/src/pages/accounts/summary-facts.ts` (the interest accrued)
- `frontend/src/pages/accounts/AccountDetailPage.tsx`,
  `frontend/src/pages/accounts/AccountsPage.tsx`
- `frontend/src/components/shared/AccountForm.tsx`
- `frontend/src/demo/index.ts` (the two demo loans, the overview handler and the
  transaction-link store both transaction lists read)

### Flow

```
Create a peer loan
   │
   ├─ Account(type=PEER_LOAN, isManual=true) created, its name is the borrower
   ├─ terms entered on the detail page (principal, dates, rate, linked cash account)
   ├─ withCashLeg=false → no lending outflow (the cash balance already reflects it)
   └─ manual linked account → WITHDRAWAL of the principal (TRANSFER category)

Create from a transaction
   │
   ├─ the outgoing transaction is linked, not copied
   └─ it is categorised as TRANSFER; the loan adds the matching receivable

Add a repayment
   │
   ├─ peer_loan_repayment row (PRINCIPAL | INTEREST | WRITE_OFF)
   ├─ withCashLeg=false → no cash row, the receivable steps down (compensation)
   ├─ manual linked account → DEPOSIT (TRANSFER for capital, uncategorised income
   │  for interest)
   ├─ account.current_balance = remaining; a snapshot is upserted on the event date
   └─ every persisted snapshot at or after that date is recomputed (a backdated
      repayment changes the later balances, not only its own day)

Daily snapshot
   │
   └─ AccountService.valuation() → PeerLoanCalculator.principalRemaining(...)
        → balance_snapshot stores the step-down (0 once closed)

Overview in Accounts → Créances
   │
   └─ PeerLoanService.overview() → every configured loan + totals
        └─ HistoryService on the same account ids → outstanding curve (the page draws
           its own from the split history it already holds, like every tab)

Close with a residual
   │
   ├─ WRITE_OFF row for the residual, closed_at = today
   ├─ valuation → 0 from today on (loss realised on this snapshot)
   └─ analysis shows the loss; cashflow and budget unchanged
```

## Testing it locally (isolated stack)

`docker/docker-compose.peer-loans-test.yml` starts a disposable instance that shares
nothing with production: its own Compose project (`picsou-peer-loans-test`), its own image
tag, volumes, database and host port (`127.0.0.1:18080`). It never reads `docker/.env`, so
the production secrets are out of reach.

```bash
docker compose -f docker/docker-compose.peer-loans-test.yml up -d --build
# open http://localhost:18080
```

The image is built from the working tree, so it includes uncommitted changes. First launch
runs the setup wizard: create the admin and skip the integration steps — no sidecar runs in
this stack. Then:

1. **Create the cash account first.** Add a manual "Compte courant" and record an
   **opening deposit** for the cash it holds: a manual account's balance is the sum of its
   transactions, so the "Solde" typed at creation is only a snapshot and is replaced by the
   first ledger row. The loan draws from that ledger.
2. **Accounts → Add account**, pick "Peer loan": the name is the borrower ("Jean"), save.
3. Open the account and click **Set up the loan**: amount, date, **linked cash account**
   (required), optional rate. On the manual cash account the outflow is written immediately.
4. Add a **repayment** with one amount: the accrued interest is applied first, then the
   rest reduces the capital. The remaining capital, the progress and the forecast card
   move, and the cash account receives the matching deposit (green, prefixed `+`). A
   write-off shows in red, prefixed `−`.
5. **Close the loan**: the residual is written off and the account is worth zero from
   today; the loss is in the history.
6. To test the transaction flow, open a cash account's **Transactions**, click an outgoing
   row, then **Create a peer loan**. The transaction is linked, not copied.
7. Click an incoming row instead, then **Assign to a repayment** and pick the loan. The
   amount is applied interest first, then capital, with no kind to choose. The transaction
   is linked, not copied, so the cash account gets no second line.

```bash
docker compose -f docker/docker-compose.peer-loans-test.yml logs -f app
docker compose -f docker/docker-compose.peer-loans-test.yml down      # keep the test data
docker compose -f docker/docker-compose.peer-loans-test.yml down -v   # wipe it
```

The `db` container has no host port: the database is only reachable by the test app.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| New `PEER_LOAN` account type | The receivable reuses snapshots, history, exports and sharing for free | Reusing `LOAN` (wrong sign, wrong semantics) or `OTHER` (no semantics) |
| Dedicated ledger table | The repayment kind is a fact; a bank-feed table cannot express `WRITE_OFF` | `transaction` rows (fights `ManualTransactionService`'s balance recomputation) |
| No risk score, no provision | A guessed percentage puts a false number in net worth | Expected-loss haircut, scored counterparty |
| Dated `WRITE_OFF` at closure | The loss is an event; history is not rewritten | Retroactive revaluation, automatic aging rule |
| Single payment, interest first | One amount to enter; the split is derived and shown on the row | Explicit Capital/Intérêts rows (two entries for one movement) |
| Simple interest, `actual/365` | Matches how a private loan is actually computed | Compounded interest, 30/360 |
| Derived schedule, never persisted | Same principle as the bank-loan ADR | Persisted installments, paid counter |
| Plan stored as a forecast | Editing it must not alter the balance | Treating the plan as the contract |
| `peer_counterparty` table | Stable borrower history; free text splits one person into three | Free-text counterparty |
| Cash leg manual in v1 | Writing it around a synced provider row would double the movement | Always creating a transfer row |

## Gotchas / Pitfalls

- **The forecast must never write into the ledger.** `planned_*` only feeds the
  scheduled-vs-actual figures. Touching it must not create, delete or backdate a repayment.
- **A payment below the accrued interest amortises nothing.** The dialog shows the accrued
  figure; without it the user sees a payment and a non-moving balance.
- **`PEER_LOAN` must stay out of `isLedger()`**, or a manual transaction would recompute
  `current_balance` from the transaction sum and destroy the derived value. It is mirrored
  in `NON_LEDGER_ACCOUNT_TYPES`.
- **`AssetClass.of()` and `WealthTier.of()` are exhaustive switches.** The compiler forces
  the mapping: `OTHER` for the allocation donut, and an explicit skip in
  `WealthPyramidService` so a receivable does not inflate the alternative tier.
- **`HistoryService` excludes receivables explicitly** from the invested/PnL series, next
  to its liability branches. Without that branch the amount leaks into the P&L.
- **Snapshot after the write, never before.** The daily point must reflect the new balance.
- **Overpayment is refused, not clamped.** The amount is a fact, but a fact the loan
  cannot absorb must not reach the ledger: accepting it would write money the loan
  drops to the cash account. (Open to debate: see above.)
- **Closing is not deleting.** The account stays with a badge; deleting it would also
  delete the loss history through `ON DELETE CASCADE`.
- **Reaching zero closes the loan automatically.** The last repayment that clears the
  capital stamps `closed_at` on its own date, so a 0 EUR receivable never lingers on the
  dashboard. The explicit close action remains for the other case: abandoning a residual
  that will not be repaid.
- **A closed loan leaves the current totals, not the record.** It is absent from the
  dashboard's asset distribution and hidden from Accounts → Créances by default, but the
  "Show closed loans" entry of the header's "More actions" menu lists it with a "Closed"
  badge (so its ledger and its deletion remain reachable), and the net-worth history keeps
  the write-off. With every loan closed, the tab says so and offers that entry as its action.
- **Deleting the closing write-off reopens the loan.** The marker is cleared when the
  recomputed capital is positive.
- **The borrower is the account name, not a `FamilyMember`.** `FamilyMember` is a Picsou
  household user; the account page shows only that loan.
- **A linked cash account is required.** Without one, a repayment would reduce net worth
  with no cash counterpart. The terms request enforces it, and the dialog marks it.
- **The principal and the linked account are frozen once the cash leg exists.** Changing
  either would silently rewrite a real movement; deleting and recreating the loan is the
  honest path.
- **A loan recorded after the fact can skip the lending leg.** `withCashLeg=false` on the
  first configuration writes no withdrawal: the typed cash balance already includes the
  money that left. The option is only offered for a manual linked account, and only before
  a leg exists; writing it twice would double the outflow in net worth.
- **A synced account's row is not categorised automatically.** The provider owns it, so
  the member classifies the **lending** row once as "Internal transfer"; the detail keeps
  the hint while no link is set. A repayment assigned from an incoming transaction is
  categorised as a transfer, except an explicit `INTEREST` row, which stays uncategorised
  and counts as income like a typed one: the interest is otherwise tracked in the loan
  ledger, not booked as income twice.
- **A repayment can skip the cash leg.** `withCashLeg=false` records a compensation (a
  netting, or a payment already booked elsewhere): the receivable falls and no deposit is
  written. The row stays editable and deletable, and the ledger badges it "No cash
  movement". Use it only when the cash account genuinely must not move; otherwise the
  default keeps net worth honest.
- **The transaction-link lookup must not touch a lazy loan account.** The batch that
  annotates transaction lists (`PeerLoanTransactionLinks`) fetches the account with the
  loan in the same query (`join fetch`). A soft-deleted loan account cannot be loaded
  through a proxy (`Account` carries a `deleted_at` restriction), so a lazy read turned the
  whole transaction list of the cash account into a 500; the inner join drops that loan
  instead. A PostgreSQL test covers a live and a deleted loan and pins the batch at two
  statements.
- **A linked row is never duplicated or deleted.** A repayment added from an incoming
  transaction has `cash_leg_owned = false`: deleting the repayment only unlinks it, and
  editing it is refused (delete and re-assign). On a synced account the service writes no
  cash row at all, so the provider's movement is never doubled.

## Not implemented yet (v2+)

- Automatic categorisation of the provider row on a synced linked account (today the
  member classifies it once).
- The borrowed direction (`PEER_DEBT`).
- Ownership shares on a peer-loan account (`AccountAccessResolver` scope).

## Tests

- `PeerLoanCalculatorTest` — remaining capital, simple interest, payment below accrued
  interest, interest-first allocation of a payment, zero rate, write-off, overpayment
  clamp, forecast drift, total planned interest, both simulation directions, high
  short-term rate.
- `PeerLoanTransactionLinksTest` / `PeerLoanTransactionLinksPostgresTest` — the link kind
  and its JSON name; a live and a soft-deleted loan against real PostgreSQL, and the
  two-statement batch.
- `PeerLoanServiceTest` — unconfigured detail, member scoping, wrong type, closed-loan
  guard, the whole-ledger cap (a backdated payment, a moved row and an interest shift are
  refused for add and edit; an exact payoff is accepted), the 1900 lower bound, the loan
  lock, `cashLegOwned`, account name as the borrower, no leg on a synced account, the outflow written on
  a manual one, a first configuration that deliberately skips the lending leg, a repayment
  with no cash leg, removing a cash leg on edit, closure write-off and zeroed balance, the
  final repayment closing the loan by itself, reopen on deleting the write-off, loan
  creation from an existing transaction, a repayment linked from an incoming transaction
  (no copy, not deleted), simulation input guard, and the member-wide overview (open/closed
  counts, totals, ordering, last payment, curve).
- `DataExportServiceTest` — the three peer-loan CSV/JSON sections, including the borrower,
  the plan and the journal's `cash_leg_owned` flag.
- `AccountsWorkbookServiceTest` — the peer-loan block and its repayment journal, with the
  rate expressed in the stated period and the planned interest.
- `PeerLoanToolsTest` — all four MCP tools delegate to `PeerLoanService`, validate their
  arguments, refuse a standalone write-off and require the `accounts:*` scope.
- `PeerLoanTermsDialog.test.tsx`, `PeerLoanRepaymentDialog.test.tsx`,
  `CreatePeerLoanDialog.test.tsx` (with `AssignRepaymentDialog`) — the local date by default,
  the rate without floating-point noise and in the member's notation, each missing value on its
  field, the plan completed on save, the linked account named, the loans listed with what is
  owed, and a refusal said in the dialog, which stays open.
- `PeerLoanDetailSection.test.tsx` — the three delete confirmations (owned cash leg,
  linked transaction, no cash leg); no edit on a linked row; a closed loan without add or edit but its rows still
  deletable; the closure note translated; one sign and colour a row; the curve cut at today
  against the plan, no legend without a plan, none from a single point; the terms as agreed,
  the hints for a missing cash account or plan; a loan without terms asking for them.
- `account-facts.test.ts` (`peerLoanFacts`) — the four facts uncoloured, the plan's drift
  only with a plan, no interest on an interest-free loan, a closed loan's footnote.
- `demo/peer-loans.test.ts` — the demo emits `peerLoanLink` on both transaction lists,
  drops it when the repayment is deleted, and reports `cashLegOwned` like the API.
- `AccountGroupList.test.tsx`, `AccountsPage.test.tsx` — a loan's row says how much is
  repaid and when it is due back, a badge only when late or closed; the Créances total and
  its interest, no overview table, and every loan closed offering to show them.
- `constants.test.ts` — the new account type has a label, is not a liability and is not a
  holdings type.

## Links

- ADR: [Peer loans as a receivable account with a dated repayment ledger](../decisions/2026-11-05-peer-loans-receivable.md)
- Related: [Loan accounts (LOAN type)](./loans.md) — the bank-debt counterpart
- Related: [Compute loan amortization schedules on the fly](../decisions/2026-04-26-loan-amortization-on-the-fly.md)
- Related: [Budget cycle, categorization engine, and transfer kind](../decisions/2026-06-02-budget-cycle-and-categorization.md)
- Related: [Manual transactions](./manual-transactions.md) — manual vs synced account ownership
