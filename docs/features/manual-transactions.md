# Feature: Manual Transactions

> Last updated: 2026-12-24

## Context

Picsou syncs transactions from external sources such as Finary, bank connectors, Trade Republic,
and crypto exchanges. Users can also record transactions manually, including on synced accounts.
The local transaction ledger derives balances and holdings only for manual accounts.

## How it works

### DB schema (V24 migration)

Five new columns on the `transaction` table (all nullable or defaulted, backward-compatible):

```sql
ALTER TABLE transaction
  ADD COLUMN is_manual      BOOLEAN       NOT NULL DEFAULT FALSE,
  ADD COLUMN tx_type        VARCHAR(20)   NULL,  -- DEPOSIT | WITHDRAWAL | BUY | SELL | DIVIDEND | FEE | INTEREST
  ADD COLUMN ticker         VARCHAR(30)   NULL,
  ADD COLUMN quantity       NUMERIC(20,8) NULL,
  ADD COLUMN price_per_unit NUMERIC(20,8) NULL;

CREATE INDEX idx_transaction_account_manual ON transaction(account_id, is_manual);
```

Existing synced transactions have `is_manual = false`. The original `type` column (Finary raw category string) is untouched.

### Per-trade fees column (V53 migration)

```sql
ALTER TABLE transaction ADD COLUMN fees NUMERIC(20,8) NULL;  -- null = zero downstream
```

Optional broker/transaction fees on a BUY/SELL. Fees **fold into the PMP cost basis** (French PEA
convention: acquisition costs raise the cost basis) — see *Holdings derivation* below. The signed
`amount` also accounts for fees: BUY `= −(qty·price + fees)`, SELL `= +(qty·price − fees)`,
centralised in `TransactionAmountCalculator` and mirrored by the frontend modal. Added for the CSV
importer ([csv-transaction-import.md](csv-transaction-import.md)) and exposed as an optional field on
the manual add/edit form.

### Security name column (V36 migration)

A later migration adds a first-class label for derived positions:

```sql
ALTER TABLE transaction
  ADD COLUMN name VARCHAR(100) NULL;
```

`transaction.name` is the human-readable security name, distinct from the row `description`. It is auto-filled from OpenFIGI when an ISIN is entered, or from the user-supplied "Nom". `HoldingComputeService` uses it to label each position (see below). The width matches `account_holding.name` so the value copies across without truncation.

### Transaction types

`TransactionType` enum: `DEPOSIT`, `WITHDRAWAL`, `BUY`, `SELL`, `DIVIDEND`, `FEE`, `INTEREST`.
`INTEREST` (#1309) is interest received: income, but neither a dividend (the dividend views do not
read it) nor a transfer candidate (pairing only retypes untyped, `DEPOSIT` and `WITHDRAWAL` rows).
There is no `CHECK` on `tx_type` on either engine, so a new value needs no migration.

- Cash accounts (CHECKING, SAVINGS, LEP, OTHER): use DEPOSIT / WITHDRAWAL. The `amount` field is signed (positive = deposit, negative = withdrawal).
- Investment accounts (PEA, COMPTE_TITRES, CRYPTO, ASSURANCE_VIE, PER, PRECIOUS_METALS, BROKERAGE): use BUY / SELL. The `amount` is signed (negative for BUY, positive for SELL, reflecting cash flow).

### Entering a position by ISIN

On an investment account, the instrument field accepts **either** a Yahoo ticker (e.g. `IWDA.AS`) **or** a 12-character ISIN (e.g. `IE00B4L5Y983`). `ManualTransactionService.applyInstrumentFields()` detects an ISIN via `OpenFigiIsinConverter.isIsin()` and, when matched, calls `resolve()` to convert it to a Yahoo ticker + display name. Resolution happens at **write time**, so:

- an ISIN entry and the equivalent ticker entry merge into a **single position** (the grouping key is the resolved ticker, not the raw input — this is what kills duplicate positions);
- Yahoo pricing works (`YahooFinancePriceProvider` rejects raw ISINs);
- the resolver persists the resolved name or canonical ticker as a language-neutral description.
  A successfully resolved ISIN is replaced by the Yahoo ticker and never appears in the row.
  `TransactionResponse.txType` lets the frontend add the localized transaction label (see Gotchas).

