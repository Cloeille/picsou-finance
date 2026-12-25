//! AccountHoldingRepository and AccountService.upsertHolding / pruneHoldings.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::db::DbHandle;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use super::accounts;
use super::model::{
    AccountHolding, AccountType, BITVAVO_EXTERNAL_ID, HOLDING_COLUMNS, HOLDING_RETURNING,
    HoldingDraft, PRICE_TYPE_SQL,
};
use crate::db::DbExec;
use crate::error::AppResult;

fn select(filter: &str) -> String {
    format!("SELECT {HOLDING_COLUMNS} FROM account_holding h WHERE {filter}")
}

/// findByAccount_Id, in id order.
pub async fn find_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<AccountHolding>> {
    crate::db::query_as(&format!("{} ORDER BY h.id", select("h.account_id = $1")))
        .bind(account_id)
        .fetch_all(db)
        .await
}

/// Holdings for a batch of accounts in one query, grouped by account id in id order.
pub async fn find_by_accounts<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> sqlx::Result<HashMap<i64, Vec<AccountHolding>>> {
    if account_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<AccountHolding> = crate::db::query_as(&format!(
        "{} ORDER BY h.account_id, h.id",
        select("h.account_id = ANY($1)")
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await?;
    let mut by_account: HashMap<i64, Vec<AccountHolding>> = HashMap::new();
    for row in rows {
        by_account.entry(row.account_id).or_default().push(row);
    }
    Ok(by_account)
}

/// The accounts among `account_ids` that hold at least one line, whatever its quantity: the
/// dashboard's `has_holdings` test, without loading the lines.
pub async fn account_ids_with_holdings<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> sqlx::Result<HashSet<i64>> {
    if account_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let ids: Vec<i64> = crate::db::query_scalar(
        "SELECT DISTINCT h.account_id FROM account_holding h WHERE h.account_id = ANY($1)",
    )
    .bind(account_ids)
    .fetch_all(db)
    .await?;
    Ok(ids.into_iter().collect())
}

/// Sorts holdings by `current_price DESC NULLS FIRST, id ASC` using exact `Decimal` order
/// (matching PostgreSQL's `ORDER BY h.current_price DESC, h.id` even when SQLite stores prices
/// as canonical `TEXT`).
fn sort_by_price_desc(rows: &mut [AccountHolding]) {
    rows.sort_by(|a, b| match (a.current_price, b.current_price) {
        (None, None) => a.id.cmp(&b.id),
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(pa), Some(pb)) => pb.cmp(&pa).then_with(|| a.id.cmp(&b.id)),
    });
}

/// findByAccountIdOrderByCurrentPriceDesc (nulls first, as PostgreSQL sorts DESC).
pub async fn find_by_account_by_price_desc<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<AccountHolding>> {
    let mut rows: Vec<AccountHolding> =
        crate::db::query_as(&format!("{} ORDER BY h.id", select("h.account_id = $1")))
            .bind(account_id)
            .fetch_all(db)
            .await?;
    sort_by_price_desc(&mut rows);
    Ok(rows)
}

pub async fn find_by_account_and_ticker<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    ticker: &str,
) -> sqlx::Result<Option<AccountHolding>> {
    crate::db::query_as(&format!(
        "{} ORDER BY h.id LIMIT 1",
        select("h.account_id = $1 AND h.ticker = $2")
    ))
    .bind(account_id)
    .bind(ticker)
    .fetch_optional(db)
    .await
}

/// Positions with a positive quantity on live accounts among account_ids.
pub async fn find_positive_by_accounts<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> sqlx::Result<Vec<AccountHolding>> {
    let qty_pred = if db.is_sqlite() {
        "dec_cmp(h.quantity, '0') > 0"
    } else {
        "h.quantity > 0"
    };
    crate::db::query_as(&format!(
        "SELECT {HOLDING_COLUMNS} FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE a.id = ANY($1) AND a.deleted_at IS NULL AND {qty_pred} ORDER BY h.id"
    ))
    .bind(account_ids)
    .fetch_all(db)
    .await
}

/// Whether the account has a holding and the member owns or co-owns it.
pub async fn exists_for_readable_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    member_id: i64,
) -> sqlx::Result<bool> {
    crate::db::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE h.account_id = $1 AND a.deleted_at IS NULL AND (a.member_id = $2 OR EXISTS (SELECT 1 FROM account_ownership o \
         WHERE o.account_id = $1 AND o.member_id = $2)))",
    )
    .bind(account_id)
    .bind(member_id)
    .fetch_one(db)
    .await
}

