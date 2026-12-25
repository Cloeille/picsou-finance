//! Minimal Linxea connector plumbing (#1134): status read, startup recovery of interrupted
//! sync jobs, and the scheduler entry point. Contract validation and persistence (`write`) land
//! here; login, sync execution, and disconnect routes follow in the next pull request.

pub mod write;

use axum::Json as AxumJson;
use axum::extract::State;

use super::sidecar::session;
use super::sidecar::web::SessionStatusResponse;
use crate::AppState;
use crate::auth::Auth;
use crate::error::AppResult;
use crate::ledger::sidecar::{SidecarBank, SourceSyncResult, SyncStatus};
use crate::routes::Routes;

const BANK: SidecarBank = SidecarBank::Linxea;

pub fn register(routes: &mut Routes) {
    routes.get("/api/linxea/status", status);
}

async fn status(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    let current = session::find(&state.db, BANK, auth.member_id).await?;
    Ok(AxumJson(
        current.map_or_else(SessionStatusResponse::inactive, |s| {
            SessionStatusResponse::of(&s)
        }),
    ))
}

pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    let recovered = session::mark_interrupted_failed(&state.db, BANK, state.clock.now()).await?;
    if recovered > 0 {
        tracing::warn!(
            "Recovered {recovered} interrupted {} sync job(s)",
            BANK.label()
        );
    }
    Ok(recovered)
}

/// The scheduler entry until the full Linxea sync lands in a follow-up pull request (#1134).
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    let source = BANK.source().to_owned();
    match session::find(&state.db, BANK, member_id).await {
        Ok(Some(current)) if current.active => SourceSyncResult {
            source,
            status: SyncStatus::Failed,
            message: "Sync not available yet".to_owned(),
        },
        Ok(Some(current)) => match current.last_sync_error {
            Some(error) => {
                let status = if BANK.needs_reauth(error) {
                    SyncStatus::NeedsReauth
                } else {
                    SyncStatus::Failed
                };
                SourceSyncResult {
                    source,
                    status,
                    message: error.as_str().to_owned(),
                }
            }
            None => SourceSyncResult {
                source,
                status: SyncStatus::SkippedNotConnected,
                message: "No active session".to_owned(),
            },
        },
        Ok(None) => SourceSyncResult {
            source,
            status: SyncStatus::SkippedNotConnected,
            message: "No active session".to_owned(),
        },
        Err(error) => {
            tracing::warn!("Could not read {} session: {error}", BANK.label());
            SourceSyncResult {
                source,
                status: SyncStatus::Failed,
                message: "Sync failed".to_owned(),
            }
        }
    }
}
