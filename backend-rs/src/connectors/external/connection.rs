//! A member's connection to an external connector: the sign-in its manifest describes, the
//! stored session and its removal. What a member types goes to the connector and nowhere else:
//! it is neither stored nor logged, and no answer or log quotes what the connector said.
//!
//! A session remembers the connector it was opened with (its URL, its name): once
//! either changes, the session is set aside and never sent to what took its place.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::manifest::{Manifest, VALUE_MAX};
use super::registry::{Declared, ManifestState};
use crate::AppState;
use crate::auth::Auth;
use crate::connectors::sidecar::keypad::{no_store, spend_token_of};
use crate::connectors::sidecar::removals::SignIn;
use crate::connectors::sidecar::session::SessionKey;
use crate::connectors::sidecar::template::error;
use crate::connectors::sidecar::{
    AuthInitResponse, SessionStatusResponse, SidecarInitiate, SidecarSession, SidecarSessionState,
    SyncError, session,
};
use crate::db::{AsDbHandle, DbHandle};
use crate::error::{AppError, AppResult, FieldErrors};
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Validate};
use crate::http::rate_limit::{Policy, policies};
use crate::ledger::members;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode};
use crate::routes::Routes;

/// A connector that is declared but cannot be used now; the administrator's list says why.
pub const UNAVAILABLE: &str = "CONNECTOR_UNAVAILABLE";
const AUTH_LIMITED: &str =
    "Too many sign-in attempts with this connector. Please wait before retrying.";
const COMPLETE_LIMITED: &str =
    "Too many second-factor attempts with this connector. Please wait before retrying.";
const INITIATE_FAILED: &str = "Could not sign in with the connector";
const COMPLETE_FAILED: &str = "Could not finish the sign-in with the connector";
const NO_SESSION: &str = "The connector opened no session";
const ATTEMPT_OVER: &str = "This sign-in is over. Start again.";
const REPLACED: &str = "Another sign-in took the place of this one";
const ALREADY_ASKED: &str = "This sign-in is already being finished";
const REMOVED_MEANWHILE: &str = "The connection was removed during the sign-in";
/// An opaque session is a few cookies or tokens: anything larger is not one.
pub(super) const SESSION_MAX: usize = 256 * 1024;
/// What a sign-in or a sign-out may answer: a session, escaped as JSON, and little else.
const SIGN_IN_MAX: usize = 2 * SESSION_MAX + 4096;
const PROCESS_ID_MAX: usize = 200;
const CODE_MAX: usize = 64;
/// A sign-in waits this long for its second factor.
const ATTEMPT_KEPT: chrono::Duration = chrono::Duration::minutes(15);
/// Left to an answer on its way once the connector's own limit has passed.
const GRACE: Duration = Duration::from_secs(5);
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(10);
/// The languages a manifest may be written in; the first is the fallback.
const LOCALES: [&str; 4] = ["en", "fr", "de", "es"];

pub fn register(routes: &mut Routes) {
    routes
        .get("/api/external-connectors", list)
        .post("/api/external-connectors/{id}/auth", sign_in)
        .post("/api/external-connectors/{id}/auth/complete", complete)
        .get("/api/external-connectors/{id}/status", status)
        .get("/api/external-connectors/{id}/logo", logo)
        .delete("/api/external-connectors/{id}/session", remove);
}

/// A sign-in waiting for its second factor. Its member is the key it is kept under: nobody else
/// can finish it. No Debug: its ids open a sign-in.
#[derive(Clone)]
struct Attempt {
    /// The id the app was given: the connector's own never leaves the backend.
    process_id: String,
    connector_process_id: String,
    /// The id of the second factor asked, among the manifest's.
    factor: String,
    /// The name the connector had: a code is not sent to what took its place.
    connector_name: String,
    turn: u64,
    expires_at: DateTime<Utc>,
    /// The sign-in as it started: a connection removed since then stays removed.
    started: SignIn,
    /// The connector is being asked to finish it: a second call would spend the same code.
    asked: bool,
}

