//! AmexSyncService and AmexAdapter: the sidecar calls, the strict validation of a card snapshot
//! (all or nothing), and its write over the member's credit-card account.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use crate::db::AsDbHandle;
use crate::db::DbHandle;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use regex::Regex;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use zeroize::Zeroizing;

use super::history::{self, PreparedTransaction};
use crate::AppState;
use crate::connectors::sidecar::cookie_renewal::account_renewal;
use crate::connectors::sidecar::session;
use crate::connectors::sidecar::template::error;
use crate::connectors::sidecar::{
    CallError, JobError, JobResult, SessionStatusResponse, SidecarClient, SidecarHttp,
    SidecarSession, SyncError, SyncJob, SyncStrategy, SyncTemplate,
};
use crate::error::{AppError, AppResult};
use crate::http::rate_limit::policies;
use crate::ledger::accounts::{self, NewAccount};
use crate::ledger::members;
use crate::ledger::model::AccountType;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::sync_values::{clean, limit};
use crate::ledger::valuation::{self, SnapshotContext};
use crate::native_sidecars::is_native_url;

const BANK: SidecarBank = SidecarBank::Amex;
const PROVIDER: &str = "American Express";
const EXTERNAL_ID_PREFIX: &str = "amex_";
const ACCOUNTS_TIMEOUT: Duration = Duration::from_secs(90);
const HISTORY_TIMEOUT: Duration = Duration::from_secs(4 * 90);
const WEBVIEW_TIMEOUT: Duration = Duration::from_secs(30);
/// The Desktop WebView closes after 5 minutes.
const WEBVIEW_ATTEMPT_SECONDS: i64 = 360;
/// The sidecar keeps a remote-browser attempt 10 minutes (the member may leave to read a code).
const REMOTE_ATTEMPT_SECONDS: i64 = 660;
/// How often the sync reads a relogin attempt's status, and how long it waits for its outcome.
const RELOGIN_POLL: Duration = Duration::from_secs(2);
const RELOGIN_TIMEOUT: Duration = Duration::from_secs(3 * 60);

/// Picsou Desktop: the interactive login runs in the app's own WebView, through the Tauri bridge.
fn is_desktop(state: &AppState) -> bool {
    state.config.desktop.eq_ignore_ascii_case("true")
}

/// Server and Docker installs: the sidecar runs a real Firefox on a VNC display the browser views.
fn remote_browser_available(state: &AppState) -> bool {
    let base = state.connectors.base_url(BANK.service_name());
    !base.is_empty() && !is_native_url(base)
}

pub fn webview_supported(state: &AppState) -> bool {
    is_desktop(state) || remote_browser_available(state)
}

/// The automatic reconnection types the member's login into the sidecar's Firefox, so it exists
/// only where that browser does; the Desktop WebView is incognito.
fn auto_reconnect_available(state: &AppState) -> bool {
    !is_desktop(state) && remote_browser_available(state)
}

/// The status a session row shows: the feature flag is on only where the feature exists.
fn status_of(state: &AppState, session: &SidecarSession) -> SessionStatusResponse {
    SessionStatusResponse::of(session)
        .with_webview_supported(webview_supported(state))
        .with_auto_reconnect(
            auto_reconnect_available(state).then_some(session.encrypted_credentials.is_some()),
        )
}

/// The sidecar path prefix of the interactive login: the Tauri bridge or the remote browser.
fn webview_prefix(state: &AppState) -> &'static str {
    if is_desktop(state) {
        "/webview"
    } else {
        "/remote"
    }
}

/// The sidecar keeps one Firefox profile per member, so the trusted-device cookie survives logins.
fn profile_key(member_id: i64) -> String {
    format!("member-{member_id}")
}

#[derive(Debug, Clone)]
struct PendingWebview {
    member_id: i64,
    deadline: DateTime<Utc>,
    generation: u64,
}

#[derive(Default)]
struct WebviewMaps {
    pending: HashMap<String, PendingWebview>,
    generations: HashMap<i64, u64>,
}

#[derive(Default)]
struct WebviewLogins {
    maps: Mutex<WebviewMaps>,
    write: tokio::sync::Mutex<()>,
    /// Held while an automatic relogin is started on the sidecar, and by a disconnect around its
    /// profile deletion: the deletion cannot slip between the relogin's last look at the session
    /// and the sidecar receiving the start, which would recreate the profile it just removed.
    relogin_start: tokio::sync::Mutex<()>,
}

impl WebviewLogins {
    fn maps(&self) -> MutexGuard<'_, WebviewMaps> {
        self.maps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn generation(&self, member_id: i64) -> u64 {
        self.maps()
            .generations
            .get(&member_id)
            .copied()
            .unwrap_or(0)
    }

    fn evict_expired(&self, now: DateTime<Utc>) -> usize {
        let mut maps = self.maps();
        let before = maps.pending.len();
        maps.pending.retain(|_, p| p.deadline > now);
        before - maps.pending.len()
    }

    fn remove(&self, process_id: &str) {
        self.maps().pending.remove(process_id);
    }