**The ISIN stays the identity (#703).** The entered ISIN (check digit valid, not a crypto
`XF000…` pseudo-ISIN, not on a crypto account) is recorded against the ticker it resolved to in
`security_profile` (`holdings::record_ticker_isin`, which never overwrites an ISIN the ticker
already has). `recompute_holdings` then gives every line without an ISIN the one recorded for its
ticker (`holdings::link_known_isins`), so the line carries `account_holding.isin` and is priced by
ISIN (see [isin-pricing.md](isin-pricing.md)). This also covers trades entered under the ticker
itself once its ISIN is known. At startup, `link_manual_holding_isins` links the lines of every
live manual account the same way, for trades stored before #703. `isin_ticker_repair` records
the ISIN it repairs against the ticker it finds, so a repaired line keeps it too. The first ISIN
recorded for a ticker wins (`security_profile.ticker` is unique): a second ISIN that OpenFIGI maps
to the same ticker is priced by the first. Linking only fills a line with no ISIN; it never
rewrites one. An ISIN OpenFIGI cannot resolve stays the ticker and is recorded against itself, so
the line still carries it. Crypto accounts never take an ISIN. Old trades entered by ISIN before
#703 are linked when a connector or the repair pass recorded that ISIN for their ticker, or when
their ticker is still the raw ISIN (on any account but crypto, never an `XF000` pseudo-ISIN).

A user-supplied "Nom" always wins over the resolved name. The same logic runs for both add and edit (`addTransaction` and `updateTransaction` share `applyInstrumentFields`).

### Balance derivation (cash accounts)

The history rebuild reads date, amount and native currency in reverse ledger order.
It resolves exchange rates before replacing derived snapshots in batches. The delete
is restricted to the account and to derived rows selected by the reconstruction plan.
Hand-entered statements remain anchors.

A cash account is a type for which `AccountType.isLedger()` is true. An investment account
recomputes its holdings instead, and a valued account (`SCPI`, `REAL_ESTATE`,
`EMPLOYEE_SAVINGS`, `CROWDFUNDING`) keeps its valuation: the transaction is recorded but never moves the balance
or its history, since summing a SCPI's dividends would replace the value of its shares.