/// Distinct tickers on live accounts, optionally filtered by the type used for pricing.
pub async fn distinct_tickers<'e>(
    db: impl DbExec<'e>,
    account_type: Option<(AccountType, bool)>,
) -> sqlx::Result<Vec<String>> {
    let filter = match account_type {
        None => String::new(),
        Some((_, false)) => format!(" AND {PRICE_TYPE_SQL} = $1::account_type"),
        Some((_, true)) => format!(" AND {PRICE_TYPE_SQL} <> $1::account_type"),
    };
    let sql = format!(
        "SELECT DISTINCT h.ticker FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE h.ticker IS NOT NULL AND a.deleted_at IS NULL{filter} ORDER BY h.ticker"
    );
    let query = crate::db::query_scalar(&sql);
    match account_type {
        Some((t, _)) => query.bind(t).bind(BITVAVO_EXTERNAL_ID).fetch_all(db).await,
        None => query.fetch_all(db).await,
    }
}

/// distinct_tickers(db, None) without the lines of accounts never priced from market quotes
/// (providers::NEVER_MARKET_PRICED and synced Linxea contracts): their fund codes are quoted
/// nowhere. Their ISINs stay in distinct_isins, whose history the holding chart shows.
pub async fn distinct_market_priced_tickers<'e>(db: impl DbExec<'e>) -> sqlx::Result<Vec<String>> {
    crate::db::query_scalar(
        "SELECT DISTINCT h.ticker FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE h.ticker IS NOT NULL AND a.deleted_at IS NULL \
         AND (a.provider IS NULL OR NOT (a.provider = ANY($1))) \
         AND (a.is_manual = true OR a.external_account_id IS NULL \
              OR SUBSTR(a.external_account_id, 1, LENGTH($2)) <> $2) \
         ORDER BY h.ticker",
    )
    .bind(super::providers::NEVER_MARKET_PRICED)
    .bind(super::model::LINXEA_EXTERNAL_ID_PREFIX)
    .fetch_all(db)
    .await
}

/// Distinct ISINs held on live non-crypto accounts: the lines priced by ISIN (#701).
pub async fn distinct_isins<'e>(db: impl DbExec<'e>) -> sqlx::Result<Vec<String>> {
    crate::db::query_scalar(&format!(
        "SELECT DISTINCT h.isin FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE h.isin IS NOT NULL AND a.deleted_at IS NULL AND {PRICE_TYPE_SQL} <> $1::account_type \
         ORDER BY h.isin"
    ))
    .bind(AccountType::Crypto)
    .bind(BITVAVO_EXTERNAL_ID)
    .fetch_all(db)
    .await
}

/// Remembers that `ticker` names the instrument `isin` (#703), filling the ISIN of a
/// security_profile row that has none, or seeding a row with that identity only. The ISIN must
/// be normalised. A ticker that already names another ISIN keeps it: the first ISIN recorded
/// for a ticker wins (security_profile.ticker is unique).
pub async fn record_ticker_isin<'e>(
    db: impl DbExec<'e>,
    ticker: &str,
    isin: &str,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    crate::db::query(
        "INSERT INTO security_profile (ticker, asset_type, isin, status, created_at, updated_at) \
         VALUES ($1, 'UNKNOWN', $2, 'NEVER_FETCHED', $3, $3) \
         ON CONFLICT (ticker) DO UPDATE SET isin = EXCLUDED.isin, updated_at = EXCLUDED.updated_at \
         WHERE security_profile.isin IS NULL",
    )
    .bind(ticker.to_uppercase())
    .bind(isin)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// Gives each line that has no ISIN its own ticker when that ticker already has the shape of a