    fn owned_attempt(
        &self,
        process_id: &str,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<PendingWebview, SyncError> {
        self.maps()
            .pending
            .get(process_id)
            .filter(|p| p.member_id == member_id && p.deadline > now)
            .cloned()
            .ok_or_else(|| {
                error(
                    SidecarErrorCode::AuthAttemptExpired,
                    "American Express sign-in attempt expired",
                )
            })
    }

    fn require_generation(&self, member_id: i64, generation: u64) -> Result<(), SyncError> {
        if self.generation(member_id) != generation {
            return Err(error(
                SidecarErrorCode::AuthAttemptExpired,
                "The American Express connection was removed during the login",
            ));
        }
        Ok(())
    }

    fn forget_member(&self, member_id: i64) -> Vec<String> {
        let mut maps = self.maps();
        *maps.generations.entry(member_id).or_insert(0) += 1;
        let webviews: Vec<String> = maps
            .pending
            .iter()
            .filter(|(_, p)| p.member_id == member_id)
            .map(|(id, _)| id.clone())
            .collect();
        maps.pending.retain(|_, p| p.member_id != member_id);
        webviews
    }
}

fn webview_logins(state: &AppState) -> Arc<WebviewLogins> {
    state.connectors.jobs.local::<WebviewLogins>("amex-webview")
}

/// The scheduled sweep of abandoned American Express logins.
pub fn evict_expired_pending_logins(state: &AppState) -> usize {
    webview_logins(state).evict_expired(state.clock.now())
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebviewStartResponse {
    pub process_id: String,
    pub status: String,
    /// True when the login runs in the sidecar's browser, which the client views over the
    /// WebSocket; absent on Desktop.
    pub remote_view: Option<bool>,
}

/// The size of the client's screen, for the sidecar's virtual display (the sidecar clamps it).
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}

/// The optional body of the start request.
#[derive(Debug, Default, Deserialize)]
pub struct WebviewStartRequest {
    pub viewport: Option<Viewport>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebviewStatusResponse {
    pub status: String,
    pub error_code: Option<SidecarErrorCode>,
    pub session: Option<SessionStatusResponse>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebviewCancelResponse {
    pub cancelled: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct BridgeWebviewStart {
    process_id: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct BridgeWebviewStatus {
    status: Option<String>,
    session_state: Option<String>,
    error_code: Option<String>,
}

fn require_webview(state: &AppState) -> AppResult<()> {
    if webview_supported(state) {
        Ok(())
    } else {
        Err(AppError::NotFound(
            "American Express interactive login is not available: no sidecar is configured"
                .to_owned(),
        ))
    }
}

static ISO_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").expect("regex"));

/// The sidecar's TransactionPayload spells the label and amount `description` and `amount`;
/// `status` is the feed the row came from, "posted" or "pending".
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawTransaction {
    external_id: Option<String>,
    date: Option<String>,
    #[serde(alias = "description")]
    label: Option<String>,
    #[serde(alias = "amount")]
    amount_eur: Option<Decimal>,
    status: Option<String>,
}

impl RawTransaction {
    fn pending(&self) -> bool {
        self.status
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("pending"))
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountData {
    external_id: Option<String>,
    name: Option<String>,
    balance_eur: Option<Decimal>,
    #[serde(alias = "amountDue")]
    payment_due_amount: Option<Decimal>,
    due_date: Option<String>,
    reward_points: Option<i64>,
    transactions: Option<Vec<Option<RawTransaction>>>,
    /// False when the sidecar's pending feed failed: the pending rows are then unknown.
    pending_complete: Option<bool>,
    snapshot_complete: Option<bool>,
}

pub struct PreparedAccount {
    external_id: String,
    name: String,
    balance_eur: Decimal,
    payment_due_amount: Option<Decimal>,
    payment_due_date: Option<NaiveDate>,
    reward_points: Option<i64>,
    transactions: Vec<PreparedTransaction>,
    pending_complete: bool,
}

fn client(state: &AppState) -> SidecarClient {
    SidecarClient::new(state, BANK, SidecarErrorCode::AuthAttemptExpired)
}

/// Locks the member before the session on every commit, like the credential and manual-login
/// paths: a commit that inserts a new account takes a key lock on the member, which would
/// otherwise wait in a cycle with a credential change holding the member and waiting on the session.
fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, true)
}

pub struct Strategy;

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Vec<PreparedAccount>;

    /// Reads the accounts; a session the sidecar reports expired is logged in again once, with the
    /// member's stored login, when they opted in.
    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Vec<PreparedAccount>> {
        match fetch_accounts(state, job, &job.plain_state).await {
            Err(JobError::Sync(e))
                if template().code_of(&e) == SidecarErrorCode::SessionExpired =>
            {
                // One relogin per run, never a loop: the second read's failure ends the run.
                relogin_and_fetch(state, job, e).await
            }
            other => other,
        }
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Vec<PreparedAccount>,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        if members::find_by_id(&mut *conn, job.member_id)
            .await?
            .is_none()
        {
            return Err(AppError::NotFound("Family member not found".to_owned()).into());
        }
        for data in prepared {
            upsert_account(state, conn, data, job.member_id, synced_at, job.history()).await?;
        }
        Ok(())
    }

    fn describe(&self, prepared: &Vec<PreparedAccount>) -> String {
        format!("accounts={}", prepared.len())
    }
}

/// One read of the accounts with `plain_state` (the job's session, or the one a relogin just
/// returned). A renewed session the sidecar hands back is stored on the running row.
async fn fetch_accounts(
    state: &AppState,
    job: &SyncJob,
    plain_state: &str,
) -> JobResult<Vec<PreparedAccount>> {
    let mut body = Map::new();
    body.insert("sessionState".into(), Value::String(plain_state.to_owned()));
    if job.history() {
        body.insert("history".into(), Value::Bool(true));
    }
    let (timeout, message) = if job.history() {
        (
            HISTORY_TIMEOUT,
            "Could not recover Amex transaction history",
        )
    } else {
        (ACCOUNTS_TIMEOUT, "Could not fetch Amex accounts")
    };
    let body = Value::Object(body);
    let mut payload: Value = job
        .read_snapshot(state, || async {
            client(state)
                .post("/accounts", &body, timeout, message, None)
                .await
        })
        .await?;
    // The original list contract is still used when no cookies changed.
    // Never repeat a read with the old session once a renewal arrived.
    let malformed = || error(SidecarErrorCode::UpstreamUnavailable, message);
    if payload.is_object() {
        let (plain, failure) = account_renewal(BANK, plain_state, &payload)
            .filter(|_| payload.as_object().is_some_and(|object| object.len() == 2))
            .ok_or_else(malformed)?;
        template().save_renewal(state, job, plain).await?;
        if let Some(code) = failure {
            return Err(error(code, message).into());
        }
        payload = payload["accounts"].take();
    }
    let fetched = serde_json::from_value(payload).map_err(|_| malformed())?;
    Ok(prepare_accounts(fetched)?)
}

/// What the sidecar said about a relogin attempt.
enum Relogin {
    Pending,
    Done(String),
    /// AMEX refused the stored login, with the code the sidecar gave.
    Failed(Option<SidecarErrorCode>),
    /// The attempt vanished or answered something unusable.
    Lost,
}

/// A damaged value (malformed, blank login or password) is refused, never replayed as empty.
fn parse_credentials(plain: &str) -> Option<(Zeroizing<String>, Zeroizing<String>)> {
    #[derive(Deserialize)]
    struct Stored {
        login: String,
        password: String,
    }
    let Stored { login, password } = serde_json::from_str(plain).ok()?;
    let (login, password) = (Zeroizing::new(login), Zeroizing::new(password));
    (!login.trim().is_empty() && !password.trim().is_empty()).then_some((login, password))
}

/// The body of `POST /remote/relogin`. It borrows the zeroized credentials rather than copying
/// them into a JSON value; the bytes the HTTP client serializes are the one copy left unzeroized.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReloginRequest<'a> {
    profile_key: String,
    login: &'a str,
    password: &'a str,
}

/// A relogin that could not finish for a reason that may pass (budget spent, sidecar busy or
/// down, slow page): the session stays active and the next run tries the stored login again.
fn relogin_unavailable() -> SyncError {
    error(
        SidecarErrorCode::UpstreamUnavailable,
        "American Express could not be reconnected automatically. Please try again later.",
    )
}

/// The session expired mid-sync: with a stored login the sidecar types it into the member's
/// Firefox profile (a trusted device, so no code), then the accounts are read once more with the
/// session it returns. Without a usable stored login, or when AMEX asks for a code or refuses the
/// login, the run ends as `expired` (SESSION_EXPIRED); a refused login, or one that no longer
/// decrypts, is wiped. A relogin that cannot finish for a reason that may pass (budget spent,
/// sidecar busy or down, no outcome in time) ends UPSTREAM_UNAVAILABLE and keeps the session
/// active, so the next run retries it.
async fn relogin_and_fetch(
    state: &AppState,
    job: &SyncJob,
    expired: SyncError,
) -> JobResult<Vec<PreparedAccount>> {
    if !auto_reconnect_available(state) {
        return Err(expired.into());
    }
    // A disconnect deletes the session row, then forgets the member's profile under this lock. The
    // login is read, and the start sent, only under it and only while the row exists: a disconnect
    // that lands during the request deletes the profile the start created instead of leaving it,
    // with the login typed, and a login saved meanwhile is the one sent, never an older copy.
    let logins = webview_logins(state);
    let start_guard = logins.relogin_start.lock().await;
    let Some(encrypted) = running_credentials(state, job).await? else {
        return Err(expired.into());
    };
    // Only the type is kept: neither the stored value nor what it decrypted to belongs in a log.
    let (credentials, unreadable) = match state.crypto.decrypt(&encrypted).map(Zeroizing::new) {
        Ok(plain) => (parse_credentials(&plain), "IllegalArgumentException"),
        Err(_) => (None, "CryptoException"),
    };
    let Some((login, password)) = credentials else {
        drop(start_guard);
        tracing::warn!(
            "Amex stored credentials are unreadable and were cleared (member={}; type={unreadable})",
            job.member_id
        );
        clear_stored_credentials(state, job.session_id, job.member_id, &encrypted).await?;
        return Err(expired.into());
    };
    if !state
        .limits
        .try_consume(&policies::AMEX_RELOGIN, &job.member_id.to_string())
    {
        tracing::warn!("Amex relogin throttled (member={})", job.member_id);
        return Err(relogin_unavailable().into());
    }
    let started: Result<BridgeWebviewStart, SyncError> = client(state)
        .post(
            "/remote/relogin",
            &ReloginRequest {
                profile_key: profile_key(job.member_id),
                login: &login,
                password: &password,
            },
            WEBVIEW_TIMEOUT,
            "Could not start the American Express automatic reconnection",
            None,
        )
        .await;
    drop((login, password));
    drop(start_guard);
    let process_id = match started {
        Ok(started) => started.process_id.filter(|id| clean(Some(id)).is_some()),
        Err(e) => {
            tracing::warn!(
                "Amex relogin could not start (member={}; code={})",
                job.member_id,
                e.code().unwrap_or("none")
            );
            None
        }
    };
    let Some(process_id) = process_id else {
        return Err(relogin_unavailable().into());
    };
    match await_relogin(state, &process_id).await {
        Relogin::Done(new_state) => {
            replace_session_state(state, job, &new_state).await?;
            tracing::info!(
                "Amex re-logged in with stored credentials (member={})",
                job.member_id
            );
            fetch_accounts(state, job, &new_state).await
        }
        Relogin::Failed(Some(SidecarErrorCode::InvalidCredentials)) => {
            tracing::warn!(
                "Amex refused the stored credentials, which were cleared (member={})",
                job.member_id
            );
            clear_stored_credentials(state, job.session_id, job.member_id, &encrypted).await?;
            Err(expired.into())
        }
        Relogin::Failed(Some(SidecarErrorCode::SessionExpired)) => {
            tracing::warn!(
                "Amex asked for a code on the automatic relogin (member={})",
                job.member_id
            );
            Err(expired.into())
        }
        Relogin::Failed(code) => {
            tracing::warn!(
                "Amex relogin did not finish (member={}; code={})",
                job.member_id,
                code.map_or("none", SidecarErrorCode::as_str)
            );
            Err(relogin_unavailable().into())
        }
        Relogin::Pending | Relogin::Lost => {
            tracing::warn!("Amex relogin did not finish (member={})", job.member_id);
            Err(relogin_unavailable().into())
        }
    }
}

/// Polls the relogin attempt every few seconds until it ends or the wait is spent. Each status
/// read gets only the time left on the injected clock, so the sync never stays RUNNING past
/// RELOGIN_TIMEOUT. An attempt the run gives up on (wait spent, status unusable) is cancelled in
/// the background, so its browser does not linger and the cancel does not extend the wait either.
async fn await_relogin(state: &AppState, process_id: &str) -> Relogin {
    let deadline = state.clock.now() + RELOGIN_TIMEOUT;
    let left = || {
        (deadline - state.clock.now())
            .to_std()
            .unwrap_or(Duration::ZERO)
    };
    let ended = loop {
        match relogin_status(state, process_id, left().min(WEBVIEW_TIMEOUT)).await {
            Relogin::Pending => {}
            ended => break ended,
        }
        if left() <= RELOGIN_POLL {
            break Relogin::Pending;
        }
        tokio::time::sleep(RELOGIN_POLL).await;
    };
    if matches!(ended, Relogin::Pending | Relogin::Lost) {
        let (state, process_id) = (state.clone(), process_id.to_owned());
        tokio::spawn(async move { cancel_bridge_webview(&state, &process_id).await });
    }
    ended
}

/// A status read that timed out or found the sidecar unreachable is retried. Any other answer
/// that is not a status (refused key, 404, 5xx, unreadable body) ends the wait: retrying it would
/// only hold the single AMEX worker for the whole relogin timeout.
async fn relogin_status(state: &AppState, process_id: &str, timeout: Duration) -> Relogin {
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let path = format!("/remote/status/{process_id}");
    let raw = match http
        .send::<()>(http::Method::GET, &path, None, timeout)
        .await
    {
        Ok(raw) => raw,
        Err(CallError::Timeout | CallError::Unreachable) => return Relogin::Pending,
        Err(_) => return Relogin::Lost,
    };
    if !raw.is_success() {
        return Relogin::Lost;
    }
    let Ok(bridge) = raw.json::<BridgeWebviewStatus>() else {
        return Relogin::Lost;
    };
    match bridge.status.as_deref() {
        Some("WAITING_LOGIN" | "FETCHING") => Relogin::Pending,
        Some("DONE") => bridge
            .session_state
            .filter(|s| clean(Some(s)).is_some())
            .map_or(Relogin::Lost, Relogin::Done),
        Some("FAILED") => Relogin::Failed(BANK.parse(bridge.error_code.as_deref())),
        _ => Relogin::Lost,
    }
}

/// The encrypted credentials of the job's session, if it is still the active running one.
async fn running_credentials(state: &AppState, job: &SyncJob) -> JobResult<Option<String>> {
    let mut tx = state.db.begin().await?;
    let found = session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await?;
    tx.commit().await?;
    Ok(found
        .filter(|s| s.active && s.is_running())
        .and_then(|s| s.encrypted_credentials))
}

/// Stores the session the relogin returned on the running row, under the member lock, keeping the
/// credentials; the row replaced or finished meanwhile ends the run as SESSION_EXPIRED.
async fn replace_session_state(state: &AppState, job: &SyncJob, new_state: &str) -> JobResult<()> {
    let encrypted_state = state.crypto.encrypt(new_state)?;
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, job.member_id).await?;
    let updated =
        match session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await? {
            Some(mut current) if current.active && current.is_running() => {
                let now = state.clock.now();
                current.update_session_state(encrypted_state, now);
                session::save(&mut tx, &current, now).await?;
                true
            }
            _ => false,
        };
    tx.commit().await?;
    if updated {
        Ok(())
    } else {
        Err(error(
            SidecarErrorCode::SessionExpired,
            "The American Express session changed",
        )
        .into())
    }
}

/// Clears a session's stored credentials, under the member lock, if it is still in flight and
/// still holds the ciphertext the run attempted: credentials a member stored while the relogin
/// was pending are a newer opt-in and stay.
async fn clear_stored_credentials(
    state: &AppState,
    session_id: i64,
    member_id: i64,
    attempted: &str,
) -> JobResult<()> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member_id).await?;
    if let Some(mut current) =
        session::find_by_id_for_update(&mut tx, session_id, member_id).await?
        && current.is_sync_in_flight()
        && current.encrypted_credentials.as_deref() == Some(attempted)
    {
        current.encrypted_credentials = None;
        session::save(&mut tx, &current, state.clock.now()).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Opts in: stores the login and password, encrypted, on the member's AMEX session row.
pub async fn enable_auto_reconnect(
    state: &AppState,
    member_id: i64,
    login: &str,
    password: &str,
) -> AppResult<SessionStatusResponse> {
    require_auto_reconnect(state)?;
    #[derive(Serialize)]
    struct Stored<'a> {
        login: &'a str,
        password: &'a str,
    }
    let plain = Zeroizing::new(
        serde_json::to_string(&Stored { login, password })
            .map_err(|e| AppError::Internal(e.to_string()))?,
    );
    let encrypted = state.crypto.encrypt(&plain)?;
    set_stored_credentials(state, member_id, Some(encrypted), true).await
}