type Waiting = HashMap<(&'static str, i64), Attempt>;

/// The member's sign-ins with a connector, counted.
#[derive(Clone, Default)]
struct Turns {
    /// The number of the last one started. One that a newer sign-in took the place of runs to
    /// its end, and then stores and asks nothing.
    last: u64,
    /// The last one when the connection was last removed.
    removed_at: u64,
    /// Held while the connector is asked to sign out: a new sign-in waits for its end.
    signing_out: Arc<tokio::sync::Mutex<()>>,
}

/// The sign-ins in progress, one per connector and member, in memory: a restart ends them.
#[derive(Default)]
pub struct Attempts {
    waiting: Mutex<Waiting>,
    turns: Mutex<HashMap<(&'static str, i64), Turns>>,
}

impl Attempts {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn turns(&self) -> MutexGuard<'_, HashMap<(&'static str, i64), Turns>> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the place of the member's sign-in in progress with this connector, if any.
    fn start(&self, connector: &'static str, member_id: i64, now: DateTime<Utc>) -> u64 {
        // First the turn: an older sign-in that comes back to wait right now is no longer the last.
        let turn = {
            let mut turns = self.turns();
            let turn = turns.entry((connector, member_id)).or_default();
            turn.last += 1;
            turn.last
        };
        self.end_up_to(connector, member_id, turn, now);
        turn
    }

    fn is_last(&self, connector: &'static str, member_id: i64, turn: u64) -> bool {
        self.of(connector, member_id).last == turn
    }

    fn of(&self, connector: &'static str, member_id: i64) -> Turns {
        let turns = self.turns();
        turns
            .get(&(connector, member_id))
            .cloned()
            .unwrap_or_default()
    }

    /// The connection is removed: the sign-in in progress, if any, is over with it.
    fn remove(&self, connector: &'static str, member_id: i64, now: DateTime<Utc>) {
        let removed_at = {
            let mut turns = self.turns();
            let turn = turns.entry((connector, member_id)).or_default();
            turn.removed_at = turn.last;
            turn.removed_at
        };
        self.end_up_to(connector, member_id, removed_at, now);
    }

    /// The member's sign-in in progress with this connector, if any, is over, unless it started
    /// after `turn`: a newer one may come to wait while an older call gets here.
    fn end_up_to(&self, connector: &'static str, member_id: i64, turn: u64, now: DateTime<Utc>) {
        let this = (connector, member_id);
        self.waiting().retain(|key, attempt| {
            attempt.expires_at > now && (*key != this || attempt.turn > turn)
        });
    }

    /// Keeps the attempt for its second factor, unless a newer sign-in took its place.
    fn wait(&self, connector: &'static str, member_id: i64, attempt: Attempt) -> bool {
        let mut waiting = self.waiting();
        let last = self.is_last(connector, member_id, attempt.turn);
        if last {
            waiting.insert((connector, member_id), attempt);
        }
        last
    }

    fn find(
        &self,
        connector: &'static str,
        member_id: i64,
        process_id: &str,
        now: DateTime<Utc>,
    ) -> Option<Attempt> {
        let waiting = self.waiting();
        waiting
            .get(&(connector, member_id))
            .filter(|attempt| attempt.process_id == process_id && attempt.expires_at > now)
            .cloned()
    }

    /// Takes the attempt to ask the connector, or gives it back: false when another call has it.
    fn ask(&self, connector: &'static str, member_id: i64, process_id: &str, asked: bool) -> bool {
        let mut waiting = self.waiting();
        let attempt = waiting.get_mut(&(connector, member_id));
        match attempt.filter(|attempt| attempt.process_id == process_id && attempt.asked != asked) {
            Some(attempt) => {
                attempt.asked = asked;
                true
            }
            None => false,
        }
    }

    fn end(&self, connector: &'static str, member_id: i64, process_id: &str) {
        let mut waiting = self.waiting();
        let attempt = waiting.get(&(connector, member_id));
        if attempt.is_some_and(|attempt| attempt.process_id == process_id) {
            waiting.remove(&(connector, member_id));
        }
    }
}

/// What the app reads of a member's connection.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    /// A connection is stored, usable or not.
    connected: bool,
    #[serde(flatten)]
    session: SessionStatusResponse,
}

