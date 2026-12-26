//! BpceSyncEngine (track T6): what the BPCE banks (Caisse d'Epargne, Banque Populaire) share.
//! Their sidecars speak one contract, so the keypad login, the job state machine and the import
//! of current accounts, savings books, cards, loans, PER and assurance vie live here once; each
//! bank module adds its own /initiate body and the branding of its accounts.
//!
//! The password never reaches Picsou: /initiate answers with the bank's keypad, the user clicks
//! it in the browser, /keypad forwards only the positions and /complete waits for the phone
//! approval. Only the approved session and encrypted identifier survive login.

mod adapter;
mod commit;
mod per;
mod prepare;
pub mod web;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use crate::db::{AsDbHandle, DbHandle};
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex as AsyncMutex;

pub use adapter::{InitiateResult, initiate as sidecar_initiate};

use super::sidecar::template::error;
use super::sidecar::{
    JobResult, NewSession, SidecarSession, SidecarSyncStatus, SyncError, SyncJob, SyncStrategy,
    SyncTemplate, session,
};
use crate::AppState;
use crate::error::AppResult;
use crate::http::rate_limit::Policy;
use crate::ledger::members;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult, SyncStatus};
use crate::ledger::sync_values;

/// The keypad is 10 images in 5 columns; anything else is a changed page.
const KEYPAD_KEY_COUNT: usize = 10;
const KEYPAD_COLUMNS: i32 = 5;
/// A key image is a small PNG (about 920 bytes live); bigger is not a key image.
const KEYPAD_MAX_IMAGE_LENGTH: usize = 16 * 1024;
const KEYPAD_IMAGE_PREFIX: &str = "data:image/png;base64,";
/// How long the user has to approve on the phone once the keypad was submitted. The sidecar
/// waits 150 s, so this ceiling is what bounds a stale process id afterwards.
const KEYPAD_APPROVAL_WINDOW_SECONDS: i64 = 180;
const MAX_UNSUPPORTED_ID: usize = 128;

/// What the stamped accounts carry: account.provider, and the institution whose logo they get.
pub struct Branding {
    pub provider: &'static str,
    /// (country, institution name) to look the logo up under, or None for no logo.
    pub logo: Option<(&'static str, &'static str)>,
}

/// BpceBank: everything that tells one BPCE bank from the other.
pub struct Bank {
    pub codes: SidecarBank,
    /// Prefixed to every account and transaction id, so two banks never collide.
    pub prefix: &'static str,
    pub auth_policy: &'static Policy,
    pub keypad_policy: &'static Policy,
    /// The branding of a session's sync, from its stored region.
    pub branding: fn(Option<&str>) -> Branding,
}

impl Bank {
    pub fn provider(&self) -> &'static str {
        self.codes.label()
    }

    /// The saved identifier is only for the interactive keypad flow. A scheduled
    /// job can read accounts with the approved session and cannot start a login.
    ///
    /// A member holds several connections: each active one that is not already in flight is
    /// queued as its own member-sync job, and one that cannot be read or queued does not stop
    /// the others. The result is the best outcome of the connections, a queued one first.
    pub(crate) async fn resync_reporting(
        &'static self,
        state: &AppState,
        member_id: i64,
    ) -> SourceSyncResult {
        let result = self.member_sync_outcome(state, member_id).await;
        self.template().report(member_id, result)
    }

    async fn member_sync_outcome(
        &'static self,
        state: &AppState,
        member_id: i64,
    ) -> AppResult<SourceSyncResult> {
        let source = self.codes.source();
        let outcome = |status: SyncStatus, message: &str| SourceSyncResult {
            source: source.to_owned(),
            status,
            message: message.to_owned(),
        };
        let mut best: Option<(u8, AppResult<SourceSyncResult>)> = None;
        let rows = session::find_all(&state.db, self.codes, member_id).await?;
        for row in rows {
            let (rank, result) = if row.active {
                match queue_member_sync_row(state, self, member_id, row.id).await {
                    Ok(true) => (3, Ok(outcome(SyncStatus::Queued, ""))),
                    Ok(false) => (
                        0,
                        Ok(outcome(
                            SyncStatus::SkippedNotConnected,
                            "No active session",
                        )),
                    ),
                    Err(e) => (2, Err(e)),
                }
            } else if let Some(error) = row.last_sync_error {
                let status = if self.codes.needs_reauth(error) {
                    SyncStatus::NeedsReauth
                } else {
                    SyncStatus::Failed
                };
                (1, Ok(outcome(status, error.as_str())))
            } else {
                (
                    0,
                    Ok(outcome(
                        SyncStatus::SkippedNotConnected,
                        "No active session",
                    )),
                )
            };
            if best.as_ref().is_none_or(|(held, _)| rank > *held) {
                best = Some((rank, result));
            }
        }
        best.map_or_else(
            || {
                Ok(outcome(
                    SyncStatus::SkippedNotConnected,
                    "No active session",
                ))
            },
            |(_, result)| result,
        )
    }

    fn template(&'static self) -> SyncTemplate<Strategy> {
        // The import files card settlements and loan rows after it wrote its rows, and that locks
        // the member: taken first, it cannot wait for the transfer pairing, which does the same.
        SyncTemplate::new(self.codes, Strategy { bank: self }, true)
    }
}

