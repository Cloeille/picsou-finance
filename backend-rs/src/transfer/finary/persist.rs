//! The import part of FinaryPersistenceHelper: the balance history rebuilt from the file's
//! transactions, and the account's synced transactions replaced by the file's.

use crate::db::DbHandle;
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use rust_decimal::Decimal;

use super::java_equals_ignore_case;
use super::parse::{ParsedAccount, ParsedTransaction};
use crate::error::AppResult;
use crate::ledger::manual_ledger::{
    counted_days, held_before, kept_points, plan_reconstruction, record_today, to_eur_or_fail,
};
use crate::ledger::model::{Account, NewTransaction};
use crate::ledger::prices::PriceRead;
use crate::ledger::snapshots::{self, NewSnapshot};
use crate::ledger::transactions::{self, StoredByContent};

fn of_account<'a>(
    account: &'a ParsedAccount,
    all: &'a [ParsedTransaction],
) -> impl Iterator<Item = &'a ParsedTransaction> {
    all.iter()
        .filter(move |tx| java_equals_ignore_case(&tx.account_name, &account.name))
}

/// reconstructSnapshots: walks back from the file balance (in EUR) through the account's
/// transactions. Hand-entered statements are kept, their dates skipped, and nothing is derived
/// before the oldest one reached. Every amount is converted before the history is touched.
pub async fn reconstruct_snapshots(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    finary: &ParsedAccount,
    all: &[ParsedTransaction],
    now: DateTime<Utc>,
    zone: Tz,
) -> AppResult<usize> {
    let today = now.with_timezone(&zone).date_naive();
    let mut account_tx: Vec<&ParsedTransaction> = of_account(finary, all).collect();
    account_tx.sort_by_key(|tx| std::cmp::Reverse(tx.date));
    let anchor = to_eur_or_fail(prices, finary.balance.value, &finary.currency).await?;
    // The account shows the file's balance, which its rows lead up to.
    snapshots::forget_opening(&mut *conn, account.id, today, true).await?;
    let stored = snapshots::find_by_account(&mut *conn, account.id).await?;

    if account_tx.is_empty() {
        return Ok(record_today(&mut *conn, account.id, &stored, anchor, today, now).await?);
    }

    // The rows of the last file are still stored, with the instant each came.
    let last_file = transactions::find_synced_by_account(&mut *conn, account.id, None).await?;
    let mut last_file = StoredByContent::of(last_file);
    let mut ledger_eur = Vec::with_capacity(account_tx.len());
    let mut reported = Vec::with_capacity(account_tx.len());
    for tx in account_tx {
        let eur = to_eur_or_fail(prices, tx.amount, &tx.currency).await?;
        let known = last_file.take(tx.date, tx.amount, &tx.description);
        ledger_eur.push((tx.date, eur));
        reported.push((tx.date, eur, known.map_or(now, |row| row.created_at)));
    }
    let kept = kept_points(account.account_type, &stored, &reported, today, zone);
    let mut known = held_before(account.account_type, &kept, &reported, &reported);
    if let Some(typed) = stored.iter().find(|s| s.opening.is_some()) {
        // Typed over the balance of a file, it counts the rows of its day.
        let native = typed.native_balance.unwrap_or(finary.balance.value);
        let held = to_eur_or_fail(prices, native, &finary.currency).await?;
        let of_the_day = ledger_eur.iter().filter(|(date, _)| *date == typed.date);
        let booked: Decimal = of_the_day.map(|(_, amount)| *amount).sum();
        known.push((typed.date, held - booked));
    }
    let plan = plan_reconstruction(anchor, &ledger_eur, &stored, &kept, &known, today);
    for id in &plan.delete_ids {
        snapshots::delete(&mut *conn, *id).await?;
    }
    for (date, balance) in &plan.inserts {
        snapshots::insert(
            &mut *conn,
            &NewSnapshot::derived(account.id, *date, *balance, *balance),
            now,
        )
        .await?;
    }
    if !account.account_type.is_ledger() {
        record_today(&mut *conn, account.id, &stored, anchor, today, now).await?;
    }
    Ok(plan.inserts.len())
}

/// importTransactions: the account's synced rows become the file's; manual rows stay, and so does
/// what a row the file still holds carried (its category, a recognised dividend).
pub async fn import_transactions(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    finary: &ParsedAccount,
    all: &[ParsedTransaction],
    now: DateTime<Utc>,
    zone: Tz,
) -> sqlx::Result<usize> {
    let rows: Vec<NewTransaction> = of_account(finary, all)
        .map(|tx| {
            let mut row =
                NewTransaction::new(account_id, tx.date, tx.description.clone(), tx.amount);
            row.kind = Some(tx.kind.clone());
            row.category = Some(tx.category.clone());
            row.native_currency = tx.currency.clone();
            row
        })
        .collect();
    let counted = counted_days(&mut *conn, account_id, zone).await?;
    transactions::replace_synced(&mut *conn, account_id, &rows, &counted, now).await?;
    Ok(rows.len())
}
