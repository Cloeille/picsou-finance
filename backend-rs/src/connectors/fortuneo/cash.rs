//! The cash page of a PEA or securities account: every movement of its cash, trades included. It
//! gives the cash of each past day, which the history reconstruction adds to the securities, and
//! the transfers in and out, which the securities ledger never reports.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Days, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::connectors::sidecar::JobResult;
use crate::db::DbHandle;
use crate::ledger::cash_history::CashByDay;
use crate::ledger::model::{Account, CategoryKind, NewTransaction, Transaction, TransactionType};
use crate::ledger::sync_values::limit;
use crate::ledger::{categorize, transactions};

/// The ids the sidecar gives the rows of this page (`fingerprint_cash_history`): the securities
/// ledger is reconciled without them, and they without it.
pub const EXTERNAL_ID_PREFIX: &str = "ft_c_";
/// Days a transfer must be past the first one covered before its absence deletes it: the value date
/// of a movement that left the window may come after its operation date.
const DELETION_MARGIN: Days = Days::new(7);
/// The transfer category of a contribution, as CORUM Life payments use it.
const INVESTMENT_SLUG: &str = "investissement";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CashMovement {
    external_id: String,
    /// The value date: the one the securities ledger gives the same trade, so the cash leaves the
    /// day the shares arrive. The operation date is usually a day later.
    date: NaiveDate,
    operation_date: NaiveDate,
    label: String,
    amount: Decimal,
    /// Set for a transfer in or out only; a trade, a dividend or a fee is the ledger's to import.
    tx_type: Option<TransactionType>,
}

pub fn is_transfer_id(external_id: Option<&str>) -> bool {
    external_id.is_some_and(|id| id.starts_with(EXTERNAL_ID_PREFIX))
}

/// The first day whose movements were all read. The page may show a sliding window, and which of
/// its two dates bounds it is not documented. A movement it leaves out is operated before every one
/// it shows, and valued no later after its operation than the latest of them (never, so far: value
/// dates come first).
fn covered_from(movements: &[CashMovement]) -> Option<NaiveDate> {
    let late = movements
        .iter()
        .map(|m| (m.date - m.operation_date).num_days())
        .max()?
        .max(0);
    let first = movements.iter().map(|m| m.operation_date).min()?;
    first.checked_add_days(Days::new(late.unsigned_abs()))
}

/// The cash at the end of each day it moved, walked back from today's to the eve of the first day
/// covered; nothing is known before. The sidecar proved the page complete, so a day below zero is
/// a purchase value-dated before the deposit that pays for it, and stays as it is.
pub fn by_day(cash_today: Decimal, movements: &[CashMovement]) -> CashByDay {
    let Some(eve) = covered_from(movements).and_then(|day| day.pred_opt()) else {
        return CashByDay::new();
    };
    let mut moved: BTreeMap<NaiveDate, Decimal> = BTreeMap::new();
    for movement in movements {
        *moved.entry(movement.date).or_default() += movement.amount;
    }
    let mut cash = CashByDay::new();
    let mut running = cash_today;
    for (day, amount) in moved.into_iter().rev() {
        if day <= eve {
            break;
        }
        cash.insert(day, running);
        running -= amount;
    }
    cash.insert(eve, running);
    cash
}

