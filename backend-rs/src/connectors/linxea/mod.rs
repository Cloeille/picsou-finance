//! LinxeaController and LinxeaSyncService: a Linxea client space (assurance vie and PER), served
//! by the in-process `linxea-auth` sidecar. A device Linxea does not know gets an e-mail code; the
//! session state then remembers the device for 30 days. With `remember`, the credentials are
//! stored encrypted and a sync whose refresh token was refused logs in again with them, once,
//! with the remembered device, before reading. Each contract becomes one provider-valued account
//! with its supports as holdings, its past valuations as snapshots and its operations.

mod write;

use crate::db::AsDbHandle;
use crate::db::DbHandle;
use async_trait::async_trait;
use axum::Json as AxumJson;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use self::write::{Contract, Prepared};
use super::sidecar::flow::non_blank;
use super::sidecar::pending::{Pending, PendingLogins};
use super::sidecar::session;
use super::sidecar::template::{SessionView, error};
use super::sidecar::web::{SidecarInitiate, SidecarSessionState, consume};
use super::sidecar::{
    AuthInitResponse, JobResult, SidecarClient, SidecarHttp, SidecarSession, SidecarSyncStatus,
    SyncError, SyncJob, SyncStrategy, SyncTemplate,
};
use crate::AppState;
use crate::auth::Auth;
use crate::error::{AppError, AppResult};
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Validate, null_as_false};
use crate::http::rate_limit::policies;
use crate::ledger::members;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::routes::Routes;

const BANK: SidecarBank = SidecarBank::Linxea;
static CODE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"^\d{4,10}$").expect("regex"));
const SOURCE: &str = "linxea";
const PENDING_ATTEMPT_SECONDS: i64 = 600;
const AUTH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(45);
const PORTFOLIO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
const CANCEL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const AUTH_RATE_LIMITED: &str =
    "Too many Linxea authentication attempts. Please wait before retrying.";
const SYNC_RATE_LIMITED: &str =
    "Too many Linxea synchronization requests. Please wait before retrying.";

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/linxea/auth/initiate", initiate)
        .post("/api/linxea/auth/complete", complete)
        .post("/api/linxea/sync", sync_now)
        .get("/api/linxea/status", status)
        .delete("/api/linxea/session", clear);
}

/// `login` is the Linxea identifier (an e-mail address or a client number); `remember` (false
/// when absent) stores the credentials for the unattended re-login.
#[derive(Deserialize)]
struct InitiateRequest {
    login: Option<String>,
    password: Option<String>,
    #[serde(default, deserialize_with = "null_as_false")]
    remember: bool,
}

impl Validate for InitiateRequest {
    fn validate(&self, e: &mut Errors) {
        let (login, password) = (self.login.as_deref(), self.password.as_deref());
        e.not_blank("login", login).size("login", login, 0, 254);
        e.not_blank("password", password)
            .size("password", password, 0, 200);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompleteRequest {
    process_id: Option<String>,
    code: Option<String>,
}

impl Validate for CompleteRequest {
    fn validate(&self, e: &mut Errors) {
        let (process_id, code) = (self.process_id.as_deref(), self.code.as_deref());
        e.not_blank("processId", process_id)
            .size("processId", process_id, 0, 100);
        // As loose as the shared panel (4 to 10 digits): a wrong length then reaches the sidecar,
        // which answers INVALID_OTP and keeps the attempt, so a typo stays retryable.
        e.not_blank("code", code)
            .pattern_default("code", code, &CODE, r"\d{4,10}");
    }
}

/// The session status: never the credentials, only whether they are stored.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusResponse {
    pub is_active: bool,
    pub sync_status: SidecarSyncStatus,
    pub last_sync_started_at: Option<DateTime<Utc>>,
    pub last_sync_completed_at: Option<DateTime<Utc>>,
    pub last_sync_error: Option<SidecarErrorCode>,
    pub credentials_remembered: bool,
}

impl StatusResponse {
    fn inactive() -> Self {
        Self {
            is_active: false,
            sync_status: SidecarSyncStatus::Idle,
            last_sync_started_at: None,
            last_sync_completed_at: None,
            last_sync_error: None,
            credentials_remembered: false,
        }
    }