/// What the row a login opens carries besides the session: the identifier that logged in
/// (encrypted) and Banque Populaire's regional bank, both captured when the login starts.
#[derive(Clone)]
pub struct SessionSeed {
    pub encrypted_credentials: Option<String>,
    pub region: Option<String>,
}

/// A login in flight. Only one deadline is set: the keypad's while the user clicks, the
/// approval window's once the digits were sent.
#[derive(Clone)]
struct PendingLogin {
    member_id: i64,
    keypad_expires_at: Option<DateTime<Utc>>,
    approval_expires_at: Option<DateTime<Utc>>,
    seed: SessionSeed,
    generation: u64,
}

impl fmt::Debug for PendingLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingLogin")
            .field("member_id", &self.member_id)
            .finish_non_exhaustive()
    }
}

impl PendingLogin {
    fn deadline(&self) -> Option<DateTime<Utc>> {
        self.approval_expires_at.or(self.keypad_expires_at)
    }
}

#[derive(Default)]
struct LoginState {
    pending: HashMap<String, PendingLogin>,
    generations: HashMap<i64, u64>,
}

/// The logins of one bank in one running application: process-local on purpose, a restart drops
/// the attempt and the user starts again.
#[derive(Default)]
struct Logins {
    state: Mutex<LoginState>,
    /// sessionWriteLock: a session write and a disconnect of the same bank never interleave.
    write: AsyncMutex<()>,
}

impl Logins {
    fn lock(&self) -> std::sync::MutexGuard<'_, LoginState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn generation(&self, member_id: i64) -> u64 {
        self.lock()
            .generations
            .get(&member_id)
            .copied()
            .unwrap_or(0)
    }

    fn evict_expired(&self, now: DateTime<Utc>) -> usize {
        let mut guard = self.lock();
        let before = guard.pending.len();
        guard
            .pending
            .retain(|_, p| p.deadline().is_some_and(|d| d > now));
        before - guard.pending.len()
    }
}

#[derive(Default)]
struct BpceLogins(Mutex<HashMap<SidecarBank, Arc<Logins>>>);

fn bpce_logins(state: &AppState) -> Arc<BpceLogins> {
    state.connectors.jobs.local::<BpceLogins>("bpce-logins")
}

fn logins(state: &AppState, bank: &Bank) -> Arc<Logins> {
    bpce_logins(state)
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(bank.codes)
        .or_default()
        .clone()
}

/// The scheduled sweep of abandoned BPCE (Caisse d'Epargne and Banque Populaire) keypad and
/// phone-approval logins.
pub fn evict_expired_pending_logins(state: &AppState) -> usize {
    let now = state.clock.now();
    let banks: Vec<Arc<Logins>> = bpce_logins(state)
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .values()
        .cloned()
        .collect();
    banks.into_iter().map(|l| l.evict_expired(now)).sum()
}

fn attempt_expired(bank: &Bank) -> SyncError {
    error(
        SidecarErrorCode::AuthAttemptExpired,
        format!(
            "This {} sign-in attempt expired. Please start again.",
            bank.provider()
        ),
    )
}

fn connection_removed(bank: &Bank) -> SyncError {
    error(
        SidecarErrorCode::AuthAttemptExpired,
        format!(
            "The {} connection was removed during the login",
            bank.provider()
        ),
    )
}

/// The pending login to show: the bank's keypad, to be clicked by the user, and its lifetime.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitiateResponse {
    pub process_id: String,
    pub keypad: KeypadView,
    pub expires_in_seconds: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct KeypadView {
    pub images: Vec<String>,
    pub columns: i32,
}