impl Status {
    fn of(session: Option<&SidecarSession>) -> Self {
        Self {
            connected: session.is_some(),
            session: session.map_or_else(SessionStatusResponse::inactive, |stored| {
                SessionStatusResponse::of(stored)
            }),
        }
    }
}

fn declared<'a>(state: &'a AppState, id: &str) -> AppResult<&'a Declared> {
    let found = state.connectors.external.find(id);
    found.ok_or_else(|| AppError::NotFound("No such connector".to_owned()))
}

async fn ready(state: &AppState, connector: &Declared) -> AppResult<Arc<Manifest>> {
    let registry = &state.connectors.external;
    match registry.manifest(connector, &state.clock).await {
        ManifestState::Ready(manifest) => Ok(manifest),
        _ => Err(AppError::coded(
            StatusCode::UNPROCESSABLE_ENTITY,
            UNAVAILABLE,
            "The connector is unavailable",
        )),
    }
}

/// Whether the session was opened with the connector declared today. `name` is its manifest's,
/// when one is read: an unreachable connector is not asked, and gets no session either.
fn bound(session: &SidecarSession, connector: &Declared, name: Option<&str>) -> bool {
    session.connector_url.as_deref() == Some(connector.address())
        && name.is_none_or(|name| session.connector_name.as_deref() == Some(name))
}

/// The member's session with this connector. One opened with another connector under the same
/// id is set aside before anything reads it: kept, inactive, until the member connects again.
async fn stored(
    state: &AppState,
    connector: &Declared,
    name: Option<&str>,
    member_id: i64,
) -> AppResult<Option<SidecarSession>> {
    let key = connector.owner().key();
    let found = session::find(&state.db, key, member_id).await?;
    if found
        .as_ref()
        .is_none_or(|session| !session.active || bound(session, connector, name))
    {
        return Ok(found);
    }
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member_id).await?;
    let mut current = session::find_for_update(&mut tx, key, member_id).await?;
    // The manifest may have been read again since the caller's: a session opened under its new
    // name must not be judged by the old one.
    let latest = state
        .connectors
        .external
        .kept(connector.id, state.clock.now());
    let name = match &latest {
        Some(ManifestState::Ready(manifest)) => Some(manifest.name.as_str()),
        _ => name,
    };
    if let Some(stale) = current
        .as_mut()
        .filter(|stale| stale.active && !bound(stale, connector, name))
    {
        let now = state.clock.now();
        stale.expire(now)?;
        session::save(&mut tx, stale, now).await?;
        tracing::warn!(
            "The {} is not the one a session was opened with: set aside (member={member_id})",
            connector.owner().label()
        );
    }
    tx.commit().await?;
    Ok(current)
}

/// Runs to its end even when the request that asked is gone: a member who closed the app while
/// approving on their phone is still signed in, as the member they were when they asked.
async fn detached<T: Send + 'static>(
    work: impl Future<Output = AppResult<T>> + Send + 'static,
) -> AppResult<T> {
    tokio::spawn(work)
        .await
        .map_err(|_| AppError::internal("a connector call stopped before its end"))?
}

fn spend(
    state: &AppState,
    policy: &Policy,
    connector: &Declared,
    ip: &ClientIp,
    detail: &str,
) -> Option<Response> {
    let key = format!("{}|{}", connector.id, ip.as_java_string());
    spend_token_of(state, policy, &key, detail)
}

/// GET /api/external-connectors: the declared connectors, what the app shows of each, and the
/// member's own connection.
async fn list(State(state): State<AppState>, auth: Auth) -> AppResult<axum::Json<Vec<Value>>> {
    let registry = &state.connectors.external;
    let manifests = futures::future::join_all(
        registry
            .declared()
            .iter()
            .map(|connector| registry.manifest(connector, &state.clock)),
    )
    .await;
    let mut listed = Vec::with_capacity(manifests.len());
    for (connector, manifest) in registry.declared().iter().zip(manifests) {
        let manifest = match manifest {
            ManifestState::Ready(manifest) => Some(manifest),
            _ => None,
        };
        let name = manifest.as_deref().map(|manifest| manifest.name.as_str());
        let session = stored(&state, connector, name, auth.member_id).await?;
        let mut entry = match &manifest {
            Some(manifest) => serde_json::to_value(manifest.shown()).map_err(AppError::internal)?,
            // Not told why: only the name the connection was opened under, when there is one.
            None => match session.as_ref().and_then(|s| s.connector_name.as_deref()) {
                Some(name) => json!({ "name": name }),
                None => json!({}),
            },
        };
        entry["id"] = json!(connector.id);
        entry["status"] = json!(if manifest.is_some() {
            "READY"
        } else {
            "UNAVAILABLE"
        });
        entry["session"] =
            serde_json::to_value(Status::of(session.as_ref())).map_err(AppError::internal)?;
        listed.push(entry);
    }
    Ok(axum::Json(listed))
}

