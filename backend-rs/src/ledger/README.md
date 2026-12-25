# ledger

The model every domain track reads and writes: accounts, holdings, transactions, balance snapshots, ownership shares, FX reads and the ingestion primitives (track L). It serves no endpoint.

## Conventions

- Rows are in `model` (`Account`, `AccountHolding`, `Transaction`, `BalanceSnapshot`, ...); enums store their Java names (`AccountType::as_str`, `FromStr`, sqlx encode/decode as text). Queries on the native PostgreSQL enums bind with `$1::account_type` / `$1::category_kind`.
- Repository functions take `impl crate::db::DbExec` (a pool, a connection or a transaction); a function that writes several rows takes `&mut DbHandle` so the caller owns the transaction.
- Account reads never return soft-deleted rows (Java's `@SQLRestriction`). Member scoping is an argument: use `accounts::get_or_throw(db, id, member_id)` for an owned account, `accounts::lock_or_throw` in a request that writes it or its days, `access::require_readable` / `access::require_owner` when co-owners are involved. Errors are `AppError` with Java's bodies (`accounts::account_not_found()`).
- Time is a parameter: `today: NaiveDate` (`state.clock.today()`) and `now: DateTime<Utc>` (`state.clock.now()`). Nothing here reads the system clock.
- A `Decimal` serializes as a JSON string by default (rust_decimal has no number mode without float); response fields need `#[serde(with = "rust_decimal::serde::arbitrary_precision")]` (`_option` for `Option`) to be written as Jackson writes BigDecimal, scale kept.
- `decimal` holds the BigDecimal semantics: `set_scale` (pads like setScale), `divide`, `divide64` / `multiply64` (MathContext.DECIMAL64), `pow64`.

## Plug-in points (`state.ledger`)

| Field | Trait | Default (Java with the provider absent) | Owner |
|---|---|---|---|
| `prices` | `prices::PriceRead` (`quotes`, `fx_rate_eur`, provided `quote`, `to_eur`) | `RecordedPrices`: last `price_snapshot` row within 7 days, no FX, no crypto | T4 (providers, cache, refresh; reuse `prices::last_known_prices` for the fallback) |
| `dividends` | `transfers::DividendClassifier` | `NoDividendClassifier` | T4 (`DividendReceiptService.classifyRecent`) |
| `connection_locks` | `locks::ConnectionLocks` | `MemberRowLock` (the member's `sidecar_session` for CIC, `family_member` for CORUM, Louve and Yomoni) | T5/T6 |
| `knowledge_base(&db)` | merchant knowledge base, loaded once | | |

## API by task

- **Accounts**: `accounts::{insert(NewAccount), update(&Account), set_balance, find_*, exists_soft_deleted_*, restore_soft_deleted_*}`; display order and collapse in `display_prefs`; members and the sync lock in `members::{lock, lock_or_throw}`.
- **Visibility and shares**: `access::{readable_accounts, readable_account_ids, share_for, shares_for, weigh, require_readable, require_owner, is_readable}`. Shares weight reads only; stored values stay at 100%.
- **Valuation**: `valuation::valuation(conn, prices, &account, today) -> Valuation { live_eur, invested_eur, all_priced, any_priced, any_stale }`, `live_balance_eur`, `signed_live_balance_eur` (LOAN negative), `invested_amount`, `cost_basis_of`, `provider_cost_basis_eur`, `quotes_for`. Loan math in `loans`, peer-loan math in `peer_loans`, provider classifications in `providers`.
- **Snapshots**: `valuation::upsert_snapshot(conn, &SnapshotContext, &account, balance_eur, date)` (invested = current cost basis) and `upsert_snapshot_from_native` (converts, refreshes a MANUAL row's native figure); `upsert_statement_from_native` for a balance the member enters (`statement_invested`): an account without lines invests the entered balance on any day (entering it again repairs a point stored with today's cost basis); on a past day, one with lines or a synced insurer contract with a cost basis keeps the known invested amount of the point that day, else the one its two synced or daily neighbours share, else claims no gain (invested = balance); a loan and a peer loan keep their own; `snapshots::upsert(conn, account_id, balance, invested, date, now)` when the caller has the invested amount; reads in `snapshots`. `purchase_history::refresh` carries a REAL_ESTATE or LOAN account back before its own history, from its purchase or its schedule; `forget` drops those points.
- **Holdings**: `holdings::{upsert_holding, prune_holdings, replace_all, insert, update, find_*}`; merging duplicate lines: `holding_dedup::vwap_merge`.
- **Transactions**: `transactions::{insert(NewTransaction), update, find_*, sum_*, latest_synced_date}`.
- **Ingestion**:
  - Enable Banking: `bank_import::window_start`, fetch, then `bank_import::import_fetched`. SimpleFIN: `bank_import::import_provided`. Both keep each row in the bank's native currency; neither edits an existing row.
  - Bank sidecars (Bnp, BoursoBank, Revolut, La Première Brique's wallet): `sidecar_import::import(conn, &account, &rows, &ctx, provider, now)` with `SidecarProvider::{Bnp, Bourso, Revolut, PremiereBrique}` and `ctx = categorize::load_context(&db, kb, member_id, now)` loaded once per sync. `sidecar_import::is_sidecar_key` derives every recognised prefix from `SidecarProvider::ALL` and is shared with `bank_import`.
  - After the commit: `transfers::after_import(&db, &*state.ledger.dividends, member_id, import_started, today, now)`, with `import_started` read from the clock before the first row is written (dividends, then `paypal::leave_paypal_copies_out_of_budget`, then internal-transfer pairing and the PayPal pass again, in one transaction; idempotent). Recategorizing runs `paypal::leave_all_paypal_copies_out_of_budget` over the whole history before its rules, then before `pair_all`, which ends with that pass. A pushed snapshot (`connectors::snapshot::write`) that corrects operations in place runs the PayPal pass in its own transaction, from the oldest one corrected; it gives back the redated rows alone.
  - Categorization: `categorize::{auto_categorize, enrich, apply, categories_by_slug, ensure_seeded, find_or_create_default}`; it never overrides an assigned category.
- **Manual entry**: `manual_transactions::{add_transaction, update_transaction, delete_transaction}` (TransactionRequest / TransactionResponse, recomputes holdings of investment accounts and the balance of ledger accounts), `holding_compute::recompute_holdings` (positions from BUY/SELL rows), `manual_ledger::{compute_manual_ledger_balance, reconstruct_snapshots_from_db}` (MANUAL snapshots anchor the rebuild and survive it).
- **Sidecar shared types**: `sidecar::{SidecarBank, SidecarErrorCode, SidecarTransaction, SourceSyncResult, SyncStatus}`, `sync_values`, `instrument::resolve`.