/// Starts a login. \`call\` makes the one sidecar call (no retry); \`seed\` is what the row this
/// login opens will carry. A failure leaves any stored session as it was.
pub async fn initiate(
    state: &AppState,
    bank: &Bank,
    member_id: i64,
    seed: SessionSeed,
    call: impl Future<Output = Result<InitiateResult, SyncError>>,
) -> AppResult<InitiateResponse> {
    let logins = logins(state, bank);
    let generation = logins.generation(member_id);
    let result = call.await?;
    let (Some(process_id), Some(keypad)) = (
        result.process_id.filter(|p| !p.trim().is_empty()),
        result.keypad,
    ) else {
        return Err(unusable_challenge(bank).into());
    };
    let expires_in_seconds = result.expires_in_seconds.unwrap_or(0);
    if expires_in_seconds <= 0 {
        return Err(unusable_challenge(bank).into());
    }
    let keypad = safe_keypad(bank, keypad)?;
    let now = state.clock.now();
    let pending = PendingLogin {
        member_id,
        keypad_expires_at: Some(now + Duration::seconds(i64::from(expires_in_seconds))),
        approval_expires_at: None,
        seed,
        generation,
    };
    {
        let _write = logins.write.lock().await;
        let mut guard = logins.lock();
        // Swept on every start: a stale process id must never be reachable again.
        guard
            .pending
            .retain(|_, p| p.deadline().is_some_and(|d| d > now));
        register(bank, &mut guard, process_id.clone(), pending)?;
    }
    Ok(InitiateResponse {
        process_id,
        keypad,
        expires_in_seconds,
    })
}

fn unusable_challenge(bank: &Bank) -> SyncError {
    error(
        SidecarErrorCode::UpstreamFormatChanged,
        format!(
            "{} did not return a usable sign-in challenge",
            bank.provider()
        ),
    )
}

/// Puts a login in the map unless a disconnect ran since it started. Called under the write lock.
fn register(
    bank: &Bank,
    state: &mut LoginState,
    process_id: String,
    pending: PendingLogin,
) -> Result<(), SyncError> {
    let current = state
        .generations
        .get(&pending.member_id)
        .copied()
        .unwrap_or(0);
    if current != pending.generation {
        return Err(connection_removed(bank));
    }
    state.pending.insert(process_id, pending);
    Ok(())
}

/// A keypad that cannot be shown to a user as it is becomes KEYPAD_CHANGED, never registered.
fn safe_keypad(bank: &Bank, keypad: adapter::Keypad) -> Result<KeypadView, SyncError> {
    let images: Option<Vec<String>> = keypad
        .images
        .filter(|images| images.len() == KEYPAD_KEY_COUNT)
        .and_then(|images| images.into_iter().collect());
    match images {
        Some(images)
            if keypad.columns == Some(KEYPAD_COLUMNS)
                && images.iter().all(|i| displayable_key_image(i)) =>
        {
            Ok(KeypadView {
                images,
                columns: KEYPAD_COLUMNS,
            })
        }
        _ => Err(error(
            SidecarErrorCode::KeypadChanged,
            format!(
                "{} changed its login page. Nothing was sent.",
                bank.provider()
            ),
        )),
    }
}