/// Imports the transfers in and out as deposits and withdrawals. They are filed as investments on
/// insert only: the other leg is often at a bank Picsou does not know, and an uncategorised
/// deposit would read as income. A stored transfer the page no longer reports is deleted once it is
/// well inside what the page covers; an older one stays.
pub async fn sync_transfers(
    conn: &mut DbHandle<'_>,
    account: &Account,
    movements: &[CashMovement],
    now: DateTime<Utc>,
) -> JobResult<()> {
    let Some(covered) = covered_from(movements) else {
        return Ok(());
    };
    let mut stored: HashMap<String, Transaction> = HashMap::new();
    for row in transactions::find_synced_by_account(&mut *conn, account.id, None).await? {
        if let Some(id) = row
            .external_id
            .clone()
            .filter(|id| is_transfer_id(Some(id)))
        {
            stored.insert(id, row);
        }
    }
    let mut inserts = Vec::new();
    let mut seen = HashSet::new();
    for movement in movements.iter().filter(|m| m.tx_type.is_some()) {
        // The id is a digest of the whole row: a stored one has nothing to update.
        if stored.remove(&movement.external_id).is_some()
            || !seen.insert(movement.external_id.as_str())
        {
            continue;
        }
        let label = limit(Some(&movement.label), 255, "Fortuneo transfer");
        let mut row = NewTransaction::new(account.id, movement.date, label, movement.amount);
        row.external_id = Some(movement.external_id.clone());
        row.tx_type = movement.tx_type;
        inserts.push(row);
    }
    for row in stored
        .values()
        .filter(|row| row.date >= covered + DELETION_MARGIN)
    {
        transactions::delete(&mut *conn, row.id).await?;
    }
    if inserts.is_empty() {
        return Ok(());
    }
    // A member may have archived the first one; any transfer category keeps them out of income.
    let mut category = None;
    for slug in [INVESTMENT_SLUG, categorize::TRANSFER_SLUG] {
        category = categorize::find_or_create_default(&mut *conn, account.member_id, slug, now)
            .await?
            .filter(|category| category.kind == CategoryKind::Transfer)
            .map(|category| category.id);
        if category.is_some() {
            break;
        }
    }
    if category.is_none() {
        tracing::info!(
            "Fortuneo transfers left uncategorised: no transfer category (member={})",
            account.member_id
        );
    }
    for mut row in inserts {
        row.category_id = category;
        transactions::insert(&mut *conn, &row, now).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Value date, operation date, amount.
    fn walked(cash_today: &str, movements: &[(&str, &str, &str)]) -> Vec<(String, String)> {
        let movements: Vec<_> = movements
            .iter()
            .map(|(date, operation_date, amount)| CashMovement {
                external_id: format!("ft_c_{date}{amount}"),
                date: date.parse().unwrap(),
                operation_date: operation_date.parse().unwrap(),
                label: "versement".to_owned(),
                amount: amount.parse().unwrap(),
                tx_type: None,
            })
            .collect();
        by_day(cash_today.parse().unwrap(), &movements)
            .into_iter()
            .map(|(day, cash)| (day.to_string(), cash.normalize().to_string()))
            .collect()
    }

    fn days(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        expected
            .iter()
            .map(|(day, cash)| ((*day).to_owned(), (*cash).to_owned()))
            .collect()
    }

    #[test]
    fn a_day_with_several_movements_keeps_its_closing_cash() {
        assert_eq!(
            walked(
                "30",
                &[
                    ("2026-01-10", "2026-01-11", "-70"),
                    ("2026-01-05", "2026-01-05", "-900"),
                    ("2026-01-05", "2026-01-05", "1000"),
                ]
            ),
            days(&[
                ("2026-01-04", "0"),
                ("2026-01-05", "100"),
                ("2026-01-10", "30")
            ])
        );
    }

    #[test]
    fn a_purchase_value_dated_before_its_deposit_leaves_that_day_below_zero() {
        assert_eq!(
            walked(
                "0",
                &[
                    ("2026-01-08", "2026-01-08", "50"),
                    ("2026-01-07", "2026-01-08", "-50"),
                    ("2026-01-02", "2026-01-02", "20"),
                    ("2026-01-02", "2026-01-02", "-20"),
                ]
            ),
            days(&[
                ("2026-01-01", "0"),
                ("2026-01-02", "0"),
                ("2026-01-07", "-50"),
                ("2026-01-08", "0")
            ])
        );
    }

    #[test]
    fn a_day_the_window_may_cut_is_not_known() {
        // Operated on the 10th but valued on the 6th: a movement of the 7th may be left out.
        assert_eq!(
            walked(
                "40",
                &[
                    ("2026-01-12", "2026-01-12", "10"),
                    ("2026-01-06", "2026-01-10", "5"),
                ]
            ),
            days(&[("2026-01-09", "30"), ("2026-01-12", "40")])
        );
    }

    #[test]
    fn value_dates_after_the_operation_push_the_first_day_covered() {
        assert_eq!(
            walked(
                "40",
                &[
                    ("2026-01-12", "2026-01-10", "10"),
                    ("2026-01-06", "2026-01-06", "5"),
                ]
            ),
            days(&[("2026-01-07", "30"), ("2026-01-12", "40")])
        );
    }

    #[test]
    fn no_movement_says_nothing_about_the_past() {
        assert!(walked("100", &[]).is_empty());
    }
}