#[derive(Debug, Deserialize)]
struct LogoQuery {
    variant: Option<String>,
}

/// GET …/logo: the connector's logo, as Picsou wrote it again when it read the manifest
/// (`snapshot::logo`), for any signed-in member. Always a PNG, whatever the connector sent it
/// as. The address never changes, so a browser asks each time and the tag of the bytes
/// answers 304 until the connector changes its mark.
async fn logo(
    State(state): State<AppState>,
    _auth: Auth,
    Path(id): Path<String>,
    Query(query): Query<LogoQuery>,
    request_headers: HeaderMap,
) -> AppResult<Response> {
    let registry = &state.connectors.external;
    let Some(connector) = registry.find(&id) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let Some(stored) = registry.logo(connector, &state.clock).await else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let bytes = match (&stored.dark, query.variant.as_deref()) {
        (Some(dark), Some("dark")) => dark,
        _ => &stored.light,
    };
    let etag = format!("\"{}\"", &hex::encode(Sha256::digest(bytes))[..32]);
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    headers.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).expect("ascii header"),
    );
    let known = request_headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|candidate| candidate.trim().trim_start_matches("W/") == etag);
    if known {
        return Ok((StatusCode::NOT_MODIFIED, headers).into_response());
    }
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(crate::connectors::snapshot::logo::CONTENT_TYPE),
    );
    Ok((StatusCode::OK, headers, bytes.clone()).into_response())
}

/// GET …/status: what is stored, for any declared connector. It never calls the connector: the
/// name is compared with the manifest last read, when one is kept.
async fn status(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<String>,
) -> AppResult<axum::Json<Status>> {
    let connector = declared(&state, &id)?;
    let kept = state
        .connectors
        .external
        .kept(connector.id, state.clock.now());
    let name = match &kept {
        Some(ManifestState::Ready(manifest)) => Some(manifest.name.as_str()),
        _ => None,
    };
    let session = stored(&state, connector, name, auth.member_id).await?;
    Ok(axum::Json(Status::of(session.as_ref())))
}

/// The values of the sign-in form. Read without a strict reader: a refusal must never repeat a
/// value, and names a field only by an id the form has.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormBody {
    fields: HashMap<String, Value>,
}

impl Validate for FormBody {
    fn validate(&self, _: &mut Errors) {}
}

/// The values the manifest's form accepts, by field id; an optional field left empty is left out.
fn form_values(
    manifest: &Manifest,
    sent: &HashMap<String, Value>,
) -> AppResult<Map<String, Value>> {
    let form = &manifest.login.fields;
    let mut errors = FieldErrors::new();
    if sent
        .keys()
        .any(|id| form.iter().all(|field| field.id != *id))
    {
        errors.insert(
            "fields".to_owned(),
            "has a field the sign-in form does not".to_owned(),
        );
    }
    let mut values = Map::new();
    for field in form {
        let mut refuse = |message: String| errors.insert(format!("fields.{}", field.id), message);
        let value: &str = match sent.get(&field.id) {
            None => "",
            Some(Value::String(value)) => value,
            Some(_) => {
                refuse("must be a string".to_owned());
                continue;
            }
        };
        if value.is_empty() {
            if field.required == Some(true) {
                refuse("is required".to_owned());
            }
            continue;
        }
        let length = u32::try_from(value.chars().count()).unwrap_or(u32::MAX);
        let (min, max) = (
            field.min_length.unwrap_or(1),
            field.max_length.unwrap_or(VALUE_MAX),
        );
        let choices = field.options.as_deref().unwrap_or_default();
        if length < min || length > max {
            refuse(format!("must be {min} to {max} characters"));
        } else if !choices.is_empty() && choices.iter().all(|choice| choice.value != value) {
            refuse("must be one of the choices".to_owned());
        } else {
            values.insert(field.id.clone(), json!(value));
        }
    }
    if errors.is_empty() {
        Ok(values)
    } else {
        Err(AppError::Validation(errors))
    }
}

