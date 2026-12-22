//! The Picsou backend: one crate serving the HTTP contract of the Java backend on the same
//! PostgreSQL schema. picsou::serve is what both the server binary and the desktop app call.

pub mod accounts;
pub mod actuator;
pub mod admin;
pub mod ai;
pub mod auth;
pub mod budget;
pub mod clock;
pub mod config;
pub mod connectors;
pub mod crypto;
pub mod db;
pub mod error;
pub mod family;
pub mod http;
pub mod identity;
pub mod jobs;
pub mod ledger;
pub mod logging;
pub mod market;
pub mod mcp;
pub mod native_sidecars;
pub mod routes;
pub mod setup_auth;
pub mod single_flight;
pub mod sync;
#[cfg(feature = "testing")]
pub mod testing;
pub mod transfer;
pub mod wealth;
pub mod wiring;

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Instant;

use axum::Router;
use tokio::net::TcpListener;

use crate::auth::BearerAuthenticator;
use crate::auth::access_key::UsageThrottle;
use crate::auth::jwt::Jwt;
use crate::auth::password::TimingEqualizer;
use crate::clock::{AppClock, Clock, SystemClock};
use crate::config::Config;
use crate::crypto::CryptoEncryption;
use crate::http::rate_limit::RateLimiter;

/// Set by the binary first thing, so readiness is logged from process start.
pub static PROCESS_START: OnceLock<Instant> = OnceLock::new();

/// Everything a handler needs, shared by every request.
#[derive(Clone)]
pub struct AppState(Arc<Inner>);

pub struct Inner {
    pub config: Config,
    pub db: db::Db,
    pub clock: AppClock,
    pub jwt: Jwt,
    pub crypto: CryptoEncryption,
    pub limits: RateLimiter,
    /// Provider HTTP. Calls to sidecars use the connector pool with redirects disabled.
    pub http: reqwest::Client,
    pub setup_complete: AtomicBool,
    /// The CORS origins and secure-cookie mode the middleware reads on every request.
    pub security_settings: setup_auth::settings::SecurityCache,
    /// Asks `run` to stop serving so the caller starts again (an archive import is staged).
    pub restart: RestartSignal,
    /// What became of the archive import staged before this start, if one was.
    pub archive_import: Mutex<Option<db::archive::ImportOutcome>>,
    /// Held while an archive upload is read and staged: one at a time bounds the memory it takes.
    pub archive_upload: tokio::sync::Mutex<()>,
    /// Per-process CSPRNG secret stored in the `picsou_desktop_gate` HttpOnly cookie after
    /// `GET /api/auth/desktop-bootstrap` consumes the one-shot launch token.
    pub desktop_gate_cookie_secret: String,
    /// Single-use latch for `GET /api/auth/desktop-bootstrap`.
    pub desktop_bootstrap_consumed: AtomicBool,
    pub login_timing: TimingEqualizer,
    pub access_key_usage: UsageThrottle,
    pub bearer_authenticators: Vec<Arc<dyn BearerAuthenticator>>,
    /// The ledger's plug-in points (prices, connection locks, merchant knowledge base).
    pub ledger: ledger::Ledger,
    /// The identity module's in-memory state (SSO discovery and handshakes).
    pub identity: identity::Runtime,
    /// The admin module's in-memory state (Enable Banking call log, release check cache).
    pub admin: admin::Runtime,
    /// The budget module's plug-in points (AI categorizer, logo source) and job state.
    pub budget: budget::BudgetState,
    /// Track T2's seams into the other tracks (goals, intraday prices, OpenFIGI, bank logos,
    /// sync connections, property valuation).
    pub accounts: accounts::Seams,
    /// The import preview stores (track T7).
    pub transfer: transfer::Transfer,
    /// The sync module's plug-in points (cross-track seams).
    pub sync: sync::SyncHooks,
    /// The sidecar connectors' base URLs, shared key, sync executors and cross-track seams.
    pub connectors: connectors::Connectors,
    /// Price, FX and instrument data providers with their caches (track T4).
    pub market: market::Market,
    /// The wealth domain's state and cross-track seams (track T4).
    pub wealth: wealth::Wealth,
    /// Process-local scheduler state (track T8).
    pub jobs: jobs::JobsState,
    /// The MCP server's active sessions (track T8).
    pub mcp: mcp::Runtime,
}