/// Opts out: wipes the stored login and password.
pub async fn disable_auto_reconnect(
    state: &AppState,
    member_id: i64,
) -> AppResult<SessionStatusResponse> {
    require_auto_reconnect(state)?;
    set_stored_credentials(state, member_id, None, false).await
}

fn require_auto_reconnect(state: &AppState) -> AppResult<()> {
    if auto_reconnect_available(state) {
        Ok(())
    } else {
        Err(AppError::NotFound(
            "American Express automatic reconnection is not available".to_owned(),
        ))
    }
}

async fn set_stored_credentials(
    state: &AppState,
    member_id: i64,
    encrypted: Option<String>,
    needs_session: bool,
) -> AppResult<SessionStatusResponse> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member_id).await?;
    let Some(mut current) = session::find_for_update(&mut tx, BANK, member_id).await? else {
        if needs_session {
            return Err(AppError::Status {
                status: http::StatusCode::CONFLICT,
                detail: "Connect American Express before enabling automatic reconnection"
                    .to_owned(),
            });
        }
        tx.commit().await?;
        return get_status(state, member_id).await;
    };
    if current.encrypted_credentials != encrypted {
        current.encrypted_credentials = encrypted;
        session::save(&mut tx, &current, state.clock.now()).await?;
    }
    tx.commit().await?;
    Ok(status_of(state, &current))
}

