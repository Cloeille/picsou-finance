//! SidecarSyncTemplate: the initiate / queue / execute / commit cycle every sidecar bank shares.
//! Each transition locks the session row. Network calls run outside transactions. A renewed
//! session can be committed separately before the financial import. Results for disconnected
//! or replaced sessions are discarded.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::db::AsDbHandle;
use crate::db::DbHandle;
use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::client::SidecarClient;
use super::error::{JobError, JobResult, SyncError};
use super::jobs::Pool;
use super::removals::SignIn;
use super::session::{self, NewSession, SessionKey, SidecarSession, SidecarSyncStatus};
use crate::AppState;
use crate::error::{AppError, AppResult};
use crate::ledger::members;
use crate::ledger::prices::PriceNeeds;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult, SyncStatus};
use crate::ledger::sync_values;
use crate::ledger::valuation;

/// Whose sessions a template runs: a built-in bank's, or one external connector's. A bank
/// names itself; a connector is named by its declaration, all of them sharing
/// [`SidecarBank::External`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    bank: SidecarBank,
    /// Empty for a built-in bank.
    connector_id: &'static str,
    label: &'static str,
    source: &'static str,
    /// The name of its sync executor: one queue per owner, so its syncs never overlap.
    queue: &'static str,
    /// The longest session a read may renew the stored one with, in bytes.
    session_max: usize,
}

impl Owner {
    pub fn bank(bank: SidecarBank) -> Self {
        Self {
            bank,
            connector_id: "",
            label: bank.label(),
            source: bank.source(),
            queue: bank.as_str(),
            session_max: usize::MAX,
        }
    }

    /// An external connector: its declared id, how messages and logs name it, and the source
    /// the scheduler and the reports know it by.
    pub fn connector(id: &'static str, label: &'static str, source: &'static str) -> Self {
        Self {
            bank: SidecarBank::External,
            connector_id: id,
            label,
            source,
            queue: source,
            session_max: usize::MAX,
        }
    }

    /// Bounds the session a read may bring back: a third party's is not trusted to stay small.
    pub fn with_session_max(mut self, bytes: usize) -> Self {
        self.session_max = bytes;
        self
    }

    pub fn key(&self) -> SessionKey<'static> {
        SessionKey {
            bank: self.bank,
            connector_id: self.connector_id,
        }
    }

    pub fn label(&self) -> &'static str {
        self.label
    }

    pub fn source(&self) -> &'static str {
        self.source
    }

    /// The one name its connection goes by in memory: its sync queue, its removals.
    pub fn connection(&self) -> &'static str {
        self.queue
    }

    fn owns(&self, session: &SidecarSession) -> bool {
        session.bank == self.bank && session.connector_id == self.connector_id
    }

    /// Replaces the member's session with a freshly authenticated one, in the caller's
    /// transaction; `prepare` sets the owner's own columns before the row is written.
    pub async fn replace_session(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        plain_state: &str,
        prepare: impl FnOnce(&mut NewSession) -> AppResult<()>,
    ) -> AppResult<SidecarSession> {
        if let Some(existing) = session::find_for_update(&mut *conn, self.key(), member_id).await? {
            session::delete(&mut *conn, existing.id).await?;
        }
        let now = state.clock.now();
        let mut draft = NewSession {
            bank: self.bank,
            connector_id: self.connector_id.to_owned(),
            connector_url: None,
            connector_name: None,
            member_id,
            session_state: state.crypto.encrypt(plain_state)?,
            encrypted_credentials: None,
            unsupported_contracts: None,
            region: None,
            validated_at: now,
        };
        prepare(&mut draft)?;
        Ok(session::insert(&mut *conn, &draft, now).await?)
    }
}

#[derive(Clone, Copy, Debug)]
enum ImportMode {
    Interactive,
    History,
    MemberSync(Owner),
}

impl ImportMode {
    fn interactive(history: bool) -> Self {
        if history {
            Self::History
        } else {
            Self::Interactive
        }
    }
}

