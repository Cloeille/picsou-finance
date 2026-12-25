//! Schedulers, catch-up, cleanups and startup runners (track T8).

pub mod catch_up;
pub mod scheduler;
pub mod startup;

use std::sync::Arc;
use std::time::Duration;

use crate::db::Db;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::AppState;
use crate::clock::AppClock;
use crate::routes::Routes;

pub fn register(_routes: &mut Routes) {}

/// Process-local scheduler state held on `AppState` as `state.jobs`.
pub struct JobsState {
    pub catch_up: Arc<catch_up::CatchUpScheduler>,
}

impl JobsState {
    pub fn new(db: Db, clock: AppClock) -> Self {
        Self {
            catch_up: Arc::new(catch_up::CatchUpScheduler::new(db, clock)),
        }
    }
}

/// Runs the full startup sequence (sync DB recovery/gates followed by background maintenance).
/// Production boot calls `startup::on_startup_sync` before HTTP bind and spawns
/// `startup::run_background_maintenance` inside `spawn_schedulers`.
pub async fn on_startup(state: &AppState) -> anyhow::Result<()> {
    startup::on_startup(state).await
}

/// Handle returned by `spawn_schedulers` so server shutdown cleanly stops all background jobs.
pub struct SchedulerHandle {
    tasks: JoinSet<()>,
}

impl SchedulerHandle {
    /// Waits up to `timeout` for every background scheduler loop to exit after the stop signal
    /// fires, then aborts any straggler so shutdown never hangs.
    pub async fn shutdown(mut self, timeout: Duration) {
        let drain = async { while self.tasks.join_next().await.is_some() {} };
        if tokio::time::timeout(timeout, drain).await.is_err() {
            self.tasks.abort_all();
            while self.tasks.join_next().await.is_some() {}
        }
    }
}

/// Spawns every scheduled background task (plus `StartupSyncService` when enabled) wired to
/// `stop`: as soon as `*stop.borrow()` becomes `true`, every loop exits cleanly.
///
/// `TestApp` never calls `run()`, so unit/HTTP integration tests never run noisy background loops
/// unless a test explicitly calls `spawn_schedulers` or the individual job functions.
pub fn spawn_schedulers(state: AppState, stop: watch::Receiver<bool>) -> SchedulerHandle {
    let mut tasks = JoinSet::new();

    // 1. StartupSyncService (fire-and-forget cancellable task when enabled).
    if state.config.startup_sync_enabled {
        let s = state.clone();
        let mut rx = stop.clone();
        tasks.spawn(async move {
            tokio::select! {
                _ = startup::run_startup_sync(&s) => {}
                _ = wait_for_stop(&mut rx) => {}
            }
        });
    }

    // 2. CatchUpScheduler.tick: initialDelay = 60 s, fixedDelay = 60 s.
    {
        let s = state.clone();
        let rx = stop.clone();
        tasks.spawn(fixed_delay_loop(
            Duration::from_secs(60),
            Duration::from_secs(60),
            rx,
            move || {
                let s = s.clone();
                async move {
                    s.jobs.catch_up.tick(Some(&s)).await;
                }
            },
        ));
    }

    // 3. Ordered startup maintenance (FX cleanup -> ISIN repair -> price backfill -> history
    //    rewrite) followed by SchedulerService.refreshPrices every 3600 s. Running maintenance
    //    here (after HTTP bind) keeps boot latency free of external network calls, and sequencing
    //    refresh_prices after maintenance plus a short settle window prevents startup contention
    //    on SQLite's writer gate and upstream rate limits.
    {
        let s = state.clone();
        let mut rx = stop.clone();
        tasks.spawn(async move {
            tokio::select! {
                () = startup::run_background_maintenance(&s) => {}
                () = wait_for_stop(&mut rx) => return,
            }
            fixed_delay_loop(
                Duration::from_secs(5),
                Duration::from_secs(3600),
                rx,
                move || {
                    let s = s.clone();
                    async move {
                        if let Err(e) = scheduler::refresh_prices(&s).await {
                            tracing::error!("Price refresh failed -- skipping this cycle: {e}");
                        }
                    }
                },
            )
            .await;
        });
    }

    // 4. 60 s fixed-delay in-memory cleanups (import previews, Finary API previews, pending logins).
    {
        let s = state.clone();
        let rx = stop.clone();
        tasks.spawn(fixed_delay_loop(
            Duration::from_secs(60),
            Duration::from_secs(60),
            rx,
            move || {
                let s = s.clone();
                async move {
                    scheduler::run_60s_cleanups(&s);
                }
            },
        ));
    }

    // 5. AMEX, E*TRADE and Revolut remote-browser profiles: 30 s after startup, then daily. Retries the deletions the
    //    sidecar could not make when a connection was removed.
    {
        let s = state.clone();
        let rx = stop.clone();
        tasks.spawn(fixed_delay_loop(
            Duration::from_secs(30),
            Duration::from_secs(24 * 3600),
            rx,
            move || {
                let s = s.clone();
                async move {
                    crate::connectors::amex::reconcile_remote_profiles(&s).await;
                    crate::connectors::etrade::reconcile_remote_profiles(&s).await;
                    crate::connectors::revolut::reconcile_remote_profiles(&s).await;
                }
            },
        ));
    }

    // 6. 300 s fixed-delay stale Natixis sync recovery.
    {
        let s = state;
        let rx = stop;
        tasks.spawn(fixed_delay_loop(
            Duration::from_secs(300),
            Duration::from_secs(300),
            rx,
            move || {
                let s = s.clone();
                async move {
                    if let Err(e) = scheduler::run_300s_stale_recovery(&s).await {
                        tracing::error!("Natixis stale sync recovery failed: {e}");
                    }
                }
            },
        ));
    }

    SchedulerHandle { tasks }
}

async fn wait_for_stop(rx: &mut watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
}

async fn sleep_or_stop(duration: Duration, rx: &mut watch::Receiver<bool>) -> bool {
    if *rx.borrow() {
        return false;
    }
    if duration.is_zero() {
        return true;
    }
    tokio::select! {
        () = tokio::time::sleep(duration) => !*rx.borrow(),
        () = wait_for_stop(rx) => false,
    }
}

async fn fixed_delay_loop<F, Fut>(
    initial_delay: Duration,
    delay: Duration,
    mut rx: watch::Receiver<bool>,
    mut action: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    if !sleep_or_stop(initial_delay, &mut rx).await {
        return;
    }
    loop {
        tokio::select! {
            () = action() => {}
            () = wait_for_stop(&mut rx) => return,
        }
        if !sleep_or_stop(delay, &mut rx).await {
            return;
        }
    }
}
