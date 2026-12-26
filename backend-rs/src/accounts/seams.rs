//! What track T2 calls in other tracks, behind narrow traits. Each default is what Java does
//! when that side has nothing; the owning track swaps in its implementation through
//! state.accounts after the wave merges.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use crate::db::DbHandle;
use async_trait::async_trait;
use chrono::NaiveDateTime;
use rust_decimal::Decimal;

use crate::AppState;
use crate::error::AppResult;
use crate::ledger::instrument::TickerResult;
use crate::ledger::valuation::ValuationBatch;

/// GoalService.toProgressResponse over the member's goals (track T4), as the dashboard lists
/// them: every goal but RECURRING_INVESTMENT, oldest first, in GoalProgressResponse's JSON.
#[async_trait]
pub trait DashboardGoals: Send + Sync {
    async fn summaries(
        &self,
        state: &AppState,
        member_id: i64,
    ) -> AppResult<Vec<serde_json::Value>>;

    async fn summaries_preloaded(
        &self,
        state: &AppState,
        _conn: &mut DbHandle<'_>,
        member_id: i64,
        _visible_shares: &HashMap<i64, Decimal>,
        _visible_batch: &ValuationBatch,
        _visible_ids: &HashSet<i64>,
    ) -> AppResult<Vec<serde_json::Value>> {
        self.summaries(state, member_id).await
    }
}

/// Without the goals track no goal can exist, so there is nothing to summarize.
pub struct NoGoals;

#[async_trait]
impl DashboardGoals for NoGoals {
    async fn summaries(
        &self,
        _state: &AppState,
        _member_id: i64,
    ) -> AppResult<Vec<serde_json::Value>> {
        Ok(Vec::new())
    }
}

/// PriceService.getIntradayPricesEur / getCryptoIntradayPricesEur (track T4): the EUR prices of
/// one series between two local instants, keyed by local instant.
#[async_trait]
pub trait IntradayPrices: Send + Sync {
    async fn prices_eur(
        &self,
        ticker: &str,
        crypto: bool,
        from: NaiveDateTime,
        to: NaiveDateTime,
    ) -> BTreeMap<NaiveDateTime, Decimal>;
}

/// No provider: Java logs the failed fetch and leaves the series out of the chart.
pub struct NoIntradayPrices;

#[async_trait]
impl IntradayPrices for NoIntradayPrices {
    async fn prices_eur(
        &self,
        _ticker: &str,
        _crypto: bool,
        _from: NaiveDateTime,
        _to: NaiveDateTime,
    ) -> BTreeMap<NaiveDateTime, Decimal> {
        BTreeMap::new()
    }
}

/// OpenFigiIsinConverter.resolve (track T4).
#[async_trait]
pub trait IsinResolver: Send + Sync {
    async fn resolve(&self, isin: &str) -> TickerResult;

    /// resolve, asking again even when an earlier lookup of `isin` failed (tracked funds).
    async fn resolve_fresh(&self, isin: &str) -> TickerResult {
        self.resolve(isin).await
    }
}

/// OpenFIGI unreachable: Java keeps the normalized ISIN as the ticker, with no name.
pub struct IsinAsTicker;

#[async_trait]
impl IsinResolver for IsinAsTicker {
    async fn resolve(&self, isin: &str) -> TickerResult {
        TickerResult {
            ticker: isin.trim().to_uppercase(),
            name: None,
        }
    }
}

/// BankLogoResolver.logoUrlOrNull: the institution catalog of the bank connector (track T6).
#[async_trait]
pub trait BankLogos: Send + Sync {
    async fn logo_url(
        &self,
        country: &str,
        institution_id: Option<&str>,
        provider: &str,
    ) -> Option<String>;
}

/// No bank connector configured to ask: no logo.
pub struct NoBankLogos;

#[async_trait]
impl BankLogos for NoBankLogos {
    async fn logo_url(
        &self,
        _country: &str,
        _institution_id: Option<&str>,
        _provider: &str,
    ) -> Option<String> {
        None
    }
}

/// The sync connection an account came from, as AccountConnectionService resolves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionRef {
    pub kind: ConnectionKind,
    pub discriminator: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionKind {
    Wallet,
    Exchange,
    Amundi,
    Cmes,
    Cic,
    TradeRepublic,
    BourseDirect,
    Bourso,
    Fortuneo,
    Ibkr,
    Simplefin,
    Wise,
    Yomoni,
    Degiro,
    Corum,
    Louve,
    Natixis,
    Linxea,
    Lbp,
    Bnp,
    Bricks,
    PremiereBrique,
    SocieteGenerale,
    EnableBanking,
    /// An external connector, or a script pushing snapshots: the discriminator is the source of
    /// the accounts' keys (`ext_<source>_`). Only a connector has a connection to remove.
    External,
}

/// Outcome of removing a sync connection inside a DB transaction, plus an optional post-commit
/// hook (e.g. async remote OAuth token revocation) that MUST run only after `tx.commit()` succeeds.
pub struct RemovedConnection {
    pub removed: bool,
    pub after_commit: Option<Box<dyn FnOnce() + Send>>,
}