/// One queued import, fenced to the session row and its member.
#[derive(Clone)]
pub struct SyncJob {
    pub session_id: i64,
    pub member_id: i64,
    pub plain_state: String,
    mode: ImportMode,
}

impl SyncJob {
    pub fn history(&self) -> bool {
        matches!(self.mode, ImportMode::History)
    }

    /// Only wrap a repeatable snapshot read. Login, token rotation and
    /// database writes stay outside this boundary, even when they use the same client.
    pub(crate) async fn read_snapshot<T, E, F>(
        &self,
        state: &AppState,
        read: impl Fn() -> F,
    ) -> JobResult<T>
    where
        F: Future<Output = Result<T, E>>,
        E: Into<JobError>,
    {
        let first = read().await.map_err(Into::into);
        let ImportMode::MemberSync(owner) = self.mode else {
            return first;
        };
        if !matches!(&first, Err(JobError::Sync(error)) if error.transient) {
            return first;
        }

        // Stay RUNNING so a manual request joins this job. No database connection
        // is held while a just-woken device or a restarting sidecar comes back.
        tokio::time::sleep(Duration::from_secs(5)).await;
        let current = session::find(&state.db, owner.key(), self.member_id).await?;
        if !current.is_some_and(|s| s.id == self.session_id && s.active && s.is_running()) {
            return first;
        }
        tracing::info!("Retrying {} snapshot after a temporary outage", owner.label);
        read().await.map_err(Into::into)
    }
}

impl fmt::Debug for SyncJob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncJob")
            .field("session_id", &self.session_id)
            .field("member_id", &self.member_id)
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

/// SidecarSyncStrategy: what differs between two banks once a job runs.
#[async_trait]
pub trait SyncStrategy: Send + Sync + 'static {
    /// The prepared data, built outside any transaction.
    type Prepared: Send + Sync + 'static;

    /// Opt in only when the adapter can prove a grant completed before the read failed.
    fn renewal_only_error(
        &self,
        _original: &str,
        _replacement: &str,
        _code: &str,
    ) -> Option<SidecarErrorCode> {
        None
    }

    /// Calls the sidecar and prepares its answer; may be slow.
    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Self::Prepared>;

    /// Writes the prepared data, in the job's transaction, once the template checked the session
    /// is still the active running one and before it marks it successful.
    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Self::Prepared,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()>;

    /// What the commit is about to price: the tickers its accounts will hold, the currencies it
    /// converts. The template asks the providers for them before the commit's transaction
    /// opens, so that pricing inside it awaits none while SQLite's only writer is held.
    fn price_needs(&self, _prepared: &Self::Prepared) -> PriceNeeds {
        PriceNeeds::default()
    }

    /// Work after the commit that must not fail the import.
    async fn after_commit(&self, _state: &AppState, _job: &SyncJob, _prepared: &Self::Prepared) {}

    /// A short count for the completion log line, such as "accounts=3".
    fn describe(&self, _prepared: &Self::Prepared) -> String {
        String::new()
    }

    /// Runs before a failure is recorded on the session, inside the same transaction.
    async fn on_failure(
        &self,
        _conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        _code: SidecarErrorCode,
    ) -> JobResult<()> {
        Ok(())
    }

    /// Whether an unexpected failure is logged by type only, because its message may carry payload.
    fn redacts_unexpected_failures(&self) -> bool {
        false
    }
}

pub struct SyncTemplate<S: SyncStrategy> {
    owner: Owner,
    strategy: Arc<S>,
    /// Every write first locks the member row, so creation and deletion serialize even when no
    /// session row exists yet (CORUM, Sofidy).
    locks_member: bool,
    pool: Pool,
    /// The bank's name in the queue's own messages, when it differs from its label (Natixis).
    queue_label: &'static str,
}

