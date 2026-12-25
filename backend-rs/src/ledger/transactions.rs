//! The ingestion, deduplication and valuation subset of TransactionRepository. Budget and
//! cashflow aggregates belong to track T3.

use std::collections::{HashMap, VecDeque};

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::{Decimal, RoundingStrategy};

use super::model::{
    Account, NewTransaction, TRANSACTION_COLUMNS, TRANSACTION_RETURNING, Transaction,
    TransactionType,
};
use crate::db::{DbExec, DbFromRow, DbHandle};

fn select(filter: &str) -> String {
    format!("SELECT {TRANSACTION_COLUMNS} FROM \"transaction\" t WHERE {filter}")
}

pub async fn find_by_id_and_account<'e>(
    db: impl DbExec<'e>,
    id: i64,
    account_id: i64,
) -> sqlx::Result<Option<Transaction>> {
    crate::db::query_as(&select("t.id = $1 AND t.account_id = $2"))
        .bind(id)
        .bind(account_id)
        .fetch_optional(db)
        .await
}

/// [`find_by_id_and_account`] for a request that rewrites the row: it stays locked until the
/// transaction ends. Taken before the account's lock, as an import changes rows, then balances.
pub async fn lock_by_id_and_account<'e>(
    db: impl DbExec<'e>,
    id: i64,
    account_id: i64,
) -> sqlx::Result<Option<Transaction>> {
    crate::db::query_as(&format!(
        "{} FOR UPDATE",
        select("t.id = $1 AND t.account_id = $2")
    ))
    .bind(id)
    .bind(account_id)
    .fetch_optional(db)
    .await
}

/// [`lock_by_id_and_account`] for a sync that corrects the row while it holds the member's. Not FOR
/// UPDATE: a repayment being linked holds the row's key share, and may still wait for the member.
pub async fn lock_to_correct<'e>(
    db: impl DbExec<'e>,
    id: i64,
    account_id: i64,
) -> sqlx::Result<Option<Transaction>> {
    crate::db::query_as(&format!(
        "{} FOR NO KEY UPDATE",
        select("t.id = $1 AND t.account_id = $2")
    ))
    .bind(id)
    .bind(account_id)
    .fetch_optional(db)
    .await
}

/// Counts the taxes and fees a source sent for an account in the budget, or leaves them out of it.
pub async fn set_synced_charges_neutral<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    neutral: bool,
) -> sqlx::Result<()> {
    crate::db::query(
        "UPDATE \"transaction\" SET budget_neutral = $2 \
         WHERE account_id = $1 AND is_manual = false AND type IN ('TAX', 'FEE') \
           AND budget_neutral <> $2",
    )
    .bind(account_id)
    .bind(neutral)
    .execute(db)
    .await?;
    Ok(())
}

/// Those of the rows no member filed by hand, as they are now, locked until the transaction ends:
/// what an automatic pass may still file. [`update`] writes the whole row, and a sync may have corrected
/// it since the pass read it: the pass writes this version, or checks that the row is still the same.
pub async fn lock_not_filed_by_hand<'e>(
    db: impl DbExec<'e>,
    ids: &[i64],
) -> sqlx::Result<HashMap<i64, Transaction>> {
    let rows: Vec<Transaction> = crate::db::query_as(&format!(
        "{} ORDER BY t.id FOR UPDATE",
        select("t.id = ANY($1) AND t.category_manual = false")
    ))
    .bind(ids)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|t| (t.id, t)).collect())
}

/// A transaction on any account the member owns.
pub async fn find_by_id_and_member<'e>(
    db: impl DbExec<'e>,
    id: i64,
    member_id: i64,
) -> sqlx::Result<Option<Transaction>> {
    crate::db::query_as(&select(
        "t.id = $1 AND EXISTS (SELECT 1 FROM account a WHERE a.id = t.account_id AND a.member_id = $2 AND a.deleted_at IS NULL)",
    ))
    .bind(id)
    .bind(member_id)
    .fetch_optional(db)
    .await
}

pub async fn find_by_ids_and_member<'e>(
    db: impl DbExec<'e>,
    ids: &[i64],
    member_id: i64,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as(&format!(
        "{} ORDER BY t.id",
        select(
            "t.id = ANY($1) AND EXISTS (SELECT 1 FROM account a WHERE a.id = t.account_id AND a.member_id = $2 AND a.deleted_at IS NULL)"
        )
    ))
    .bind(ids)
    .bind(member_id)
    .fetch_all(db)
    .await
}

