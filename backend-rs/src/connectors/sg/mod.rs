//! Société Générale (SG) retail accounts. The member types the client number and the secret code,
//! which go once to the sidecar's browser and are never stored; the sign-in is then approved in the
//! SG app. Only the cookie jar is kept, encrypted, in `sidecar_session`.

mod sync;

use std::sync::LazyLock;

use axum::Json as AxumJson;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use regex::Regex;

pub use sync::{SessionStatusResponse, recover_interrupted_syncs, resync_reporting};

use super::sidecar::keypad::{AnyBody, DeleteResponse, StrictBody, no_store, spend_token};
use super::sidecar::web::consume;
use crate::AppState;
use crate::auth::Auth;
use crate::error::AppResult;
use crate::http::client_ip::ClientIp;
use crate::http::json::Json;
use crate::http::rate_limit::policies;
use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/sg/auth/initiate", initiate)
        .post("/api/sg/auth/complete", complete)
        .post("/api/sg/sync", sync_now)
        .get("/api/sg/status", status)
        .delete("/api/sg/session", clear);
}

const DELETE_MESSAGE: &str = "The stored session was deleted from Picsou. The Société Générale session itself is \
     not revoked and may remain active until it expires.";
const INVALID_BODY: &str = "The Société Générale request is not valid";
/// Refusing any other shape keeps a typo from spending an attempt: the bank blocks the access
/// after a few refusals.
static IDENTIFIER: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9]{8}$").expect("regex"));
static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9]{6}$").expect("regex"));

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(AnyBody(body)): Json<AnyBody>,
) -> AppResult<Response> {
    let body = StrictBody::new(&body, INVALID_BODY, &["identifier", "code"])?;
    let identifier = body.text("identifier")?;
    let code = body.text("code")?;
    if !IDENTIFIER.is_match(identifier) || !CODE.is_match(code) {
        return Err(body.invalid());
    }
    if let Some(refused) = spend_token(
        &state,
        &policies::SG_AUTH,
        &ip,
        "Too many Société Générale sign-in attempts. Please wait before retrying.",
    ) {
        return Ok(refused);
    }
    Ok(no_store(
        sync::initiate_auth(&state, identifier, code, auth.member_id).await?,
    ))
}

/// Waits for the approval in the SG app.
async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(AnyBody(body)): Json<AnyBody>,
) -> AppResult<Response> {
    let body = StrictBody::new(&body, INVALID_BODY, &["processId"])?;
    let process_id = body.process_id()?;
    if let Some(refused) = spend_token(
        &state,
        &policies::SG_COMPLETE,
        &ip,
        "Too many Société Générale sign-in attempts. Please wait before retrying.",
    ) {
        return Ok(refused);
    }
    Ok(no_store(
        sync::complete_auth(&state, process_id, auth.member_id).await?,
    ))
}

async fn sync_now(State(state): State<AppState>, auth: Auth, ip: ClientIp) -> AppResult<Response> {
    consume(
        &state,
        &policies::SYNC,
        &ip,
        "Too many Société Générale synchronization requests. Please wait before retrying.",
    )?;
    let status = sync::queue_sync(&state, auth.member_id).await?;
    Ok((StatusCode::ACCEPTED, AxumJson(status)).into_response())
}

async fn status(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    Ok(AxumJson(sync::get_status(&state, auth.member_id).await?))
}

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<AxumJson<DeleteResponse>> {
    let removed = sync::clear_session(&state, auth.member_id).await?;
    Ok(AxumJson(DeleteResponse::new(removed, DELETE_MESSAGE)))
}