/// Inserts the queued session and keeps the credentials of the row it replaces: the template
/// deletes and reinserts the row, and a new login must not drop the member's opt-in.
async fn insert_queued_keeping_credentials(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
    plain_state: String,
    history: bool,
) -> AppResult<SyncJob> {
    // Member first, then the session, as the PUT and DELETE handlers do: the session read below
    // and the reinsert's foreign-key check on the member would otherwise cross their locks.
    members::lock_or_throw(&mut *conn, member_id).await?;
    let kept = session::find_for_update(&mut *conn, BANK, member_id)
        .await?
        .and_then(|s| s.encrypted_credentials);
    template()
        .insert_queued(state, conn, member_id, plain_state, history, |draft| {
            draft.encrypted_credentials = kept;
            Ok(())
        })
        .await
}

pub async fn queue_sync(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(status_of(
        state,
        &template().queue(state, member_id, false).await?,
    ))
}

pub async fn queue_history_recovery(
    state: &AppState,
    member_id: i64,
) -> AppResult<SessionStatusResponse> {
    Ok(status_of(
        state,
        &template().queue(state, member_id, true).await?,
    ))
}

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(match template().find(state, member_id).await? {
        Some(found) => status_of(state, &found),
        None => SessionStatusResponse::inactive()
            .with_webview_supported(webview_supported(state))
            .with_auto_reconnect(auto_reconnect_available(state).then_some(false)),
    })
}