/// The account's ledger, newest first (ties by id, newest first).
pub async fn find_by_account_newest_first<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as(&format!(
        "{} ORDER BY t.date DESC, t.id DESC",
        select("t.account_id = $1")
    ))
    .bind(account_id)
    .fetch_all(db)
    .await
}

/// The synced (non-manual) rows of the account, optionally dated from a day on.
pub async fn find_synced_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    from: Option<NaiveDate>,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as(&format!(
        "{} ORDER BY t.id",
        select("t.account_id = $1 AND t.is_manual = false AND ($2::date IS NULL OR t.date >= $2)")
    ))
    .bind(account_id)
    .bind(from)
    .fetch_all(db)
    .await
}

/// Batched counterpart of [`find_synced_by_account`]: the synced (non-manual) ledger of every
/// account in `account_ids`, in one round-trip, ordered by account then row id.
pub async fn find_synced_by_accounts<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> sqlx::Result<Vec<Transaction>> {
    if account_ids.is_empty() {
        return Ok(Vec::new());
    }
    crate::db::query_as(&format!(
        "{} ORDER BY t.account_id, t.id",
        select("t.account_id = ANY($1) AND t.is_manual = false")
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await
}

/// Both bank importers compare these fields only. Keep the two identifiers distinct:
/// an older connector may have persisted the original id in either column.
#[derive(DbFromRow)]
pub(super) struct StoredMovement {
    pub date: NaiveDate,
    pub amount: Decimal,
    pub description: String,
    pub external_id: Option<String>,
    pub external_transaction_id: Option<String>,
    pub native_currency: String,
}

pub(super) async fn synced_for_import<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    from: Option<NaiveDate>,
) -> sqlx::Result<Vec<StoredMovement>> {
    crate::db::query_as(
        "SELECT date, amount, description, external_id, external_transaction_id, native_currency \
         FROM \"transaction\" \
         WHERE account_id = $1 AND is_manual = false AND ($2::date IS NULL OR date >= $2) ORDER BY id",
    )
    .bind(account_id)
    .bind(from)
    .fetch_all(db)
    .await
}

/// Rows of the accounts dated within [from, to], oldest first.
pub async fn find_by_accounts_between<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
    from: NaiveDate,
    to: NaiveDate,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as(&format!(
        "{} ORDER BY t.date, t.id",
        select("t.account_id = ANY($1) AND t.date BETWEEN $2 AND $3")
    ))
    .bind(account_ids)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// The date of the oldest synced row of the member's visible accounts stored since `since`.
pub async fn oldest_synced_since<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    since: DateTime<Utc>,
) -> sqlx::Result<Option<NaiveDate>> {
    crate::db::query_scalar(
        "SELECT MIN(t.date) FROM \"transaction\" t JOIN account a ON a.id = t.account_id \
         WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.hidden = false \
         AND t.is_manual = false AND t.created_at >= $2",
    )
    .bind(member_id)
    .bind(since)
    .fetch_one(db)
    .await
}

/// The account's trade rows of the given types, oldest first.
pub async fn find_by_account_and_tx_types<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    types: &[TransactionType],
) -> sqlx::Result<Vec<Transaction>> {
    let types: Vec<&str> = types.iter().map(|t| t.as_str()).collect();
    crate::db::query_as(&format!(
        "{} ORDER BY t.date, t.id",
        select("t.account_id = $1 AND t.tx_type = ANY($2)")
    ))
    .bind(account_id)
    .bind(types.as_slice())
    .fetch_all(db)
    .await
}

/// The currencies the account's rows were entered in.
pub async fn native_currencies<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<String>> {
    crate::db::query_scalar(
        "SELECT DISTINCT native_currency FROM \"transaction\" WHERE account_id = $1 \
         AND native_currency IS NOT NULL",
    )
    .bind(account_id)
    .fetch_all(db)
    .await
}

/// The date of the newest synced row of the account.
pub async fn latest_synced_date<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Option<NaiveDate>> {
    crate::db::query_scalar(
        "SELECT MAX(date) FROM \"transaction\" WHERE account_id = $1 AND is_manual = false",
    )
    .bind(account_id)
    .fetch_one(db)
    .await
}

