//! Syncing an external connector. `POST /sync` is given the stored session and answers a
//! snapshot of the contract, which goes through the validation and the write a pushed snapshot
//! goes through (`connectors::snapshot`): a connector writes nothing a script could not, and
//! only under its own `ext_<id>_` accounts of the member whose session it is.
//!
//! The session a sync renews is stored before the snapshot is read, so a snapshot that is
//! refused does not cost the member a sign-in. Nothing a connector answers is logged.

use std::time::Duration;

use async_trait::async_trait;
use axum::extract::{Path, State};
use axum::response::Response;
use chrono::{DateTime, Utc};
use http::StatusCode;
use serde_json::Value;

use super::connection::{GRACE, SESSION_MAX, Status, bound, declared, ready, spend, stored};
use super::registry::{Declared, ManifestState};
use crate::AppState;
use crate::auth::Auth;
use crate::connectors::sidecar::keypad::no_store;
use crate::connectors::sidecar::template::{SyncJob, SyncStrategy, SyncTemplate, error};
use crate::connectors::sidecar::{JobError, JobResult, SidecarSession, SyncError, session};
use crate::connectors::snapshot::{self, CheckedSnapshot, ExternalSource, Refusal, Snapshot};
use crate::db::DbHandle;
use crate::error::{AppError, AppResult, FieldErrors};
use crate::http::client_ip::ClientIp;
use crate::http::json::parse_strict;
use crate::http::rate_limit::policies;
use crate::ledger::prices::PriceNeeds;
use crate::ledger::sidecar::{SidecarErrorCode, SourceSyncResult, SyncStatus};
use crate::mcp::snapshot_hook::MAX_BODY_BYTES;
use crate::routes::Routes;

const SYNC_FAILED: &str = "Could not sync with the connector";
const OUTSIDE: &str = "The connector's answer is outside the contract";
const INCOMPLETE: &str = "The connector's snapshot is incomplete";
const NOT_READY: &str = "The connector is unavailable";
const ANOTHER: &str = "The connector is not the one the session was opened with";
const SYNC_LIMITED: &str = "Too many syncs with this connector. Please wait before trying again.";
/// What a sync may answer: a snapshot and a session, both escaped as JSON.
const ANSWER_MAX: usize = 2 * (MAX_BODY_BYTES + SESSION_MAX);
/// The paths of a refused snapshot a log names: enough to find the fault, never the document.
const PATHS_LOGGED: usize = 5;

pub fn register(routes: &mut Routes) {
    routes.post("/api/external-connectors/{id}/sync", queue);
}

/// What differs between two connectors once a sync runs: nothing but which one is called.
pub struct Strategy {
    connector: Declared,
}

/// What a sync read: a snapshot of the contract, whose accounts it writes, and what writing
/// it is about to price.
pub struct Reading {
    source: ExternalSource,
    snapshot: CheckedSnapshot,
    needs: PriceNeeds,
}

/// The sync of one connector: a queue of its own, and every write behind the member's lock.
pub fn template(connector: &Declared) -> SyncTemplate<Strategy> {
    let strategy = Strategy {
        connector: connector.clone(),
    };
    SyncTemplate::of(connector.owner(), strategy, true)
}

/// The failure of a sync is a code of the contract (a `SyncError`): anything else would be
/// recorded as a fault of Picsou's own.
fn outside() -> SyncError {
    error(SidecarErrorCode::InvalidData, OUTSIDE)
}

impl Strategy {
    /// Fields that break the contract, as the code the member reads. A log names their paths,
    /// which are Picsou's own words: no value of the document.
    fn invalid(&self, errors: &FieldErrors, member_id: i64) -> SyncError {
        let paths: Vec<&str> = errors
            .keys()
            .take(PATHS_LOGGED)
            .map(String::as_str)
            .collect();
        tracing::warn!(
            "The {} sent a snapshot outside the contract (member={member_id}; fields={}; at={})",
            self.connector.owner().label(),
            errors.len(),
            paths.join(", ")
        );
        outside()
    }