/// The language the connector is asked to speak to the member in (a code sent by SMS).
fn locale(headers: &HeaderMap) -> &'static str {
    let preferred = headers
        .get(http::header::ACCEPT_LANGUAGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split([',', ';', '-', '_']).next())
        .map(|tag| tag.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let known = LOCALES.into_iter().find(|locale| *locale == preferred);
    known.unwrap_or(LOCALES[0])
}

/// POST …/auth: signs in with the values of the form. A body the form refuses spends neither
/// the budget nor a call to the connector.
async fn sign_in(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<FormBody>,
) -> AppResult<Response> {
    let connector = declared(&state, &id)?;
    // Before anything is waited for, the manifest included: a removal from now on wins.
    let removals = &state.connectors.removals;
    let started = removals.sign_in(connector.owner().connection(), auth.member_id);
    let manifest = ready(&state, connector).await?;
    let fields = form_values(&manifest, &body.fields)?;
    if let Some(limited) = spend(
        &state,
        &policies::EXTERNAL_AUTH,
        connector,
        &ip,
        AUTH_LIMITED,
    ) {
        return Ok(limited);
    }
    let attempts = &state.connectors.external.attempts;
    let turn = attempts.start(connector.id, auth.member_id, state.clock.now());
    let request = json!({ "fields": fields, "locale": locale(&headers) });
    let opening = open(
        state.clone(),
        connector.clone(),
        manifest,
        request,
        auth.member_id,
        started,
        turn,
    );
    Ok(no_store(detached(opening).await?))
}

async fn open(
    state: AppState,
    connector: Declared,
    manifest: Arc<Manifest>,
    request: Value,
    member_id: i64,
    started: SignIn,
    turn: u64,
) -> AppResult<AuthInitResponse> {
    let registry = &state.connectors.external;
    // A sign-out on its way could close the very session the connector is about to answer.
    let signing_out = registry.attempts.of(connector.id, member_id).signing_out;
    drop(signing_out.lock().await);
    // What was typed is not sent for a sign-in that ended while it waited.
    if !registry.attempts.is_last(connector.id, member_id, turn) {
        return Err(replaced().into());
    }
    let removals = &state.connectors.removals;
    if removals.removed_since(started, connector.owner().connection(), member_id) {
        return Err(error(SidecarErrorCode::AuthAttemptExpired, REMOVED_MEANWHILE).into());
    }
    let client = registry.client(
        &connector,
        SidecarErrorCode::AuthAttemptExpired,
        SIGN_IN_MAX,
    );
    let timeout = Duration::from_secs(manifest.initiate_seconds().into()) + GRACE;
    let answer: SidecarInitiate = client
        .post(
            "/initiate",
            &request,
            timeout,
            INITIATE_FAILED,
            Some(SidecarErrorCode::InvalidCredentials),
        )
        .await?;
    if !answer.mfa_required {
        let session = answer.session_state;
        store(
            &state, &connector, &manifest, member_id, session, started, turn,
        )
        .await?;
        return Ok(AuthInitResponse {
            process_id: None,
            mfa_required: false,
            mfa_type: None,
        });
    }
    let asked = answer.mfa_type.as_deref();
    let factor = asked
        .and_then(|id| manifest.second_factor(id))
        .ok_or_else(|| {
            let message = "The connector asked for a second factor it does not declare";
            error(SidecarErrorCode::MfaTypeUnsupported, message)
        })?;
    let connector_process_id = answer
        .process_id
        .filter(|id| !id.trim().is_empty() && id.len() <= PROCESS_ID_MAX)
        .ok_or_else(|| error(SidecarErrorCode::InvalidData, INITIATE_FAILED))?;
    let attempt = Attempt {
        process_id: uuid::Uuid::new_v4().to_string(),
        connector_process_id,
        factor: factor.id.clone(),
        connector_name: manifest.name.clone(),
        turn,
        expires_at: state.clock.now() + ATTEMPT_KEPT,
        started,
        asked: false,
    };
    let process_id = attempt.process_id.clone();
    if !registry.attempts.wait(connector.id, member_id, attempt) {
        return Err(replaced().into());
    }
    // A removal that came while the connector answered ended the attempt before it was kept.
    if removals.removed_since(started, connector.owner().connection(), member_id) {
        registry.attempts.end(connector.id, member_id, &process_id);
        return Err(error(SidecarErrorCode::AuthAttemptExpired, REMOVED_MEANWHILE).into());
    }
    Ok(AuthInitResponse {
        process_id: Some(process_id),
        mfa_required: true,
        mfa_type: Some(factor.id.clone()),
    })
}

