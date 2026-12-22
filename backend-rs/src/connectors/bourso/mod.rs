//! BoursoController (track T6): login with the customer number and an app-push validation, then a
//! queued import of the current accounts, livrets, securities accounts and life contracts.

mod sync;

use axum::Json as AxumJson;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

pub use sync::{evict_expired_pending_logins, recover_interrupted_syncs, resync_reporting};

use super::sidecar::web::{AuthInitResponse, SessionStatusResponse, consume};
use crate::AppState;
use crate::auth::Auth;
use crate::error::{AppError, AppResult};
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Validate};
use crate::http::rate_limit::policies;
use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/bourso/auth/initiate", initiate)
        .post("/api/bourso/auth/complete", complete)
        .get(
            "/api/bourso/browser-pair/availability",
            browser_pair_availability,
        )
        .post("/api/bourso/browser-pair", browser_pair)
        .post("/api/bourso/sync", sync_now)
        .get("/api/bourso/status", status)
        .delete("/api/bourso/session", clear);
}

const AUTH_RATE_LIMITED: &str =
    "Too many BoursoBank authentication attempts. Please wait before retrying.";
const SYNC_RATE_LIMITED: &str =
    "Too many BoursoBank synchronization requests. Please wait before retrying.";

fn literal_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => crate::http::client_ip::is_loopback_ip(&ip.into()),
        _ => false,
    }
}

pub(super) fn local_browser_origin(base: &str) -> Option<Url> {
    let url = Url::parse(base).ok()?;
    (url.scheme() == "http"
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && literal_loopback(&url))
    .then_some(url)
}

pub(super) fn shares_browser_listener(ordinary: &str, browser: &Url) -> bool {
    Url::parse(ordinary).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.port_or_known_default() == browser.port_or_known_default()
            && (literal_loopback(&url)
                || url
                    .domain()
                    .is_some_and(|name| name.trim_end_matches('.') == "localhost"))
    })
}

#[derive(Serialize)]
struct BrowserAvailability {
    available: bool,
}

async fn browser_pair_availability(
    State(state): State<AppState>,
    _auth: Auth,
) -> AxumJson<BrowserAvailability> {
    AxumJson(BrowserAvailability {
        available: state.connectors.bourso_browser.is_some(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PairRequest {
    pairing_code: Option<String>,
}

impl Validate for PairRequest {
    fn validate(&self, errors: &mut Errors) {
        let code = self.pairing_code.as_deref();
        errors
            .not_blank("pairingCode", code)
            .size("pairingCode", code, 8, 128);
        if code.is_some_and(|s| {
            !s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        }) {
            errors.add(
                "pairingCode",
                errors.default_message("Invalid pairing code", "Code d’appairage invalide"),
            );
        }
    }
}

async fn browser_pair(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<PairRequest>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    let companion = state.connectors.bourso_browser.as_ref().ok_or_else(|| {
        AppError::NotFound("Local BoursoBank browser pairing is unavailable".to_owned())
    })?;
    consume(&state, &policies::BOURSO_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let code = req.pairing_code.unwrap_or_default();
    Ok(AxumJson(
        sync::pair_browser(&state, companion, &code, auth.member_id).await?,
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitiateRequest {
    customer_id: Option<String>,
    password: Option<String>,
}

impl Validate for InitiateRequest {
    fn validate(&self, e: &mut Errors) {
        let (customer_id, password) = (self.customer_id.as_deref(), self.password.as_deref());
        e.not_blank("customerId", customer_id)
            .size("customerId", customer_id, 0, 100);
        e.not_blank("password", password)
            .size("password", password, 0, 100);
    }
}

/// No code: the app push is the only second factor this connector drives.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompleteRequest {
    process_id: Option<String>,
}

impl Validate for CompleteRequest {
    fn validate(&self, e: &mut Errors) {
        let process_id = self.process_id.as_deref();
        e.not_blank("processId", process_id)
            .size("processId", process_id, 0, 100);
    }
}

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<InitiateRequest>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    consume(&state, &policies::BOURSO_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let customer_id = req.customer_id.unwrap_or_default();
    let password = req.password.unwrap_or_default();
    Ok(AxumJson(
        sync::initiate_auth(&state, &customer_id, &password, auth.member_id).await?,
    ))
}

/// Blocks while the customer approves the push on their phone, up to two minutes.
async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<CompleteRequest>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    consume(&state, &policies::BOURSO_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let process_id = req.process_id.unwrap_or_default();
    Ok(AxumJson(
        sync::complete_auth(&state, &process_id, auth.member_id).await?,
    ))
}

/// Throttled like every other sync entry point: queueing takes a row lock and decrypts the session.
async fn sync_now(State(state): State<AppState>, auth: Auth, ip: ClientIp) -> AppResult<Response> {
    consume(&state, &policies::SYNC, &ip, SYNC_RATE_LIMITED)?;
    let status = sync::queue_sync(&state, auth.member_id).await?;
    Ok((StatusCode::ACCEPTED, AxumJson(status)).into_response())
}

async fn status(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<AxumJson<sync::StatusResponse>> {
    Ok(AxumJson(
        sync::get_status_with_skipped(&state, auth.member_id).await?,
    ))
}

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    sync::clear_session(&state, auth.member_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
