//! SecurityProfileService.load (the durable cache of what each security is, read only) and
//! SecurityProfileRefreshRunner (the on-demand refresh, off the request).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::db::Db;
use rust_decimal::Decimal;

use super::seams::SecurityProfileRefresher;
use crate::db::{self, DbHandle};
use crate::ledger::holdings;

/// SecurityProfileStatus.NEVER_FETCHED: a row a sync seeded from an ISIN, never looked up.
const NEVER_FETCHED: &str = "NEVER_FETCHED";

/// One weighted line of a look-through (SecurityCompositionSlice).
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileSlice {
    pub kind: String,
    pub label: String,
    pub percent: Decimal,
}

/// The fields of a security_profile row the analysis reads.
#[derive(Debug, Clone, PartialEq)]
pub struct SecurityProfile {
    pub status: String,
    pub sector_key: Option<String>,
    pub country_key: Option<String>,
    pub isin: Option<String>,
    pub slices: Vec<ProfileSlice>,
}

impl SecurityProfile {
    /// Whether a provider was asked at all: a seeded row is not a lookup.
    pub fn was_looked_up(&self) -> bool {
        self.status != NEVER_FETCHED
    }

    /// Whether a provider found the security and placed it on `kind` (`SECTOR` or `COUNTRY`):
    /// a key, or a positive slice of that kind.
    fn places(&self, kind: &str) -> bool {
        let key = if kind == SECTOR {
            &self.sector_key
        } else {
            &self.country_key
        };
        self.status == FOUND
            && (key.is_some()
                || self
                    .slices
                    .iter()
                    .any(|s| s.kind == kind && s.percent > Decimal::ZERO))
    }

    /// Takes `from`'s placement on `kind`: its key and its slices of that kind.
    fn take(&mut self, kind: &str, from: &SecurityProfile) {
        if kind == SECTOR {
            self.sector_key.clone_from(&from.sector_key);
        } else {
            self.country_key.clone_from(&from.country_key);
        }
        self.slices.retain(|s| s.kind != kind);
        self.slices
            .extend(from.slices.iter().filter(|s| s.kind == kind).cloned());
    }
}

/// SecurityProfileStatus.OK: a lookup that found the security.
const FOUND: &str = "OK";
const SECTOR: &str = "SECTOR";
const COUNTRY: &str = "COUNTRY";

/// What classifies a line, and on which axis the followed instrument gave the placement.
#[derive(Debug, Default)]
pub struct LineProfile {
    /// The line's own status is kept when an axis is borrowed: a reader checks `borrowed()`
    /// before `was_looked_up()`.
    pub profile: Option<SecurityProfile>,
    /// The followed instrument, when it gave the sector.
    pub sector_from: Option<String>,
    /// The followed instrument, when it gave the country.
    pub country_from: Option<String>,
}

impl LineProfile {
    /// Whether the followed instrument gave an axis.
    pub fn borrowed(&self) -> bool {
        self.sector_from.is_some() || self.country_from.is_some()
    }
}

/// The profile that classifies a line. Axis by axis (sector, country), the line's own placement
/// wins; an axis it lacks is taken from the instrument whose price the line follows (price
/// aliases, #1034), when a provider placed that one there. One hop, as for prices. Each axis
/// names the followed instrument when it gave it, so a reader can say where the classification
/// comes from. The line's own ISIN is kept.
pub fn for_line(
    loaded: &HashMap<String, SecurityProfile>,
    ticker: &str,
    followed: Option<&str>,
) -> LineProfile {
    let own = loaded.get(&ticker.to_uppercase());
    let Some((target, name)) =
        followed.and_then(|t| loaded.get(&t.to_uppercase()).map(|p| (p, t.to_uppercase())))
    else {
        return LineProfile {
            profile: own.cloned(),
            ..LineProfile::default()
        };
    };
    // The line's own status stays: it tells, for an axis nothing gives, whether the line was
    // looked up and how that went.
    let mut line = match own {
        Some(p) if p.status == FOUND => p.clone(),
        _ => SecurityProfile {
            status: own.map_or_else(|| NEVER_FETCHED.to_owned(), |p| p.status.clone()),
            sector_key: None,
            country_key: None,
            isin: own.and_then(|p| p.isin.clone()),
            slices: Vec::new(),
        },
    };
    let mut borrow = |kind: &str| {
        let borrowed = !line.places(kind) && target.places(kind);
        if borrowed {
            line.take(kind, target);
        }
        borrowed.then(|| name.clone())
    };
    let sector_from = borrow(SECTOR);
    let country_from = borrow(COUNTRY);
    if sector_from.is_none() && country_from.is_none() {
        return LineProfile {
            profile: own.cloned(),
            ..LineProfile::default()
        };
    }
    LineProfile {
        profile: Some(line),
        sector_from,
        country_from,
    }
}

