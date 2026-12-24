//! The import part of FinaryPersistenceHelper: the balance history rebuilt from the file's
//! transactions, and the account's synced transactions replaced by the file's.

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use rust_decimal::Decimal;

use super::java_equals_ignore_case;
use super::parse::{ParsedAccount, ParsedTransaction};
use crate::error::AppResult;
use crate::ledger::manual_ledger::{
    counted_days, kept_points, plan_reconstruction, to_eur_or_fail,
};
use crate::ledger::model::{Account, NewTransaction, SnapshotSource};
use crate::ledger::prices::PriceRead;
use crate::ledger::snapshots::{self, NewSnapshot};
use crate::ledger::transactions;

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
    today: NaiveDate,
    now: DateTime<Utc>,
) -> AppResult<usize> {
    let mut account_tx: Vec<&ParsedTransaction> = of_account(finary, all).collect();
    account_tx.sort_by_key(|tx| std::cmp::Reverse(tx.date));
    let anchor = to_eur_or_fail(prices, finary.balance.value, &finary.currency).await?;
    // The account shows the file's balance, which its rows lead up to.
    snapshots::forget_opening(&mut *conn, account.id, today, true).await?;
    let stored = snapshots::find_by_account(&mut *conn, account.id).await?;

    if account_tx.is_empty() {
        if stored
            .iter()
            .any(|s| s.source == SnapshotSource::Manual && s.date == today)
        {
            return Ok(0);
        }
        if let Some(existing) =
            snapshots::find_by_account_and_date(&mut *conn, account.id, today).await?
        {
            snapshots::delete(&mut *conn, existing.id).await?;
        }
        snapshots::insert(
            &mut *conn,
            &NewSnapshot::derived(account.id, today, anchor, anchor),
            now,
        )
        .await?;
        return Ok(1);
    }

    let mut ledger_eur = Vec::with_capacity(account_tx.len());
    for tx in account_tx {
        ledger_eur.push((
            tx.date,
            to_eur_or_fail(prices, tx.amount, &tx.currency).await?,
        ));
    }
    let oldest = ledger_eur.last().map_or(today, |(date, _)| *date);
    // Each is older than the first row of the file.
    let kept = kept_points(account.account_type, &stored, oldest.min(today));
    let mut known: Vec<(NaiveDate, Decimal)> = kept.iter().map(|s| (s.date, s.balance)).collect();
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