impl<S: SyncStrategy> Clone for SyncTemplate<S> {
    fn clone(&self) -> Self {
        Self {
            owner: self.owner,
            strategy: self.strategy.clone(),
            locks_member: self.locks_member,
            pool: self.pool,
            queue_label: self.queue_label,
        }
    }
}

pub fn error(code: SidecarErrorCode, message: impl Into<String>) -> SyncError {
    SyncError::new(code, message)
}

impl<S: SyncStrategy> SyncTemplate<S> {
    pub fn new(bank: SidecarBank, strategy: S, locks_member: bool) -> Self {
        Self::of(Owner::bank(bank), strategy, locks_member)
    }

    /// The template of any owner: a built-in bank ([`Self::new`]) or an external connector.
    pub fn of(owner: Owner, strategy: S, locks_member: bool) -> Self {
        Self {
            owner,
            strategy: Arc::new(strategy),
            locks_member,
            pool: Pool::SINGLE_WORKER,
            queue_label: owner.label,
        }
    }

    /// Names the bank `label` in the messages queue() answers with.
    pub fn with_queue_label(mut self, label: &'static str) -> Self {
        self.queue_label = label;
        self
    }

    /// Runs the jobs on a pool other than the single worker.
    pub fn with_pool(mut self, pool: Pool) -> Self {
        self.pool = pool;
        self
    }

    pub fn bank(&self) -> SidecarBank {
        self.owner.bank
    }

    pub fn owner(&self) -> Owner {
        self.owner
    }

    pub fn strategy(&self) -> &S {
        &self.strategy
    }

    pub async fn find(
        &self,
        state: &AppState,
        member_id: i64,
    ) -> AppResult<Option<SidecarSession>> {
        Ok(session::find(&state.db, self.owner.key(), member_id).await?)
    }

    async fn lock_member_if_needed(
        &self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
    ) -> AppResult<()> {
        if self.locks_member {
            members::lock_or_throw(&mut *conn, member_id).await?;
        }
        Ok(())
    }

    /// A successful read may invalidate the cookie or refresh token used to make it.
    /// Never replay this POST. Persist the replacement before even decoding amounts:
    /// a schema change or a rolled-back import must not force another login.
    pub(crate) async fn read_rotating_snapshot<T: serde::de::DeserializeOwned>(
        &self,
        state: &AppState,
        job: &SyncJob,
        client: SidecarClient,
        path: &str,
        timeout: Duration,
        message: &str,
    ) -> JobResult<Option<T>> {
        let response = client
            .post_raw(
                path,
                &serde_json::json!({ "sessionState": job.plain_state }),
                timeout,
            )
            .await
            .map_err(|e| client.map_call_error(message, e))?;
        if !response.is_success() {
            return Err(client
                .map_status(message, &response, Some(SidecarErrorCode::SessionExpired))
                .into());
        }
        let Some(mut payload) = client.decode_json(message, &response)? else {
            return Ok(None);
        };
        // A sidecar error envelope is never a renewal, even on a misreported HTTP 200.
        // Keep decoder errors out of logs: they may include values from the payload.
        let invalid = || error(SidecarErrorCode::UpstreamUnavailable, message);
        let object = payload.as_object_mut().ok_or_else(invalid)?;
        if object.contains_key("detail") {
            return Err(invalid().into());
        }
        if let Some(reason) = object.get("collectionError") {
            // This response must never reach an importer. In particular, an empty
            // plan list could close accounts even though no snapshot was collected.
            if object.len() != 2 {
                return Err(invalid().into());
            }
            let plain = object
                .get("sessionState")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(invalid)?;
            let code = self
                .strategy
                .renewal_only_error(
                    &job.plain_state,
                    plain,
                    reason.as_str().ok_or_else(invalid)?,
                )
                .ok_or_else(invalid)?;
            self.save_renewal(state, job, plain).await?;
            return Err(error(code, message).into());
        }
        match object.remove("sessionState") {
            Some(serde_json::Value::String(plain)) => {
                if !plain.trim().is_empty() && !sync_values::java_is_blank(&plain) {
                    self.save_renewal(state, job, &plain).await?;
                }
            }
            None | Some(serde_json::Value::Null) => {}
            Some(_) => return Err(invalid().into()),
        }
        Ok(Some(
            serde_json::from_value(payload).map_err(|_| invalid())?,
        ))
    }