pub async fn exists_by_account_and_external_id<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    external_id: &str,
) -> sqlx::Result<bool> {
    crate::db::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM \"transaction\" WHERE account_id = $1 AND external_id = $2)",
    )
    .bind(account_id)
    .bind(external_id)
    .fetch_one(db)
    .await
}

pub async fn find_by_account_and_external_id<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    external_id: &str,
) -> sqlx::Result<Option<Transaction>> {
    crate::db::query_as(&select("t.account_id = $1 AND t.external_id = $2"))
        .bind(account_id)
        .bind(external_id)
        .fetch_optional(db)
        .await
}

/// The sum of every row of the account (zero without any).
pub async fn sum_amount<'e>(db: impl DbExec<'e>, account_id: i64) -> sqlx::Result<Decimal> {
    let sum = if db.is_sqlite() {
        "COALESCE(dec_sum(amount), '0') AS amount"
    } else {
        "COALESCE(SUM(amount), 0)"
    };
    crate::db::query_scalar(&format!(
        "SELECT {sum} FROM \"transaction\" WHERE account_id = $1"
    ))
    .bind(account_id)
    .fetch_one(db)
    .await
}

/// The sum of every row of the account, grouped by `native_currency`.
pub async fn sum_amount_by_currency<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<(String, Decimal)>> {
    let sum = if db.is_sqlite() {
        "COALESCE(dec_sum(amount), '0') AS amount"
    } else {
        "COALESCE(SUM(amount), 0)"
    };
    crate::db::query_as(&format!(
        "SELECT native_currency, {sum} FROM \"transaction\" WHERE account_id = $1 \
         GROUP BY native_currency ORDER BY native_currency"
    ))
    .bind(account_id)
    .fetch_all(db)
    .await
}

/// The sum of the rows booked after a statement typed on date at entered_at: later days, and
/// the same day's rows created after it.
pub async fn sum_amount_after_statement<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    date: NaiveDate,
    entered_at: DateTime<Utc>,
) -> sqlx::Result<Decimal> {
    let sum = if db.is_sqlite() {
        "COALESCE(dec_sum(amount), '0') AS amount"
    } else {
        "COALESCE(SUM(amount), 0)"
    };
    crate::db::query_scalar(&format!(
        "SELECT {sum} FROM \"transaction\" WHERE account_id = $1 \
         AND (date > $2 OR (date = $2 AND created_at > $3))"
    ))
    .bind(account_id)
    .bind(date)
    .bind(entered_at)
    .fetch_one(db)
    .await
}

/// The sum of the rows booked after a statement typed on date at entered_at, grouped by
/// `native_currency`: later days, and the same day's rows created after it.
pub async fn sum_amount_by_currency_after_statement<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    date: NaiveDate,
    entered_at: DateTime<Utc>,
) -> sqlx::Result<Vec<(String, Decimal)>> {
    let sum = if db.is_sqlite() {
        "COALESCE(dec_sum(amount), '0') AS amount"
    } else {
        "COALESCE(SUM(amount), 0)"
    };
    crate::db::query_as(&format!(
        "SELECT native_currency, {sum} FROM \"transaction\" WHERE account_id = $1 \
         AND (date > $2 OR (date = $2 AND created_at > $3)) \
         GROUP BY native_currency ORDER BY native_currency"
    ))
    .bind(account_id)
    .bind(date)
    .bind(entered_at)
    .fetch_all(db)
    .await
}

/// The sum, by currency, of the rows a sync stored on the account after `instant`; empty without any.
pub async fn sum_synced_after<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    instant: DateTime<Utc>,
) -> sqlx::Result<Vec<(String, Decimal)>> {
    let sum = if db.is_sqlite() {
        "COALESCE(dec_sum(amount), '0') AS amount"
    } else {
        "COALESCE(SUM(amount), 0)"
    };
    crate::db::query_as(&format!(
        "SELECT native_currency, {sum} FROM \"transaction\" \
         WHERE account_id = $1 AND is_manual = false AND created_at > $2 \
         GROUP BY native_currency ORDER BY native_currency"
    ))
    .bind(account_id)
    .bind(instant)
    .fetch_all(db)
    .await
}