/// A PNG data URI under the size cap whose payload is plain base64: the string goes to the UI as
/// it is, so nothing else may ride along in it.
fn displayable_key_image(image: &str) -> bool {
    let Some(payload) = image.strip_prefix(KEYPAD_IMAGE_PREFIX) else {
        return false;
    };
    if image.encode_utf16().count() > KEYPAD_MAX_IMAGE_LENGTH || payload.is_empty() {
        return false;
    }
    let body = payload.trim_end_matches('=');
    payload.len() - body.len() <= 2
        && !body.is_empty()
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

/// Removes a pending login for its owner, or refuses without burning the owner's attempt.
fn take(
    bank: &Bank,
    logins: &Logins,
    process_id: &str,
    member_id: i64,
) -> Result<PendingLogin, SyncError> {
    let mut guard = logins.lock();
    match guard.pending.get(process_id) {
        Some(pending) if pending.member_id == member_id => {}
        _ => return Err(attempt_expired(bank)),
    }
    guard
        .pending
        .remove(process_id)
        .ok_or_else(|| attempt_expired(bank))
}

/// Clicks the digits the user chose. Single use, no retry: the process is taken out before the
/// sidecar is called. The positions are the password in disguise and are never logged.
pub async fn submit_keypad(
    state: &AppState,
    bank: &Bank,
    process_id: &str,
    positions: &[i32],
    member_id: i64,
) -> AppResult<()> {
    let logins = logins(state, bank);
    let pending = take(bank, &logins, process_id, member_id)?;
    if pending.approval_expires_at.is_some() {
        return Err(attempt_expired(bank).into());
    }
    if pending
        .keypad_expires_at
        .is_none_or(|expires| expires <= state.clock.now())
    {
        return Err(error(
            SidecarErrorCode::KeypadExpired,
            format!("The {} keypad expired. Start again.", bank.provider()),
        )
        .into());
    }
    adapter::submit_keypad(state, bank, process_id, positions).await?;
    let approving = PendingLogin {
        keypad_expires_at: None,
        approval_expires_at: Some(
            state.clock.now() + Duration::seconds(KEYPAD_APPROVAL_WINDOW_SECONDS),
        ),
        ..pending
    };
    let _write = logins.write.lock().await;
    register(bank, &mut logins.lock(), process_id.to_owned(), approving)?;
    Ok(())
}

/// Finishes a login the user approved on the phone and stores its encrypted session; it does not
/// queue a sync, the user triggers it.
pub async fn complete(
    state: &AppState,
    bank: &Bank,
    process_id: &str,
    member_id: i64,
) -> AppResult<()> {
    let logins = logins(state, bank);
    let pending = take(bank, &logins, process_id, member_id)?;
    if pending
        .approval_expires_at
        .is_none_or(|expires| expires <= state.clock.now())
    {
        return Err(attempt_expired(bank).into());
    }
    let plain_state = adapter::complete(state, bank, process_id)
        .await?
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            error(
                SidecarErrorCode::UpstreamFormatChanged,
                format!("{} did not return a session", bank.provider()),
            )
        })?;
    let _write = logins.write.lock().await;
    if logins.generation(member_id) != pending.generation {
        return Err(connection_removed(bank).into());
    }
    let mut tx = state.db.begin().await?;
    // Member first, then the session, as a sync does: the insert below checks the member too.
    members::lock_or_throw(&mut tx, member_id).await?;
    let SessionSeed {
        encrypted_credentials,
        region,
    } = pending.seed;
    // The connection holding this identifier at this region is replaced, any other login adds
    // one. Matched here, under the write lock, so two logins racing with one identifier still
    // leave a single row. The match uses the fingerprint, which outlives a forgotten identifier.
    let fingerprint = encrypted_credentials
        .as_deref()
        .and_then(|c| read_customer_id(state, bank, c))
        .map(|identifier| fingerprint_of(state, bank, member_id, region.as_deref(), &identifier));
    if let Some(fingerprint) = &fingerprint {
        for row in session::find_all(&mut tx, bank.codes, member_id).await? {
            if row.region == region
                && row_fingerprint(state, bank, &row).as_ref() == Some(fingerprint)
                && let Some(previous) =
                    locked_row(&mut tx.as_handle(), bank, member_id, row.id).await?
            {
                session::delete(&mut tx, previous.id).await?;
            }
        }
    }
    let now = state.clock.now();
    let draft = NewSession {
        bank: bank.codes,
        member_id,
        session_state: state.crypto.encrypt(&plain_state)?,
        encrypted_credentials,
        unsupported_contracts: None,
        region,
        identifier_fingerprint: fingerprint,
        validated_at: now,
    };
    session::insert(&mut tx, &draft, now).await?;
    tx.commit().await?;
    Ok(())
}

/// A keyed one-way tag of an identifier, scoped to the member, the bank and the region (blank
/// outside Banque Populaire). Two logins with one identifier share it, nothing else does, and it
/// cannot be turned back into the identifier.
fn fingerprint_of(
    state: &AppState,
    bank: &Bank,
    member_id: i64,
    region: Option<&str>,
    customer_id: &str,
) -> String {
    state.crypto.fingerprint(
        &[
            bank.codes.as_str(),
            &member_id.to_string(),
            region.unwrap_or_default(),
        ],
        customer_id,
    )
}

/// The fingerprint a connection answers to: the stored one, which survives a forgotten
/// identifier, or one computed from a readable remembered identifier (a row stored before the
/// fingerprint existed). None for a row that cannot be identified.
fn row_fingerprint(state: &AppState, bank: &Bank, row: &SidecarSession) -> Option<String> {
    row.identifier_fingerprint.clone().or_else(|| {
        let identifier = read_customer_id(state, bank, row.encrypted_credentials.as_deref()?)?;
        Some(fingerprint_of(
            state,
            bank,
            row.member_id,
            row.region.as_deref(),
            &identifier,
        ))
    })
}

/// The member's row `id` at this bank, locked; None when it is gone or belongs to another bank.
async fn locked_row(
    conn: &mut DbHandle<'_>,
    bank: &Bank,
    member_id: i64,
    id: i64,
) -> sqlx::Result<Option<SidecarSession>> {
    Ok(session::find_by_id_for_update(&mut *conn, id, member_id)
        .await?
        .filter(|s| s.bank == bank.codes))
}