/// non-crypto ISIN, or the ISIN security_profile records for its ticker (#703), matching the V156
/// backfill so a line built from manual trades is priced by ISIN like a synced one. `account_id`
/// narrows it to one account; `None` covers every live manual account. Crypto accounts and Trade
/// Republic's `XF000...` crypto pseudo-ISINs are never linked.
pub async fn link_known_isins<'e>(
    db: impl DbExec<'e>,
    account_id: Option<i64>,
) -> sqlx::Result<u64> {
    let scope = match account_id {
        Some(_) => "a.id = $2",
        None => "a.is_manual = true AND a.deleted_at IS NULL",
    };
    let ticker_is_isin = if db.is_sqlite() {
        "length(UPPER(TRIM(account_holding.ticker))) = 12 \
         AND UPPER(TRIM(account_holding.ticker)) GLOB '[A-Z][A-Z][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][A-Z0-9][0-9]' \
         AND UPPER(TRIM(account_holding.ticker)) NOT LIKE 'XF000%'"
    } else {
        "UPPER(TRIM(account_holding.ticker)) ~ '^[A-Z]{2}[A-Z0-9]{9}[0-9]$' \
         AND UPPER(TRIM(account_holding.ticker)) NOT LIKE 'XF000%'"
    };
    let sql = format!(
        "UPDATE account_holding SET isin = CASE \
         WHEN ({ticker_is_isin}) THEN UPPER(TRIM(account_holding.ticker)) \
         ELSE (SELECT p.isin FROM security_profile p \
         WHERE p.ticker = UPPER(TRIM(account_holding.ticker)) AND p.isin IS NOT NULL \
         AND p.isin NOT LIKE 'XF000%') END \
         WHERE isin IS NULL \
         AND EXISTS (SELECT 1 FROM account a WHERE a.id = account_holding.account_id \
         AND a.type <> $1::account_type AND {scope}) \
         AND (({ticker_is_isin}) \
         OR EXISTS (SELECT 1 FROM security_profile p \
         WHERE p.ticker = UPPER(TRIM(account_holding.ticker)) AND p.isin IS NOT NULL \
         AND p.isin NOT LIKE 'XF000%'))"
    );
    let query = crate::db::query(&sql).bind(AccountType::Crypto);
    let query = match account_id {
        Some(id) => query.bind(id),
        None => query,
    };
    Ok(query.execute(db).await?.rows_affected())
}

pub async fn insert<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    holding: &HoldingDraft,
    now: DateTime<Utc>,
) -> sqlx::Result<AccountHolding> {
    crate::db::query_as(&format!(
        "INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, current_price, \
         quote_currency, provider_value_eur, provider_price_date, provider_pnl_eur, last_synced_at, \
         provider_wealth_tier, isin, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, \
         $13, $14, $14) RETURNING {HOLDING_RETURNING}"
    ))
    .bind(account_id)
    .bind(&holding.ticker)
    .bind(&holding.name)
    .bind(holding.quantity)
    .bind(holding.average_buy_in)
    .bind(holding.current_price)
    .bind(&holding.quote_currency)
    .bind(holding.provider_value_eur)
    .bind(holding.provider_price_date)
    .bind(holding.provider_pnl_eur)
    .bind(holding.last_synced_at)
    .bind(holding.provider_wealth_tier)
    .bind(&holding.isin)
    .bind(now)
    .fetch_one(db)
    .await
}

/// Writes every column of the draft over the holding id.
pub async fn update<'e>(
    db: impl DbExec<'e>,
    id: i64,
    holding: &HoldingDraft,
    now: DateTime<Utc>,
) -> sqlx::Result<AccountHolding> {
    crate::db::query_as(&format!(
        "UPDATE account_holding SET ticker = $2, name = $3, quantity = $4, average_buy_in = $5, \
         current_price = $6, quote_currency = $7, provider_value_eur = $8, provider_price_date = $9, \
         provider_pnl_eur = $10, last_synced_at = $11, provider_wealth_tier = $12, isin = $13, updated_at = $14 \
         WHERE id = $1 RETURNING {HOLDING_RETURNING}"
    ))
    .bind(id)
    .bind(&holding.ticker)
    .bind(&holding.name)
    .bind(holding.quantity)
    .bind(holding.average_buy_in)
    .bind(holding.current_price)
    .bind(&holding.quote_currency)
    .bind(holding.provider_value_eur)
    .bind(holding.provider_price_date)
    .bind(holding.provider_pnl_eur)
    .bind(holding.last_synced_at)
    .bind(holding.provider_wealth_tier)
    .bind(&holding.isin)
    .bind(now)
    .fetch_one(db)
    .await
}

pub async fn delete_by_account<'e>(db: impl DbExec<'e>, account_id: i64) -> sqlx::Result<u64> {
    Ok(
        crate::db::query("DELETE FROM account_holding WHERE account_id = $1")
            .bind(account_id)
            .execute(db)
            .await?
            .rows_affected(),
    )
}

