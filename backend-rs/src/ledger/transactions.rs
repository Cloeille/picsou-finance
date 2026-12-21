//! The ingestion, deduplication and valuation subset of TransactionRepository. Budget and
//! cashflow aggregates belong to track T3.

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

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

/// Row-locked counterpart of `find_by_id_and_account`, for writers serializing against sync.
pub async fn find_by_id_and_account_for_update<'e>(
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

/// `find_by_id_and_member`, row-locked for writers such as peer-loan linking and merges.
pub async fn find_by_id_and_member_for_update<'e>(
    db: impl DbExec<'e>,
    id: i64,
    member_id: i64,
) -> sqlx::Result<Option<Transaction>> {
    crate::db::query_as(&format!(
        "{} FOR UPDATE",
        select(
            "t.id = $1 AND EXISTS (SELECT 1 FROM account a WHERE a.id = t.account_id AND a.member_id = $2 AND a.deleted_at IS NULL)"
        )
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
}

pub(super) async fn synced_for_import<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    from: Option<NaiveDate>,
) -> sqlx::Result<Vec<StoredMovement>> {
    crate::db::query_as(
        "SELECT date, amount, description, external_id, external_transaction_id FROM \"transaction\" \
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

/// One alternate external id attached to a transaction on an account. The transaction's own
/// `external_id` stays the identifier it was first imported with; every later one lives here.
#[derive(Debug, Clone, PartialEq, Eq, DbFromRow)]
pub struct TransactionExternalIdAlias {
    pub transaction_id: i64,
    pub external_id: String,
    /// Explicitly approved as the same movement (manual merge or conflict MERGE).
    pub merge_confirmed: bool,
}

/// Every external-id alias of an account, oldest first so a deterministic lookup wins.
pub async fn find_external_id_aliases_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<TransactionExternalIdAlias>> {
    crate::db::query_as(
        "SELECT transaction_id, external_id, merge_confirmed FROM transaction_external_id_alias \
         WHERE account_id = $1 ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(db)
    .await
}

/// Records that `external_id` names `transaction_id` on `account_id`. An identifier already held
/// by the same row keeps its confirmation flag (or is upgraded when `merge_confirmed` is true),
/// and a conflicting identifier on another row is ignored: the import keeps that row's identity
/// rather than failing the whole sync.
pub async fn record_external_id_alias<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    transaction_id: i64,
    external_id: &str,
    merge_confirmed: bool,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    crate::db::query(
        "INSERT INTO transaction_external_id_alias \
         (account_id, transaction_id, external_id, created_at, merge_confirmed) \
         VALUES ($1, $2, $3, $4, $5) \
         ON CONFLICT (account_id, external_id) DO UPDATE SET \
         merge_confirmed = transaction_external_id_alias.merge_confirmed OR excluded.merge_confirmed \
         WHERE transaction_external_id_alias.transaction_id = excluded.transaction_id",
    )
    .bind(account_id)
    .bind(transaction_id)
    .bind(external_id)
    .bind(now)
    .bind(merge_confirmed)
    .execute(db)
    .await?;
    Ok(())
}

/// An imported line kept aside until the member says whether it names an existing transaction or
/// is a distinct movement. It is not a ledger transaction and never enters budget totals.
#[derive(Debug, Clone, PartialEq, crate::db::DbFromRow)]
pub struct TransactionImportConflict {
    pub id: i64,
    pub account_id: i64,
    pub external_id: String,
    pub date: NaiveDate,
    pub description: String,
    pub amount: Decimal,
    pub native_currency: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub async fn find_import_conflicts_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<TransactionImportConflict>> {
    crate::db::query_as(
        "SELECT id, account_id, external_id, date, description, amount, native_currency, \
         created_at, updated_at FROM transaction_import_conflict WHERE account_id = $1 ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(db)
    .await
}

pub async fn find_import_conflict_by_id_and_account<'e>(
    db: impl DbExec<'e>,
    id: i64,
    account_id: i64,
) -> sqlx::Result<Option<TransactionImportConflict>> {
    crate::db::query_as(
        "SELECT id, account_id, external_id, date, description, amount, native_currency, \
         created_at, updated_at FROM transaction_import_conflict WHERE id = $1 AND account_id = $2",
    )
    .bind(id)
    .bind(account_id)
    .fetch_optional(db)
    .await
}

/// One incoming line to hold for explicit resolution.
pub struct NewImportConflict<'a> {
    pub account_id: i64,
    pub external_id: &'a str,
    pub date: NaiveDate,
    pub description: &'a str,
    pub amount: Decimal,
    pub native_currency: &'a str,
    pub now: DateTime<Utc>,
}

/// Records or refreshes one pending incoming line, keyed by the account and derived identifier.
pub async fn upsert_import_conflict<'e>(
    db: impl DbExec<'e>,
    conflict: &NewImportConflict<'_>,
) -> sqlx::Result<()> {
    crate::db::query(
        "INSERT INTO transaction_import_conflict \
         (account_id, external_id, date, description, amount, native_currency, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $7) \
         ON CONFLICT (account_id, external_id) DO UPDATE SET \
         date = excluded.date, description = excluded.description, amount = excluded.amount, \
         native_currency = excluded.native_currency, updated_at = excluded.updated_at",
    )
    .bind(conflict.account_id)
    .bind(conflict.external_id)
    .bind(conflict.date)
    .bind(conflict.description)
    .bind(conflict.amount)
    .bind(conflict.native_currency)
    .bind(conflict.now)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn delete_import_conflict<'e>(db: impl DbExec<'e>, id: i64) -> sqlx::Result<()> {
    crate::db::query("DELETE FROM transaction_import_conflict WHERE id = $1")
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Pending imported lines of the member's live accounts, for the sync status badge.
pub async fn count_import_conflicts_by_member<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> sqlx::Result<i64> {
    crate::db::query_scalar(
        "SELECT count(*) FROM transaction_import_conflict c \
         JOIN account a ON a.id = c.account_id AND a.deleted_at IS NULL \
         WHERE a.member_id = $1",
    )
    .bind(member_id)
    .fetch_one(db)
    .await
}

/// Drops a pending conflict for an identifier that is now recognised as an existing row.
pub async fn clear_import_conflict<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    external_id: &str,
) -> sqlx::Result<()> {
    crate::db::query(
        "DELETE FROM transaction_import_conflict WHERE account_id = $1 AND external_id = $2",
    )
    .bind(account_id)
    .bind(external_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Drops every pending conflict of an account omitted from a complete statement.
pub async fn clear_import_conflicts_for_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<()> {
    crate::db::query("DELETE FROM transaction_import_conflict WHERE account_id = $1")
        .bind(account_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Releases an alias before an explicitly distinct transaction claims that identifier.
pub async fn delete_external_id_alias<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    external_id: &str,
) -> sqlx::Result<()> {
    crate::db::query(
        "DELETE FROM transaction_external_id_alias WHERE account_id = $1 AND external_id = $2",
    )
    .bind(account_id)
    .bind(external_id)
    .execute(db)
    .await?;
    Ok(())
}

/// A stored external id of one of the member's rows (findStoredExternalIds*).
#[derive(Debug, Clone, PartialEq, Eq, DbFromRow)]
pub struct StoredExternalId {
    pub id: i64,
    pub external_id: String,
    pub account_id: i64,
}

/// The member's rows carrying one of the external ids.
pub async fn stored_external_ids<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    external_ids: &[String],
) -> sqlx::Result<Vec<StoredExternalId>> {
    crate::db::query_as(
        "SELECT t.id, t.external_id, t.account_id FROM \"transaction\" t JOIN account a ON a.id = t.account_id \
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
    crate::db::query_as(&format!(
        "UPDATE \"transaction\" SET account_id = $2, date = $3, description = $4, amount = $5, type = $6, \
         category = $7, category_id = $8, category_manual = $9, counterparty = $10, merchant_label = $11, \
         merchant_brand_id = $12, ai_suggested_category_id = $13, ai_confidence = $14, external_id = $15, \
         recurring_series_id = $16, native_currency = $17, is_manual = $18, budget_neutral = $19, \
         external_transaction_id = $20, tx_type = $21, ticker = $22, name = $23, quantity = $24, \
         price_per_unit = $25, fees = $26 WHERE id = $1 RETURNING {TRANSACTION_RETURNING}"
    ))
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
    .bind(tx.fees)
    .fetch_one(db)
    .await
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

/// Replaces the checking accounts written by the latest complete snapshot for an
/// immediate-debit card.
pub async fn replace_card_budget_sources(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    current_account_ids: &[i64],
) -> sqlx::Result<()> {
    crate::db::query("DELETE FROM lbp_card_budget_source WHERE account_id = $1")
        .bind(account_id)
        .execute(&mut *conn)
        .await?;
    for current_account_id in current_account_ids {
        crate::db::query(
            "INSERT INTO lbp_card_budget_source (account_id, current_account_id) \
             VALUES ($1, $2) ON CONFLICT (account_id, current_account_id) DO NOTHING",
        )
        .bind(account_id)
        .bind(current_account_id)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// The latest snapshot's checking accounts for an immediate-debit card's budget cutoff.
pub async fn find_card_budget_sources<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<i64>> {
    crate::db::query_scalar(
        "SELECT s.current_account_id FROM lbp_card_budget_source s \
         JOIN account a ON a.id = s.current_account_id AND a.deleted_at IS NULL \
             AND a.type = 'CHECKING' \
         WHERE s.account_id = $1 ORDER BY s.current_account_id",
    )
    .bind(account_id)
    .fetch_all(db)
    .await
}

/// Forgets a card's snapshot sources and any card references to a closed checking account.
pub async fn delete_card_budget_sources_for_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<()> {
    crate::db::query(
        "DELETE FROM lbp_card_budget_source \
         WHERE account_id = $1 OR current_account_id = $1",
    )
    .bind(account_id)
    .execute(db)
    .await?;
    Ok(())
}

/// Leaves an immediate-debit card's synced rows out of every budget (#667): the current account
/// it draws on carries each purchase too, and that line is the one counted. `drawn_on` are the
/// current accounts this sync wrote that may be that account. Only the card's rows dated from
/// the day all of them hold synced rows are left out: the card's own account is one of them, and
/// any older purchase may have no copy there, so it stays the only trace. Every other synced row
/// of the card counts again, so the rows come back once no such account remains (deleted here,
/// taken over by hand). Manual rows are the member's own and keep counting. Nothing else sets the
/// flag on such a card. Returns the date rows are left out from, None when none are.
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

/// Deletes the account's synced rows (all, or dated from a day on), keeping manual ones.
pub async fn delete_synced_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    from: Option<NaiveDate>,
) -> sqlx::Result<u64> {
    Ok(crate::db::query(
        "DELETE FROM \"transaction\" WHERE account_id = $1 AND is_manual = false AND ($2::date IS NULL OR date >= $2)",
    )
    .bind(account_id)
    .bind(from)
    .execute(db)
    .await?
    .rows_affected())
}