impl Deref for AppState {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

fn http_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(concat!("picsou/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
}

impl AppState {
    pub(crate) fn downgrade(&self) -> Weak<Inner> {
        Arc::downgrade(&self.0)
    }

    pub(crate) fn upgrade(weak: &Weak<Inner>) -> Option<Self> {
        weak.upgrade().map(Self)
    }

    pub fn new(config: Config, db: db::Db, clock: Arc<dyn Clock>) -> anyhow::Result<Self> {
        if config.desktop_mode && !http::client_ip::is_loopback_ip(&config.server_address) {
            anyhow::bail!(
                "APP_DESKTOP_MODE=true requires a loopback SERVER_ADDRESS (127.0.0.1, ::1, or localhost), got {}",
                config.server_address
            );
        }
        let clock = AppClock::new(clock, config.timezone);
        let desktop_gate_bytes: [u8; 32] = rand::random();
        let desktop_gate_cookie_secret = hex::encode(desktop_gate_bytes);
        let connectors = connectors::Connectors::new(&config, db.clone())?;
        let crypto = CryptoEncryption::new(&config.crypto_key)?;
        let http = http_client_builder().build()?;
        let market = market::Market::new(&config, &db, &http, &clock);
        let wealth = wealth::Wealth::new(&config, &db, &http, &clock);
        let jobs = jobs::JobsState::new(db.clone(), clock.clone());
        let mut ledger = ledger::Ledger::new(db.clone());
        ledger.prices = market.price_read();
        ledger.dividends = wealth.dividends.classifier();
        let budget = budget::BudgetState::default();
        budget.ai.set(Arc::new(ai::DynamicCategorizer::new(
            db.clone(),
            crypto.clone(),
            http.clone(),
        )));
        let mut inner = Inner {
            jwt: Jwt::new(&config.jwt, clock.clone())?,
            limits: RateLimiter::new(clock.clone()),
            transfer: transfer::Transfer::new(&clock),
            crypto,
            http,
            clock,
            config,
            ledger,
            market,
            wealth,
            jobs,
            budget,
            accounts: accounts::Seams::default(),
            sync: sync::SyncHooks::new(db.clone()),
            connectors,
            db,
            setup_complete: AtomicBool::new(false),
            security_settings: setup_auth::settings::SecurityCache::default(),
            restart: RestartSignal::default(),
            archive_import: Mutex::new(None),
            archive_upload: tokio::sync::Mutex::new(()),
            desktop_gate_cookie_secret,
            desktop_bootstrap_consumed: AtomicBool::new(false),
            login_timing: TimingEqualizer::default(),
            access_key_usage: UsageThrottle::default(),
            bearer_authenticators: identity::bearer_authenticators(),
            identity: identity::Runtime::default(),
            admin: admin::Runtime::default(),
            mcp: mcp::Runtime::default(),
        };
        let state_ref = wiring::wire_all(&mut inner);
        let state = Self(Arc::new(inner));
        state_ref.set(&state);
        Ok(state)
    }
}

/// A request to stop serving and start again, from a handler to `run`. It is never cleared: a
/// state serves one run.
#[derive(Debug, Default)]
pub struct RestartSignal {
    requested: AtomicBool,
    wake: tokio::sync::Notify,
}

impl RestartSignal {
    pub fn request(&self) {
        self.requested.store(true, Ordering::Release);
        self.wake.notify_one();
    }

    pub fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    async fn requested(&self) {
        if !self.is_requested() {
            self.wake.notified().await;
        }
    }
}

/// Why `run` returned: the caller asked to stop, or a handler asked for a new start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Stopped,
    Restart,
}

impl AppState {
    /// What became of the archive import staged before this start, if one was.
    pub fn archive_import_outcome(&self) -> Option<db::archive::ImportOutcome> {
        self.archive_import
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(crate) fn take_archive_import_outcome(&self) -> Option<db::archive::ImportOutcome> {
        self.archive_import
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    fn set_archive_import_outcome(&self, outcome: Option<db::archive::ImportOutcome>) {
        *self
            .archive_import
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = outcome;
    }
}

/// The application router with every module's routes and the security layers.
pub fn app(state: AppState) -> Router {
    http::build(routes::all(), state)
}

/// Connects, migrates, seeds the environment admin and serves until SIGINT or SIGTERM, or until
/// an archive import asks for a restart ([`Exit::Restart`]: the caller loads its configuration
/// again and calls `serve` again, which applies the staged import).
pub async fn serve(config: Config, listener: TcpListener) -> anyhow::Result<Exit> {
    serve_with_shutdown(config, listener, Arc::new(SystemClock), shutdown_signal()).await
}

pub async fn serve_with_shutdown(
    config: Config,
    listener: TcpListener,
    clock: Arc<dyn Clock>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<Exit> {
    let state = start(config, clock).await?;
    run(state, listener, shutdown).await
}

/// Serves a started state until `shutdown` resolves or a handler requests a restart, then closes
/// the database pool. The desktop app calls it after `start`, so it knows the backend is ready
/// without polling it.
pub async fn run(
    state: AppState,
    listener: TcpListener,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<Exit> {
    let started = PROCESS_START.get().copied().unwrap_or_else(Instant::now);
    let addr = listener.local_addr()?;
    if state.config.desktop_mode && !http::client_ip::is_loopback_ip(&addr.ip()) {
        anyhow::bail!("APP_DESKTOP_MODE=true refused to listen on non-loopback address {addr}");
    }
    let db = state.db.clone();
    let restart_state = state.clone();
    let restart_watch = state.clone();
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let schedulers = jobs::spawn_schedulers(state.clone(), stop_rx);
    let app = app(state);
    tracing::info!(
        "Started Picsou on {addr}: ready {} ms after process start",
        started.elapsed().as_millis()
    );
    let stop_on_shutdown = stop_tx.clone();
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        tokio::select! {
            () = shutdown => {},
            () = restart_watch.restart.requested() => {},
        }
        let _ = stop_on_shutdown.send(true);
    })
    .await?;
    let exit = if restart_state.restart.is_requested() {
        Exit::Restart
    } else {
        Exit::Stopped
    };
    let _ = stop_tx.send(true);
    schedulers.shutdown(std::time::Duration::from_secs(2)).await;
    // A background task can hold a connection past the last request: do not wait on it forever.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), db.close()).await;
    tracing::info!(
        "Picsou {}",
        if exit == Exit::Restart {
            "stopped for a restart"
        } else {
            "stopped"
        }
    );
    Ok(exit)
}

/// Connects to the database, applies the migrations and builds the state.
///
/// An archive import staged by an earlier run (`<data dir>/import-pending/`) is applied first,
/// before the database is opened; see `db::archive::apply_pending`.
pub async fn start(mut config: Config, clock: Arc<dyn Clock>) -> anyhow::Result<AppState> {
    let import = db::archive::apply_pending(&config, clock.now()).await?;
    if matches!(import, Some(db::archive::ImportOutcome::Done { .. })) {
        config.reload_crypto_key()?;
    }
    let db = db::db_connect(&config).await?;
    match &db {
        db::Db::Postgres(pool) => {
            let mut conn = pool.acquire().await?;
            let applied = db::flyway::migrate(&mut conn).await?;
            if applied > 0 {
                tracing::info!("Successfully applied {applied} migrations to schema \"public\"");
            }
        }
        db::Db::Sqlite(sq) => {
            let sq = sq.clone();
            let applied = tokio::task::spawn_blocking(move || -> anyhow::Result<usize> {
                let applied = sq.migrate()?;
                sq.ensure_seeded()?;
                Ok(applied)
            })
            .await??;
            if applied > 0 {
                tracing::info!("Successfully applied {applied} SQLite migrations");
            }
        }
    }
    let state = AppState::new(config, db, clock)?;
    state.set_archive_import_outcome(import);
    setup_auth::setup::seed_from_environment(&state)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    identity::on_startup(&state).await?;
    admin::on_startup(&state).await?;
    jobs::startup::on_startup_sync(&state).await?;
    let timing = state.clone();
    tokio::spawn(async move {
        timing.login_timing.hash().await;
    });
    Ok(state)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
