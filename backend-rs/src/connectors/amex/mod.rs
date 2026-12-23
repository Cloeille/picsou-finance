//! AmexController (track T6): the sign-in runs in a remote browser (Docker) or the Desktop WebView,
//! then a queued import of the card balance, statement figures and transactions; an explicit history recovery
//! re-imports the provider's full transaction history.

mod history;
mod sync;

use serde::Deserialize;

use axum::Json as AxumJson;
use axum::body::Bytes;
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

pub use sync::{
    evict_expired_pending_logins, reconcile_remote_profiles, recover_interrupted_syncs,
    resync_reporting,
};

use super::sidecar::keypad::no_store;
use super::sidecar::remote_view;
use super::sidecar::web::{SessionStatusResponse, consume};
use crate::AppState;
use crate::auth::Auth;
use crate::error::{AppError, AppResult};
use crate::http::client_ip::{ClientIp, RequestOrigin};
use crate::http::json::{Errors, Json, Validate};
use crate::http::rate_limit::policies;
use crate::routes::Routes;
use zeroize::Zeroizing;

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/amex/webview/start", webview_start)
        .get("/api/amex/webview/status/{processId}", webview_status)
        .post("/api/amex/webview/cancel/{processId}", webview_cancel)
        .get("/api/amex/webview/view/{processId}", webview_view)
        .post("/api/amex/sync", sync_now)
        .post("/api/amex/history-recovery", recover_history)
        .put("/api/amex/auto-reconnect", enable_auto_reconnect)
        .delete("/api/amex/auto-reconnect", disable_auto_reconnect)
        .get("/api/amex/status", status)
        .delete("/api/amex/session", clear);
}

const AUTH_RATE_LIMITED: &str =
    "Too many American Express authentication attempts. Please wait before retrying.";
const SYNC_RATE_LIMITED: &str =
    "Too many American Express synchronization requests. Please wait before retrying.";
const AUTO_RECONNECT_RATE_LIMITED: &str =
    "Too many American Express automatic reconnection changes. Please wait before retrying.";
const HISTORY_RATE_LIMITED: &str =
    "Too many American Express history recovery requests. Please wait before retrying.";

const INVALID_WEBVIEW_ID: &str = "The American Express request is not valid";

/// The login and password the member lets Picsou store; never printed, never returned. Both values
/// are cleared from memory, in a refused body too; the raw body they came in is not
/// (docs/features/amex-sidecar.md).
#[derive(Deserialize)]
struct AutoReconnectRequest {
    login: Option<Zeroizing<String>>,
    password: Option<Zeroizing<String>>,
}

impl Validate for AutoReconnectRequest {
    fn validate(&self, e: &mut Errors) {
        let login = self.login.as_ref().map(|login| login.as_str());
        let password = self.password.as_ref().map(|password| password.as_str());
        e.not_blank("login", login).size("login", login, 1, 100);
        e.not_blank("password", password)
            .size("password", password, 1, 200);
        for (field, value) in [("login", login), ("password", password)] {
            if value.is_some_and(has_control_character) {
                let message = e.default_message(
                    "must not contain control characters",
                    "ne doit pas contenir de caractère de contrôle",
                );
                e.add(field, message);
            }
        }
    }
}

/// The sidecar types each character as a key press and refuses a control character (Unicode
/// category Cc: tab, newline, DEL...). A value with one would be stored and reported as enabled,
/// then refused at the next expiry, so it is refused here.
fn has_control_character(value: &str) -> bool {
    value.chars().any(char::is_control)
}

fn validate_process_id(process_id: &str) -> AppResult<()> {
    if process_id.is_empty()
        || process_id.len() > 128
        || !process_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::BadRequest(INVALID_WEBVIEW_ID.to_owned()));
    }
    Ok(())
}

