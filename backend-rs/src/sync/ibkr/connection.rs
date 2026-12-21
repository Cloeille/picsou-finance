//! IbkrConnection and IbkrConnectionRepository: one row per member holding the encrypted Flex
//! token and query id, the last sync outcome and instant.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

use crate::db::{self, DbExec, DbFromRow, DbHandle};

#[derive(Debug, Clone, PartialEq, Eq, DbFromRow)]
pub struct IbkrConnection {
    pub id: i64,
    pub member_id: i64,
    /// CryptoEncryption ciphertext of the Flex Web Service token.
    pub token: String,
    /// CryptoEncryption ciphertext of the Flex Query id.
    pub query_id: String,
    /// "CONNECTED", "ERROR" or "REAUTH_REQUIRED" (the last sync outcome).
    pub status: String,
    pub last_synced_at: Option<DateTime<Utc>>,
    /// A reconnect or a token refusal invalidates imports already in flight.
    pub credentials_generation: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub const STATUS_ERROR: &str = "ERROR";
/// IBKR refused the token. Reconnecting or a later successful retry clears the prompt.
pub const STATUS_REAUTH_REQUIRED: &str = "REAUTH_REQUIRED";

const COLUMNS: &str = "id, member_id, token, query_id, status, last_synced_at, \
     credentials_generation, created_at, updated_at";

pub async fn find_by_member<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> sqlx::Result<Option<IbkrConnection>> {
    db::query_as(&format!(
        "SELECT {COLUMNS} FROM ibkr_connection WHERE member_id = $1"
    ))
    .bind(member_id)
    .fetch_optional(db)
    .await
}

/// Stores or replaces the member's credentials (already encrypted) with status CONNECTED; the
/// last sync instant of a replaced row is kept and the credentials generation moves on.
pub async fn upsert_credentials<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    token: &str,
    query_id: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    db::query(
        "INSERT INTO ibkr_connection (member_id, token, query_id, status, created_at, updated_at) \
         VALUES ($1, $2, $3, 'CONNECTED', $4, $4) \
         ON CONFLICT (member_id) DO UPDATE SET token = EXCLUDED.token, query_id = EXCLUDED.query_id, \
         status = 'CONNECTED', credentials_generation = ibkr_connection.credentials_generation + 1, \
         updated_at = EXCLUDED.updated_at",
    )
    .bind(member_id)
    .bind(token)
    .bind(query_id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// Records a successful sync.
pub async fn mark_synced<'e>(db: impl DbExec<'e>, id: i64, now: DateTime<Utc>) -> sqlx::Result<()> {
    db::query(
        "UPDATE ibkr_connection SET status = 'CONNECTED', last_synced_at = $2, updated_at = $2 \
         WHERE id = $1",
    )
    .bind(id)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// Whether the connection still has the credentials generation an import started with; on
/// PostgreSQL the row stays locked until the caller's transaction ends, so a reconnection waits
/// for the import's commit or rollback.
pub async fn still_owned<'e>(db: impl DbExec<'e>, id: i64, generation: i32) -> sqlx::Result<bool> {
    let result = db::query(
        "UPDATE ibkr_connection SET updated_at = updated_at WHERE id = $1 \
         AND credentials_generation = $2",
    )
    .bind(id)
    .bind(generation)
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// The last day the account's trade history was fetched through, None before its first import.
pub async fn trades_fetched_through<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Option<NaiveDate>> {
    db::query_scalar("SELECT fetched_through FROM ibkr_trade_history WHERE account_id = $1")
        .bind(account_id)
        .fetch_optional(db)
        .await
}

/// Records that the account's trade history was fetched through `date`.
pub async fn mark_trades_fetched<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    date: NaiveDate,
) -> sqlx::Result<()> {
    db::query(
        "INSERT INTO ibkr_trade_history (account_id, fetched_through) VALUES ($1, $2) \
         ON CONFLICT (account_id) DO UPDATE SET fetched_through = EXCLUDED.fetched_through",
    )
    .bind(account_id)
    .bind(date)
    .execute(db)
    .await?;
    Ok(())
}

/// Forgets the trade-history progress of the member's IBKR accounts: after a reconnection, each
/// is asked again from its opening (another login or query may cover other dates).
pub async fn clear_trades_fetched<'e>(db: impl DbExec<'e>, member_id: i64) -> sqlx::Result<()> {
    db::query(
        "DELETE FROM ibkr_trade_history WHERE account_id IN (SELECT id FROM account \
         WHERE member_id = $1 AND substr(external_account_id, 1, 5) = 'ibkr_')",
    )
    .bind(member_id)
    .execute(db)
    .await?;
    Ok(())
}

/// A refusal invalidates older replies even for the same token. Bump the generation in
/// the status write, so an import that has already locked the row finishes before it,
/// and an import that has not locked it yet must discard its reply. A failed daily retry
/// cannot downgrade a recorded refusal to a generic error.
pub async fn mark_error<'e>(
    db: impl DbExec<'e>,
    id: i64,
    generation: i32,
    status: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<bool> {
    let result = db::query(
        "UPDATE ibkr_connection SET status = $3, updated_at = $4, \
         credentials_generation = credentials_generation + $5 \
         WHERE id = $1 AND credentials_generation = $2 \
         AND (status <> 'REAUTH_REQUIRED' OR $3 = 'REAUTH_REQUIRED')",
    )
    .bind(id)
    .bind(generation)
    .bind(status)
    .bind(now)
    .bind(i32::from(status == STATUS_REAUTH_REQUIRED))
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Whether a stored connection was there to delete.
pub async fn delete_by_member<'e>(db: impl DbExec<'e>, member_id: i64) -> sqlx::Result<bool> {
    let result = db::query("DELETE FROM ibkr_connection WHERE member_id = $1")
        .bind(member_id)
        .execute(db)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// Records each day's cash of an IBKR account (base currency), replacing a day already stored:
/// a later statement of the same day is the more recent figure.
pub async fn record_cash_days(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    days: &[(NaiveDate, Decimal)],
) -> sqlx::Result<()> {
    for (date, cash) in days {
        db::query(
            "INSERT INTO ibkr_cash_history (account_id, date, cash_eur) VALUES ($1, $2, $3) \
             ON CONFLICT (account_id, date) DO UPDATE SET cash_eur = EXCLUDED.cash_eur",
        )
        .bind(account_id)
        .bind(*date)
        .bind(*cash)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Every stored day's cash of an IBKR account, by date.
pub async fn cash_history<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<BTreeMap<NaiveDate, Decimal>> {
    let rows: Vec<(NaiveDate, Decimal)> = db::query_as(
        "SELECT date, cash_eur FROM ibkr_cash_history WHERE account_id = $1 ORDER BY date",
    )
    .bind(account_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}