fn replaced() -> SyncError {
    error(SidecarErrorCode::AuthAttemptExpired, REPLACED)
}

/// Keeps the session the connector opened. One whose connection was removed meanwhile is signed
/// out: nothing would hold it any more to do so later.
async fn store(
    state: &AppState,
    connector: &Declared,
    manifest: &Manifest,
    member_id: i64,
    session_state: Option<String>,
    started: SignIn,
    turn: u64,
) -> AppResult<SidecarSession> {
    let plain = session_state
        .filter(|session| !session.trim().is_empty() && session.len() <= SESSION_MAX)
        .ok_or_else(|| error(SidecarErrorCode::InvalidData, NO_SESSION))?;
    let kept = keep(
        state,
        connector,
        manifest,
        member_id,
        plain.clone(),
        started,
        turn,
    )
    .await;
    let removals = &state.connectors.removals;
    let removed = removals.removed_since(started, connector.owner().connection(), member_id);
    if kept.is_err() && removed {
        ask_to_sign_out(state, connector, &manifest.name, &plain, member_id, turn).await;
    }
    kept
}

/// Stores the session the connector opened, bound to the connector as it is today. A removal
/// of the connection since the sign-in started wins.
async fn keep(
    state: &AppState,
    connector: &Declared,
    manifest: &Manifest,
    member_id: i64,
    plain: String,
    started: SignIn,
    turn: u64,
) -> AppResult<SidecarSession> {
    let attempts = &state.connectors.external.attempts;
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member_id).await?;
    let owner = connector.owner();
    let stored = owner
        .replace_session(state, &mut tx.as_handle(), member_id, &plain, |draft| {
            // With the member locked: a newer sign-in stores its session after this one.
            if !attempts.is_last(connector.id, member_id, turn) {
                return Err(replaced().into());
            }
            draft.connector_url = Some(connector.address().to_owned());
            draft.connector_name = Some(manifest.name.clone());
            Ok(())
        })
        .await?;
    let removals = &state.connectors.removals;
    let kept = removals
        .commit_unless_removed(tx, started, owner.connection(), member_id)
        .await?;
    if !kept {
        return Err(error(SidecarErrorCode::AuthAttemptExpired, REMOVED_MEANWHILE).into());
    }
    Ok(stored)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Complete {
    process_id: String,
    code: Option<String>,
}

impl Validate for Complete {
    fn validate(&self, _: &mut Errors) {}
}

