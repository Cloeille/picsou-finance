//! The days of a property or a loan before it was added to Picsou (#1490).
//!
//! A `REAL_ESTATE` account is worth its purchase price from its purchase date; a `LOAN` with a
//! schedule owes its borrowed amount from its start date, then the capital left after each
//! instalment. Both are written as DERIVED points, one per change (history is read by changes),
//! on the days before the account's own history (its first other point) and before today.
//!
//! Those points carry `carried_back`: [`refresh`] deletes them and writes them again wherever the
//! purchase, the schedule or the account's own history changes, so the curve never keeps a stale
//! one. Any other row (typed, synced, imported, the daily snapshot), or a carried-back day the
//! member typed a statement over, is never deleted, and the first one ends the fill.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

use super::accounts;
use super::decimal::{HALF_UP, set_scale};
use super::model::{Account, AccountType, Debt, SnapshotSource};
use super::prices::{PriceNeeds, PriceRead};
use super::{liabilities, loans, manual_ledger};
use crate::db::{AsDbHandle, Db, DbExec, DbHandle};

/// `balance_snapshot.balance` is a NUMERIC(20, 8).
const BALANCE_LIMIT: Decimal = Decimal::from_parts(0xD4A5_1000, 0xE8, 0, false, 0);

/// The native amounts to carry back for a property: its purchase price on its purchase date.
pub fn property_points(
    purchase_date: Option<NaiveDate>,
    purchase_price: Decimal,
) -> BTreeMap<NaiveDate, Decimal> {
    purchase_date
        .filter(|_| purchase_price > Decimal::ZERO)
        .map(|date| BTreeMap::from([(date, purchase_price)]))
        .unwrap_or_default()
}

/// The native amounts to carry back for a loan: the borrowed amount on its start date, then the
/// capital left after each instalment. None without a schedule (no dates, or terms it rejects).
pub fn loan_points(debt: &Debt, today: NaiveDate) -> BTreeMap<NaiveDate, Decimal> {
    let Some((start, end)) = debt
        .start_date
        .zip(debt.end_date)
        .filter(|_| loans::has_schedule(debt))
    else {
        return BTreeMap::new();
    };
    let Ok(out) = loans::try_compute(debt, today) else {
        return BTreeMap::new();
    };
    let mut points = BTreeMap::from([(start, debt.borrowed_amount)]);
    for row in out.schedule {
        // Repaid on its end date, even when the last instalment falls later in that month.
        points.insert(row.date.min(end), row.remaining_balance);
    }
    points
}