/// The sum of the rows dated after date.
pub async fn sum_amount_after<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    date: NaiveDate,
) -> sqlx::Result<Decimal> {
    let sum = if db.is_sqlite() {
        "COALESCE(dec_sum(amount), '0') AS amount"
    } else {
        "COALESCE(SUM(amount), 0)"
    };
    crate::db::query_scalar(&format!(
        "SELECT {sum} FROM \"transaction\" WHERE account_id = $1 AND date > $2"
    ))
    .bind(account_id)
    .bind(date)
    .fetch_one(db)
    .await
}

/// A stored external id of one of the member's rows (findStoredExternalIds*).
#[derive(Debug, Clone, PartialEq, Eq, DbFromRow)]
pub struct StoredExternalId {
    pub id: i64,
    pub external_id: String,
    pub account_id: i64,
    pub description: String,
}

/// The member's rows carrying one of the external ids.
pub async fn stored_external_ids<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    external_ids: &[String],
) -> sqlx::Result<Vec<StoredExternalId>> {
    crate::db::query_as(
        "SELECT t.id, t.external_id, t.account_id, t.description FROM \"transaction\" t \
         JOIN account a ON a.id = t.account_id \
         WHERE a.member_id = $1 AND a.deleted_at IS NULL AND t.external_id = ANY($2) ORDER BY t.id",
    )
    .bind(member_id)
    .bind(external_ids)
    .fetch_all(db)
    .await
}

/// Match legs on the member's accounts selected at the start of an import.
/// Soft deletion during the import leaves the unique (account_id, external_id)
/// keys in place, so those legs must still count on retry.
pub(crate) async fn stored_leg_keys<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    account_ids: &[i64],
    external_ids: &[String],
) -> sqlx::Result<Vec<(i64, String)>> {
    crate::db::query_as(
        "SELECT t.account_id, t.external_id FROM \"transaction\" t JOIN account a ON a.id = t.account_id \
         WHERE a.member_id = $1 AND t.account_id = ANY($2) AND t.external_id = ANY($3)",
    )
    .bind(member_id)
    .bind(account_ids)
    .bind(external_ids)
    .fetch_all(db)
    .await
}

const INSERT: &str = "INSERT INTO \"transaction\" (account_id, date, description, amount, type, category, category_id, \
     category_manual, counterparty, merchant_label, merchant_brand_id, external_id, native_currency, created_at, \
     is_manual, budget_neutral, external_transaction_id, tx_type, ticker, name, quantity, price_per_unit, fees) VALUES ";

fn bind_insert<'q>(
    query: crate::db::DbQuery<'q>,
    tx: &NewTransaction,
    now: DateTime<Utc>,
) -> crate::db::DbQuery<'q> {
    query
        .bind(tx.account_id)
        .bind(tx.date)
        .bind(&tx.description)
        .bind(tx.amount)
        .bind(&tx.kind)
        .bind(&tx.category)
        .bind(tx.category_id)
        .bind(tx.category_manual)
        .bind(&tx.counterparty)
        .bind(&tx.merchant_label)
        .bind(tx.merchant_brand_id)
        .bind(&tx.external_id)
        .bind(&tx.native_currency)
        .bind(now)
        .bind(tx.is_manual)
        .bind(tx.budget_neutral)
        .bind(&tx.external_transaction_id)
        .bind(tx.tx_type)
        .bind(&tx.ticker)
        .bind(&tx.name)
        .bind(tx.quantity)
        .bind(tx.price_per_unit)
        .bind(tx.fees)
}

pub async fn insert<'e>(
    db: impl DbExec<'e>,
    tx: &NewTransaction,
    now: DateTime<Utc>,
) -> sqlx::Result<Transaction> {
    let sql = format!(
        "{INSERT}($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,$23) RETURNING {TRANSACTION_RETURNING}"
    );
    let row = bind_insert(crate::db::query(&sql), tx, now)
        .fetch_one(db)
        .await?;
    Transaction::from_row(&row)
}

pub(crate) const INSERT_BATCH_SIZE: usize = 32;

/// Importers already own the transaction and need no returned rows. Keep input order for
/// same-day entries and stay under 999 parameters even on SQLite builds with a low limit.
pub(crate) async fn insert_batch(
    conn: &mut DbHandle<'_>,
    rows: &[NewTransaction],
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    for chunk in rows.chunks(INSERT_BATCH_SIZE) {
        let sql = format!("{INSERT}{}", crate::db::values_list(chunk.len(), 23));
        let mut query = crate::db::query(&sql);
        for row in chunk {
            query = bind_insert(query, row, now);
        }
        query.execute(&mut *conn).await?;
    }
    Ok(())
}