    /// The bank already issued this state, whether on a read or a permitted re-login.
    /// Use the same lock order as the import and never revive a superseded session.
    pub(crate) async fn save_renewal(
        &self,
        state: &AppState,
        job: &SyncJob,
        plain: &str,
    ) -> JobResult<()> {
        if plain.len() > self.owner.session_max {
            let refused = format!("The session {} renewed is too large", self.owner.label);
            return Err(error(SidecarErrorCode::UpstreamUnavailable, refused).into());
        }
        let encrypted = state.crypto.encrypt(plain)?;
        let mut tx = state.db.begin().await?;
        self.lock_member_if_needed(&mut tx.as_handle(), job.member_id)
            .await?;
        let mut current = session::find_by_id_for_update(&mut tx, job.session_id, job.member_id)
            .await?
            .filter(|s| self.owner.owns(s) && s.active && s.is_running())
            .ok_or_else(|| {
                error(
                    SidecarErrorCode::SessionExpired,
                    format!("{} session changed", self.owner.label),
                )
            })?;
        let now = state.clock.now();
        current.update_session_state(encrypted, now);
        session::save(&mut tx, &current, now).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Queues an import of the stored session and returns the session as it stands; an import
    /// already in flight is left alone. An undecryptable session is recorded as failed for the
    /// banks that declare INVALID_SESSION_STATE.
    pub async fn queue(
        &self,
        state: &AppState,
        member_id: i64,
        history: bool,
    ) -> AppResult<SidecarSession> {
        self.queue_existing(state, member_id, ImportMode::interactive(history))
            .await
    }

    async fn queue_existing(
        &self,
        state: &AppState,
        member_id: i64,
        mode: ImportMode,
    ) -> AppResult<SidecarSession> {
        let label = self.queue_label;
        let mut tx = state.db.begin().await?;
        self.lock_member_if_needed(&mut tx.as_handle(), member_id)
            .await?;
        let mut current = session::find_for_update(&mut tx, self.owner.key(), member_id)
            .await?
            .ok_or_else(|| {
                error(
                    SidecarErrorCode::SessionExpired,
                    format!("No active {label} session. Please reconnect."),
                )
            })?;
        if !current.active {
            return Err(error(
                SidecarErrorCode::SessionExpired,
                format!("The {label} session expired. Please reconnect."),
            )
            .into());
        }
        if current.is_sync_in_flight() {
            return Ok(current);
        }
        let plain_state = match state.crypto.decrypt(&current.session_state) {
            Ok(plain) => plain,
            Err(e) => {
                if !self
                    .owner
                    .bank
                    .declares(SidecarErrorCode::InvalidSessionState)
                {
                    return Err(e.into());
                }
                let now = state.clock.now();
                current.mark_queued()?;
                current.mark_failed(SidecarErrorCode::InvalidSessionState, now)?;
                session::save(&mut tx, &current, now).await?;
                tx.commit().await?;
                tracing::warn!(
                    "Stored {label} session is unreadable (member={member_id}; type=CryptoError)"
                );
                return Err(error(
                    SidecarErrorCode::InvalidSessionState,
                    format!("The stored {label} session is unusable. Please reconnect."),
                )
                .into());
            }
        };
        let now = state.clock.now();
        current.mark_queued()?;
        current.updated_at = now;
        session::save(&mut tx, &current, now).await?;
        tx.commit().await?;
        self.submit(
            state,
            SyncJob {
                session_id: current.id,
                member_id,
                plain_state,
                mode,
            },
        )?;
        Ok(current)
    }

    /// Take it before asking the bank for a session, for `replace_and_queue`.
    pub fn sign_in(&self, state: &AppState, member_id: i64) -> SignIn {
        let removals = &state.connectors.removals;
        removals.sign_in(self.owner.connection(), member_id)
    }

    /// Keeps a sign-in the bank answered with a request for a code, for `resume_sign_in`.
    pub fn wait_for_code(
        &self,
        state: &AppState,
        member_id: i64,
        process_id: Option<&str>,
        sign_in: SignIn,
    ) {
        if let Some(process_id) = process_id {
            let removals = &state.connectors.removals;
            removals.wait_for_code(self.owner.connection(), member_id, process_id, sign_in);
        }
    }

    /// `sign_in` for the request that brings the code.
    pub fn resume_sign_in(&self, state: &AppState, member_id: i64, process_id: &str) -> SignIn {
        let removals = &state.connectors.removals;
        removals.resume(self.owner.connection(), member_id, process_id)
    }

    /// Replaces the member's session with a freshly authenticated one and queues its first import;
    /// `prepare` sets the bank-specific columns before the row is written. Returns the queued
    /// session captured before job submission so callers never race with `mark_running`. A
    /// connection removed since the sign-in started stays removed.
    pub async fn replace_and_queue(
        &self,
        state: &AppState,
        member_id: i64,
        sign_in: SignIn,
        plain_state: String,
        history: bool,
        prepare: impl FnOnce(&mut NewSession) -> AppResult<()>,
    ) -> AppResult<SidecarSession> {
        let mut tx = state.db.begin().await?;
        let job = self
            .insert_queued(
                state,
                &mut tx.as_handle(),
                member_id,
                plain_state,
                history,
                prepare,
            )
            .await?;
        let stored = session::find(&mut tx, self.owner.key(), member_id)
            .await?
            .ok_or_else(|| AppError::internal("queued sidecar session missing after insert"))?;
        // Last, because replacing the row waited for any removal that held it.
        let removals = &state.connectors.removals;
        let storing = removals.storing().await;
        if removals.removed_since(sign_in, self.owner.connection(), member_id) {
            return Err(error(
                SidecarErrorCode::AuthAttemptExpired,
                format!(
                    "The {} connection was removed during the login",
                    self.owner.label
                ),
            )
            .into());
        }
        tx.commit().await?;
        drop(storing);
        self.submit(state, job)?;
        Ok(stored)
    }

    /// As replace_and_queue, inside the caller's transaction; the caller submits the job once it
    /// commits.
    pub async fn insert_queued(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        plain_state: String,
        history: bool,
        prepare: impl FnOnce(&mut NewSession) -> AppResult<()>,
    ) -> AppResult<SyncJob> {
        if self.locks_member {
            members::lock_or_throw(&mut *conn, member_id).await?;
        } else if members::find_by_id(&mut *conn, member_id).await?.is_none() {
            return Err(AppError::NotFound("Family member not found".to_owned()));
        }
        let mut stored = self
            .owner
            .replace_session(state, conn, member_id, &plain_state, prepare)
            .await?;
        stored.mark_queued()?;
        session::save(&mut *conn, &stored, state.clock.now()).await?;
        Ok(SyncJob {
            session_id: stored.id,
            member_id,
            plain_state,
            mode: ImportMode::interactive(history),
        })
    }

    /// Whether a stored session was there to delete.
    pub async fn clear(&self, state: &AppState, member_id: i64) -> AppResult<bool> {
        let mut tx = state.db.begin().await?;
        self.lock_member_if_needed(&mut tx.as_handle(), member_id)
            .await?;
        session::find_for_update(&mut tx, self.owner.key(), member_id).await?;
        let removals = &state.connectors.removals;
        removals.record(self.owner.connection(), member_id).await;
        // By member, not by the row locked above: on PostgreSQL that lock may have waited for a
        // login that replaced the row, and then finds none.
        let removed = session::delete_of_member(&mut tx, self.owner.key(), member_id).await?;
        tx.commit().await?;
        Ok(removed)
    }

    /// Browser-backed jobs cannot survive a restart: persisted QUEUED/RUNNING states become a
    /// retryable failure instead of leaving the UI polling forever.
    pub async fn recover_interrupted(&self, state: &AppState) -> sqlx::Result<u64> {
        let recovered =
            session::mark_interrupted_failed(&state.db, self.owner.key(), state.clock.now())
                .await?;
        if recovered > 0 {
            tracing::warn!(
                "Recovered {recovered} interrupted {} sync job(s)",
                self.owner.label
            );
        }
        Ok(recovered)
    }

    /// Background imports use the stored session directly. Building a web status can
    /// decrypt additional fields (such as the masked phone) that a job never needs.
    pub async fn resync_reporting(&self, state: &AppState, member_id: i64) -> SourceSyncResult {
        let label = self.owner.label;
        let source = self.owner.source;
        let result = async {
            let current = self.find(state, member_id).await?;
            match current {
                Some(session) if session.active => {
                    // queue rechecks under lock in case of a disconnect or a manual import.
                    self.queue_existing(state, member_id, ImportMode::MemberSync(self.owner))
                        .await?;
                    Ok::<_, AppError>(result_of(source, SyncStatus::Queued, ""))
                }
                Some(SidecarSession {
                    last_sync_error: Some(error),
                    ..
                }) => {
                    let outcome = if self.owner.bank.needs_reauth(error) {
                        SyncStatus::NeedsReauth
                    } else {
                        SyncStatus::Failed
                    };
                    Ok(result_of(source, outcome, error.as_str()))
                }
                _ => Ok(result_of(
                    source,
                    SyncStatus::SkippedNotConnected,
                    "No active session",
                )),
            }
        }
        .await;
        match result {
            Ok(outcome) => outcome,
            Err(AppError::NotFound(_)) => {
                result_of(source, SyncStatus::SkippedNotConnected, "Member not found")
            }
            Err(AppError::Coded { code, .. }) => {
                tracing::warn!(
                    "Could not queue scheduled {label} sync (member={member_id}; code={code})"
                );
                // By its bank: the source of an external connector is its own, and names none.
                let bank = self.owner.bank;
                let ended = bank
                    .parse(Some(&code))
                    .is_some_and(|code| bank.needs_reauth(code));
                if ended {
                    result_of(source, SyncStatus::NeedsReauth, &code)
                } else {
                    result_of(source, SyncStatus::Failed, "Sync failed")
                }
            }
            Err(AppError::Status { status, .. })
                if status == http::StatusCode::UNPROCESSABLE_ENTITY =>
            {
                result_of(source, SyncStatus::Failed, "Sync failed")
            }
            Err(AppError::Internal(detail)) if detail.starts_with("database") => {
                tracing::error!(
                    "Database error during scheduled {label} sync (member={member_id})"
                );
                result_of(source, SyncStatus::Failed, "Database error")
            }
            Err(e) => {
                tracing::error!(
                    "{label} scheduled sync failed unexpectedly for member {member_id}: {e}"
                );
                result_of(source, SyncStatus::Failed, "Unexpected sync error")
            }
        }
    }

    /// Hands a queued job to the bank's executor; a job it refuses is recorded as failed.
    pub fn submit(&self, state: &AppState, job: SyncJob) -> AppResult<()> {
        let template = self.clone();
        let task_state = state.clone();
        let task_job = job.clone();
        let submitted = state
            .connectors
            .jobs
            .submit(self.owner.queue, self.pool, async move {
                template.execute(&task_state, task_job).await;
            });
        if submitted.is_err() {
            tracing::warn!(
                "{} sync executor refused a job (member={})",
                self.owner.label,
                job.member_id
            );
            let template = self.clone();
            let state = state.clone();
            tokio::spawn(async move {
                template
                    .mark_failed(
                        &state,
                        &job,
                        SidecarSyncStatus::Queued,
                        SidecarErrorCode::InternalError,
                    )
                    .await
            });
            return Err(error(
                SidecarErrorCode::InternalError,
                format!(
                    "Could not schedule the {} synchronization",
                    self.owner.label
                ),
            )
            .into());
        }
        Ok(())
    }

    async fn execute(&self, state: &AppState, job: SyncJob) {
        let label = self.owner.label;
        let started = state.clock.now();
        match self.mark_running(state, &job).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(_) => {
                // QUEUED was committed before submission. Without a terminal state, every
                // subsequent request would join a job that no worker is going to run.
                tracing::error!("{label} sync could not start (member={})", job.member_id);
                self.mark_failed(
                    state,
                    &job,
                    SidecarSyncStatus::Queued,
                    SidecarErrorCode::InternalError,
                )
                .await;
                return;
            }
        }
        let outcome = JobError::caught(async {
            let prepared = self.strategy.fetch(state, &job).await?;
            if self.commit(state, &job, &prepared).await? {
                tracing::info!(
                    "{label} sync completed (member={}; {})",
                    job.member_id,
                    self.strategy.describe(&prepared)
                );
                self.strategy.after_commit(state, &job, &prepared).await;
                // Back-propagate the ledger into the balance curves of this bank's own accounts
                // (the other sources are swept once per sync cycle) — only for banks whose feed
                // is proven complete over its window (COMPLETE_LEDGER_PREFIXES); a partial
                // ledger would draw permanently wrong days. Fortuneo is left to its own
                // after_commit pass, which scopes to complete ledgers. A failure never fails
                // the import.
                if self.owner.bank != crate::ledger::sidecar::SidecarBank::Fortuneo
                    && crate::ledger::providers::COMPLETE_LEDGER_PREFIXES
                        .contains(&self.owner.bank.id_prefix())
                    && let Err(e) = crate::ledger::reconstruct::reconstruct_provider_accounts(
                        state,
                        job.member_id,
                        self.owner.bank.id_prefix(),
                    )
                    .await
                {
                    tracing::warn!(
                        "{label} post-commit history reconstruction failed (member={}): {e}",
                        job.member_id
                    );
                }
                crate::ledger::transfers::after_import(
                    &state.db,
                    &*state.ledger.dividends,
                    job.member_id,
                    started,
                    state.clock.today(),
                    state.clock.now(),
                )
                .await;
            } else {
                tracing::info!(
                    "Discarded stale {label} sync result (member={})",
                    job.member_id
                );
            }
            Ok::<_, JobError>(())
        })
        .await;
        match outcome {
            Ok(()) => {}
            Err(JobError::Sync(sync)) => {
                let code = self.code_of(&sync);
                self.mark_failed(state, &job, SidecarSyncStatus::Running, code)
                    .await;
                tracing::warn!(
                    "{label} sync failed (member={}; code={code})",
                    job.member_id
                );
            }
            Err(other) => {
                self.mark_failed(
                    state,
                    &job,
                    SidecarSyncStatus::Running,
                    SidecarErrorCode::InternalError,
                )
                .await;
                if self.strategy.redacts_unexpected_failures() {
                    tracing::error!(
                        "{label} sync failed unexpectedly (member={}; type={})",
                        job.member_id,
                        kind(&other)
                    );
                } else {
                    tracing::error!(
                        "{label} sync failed unexpectedly (member={}): {other}",
                        job.member_id
                    );
                }
            }
        }
    }