/// POST …/auth/complete: finishes the member's sign-in in progress, with the code they were
/// sent or, for an approval in an app, by waiting for it.
async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Path(id): Path<String>,
    Json(body): Json<Complete>,
) -> AppResult<Response> {
    let connector = declared(&state, &id)?;
    let manifest = ready(&state, connector).await?;
    let over = || error(SidecarErrorCode::AuthAttemptExpired, ATTEMPT_OVER);
    let attempts = &state.connectors.external.attempts;
    let now = state.clock.now();
    let attempt = attempts
        .find(connector.id, auth.member_id, &body.process_id, now)
        .filter(|attempt| attempt.connector_name == manifest.name)
        .ok_or_else(over)?;
    let factor = manifest.second_factor(&attempt.factor).ok_or_else(over)?;
    let typed = factor.factor_type == "code";
    let length = body.code.as_ref().map(|code| code.chars().count());
    let refusal = match (typed, length) {
        (true, Some(length)) if (1..=CODE_MAX).contains(&length) => None,
        (true, _) => Some(format!("must be 1 to {CODE_MAX} characters")),
        (false, None) => None,
        (false, Some(_)) => Some("must be left out: this factor is approved in an app".to_owned()),
    };
    if let Some(message) = refusal {
        let refused = FieldErrors::from([("code".to_owned(), message)]);
        return Err(AppError::Validation(refused));
    }
    // The app may ask again after a request it lost: the first one still runs to its end.
    if !attempts.ask(connector.id, auth.member_id, &attempt.process_id, true) {
        return Err(error(SidecarErrorCode::RateLimited, ALREADY_ASKED).into());
    }
    let policy = &policies::EXTERNAL_COMPLETE;
    if let Some(limited) = spend(&state, policy, connector, &ip, COMPLETE_LIMITED) {
        attempts.ask(connector.id, auth.member_id, &attempt.process_id, false);
        return Ok(limited);
    }
    let finishing = finish(
        state.clone(),
        connector.clone(),
        manifest,
        attempt,
        body.code,
        auth.member_id,
    );
    Ok(no_store(detached(finishing).await?))
}

async fn finish(
    state: AppState,
    connector: Declared,
    manifest: Arc<Manifest>,
    attempt: Attempt,
    code: Option<String>,
    member_id: i64,
) -> AppResult<Status> {
    let registry = &state.connectors.external;
    let client = registry.client(
        &connector,
        SidecarErrorCode::AuthAttemptExpired,
        SIGN_IN_MAX,
    );
    let mut request = json!({ "processId": attempt.connector_process_id });
    if let Some(code) = code {
        request["code"] = json!(code);
    }
    let timeout = Duration::from_secs(manifest.complete_seconds().into()) + GRACE;
    let answer: Result<SidecarSessionState, SyncError> = client
        .post(
            "/complete",
            &request,
            timeout,
            COMPLETE_FAILED,
            Some(SidecarErrorCode::InvalidOtp),
        )
        .await;
    let end = || {
        registry
            .attempts
            .end(connector.id, member_id, &attempt.process_id);
    };
    let answer = match answer {
        Ok(answer) => answer,
        Err(refused) => {
            // A wrong code may be typed again, an outage tried again: the rest ends the attempt.
            if ends_attempt(&refused) {
                end();
            } else {
                let attempts = &registry.attempts;
                attempts.ask(connector.id, member_id, &attempt.process_id, false);
            }
            return Err(refused.into());
        }
    };
    let session = answer.session_state;
    let stored = store(
        &state,
        &connector,
        &manifest,
        member_id,
        session,
        attempt.started,
        attempt.turn,
    )
    .await;
    // Only now: until it is stored, a second call is told that the first is being finished.
    end();
    Ok(Status::of(Some(&stored?)))
}

/// Only a code that may be typed again, a wait to observe and an outage leave the attempt open:
/// any other refusal would only be met again.
fn ends_attempt(refused: &SyncError) -> bool {
    use SidecarErrorCode::{InternalError, InvalidOtp, RateLimited, UpstreamUnavailable};
    ![InvalidOtp, RateLimited, UpstreamUnavailable, InternalError]
        .iter()
        .any(|code| refused.code() == Some(code.as_str()))
}