    fn refused(&self, refusal: Refusal, member_id: i64) -> SyncError {
        match refusal {
            Refusal::Incomplete(_) => error(SidecarErrorCode::PortfolioIncomplete, INCOMPLETE),
            Refusal::Invalid(errors) => self.invalid(&errors, member_id),
        }
    }
}

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Reading;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Reading> {
        let connector = &self.connector;
        let registry = &state.connectors.external;
        let ManifestState::Ready(manifest) = registry.manifest(connector, &state.clock).await
        else {
            return Err(error(SidecarErrorCode::UpstreamUnavailable, NOT_READY).into());
        };
        // A session is only ever sent to the connector it was opened with.
        let key = connector.owner().key();
        let current = session::find(&state.db, key, job.member_id).await?;
        let opened_here = |session: &SidecarSession| {
            session.id == job.session_id && bound(session, connector, Some(&manifest.name))
        };
        if !current.as_ref().is_some_and(opened_here) {
            return Err(error(SidecarErrorCode::SessionExpired, ANOTHER).into());
        }
        let client = registry.client(connector, SidecarErrorCode::SessionExpired, ANSWER_MAX);
        let timeout = Duration::from_secs(manifest.sync_seconds().into()) + GRACE;
        let answer: Option<Value> = template(connector)
            .read_rotating_snapshot(state, job, client, "/sync", timeout, SYNC_FAILED)
            .await?;
        // Beside the session, put away by now, the answer holds the snapshot and nothing else.
        let Some(Value::Object(mut answer)) = answer else {
            return Err(outside().into());
        };
        let document = answer.remove("snapshot").filter(|_| answer.is_empty());
        let document = serde_json::to_vec(&document.ok_or_else(outside)?).map_err(|_| outside())?;
        if document.len() > MAX_BODY_BYTES {
            return Err(outside().into());
        }
        // What the reader refused is not repeated: it may quote the document.
        let snapshot: Snapshot = parse_strict(&document).map_err(|_| outside())?;
        let source = ExternalSource::new(connector.id, &manifest.name)
            .map_err(|refusal| self.refused(refusal, job.member_id))?
            .with_color(manifest.color.as_deref());
        let operations = snapshot.accounts.iter().any(|a| a.transactions.is_some());
        let snapshot = CheckedSnapshot::new(snapshot)
            .map_err(|refusal| self.refused(refusal, job.member_id))?;
        let checked = snapshot.checked();
        // Only what the manifest said the connector brings.
        let kinds = manifest.account_kinds();
        let undeclared = checked
            .accounts()
            .iter()
            .any(|account| !kinds.contains(&account.kind()));
        if undeclared || (operations && !manifest.brings_transactions()) {
            tracing::warn!(
                "The {} sent what its manifest does not declare (member={}; accountType={undeclared}; transactions={operations})",
                connector.owner().label(),
                job.member_id
            );
            return Err(outside().into());
        }
        let target = source.target(job.member_id);
        let needs = snapshot::rate_needs(&mut state.db.pool_handle(), target, &checked).await?;
        drop(checked);
        Ok(Reading {
            source,
            snapshot,
            needs,
        })
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        reading: &Reading,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        let checked = reading.snapshot.checked();
        let target = reading.source.target(job.member_id);
        match snapshot::write(state, conn, target, &checked, synced_at).await {
            Ok(_) => Ok(()),
            // What the write refuses of a snapshot the stored accounts do not allow (positions
            // left out of an account that holds some) is the connector's fault, not Picsou's.
            Err(JobError::App(AppError::Validation(errors))) => {
                Err(self.invalid(&errors, job.member_id).into())
            }
            Err(other) => Err(other),
        }
    }

    fn price_needs(&self, reading: &Reading) -> PriceNeeds {
        reading.needs.clone()
    }

    fn describe(&self, reading: &Reading) -> String {
        format!("accounts={}", reading.snapshot.checked().accounts().len())
    }

    fn redacts_unexpected_failures(&self) -> bool {
        true
    }
}

/// POST …/sync: queues a sync of the member's connection and answers 202 with its status. A
/// sync already on its way is joined, not doubled.
async fn queue(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Path(id): Path<String>,
) -> AppResult<Response> {
    let connector = declared(&state, &id)?;
    let manifest = ready(&state, connector).await?;
    if let Some(limited) = spend(&state, &policies::SYNC, connector, &ip, SYNC_LIMITED) {
        return Ok(limited);
    }
    // Set aside first when its connector is another: nothing is queued for that session.
    stored(&state, connector, Some(&manifest.name), auth.member_id).await?;
    let queued = template(connector)
        .queue(&state, auth.member_id, false)
        .await?;
    let mut answer = no_store(Status::of(Some(&queued)));
    *answer.status_mut() = StatusCode::ACCEPTED;
    Ok(answer)
}

fn result(connector: &Declared, status: SyncStatus, message: &str) -> SourceSyncResult {
    SourceSyncResult {
        source: connector.owner().source().to_owned(),
        status,
        message: message.to_owned(),
    }
}

/// The sync nobody asked for (the daily one, an assistant's): it reuses the stored session and
/// never signs in. A connector whose manifest does not allow it is left to its member.
pub async fn resync_reporting(
    state: &AppState,
    connector: &Declared,
    member_id: i64,
) -> SourceSyncResult {
    let key = connector.owner().key();
    // No trace of the connector's words: an error of the database, and whose sync it stopped.
    let unread = |error: String| {
        let label = connector.owner().label();
        tracing::error!(
            "The {label} sync could not read its session (member={member_id}): {error}"
        );
        result(connector, SyncStatus::Failed, "Database error")
    };
    match session::find(&state.db, key, member_id).await {
        Ok(Some(session)) if session.active => {}
        // One that is over waits for its member, whatever the connector's state.
        Ok(Some(_)) => return template(connector).resync_reporting(state, member_id).await,
        Ok(None) => {
            return result(
                connector,
                SyncStatus::SkippedNotConnected,
                "No active session",
            );
        }
        Err(e) => return unread(e.to_string()),
    }
    let registry = &state.connectors.external;
    let ManifestState::Ready(manifest) = registry.manifest(connector, &state.clock).await else {
        return result(connector, SyncStatus::Failed, NOT_READY);
    };
    if !manifest.syncs_unattended() {
        return result(
            connector,
            SyncStatus::Skipped,
            "Syncs only when its member asks",
        );
    }
    if let Err(e) = stored(state, connector, Some(&manifest.name), member_id).await {
        return unread(format!("{e:?}"));
    }
    template(connector).resync_reporting(state, member_id).await
}

/// At startup: a sync a restart interrupted becomes a failure its member can retry.
pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    let mut recovered = 0;
    for connector in state.connectors.external.declared() {
        recovered += template(connector).recover_interrupted(state).await?;
    }
    Ok(recovered)
}