pub async fn clear_session(state: &AppState, member_id: i64) -> AppResult<bool> {
    let logins = webview_logins(state);
    let (removed, cancelled_webviews) = {
        let _write = logins.write.lock().await;
        let webviews = logins.forget_member(member_id);
        let removed = template().clear(state, member_id).await?;
        (removed, webviews)
    };
    for process_id in cancelled_webviews {
        cancel_bridge_webview(state, &process_id).await;
    }
    {
        let _no_start_in_flight = logins.relogin_start.lock().await;
        forget_remote_profile(state, member_id).await;
    }
    Ok(removed)
}

async fn cancel_bridge_webview(state: &AppState, process_id: &str) {
    if !webview_supported(state) || state.connectors.base_url(BANK.service_name()).is_empty() {
        return;
    }
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let path = format!("{}/cancel/{process_id}", webview_prefix(state));
    let _ = http
        .send::<Value>(http::Method::POST, &path, Some(&json!({})), WEBVIEW_TIMEOUT)
        .await;
}

/// Best effort: asks the sidecar to remove the member's Firefox profile (and its trusted-device
/// cookie) once the connection is removed. The connection is removed whatever the sidecar
/// answers, so a failure is only logged; [`reconcile_remote_profiles`] retries it later.
async fn forget_remote_profile(state: &AppState, member_id: i64) {
    if is_desktop(state) || !remote_browser_available(state) {
        return;
    }
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let body = json!({ "profileKey": profile_key(member_id) });
    match http
        .send(
            http::Method::POST,
            "/remote/forget",
            Some(&body),
            WEBVIEW_TIMEOUT,
        )
        .await
    {
        Ok(response) if response.is_success() => {}
        Ok(response) => tracing::warn!(
            "American Express remote profile was not deleted (member={member_id}; status={})",
            response.status.as_u16()
        ),
        Err(error) => tracing::warn!(
            "American Express remote profile was not deleted (member={member_id}; sidecar unreachable: {})",
            call_error_kind(&error)
        ),
    }
}