/// Queues an import of every active connection that is not already in flight; the single
/// worker runs them one after the other. Answers the aggregate status as it stands once queued.
pub async fn queue_sync(
    state: &AppState,
    bank: &'static Bank,
    member_id: i64,
) -> AppResult<StatusResponse> {
    let label = bank.provider();
    let mut tx = state.db.begin().await?;
    let mut rows = Vec::new();
    for row in session::find_all(&mut tx, bank.codes, member_id).await? {
        if let Some(locked) = locked_row(&mut tx.as_handle(), bank, member_id, row.id).await? {
            rows.push(locked);
        }
    }
    if rows.is_empty() {
        return Err(error(
            SidecarErrorCode::SessionExpired,
            format!("No active {label} session. Please reconnect."),
        )
        .into());
    }
    if !rows.iter().any(|r| r.active) {
        return Err(error(
            SidecarErrorCode::SessionExpired,
            format!("The {label} session expired. Please reconnect."),
        )
        .into());
    }
    let now = state.clock.now();
    let in_flight_before = rows.iter().any(SidecarSession::is_sync_in_flight);
    let mut jobs = Vec::new();
    let mut unreadable = false;
    for row in rows
        .iter_mut()
        .filter(|r| r.active && !r.is_sync_in_flight())
    {
        row.mark_queued()?;
        match state.crypto.decrypt(&row.session_state) {
            Ok(plain_state) => jobs.push(SyncJob::interactive(row.id, member_id, plain_state)),
            Err(_) => {
                // Unreadable (wrong key, corrupted): this connection is dead, not a server fault.
                row.mark_failed(SidecarErrorCode::InvalidSessionState, now)?;
                tracing::warn!(
                    "Stored {label} session is unreadable (member={member_id}; type=CryptoError)"
                );
                unreadable = true;
            }
        }
        session::save(&mut tx, row, now).await?;
    }
    tx.commit().await?;
    // A bad row is only an error when nothing else was queued or is still running.
    if unreadable && !rows.iter().any(SidecarSession::is_sync_in_flight) {
        return Err(error(
            SidecarErrorCode::InvalidSessionState,
            format!("The stored {label} session is unusable. Please reconnect."),
        )
        .into());
    }
    // Read before the jobs start, so the answer never races with their first transition.
    let status = aggregate(rows.iter().map(|r| status_of(state, bank, r)).collect());
    // Every job is handed over even when one is refused: a refused one is recorded as failed,
    // and the others must not stay QUEUED behind it.
    let template = bank.template();
    let mut scheduled = 0;
    let mut refused = Vec::new();
    for job in jobs {
        match template.submit(state, job) {
            Ok(()) => scheduled += 1,
            Err(e) => refused.push(e),
        }
    }
    // Refusing is an error only when nothing runs because of this request: a job that started
    // (or one already running) keeps the answer accepted, with the counts to tell the rest.
    if refused.is_empty() {
        return Ok(status);
    }
    if scheduled == 0 && !in_flight_before {
        return Err(refused.swap_remove(0));
    }
    Ok(StatusResponse {
        scheduled_count: Some(scheduled),
        refused_count: Some(refused.len()),
        ..status
    })
}

/// Queues the scheduled import of one connection. True when it is queued or already in flight,
/// false when the row is gone or no longer active; an unreadable session is marked failed and
/// raised, for the caller to report without stopping the other connections.
async fn queue_member_sync_row(
    state: &AppState,
    bank: &'static Bank,
    member_id: i64,
    id: i64,
) -> AppResult<bool> {
    let label = bank.provider();
    let mut tx = state.db.begin().await?;
    let Some(mut row) = locked_row(&mut tx.as_handle(), bank, member_id, id).await? else {
        return Ok(false);
    };
    if !row.active {
        return Ok(false);
    }
    if row.is_sync_in_flight() {
        return Ok(true);
    }
    let now = state.clock.now();
    let plain_state = match state.crypto.decrypt(&row.session_state) {
        Ok(plain) => plain,
        Err(_) => {
            row.mark_queued()?;
            row.mark_failed(SidecarErrorCode::InvalidSessionState, now)?;
            session::save(&mut tx, &row, now).await?;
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
    row.mark_queued()?;
    session::save(&mut tx, &row, now).await?;
    tx.commit().await?;
    bank.template().submit(
        state,
        SyncJob::member_sync(bank.codes, row.id, member_id, plain_state),
    )?;
    Ok(true)
}

/// One status for all the member's connections, see [`aggregate`].
pub async fn get_status(
    state: &AppState,
    bank: &Bank,
    member_id: i64,
) -> AppResult<StatusResponse> {
    Ok(aggregate(list_statuses(state, bank, member_id).await?))
}

/// One status per connection, oldest first.
pub async fn list_statuses(
    state: &AppState,
    bank: &Bank,
    member_id: i64,
) -> AppResult<Vec<StatusResponse>> {
    Ok(session::find_all(&state.db, bank.codes, member_id)
        .await?
        .iter()
        .map(|s| status_of(state, bank, s))
        .collect())
}

/// Deletes the connection `session_id`, or every connection of the member when None (the bank
/// session itself is not revoked). Once that is committed, every login of the member in flight
/// is cancelled, so an approval on the phone after this stores nothing; a scoped delete that
/// finds no row cancels nothing. Whether a session was deleted.
pub async fn clear_session(
    state: &AppState,
    bank: &Bank,
    member_id: i64,
    session_id: Option<i64>,
) -> AppResult<bool> {
    let logins = logins(state, bank);
    let _write = logins.write.lock().await;
    let mut tx = state.db.begin().await?;
    let ids = match session_id {
        Some(id) => vec![id],
        None => session::find_all(&mut tx, bank.codes, member_id)
            .await?
            .iter()
            .map(|s| s.id)
            .collect(),
    };
    let mut removed = false;
    for id in ids {
        if let Some(row) = locked_row(&mut tx.as_handle(), bank, member_id, id).await? {
            session::delete(&mut tx, row.id).await?;
            removed = true;
        }
    }
    tx.commit().await?;
    if removed || session_id.is_none() {
        let mut guard = logins.lock();
        *guard.generations.entry(member_id).or_insert(0) += 1;
        guard.pending.retain(|_, p| p.member_id != member_id);
    }
    Ok(removed)
}

/// Persisted QUEUED or RUNNING syncs cannot survive a restart: they become a retryable failure.
pub async fn recover_interrupted(state: &AppState, bank: &'static Bank) -> sqlx::Result<u64> {
    bank.template().recover_interrupted(state).await
}

/// A contract the sidecar saw but Picsou does not import, as stored on the session row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredUnsupported {
    #[serde(default)]
    external_id: Option<String>,
    #[serde(default)]
    family_code: Option<String>,
    #[serde(default)]
    sub_family_code: Option<String>,
}

/// UnsupportedContract as the status shows it.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsupportedContract {
    pub external_id: String,
    pub family_code: Option<String>,
    pub sub_family_code: Option<String>,
}