/// DELETE …/session: forgets the connection, whatever the connector's state. The connector is
/// then asked to sign out when it says it can: its answer changes nothing.
async fn remove(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let connector = declared(&state, &id)?;
    detached(forget(state.clone(), connector.clone(), auth.member_id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn forget(state: AppState, connector: Declared, member_id: i64) -> AppResult<()> {
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member_id).await?;
    let existing = take_stored(&state, &mut tx.as_handle(), connector.id, member_id).await?;
    tx.commit().await?;
    if let Some(existing) = existing {
        sign_out(&state, connector.id, &existing, member_id).await;
    }
    Ok(())
}

/// Deletes the member's session with the source `id` and voids the sign-ins on their way, in a
/// transaction that holds the member's lock. The session, when there was one.
async fn take_stored(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    id: &str,
    member_id: i64,
) -> AppResult<Option<SidecarSession>> {
    let registry = &state.connectors.external;
    if let Some(connector) = registry.find(id) {
        let removals = &state.connectors.removals;
        removals
            .record(connector.owner().connection(), member_id)
            .await;
        registry
            .attempts
            .remove(connector.id, member_id, state.clock.now());
    }
    let key = SessionKey {
        bank: SidecarBank::External,
        connector_id: id,
    };
    let existing = session::find_for_update(&mut *conn, key, member_id).await?;
    if let Some(existing) = &existing {
        session::delete(&mut *conn, existing.id).await?;
    }
    Ok(existing)
}

/// Asks the connector to sign out of a session Picsou has just forgotten, when it says it can:
/// its answer changes nothing. A connector that is no longer declared, or not ready, is not asked.
async fn sign_out(state: &AppState, id: &str, existing: &SidecarSession, member_id: i64) {
    let registry = &state.connectors.external;
    let Some(connector) = registry.find(id) else {
        return;
    };
    let turn = registry.attempts.of(connector.id, member_id).removed_at;
    let Some(name) = existing.connector_name.as_deref() else {
        return;
    };
    if !bound(existing, connector, Some(name)) {
        return;
    }
    let Ok(plain) = state.crypto.decrypt(&existing.session_state) else {
        return;
    };
    ask_to_sign_out(state, connector, name, &plain, member_id, turn).await;
}

/// `name` is the connector's when the session was opened: one that took its place since, at the
/// same URL, is not sent it. Not once the member signed in again since `turn`, nor while a session is stored (a removal
/// that was rolled back): a connector may answer the same session to two sign-ins, and this
/// would close the one in use.
async fn ask_to_sign_out(
    state: &AppState,
    connector: &Declared,
    name: &str,
    plain: &str,
    member_id: i64,
    turn: u64,
) {
    let registry = &state.connectors.external;
    let ManifestState::Ready(manifest) = registry.manifest(connector, &state.clock).await else {
        return;
    };
    if !manifest.can_logout() || manifest.name != name {
        return;
    }
    // Taken before the check: a sign-in that starts after it waits for the answer.
    let signing_out = registry.attempts.of(connector.id, member_id).signing_out;
    let _held = signing_out.lock().await;
    let in_use = match session::find(&state.db, connector.owner().key(), member_id).await {
        Ok(stored) => stored.is_some(),
        Err(failed) => {
            tracing::warn!(
                "The {} is not asked to sign out (member={member_id}): {failed}",
                connector.owner().label()
            );
            return;
        }
    };
    if in_use || !registry.attempts.is_last(connector.id, member_id, turn) {
        return;
    }
    let client = registry.client(connector, SidecarErrorCode::SessionExpired, SIGN_IN_MAX);
    let request = json!({ "sessionState": plain });
    let signed_out = client.post_raw("/logout", &request, LOGOUT_TIMEOUT).await;
    if !signed_out.is_ok_and(|answer| answer.is_success()) {
        tracing::info!(
            "The {} did not sign out (member={member_id}): the connection is forgotten all the same",
            connector.owner().label()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::sidecar::removals::Removals;

    #[test]
    fn a_late_end_of_an_older_sign_in_spares_the_newer_one() {
        let attempts = Attempts::default();
        let now = DateTime::UNIX_EPOCH;
        let waiting = |turn: u64| Attempt {
            process_id: format!("process-{turn}"),
            connector_process_id: "theirs".to_owned(),
            factor: "OTP".to_owned(),
            connector_name: "My Club".to_owned(),
            turn,
            expires_at: now + ATTEMPT_KEPT,
            started: Removals::default().sign_in("my-club", 1),
            asked: false,
        };
        let older = attempts.start("my-club", 1, now);
        let newer = attempts.start("my-club", 1, now);
        assert!(!attempts.wait("my-club", 1, waiting(older)));
        assert!(attempts.wait("my-club", 1, waiting(newer)));

        attempts.end_up_to("my-club", 1, older, now);
        assert!(attempts.find("my-club", 1, "process-2", now).is_some());

        attempts.remove("my-club", 1, now);
        assert!(attempts.find("my-club", 1, "process-2", now).is_none());
    }
}