/// Idempotent retry of every failed [`forget_remote_profile`]: tells the sidecar which profiles
/// to keep (one per member that still has an AMEX session) and it deletes the others, except the
/// ones a login is using or has just touched. Returns how many it deleted, or `None` when it did
/// not run (Desktop, no remote browser) or failed, which is logged without the sidecar's text.
///
/// The keep list comes from the database only: when that query fails nothing is sent, because an
/// empty list by mistake would delete every member's profile.
pub async fn reconcile_remote_profiles(state: &AppState) -> Option<u64> {
    if is_desktop(state) || !remote_browser_available(state) {
        return None;
    }
    let members: Vec<i64> = match crate::db::query_scalar(
        "SELECT member_id FROM sidecar_session WHERE bank = $1",
    )
    .bind(BANK.as_str())
    .fetch_all(&state.db)
    .await
    {
        Ok(members) => members,
        Err(error) => {
            tracing::warn!(
                "American Express remote profile reconcile skipped, sessions not listed: {error}"
            );
            return None;
        }
    };
    let keep: Vec<String> = members.into_iter().map(profile_key).collect();
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let body = json!({ "keep": keep });
    match http
        .send(
            http::Method::POST,
            "/remote/reconcile",
            Some(&body),
            WEBVIEW_TIMEOUT,
        )
        .await
    {
        Ok(response) if response.is_success() => {
            let deleted = response
                .json::<Value>()
                .ok()
                .and_then(|body| body.get("deleted").and_then(Value::as_u64))
                .unwrap_or(0);
            if deleted > 0 {
                tracing::info!("American Express remote profile reconcile deleted {deleted}");
            }
            Some(deleted)
        }
        Ok(response) => {
            tracing::warn!(
                "American Express remote profile reconcile failed (status={})",
                response.status.as_u16()
            );
            None
        }
        Err(error) => {
            tracing::warn!(
                "American Express remote profile reconcile failed (sidecar unreachable: {})",
                call_error_kind(&error)
            );
            None
        }
    }
}

/// The kind of a failed sidecar call, never its text (it may carry URLs).
fn call_error_kind(error: &CallError) -> &'static str {
    match error {
        CallError::Unauthorized(_) => "key refused",
        CallError::Timeout => "timeout",
        CallError::Unreachable => "unreachable",
        CallError::Transport(_) => "transport",
    }
}

/// The checks before the browser is wired to the sidecar's display: the remote browser exists
/// (not Desktop) and the attempt is the member's own and still open. Every refusal is a 404, so
/// another member's id is indistinguishable from an unknown one.
pub fn authorize_remote_view(state: &AppState, process_id: &str, member_id: i64) -> AppResult<()> {
    if is_desktop(state) || !remote_browser_available(state) {
        return Err(AppError::NotFound(
            "American Express remote browser is not available".to_owned(),
        ));
    }
    webview_logins(state)
        .owned_attempt(process_id, member_id, state.clock.now())
        .map(|_| ())
        .map_err(|_| AppError::NotFound("American Express sign-in attempt not found".to_owned()))
}

/// The sidecar's WebSocket endpoint of the attempt's display, and the key it expects.
pub fn remote_view_target(state: &AppState, process_id: &str) -> (String, Option<String>) {
    let base = state.connectors.base_url(BANK.service_name());
    let url = format!(
        "{}/remote/view/{process_id}",
        super::remote_view::websocket_url(base)
    );
    (url, state.connectors.api_key().map(str::to_owned))
}

pub async fn start_webview(
    state: &AppState,
    member_id: i64,
    viewport: Option<Viewport>,
) -> AppResult<WebviewStartResponse> {
    require_webview(state)?;
    let logins = webview_logins(state);
    let generation = logins.generation(member_id);
    let desktop = is_desktop(state);
    let body = if desktop {
        json!({})
    } else {
        let mut body = json!({ "profileKey": profile_key(member_id) });
        if let Some(viewport) = viewport {
            body["viewport"] = json!(viewport);
        }
        body
    };
    let path = format!("{}/start", webview_prefix(state));
    let started: BridgeWebviewStart = client(state)
        .post(
            &path,
            &body,
            WEBVIEW_TIMEOUT,
            "Could not start the American Express WebView login",
            None,
        )
        .await?;
    let Some(process_id) = started.process_id.filter(|s| clean(Some(s)).is_some()) else {
        return Err(error(
            SidecarErrorCode::UpstreamFormatChanged,
            "American Express WebView bridge did not return a process identifier",
        )
        .into());
    };
    let status = started.status.unwrap_or_else(|| "WAITING_LOGIN".to_owned());
    let now = state.clock.now();
    let registered = {
        let _write = logins.write.lock().await;
        match logins.require_generation(member_id, generation) {
            Ok(()) => {
                logins.evict_expired(now);
                logins.maps().pending.insert(
                    process_id.clone(),
                    PendingWebview {
                        member_id,
                        deadline: now
                            + chrono::Duration::seconds(if desktop {
                                WEBVIEW_ATTEMPT_SECONDS
                            } else {
                                REMOTE_ATTEMPT_SECONDS
                            }),
                        generation,
                    },
                );
                Ok(())
            }
            Err(err) => Err(err),
        }
    };
    if let Err(err) = registered {
        cancel_bridge_webview(state, &process_id).await;
        return Err(err.into());
    }
    Ok(WebviewStartResponse {
        process_id,
        status,
        remote_view: (!desktop).then_some(true),
    })
}

