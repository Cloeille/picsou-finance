//! Groupama Épargne Salariale. A challenge belongs to the member who started
//! it. Only a completed browser session can be saved or used for a later sync.

mod identity;
mod sync;
pub(super) mod transport;

use identity::{Binding, Choice, LegacyAccount, legacy_accounts};
pub(crate) use identity::{PlanRemovals, owns_session};
use sync::GroupamaImport;

use std::sync::LazyLock;
use std::time::Duration;

use axum::Json as AxumJson;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::sidecar::flow::non_blank;
use super::sidecar::pending::Pending;
use super::sidecar::plans::PlanRules;
use super::sidecar::savings::SavingsImport;
use super::sidecar::template::error;
use super::sidecar::web::consume;
use super::sidecar::{
    AuthInitResponse, SessionStatusResponse, SidecarClient, SidecarHttp, SidecarInitiate,
    SidecarSessionState, SyncError, SyncTemplate,
};
use crate::AppState;
use crate::auth::Auth;
use crate::error::AppResult;
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Validate};
use crate::http::rate_limit::policies;
use crate::ledger::providers::{GROUPAMA_ES, GROUPAMA_ES_FUND_CODE_PREFIX, GROUPAMA_ES_ID_PREFIX};
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode};
use crate::routes::Routes;

const BANK: SidecarBank = SidecarBank::GroupamaEs;
const TIMEOUT: Duration = Duration::from_secs(120);
const AUTH_LIMIT: &str = "Too many Groupama authentication attempts. Please wait before retrying.";
const SYNC_LIMIT: &str = "Too many Groupama sync requests. Please wait before retrying.";
const NO_SESSION: &str = "Groupama did not return a session";
static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9]{4,8}$").expect("regex"));

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/groupama-es/auth/initiate", initiate)
        .post("/api/groupama-es/auth/complete", complete)
        .post("/api/groupama-es/sync", sync_now)
        .get("/api/groupama-es/status", status)
        .delete("/api/groupama-es/session", clear);
}

pub(crate) fn template() -> SyncTemplate<GroupamaImport> {
    let savings = SavingsImport {
        bank: BANK,
        provider: GROUPAMA_ES,
        color: "#3d7665",
        timeout: TIMEOUT,
        repeatable: false,
        rules: PlanRules {
            label: GROUPAMA_ES,
            default_name: GROUPAMA_ES,
            plan_word: "savings plan",
            external_id_prefix: GROUPAMA_ES_ID_PREFIX,
            fund_code_prefix: Some(GROUPAMA_ES_FUND_CODE_PREFIX),
            drops_empty_merged_lines: true,
            allows_no_plan: false,
            hashes_label_fallback: true,
        },
    };
    SyncTemplate::new(BANK, GroupamaImport(savings), false)
}

#[derive(Deserialize, Serialize)]
struct Login {
    login: Option<String>,
    password: Option<String>,
    #[serde(rename = "legacyAccounts", default, skip_serializing)]
    choices: Vec<Choice>,
}