/// Writes every mutable column of a loaded row back (JPA save).
pub async fn update<'e>(db: impl DbExec<'e>, tx: &Transaction) -> sqlx::Result<Transaction> {
    write_back(db, tx, "category_id = $8, category_manual = $9", None).await
}

/// [`update`] for a bank sync, which rewrites rows it read a moment earlier. The category is
/// written only when the sync changed it from `read_category`, the one it read, and nobody filed
/// the row since: a member who files, corrects or clears a category meanwhile keeps that choice.
pub async fn update_synced<'e>(
    db: impl DbExec<'e>,
    tx: &Transaction,
    read_category: Option<i64>,
) -> sqlx::Result<Transaction> {
    // A row without a category is nobody's choice, even one flagged as filed by hand (the interest
    // of a peer loan).
    let filed_here = "$27 AND category_id IS NOT DISTINCT FROM $28 \
                      AND (category_manual = false OR category_id IS NULL)";
    let category = format!(
        "category_id = CASE WHEN {filed_here} THEN $8 ELSE category_id END, \
         category_manual = CASE WHEN {filed_here} THEN $9 ELSE category_manual END"
    );
    write_back(db, tx, &category, Some(read_category)).await
}

async fn write_back<'e>(
    db: impl DbExec<'e>,
    tx: &Transaction,
    category: &str,
    read_category: Option<Option<i64>>,
) -> sqlx::Result<Transaction> {
    let sql = format!(
        "UPDATE \"transaction\" SET account_id = $2, date = $3, description = $4, amount = $5, type = $6, \
         category = $7, {category}, counterparty = $10, merchant_label = $11, \
         merchant_brand_id = $12, ai_suggested_category_id = $13, ai_confidence = $14, external_id = $15, \
         recurring_series_id = $16, native_currency = $17, is_manual = $18, budget_neutral = $19, \
         external_transaction_id = $20, tx_type = $21, ticker = $22, name = $23, quantity = $24, \
         price_per_unit = $25, fees = $26 WHERE id = $1 RETURNING {TRANSACTION_RETURNING}"
    );
    let mut query = crate::db::query_as(&sql)
        .bind(tx.id)
        .bind(tx.account_id)
        .bind(tx.date)
        .bind(&tx.description)
        .bind(tx.amount)
        .bind(&tx.kind)
        .bind(&tx.category)
        .bind(tx.category_id)
        .bind(tx.category_manual)
        .bind(&tx.counterparty)
        .bind(&tx.merchant_label)
        .bind(tx.merchant_brand_id)
        .bind(tx.ai_suggested_category_id)
        .bind(tx.ai_confidence)
        .bind(&tx.external_id)
        .bind(tx.recurring_series_id)
        .bind(&tx.native_currency)
        .bind(tx.is_manual)
        .bind(tx.budget_neutral)
        .bind(&tx.external_transaction_id)
        .bind(tx.tx_type)
        .bind(&tx.ticker)
        .bind(&tx.name)
        .bind(tx.quantity)
        .bind(tx.price_per_unit)
        .bind(tx.fees);
    if let Some(read) = read_category {
        query = query.bind(tx.category_id != read).bind(read);
    }
    query.fetch_one(db).await
}