pub async fn poll_webview_status(
    state: &AppState,
    process_id: &str,
    member_id: i64,
) -> AppResult<WebviewStatusResponse> {
    require_webview(state)?;
    let logins = webview_logins(state);
    let current = logins.owned_attempt(process_id, member_id, state.clock.now())?;
    let c = client(state);
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let path = format!("{}/status/{process_id}", webview_prefix(state));
    let raw = http
        .send::<()>(http::Method::GET, &path, None, WEBVIEW_TIMEOUT)
        .await
        .map_err(|e| c.map_call_error("Could not read American Express WebView status", e))?;
    if !raw.is_success() {
        let mapped = c.map_status("Could not read American Express WebView status", &raw, None);
        if raw.status == http::StatusCode::GONE || raw.status == http::StatusCode::NOT_FOUND {
            logins.remove(process_id);
        }
        return Err(mapped.into());
    }
    let bridge: BridgeWebviewStatus = c
        .decode("Could not decode American Express WebView status", &raw)?
        .ok_or_else(|| {
            c.coded(
                SidecarErrorCode::UpstreamUnavailable,
                "Could not decode American Express WebView status",
            )
        })?;
    let status = bridge.status.unwrap_or_else(|| "FAILED".to_owned());
    match status.as_str() {
        "WAITING_LOGIN" | "FETCHING" => Ok(WebviewStatusResponse {
            status,
            error_code: None,
            session: None,
        }),
        "CANCELLED" => {
            logins.remove(process_id);
            Ok(WebviewStatusResponse {
                status,
                error_code: None,
                session: None,
            })
        }
        "FAILED" => {
            logins.remove(process_id);
            let error_code = Some(
                BANK.parse(bridge.error_code.as_deref())
                    .unwrap_or(SidecarErrorCode::UpstreamUnavailable),
            );
            Ok(WebviewStatusResponse {
                status,
                error_code,
                session: None,
            })
        }
        "DONE" => {
            let Some(plain_state) = bridge.session_state.filter(|s| clean(Some(s)).is_some())
            else {
                logins.remove(process_id);
                return Err(error(
                    SidecarErrorCode::InvalidData,
                    "American Express WebView login did not return a session",
                )
                .into());
            };
            let tpl = template();
            let job = {
                let _write = logins.write.lock().await;
                logins.require_generation(member_id, current.generation)?;
                let still_pending = logins.maps().pending.remove(process_id);
                if still_pending.is_none() {
                    let session = get_status(state, member_id).await?;
                    return Ok(WebviewStatusResponse {
                        status: "SYNCING".to_owned(),
                        error_code: None,
                        session: Some(session),
                    });
                }
                let mut tx = state.db.begin().await?;
                let job = insert_queued_keeping_credentials(
                    state,
                    &mut tx.as_handle(),
                    member_id,
                    plain_state,
                    true,
                )
                .await?;
                tx.commit().await?;
                job
            };
            let session = get_status(state, member_id).await?;
            tpl.submit(state, job)?;
            Ok(WebviewStatusResponse {
                status: "SYNCING".to_owned(),
                error_code: None,
                session: Some(session),
            })
        }
        _ => {
            logins.remove(process_id);
            Err(error(
                SidecarErrorCode::UpstreamFormatChanged,
                "American Express WebView bridge returned an unexpected status",
            )
            .into())
        }
    }
}

pub async fn cancel_webview(
    state: &AppState,
    process_id: &str,
    member_id: i64,
) -> AppResult<WebviewCancelResponse> {
    require_webview(state)?;
    let logins = webview_logins(state);
    let removed = {
        let mut maps = logins.maps();
        if maps
            .pending
            .get(process_id)
            .is_some_and(|p| p.member_id == member_id)
        {
            maps.pending.remove(process_id);
            true
        } else {
            false
        }
    };
    if !removed {
        return Ok(WebviewCancelResponse { cancelled: false });
    }
    cancel_bridge_webview(state, process_id).await;
    Ok(WebviewCancelResponse { cancelled: true })
}

pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    template().recover_interrupted(state).await
}

pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template().resync_reporting(state, member_id).await
}

fn invalid(message: &str) -> SyncError {
    error(SidecarErrorCode::InvalidData, message)
}

fn prepare_accounts(fetched: Vec<Option<AccountData>>) -> Result<Vec<PreparedAccount>, SyncError> {
    if fetched.is_empty() {
        return Err(invalid("American Express returned no account"));
    }
    let mut external_ids = HashSet::new();
    let mut prepared = Vec::with_capacity(fetched.len());
    for account in fetched {
        let Some(account) = account.filter(|a| a.snapshot_complete == Some(true)) else {
            return Err(invalid("American Express returned an incomplete snapshot"));
        };
        let external_id = stable_external_id(account.external_id.as_deref())?;
        if !external_ids.insert(external_id.clone()) {
            return Err(invalid("American Express returned duplicate accounts"));
        }
        let Some(balance_eur) = account.balance_eur else {
            return Err(invalid(
                "American Express returned an incomplete account balance",
            ));
        };
        prepared.push(PreparedAccount {
            external_id,
            name: limit(account.name.as_deref(), 100, "American Express"),
            balance_eur,
            payment_due_amount: account.payment_due_amount,
            payment_due_date: parse_optional_date(account.due_date.as_deref()),
            reward_points: account.reward_points,
            transactions: prepare_transactions(account.transactions)?,
            pending_complete: account.pending_complete == Some(true),
        });
    }
    Ok(prepared)
}

