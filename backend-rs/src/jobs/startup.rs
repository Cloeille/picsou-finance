//! Startup runners (SidecarSyncRecovery, LbpSyncRecovery, NatixisSyncRecovery,
//! PriceFxCleanupRunner, IsinTickerRepairRunner, PriceBackfillRunner, StartupSyncService).
//!
//! `DataSeeder` (`setup_auth::setup::seed_from_environment`), `seedIosClientRunner`
//! (`identity::on_startup`), and `AdminRecoveryRunner` (`admin::on_startup`) already run earlier
//! in `picsou::start`.

use super::catch_up::DAILY_BANK_SYNC;
use crate::AppState;
use crate::ledger::reconstruct::correct_drawn_history;
use crate::market::runners::{
    SqlAppSettings, isin_ticker_repair, link_manual_holding_isins, price_backfill,
    price_fx_cleanup, rewrite_isin_history, schedule_isin_share_profile_recheck,
    schedule_security_profile_recheck,
};

/// Runs the full startup sequence (sync DB recovery/gates followed by background maintenance) in
/// strict order.
///
/// `picsou::start` calls only [`on_startup_sync`] synchronously before binding HTTP (pure local DB
/// checks with zero external network calls), then [`super::spawn_schedulers`] runs
/// [`run_background_maintenance`] in a single ordered background task so slow external calls
/// (`isin_ticker_repair`, `price_backfill`) never delay first paint. Tests that want the whole
/// startup sequence synchronously can call `on_startup`.
pub async fn on_startup(state: &AppState) -> anyhow::Result<()> {
    on_startup_sync(state).await?;
    run_background_maintenance(state).await;
    Ok(())
}

/// Synchronous, pure-DB startup steps executed during `picsou::start` before binding HTTP:
/// 1. `connectors::recover_interrupted_syncs` — resets stuck `QUEUED`/`RUNNING` sessions; aborts
///    startup on DB failure.
/// 2. `market::runners::price_fx_cleanup` (`@Order(0)`) — one-shot FX purge behind `app_setting`.
///    Must complete before `run_startup_sync` (`@Order(1)`) or early HTTP requests write snapshots.
/// 3. `market::runners::schedule_security_profile_recheck` — pure-DB one-shot recheck flag.
/// 4. `market::runners::schedule_isin_share_profile_recheck` — pure-DB one-shot recheck flag.
///
/// Makes zero external network calls.
pub async fn on_startup_sync(state: &AppState) -> anyhow::Result<()> {
    crate::connectors::recover_interrupted_syncs(state).await?;

    let settings = SqlAppSettings(state.db.clone());
    if let Err(e) = price_fx_cleanup(state, &settings).await {
        tracing::error!("Price FX cleanup failed: {e}");
    }
    if let Err(e) = schedule_security_profile_recheck(state).await {
        tracing::error!("Security profile recheck scheduling failed: {e}");
    }
    if let Err(e) = schedule_isin_share_profile_recheck(state).await {
        tracing::error!("ISIN share profile recheck scheduling failed: {e}");
    }
    Ok(())
}

/// Ordered background startup maintenance runners spawned after HTTP bind:
/// 1. `market::runners::isin_ticker_repair` (`@Order(2)`) — BEFORE `price_backfill`.
/// 2. `market::runners::link_manual_holding_isins` — manual lines take their ticker's known ISIN
///    (#703), BEFORE `price_backfill` so their history is fetched by ISIN.
/// 3. `market::runners::price_backfill` (lowest precedence) — 12-month price history gap fill.
/// 4. `ledger::reconstruct::correct_drawn_history` — once per instance, past days drawn before
///    #1651 at restated prices. AFTER the backfill, which may bring the stored price of an order's
///    day, and BEFORE the rewrite below: it recognises the days as they were drawn, by ticker.
/// 5. `market::runners::rewrite_isin_history` — AFTER the backfill, which records the ISIN daily
///    history it reads: past snapshots valued through a wrong ticker are corrected (#705). It
///    compares a day with its cost, which a holding drawn at restated prices would mislead.
///
/// Every step logs and continues on error so a maintenance pass never fails the server.
pub async fn run_background_maintenance(state: &AppState) {
    let settings = SqlAppSettings(state.db.clone());
    if let Err(e) = isin_ticker_repair(state, &settings).await {
        tracing::error!("ISIN ticker repair failed: {e}");
    }
    if let Err(e) = link_manual_holding_isins(state).await {
        tracing::error!("Linking manual holdings to their ISIN failed: {e}");
    }
    if let Err(e) = price_backfill(state).await {
        tracing::error!("Price backfill failed: {e}");
    }
    if let Err(e) = correct_drawn_history(state).await {
        tracing::error!("Correcting the history of holdings sold since failed: {e}");
    }
    if let Err(e) = rewrite_isin_history(state, &settings).await {
        tracing::error!("Rewriting history valued through a wrong ticker failed: {e}");
    }
}

/// StartupSyncService (`@Order(1)`): when `APP_STARTUP_SYNC_ENABLED=true`, triggers an initial
/// `daily-bank-sync` through `CatchUpScheduler::run_now` so the run is recorded and the first
/// catch-up tick does not repeat it. Returns `true` if a sync ran.
pub async fn run_startup_sync(state: &AppState) -> bool {
    if !state.config.startup_sync_enabled {
        tracing::info!("Initial startup sync disabled");
        return false;
    }
    tracing::info!("Starting initial sync of all accounts at startup");
    match state
        .jobs
        .catch_up
        .run_now(Some(state), DAILY_BANK_SYNC)
        .await
    {
        Ok(true) => {
            tracing::info!("Initial startup sync finished");
            true
        }
        Ok(false) => {
            tracing::info!(
                "Initial startup sync skipped: the daily sync is already running or reached its daily limit"
            );
            false
        }
        Err(e) => {
            tracing::error!("Initial startup sync failed: {e}");
            false
        }
    }
}
