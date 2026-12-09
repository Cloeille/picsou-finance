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

use super::sidecar::flow::{self, Login};
use super::sidecar::web::consume;
use super::sidecar::{AuthInitResponse, SessionStatusResponse};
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
const LOGIN: Login = Login {
    timeout: Duration::from_secs(90),
    initiate_message: "Could not initiate Saxo authentication",
    complete_message: "Could not complete Saxo authentication",
    no_session: "Saxo did not return a session",
    complete_failure: Some(SidecarErrorCode::InvalidOtp),
};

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

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<InitiateRequest>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    consume(&state, &policies::SAXO_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let body = json!({ "login": req.login, "password": req.password });
    let response = flow::initiate(
        &state,
        &sync::client(&state),
        &sync::template(),
        &LOGIN,
        &body,
        auth.member_id,
    )
    .await?;
    Ok(AxumJson(response))
}

async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<CompleteRequest>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    consume(&state, &policies::SAXO_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let body = json!({ "processId": req.process_id, "code": req.code });
    let session = flow::complete(
        &state,
        &sync::client(&state),
        &sync::template(),
        &LOGIN,
        VALIDATION_TIMEOUT,
        &body,
        auth.member_id,
    )
    .await?;
    Ok(AxumJson(SessionStatusResponse::of(&session)))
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
    sync::template().clear(&state, auth.member_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