impl UnsupportedContract {
    /// Bounded whatever was sent or stored: an out-of-shape code becomes "?".
    fn bounded(
        external_id: Option<&str>,
        family_code: Option<&str>,
        sub_family_code: Option<&str>,
    ) -> Self {
        Self {
            external_id: sync_values::limit(external_id, MAX_UNSUPPORTED_ID, "?"),
            family_code: unsupported_code(family_code),
            sub_family_code: unsupported_code(sub_family_code),
        }
    }
}

/// Null when no code was sent, the code when it is short and plain, else "?".
fn unsupported_code(raw: Option<&str>) -> Option<String> {
    let cleaned = sync_values::clean(raw)?;
    let plain = (1..=8).contains(&cleaned.len())
        && cleaned
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    Some(if plain { cleaned } else { "?".to_owned() })
}

fn serialize_unsupported(unsupported: &[UnsupportedContract]) -> String {
    let stored: Vec<StoredUnsupported> = unsupported
        .iter()
        .map(|u| StoredUnsupported {
            external_id: Some(u.external_id.clone()),
            family_code: u.family_code.clone(),
            sub_family_code: u.sub_family_code.clone(),
        })
        .collect();
    serde_json::to_string(&stored).expect("unsupported contracts serialize")
}

/// A list stored by an earlier version was not bounded: the write-side bounds apply on read, and
/// an unreadable list is an empty one.
fn parse_unsupported(bank: &Bank, json: Option<&str>) -> Vec<UnsupportedContract> {
    let Some(json) = json.filter(|j| !j.trim().is_empty()) else {
        return Vec::new();
    };
    match serde_json::from_str::<Option<Vec<Option<StoredUnsupported>>>>(json) {
        Ok(stored) => stored
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .filter(|u| u.external_id.is_some() && u.family_code.is_some())
            .map(|u| {
                UnsupportedContract::bounded(
                    u.external_id.as_deref(),
                    u.family_code.as_deref(),
                    u.sub_family_code.as_deref(),
                )
            })
            .collect(),
        Err(_) => {
            tracing::warn!(
                "Stored {} unsupported-contract list is unreadable",
                bank.provider()
            );
            Vec::new()
        }
    }
}

/// SessionStatusResponse of the BPCE banks: one connection's, or the aggregate of all of them.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusResponse {
    /// The connection's row id; None for the aggregate of several and for no connection.
    pub id: Option<i64>,
    pub is_active: bool,
    pub sync_status: SidecarSyncStatus,
    pub last_sync_started_at: Option<DateTime<Utc>>,
    pub last_sync_completed_at: Option<DateTime<Utc>>,
    pub last_successful_sync_at: Option<DateTime<Utc>>,
    pub last_sync_error: Option<SidecarErrorCode>,
    pub unsupported: Vec<UnsupportedContract>,
    /// An identifier is remembered: a reconnect can send a blank one. Never the value itself.
    pub remembered: bool,
    pub unsupported_count: usize,
    /// The last 3 characters of the stored identifier, to tell connections apart; never more.
    pub identifier_hint: Option<String>,
    /// Only on a sync answer where the executor refused some connections: how many were queued
    /// and how many were not. Absent when every connection was queued.
    pub scheduled_count: Option<usize>,
    pub refused_count: Option<usize>,
}

