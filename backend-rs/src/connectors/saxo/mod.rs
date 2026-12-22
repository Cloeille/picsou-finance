//! SaxoController and SaxoSyncService: the SaxoInvestor login (identifier and password, then a code
//! by SMS or from an authenticator, or an approval in the Saxo app) through the `saxo-auth`
//! browser sidecar, then a queued import of the EUR accounts with their positions.

mod sync;

use std::sync::LazyLock;
use std::time::Duration;

use axum::Json as AxumJson;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;

pub use sync::{queue_sync, recover_interrupted_syncs, resync_reporting};

use super::sidecar::flow::non_blank;
use super::sidecar::pending::{Pending, PendingLogins};
use super::sidecar::template::error;
use super::sidecar::web::consume;
use super::sidecar::{
    AuthInitResponse, SessionStatusResponse, SidecarInitiate, SidecarSessionState,
};
use crate::AppState;
use crate::auth::Auth;
use crate::error::AppResult;
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Validate};
use crate::http::rate_limit::policies;
use crate::ledger::sidecar::SidecarErrorCode;
use crate::routes::Routes;

const AUTH_RATE_LIMITED: &str =
    "Too many Saxo authentication attempts. Please wait before retrying.";
const SYNC_RATE_LIMITED: &str =
    "Too many Saxo synchronization requests. Please wait before retrying.";
/// An app approval waits on a human unlocking their phone; the sidecar caps that wait at 120 s.
const VALIDATION_TIMEOUT: Duration = Duration::from_secs(150);
const INITIATE_TIMEOUT: Duration = Duration::from_secs(90);
/// How long the sidecar keeps a login waiting for its second factor.
const PENDING_ATTEMPT_SECONDS: i64 = 600;
const NO_SESSION: &str = "Saxo did not return a session";
const REMOVED: &str = "The Saxo connection was removed during the login";

static SIX_DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{6}$").expect("regex"));

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/saxo/auth/initiate", initiate)
        .post("/api/saxo/auth/complete", complete)
        .post("/api/saxo/sync", sync_now)
        .get("/api/saxo/status", status)
        .delete("/api/saxo/session", clear);
}

#[derive(Deserialize)]
struct InitiateRequest {
    login: Option<String>,
    password: Option<String>,
}

impl Validate for InitiateRequest {
    fn validate(&self, e: &mut Errors) {
        let (login, password) = (self.login.as_deref(), self.password.as_deref());
        e.not_blank("login", login).size("login", login, 0, 100);
        e.not_blank("password", password)
            .size("password", password, 0, 100);
    }
}

/// `code` is absent for an app approval: there is nothing to type, so it is checked only when
/// present.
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
        e.pattern_default("code", code, &SIX_DIGITS, r"\d{6}");
    }
}

fn logins(state: &AppState) -> &PendingLogins {
    &state.connectors.saxo_logins
}

/// Stores the session of a login and queues its import, unless the member removed the connection
/// since that login started: an approval can take two minutes, and must not bring it back.
async fn store(
    state: &AppState,
    member_id: i64,
    generation: u64,
    session: Option<String>,
) -> AppResult<SessionStatusResponse> {
    let session = non_blank(session, NO_SESSION)?;
    let _write = logins(state).write_lock().await;
    if logins(state).generation(member_id) != generation {
        return Err(error(SidecarErrorCode::AuthAttemptExpired, REMOVED).into());
    }
    let stored = sync::template()
        .replace_and_queue(state, member_id, session, false, |_| Ok(()))
        .await?;
    Ok(SessionStatusResponse::of(&stored))
}

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<InitiateRequest>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    consume(&state, &policies::SAXO_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let member_id = auth.member_id;
    let generation = logins(&state).generation(member_id);
    let result: SidecarInitiate = sync::client(&state)
        .post(
            "/initiate",
            &json!({ "login": req.login, "password": req.password }),
            INITIATE_TIMEOUT,
            "Could not initiate Saxo authentication",
            Some(SidecarErrorCode::InvalidCredentials),
        )
        .await?;
    if result.mfa_required {
        let process_id = non_blank(
            result.process_id.clone(),
            "Saxo did not return a login attempt",
        )?;
        let now = state.clock.now();
        logins(&state).evict_expired(now);
        let _write = logins(&state).write_lock().await;
        if logins(&state).generation(member_id) != generation {
            return Err(error(SidecarErrorCode::AuthAttemptExpired, REMOVED).into());
        }
        logins(&state).put(
            process_id,
            Pending {
                login: String::new(),
                password: String::new(),
                site: None,
                expires_at: now + chrono::Duration::seconds(PENDING_ATTEMPT_SECONDS),
                member_id,
                generation,
            },
        );
    } else {
        store(&state, member_id, generation, result.session_state).await?;
    }
    Ok(AxumJson(AuthInitResponse {
        process_id: result.process_id,
        mfa_required: result.mfa_required,
        mfa_type: result.mfa_type,
    }))
}

async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<CompleteRequest>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    consume(&state, &policies::SAXO_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let member_id = auth.member_id;
    let process_id = req.process_id.unwrap_or_default();
    let attempt = logins(&state)
        .get(&process_id)
        .filter(|p| p.member_id == member_id && p.expires_at > state.clock.now())
        .ok_or_else(|| {
            error(
                SidecarErrorCode::AuthAttemptExpired,
                "The Saxo authentication attempt expired",
            )
        })?;
    // A refusal keeps the attempt: after a wrong code the sidecar takes another one for it.
    let response: SidecarSessionState = sync::client(&state)
        .post(
            "/complete",
            &json!({ "processId": process_id, "code": req.code }),
            VALIDATION_TIMEOUT,
            "Could not complete Saxo authentication",
            Some(SidecarErrorCode::InvalidOtp),
        )
        .await?;
    logins(&state).remove(&process_id);
    let status = store(
        &state,
        member_id,
        attempt.generation,
        response.session_state,
    )
    .await?;
    Ok(AxumJson(status))
}

async fn sync_now(State(state): State<AppState>, auth: Auth, ip: ClientIp) -> AppResult<Response> {
    consume(&state, &policies::SYNC, &ip, SYNC_RATE_LIMITED)?;
    let status = queue_sync(&state, auth.member_id).await?;
    Ok((StatusCode::ACCEPTED, AxumJson(status)).into_response())
}

async fn status(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    Ok(AxumJson(sync::get_status(&state, auth.member_id).await?))
}

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    let _write = logins(&state).write_lock().await;
    logins(&state).forget_member(auth.member_id);
    sync::template().clear(&state, auth.member_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