impl RemovedConnection {
    pub fn simple(removed: bool) -> Self {
        Self {
            removed,
            after_commit: None,
        }
    }
}

/// Opaque guard holding any in-process connector write lock required by [`ConnectionRemoval::remove`].
/// Acquired BEFORE `state.db.begin()` so account deletion follows the same global lock order
/// (connector write lock -> DB transaction) as connector login/disconnect handlers and cannot
/// AB-BA deadlock on SQLite's process-wide `writer_gate`.
#[derive(Default)]
pub struct RemovalLock {
    kind: Option<ConnectionKind>,
    _guard: Option<Box<dyn std::any::Any + Send + Sync>>,
}

impl RemovalLock {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn new<G: Send + Sync + 'static>(kind: ConnectionKind, guard: G) -> Self {
        Self {
            kind: Some(kind),
            _guard: Some(Box::new(guard)),
        }
    }

    pub fn covers(&self, kind: ConnectionKind) -> bool {
        self.kind == Some(kind)
    }
}

/// AccountConnectionService.removeConnection for the connections the sync tracks own (T5/T6):
/// clearSession, deleteConnection, removeWallet, removeExchange.
/// Enable Banking requisitions are removed by T2 itself (a repository delete).
#[async_trait]
pub trait ConnectionRemoval: Send + Sync {
    /// Whether removing `kind` requires holding a [`RemovalLock`] acquired before `db.begin()`.
    fn requires_lock(&self, _kind: ConnectionKind) -> bool {
        false
    }

    /// Acquires any in-process connector write lock needed for `kind` before opening a DB write
    /// transaction. Keep the returned [`RemovalLock`] alive until after `tx.commit()`.
    async fn lock_for_removal(&self, _kind: ConnectionKind) -> RemovalLock {
        RemovalLock::none()
    }

    /// Locks the connection's row until the transaction ends. Call it before writing any of its
    /// accounts: a sync locks that row first too, and in the other order each would wait for the
    /// other.
    async fn lock_connection(
        &self,
        _conn: &mut DbHandle<'_>,
        _connection: &ConnectionRef,
        _member_id: i64,
    ) -> AppResult<()> {
        Ok(())
    }

    /// Whether a connection is stored at all. The accounts of most kinds say so by existing; an
    /// external source may be a script that pushes its snapshots, with no connection behind it.
    async fn is_stored(
        &self,
        _conn: &mut DbHandle<'_>,
        _connection: &ConnectionRef,
        _member_id: i64,
    ) -> AppResult<bool> {
        Ok(true)
    }

    async fn remove(
        &self,
        conn: &mut DbHandle<'_>,
        connection: &ConnectionRef,
        member_id: i64,
        lock: &RemovalLock,
    ) -> AppResult<RemovedConnection>;
}

/// No sync track: no session or connection row of theirs can exist, so nothing is removed.
pub struct NoSyncConnections;

#[async_trait]
impl ConnectionRemoval for NoSyncConnections {
    async fn remove(
        &self,
        _conn: &mut DbHandle<'_>,
        _connection: &ConnectionRef,
        _member_id: i64,
        _lock: &RemovalLock,
    ) -> AppResult<RemovedConnection> {
        Ok(RemovedConnection::simple(false))
    }
}

/// PropertyValuationService.estimate once the account and its metadata are checked (track T4):
/// the PropertyValuationResponse JSON.
#[async_trait]
pub trait PropertyValuer: Send + Sync {
    async fn estimate(
        &self,
        state: &AppState,
        account_id: i64,
        member_id: i64,
    ) -> AppResult<serde_json::Value>;
}

/// Every T2 seam, held by AppState as state.accounts.
pub struct Seams {
    pub goals: Arc<dyn DashboardGoals>,
    pub intraday: Arc<dyn IntradayPrices>,
    pub isin: Arc<dyn IsinResolver>,
    pub bank_logos: Arc<dyn BankLogos>,
    pub connections: Arc<dyn ConnectionRemoval>,
    pub property_valuation: Arc<dyn PropertyValuer>,
    pub crypto_logos: Arc<dyn super::positions::CryptoLogoRead>,
    /// The institution logo cache: one per process, as InstitutionLogoService's.
    pub institution_logos: Arc<super::institution_logo::InstitutionLogos>,
    /// Instrument types, ETF compositions, security profile refresh (track T4).
    pub analysis: super::analysis::seams::AnalysisSeams,
}

impl Default for Seams {
    fn default() -> Self {
        Self {
            goals: Arc::new(NoGoals),
            intraday: Arc::new(NoIntradayPrices),
            isin: Arc::new(IsinAsTicker),
            bank_logos: Arc::new(NoBankLogos),
            connections: Arc::new(NoSyncConnections),
            property_valuation: Arc::new(super::meta::ValuationDisabled),
            crypto_logos: Arc::new(super::positions::NoCryptoLogos),
            institution_logos: Arc::default(),
            analysis: Default::default(),
        }
    }
}