/// Carries `account` back again from what is stored: a property's purchase, a loan's schedule.
/// Called wherever those, or the account's own history, change: the property and loan forms, a
/// manual loan's rebuild from transactions, an import's rebuild, a sync's loan terms. Any other
/// account is left alone, and a loan that finances a property without a purchase date or price has
/// no points. Returns how many were written.
pub async fn refresh(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> sqlx::Result<u64> {
    if !matches!(
        account.account_type,
        AccountType::RealEstate | AccountType::Loan
    ) {
        return Ok(0);
    }
    // Locked before anything is read: a save waiting on another redraws from what that one stored.
    let Some((account_type, currency)) = lock(conn, account.id).await? else {
        return Ok(0);
    };
    let points = match account_type {
        AccountType::RealEstate => {
            let row: Option<(Option<NaiveDate>, Decimal)> = crate::db::query_as(
                "SELECT purchase_date, purchase_price FROM real_estate_metadata WHERE account_id = $1",
            )
            .bind(account.id)
            .fetch_optional(&mut *conn)
            .await?;
            row.map(|(date, price)| property_points(date, price))
                .unwrap_or_default()
        }
        AccountType::Loan if financed_property_is_undated(conn, account.id).await? => {
            BTreeMap::new()
        }
        AccountType::Loan => liabilities::debt_of_account(&mut *conn, account.id)
            .await?
            .map(|debt| loan_points(&debt, today))
            .unwrap_or_default(),
        _ => return Ok(0),
    };
    rewrite(conn, prices, account.id, &currency, &points, today, now).await
}

/// Carries back a property or a loan that has no carried-back point yet: one saved before this
/// existed, or while its currency had no rate. One that has some is left to [`refresh`]'s callers,
/// so a foreign currency's past is not converted again every day.
pub async fn fill_missing(
    db: &Db,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> sqlx::Result<u64> {
    if !matches!(
        account.account_type,
        AccountType::RealEstate | AccountType::Loan
    ) {
        return Ok(0);
    }
    let carried: i64 = crate::db::query_scalar(
        "SELECT COUNT(*) FROM balance_snapshot WHERE account_id = $1 AND carried_back = $2",
    )
    .bind(account.id)
    .bind(true)
    .fetch_one(db)
    .await?;
    if carried > 0 {
        return Ok(0);
    }
    let mut needs = PriceNeeds::default();
    needs.currency(&account.currency);
    prices.prefetch(&needs, today).await;
    let mut tx = db.begin().await?;
    let written = refresh(&mut tx.as_handle(), prices, account, today, now).await?;
    tx.commit().await?;
    Ok(written)
}

/// The loans that finance the property, in a stable order: their past follows its purchase, so
/// saving the property redraws them.
pub async fn loans_financing(
    conn: &mut DbHandle<'_>,
    property_id: i64,
) -> sqlx::Result<Vec<Account>> {
    let ids: Vec<i64> =
        crate::db::query_scalar("SELECT account_id FROM debt WHERE linked_account_id = $1")
            .bind(property_id)
            .fetch_all(&mut *conn)
            .await?;
    let mut loans = accounts::find_by_ids(&mut *conn, &ids).await?;
    loans.retain(|a| a.account_type == AccountType::Loan);
    loans.sort_by_key(|a| a.id);
    Ok(loans)
}

/// Whether the loan finances a property without a purchase date or price: carried back alone, the
/// debt would weigh on days the property is missing from.
async fn financed_property_is_undated(conn: &mut DbHandle<'_>, loan_id: i64) -> sqlx::Result<bool> {
    let property: Option<(Option<NaiveDate>, Option<Decimal>)> = crate::db::query_as(
        "SELECT m.purchase_date, m.purchase_price FROM debt d \
         JOIN account p ON p.id = d.linked_account_id AND p.type = 'REAL_ESTATE' \
         AND p.deleted_at IS NULL \
         LEFT JOIN real_estate_metadata m ON m.account_id = p.id WHERE d.account_id = $1",
    )
    .bind(loan_id)
    .fetch_optional(&mut *conn)
    .await?;
    Ok(property
        .is_some_and(|(date, price)| property_points(date, price.unwrap_or_default()).is_empty()))
}

/// Replaces the carried-back points of the account with `points` (native amounts, converted to EUR
/// at today's rate of its currency, as a rebuild converts), on the days before the account's own
/// history: its first point that is not carried back, or today (a manual loan's rebuild
/// can leave it no other point). They are only deleted when a point is due and
/// no rate converts it, or it does not fit the column. Nothing changes when the points are already those.
async fn rewrite(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account_id: i64,
    currency: &str,
    points: &BTreeMap<NaiveDate, Decimal>,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> sqlx::Result<u64> {
    // Any other row (typed, synced, imported, rebuilt or daily) is where the account's own history
    // starts.
    let first: Option<NaiveDate> = crate::db::query_scalar(
        "SELECT MIN(date) FROM balance_snapshot WHERE account_id = $1 \
         AND NOT (carried_back = $2 AND source = 'DERIVED')",
    )
    .bind(account_id)
    .bind(true)
    .fetch_one(&mut *conn)
    .await?;
    let bound = first.map_or(today, |d| d.min(today));
    let due: Vec<(NaiveDate, Decimal)> = points.range(..bound).map(|(d, a)| (*d, *a)).collect();
    let rate = if due.is_empty() {
        Decimal::ONE
    } else {
        match rate_to_eur(prices, currency).await {
            Some(rate) => rate,
            None => {
                // The stored ones may come from an older date, schedule or currency.
                tracing::warn!(
                    "No EUR rate for account {account_id} ({currency}) -- its days before it was \
                     added are not drawn"
                );
                forget(conn, account_id).await?;
                return Ok(0);
            }
        }
    };
    // To the column's scale, so both engines store the same figure. Terms that never repay can grow
    // past the column: nothing is drawn, and what was being saved still is.
    let Some(due) = due
        .into_iter()
        .map(|(date, amount)| Some((date, stored_balance(amount, rate)?)))
        .collect::<Option<Vec<_>>>()
    else {
        tracing::warn!(
            "Account {account_id} owes more than a balance can hold -- its days before it was \
             added are not drawn"
        );
        forget(conn, account_id).await?;
        return Ok(0);
    };
    let stored: Vec<(NaiveDate, Decimal)> = crate::db::query_as(
        "SELECT date, balance FROM balance_snapshot WHERE account_id = $1 AND carried_back = $2 \
         AND source = 'DERIVED' ORDER BY date",
    )
    .bind(account_id)
    .bind(true)
    .fetch_all(&mut *conn)
    .await?;
    // A sync redraws on every run: the same points stay as they are.
    if stored == due {
        return Ok(0);
    }
    forget(conn, account_id).await?;
    let mut written = 0;
    for chunk in due.chunks(100) {
        let sql = format!(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, \
             source, carried_back) VALUES {} ON CONFLICT (account_id, date) DO NOTHING",
            crate::db::values_list(chunk.len(), 7)
        );
        let mut query = crate::db::query(&sql);
        for &(date, eur) in chunk {
            query = query
                .bind(account_id)
                .bind(date)
                .bind(eur)
                .bind(eur)
                .bind(now)
                .bind(SnapshotSource::Derived)
                .bind(true);
        }
        written += query.execute(&mut *conn).await?.rows_affected();
    }
    Ok(written)
}

/// The amount in EUR at the column's scale; None when that figure does not fit the column.
fn stored_balance(amount: Decimal, rate: Decimal) -> Option<Decimal> {
    let eur = amount
        .checked_mul(rate)
        .filter(|eur| eur.abs() < BALANCE_LIMIT)?;
    // Rounding can reach the limit too.
    Some(set_scale(eur, 8, HALF_UP)).filter(|eur| eur.abs() < BALANCE_LIMIT)
}

/// The account's type and currency, its row locked until the transaction ends; None once it is
/// gone. The caller may have read the account a while ago. Not FOR UPDATE: two requests that each
/// inserted a row of the account hold its key share, and would wait for each other.
async fn lock(
    conn: &mut DbHandle<'_>,
    account_id: i64,
) -> sqlx::Result<Option<(AccountType, String)>> {
    crate::db::query_as(
        "SELECT type::text AS type, currency FROM account WHERE id = $1 FOR NO KEY UPDATE",
    )
    .bind(account_id)
    .fetch_optional(&mut *conn)
    .await
}

/// Deletes the account's carried-back points; a carried-back day the member has typed a statement
/// over since is theirs, and kept.
pub async fn forget(conn: &mut DbHandle<'_>, account_id: i64) -> sqlx::Result<u64> {
    lock(conn, account_id).await?;
    Ok(crate::db::query(
        "DELETE FROM balance_snapshot WHERE account_id = $1 AND carried_back = $2 \
         AND source = 'DERIVED'",
    )
    .bind(account_id)
    .bind(true)
    .execute(&mut *conn)
    .await?
    .rows_affected())
}

/// Deletes the carried-back points of accounts that are no longer a property or a loan: a sync sets
/// its own type back over the member's, and a loan's points would read as cash.
pub async fn forget_retyped<'e>(db: impl DbExec<'e>) -> sqlx::Result<u64> {
    Ok(crate::db::query(
        "DELETE FROM balance_snapshot WHERE carried_back = $1 AND source = 'DERIVED' \
         AND account_id IN (SELECT id FROM account WHERE type NOT IN ('REAL_ESTATE', 'LOAN'))",
    )
    .bind(true)
    .execute(db)
    .await?
    .rows_affected())
}

/// Whether two stored currencies are the same one: blank reads as EUR, as a rebuild reads it.
pub fn same_currency(a: &str, b: &str) -> bool {
    let canonical = |c: &str| {
        let c = c.trim().to_uppercase();
        if c.is_empty() { "EUR".to_owned() } else { c }
    };
    canonical(a) == canonical(b)
}

/// EUR per unit of the currency, as a rebuild converts; None when no rate is known.
async fn rate_to_eur(prices: &dyn PriceRead, currency: &str) -> Option<Decimal> {
    manual_ledger::to_eur_or_fail(prices, Decimal::ONE, currency)
        .await
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn debt(start: Option<&str>, end: Option<&str>) -> Debt {
        Debt {
            id: 1,
            member_id: 1,
            account_id: 1,
            linked_account_id: None,
            borrowed_amount: Decimal::from(12_000),
            interest_rate: Some(Decimal::ZERO),
            monthly_payment: None,
            lender_name: None,
            start_date: start.map(d),
            end_date: end.map(d),
            insurance_monthly: None,
            file_fees: None,
        }
    }

    #[test]
    fn a_property_carries_its_price_from_its_purchase_date_only_when_both_are_known() {
        let price = Decimal::from(240_000);
        assert_eq!(
            property_points(Some(d("2017-09-18")), price),
            BTreeMap::from([(d("2017-09-18"), price)])
        );
        assert!(property_points(None, price).is_empty());
        assert!(property_points(Some(d("2017-09-18")), Decimal::ZERO).is_empty());
    }

    #[test]
    fn a_loan_owes_its_amount_from_its_start_then_what_each_instalment_leaves() {
        let points = loan_points(
            &debt(Some("2024-01-15"), Some("2025-01-15")),
            d("2026-12-21"),
        );
        assert_eq!(points.len(), 13);
        assert_eq!(points[&d("2024-01-15")], Decimal::from(12_000));
        assert_eq!(points[&d("2024-02-15")], Decimal::from(11_000));
        assert_eq!(points[&d("2025-01-15")], Decimal::ZERO);
    }

    #[test]
    fn a_loan_is_repaid_on_its_end_date() {
        let points = loan_points(
            &debt(Some("2024-01-31"), Some("2025-01-01")),
            d("2026-12-21"),
        );
        assert_eq!(
            points.last_key_value(),
            Some((&d("2025-01-01"), &Decimal::ZERO))
        );
    }

    #[test]
    fn a_balance_that_rounds_up_to_the_columns_limit_does_not_fit() {
        let dec = |s: &str| s.parse::<Decimal>().unwrap();
        assert_eq!(
            stored_balance(dec("999999999999.99999999"), Decimal::ONE),
            Some(dec("999999999999.99999999"))
        );
        // 999999999999.999999996 before rounding.
        assert_eq!(
            stored_balance(dec("833333333333.33333333"), dec("1.2")),
            None
        );
        assert_eq!(stored_balance(Decimal::MAX, dec("2")), None);
    }

    #[test]
    fn a_blank_currency_is_the_euro() {
        assert!(same_currency("", "EUR"));
        assert!(same_currency(" eur", "EUR "));
        assert!(!same_currency("EUR", "CHF"));
    }

    #[test]
    fn a_loan_without_a_schedule_carries_nothing_back() {
        assert!(loan_points(&debt(None, None), d("2026-12-21")).is_empty());
        assert!(loan_points(&debt(Some("2024-01-15"), None), d("2026-12-21")).is_empty());
    }
}