When a manual transaction is added, edited, or deleted on a **manual** cash account (`account.isManual = true`), `ManualTransactionService` recomputes `account.currentBalance` anchored on the latest hand-entered statement when there is one (`manual_ledger::compute_manual_ledger_balance`: the statement plus the transactions booked after it, via `sum_amount_by_currency_after_statement` — a same-day transaction counts only if created after the statement was entered (`statement_entered_at`, not row creation: a recycled DERIVED row keeps its old `created_at`), since end-of-day statements already include their day's earlier movements). The anchor is the statement's stored native figure, so a later FX move never changes the balance on its own (rows written before the native figure existed fall back to converting the EUR value back). With no statement (an account added at zero, or created from HomeBank or Actual Budget) the ledger is assumed complete from zero and the balance stays the sum of all transaction amounts (`sum_amount_by_currency`). Rows whose `native_currency` matches the account's currency are summed directly without touching FX rates; rows booked in another currency are converted into the account's currency via EUR (failing with HTTP 422 if a required FX rate is missing or non-positive), keeping `account.current_balance` aligned with the EUR history rebuilt by `manual_ledger::reconstruct_snapshots_from_db`.

When `add_transaction` receives an omitted or blank `currency`, `native_currency` defaults to the account's currency (falling back to `EUR` only if the account itself has no currency). Explicit currencies are trimmed and uppercased; `update_transaction` preserves the stored `native_currency` when `currency` is omitted or blank. `reconstruct_snapshots_from_db` rebuilds the derived history without deleting or overwriting a hand-entered (`MANUAL`) snapshot: manual dates are skipped and no derived row is created before the oldest statement. The HomeBank, Actual Budget and Finary file import paths share the statement preservation through the same helper; manual transactions, HomeBank, and Actual Budget also anchor the balance on the statement, while the Finary file importer and a Finary API re-sync only preserve statements (the balance stays the imported figure).

Adding, editing or deleting a manual transaction on a manual account locks the account and reads it under that lock (`accounts::lock_or_throw`), so two entries at once are both counted. An edit or a deletion locks its row before the account, as an import changes rows before balances; between the two, a deletion locks the terms of the peer loan the row funded, which the loan's repayments also lock before the account. A trade entered by ISIN records that ISIN (`security_profile`) before it locks the account. A synced account is not locked: nothing of it is recomputed, and its sync may hold it while recording the same ISIN.

Entering a statement also recomputes: `addManualSnapshot` anchors the balance and rebuilds the derived history on manual ledger accounts, so the transaction-then-statement order converges to the same state as statement-then-transaction (issue #543).

The balance typed when a manual cash account is added is its first statement (`balance_snapshot.opening`, entered at the account's `created_at`): later transactions move it, and rows dated before are already in it. Unlike any other statement it does not cut the history: the rows entered or imported for the days before lead up to it, whatever balance was typed since, so `plan_reconstruction` draws them from it. Typed again, it stays the opening, `CORRECTED` instead of `GIVEN`. Correcting the account's currency or type refits it (`refit_opening`), and an account that becomes a cash account gets its balance as a statement of that day. A source that brings its own balance or its own complete ledger makes a `GIVEN` one a plain point again (`snapshots::forget_opening`): a HomeBank backup, and a Finary file or sync, whose balance is then the opening ([finary-import](finary-import.md)); a `CORRECTED` one stays, and one typed on a later day takes the place of the opening forgotten, so the days before are still drawn. A file or a sync (CSV, QIF, HomeBank, Actual, Finary) is usually imported the day the balance is typed, as the bank shows it at that moment: its rows of that day are already in it, and are stored at the instant it was typed (`manual_ledger::counted_days`). They are added to a balance typed afterwards for a past day, which may be the figure of that morning, and to the last figure of a bank whose account was taken over: nobody typed that one (`statement_entered_at` is null), and the bank read it during the day. A row of that day the bank books after the balance was typed cannot be told from the others: imported later, it is read as already counted. An account added at zero has no statement and stays the sum of its transactions. A loan is left out, its balance follows its schedule.

Accounts added before this rule got the same statement from V180 (SQLite V27) when they had no transaction yet. In a foreign currency it stands on the last point recorded, since the value in euros of an unchanged balance moves every day: rows dated before that day are read as already counted. An account whose balance was already replaced needs its balance typed again.

A statement is stored in EUR for good, so it needs the rate of the account's currency. Without one, adding a cash account with a balance, typing its balance and entering a statement on any account are refused with HTTP 422. A property or a securities account is added or edited all the same and has no point that day: the daily job writes it once there is a rate.

A balance typed in the account form is a statement dated today only when it differs from the current balance. The form sends the balance it was opened with, so saving a rename adds no statement and the ledger keeps following its transactions, even when one was stored while the form was being saved. Statements entered before the `source` column existed (`V151`) are `DERIVED` and are protected once entered again in the monthly history.

### Synced accounts

Manual transactions on a **synced** account (`account.isManual = false`) are recorded as
annotations. They never drive the account's balance, snapshot history, or investment positions.
This applies to accounts synced through Enable Banking, Trade Republic, wallets, and exchanges.
Provider sync owns their state, so a local entry cannot overwrite provider-written holdings,
balances, or snapshots. Finary-created accounts have `isManual = true`, so they keep the
transaction-derived path. The MCP `add_transaction` tool goes through the same service and
inherits the rule.

### Taking a synced account over by hand (#560)

A bank can keep listing an account it no longer refreshes: Enable Banking shows French livrets
(Livret A, LDDS) under PSD2 without serving their balance or movements. Ticking **Manual** in the
edit form of a synced **Enable Banking** cash-ledger account (`requisition_id IS NOT NULL`,
`AccountType.isLedger()`, excluding `LOAN`) turns it into a manual ledger:

- Eligibility is computed on the backend (`Account::can_be_taken_over`) and exposed on
  `AccountResponse.canTakeOver`. Only Enable Banking lists accounts it does not refresh, so
  the edit form hides the **Manual** checkbox and hint on non-Enable-Banking and non-ledger synced
  accounts. Sending `isManual: true` on any other synced account returns HTTP `400`
  (`ACCOUNT_TAKE_OVER_UNSUPPORTED`); editing a synced `LOAN` or `REAL_ESTATE` account ignores
  `isManual` and keeps it synced.
- Taking an account over clears its `requisition_id` (and `AccountConnectionService` ignores manual
  accounts when counting live accounts on an Enable Banking requisition), so deleting the last
  remaining synced sibling removes the requisition while Enable Banking still matches and skips the
  manual account by `external_account_id` or `(iban, currency)`.
- When snapshots exist, the first day of the newest run of equal snapshots becomes a `MANUAL`
  statement carrying the imported balance, preserving its `statement_entered_at` (or `created_at`
  when unset): a row of that day stored by then is in the balance. Enable Banking moves `created_at`
  with the balance (`snapshots::record_anew`) and leaves it when the same figure is served again. A
  deposit the balance counted while it was still pending is therefore added once it is booked. The
  daily job copies a balance the bank stopped refreshing onto every later day;
  those copies stay `DERIVED` for the rebuild. Every older snapshot becomes `MANUAL` too, so the
  rebuild keeps the history the bank reported.
- When no snapshot exists yet: a zero-balance account inserts no statement (so manual deposits
  entered before the switch count from zero); a non-zero balance anchors on `last_synced_at`
  (falling back to `created_at`) instead of `now`.
- A sync of a foreign account that found no EUR rate left no snapshot. When it stored rows, the
  statement is its own balance, on the day of `last_synced_at`: the balance counts them already. A
  card may also be listed without a balance, which leaves no snapshot either and a stored balance
  that does not count those rows: `balance_counts` takes the nearer of the last snapshot and of that
  snapshot plus the rows. Within 1% of the snapshot, the gap may be the move of the rate alone: the
  rows are added then, so a small purchase on a card served without a rate can count twice.
- The balance is recomputed with `computeManualLedgerBalance`: the statement plus every row booked
  after it, the annotations entered before the switch included. The history is rebuilt from there.
- Enable Banking skips a manual account it still lists: no balance overwrite, no row import.

Every other connector but Finary, which writes only where the member maps each import, leaves alone an
account it imported that the member converted to an SCPI or a peer loan (`accounts::kept_by_hand`, #1349): while the bank still lists it, a sync writes no balance,
holding, transaction or snapshot on it. The type decides, not `is_manual` alone, which accounts
synced since an old version can still carry. Such an account does not stand for another one that
shares its IBAN: it is matched last, and a sidecar connector that finds no other by IBAN gives the bank's
account its own. Enable Banking still skips it then, as any manual account: the uid changes with the
consent, so that IBAN is all that says the account is the converted one. The pockets of a converted
Revolut wallet leave it and count on their own, since it no longer carries their sum.

Only the form's checkbox does this. The MCP `update_account` tool has no such choice, so an edit
through it never takes a synced account over. Unticking **Manual** later does not give the account back to
the bank: the flag only moves from synced to manual.

### Holdings derivation (investment accounts)

`HoldingComputeService.recomputeHoldings(account)` is called after every manual transaction add, edit, or delete on a **manual** investment account (PEA, COMPTE_TITRES, CRYPTO, ASSURANCE_VIE, PER, PRECIOUS_METALS, or BROKERAGE). Synced investment accounts preserve provider-owned positions when manual transaction annotations change:

1. Fetches all BUY/SELL transactions for the account, ordered by date ASC.
2. Groups by ticker: `net quantity = Σ(BUY qty) − Σ(SELL qty)`.
3. Computes `averageBuyIn` as VWAP across all BUY transactions for each ticker, **fees included**: `Σ(qty·price + fees) / Σ(qty)` (null fees treated as zero). SELL rows never affect the average.
4. Upserts `AccountHolding` for tickers where `qty > 0`.
5. Deletes `AccountHolding` for tickers where `qty ≤ 0`.
6. Labels each surviving position with the **most recent** transaction (date ASC, last write wins) that carries a non-blank `name`. The update is guarded by a null check, so a nameless manual transaction never erases a name already set by bank sync (OpenFIGI).

All existing holdings are loaded upfront (one query) to avoid N+1 lookups.

### Manual transactions survive re-syncs

A sync only updates or deletes the rows a sync stored (`is_manual = false`). Manual transactions are preserved across any sync.

### REST endpoints

| Method | Path | Description |
|--------|------|-------------|
| `POST` | `/api/accounts/{id}/transactions` | Add a manual transaction (returns 201) |
| `PUT` | `/api/accounts/{id}/transactions/{txId}` | Edit a manual transaction |
| `DELETE` | `/api/accounts/{id}/transactions/{txId}` | Delete a manual transaction (returns 204) |

`DELETE` validates that the transaction is manual (`isManual = true`). Synced transactions cannot be deleted via this endpoint.

### Category editing on synced transactions

Bank-synced transactions (`isManual = false`) are read-only for amount, date, and counterparty, but their **category can be changed inline**:

- The category chip in the transaction list opens the existing category picker (Dialog on desktop,
  bottom-sheet on mobile — the same component used by the manual-transaction edit flow).
- On confirm, the change is persisted via the existing `PUT /api/accounts/{id}/transactions/{txId}/category`
  endpoint, which stamps `transaction.category_manual = true` on the row.
- Because `category_manual = true`, the categorization engine will never overwrite this choice
  during re-sync or retro-apply (see `docs/features/budget-rules.md`).
- The full edit modal (amount, date, description) remains gated to manual-only transactions.

### Frontend

`AddTransactionModal` is account-type-aware. It is an Astryx dialog built on `DialogForm`
(see [the frontend convention](../conventions/frontend.md#astryx)); the direction is a
`SegmentedControl` and the date an Astryx `DateInput`.

**Cash accounts (CHECKING, SAVINGS, LEP, OTHER):**
- Date, Deposit/Withdrawal, Description, Amount (always positive — the direction sets the sign), Category (optional; a searchable Selector grouped by kind, a bottom sheet on a phone, pre-filled from the existing category when editing)

**Investment accounts (PEA, COMPTE_TITRES, CRYPTO, ASSURANCE_VIE, PER, PRECIOUS_METALS, BROKERAGE):**
- Date, Buy/Sell, **Ticker ou ISIN** (a ticker like `IWDA.AS` or a 12-char ISIN like `IE00B4L5Y983`), Name (auto-filled from existing holdings when the ticker matches; otherwise resolved from the ISIN backend-side), Quantity, Price per unit, **Fees (optional, folded into the PMP)**, and the total under them once it can be computed. A precious-metals account picks its product from the catalogue in a Selector, with a Retry button when the catalogue failed.

Amounts take a comma or a point. Saving checks each field and writes what is missing or wrong
under it (no date, no ticker or product, a quantity of zero, a negative price or fee, no
description, an amount of zero), then focuses the first; a refusal from the server stays in the
dialog, which stays open.

The Transactions list groups rows by booking date. Headings stay compact for a single-year list;
when the visible list spans multiple calendar years, every heading includes its year. It shows a
"Manuel" badge on manual entries and a delete button (only for manual entries). For manual
instrument rows without a name, it combines the `txType` enum with the canonical ticker through
frontend i18n. Provider descriptions on synced transactions remain unchanged. Tapping a row opens
a detail sheet/dialog; for synced transactions the **category chip there is tappable** and opens
the category picker, while all other fields remain display-only.

Changing a manual description, including one imported from a CSV statement, refreshes the
merchant label and brand shown in the list and details. A name with no matching brand clears
the previous logo. The edit keeps the category unless the member selects another one.

After submit, `useAddTransaction` / `useUpdateTransaction` / `useDeleteTransaction` hooks invalidate `accounts` (covering the account list, portfolio, account detail, transactions, holdings, account history, and realized P&L), `dashboard`, `history`, `pnl`, `net-worth-intraday`, `analysis`, `goals`, `dividends`, and `budget` queries.

### Key files

| File | Role |
|------|------|
| `backend-rs/migrations/V24__manual_transactions.sql` | Schema extension (is_manual, tx_type, ticker, quantity, price_per_unit) |
| `backend-rs/migrations/V36__transaction_security_name.sql` | Adds `transaction.name` (position label) |
| `backend-rs/src/ledger/model.rs` | Enum (DEPOSIT, WITHDRAWAL, BUY, SELL, DIVIDEND, FEE, INTEREST) |
| `backend-rs/src/ledger/holding_compute.rs` | Derives holdings (qty, VWAP, **name**) from BUY/SELL transactions |
| `backend-rs/src/ledger/manual_transactions.rs` | Orchestrates add/edit/delete + re-derivation; persists `fees`; delegates ISIN/ticker/description to `InstrumentFieldResolver` |
| `InstrumentFieldResolver.java` | Shared ISIN→ticker/name resolver with language-neutral persisted descriptions (reused by the CSV importer) |
| `TransactionAmountCalculator.java` | Single source of truth for the signed `amount` incl. fees |
| `backend-rs/migrations/V53__transaction_fees.sql` | Adds `transaction.fees` (folds into the PMP) |
| `backend-rs/src/market/openfigi.rs` | `isIsin()` detection + `resolve()` ISIN→ticker+name (shared with bank sync) |
| `backend-rs/src/accounts/service.rs` | POST/DELETE `/accounts/{id}/transactions` |
| `TransactionRepository.java` | `deleteByAccountIdAndIsManualFalse`, `sumAmountByAccountId`, `findByAccountIdAndTxTypeInOrderByDateAsc` |
| `frontend/src/components/shared/AddTransactionModal.tsx` | Account-type-aware form modal |
| `frontend/src/components/shared/TransactionsList.tsx` | Localized transaction-type fallbacks, date grouping with unambiguous historical years, manual badge, and delete button |
| `frontend/src/features/accounts/hooks.ts` | `useAddTransaction`, `useDeleteTransaction` |

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Derive balance from transactions, anchored on statements | Keeps single source of truth; avoids divergence between manual entries and computed balance | Letting users set balance directly (leads to inconsistency with transactions) |
| `is_manual` flag on transaction | Minimal schema change; syncs can cleanly skip manual rows | Separate `manual_transaction` table (more joins, more complex) |
| Delete-synced-rows-except-manual on re-sync | Manual data survives any number of re-syncs | Timestamped merge (more complex, edge cases with overlapping date ranges) |
| VWAP for averageBuyIn | Standard financial convention for cost basis | FIFO (more complex, requires ordered lot tracking) |

## Gotchas / Pitfalls

- **Investment account balance is NOT recomputed** from manual transactions. Only the holdings (positions) are derived. The account's `currentBalance` is set by the price scheduler (qty × live price). This is intentional for investment accounts.
- **Synced transactions cannot be deleted**: The DELETE endpoint checks `isManual`. Attempting to delete a synced transaction returns 403.
- **Category is the only editable field on synced transactions.** Amount, date, counterparty, and description are read-only for bank-synced rows. Only the category can be changed via the inline chip picker. Stamping `category_manual = true` makes the choice durable across re-syncs and retro-apply runs.
- **Holdings recomputation is full**: Every add/delete triggers a full re-derivation for that account (all tickers). This is fast in practice since investment accounts rarely have hundreds of tickers.
- **The backend never localizes ticker-based descriptions.** `ManualTransactionService` stores
  the effective name, or the canonical ticker when no name exists. The API already exposes
  `txType`; `TransactionsList` translates that enum for manual ticker rows with no name.
  Cash transactions with no ticker and synced provider descriptions keep their supplied text.

## Tests

- `HoldingComputeServiceTest` — 11 unit tests: BUY-only, multi-BUY VWAP, BUY+SELL, fully-sold position, null ticker/quantity skipping, multiple tickers, existing holding update, plus position name = newest transaction's name and name-preserved-when-transactions-have-none.
- `ManualTransactionServiceTest` (`tests/integration/ledger/manual_transactions.rs`) — manual cash add (balance anchored via the helper + snapshots rebuilt), synced cash add (transaction saved, balance/snapshots untouched), investment add (holdings recomputed, for both manual and synced accounts), non-owned account rejection, manual delete, synced-account delete (no reconstruct), synced-transaction delete rejection, not-found rejection, ISIN input → resolved ticker/name/description, plain-ticker uppercased with the user "Nom" winning, omitted/blank currency defaulting to the account currency, explicit foreign currency converting the balance without snapshot drift, blank currency on update preserving the stored currency, and HTTP endpoint rollback with 422 on missing FX rate.
- `FinaryPersistenceHelperTest` (`tests/integration/ledger/manual_ledger.rs`) — statement preservation: hand-entered snapshots survive a rebuild (never deleted, dates skipped, no derived row before the oldest statement, a manual today wins over the anchor); balance anchoring (no statement → sum of every transaction, statement → statement plus later transactions, foreign-currency anchor converted back, foreign-currency transactions converted into the account currency with 422 on missing/zero rate).
- `AddTransactionModal.test.tsx` — the fields per account type, the product picker, edit seeds, and the checks: missing cash fields, a mark cleared by typing, a withdrawal saved as money out under its category, a server refusal kept in the open dialog.
- `TransactionsList.test.tsx` — localized BUY, SELL, DIVIDEND, FEE, and INTEREST fallbacks, provider-description preservation, localized search, date-heading behavior, and one account's ledger by month (the next month with a transaction, a search across every month, no account name, the title left to a tab).
- `OpenFigiIsinConverterTest` — 4 unit tests for the `isIsin()` detector: valid ISINs, case/whitespace normalization, rejects tickers/non-ISIN strings, rejects null/blank.