/// Opens an interactive login (never handles credentials): the OS WebView on Picsou Desktop, the
/// sidecar's remote browser elsewhere. The body is optional: `{"viewport": {"width", "height"}}`.
async fn webview_start(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    body: Bytes,
) -> AppResult<Response> {
    consume(&state, &policies::AMEX_WEBVIEW, &ip, AUTH_RATE_LIMITED)?;
    let request: sync::WebviewStartRequest = if body.iter().all(u8::is_ascii_whitespace) {
        sync::WebviewStartRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|_| AppError::BadRequest("Failed to read request".to_owned()))?
    };
    Ok(no_store(
        sync::start_webview(&state, auth.member_id, request.viewport).await?,
    ))
}

async fn webview_status(
    State(state): State<AppState>,
    auth: Auth,
    Path(process_id): Path<String>,
) -> AppResult<Response> {
    validate_process_id(&process_id)?;
    Ok(no_store(
        sync::poll_webview_status(&state, &process_id, auth.member_id).await?,
    ))
}

async fn webview_cancel(
    State(state): State<AppState>,
    auth: Auth,
    Path(process_id): Path<String>,
) -> AppResult<Response> {
    validate_process_id(&process_id)?;
    Ok(no_store(
        sync::cancel_webview(&state, &process_id, auth.member_id).await?,
    ))
}

/// The remote browser's screen: a byte-for-byte relay between the member's browser and the
/// sidecar's VNC display (the sidecar checks the shared key; the viewer never sees it).
async fn webview_view(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    origin: RequestOrigin,
    headers: HeaderMap,
    Path(process_id): Path<String>,
    ws: WebSocketUpgrade,
) -> AppResult<Response> {
    consume(&state, &policies::AMEX_WEBVIEW_VIEW, &ip, AUTH_RATE_LIMITED)?;
    validate_process_id(&process_id)?;
    sync::authorize_remote_view(&state, &process_id, auth.member_id)?;
    if !remote_view::same_origin(&origin, &headers) {
        return Err(AppError::Forbidden("Cross-origin request".to_owned()));
    }
    let (url, key) = sync::remote_view_target(&state, &process_id);
    let upstream = remote_view::connect(&url, key.as_deref()).await?;
    Ok(ws
        .protocols([remote_view::SUBPROTOCOL])
        .max_message_size(remote_view::MAX_CLIENT_MESSAGE_BYTES)
        .max_frame_size(remote_view::MAX_CLIENT_MESSAGE_BYTES)
        .on_upgrade(move |socket| remote_view::relay(socket, upstream)))
}

async fn sync_now(State(state): State<AppState>, auth: Auth, ip: ClientIp) -> AppResult<Response> {
    consume(&state, &policies::SYNC, &ip, SYNC_RATE_LIMITED)?;
    let status = sync::queue_sync(&state, auth.member_id).await?;
    Ok((StatusCode::ACCEPTED, AxumJson(status)).into_response())
}

async fn recover_history(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
) -> AppResult<Response> {
    consume(&state, &policies::SYNC, &ip, HISTORY_RATE_LIMITED)?;
    let status = sync::queue_history_recovery(&state, auth.member_id).await?;
    Ok((StatusCode::ACCEPTED, AxumJson(status)).into_response())
}

async fn enable_auto_reconnect(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<AutoReconnectRequest>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    consume(
        &state,
        &policies::AMEX_AUTO_RECONNECT,
        &ip,
        AUTO_RECONNECT_RATE_LIMITED,
    )?;
    let (login, password) = (
        req.login.unwrap_or_default(),
        req.password.unwrap_or_default(),
    );
    Ok(AxumJson(
        sync::enable_auto_reconnect(&state, auth.member_id, &login, &password).await?,
    ))
}

async fn disable_auto_reconnect(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    Ok(AxumJson(
        sync::disable_auto_reconnect(&state, auth.member_id).await?,
    ))
}

async fn status(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    Ok(AxumJson(sync::get_status(&state, auth.member_id).await?))
}

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    sync::clear_session(&state, auth.member_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