    fn of(session: &SidecarSession) -> Self {
        Self {
            is_active: session.active,
            sync_status: session.sync_status,
            last_sync_started_at: session.last_sync_started_at,
            last_sync_completed_at: session.last_sync_completed_at,
            last_sync_error: session.last_sync_error,
            credentials_remembered: session.encrypted_credentials.is_some(),
        }
    }
}

impl SessionView for StatusResponse {
    fn is_active(&self) -> bool {
        self.is_active
    }

    fn last_sync_error(&self) -> Option<SidecarErrorCode> {
        self.last_sync_error
    }
}

fn client(state: &AppState) -> SidecarClient {
    SidecarClient::new(state, BANK, SidecarErrorCode::AuthAttemptExpired)
}

fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, true).with_queue_label("Linxea")
}

fn logins(state: &AppState) -> &PendingLogins {
    &state.connectors.linxea_logins
}

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<InitiateRequest>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    consume(&state, &policies::LINXEA_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let member_id = auth.member_id;
    let (login, password) = (
        req.login.unwrap_or_default(),
        req.password.unwrap_or_default(),
    );
    let generation = logins(&state).generation(member_id);
    // The previous session carries the remembered device: with it, no code is asked.
    let previous = previous_state(&state, member_id).await?;
    let result = login_upstream(&state, &login, &password, previous.as_deref(), true).await?;
    if !result.mfa_required {
        let plain_state = non_blank(result.session_state, "Linxea did not return a session")?;
        let credentials = req.remember.then(|| credentials_json(&login, &password));
        store_and_queue(&state, member_id, generation, plain_state, credentials).await?;
        return Ok(AxumJson(AuthInitResponse {
            process_id: None,
            mfa_required: false,
            mfa_type: None,
        }));
    }
    let process_id = result
        .process_id
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| {
            error(
                SidecarErrorCode::InvalidData,
                "Linxea did not return a login attempt",
            )
        })?;
    let now = state.clock.now();
    logins(&state).evict_expired(now);
    let removed_meanwhile = {
        let _write = logins(&state).write_lock().await;
        let removed = logins(&state).generation(member_id) != generation;
        if !removed {
            // The credentials wait for the code only when the member asked to remember them.
            let (login, password) = if req.remember {
                (login, password)
            } else {
                (String::new(), String::new())
            };
            logins(&state).put(
                process_id.clone(),
                Pending {
                    login,
                    password,
                    site: None,
                    expires_at: now + chrono::Duration::seconds(PENDING_ATTEMPT_SECONDS),
                    member_id,
                    generation,
                },
            );
        }
        removed
    };
    if removed_meanwhile {
        cancel_auth(&state, &process_id).await;
        return Err(error(
            SidecarErrorCode::AuthAttemptExpired,
            "The Linxea connection was removed during the login",
        )
        .into());
    }
    Ok(AxumJson(AuthInitResponse {
        process_id: Some(process_id),
        mfa_required: true,
        mfa_type: result.mfa_type,
    }))
}

async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<CompleteRequest>,
) -> AppResult<AxumJson<StatusResponse>> {
    consume(&state, &policies::LINXEA_COMPLETE, &ip, AUTH_RATE_LIMITED)?;
    let member_id = auth.member_id;
    let process_id = req.process_id.unwrap_or_default();
    let attempt = logins(&state)
        .get(&process_id)
        .filter(|p| p.member_id == member_id && p.expires_at > state.clock.now())
        .ok_or_else(|| {
            error(
                SidecarErrorCode::AuthAttemptExpired,
                "Linxea authentication attempt expired",
            )
        })?;
    // A mistyped code keeps the attempt: the sidecar and this table both still hold it. Any other
    // failure ends it upstream, so the parked credentials go at once, not at the TTL.
    let response: SidecarSessionState = match client(&state)
        .post(
            "/complete",
            &json!({ "processId": process_id, "code": req.code }),
            AUTH_TIMEOUT,
            "Could not complete Linxea authentication",
            Some(SidecarErrorCode::InvalidOtp),
        )
        .await
    {
        Ok(response) => response,
        Err(e) => {
            if e.code() != Some(SidecarErrorCode::InvalidOtp.as_str()) {
                logins(&state).remove(&process_id);
            }
            return Err(e.into());
        }
    };
    logins(&state).remove(&process_id);
    let plain_state = non_blank(response.session_state, "Linxea did not return a session")?;
    let credentials = (!attempt.login.is_empty() && !attempt.password.is_empty())
        .then(|| credentials_json(&attempt.login, &attempt.password));
    let status = store_and_queue(
        &state,
        member_id,
        attempt.generation,
        plain_state,
        credentials,
    )
    .await?;
    Ok(AxumJson(status))
}