pub async fn delete_by_account_except<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    keep_tickers: &[String],
) -> sqlx::Result<u64> {
    Ok(crate::db::query(
        "DELETE FROM account_holding WHERE account_id = $1 AND NOT (ticker = ANY($2))",
    )
    .bind(account_id)
    .bind(keep_tickers)
    .execute(db)
    .await?
    .rows_affected())
}

pub async fn delete_by_accounts_and_tickers<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
    tickers: &[String],
) -> sqlx::Result<u64> {
    Ok(crate::db::query(
        "DELETE FROM account_holding WHERE account_id = ANY($1) AND ticker = ANY($2)",
    )
    .bind(account_ids)
    .bind(tickers)
    .execute(db)
    .await?
    .rows_affected())
}

/// Replaces the account's holdings wholesale (delete, then insert each), the sidecar syncs' write.
pub async fn replace_all(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    holdings: &[HoldingDraft],
    now: DateTime<Utc>,
) -> sqlx::Result<Vec<AccountHolding>> {
    delete_by_account(&mut *conn, account_id).await?;
    let mut saved = Vec::with_capacity(holdings.len());
    for holding in holdings {
        saved.push(insert(&mut *conn, account_id, holding, now).await?);
    }
    Ok(saved)
}

/// AccountService.upsertHolding: updates quantity and price of the ticker's holding on the
/// member's account and keeps its cost basis, or creates it with the price as its baseline cost
/// (no P&L at first sync). 404 when the member does not own the account.
#[allow(clippy::too_many_arguments)]
pub async fn upsert_holding(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    member_id: i64,
    ticker: &str,
    name: Option<&str>,
    quantity: Decimal,
    current_price_eur: Option<Decimal>,
    now: DateTime<Utc>,
) -> AppResult<AccountHolding> {
    accounts::get_or_throw(&mut *conn, account_id, member_id).await?;
    if let Some(existing) = find_by_account_and_ticker(&mut *conn, account_id, ticker).await? {
        let mut draft = HoldingDraft::from(&existing);
        draft.quantity = quantity;
        draft.current_price = current_price_eur;
        draft.last_synced_at = Some(now);
        return Ok(update(&mut *conn, existing.id, &draft, now).await?);
    }
    let draft = HoldingDraft {
        ticker: ticker.to_owned(),
        name: name.map(str::to_owned),
        quantity,
        average_buy_in: current_price_eur,
        current_price: current_price_eur,
        last_synced_at: Some(now),
        ..HoldingDraft::default()
    };
    Ok(insert(&mut *conn, account_id, &draft, now).await?)
}

/// AccountService.pruneHoldings: drops the holdings whose ticker the latest sync no longer
/// reports as held; an empty keep set clears them all.
pub async fn prune_holdings<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    keep_tickers: &[String],
) -> sqlx::Result<u64> {
    if keep_tickers.is_empty() {
        delete_by_account(db, account_id).await
    } else {
        delete_by_account_except(db, account_id, keep_tickers).await
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;

    fn holding(id: i64, price: Option<&str>) -> AccountHolding {
        let ts = DateTime::from_timestamp(0, 0).expect("epoch");
        AccountHolding {
            id,
            account_id: 1,
            ticker: format!("T{id}"),
            name: None,
            quantity: Decimal::ONE,
            average_buy_in: None,
            current_price: price.map(|s| Decimal::from_str(s).expect("decimal")),
            quote_currency: None,
            provider_value_eur: None,
            provider_price_date: None,
            provider_pnl_eur: None,
            last_synced_at: None,
            provider_wealth_tier: None,
            isin: None,
            created_at: ts,
            updated_at: ts,
        }
    }

    #[test]
    fn sort_by_price_desc_matches_pg_nulls_first_and_exact_decimal() {
        let mut rows = vec![
            holding(1, Some("9.99")),
            holding(2, None),
            holding(3, Some("100.5")),
            holding(4, Some("100.50")),
            holding(5, None),
            holding(6, Some("20")),
        ];
        sort_by_price_desc(&mut rows);
        let ids: Vec<i64> = rows.into_iter().map(|h| h.id).collect();
        // NULLs first (ordered by id ASC), then exact Decimal DESC (100.5 == 100.50 -> id 3, 4; then 20; then 9.99).
        assert_eq!(ids, vec![2, 5, 3, 4, 6, 1]);
    }
}