impl Validate for Login {
    fn validate(&self, e: &mut Errors) {
        let (login, password) = (self.login.as_deref(), self.password.as_deref());
        e.not_blank("login", login).size("login", login, 0, 100);
        e.not_blank("password", password)
            .size("password", password, 0, 100);
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Confirmation {
    process_id: Option<String>,
    code: Option<String>,
}

impl Validate for Confirmation {
    fn validate(&self, e: &mut Errors) {
        let id = self.process_id.as_deref();
        e.not_blank("processId", id).size("processId", id, 0, 100);
        e.not_blank("code", self.code.as_deref()).pattern_default(
            "code",
            self.code.as_deref(),
            &CODE,
            r"[0-9]{4,8}",
        );
    }
}

fn expired() -> SyncError {
    error(
        SidecarErrorCode::AuthAttemptExpired,
        "The Groupama authentication attempt expired",
    )
}

/// Caller holds the local write lock. Drop it before contacting the browser service.
fn forget_attempts(state: &AppState, member_id: i64) -> Vec<String> {
    let attempts = &state.connectors.groupama_es_logins;
    let ids = attempts.member_process_ids(member_id);
    attempts.forget_member(member_id);
    ids
}

/// Called after commit, still under the Groupama write lock. Invalidate only the
/// removed login. A response on its way back will check the same revision.
pub(crate) fn plan_removed(state: &AppState, member_id: i64, owner: String, account_id: i64) {
    let attempts = &state.connectors.groupama_es_logins;
    let plans = &state.connectors.groupama_es_removals;
    let before = plans.version(member_id);
    plans.record(member_id, owner, account_id);
    let mut dropped = Vec::new();
    for id in attempts.member_process_ids(member_id) {
        if let Some(p) = attempts.get(&id)
            && Binding::resume(&p.login)
                .is_ok_and(|binding| plans.removed_since(member_id, before, &binding))
        {
            attempts.remove(&id);
            dropped.push(id);
        }
    }
    if !dropped.is_empty() {
        let state = state.clone();
        tokio::spawn(async move { cancel_attempts(&state, dropped).await });
    }
}

/// A failed cleanup only costs a browser slot until expiry. Never log the challenge.
async fn cancel_attempts(state: &AppState, ids: Vec<String>) {
    for id in ids {
        let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
        let reply = http
            .send(
                Method::POST,
                "/cancel",
                Some(&serde_json::json!({"processId": id})),
                Duration::from_secs(10),
            )
            .await;
        if !matches!(reply, Ok(r) if r.is_success()) {
            tracing::warn!("Could not release a pending Groupama browser");
        }
    }
}

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(mut login): Json<Login>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    consume(&state, &policies::GROUPAMA_ES_AUTH, &ip, AUTH_LIMIT)?;
    let member_id = auth.member_id;
    let attempts = &state.connectors.groupama_es_logins;
    // The account lookup can wait behind a write. A disconnect during that read must
    // invalidate this request before it opens a browser or replaces a newer challenge.
    let started = attempts.generation(member_id);
    let plans = &state.connectors.groupama_es_removals;
    let version = plans.version(member_id);
    let sign_in = template().sign_in(&state, member_id);
    login.login = login.login.map(|raw| raw.trim().to_owned());
    let binding = Binding::for_login(
        &state,
        member_id,
        login.login.as_deref().unwrap_or_default(),
        &login.choices,
    )
    .await?;
    let removed = || plans.removed_since(member_id, version, &binding);
    // Free this member's slot first. Another member may be using the second one.
    let (generation, replaced) = {
        let _write = attempts.write_lock().await;
        if attempts.generation(member_id) != started || removed() {
            return Err(expired().into());
        }
        let replaced = forget_attempts(&state, member_id);
        (attempts.generation(member_id), replaced)
    };
    cancel_attempts(&state, replaced).await;
    if attempts.generation(member_id) != generation || removed() {
        return Err(expired().into());
    }
    let response: SidecarInitiate =
        SidecarClient::new(&state, BANK, SidecarErrorCode::AuthAttemptExpired)
            .post(
                "/initiate",
                &login,
                TIMEOUT,
                "Could not initiate Groupama authentication",
                Some(SidecarErrorCode::InvalidCredentials),
            )
            .await?;
    drop(login);

    // Serialize only the local write with disconnect and last-account removal.
    let _write = attempts.write_lock().await;
    let stale = attempts.generation(member_id) != generation || removed();
    let unsupported = response.mfa_required && response.mfa_type.as_deref() != Some("SMS");
    if stale || unsupported {
        // Only a challenge nobody else owns may be released here.
        let abandoned = response.process_id.filter(|id| attempts.get(id).is_none());
        drop(_write);
        cancel_attempts(&state, abandoned.into_iter().collect()).await;
        if stale {
            return Err(expired().into());
        }
        return Err(error(
            SidecarErrorCode::MfaTypeUnsupported,
            "Unsupported Groupama second factor",
        )
        .into());
    }
    let process_id = if response.mfa_required {
        let id = non_blank(response.process_id, "Groupama did not return a challenge")?;
        if id.encode_utf16().count() > 100 || attempts.get(&id).is_some() {
            return Err(error(SidecarErrorCode::InvalidData, "Invalid Groupama challenge").into());
        }
        attempts.put(
            id.clone(),
            Pending {
                // Never retain either credential while waiting for the SMS.
                login: binding.pending()?,
                password: String::new(),
                site: None,
                expires_at: state.clock.now() + chrono::Duration::minutes(10),
                member_id,
                generation,
            },
        );
        template().wait_for_code(&state, member_id, Some(&id), sign_in);
        Some(id)
    } else {
        let session = binding.with_browser(non_blank(response.session_state, NO_SESSION)?)?;
        template()
            .replace_and_queue(&state, member_id, sign_in, session, false, |_| Ok(()))
            .await?;
        None
    };
    Ok(AxumJson(AuthInitResponse {
        process_id,
        mfa_required: response.mfa_required,
        mfa_type: response.mfa_required.then(|| "SMS".to_owned()),
    }))
}

async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(request): Json<Confirmation>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    consume(&state, &policies::GROUPAMA_ES_COMPLETE, &ip, AUTH_LIMIT)?;
    let member_id = auth.member_id;
    let attempts = &state.connectors.groupama_es_logins;
    let id = request.process_id.as_deref().unwrap_or_default();
    let plans = &state.connectors.groupama_es_removals;
    let (pending, version) = {
        let _write = attempts.write_lock().await;
        let pending = attempts
            .get(id)
            .filter(|p| p.member_id == member_id)
            .ok_or_else(expired)?;
        attempts.remove(id);
        if pending.expires_at <= state.clock.now() {
            drop(_write);
            cancel_attempts(&state, vec![id.to_owned()]).await;
            return Err(expired().into());
        }
        (pending, plans.version(member_id))
    };
    let binding = Binding::resume(&pending.login)?;
    let sign_in = template().resume_sign_in(&state, member_id, id);
    let result: Result<SidecarSessionState, _> =
        SidecarClient::new(&state, BANK, SidecarErrorCode::AuthAttemptExpired)
            .post(
                "/complete",
                &request,
                TIMEOUT,
                "Could not complete Groupama authentication",
                Some(SidecarErrorCode::InvalidOtp),
            )
            .await;
    let _write = attempts.write_lock().await;
    if attempts.generation(member_id) != pending.generation
        || plans.removed_since(member_id, version, &binding)
        || pending.expires_at <= state.clock.now()
    {
        // An invalid code may have parked the browser again while disconnect ran.
        drop(_write);
        cancel_attempts(&state, vec![id.to_owned()]).await;
        return Err(expired().into());
    }
    let response = result.inspect_err(|e| {
        if e.code() == Some(SidecarErrorCode::InvalidOtp.as_str()) {
            attempts.put(id.to_owned(), pending);
        }
    })?;
    let session = binding.with_browser(non_blank(response.session_state, NO_SESSION)?)?;
    let stored = template()
        .replace_and_queue(&state, member_id, sign_in, session, false, |_| Ok(()))
        .await?;
    attempts.forget_member(member_id);
    Ok(AxumJson(SessionStatusResponse::of(&stored)))
}

