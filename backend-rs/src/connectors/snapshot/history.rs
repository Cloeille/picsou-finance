//! The past days of an account, written from a checked snapshot: what it was worth at the end
//! of each day the source gives, beside the point of the day itself, which is the snapshot's
//! balance.
//!
//! A day without a point gets one. A point Picsou worked out (`DERIVED`: a sync, the daily job,
//! a value carried forward) is corrected, since the source is the authority on its own account.
//! A point the member typed (`MANUAL`) is never touched. Nothing is ever removed.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

use super::model::SnapshotPoint;
use crate::connectors::sidecar::JobResult;
use crate::db::DbHandle;
use crate::ledger::model::{BalanceSnapshot, SnapshotSource};
use crate::ledger::snapshots::{self, NewSnapshot};

/// What became of the past days of one account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointsWritten {
    pub created: usize,
    /// A point Picsou had worked out, which said something else.
    pub updated: usize,
    pub unchanged: usize,
    /// A day the member typed a statement for: theirs.
    pub skipped_manual: usize,
}

/// The first day that is not past, if any: the write refuses it, since the point of today is
/// the snapshot's balance and tomorrow has none.
pub(super) fn not_past(points: &[SnapshotPoint], today: NaiveDate) -> Option<usize> {
    points.iter().position(|point| point.date >= today)
}

/// Writes the past days of `account_id`, in the caller's transaction.
pub(super) async fn write(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    points: &[SnapshotPoint],
    now: DateTime<Utc>,
) -> JobResult<PointsWritten> {
    let mut written = PointsWritten::default();
    let stored: HashMap<NaiveDate, BalanceSnapshot> =
        snapshots::find_by_account(&mut *conn, account_id)
            .await?
            .into_iter()
            .map(|point| (point.date, point))
            .collect();
    let mut fresh = Vec::new();
    for point in points {
        let balance = point.balance.0;
        let invested = point.invested.map(|invested| invested.0);
        let Some(known) = stored.get(&point.date) else {
            // A cost nobody gave is the balance: the day shows no gain it cannot prove.
            let cost = invested.unwrap_or(balance);
            fresh.push(NewSnapshot::derived(account_id, point.date, balance, cost));
            continue;
        };
        if known.source == SnapshotSource::Manual {
            written.skipped_manual += 1;
        } else if known.balance == balance
            && invested.is_none_or(|invested| invested == known.invested_amount)
        {
            written.unchanged += 1;
        } else {
            // Both statements filter on DERIVED: a point typed since it was read stays.
            match invested {
                Some(invested) => {
                    snapshots::update_derived_amounts(
                        &mut *conn, account_id, point.date, balance, invested,
                    )
                    .await?;
                }
                // A cost that is the balance is the stand-in of a cost nobody gave: it follows.
                None if known.invested_amount == known.balance => {
                    snapshots::update_derived_amounts(
                        &mut *conn, account_id, point.date, balance, balance,
                    )
                    .await?;
                }
                // The cost the day already has is not the source's to erase by saying nothing.
                None => {
                    snapshots::update_derived_balance(&mut *conn, known.id, balance).await?;
                }
            }
            written.updated += 1;
        }
    }
    written.created = fresh.len();
    snapshots::insert_if_absent_batch(conn, &fresh, now).await?;
    Ok(written)
}
