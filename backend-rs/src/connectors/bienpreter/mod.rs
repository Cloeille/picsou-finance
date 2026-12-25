//! BienPrêter, real-estate crowdlending, through the browserless `bienpreter-auth` sidecar.
//! A login is e-mail and password, then a code BienPrêter e-mails; the sidecar keeps the API
//! session (`api-v2-token`) and rewrites it on every read, so each import stores the refreshed
//! one. An expired session waits for the member to reconnect: nothing logs in again on its own.
//!
//! An import writes one `CROWDFUNDING` account with a line per loan still owing capital, with the
//! loans and their schedules in `crowdfunding_loan`, and the wallet as a `CHECKING` account with
//! its operations as transactions. The sidecar answers `/portfolio` in the same shape as the
//! crowdfunding connector, so the loan, wallet and history importers are shared.

mod history;
mod loans;
mod names;
mod portfolio;
mod sync;
mod wallet;

use std::sync::LazyLock;
use std::time::Duration;

use axum::Json as AxumJson;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use regex::Regex;
use serde::Deserialize;
use serde_json::json;

use super::sidecar::flow::{self, Login};
use super::sidecar::template::error;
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
    "Too many BienPrêter authentication attempts. Please wait before retrying.";
const SYNC_RATE_LIMITED: &str =
    "Too many BienPrêter synchronization requests. Please wait before retrying.";
/// The sidecar waits for the e-mailed code; keep more time than its own call so a session is not
/// lost after the member has typed a valid code.
const COMPLETE_TIMEOUT: Duration = Duration::from_secs(90);
const LOGIN: Login = Login {
    timeout: Duration::from_secs(120),
    initiate_message: "Could not initiate BienPrêter authentication",
    complete_message: "Could not complete BienPrêter authentication",
    no_session: "BienPrêter did not return a session",
    complete_failure: Some(SidecarErrorCode::InvalidOtp),
};

static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{4,10}$").expect("regex"));

pub use names::display_name;

/// The ticker of the loans account's line for a loan, from its product and project key: the
/// same function writes the line.
pub fn line_ticker(product: &str, project_key: &str) -> String {
    portfolio::loan_ticker(&(product.to_owned(), project_key.to_owned()))
}

pub use sync::{
    forget_member, get_status, queue_sync, recover_interrupted_syncs, resync_reporting,
};

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/bienpreter/auth/initiate", initiate)
        .post("/api/bienpreter/auth/complete", complete)
        .post("/api/bienpreter/sync", sync_now)
        .get("/api/bienpreter/status", status)
        .delete("/api/bienpreter/session", clear);
}

#[derive(Debug, Deserialize)]
struct InitiateRequest {
    email: Option<String>,
    password: Option<String>,
}

impl Validate for InitiateRequest {
    fn validate(&self, e: &mut Errors) {
        let (email, password) = (self.email.as_deref(), self.password.as_deref());
        e.not_blank("email", email).size("email", email, 3, 254);
        e.not_blank("password", password)
            .size("password", password, 0, 200);
    }
}

#[derive(Debug, Deserialize)]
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
        e.not_blank("code", code)
            .pattern_default("code", code, &CODE, r"\d{4,10}");
    }
}

/// A sign-in still waiting on the sidecar must not bring a removed connection back: drop what it
/// stored if the connection or session was removed meanwhile.
async fn ensure_still_current(state: &AppState, member_id: i64, started: u64) -> AppResult<()> {
    if sync::generation(state, member_id) == started {
        return Ok(());
    }
    sync::template().clear(state, member_id).await?;
    Err(error(
        SidecarErrorCode::SessionExpired,
        "The BienPrêter connection was removed during the sign-in",
    )
    .into())
}

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<InitiateRequest>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    consume(&state, &policies::BIENPRETER_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let started = sync::generation(&state, auth.member_id);
    let body = json!({ "email": req.email, "password": req.password });
    let response = flow::initiate(
        &state,
        &sync::client(&state),
        &sync::template(),
        &LOGIN,
        &body,
        auth.member_id,
    )
    .await?;
    ensure_still_current(&state, auth.member_id, started).await?;
    Ok(AxumJson(response))
}

async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<CompleteRequest>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    // A wrong e-mailed code can be typed again, so codes get a bucket of their own.
    consume(
        &state,
        &policies::BIENPRETER_COMPLETE,
        &ip,
        AUTH_RATE_LIMITED,
    )?;
    let started = sync::generation(&state, auth.member_id);
    let body = json!({ "processId": req.process_id, "code": req.code });
    let session = flow::complete(
        &state,
        &sync::client(&state),
        &sync::template(),
        &LOGIN,
        COMPLETE_TIMEOUT,
        &body,
        auth.member_id,
    )
    .await?;
    ensure_still_current(&state, auth.member_id, started).await?;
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
    Ok(AxumJson(get_status(&state, auth.member_id).await?))
}

/// Forgets the stored session in Picsou only: BienPrêter's own session is not signed out.
async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    sync::clear_session(&state, auth.member_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_code(code: &str) -> bool {
        CODE.is_match(code)
    }

    #[test]
    fn the_e_mailed_code_is_four_to_ten_digits() {
        for accepted in ["1234", "123456", "1234567890"] {
            assert!(valid_code(accepted), "{accepted}");
        }
        for refused in ["", "123", "12345678901", "12a4", "12 34"] {
            assert!(!valid_code(refused), "{refused}");
        }
    }

    #[test]
    fn the_bank_source_and_env_are_the_expected_ones() {
        let bank = crate::ledger::sidecar::SidecarBank::Bienpreter;
        assert_eq!(bank.label(), "BienPrêter");
        assert_eq!(bank.source(), "bienpreter");
        assert_eq!(bank.service_name(), "bienpreter-auth");
        assert_eq!(bank.id_prefix(), "bienpreter_");
        assert_eq!(bank.as_str(), "BIENPRETER");
    }
}
