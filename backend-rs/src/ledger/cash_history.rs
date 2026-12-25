//! The cash of a securities account day by day, as its provider's cash page gives it: what the
//! history reconstruction adds to the securities it replays (`reconstruct`). One row per day the
//! cash moved; the days in between carry the previous one, and the days before the first row have
//! no known cash.

use std::collections::{BTreeMap, HashMap};

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::db::{self, DbExec, DbHandle};

pub type CashByDay = BTreeMap<NaiveDate, Decimal>;

/// The stored cash of an account, IBKR's own table included; empty when none is known.
pub async fn of_account<'e>(db: impl DbExec<'e>, account_id: i64) -> sqlx::Result<CashByDay> {
    let rows: Vec<(NaiveDate, Decimal)> = db::query_as(
        "SELECT date, cash_eur FROM account_cash_history WHERE account_id = $1 \
         UNION ALL SELECT date, cash_eur FROM ibkr_cash_history WHERE account_id = $1",
    )
    .bind(account_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

/// The stored cash of the accounts given, in one round-trip. IBKR draws its own history and is
/// not read here.
pub async fn of_accounts<'e>(
    db: impl DbExec<'e>,
    account_ids: &[i64],
) -> sqlx::Result<HashMap<i64, CashByDay>> {
    if account_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, NaiveDate, Decimal)> = db::query_as(
        "SELECT account_id, date, cash_eur FROM account_cash_history WHERE account_id = ANY($1)",
    )
    .bind(account_ids)
    .fetch_all(db)
    .await?;
    let mut cash: HashMap<i64, CashByDay> = HashMap::new();
    for (account_id, date, cash_eur) in rows {
        cash.entry(account_id).or_default().insert(date, cash_eur);
    }
    Ok(cash)
}

/// The cash of a day: the last known figure, zero before the first one.
pub fn on(cash: &CashByDay, day: NaiveDate) -> Decimal {
    cash.range(..=day)
        .next_back()
        .map_or(Decimal::ZERO, |(_, cash)| *cash)
}

/// What is known once `read` joins `stored`: the provider's answer replaces everything from its
/// first day, and the older days stay (a page that shows a sliding window stops giving them).
pub fn merged(stored: &CashByDay, read: &CashByDay) -> CashByDay {
    let Some(first) = read.keys().next() else {
        return stored.clone();
    };
    stored
        .range(..first)
        .chain(read)
        .map(|(date, cash)| (*date, *cash))
        .collect()
}

/// What to store after a read: `after`, except on the days `kept`, whose drawn figure still counts
/// the cash of `before`. The stored cash of a day is thus always the one its figure counts, and a
/// later read that finds another one draws the day again.
pub fn keeping(after: &CashByDay, before: &CashByDay, kept: &[NaiveDate]) -> CashByDay {
    let mut cash = after.clone();
    // The day after a kept one goes on with the cash now known.
    for next in kept.iter().filter_map(|day| day.succ_opt()) {
        cash.entry(next).or_insert_with(|| on(after, next));
    }
    for day in kept {
        cash.insert(*day, on(before, *day));
    }
    cash
}

/// Stores `read` over the account's days from its first one, as [`merged`] does.
pub async fn store(conn: &mut DbHandle<'_>, account_id: i64, read: &CashByDay) -> sqlx::Result<()> {
    let Some(first) = read.keys().next() else {
        return Ok(());
    };
    db::query("DELETE FROM account_cash_history WHERE account_id = $1 AND date >= $2")
        .bind(account_id)
        .bind(*first)
        .execute(&mut *conn)
        .await?;
    let rows: Vec<(&NaiveDate, &Decimal)> = read.iter().collect();
    // 3 binds a row: well under SQLite's 999.
    for chunk in rows.chunks(200) {
        let values = (0..chunk.len())
            .map(|i| format!("(${}, ${}, ${})", 3 * i + 1, 3 * i + 2, 3 * i + 3))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "INSERT INTO account_cash_history (account_id, date, cash_eur) VALUES {values}"
        );
        let mut query = db::query(&sql);
        for (date, cash) in chunk {
            query = query.bind(account_id).bind(**date).bind(**cash);
        }
        query.execute(&mut *conn).await?;
    }
    Ok(())
}
