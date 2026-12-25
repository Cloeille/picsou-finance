//! What a source says of where a line belongs: its sector and its country, each as one key or
//! as a breakdown, in the codes the analysis already reads (`security_profile` and its slices).
//!
//! Only a line no market quotes is written. Its code (`UNLISTED-…`) is its account's own, so the
//! profile stored under it is seen through that account alone. A listed line's profile is
//! Picsou's reference data, one row for every member who holds the instrument: a source never
//! writes it, and the answer counts the line as skipped. The member's own classification
//! (`holding_classification`) is read first by the analysis, so it wins without a rule here.

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::model::{SnapshotHolding, SnapshotWeight};
use crate::connectors::sidecar::JobResult;
use crate::db::DbHandle;
use crate::ledger::providers::UNLISTED_LINE_PREFIX;

/// `security_profile.source`.
const SOURCE_MAX: usize = 60;
const SECTOR: &str = "SECTOR";
const COUNTRY: &str = "COUNTRY";

/// What became of the classifications an account's lines came with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinesClassified {
    pub stored: usize,
    /// A listed line: where it belongs is Picsou's own reference data, shared by every member.
    pub skipped_listed: usize,
}

/// One axis as a source gave it: a single key, or a breakdown.
enum Axis<'a> {
    Key(&'a str),
    Breakdown(&'a [SnapshotWeight]),
}

fn axis<'a>(key: Option<&'a str>, breakdown: Option<&'a [SnapshotWeight]>) -> Option<Axis<'a>> {
    match (key, breakdown) {
        (_, Some(breakdown)) => Some(Axis::Breakdown(breakdown)),
        (Some(key), None) => Some(Axis::Key(key)),
        (None, None) => None,
    }
}

/// Writes what the lines of one account say of their sector and country, in the caller's
/// transaction. None when no line says anything. An axis left out is left as it is stored.
pub(super) async fn write(
    conn: &mut DbHandle<'_>,
    account_key: &str,
    provider: &str,
    holdings: &[SnapshotHolding],
    now: DateTime<Utc>,
) -> JobResult<Option<LinesClassified>> {
    let mut written = LinesClassified::default();
    let source: String = provider.chars().take(SOURCE_MAX).collect();
    for holding in holdings {
        let sector = axis(holding.sector.as_deref(), holding.sectors.as_deref());
        let country = axis(holding.country.as_deref(), holding.countries.as_deref());
        if sector.is_none() && country.is_none() {
            continue;
        }
        let ticker = holding.stored_ticker(account_key);
        if !ticker.starts_with(UNLISTED_LINE_PREFIX) {
            written.skipped_listed += 1;
            continue;
        }
        let fund = matches!(sector, Some(Axis::Breakdown(_)))
            || matches!(country, Some(Axis::Breakdown(_)));
        let key_of = |axis: &Option<Axis<'_>>| match axis {
            Some(Axis::Key(key)) => Some((*key).to_owned()),
            _ => None,
        };
        let profile_id: i64 = crate::db::query_scalar(
            "INSERT INTO security_profile \
             (ticker, asset_type, sector_key, country_key, source, status, last_attempt_at, \
              refreshed_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, 'OK', $6, $6, $6, $6) \
             ON CONFLICT (ticker) DO UPDATE SET \
              asset_type = EXCLUDED.asset_type, \
              sector_key = CASE WHEN $7 THEN EXCLUDED.sector_key ELSE security_profile.sector_key END, \
              country_key = CASE WHEN $8 THEN EXCLUDED.country_key ELSE security_profile.country_key END, \
              source = EXCLUDED.source, status = 'OK', last_error = NULL, \
              last_attempt_at = EXCLUDED.last_attempt_at, refreshed_at = EXCLUDED.refreshed_at, \
              updated_at = EXCLUDED.updated_at \
             RETURNING id",
        )
        .bind(&ticker)
        .bind(if fund { "ETF" } else { "STOCK" })
        .bind(key_of(&sector))
        .bind(key_of(&country))
        .bind(&source)
        .bind(now)
        .bind(sector.is_some())
        .bind(country.is_some())
        .fetch_one(&mut *conn)
        .await?;
        for (kind, given) in [(SECTOR, &sector), (COUNTRY, &country)] {
            let Some(given) = given else {
                continue;
            };
            // The axis is stated anew: a key replaces a breakdown, and the other way round.
            crate::db::query(
                "DELETE FROM security_composition_slice WHERE profile_id = $1 AND kind = $2",
            )
            .bind(profile_id)
            .bind(kind)
            .execute(&mut *conn)
            .await?;
            let Axis::Breakdown(slices) = given else {
                continue;
            };
            for slice in *slices {
                crate::db::query(
                    "INSERT INTO security_composition_slice (profile_id, kind, label, percent) \
                     VALUES ($1, $2, $3, $4)",
                )
                .bind(profile_id)
                .bind(kind)
                .bind(&slice.key)
                .bind(slice.weight.0)
                .execute(&mut *conn)
                .await?;
            }
        }
        written.stored += 1;
    }
    Ok((written != LinesClassified::default()).then_some(written))
}