/// Every ticker whose profile the instance keeps: the held lines, the tracked funds' keys and the
/// instruments price aliases follow. A followed instrument nobody holds directly would otherwise
/// never be looked up, and the lines following it would stay unclassified.
pub async fn refresh_tickers(db: &Db) -> sqlx::Result<BTreeSet<String>> {
    let mut tickers: BTreeSet<String> = holdings::distinct_tickers(db, None)
        .await?
        .into_iter()
        .collect();
    tickers.extend(crate::accounts::tracked_fund::profile_tickers(db).await?);
    // A crypto pseudo-ISIN has no profile to look up, as in the logo and dividend passes.
    tickers.extend(
        crate::accounts::price_alias::all_targets(db)
            .await?
            .into_iter()
            .filter(|t| !crate::market::openfigi::is_tr_crypto_isin(t)),
    );
    Ok(tickers)
}

/// load: the persisted profiles of the tickers, keyed upper-case. Never fetches.
pub async fn load(
    conn: &mut DbHandle<'_>,
    tickers: impl IntoIterator<Item = &str>,
) -> sqlx::Result<HashMap<String, SecurityProfile>> {
    let upper: BTreeSet<String> = tickers.into_iter().map(str::to_uppercase).collect();
    if upper.is_empty() {
        return Ok(HashMap::new());
    }
    let keys: Vec<&str> = upper.iter().map(String::as_str).collect();
    type ProfileRow = (
        i64,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<ProfileRow> = db::query_as(
        "SELECT id, ticker, status, sector_key, country_key, isin FROM security_profile WHERE ticker = ANY($1)",
    )
    .bind(keys.as_slice())
    .fetch_all(&mut *conn)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let mut slices: HashMap<i64, Vec<ProfileSlice>> = HashMap::new();
    let slice_rows: Vec<(i64, String, String, Decimal)> = db::query_as(
        "SELECT profile_id, kind, label, percent FROM security_composition_slice \
         WHERE profile_id = ANY($1) ORDER BY id",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    for (profile_id, kind, label, percent) in slice_rows {
        slices.entry(profile_id).or_default().push(ProfileSlice {
            kind,
            label,
            percent,
        });
    }
    Ok(rows
        .into_iter()
        .map(|(id, ticker, status, sector_key, country_key, isin)| {
            (
                ticker.to_uppercase(),
                SecurityProfile {
                    status,
                    sector_key,
                    country_key,
                    isin,
                    slices: slices.remove(&id).unwrap_or_default(),
                },
            )
        })
        .collect())
}

/// Same cap as the scheduled pass: the sources are rate-limited.
const BATCH: usize = 40;

/// What trigger answers: the tickers the pass will consider, or that one was already running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Queued(usize),
    AlreadyRunning,
}

/// One pass at a time: a second call while one runs is reported, never queued.
pub struct RefreshRunner {
    running: Arc<AtomicBool>,
    refresher: Arc<dyn SecurityProfileRefresher>,
}

impl RefreshRunner {
    pub fn new(refresher: Arc<dyn SecurityProfileRefresher>) -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            refresher,
        }
    }

    /// Runs the configured refresher directly (used by the weekly scheduler pass).
    pub async fn refresh_stale(&self, db: &Db, tickers: &BTreeSet<String>, limit: usize) -> usize {
        self.refresher.refresh_stale(db, tickers, limit).await
    }

    /// Queues a pass over every ticker of `refresh_tickers` (profiles are global).
    pub async fn trigger(&self, db: &Db) -> sqlx::Result<Trigger> {
        if self
            .running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Ok(Trigger::AlreadyRunning);
        }
        struct RunningGuard(Arc<AtomicBool>);
        impl Drop for RunningGuard {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let guard = RunningGuard(self.running.clone());
        let tickers = refresh_tickers(db).await?;
        if tickers.is_empty() {
            return Ok(Trigger::Queued(0));
        }
        let count = tickers.len();
        let refresher = self.refresher.clone();
        let db = db.clone();
        tokio::spawn(async move {
            let _guard = guard;
            let refreshed = refresher.refresh_stale(&db, &tickers, BATCH).await;
            tracing::info!(
                "Security profiles: on-demand refresh updated {refreshed} of {} tickers",
                tickers.len()
            );
        });
        Ok(Trigger::Queued(count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::analysis::seams::NoProfileProviders;

    #[tokio::test]
    async fn a_call_while_a_pass_runs_is_reported_rather_than_queued() {
        let runner = RefreshRunner::new(Arc::new(NoProfileProviders));
        runner.running.store(true, Ordering::Release);
        // The guard answers before any query: the pool is never connected.
        let db = Db::from(crate::db::sqlite::SqliteDb::open_in_memory().expect("in-memory sqlite"));
        assert_eq!(runner.trigger(&db).await.unwrap(), Trigger::AlreadyRunning);
        assert!(
            runner.running.load(Ordering::Acquire),
            "the running pass keeps its guard"
        );
    }
}