    async fn mark_running(&self, state: &AppState, job: &SyncJob) -> AppResult<bool> {
        let label = self.owner.label;
        let mut tx = state.db.begin().await?;
        self.lock_member_if_needed(&mut tx.as_handle(), job.member_id)
            .await?;
        let Some(mut current) =
            session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await?
        else {
            tracing::info!(
                "{label} sync session disappeared before execution (member={})",
                job.member_id
            );
            return Ok(false);
        };
        if !current.active || !current.is_queued() {
            tracing::warn!(
                "{label} sync cannot start from state {} (member={}; active={})",
                current.sync_status,
                job.member_id,
                current.active
            );
            return Ok(false);
        }
        let now = state.clock.now();
        current.mark_running(now)?;
        session::save(&mut tx, &current, now).await?;
        tx.commit().await?;
        Ok(true)
    }

    async fn commit(
        &self,
        state: &AppState,
        job: &SyncJob,
        prepared: &S::Prepared,
    ) -> JobResult<bool> {
        let label = self.owner.label;
        let mut needs = self.strategy.price_needs(prepared);
        needs.merge(
            valuation::account_needs_of_member(&mut state.db.pool_handle(), job.member_id).await?,
        );
        state
            .ledger
            .prices
            .prefetch(&needs, state.clock.today())
            .await;
        let mut tx = state.db.begin().await?;
        self.lock_member_if_needed(&mut tx.as_handle(), job.member_id)
            .await?;
        let Some(mut current) =
            session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await?
        else {
            tracing::info!(
                "{label} sync session disappeared before commit (member={})",
                job.member_id
            );
            return Ok(false);
        };
        if !current.active || !current.is_running() {
            tracing::warn!(
                "{label} sync cannot commit from state {} (member={}; active={})",
                current.sync_status,
                job.member_id,
                current.active
            );
            return Ok(false);
        }
        let synced_at = state.clock.now();
        self.strategy
            .commit(
                state,
                &mut tx.as_handle(),
                &mut current,
                job,
                prepared,
                synced_at,
            )
            .await?;
        current.mark_successful(synced_at)?;
        session::save(&mut tx, &current, synced_at).await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Stale recovery can queue a new attempt on the same row while the old
    /// worker is finishing. Its late error must not expire the queued session.
    async fn mark_failed(
        &self,
        state: &AppState,
        job: &SyncJob,
        expected: SidecarSyncStatus,
        code: SidecarErrorCode,
    ) {
        let label = self.owner.label;
        let outcome = async {
            let mut tx = state.db.begin().await?;
            self.lock_member_if_needed(&mut tx.as_handle(), job.member_id)
                .await?;
            let Some(mut current) =
                session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await?
            else {
                tracing::info!(
                    "{label} sync session disappeared before failure was recorded (member={})",
                    job.member_id
                );
                return Ok(());
            };
            if !self.owner.owns(&current) || current.sync_status != expected {
                tracing::warn!(
                    "{label} sync failure ignored from state {} (member={}; code={code})",
                    current.sync_status,
                    job.member_id
                );
                return Ok(());
            }
            self.strategy
                .on_failure(&mut tx.as_handle(), &mut current, code)
                .await?;
            let now = state.clock.now();
            current.mark_failed(code, now)?;
            session::save(&mut tx, &current, now).await?;
            tx.commit().await?;
            Ok::<_, JobError>(())
        }
        .await;
        if let Err(e) = outcome {
            if self.strategy.redacts_unexpected_failures() {
                tracing::error!(
                    "Could not persist {label} sync failure (member={}; code={code}; type={})",
                    job.member_id,
                    kind(&e)
                );
            } else {
                tracing::error!(
                    "Could not persist {label} sync failure (member={}; code={code}): {e}",
                    job.member_id
                );
            }
        }
    }

    /// The bank's code for a SyncException, UPSTREAM_UNAVAILABLE when it names none of them.
    pub fn code_of(&self, error: &SyncError) -> SidecarErrorCode {
        sync_values::error_code(
            error.code(),
            self.owner.bank,
            SidecarErrorCode::UpstreamUnavailable,
        )
    }
}

fn kind(error: &JobError) -> &'static str {
    match error {
        JobError::Sync(_) => "SyncException",
        JobError::Db(_) => "DataAccessException",
        JobError::App(_) => "RuntimeException",
    }
}

fn result_of(source: &str, status: SyncStatus, message: &str) -> SourceSyncResult {
    SourceSyncResult {
        source: source.to_owned(),
        status,
        message: message.to_owned(),
    }
}