/// LocalDate.parse: exactly yyyy-MM-dd.
fn parse_iso_date(value: &str) -> Option<NaiveDate> {
    if !ISO_DATE.is_match(value) {
        return None;
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

/// The first ten characters as a date; anything unreadable is dropped, not fatal.
fn parse_optional_date(value: Option<&str>) -> Option<NaiveDate> {
    let value = value?;
    if value.encode_utf16().count() < 10 {
        return None;
    }
    let head: String = value.chars().take(10).collect();
    parse_iso_date(&head)
}

/// Validates the raw transaction list and parses each date, rejecting the whole sync on a
/// malformed row rather than silently dropping money movements.
fn prepare_transactions(
    raw: Option<Vec<Option<RawTransaction>>>,
) -> Result<Vec<PreparedTransaction>, SyncError> {
    let raw = raw.unwrap_or_default();
    let mut prepared = Vec::with_capacity(raw.len());
    let mut occurrences = std::collections::HashMap::<String, usize>::new();
    for tx in raw {
        let Some((tx, date, amount)) = tx.and_then(|t| {
            let (date, amount) = (t.date.clone()?, t.amount_eur?);
            Some((t, date, amount))
        }) else {
            return Err(invalid(
                "American Express returned an incomplete transaction",
            ));
        };
        let date = parse_iso_date(&date)
            .ok_or_else(|| invalid("American Express returned an invalid transaction date"))?;
        let label = limit(tx.label.as_deref(), 255, "American Express transaction");
        // Two identical purchases on the same day are two rows: each repeat of a tuple is numbered
        // in response order, so a re-sync of the same data maps back onto the same ids.
        let external_id = match tx.external_id.clone() {
            Some(id) => id,
            None => {
                let pending = tx.pending();
                let base = history::identity(pending, date, &label, amount, 0);
                let seen = occurrences.entry(base).or_default();
                *seen += 1;
                history::identity(pending, date, &label, amount, *seen - 1)
            }
        };
        prepared.push(PreparedTransaction {
            external_id,
            date,
            label,
            amount_eur: amount,
        });
    }
    Ok(prepared)
}

async fn upsert_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    data: &PreparedAccount,
    member_id: i64,
    synced_at: DateTime<Utc>,
    history: bool,
) -> JobResult<()> {
    let existing =
        accounts::find_by_external_id_and_member(&mut *conn, &data.external_id, member_id).await?;
    let mut account = match existing {
        Some(account) if accounts::kept_by_hand(&account, PROVIDER) => return Ok(()),
        Some(account) => account,
        None => {
            if accounts::exists_soft_deleted_by_external_id(
                &mut *conn,
                &data.external_id,
                member_id,
            )
            .await?
            {
                tracing::info!(
                    "American Express skipped a soft-deleted account (member={member_id})"
                );
                return Ok(());
            }
            let mut draft = NewAccount::new(member_id, data.name.clone(), AccountType::CreditCard);
            draft.provider = Some(PROVIDER.to_owned());
            draft.external_account_id = Some(data.external_id.clone());
            draft.is_manual = false;
            draft.color = "#2563eb".to_owned();
            draft.current_balance = data.balance_eur;
            draft.last_synced_at = Some(synced_at);
            accounts::insert(&mut *conn, &draft, synced_at).await?
        }
    };
    account.name = data.name.clone();
    account.account_type = AccountType::CreditCard;
    account.provider = Some(PROVIDER.to_owned());
    account.currency = "EUR".to_owned();
    account.is_manual = false;
    account.current_balance = data.balance_eur;
    // AMEX enrichment is sparse: an absent value keeps the latest known one.
    if let Some(amount) = data.payment_due_amount {
        account.payment_due_amount = Some(amount);
    }
    if let Some(date) = data.payment_due_date {
        account.payment_due_date = Some(date);
    }
    if let Some(points) = data.reward_points {
        account.reward_points = Some(points);
    }
    account.last_synced_at = Some(synced_at);
    let account = accounts::update(&mut *conn, &account, synced_at).await?;

    let today = state.clock.today();
    let ctx = SnapshotContext {
        prices: &*state.ledger.prices,
        today,
        now: synced_at,
    };
    valuation::upsert_snapshot(&mut *conn, &ctx, &account, data.balance_eur, today).await?;
    history::sync_transactions(
        conn,
        account.id,
        &data.transactions,
        data.pending_complete,
        history,
        today,
        synced_at,
    )
    .await?;
    Ok(())
}

fn stable_external_id(raw: Option<&str>) -> Result<String, SyncError> {
    let cleaned = clean(raw)
        .ok_or_else(|| invalid("American Express returned an invalid account identifier"))?;
    let external_id = if cleaned.starts_with(EXTERNAL_ID_PREFIX) {
        cleaned
    } else {
        format!("{EXTERNAL_ID_PREFIX}{cleaned}")
    };
    if external_id.encode_utf16().count() > 100 {
        return Err(invalid(
            "American Express returned an invalid account identifier",
        ));
    }
    Ok(external_id)
}