/// Stores the new session (and the credentials when asked) and queues the first import, unless
/// the connection was removed while the login ran. Answers with the QUEUED status, read before
/// the job can start.
async fn store_and_queue(
    state: &AppState,
    member_id: i64,
    generation: u64,
    plain_state: String,
    credentials: Option<String>,
) -> AppResult<StatusResponse> {
    let encrypted = credentials
        .map(|plain| state.crypto.encrypt(&plain))
        .transpose()?;
    let job = {
        let _write = logins(state).write_lock().await;
        if logins(state).generation(member_id) != generation {
            return Err(error(
                SidecarErrorCode::AuthAttemptExpired,
                "The Linxea connection was removed during the login",
            )
            .into());
        }
        let mut tx = state.db.begin().await?;
        let job = template()
            .insert_queued(
                state,
                &mut tx.as_handle(),
                member_id,
                plain_state,
                false,
                |session| {
                    session.encrypted_credentials = encrypted;
                    Ok(())
                },
            )
            .await?;
        tx.commit().await?;
        job
    };
    let status = get_status(state, member_id).await?;
    template().submit(state, job)?;
    Ok(status)
}

async fn sync_now(State(state): State<AppState>, auth: Auth, ip: ClientIp) -> AppResult<Response> {
    consume(&state, &policies::SYNC, &ip, SYNC_RATE_LIMITED)?;
    let status = queue_sync(&state, auth.member_id).await?;
    Ok((StatusCode::ACCEPTED, AxumJson(status)).into_response())
}

async fn status(State(state): State<AppState>, auth: Auth) -> AppResult<AxumJson<StatusResponse>> {
    Ok(AxumJson(get_status(&state, auth.member_id).await?))
}

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    let dropped = {
        let _write = logins(&state).write_lock().await;
        let dropped = logins(&state).member_process_ids(auth.member_id);
        logins(&state).forget_member(auth.member_id);
        template().clear(&state, auth.member_id).await?;
        dropped
    };
    for process_id in dropped {
        cancel_auth(&state, &process_id).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Best effort: the sidecar drops the parked login; a failure only costs it its TTL.
async fn cancel_auth(state: &AppState, process_id: &str) {
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let outcome = http
        .send(
            http::Method::POST,
            "/cancel",
            Some(&json!({ "processId": process_id })),
            CANCEL_TIMEOUT,
        )
        .await;
    if !outcome.is_ok_and(|r| r.is_success()) {
        tracing::warn!("Could not cancel a pending Linxea login");
    }
}

pub async fn queue_sync(state: &AppState, member_id: i64) -> AppResult<StatusResponse> {
    Ok(StatusResponse::of(
        &template().queue(state, member_id, false).await?,
    ))
}

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<StatusResponse> {
    Ok(template()
        .find(state, member_id)
        .await?
        .map_or_else(StatusResponse::inactive, |s| StatusResponse::of(&s)))
}

pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    template().recover_interrupted(state).await
}

/// The daily sync's entry: an active session is queued, and logs in again by itself when its
/// token was refused with credentials stored; an inactive one is reported, never retried.
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template()
        .resync_reporting(member_id, SOURCE, get_status(state, member_id), || async {
            queue_sync(state, member_id).await.map(|_| ())
        })
        .await
}