pub async fn delete<'e>(db: impl DbExec<'e>, id: i64) -> sqlx::Result<()> {
    crate::db::query("DELETE FROM \"transaction\" WHERE id = $1")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// The date of the oldest synced row of the account.
pub async fn earliest_synced_date<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Option<NaiveDate>> {
    crate::db::query_scalar(
        "SELECT MIN(date) FROM \"transaction\" WHERE account_id = $1 AND is_manual = false",
    )
    .bind(account_id)
    .fetch_one(db)
    .await
}

/// Leaves an immediate-debit card's synced rows out of every budget (#667): the current account
/// it draws on carries each purchase too, and that line is the one counted. `drawn_on` are the
/// current accounts this sync wrote, in the card's currency, that may be that account. Only the
/// card's rows dated from the day all of them hold synced rows are left out: the card's own
/// account is one of them, and any older purchase may have no copy there, so it stays the only
/// trace. Every other synced row of the card counts again, so the rows come back once no such
/// account remains (deleted here, taken over by hand). Manual rows are the member's own and keep
/// counting. Nothing else sets the flag on such a card. Returns the date rows are left out from,
/// None when none are.
pub async fn leave_card_copies_out_of_budget(
    conn: &mut DbHandle<'_>,
    account: &Account,
    drawn_on: &[i64],
) -> sqlx::Result<Option<NaiveDate>> {
    if !account.is_immediate_debit_card() {
        return Ok(None);
    }
    let mut since: Option<NaiveDate> = None;
    for id in drawn_on {
        if let Some(date) = earliest_synced_date(&mut *conn, *id).await? {
            since = Some(since.map_or(date, |s| s.max(date)));
        }
    }
    crate::db::query(
        "UPDATE \"transaction\" SET budget_neutral = ($2::date IS NOT NULL AND date >= $2) \
         WHERE account_id = $1 AND is_manual = false \
         AND budget_neutral <> ($2::date IS NOT NULL AND date >= $2)",
    )
    .bind(account.id)
    .bind(since)
    .execute(&mut *conn)
    .await?;
    Ok(since)
}

/// Stored rows found again by day, amount and label, for a source that names its operations by no id.
/// A row it still reports is updated where it stands, never deleted and inserted again: its category,
/// recurring series, recognised dividend or peer loan is the member's, or a later pass's, and the
/// source knows nothing of it.
pub struct StoredByContent {
    rows: HashMap<(NaiveDate, Decimal, String), VecDeque<Transaction>>,
}

/// The amount is compared at the column's scale, as both engines round it when they store it.
fn content(date: NaiveDate, amount: Decimal, label: &str) -> (NaiveDate, Decimal, String) {
    let stored = amount.round_dp_with_strategy(8, RoundingStrategy::MidpointAwayFromZero);
    (date, stored.normalize(), label.to_owned())
}

impl StoredByContent {
    pub fn of(mut stored: Vec<Transaction>) -> Self {
        // Of identical rows, the one that carries the most is found first: the source may report
        // fewer of them than before.
        stored.sort_by_key(|row| {
            (
                !row.category_manual,
                row.tx_type.is_none(),
                row.category_id.is_none(),
                row.recurring_series_id.is_none(),
                row.id,
            )
        });
        let mut rows: HashMap<_, VecDeque<_>> = HashMap::new();
        for row in stored {
            rows.entry(content(row.date, row.amount, &row.description))
                .or_default()
                .push_back(row);
        }
        Self { rows }
    }

    /// The stored copy of a reported row. Each is taken once.
    pub fn take(&mut self, date: NaiveDate, amount: Decimal, label: &str) -> Option<Transaction> {
        self.rows
            .get_mut(&content(date, amount, label))?
            .pop_front()
    }

    /// The rows the source no longer reports.
    pub fn left(self) -> Vec<Transaction> {
        self.rows.into_values().flatten().collect()
    }
}

/// Makes the account's synced rows those a source without ids reports, all of them: see
/// [`StoredByContent`]. Manual rows stay. A new row is stored at `now`, or on a day of `counted` at
/// the instant it gives ([`super::manual_ledger::counted_days`]).
pub async fn replace_synced(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    reported: &[NewTransaction],
    counted: &HashMap<NaiveDate, DateTime<Utc>>,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    let mut stored =
        StoredByContent::of(find_synced_by_account(&mut *conn, account_id, None).await?);
    for row in reported {
        let Some(mut kept) = stored.take(row.date, row.amount, &row.description) else {
            let at = counted.get(&row.date).copied().unwrap_or(now);
            insert(&mut *conn, row, at).await?;
            continue;
        };
        if kept.kind != row.kind
            || kept.category != row.category
            || kept.native_currency != row.native_currency
        {
            kept.kind.clone_from(&row.kind);
            kept.category.clone_from(&row.category);
            kept.native_currency.clone_from(&row.native_currency);
            update_synced(&mut *conn, &kept, kept.category_id).await?;
        }
    }
    let gone: Vec<i64> = stored.left().iter().map(|row| row.id).collect();
    crate::db::query("DELETE FROM \"transaction\" WHERE id = ANY($1)")
        .bind(&gone)
        .execute(&mut *conn)
        .await?;
    Ok(())
}