impl StatusResponse {
    fn inactive() -> Self {
        Self {
            id: None,
            is_active: false,
            sync_status: SidecarSyncStatus::Idle,
            last_sync_started_at: None,
            last_sync_completed_at: None,
            last_successful_sync_at: None,
            last_sync_error: None,
            unsupported: Vec::new(),
            remembered: false,
            unsupported_count: 0,
            identifier_hint: None,
            scheduled_count: None,
            refused_count: None,
        }
    }
}

/// None is inactive and one is itself. Several are active when any is, and their sync state is
/// RUNNING, then QUEUED, then FAILED (with the first failed row's error), then SUCCESS; they carry
/// no id, hint or remembered flag, since no single identifier speaks for them.
fn aggregate(mut rows: Vec<StatusResponse>) -> StatusResponse {
    if rows.len() <= 1 {
        return rows.pop().unwrap_or_else(StatusResponse::inactive);
    }
    let sync_status = [
        SidecarSyncStatus::Running,
        SidecarSyncStatus::Queued,
        SidecarSyncStatus::Failed,
        SidecarSyncStatus::Success,
    ]
    .into_iter()
    .find(|wanted| rows.iter().any(|r| r.sync_status == *wanted))
    .unwrap_or(SidecarSyncStatus::Idle);
    let last_sync_error = if sync_status == SidecarSyncStatus::Failed {
        rows.iter()
            .find(|r| r.sync_status == SidecarSyncStatus::Failed)
            .and_then(|r| r.last_sync_error)
    } else {
        None
    };
    // A contract seen through two connections is one contract.
    let mut unsupported: Vec<UnsupportedContract> = Vec::new();
    for contract in rows.iter().flat_map(|r| r.unsupported.iter()) {
        if !unsupported.contains(contract) {
            unsupported.push(contract.clone());
        }
    }
    StatusResponse {
        id: None,
        is_active: rows.iter().any(|r| r.is_active),
        sync_status,
        last_sync_started_at: rows.iter().filter_map(|r| r.last_sync_started_at).max(),
        last_sync_completed_at: rows.iter().filter_map(|r| r.last_sync_completed_at).max(),
        last_successful_sync_at: rows.iter().filter_map(|r| r.last_successful_sync_at).max(),
        last_sync_error,
        unsupported_count: unsupported.len(),
        unsupported,
        remembered: false,
        identifier_hint: None,
        scheduled_count: None,
        refused_count: None,
    }
}

/// Identifiers shorter than this get no hint: three characters would give most of them away.
const HINT_MIN_LENGTH: usize = 6;

/// The last three characters of an identifier: enough to tell connections apart.
fn hint(customer_id: &str) -> Option<String> {
    let chars: Vec<char> = customer_id.chars().collect();
    (chars.len() >= HINT_MIN_LENGTH).then(|| chars[chars.len() - 3..].iter().collect())
}

fn status_of(state: &AppState, bank: &Bank, session: &SidecarSession) -> StatusResponse {
    let unsupported = parse_unsupported(bank, session.unsupported_contracts.as_deref());
    let customer_id = session
        .encrypted_credentials
        .as_deref()
        .and_then(|c| read_customer_id(state, bank, c));
    StatusResponse {
        id: Some(session.id),
        is_active: session.active,
        sync_status: session.sync_status,
        last_sync_started_at: session.last_sync_started_at,
        last_sync_completed_at: session.last_sync_completed_at,
        last_successful_sync_at: session.last_successful_sync_at,
        last_sync_error: session.last_sync_error,
        unsupported_count: unsupported.len(),
        unsupported,
        remembered: customer_id.is_some(),
        identifier_hint: customer_id.as_deref().and_then(hint),
        scheduled_count: None,
        refused_count: None,
    }
}

/// The identifier of the last successful login, the region it was used at, the connection that
/// holds them and the ciphertext it was read from.
pub struct StoredLogin {
    pub customer_id: String,
    pub region: Option<String>,
    pub session_id: i64,
    pub ciphertext: String,
}

impl fmt::Debug for StoredLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StoredLogin[redacted]")
    }
}

/// The login remembered by the member's only connection, or INVALID_CREDENTIALS when there is
/// none, it cannot be read (an unreadable one is forgotten), or there are several connections.
pub async fn stored_login(state: &AppState, bank: &Bank, member_id: i64) -> AppResult<StoredLogin> {
    let mut rows = session::find_all(&state.db, bank.codes, member_id).await?;
    if rows.len() == 1
        && let Some(session) = rows.pop()
        && let Some(encrypted) = session.encrypted_credentials
    {
        if let Some(customer_id) = read_customer_id(state, bank, &encrypted) {
            return Ok(StoredLogin {
                customer_id,
                region: session.region,
                session_id: session.id,
                ciphertext: encrypted,
            });
        }
        forget_customer_id(state, bank, member_id, session.id, &encrypted).await?;
    }
    Err(error(
        SidecarErrorCode::InvalidCredentials,
        format!(
            "No {} identifier is remembered. Please enter it.",
            bank.provider()
        ),
    )
    .into())
}