/// The member's stored session, decrypted, for its remembered device; none when it is unreadable.
async fn previous_state(state: &AppState, member_id: i64) -> AppResult<Option<String>> {
    Ok(template()
        .find(state, member_id)
        .await?
        .and_then(|s| state.crypto.decrypt(&s.session_state).ok())
        .filter(|s| !s.trim().is_empty()))
}

/// `interactive` is false on the unattended re-login: Linxea is then never asked to e-mail a code.
async fn login_upstream(
    state: &AppState,
    login: &str,
    password: &str,
    previous: Option<&str>,
    interactive: bool,
) -> Result<SidecarInitiate, SyncError> {
    let mut payload = json!({ "identifier": login, "password": password, "allowMfa": interactive });
    if let Some(previous) = previous {
        payload["sessionState"] = json!(previous);
    }
    client(state)
        .post(
            "/initiate",
            &payload,
            AUTH_TIMEOUT,
            "Could not initiate Linxea authentication",
            Some(SidecarErrorCode::InvalidCredentials),
        )
        .await
}

/// The login and password as the JSON `parse_credentials` reads back; encrypted before storage.
fn credentials_json(login: &str, password: &str) -> String {
    json!({ "login": login, "password": password }).to_string()
}

/// A damaged value (malformed, blank login or password) is refused, never replayed as empty.
fn parse_credentials(plain: &str) -> Option<(String, String)> {
    let node: Value = serde_json::from_str(plain).ok()?;
    let text = |key: &str| node.get(key).and_then(Value::as_str).map(str::to_owned);
    let (login, password) = (text("login")?, text("password")?);
    (!login.trim().is_empty() && !password.trim().is_empty()).then_some((login, password))
}

fn expired(message: &str) -> SyncError {
    error(SidecarErrorCode::SessionExpired, message)
}