async fn sync_now(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
) -> AppResult<(StatusCode, AxumJson<SessionStatusResponse>)> {
    consume(&state, &policies::SYNC, &ip, SYNC_LIMIT)?;
    let session = template().queue(&state, auth.member_id, false).await?;
    Ok((
        StatusCode::ACCEPTED,
        AxumJson(SessionStatusResponse::of(&session)),
    ))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    #[serde(flatten)]
    session: SessionStatusResponse,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    legacy_accounts: Vec<LegacyAccount>,
}

async fn status(State(state): State<AppState>, auth: Auth) -> AppResult<AxumJson<Status>> {
    let session = template().find(&state, auth.member_id).await?;
    let session = session
        .as_ref()
        .map_or_else(SessionStatusResponse::inactive, SessionStatusResponse::of);
    let legacy_accounts = if session.is_active {
        Vec::new()
    } else {
        legacy_accounts(&state, auth.member_id).await?
    };
    Ok(AxumJson(Status {
        session,
        legacy_accounts,
    }))
}

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    let attempts = &state.connectors.groupama_es_logins;
    let dropped = {
        let _write = attempts.write_lock().await;
        template().clear(&state, auth.member_id).await?;
        forget_attempts(&state, auth.member_id)
    };
    cancel_attempts(&state, dropped).await;
    Ok(StatusCode::NO_CONTENT)
}