/// The identifier inside a stored ciphertext, or None when it is unreadable or blank.
fn read_customer_id(state: &AppState, bank: &Bank, encrypted: &str) -> Option<String> {
    let parsed = state
        .crypto
        .decrypt(encrypted)
        .map_err(|_| "CryptoError")
        .and_then(|plain| {
            serde_json::from_str::<serde_json::Value>(&plain).map_err(|_| "JsonProcessingException")
        });
    match parsed {
        Ok(value) => {
            let customer_id = match value.get("customerId") {
                Some(serde_json::Value::String(s)) => s.clone(),
                Some(v @ (serde_json::Value::Number(_) | serde_json::Value::Bool(_))) => {
                    v.to_string()
                }
                _ => String::new(),
            };
            sync_values::clean(Some(&customer_id)).map(|_| customer_id)
        }
        Err(kind) => {
            tracing::warn!(
                "Stored {} identifier is unreadable (type={kind})",
                bank.provider()
            );
            None
        }
    }
}

/// Forgets the identifier remembered by connection `session_id`, but only if it is still the one
/// that was read: a login that succeeded meanwhile stored a new ciphertext, which must survive.
pub async fn forget_customer_id(
    state: &AppState,
    bank: &Bank,
    member_id: i64,
    session_id: i64,
    read_ciphertext: &str,
) -> AppResult<()> {
    let mut tx = state.db.begin().await?;
    if let Some(mut current) = locked_row(&mut tx.as_handle(), bank, member_id, session_id).await?
        && current.encrypted_credentials.as_deref() == Some(read_ciphertext)
    {
        // The identifier goes, its fingerprint stays: signing in again with it replaces this row.
        current.identifier_fingerprint = row_fingerprint(state, bank, &current);
        current.encrypted_credentials = None;
        session::save(&mut tx, &current, state.clock.now()).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The identifier that logs in, encrypted as the session row stores it.
pub fn encrypt_customer_id(state: &AppState, customer_id: &str) -> AppResult<String> {
    let json = serde_json::json!({ "customerId": customer_id }).to_string();
    Ok(state.crypto.encrypt(&json)?)
}

/// Whether a failed /initiate means the bank rejected the identifier it was given.
pub fn rejects_identifier(bank: &Bank, error: &SyncError) -> bool {
    sync_values::error_code(
        error.code(),
        bank.codes,
        SidecarErrorCode::UpstreamUnavailable,
    ) == SidecarErrorCode::InvalidCredentials
}

pub struct Strategy {
    bank: &'static Bank,
}

/// A validated snapshot, the label its accounts get and the logo looked up for them.
pub struct Fetched {
    snapshot: prepare::PreparedSnapshot,
    provider: &'static str,
    logo_url: Option<String>,
}

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Fetched;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Fetched> {
        let fetched = adapter::fetch_accounts(state, self.bank, job).await?;
        let snapshot = prepare::snapshot(state, self.bank, fetched).await?;
        // Read once per sync, after the snapshot was accepted: a refused snapshot costs no lookup.
        let region =
            session::region_of(&state.db, self.bank.codes, job.member_id, job.session_id).await?;
        let branding = (self.bank.branding)(region.as_deref());
        let logo_url = match branding.logo {
            Some((country, name)) => {
                state
                    .connectors
                    .seams
                    .bank_logos
                    .logo_url(country, name)
                    .await
            }
            None => None,
        };
        Ok(Fetched {
            snapshot,
            provider: branding.provider,
            logo_url,
        })
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        session: &mut SidecarSession,
        job: &SyncJob,
        fetched: &Fetched,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        commit::write(
            state,
            conn,
            self.bank,
            job.member_id,
            &fetched.snapshot,
            fetched.provider,
            fetched.logo_url.as_deref(),
            synced_at,
        )
        .await?;
        session.unsupported_contracts = Some(serialize_unsupported(&fetched.snapshot.unsupported));
        Ok(())
    }

    async fn after_commit(&self, state: &AppState, _job: &SyncJob, fetched: &Fetched) {
        for account in &fetched.snapshot.accounts {
            if let Some(per) = &account.per {
                per::backfill(state, per).await;
            }
        }
    }

    fn describe(&self, fetched: &Fetched) -> String {
        format!("accounts={}", fetched.snapshot.accounts.len())
    }

    fn redacts_unexpected_failures(&self) -> bool {
        true
    }
}