pub struct Strategy;

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Prepared;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Prepared> {
        let answer = match read_portfolio(state, &job.plain_state).await {
            Err(e) if e.code() == Some(SidecarErrorCode::SessionExpired.as_str()) => {
                let plain = reauthenticate(state, job).await?;
                read_portfolio(state, &plain).await?
            }
            other => other?,
        };
        // The refresh token was rotated: the new one is kept even if the import then fails.
        store_refreshed_state(state, job, answer.session_state.as_deref()).await?;
        Ok(write::prepare(answer.contracts)?)
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Prepared,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        if members::find_by_id(&mut *conn, job.member_id)
            .await?
            .is_none()
        {
            return Err(AppError::NotFound("Family member not found".to_owned()).into());
        }
        write::commit(state, conn, job.member_id, prepared, synced_at).await
    }

    fn describe(&self, prepared: &Prepared) -> String {
        format!("contracts={}", prepared.contracts.len())
    }

    /// A rejected password must not be replayed by every scheduled sync: Linxea may lock it.
    async fn on_failure(
        &self,
        _conn: &mut DbHandle<'_>,
        session: &mut SidecarSession,
        code: SidecarErrorCode,
    ) -> JobResult<()> {
        if code == SidecarErrorCode::InvalidCredentials {
            session.encrypted_credentials = None;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PortfolioAnswer {
    session_state: Option<String>,
    contracts: Option<Vec<Contract>>,
}

async fn read_portfolio(state: &AppState, plain_state: &str) -> Result<PortfolioAnswer, SyncError> {
    let client = client(state);
    let message = "Could not fetch Linxea contracts";
    let response = client
        .post_raw(
            "/portfolio",
            &json!({ "sessionState": plain_state }),
            PORTFOLIO_TIMEOUT,
        )
        .await
        .map_err(|e| client.map_call_error(message, e))?;
    if !response.is_success() {
        return Err(client.map_status(message, &response, Some(SidecarErrorCode::SessionExpired)));
    }
    client
        .decode(message, &response)?
        .ok_or_else(|| error(SidecarErrorCode::InvalidData, "Linxea returned no answer"))
}

/// The refresh token was refused: with stored credentials the sync logs in again, once, with the
/// remembered device, and stores the new session. A login that asks for a code cannot finish
/// unattended: the run ends as SESSION_EXPIRED and the member reconnects.
async fn reauthenticate(state: &AppState, job: &SyncJob) -> JobResult<String> {
    let current = {
        let mut tx = state.db.begin().await?;
        let found = session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await?;
        tx.commit().await?;
        found
    };
    let Some(encrypted) = current
        .filter(|s| s.active && s.sync_status == SidecarSyncStatus::Running)
        .and_then(|s| s.encrypted_credentials)
    else {
        return Err(expired("Linxea session expired").into());
    };
    let Some((login, password)) = state
        .crypto
        .decrypt(&encrypted)
        .ok()
        .as_deref()
        .and_then(parse_credentials)
    else {
        tracing::warn!(
            "Linxea stored credentials are unreadable and were cleared (member={})",
            job.member_id
        );
        clear_stored_credentials(state, job).await?;
        return Err(expired("Linxea session expired").into());
    };
    if !state
        .limits
        .try_consume(&policies::LINXEA_RELOGIN, &job.member_id.to_string())
    {
        tracing::warn!("Linxea re-login throttled (member={})", job.member_id);
        return Err(error(
            SidecarErrorCode::UpstreamUnavailable,
            "Too many Linxea re-logins. Please try again later.",
        )
        .into());
    }
    let result = login_upstream(state, &login, &password, Some(&job.plain_state), false).await?;
    if result.mfa_required {
        // The device is no longer remembered. No code was sent (`allowMfa: false`); a parked
        // attempt from a sidecar that ignores the flag is dropped all the same.
        if let Some(process_id) = result.process_id.as_deref() {
            cancel_auth(state, process_id).await;
        }
        tracing::info!(
            "Linxea re-login needs an e-mail code, the member must reconnect (member={})",
            job.member_id
        );
        return Err(expired("Linxea asks for a new e-mail code").into());
    }
    let plain = non_blank(result.session_state, "Linxea did not return a session")?;
    if !replace_session_state(state, job, &plain).await? {
        return Err(expired("Linxea session changed").into());
    }
    tracing::info!(
        "Linxea re-logged in with stored credentials (member={})",
        job.member_id
    );
    Ok(plain)
}

/// Writes a new session state on the job's session if it is still the running one.
async fn replace_session_state(state: &AppState, job: &SyncJob, plain: &str) -> JobResult<bool> {
    let encrypted = state.crypto.encrypt(plain)?;
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, job.member_id).await?;
    let updated =
        match session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await? {
            Some(mut current)
                if current.active && current.sync_status == SidecarSyncStatus::Running =>
            {
                let now = state.clock.now();
                current.update_session_state(encrypted, now);
                session::save(&mut tx, &current, now).await?;
                true
            }
            _ => false,
        };
    tx.commit().await?;
    Ok(updated)
}

async fn store_refreshed_state(
    state: &AppState,
    job: &SyncJob,
    plain: Option<&str>,
) -> JobResult<()> {
    match plain.filter(|s| !s.trim().is_empty()) {
        Some(plain) => {
            replace_session_state(state, job, plain).await?;
        }
        None => tracing::warn!(
            "Linxea returned no session state, keeping the stored one (member={})",
            job.member_id
        ),
    }
    Ok(())
}

async fn clear_stored_credentials(state: &AppState, job: &SyncJob) -> JobResult<()> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, job.member_id).await?;
    if let Some(mut current) =
        session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await?
        && current.is_sync_in_flight()
    {
        current.encrypted_credentials = None;
        session::save(&mut tx, &current, state.clock.now()).await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_round_trip_and_damaged_ones_are_refused() {
        let stored = credentials_json("member@example.org", "pa\"ss");
        assert_eq!(
            parse_credentials(&stored),
            Some(("member@example.org".to_owned(), "pa\"ss".to_owned()))
        );
        assert_eq!(parse_credentials("not json"), None);
        assert_eq!(parse_credentials(r#"{"login":"x","password":" "}"#), None);
        assert_eq!(parse_credentials(r#"{"login":"x","password":1}"#), None);
    }
}
