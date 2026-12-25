//! CmesController and CmesSyncService (track T6): Crédit Mutuel Épargne Salariale login with an
//! optional second factor; the typed login is stored encrypted so an expired session can be
//! renewed unattended during a sync.
//!
//! CIC Épargne Salariale runs the same platform on its own host, with its own accounts, so the
//! login also says which of the two sites it is for ([`Site`]). The site is stored with the
//! credentials, CIC's in a shape versions before CIC cannot read ([`Credentials::to_json`]).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use crate::db::AsDbHandle;
use crate::db::DbHandle;
use async_trait::async_trait;
use axum::Json as AxumJson;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use regex::Regex;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::sidecar::flow::non_blank;
use super::sidecar::pending::{Pending, PendingLogins};
use super::sidecar::plans::{PlanData, PlanRules, PreparedPlan};
use super::sidecar::portfolio::{self, PortfolioAccount};
use super::sidecar::session;
use super::sidecar::template::error;
use super::sidecar::web::{SidecarInitiate, SidecarSessionState, consume};
use super::sidecar::{
    AuthInitResponse, JobError, JobResult, SessionStatusResponse, SidecarClient, SidecarSession,
    SidecarSyncStatus, SyncError, SyncJob, SyncStrategy, SyncTemplate,
};
use crate::AppState;
use crate::auth::Auth;
use crate::error::{AppError, AppResult};
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Validate};
use crate::http::rate_limit::policies;
use crate::ledger::accounts;
use crate::ledger::members;
use crate::ledger::model::{Account, AccountType};
use crate::ledger::providers::CMES as PROVIDER;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::routes::Routes;

const BANK: SidecarBank = SidecarBank::Cmes;
const ACCOUNT_COLOR: &str = "#8b5cf6";
const EXTERNAL_ID_PREFIX: &str = "cmes_";
const PENDING_CREDENTIALS_SECONDS: i64 = 600;
const AUTH_RATE_LIMITED: &str = "Too many Crédit Mutuel Épargne Salariale authentication attempts. Please wait before retrying.";
const SYNC_RATE_LIMITED: &str = "Too many Crédit Mutuel Épargne Salariale synchronization requests. Please wait before retrying.";
const AUTH_TIMEOUT: Duration = Duration::from_secs(45);
const VALIDATION_TIMEOUT: Duration = Duration::from_secs(150);
const POSITIONS_TIMEOUT: Duration = Duration::from_secs(120);
const RULES: PlanRules = PlanRules {
    label: "CMES",
    plan_word: "plan",
    external_id_prefix: EXTERNAL_ID_PREFIX,
    default_name: "Épargne salariale",
    fund_code_prefix: Some(crate::ledger::providers::CMES_FUND_CODE_PREFIX),
    drops_empty_merged_lines: false,
    allows_no_plan: false,
    hashes_label_fallback: false,
};

static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{4,8}$").expect("regex"));

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/cmes/auth/initiate", initiate)
        .post("/api/cmes/auth/complete", complete)
        .post("/api/cmes/sync", sync_now)
        .get("/api/cmes/status", status)
        .delete("/api/cmes/session", clear);
}

/// The site a login is for. Crédit Mutuel is the default, and is never written out: the stored
/// credentials and the sidecar bodies of a Crédit Mutuel login stay what they were before CIC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Site {
    CreditMutuel,
    Cic,
}

impl Site {
    const CIC: &'static str = "CIC";

    /// By its exact name: no case folding, no guessing. None for a name that is neither site.
    fn parse(bank: Option<&str>) -> Option<Self> {
        match bank {
            None | Some("CREDIT_MUTUEL") => Some(Self::CreditMutuel),
            Some(Self::CIC) => Some(Self::Cic),
            Some(_) => None,
        }
    }

    /// The `bank` of a sidecar body; None for Crédit Mutuel.
    fn code(self) -> Option<&'static str> {
        match self {
            Self::CreditMutuel => None,
            Self::Cic => Some(Self::CIC),
        }
    }

    /// The site of a stored session, read from its credentials: Crédit Mutuel without any, as
    /// before CIC. None when they cannot be read or name a site this version does not know: a
    /// session's state is never used before its site is known.
    fn of_session(state: &AppState, session: &SidecarSession) -> Option<Self> {
        let Some(encrypted) = session.encrypted_credentials.as_deref() else {
            return Some(Self::CreditMutuel);
        };
        let plain = state.crypto.decrypt(encrypted).ok()?;
        Self::of_stored(&serde_json::from_str::<Value>(&plain).ok()?)
    }

    /// The site of stored credentials: CIC's sit under `cic`, Crédit Mutuel's at the top. A
    /// `bank` names a site this version does not know (it never writes one).
    fn of_stored(credentials: &Value) -> Option<Self> {
        if credentials.get("bank").is_some_and(|bank| !bank.is_null()) {
            None
        } else if credentials.get(CIC_KEY).is_some() {
            Some(Self::Cic)
        } else {
            Some(Self::CreditMutuel)
        }
    }

    fn tag(self, body: &mut Map<String, Value>) {
        if let Some(code) = self.code() {
            body.insert("bank".into(), code.into());
        }
    }
}

#[derive(Debug, Deserialize)]
struct InitiateRequest {
    login: Option<String>,
    password: Option<String>,
    bank: Option<String>,
}

impl Validate for InitiateRequest {
    fn validate(&self, e: &mut Errors) {
        let (login, password) = (self.login.as_deref(), self.password.as_deref());
        e.not_blank("login", login).size("login", login, 0, 100);
        e.not_blank("password", password)
            .size("password", password, 0, 100);
        if Site::parse(self.bank.as_deref()).is_none() {
            let message = e.default_message(
                "must be CREDIT_MUTUEL or CIC",
                "doit être CREDIT_MUTUEL ou CIC",
            );
            e.add("bank", message);
        }
    }
}

/// A login as typed or as stored: the identifier, the password and the site they belong to.
struct Credentials {
    login: String,
    password: String,
    site: Site,
}

impl Credentials {
    /// What `sidecar_session.encrypted_credentials` holds, before encryption: `{login, password}`
    /// for Crédit Mutuel, as before CIC; `{"cic": {login, password}}` for CIC, so that an earlier
    /// version, which reads the top-level pair only, finds none and never sends them to Crédit
    /// Mutuel.
    fn to_json(&self) -> String {
        let mut stored = Map::new();
        stored.insert("login".into(), self.login.as_str().into());
        stored.insert("password".into(), self.password.as_str().into());
        let stored = match self.site {
            Site::CreditMutuel => stored,
            Site::Cic => Map::from_iter([(CIC_KEY.to_owned(), Value::Object(stored))]),
        };
        Value::Object(stored).to_string()
    }

    /// None when the identifier or the password is missing, or the site is not one of the two:
    /// credentials are never sent to a site they were not typed for.
    fn parse(plain: &str) -> Option<Self> {
        let node: Value = serde_json::from_str(plain).ok()?;
        let site = Site::of_stored(&node)?;
        let pair = match site {
            Site::CreditMutuel => &node,
            Site::Cic => node.get(CIC_KEY)?,
        };
        let text = |key: &str| {
            pair.get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        let (login, password) = (text("login"), text("password"));
        (!login.trim().is_empty() && !password.trim().is_empty()).then_some(Self {
            login,
            password,
            site,
        })
    }
}

/// The key CIC credentials are stored under.
const CIC_KEY: &str = "cic";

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
        e.pattern_default("code", code, &CODE, r"\d{4,8}");
    }
}

fn client(state: &AppState) -> SidecarClient {
    SidecarClient::new(state, BANK, SidecarErrorCode::AuthAttemptExpired)
}

fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, false)
}

fn logins(state: &AppState) -> &PendingLogins {
    &state.connectors.cmes_logins
}

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<InitiateRequest>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    consume(&state, &policies::CMES_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let credentials = Credentials {
        login: req.login.unwrap_or_default(),
        password: req.password.unwrap_or_default(),
        site: Site::parse(req.bank.as_deref()).unwrap_or(Site::CreditMutuel),
    };
    let response = initiate_auth(&state, &credentials, auth.member_id).await?;
    Ok(AxumJson(response))
}

async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<CompleteRequest>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    consume(&state, &policies::CMES_COMPLETE, &ip, AUTH_RATE_LIMITED)?;
    let process_id = req.process_id.unwrap_or_default();
    Ok(AxumJson(
        complete_auth(&state, &process_id, req.code, auth.member_id).await?,
    ))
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

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    let _write = logins(&state).write_lock().await;
    logins(&state).forget_member(auth.member_id);
    template().clear(&state, auth.member_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn login_body(credentials: &Credentials, previous_state: Option<&str>, unattended: bool) -> Value {
    let mut body = Map::new();
    if unattended {
        body.insert("unattended".into(), Value::Bool(true));
    }
    body.insert("login".into(), credentials.login.as_str().into());
    body.insert("password".into(), credentials.password.as_str().into());
    if let Some(previous) = previous_state.filter(|s| !s.trim().is_empty()) {
        body.insert("sessionState".into(), previous.into());
    }
    credentials.site.tag(&mut body);
    Value::Object(body)
}

async fn post_initiate(state: &AppState, body: &Value) -> Result<SidecarInitiate, SyncError> {
    client(state)
        .post(
            "/initiate",
            body,
            AUTH_TIMEOUT,
            "Could not initiate Crédit Mutuel Épargne Salariale authentication",
            Some(SidecarErrorCode::InvalidCredentials),
        )
        .await
}

async fn initiate_auth(
    state: &AppState,
    credentials: &Credentials,
    member_id: i64,
) -> AppResult<AuthInitResponse> {
    let generation = logins(state).generation(member_id);
    let previous = previous_plain_state(state, member_id, credentials.site).await;
    let result = post_initiate(state, &login_body(credentials, previous.as_deref(), false)).await?;
    if !result.mfa_required {
        let session_state = non_blank(result.session_state, "CMES did not return a session")?;
        store_session_and_queue(state, session_state, member_id, credentials, generation).await?;
    } else if let Some(process_id) = &result.process_id {
        let now = state.clock.now();
        logins(state).evict_expired(now);
        let _write = logins(state).write_lock().await;
        require_generation(state, member_id, generation)?;
        logins(state).put(
            process_id.clone(),
            Pending {
                login: credentials.login.clone(),
                password: credentials.password.clone(),
                site: credentials.site.code(),
                expires_at: now + chrono::Duration::seconds(PENDING_CREDENTIALS_SECONDS),
                member_id,
                generation,
            },
        );
    }
    Ok(AuthInitResponse {
        process_id: result.process_id,
        mfa_required: result.mfa_required,
        mfa_type: result.mfa_type,
    })
}

pub async fn complete_auth(
    state: &AppState,
    process_id: &str,
    code: Option<String>,
    member_id: i64,
) -> AppResult<SessionStatusResponse> {
    let attempt_expired = || {
        error(
            SidecarErrorCode::AuthAttemptExpired,
            "CMES authentication attempt expired",
        )
    };
    let attempt = logins(state)
        .get(process_id)
        .filter(|p| p.member_id == member_id && p.expires_at > state.clock.now())
        .ok_or_else(attempt_expired)?;
    let site = Site::parse(attempt.site).ok_or_else(attempt_expired)?;
    let mut body = Map::new();
    body.insert("processId".into(), process_id.into());
    body.insert("code".into(), code.into());
    site.tag(&mut body);
    let response: SidecarSessionState = client(state)
        .post(
            "/complete",
            &Value::Object(body),
            VALIDATION_TIMEOUT,
            "Could not complete Crédit Mutuel Épargne Salariale authentication",
            Some(SidecarErrorCode::AppValidationTimeout),
        )
        .await?;
    logins(state).remove(process_id);
    let plain_state = non_blank(response.session_state, "CMES did not return a session")?;
    let credentials = Credentials {
        login: attempt.login.clone(),
        password: attempt.password.clone(),
        site,
    };
    store_session_and_queue(
        state,
        plain_state,
        member_id,
        &credentials,
        attempt.generation,
    )
    .await
}

fn require_generation(state: &AppState, member_id: i64, generation: u64) -> Result<(), SyncError> {
    if logins(state).generation(member_id) != generation {
        return Err(error(
            SidecarErrorCode::AuthAttemptExpired,
            "The CMES connection was removed during the login",
        ));
    }
    Ok(())
}

/// The stored session, even an expired one: only its remembered-device cookie is reused. A
/// session of the other site is not replayed: its cookies mean nothing there. Nor is one whose
/// rejected password was cleared, since its site went with it.
async fn previous_plain_state(state: &AppState, member_id: i64, site: Site) -> Option<String> {
    let stored = session::find(&state.db, BANK, member_id)
        .await
        .ok()
        .flatten()
        .filter(|stored| stored.encrypted_credentials.is_some())
        .filter(|stored| Site::of_session(state, stored) == Some(site))?;
    match state.crypto.decrypt(&stored.session_state) {
        Ok(plain) => Some(plain),
        Err(_) => {
            tracing::info!("Could not reuse the previous CMES session (member={member_id})");
            None
        }
    }
}

async fn store_session_and_queue(
    state: &AppState,
    plain_state: String,
    member_id: i64,
    credentials: &Credentials,
    generation: u64,
) -> AppResult<SessionStatusResponse> {
    let job = {
        let _write = logins(state).write_lock().await;
        require_generation(state, member_id, generation)?;
        let credentials = state.crypto.encrypt(&credentials.to_json())?;
        let mut tx = state.db.begin().await?;
        let job = template()
            .insert_queued(
                state,
                &mut tx.as_handle(),
                member_id,
                plain_state,
                false,
                |session| {
                    session.encrypted_credentials = Some(credentials);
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

pub async fn queue_sync(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(SessionStatusResponse::of(
        &template().queue(state, member_id, false).await?,
    ))
}

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(template()
        .find(state, member_id)
        .await?
        .map_or_else(SessionStatusResponse::inactive, |s| {
            SessionStatusResponse::of(&s)
        }))
}

pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    template().recover_interrupted(state).await
}

/// The daily scheduler's entry (track T8).
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template().resync_reporting(state, member_id).await
}

async fn fetch_plans(
    state: &AppState,
    plain_state: &str,
    site: Site,
) -> Result<Vec<Option<PlanData>>, SyncError> {
    let mut body = Map::new();
    body.insert("sessionState".into(), plain_state.into());
    site.tag(&mut body);
    client(state)
        .post_for_list(
            "/positions",
            &Value::Object(body),
            POSITIONS_TIMEOUT,
            "Could not fetch Crédit Mutuel Épargne Salariale plans",
            SidecarErrorCode::PortfolioIncomplete,
            "Crédit Mutuel Épargne Salariale returned no complete plan",
        )
        .await
}

fn expired(message: &str) -> SyncError {
    error(SidecarErrorCode::SessionExpired, message)
}

/// The stored login replayed unattended, the renewed session written over the running one. The
/// credentials are read again here: a disconnect during the first read must not send them.
async fn reauthenticate_and_fetch(
    state: &AppState,
    job: &SyncJob,
) -> JobResult<Vec<Option<PlanData>>> {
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
        return Err(expired("CMES session expired").into());
    };
    let credentials = state
        .crypto
        .decrypt(&encrypted)
        .ok()
        .and_then(|plain| Credentials::parse(&plain))
        .ok_or_else(|| expired("CMES session expired"))?;
    let result = post_initiate(
        state,
        &login_body(&credentials, Some(&job.plain_state), true),
    )
    .await?;
    if result.mfa_required {
        tracing::info!(
            "CMES asks for a new second factor (member={}; type={})",
            job.member_id,
            result.mfa_type.as_deref().unwrap_or("null")
        );
        return Err(expired("CMES requires a new second factor").into());
    }
    let new_state = result
        .session_state
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| error(SidecarErrorCode::InvalidData, "CMES returned no session"))?;
    template().save_renewal(state, job, &new_state).await?;
    tracing::info!(
        "CMES re-logged in with stored credentials (member={})",
        job.member_id
    );
    Ok(fetch_plans(state, &new_state, credentials.site).await?)
}

/// The site the running sync's plans are read from, said by its session's credentials. A session
/// that is gone, replaced, whose credentials name an unknown site or were cleared after a rejected
/// password (the site went with them) is read from no site at all.
async fn site_of(state: &AppState, job: &SyncJob) -> JobResult<Site> {
    let current = session::find(&state.db, BANK, job.member_id)
        .await?
        .filter(|s| s.id == job.session_id)
        .filter(|s| s.active && s.sync_status == SidecarSyncStatus::Running)
        .ok_or_else(|| expired("CMES session changed"))?;
    if current.encrypted_credentials.is_none() {
        return Err(expired("CMES session has no stored credentials").into());
    }
    Ok(Site::of_session(state, &current)
        .ok_or_else(|| expired("Stored CMES credentials are unreadable"))?)
}

pub struct Strategy;

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Vec<PreparedPlan>;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Vec<PreparedPlan>> {
        let site = site_of(state, job).await?;
        let fetched = match job
            .read_snapshot(state, || fetch_plans(state, &job.plain_state, site))
            .await
        {
            Ok(fetched) => fetched,
            Err(JobError::Sync(e))
                if template().code_of(&e) == SidecarErrorCode::SessionExpired =>
            {
                reauthenticate_and_fetch(state, job).await?
            }
            Err(e) => return Err(e),
        };
        Ok(RULES.prepare(fetched)?)
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Vec<PreparedPlan>,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        if members::find_by_id(&mut *conn, job.member_id)
            .await?
            .is_none()
        {
            return Err(AppError::NotFound("Family member not found".to_owned()).into());
        }
        let imported = accounts::find_all_by_member_and_external_id_prefix(
            &mut *conn,
            job.member_id,
            EXTERNAL_ID_PREFIX,
        )
        .await?;
        let mut inherited = inherited_accounts(prepared, &imported)?;
        let deleted =
            accounts::soft_deleted_external_ids(&mut *conn, job.member_id, EXTERNAL_ID_PREFIX)
                .await?;
        // The plans a deletion under one of their legacy ids belongs to, chosen like an
        // inherited account; a deletion two plans claim alike blocks neither.
        let legacy_deleted: HashSet<&str> = deleted
            .iter()
            .filter_map(|(id, name)| match claimant(prepared, id, name) {
                Ok(Some(plan)) if !is_numbered_id(plan, id) => Some(plan.external_id.as_str()),
                _ => None,
            })
            .collect();
        // Only an account a plan actually took over is spared the close at zero: one a plan
        // matched but did not use (it has an account under its new id already, or stays
        // deleted) closes with the unlisted plans instead of keeping a stale balance.
        let mut moved: HashSet<i64> = HashSet::new();
        for plan in prepared {
            let earlier = inherited.remove(&plan.external_id);
            let earlier_id = earlier.as_ref().map(|a| a.id);
            // A deletion under the plan's own id, numbered or not, wins over an earlier legacy
            // account still live, but not over a live account under the same id with another
            // saver number. One under a legacy id counts only when nothing was inherited.
            let earlier_numbered = earlier
                .as_ref()
                .and_then(|a| a.external_account_id.as_deref())
                .is_some_and(|id| is_numbered_id(plan, id));
            let deleted_earlier = (!earlier_numbered
                && deleted.iter().any(|(id, _)| is_numbered_id(plan, id)))
                || (earlier.is_none() && legacy_deleted.contains(plan.external_id.as_str()));
            let used = upsert(
                state,
                conn,
                plan,
                earlier,
                deleted_earlier,
                job.member_id,
                synced_at,
            )
            .await?;
            if used {
                moved.extend(earlier_id);
            }
        }
        close_unlisted_plans(
            state,
            conn,
            prepared,
            &imported,
            &moved,
            job.member_id,
            synced_at,
        )
        .await
    }

    fn describe(&self, prepared: &Vec<PreparedPlan>) -> String {
        format!("plans={}", prepared.len())
    }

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

/// Accounts a plan inherits from an earlier identifier: its own id with the saver number,
/// or one of its legacy ids matched by label too. One the member keeps by hand is theirs, whatever
/// id the plan has now: the plan gets an account of its own.
fn inherited_accounts(
    prepared: &[PreparedPlan],
    imported: &[Account],
) -> Result<HashMap<String, Account>, JobError> {
    let current: HashSet<&str> = prepared.iter().map(|p| p.external_id.as_str()).collect();
    let mut inherited: HashMap<String, Account> = HashMap::new();
    for account in imported {
        let Some(external_id) = account.external_account_id.as_deref() else {
            continue;
        };
        if account.is_kept_by_hand() || current.contains(external_id) {
            continue;
        }
        let Ok(found) = claimant(prepared, external_id, &account.name) else {
            return Err(error(
                SidecarErrorCode::InvalidData,
                "Several CMES plans match one earlier account",
            )
            .into());
        };
        if let Some(plan) = found {
            let replace = inherited
                .get(&plan.external_id)
                .is_none_or(|kept| inheritance_rank(plan, account) > inheritance_rank(plan, kept));
            if replace {
                inherited.insert(plan.external_id.clone(), account.clone());
            }
        }
    }
    Ok(inherited)
}

/// Tie-breaker when two earlier accounts match the same plan: the plan's own numbered id always
/// beats a legacy id, then the most recently synced account, then a non-zero balance over a
/// zeroed one.
fn inheritance_rank(plan: &PreparedPlan, account: &Account) -> (bool, Option<DateTime<Utc>>, bool) {
    let numbered = account
        .external_account_id
        .as_deref()
        .is_some_and(|id| is_numbered_id(plan, id));
    (
        numbered,
        account.last_synced_at,
        !account.current_balance.is_zero(),
    )
}

/// The plan an earlier account (`external_id`, `name`) belongs to: the one whose own
/// numbered id it carries; else, among the plans whose legacy id and label it carries, the one
/// named exactly like it, else the one with the longest label ("PEE — X" over "PEE"). `Err`
/// when that still leaves two.
fn claimant<'a>(
    prepared: &'a [PreparedPlan],
    external_id: &str,
    name: &str,
) -> Result<Option<&'a PreparedPlan>, ()> {
    if let Some(plan) = prepared.iter().find(|p| is_numbered_id(p, external_id)) {
        return Ok(Some(plan));
    }
    let candidates: Vec<&PreparedPlan> = prepared
        .iter()
        .filter(|p| is_legacy_id(p, external_id) && carries_label(name, &p.label))
        .collect();
    if candidates.len() <= 1 {
        return Ok(candidates.first().copied());
    }
    let exact: Vec<&PreparedPlan> = candidates
        .iter()
        .copied()
        .filter(|p| p.name == name)
        .collect();
    if exact.len() == 1 {
        return Ok(Some(exact[0]));
    }
    let longest = candidates.iter().map(|p| p.label.chars().count()).max();
    let best: Vec<&PreparedPlan> = candidates
        .into_iter()
        .filter(|p| Some(p.label.chars().count()) == longest)
        .collect();
    match best.as_slice() {
        [plan] => Ok(Some(plan)),
        _ => Err(()),
    }
}

// Earlier builds put the saver number after the prefix (`cmes_<number>_<rest>`); the site no
// longer shows it, so ids are compared with it taken out.

/// `plan`'s own id as builds with the saver number wrote it. It names one label exactly, and a
/// member has one CMES login, so it needs no name check: the name carries the employer, read
/// from another page since the number went away.
fn is_numbered_id(plan: &PreparedPlan, external_id: &str) -> bool {
    without_saver_number(external_id) == without_saver_number(&plan.external_id)
}

/// One of the ids builds before the digest could have given `plan`. Another plan of its family
/// may have held it, so it counts only with the plan's label (`carries_label`). Those builds cut
/// the id, number included, at 100 characters: such an id is compared as a prefix.
fn is_legacy_id(plan: &PreparedPlan, external_id: &str) -> bool {
    let id = without_saver_number(external_id);
    let cut = external_id.chars().count() >= 100;
    plan.legacy_external_ids.iter().any(|legacy| {
        let legacy = without_saver_number(legacy);
        legacy == id || (cut && legacy.starts_with(&id))
    })
}

/// Whether an account name carries the plan's `label`: the label alone or "<label> —
/// <employer>". The label tells the plans of a family apart; the employer now comes from
/// another page and may be worded otherwise, or be missing. Names were cut at 100 UTF-16
/// units, which can fall inside the label or the separator.
fn carries_label(name: &str, label: &str) -> bool {
    let with_employer = format!("{label} — ");
    if name == label || name.starts_with(&with_employer) {
        return true;
    }
    // 99 when the cut stopped before a character of two units.
    name.encode_utf16().count() >= 99 && with_employer.starts_with(name)
}

/// The saver number may hold `_` (earlier builds kept it); what follows it never does (a
/// kind, a slug or a digest), so the number runs to the last `_`.
fn without_saver_number(external_id: &str) -> String {
    static NUMBERED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^cmes_.+_([^_]+)$").expect("static regex"));
    match NUMBERED.captures(external_id) {
        Some(cap) => format!("cmes_{}", &cap[1]),
        None => external_id.to_owned(),
    }
}

async fn upsert(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    plan: &PreparedPlan,
    inherited: Option<Account>,
    deleted_earlier: bool,
    member_id: i64,
    synced_at: DateTime<Utc>,
) -> JobResult<bool> {
    let data = PortfolioAccount {
        external_id: &plan.external_id,
        name: &plan.name,
        account_type: AccountType::EmployeeSavings,
        provider: PROVIDER,
        color: ACCOUNT_COLOR,
        balance_eur: plan.balance_eur,
        cash_balance: None,
        invested_eur: plan.invested_amount_eur,
    };
    let existing =
        accounts::find_by_external_id_and_member(&mut *conn, &plan.external_id, member_id).await?;
    // `deleted_earlier`: the plan was deleted under one of its earlier ids (see `commit`).
    if existing.is_none()
        && (deleted_earlier
            || accounts::exists_soft_deleted_by_external_id(
                &mut *conn,
                &plan.external_id,
                member_id,
            )
            .await?)
    {
        tracing::info!("CMES skipped a soft-deleted account (member={member_id})");
        return Ok(false);
    }
    if existing
        .as_ref()
        .is_some_and(|account| accounts::kept_by_hand(account, PROVIDER))
    {
        return Ok(false);
    }
    let used_inherited = existing.is_none() && inherited.is_some();
    let saved = match existing.or(inherited) {
        Some(account) => portfolio::refresh(state, conn, account, &data, synced_at).await?,
        None => portfolio::create(state, conn, member_id, &data, synced_at).await?,
    };
    portfolio::replace_holdings(
        state,
        conn,
        saved.id,
        &plan.holdings(synced_at),
        plan.balance_eur,
        plan.invested_amount_eur,
    )
    .await?;
    Ok(used_inherited)
}

/// A plan CMES stopped listing is closed at zero rather than left at its last balance.
async fn close_unlisted_plans(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    prepared: &[PreparedPlan],
    imported: &[Account],
    moved: &HashSet<i64>,
    member_id: i64,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    let listed: HashSet<&str> = prepared.iter().map(|p| p.external_id.as_str()).collect();
    for account in imported {
        let Some(external_id) = account.external_account_id.as_deref() else {
            continue;
        };
        if account.is_manual
            || listed.contains(external_id)
            || moved.contains(&account.id)
            || account.current_balance.is_zero()
        {
            continue;
        }
        tracing::info!(
            "CMES no longer lists an imported plan, closing it at zero (member={member_id}; account={})",
            account.id
        );
        let mut closed = account.clone();
        closed.current_balance = Decimal::ZERO;
        closed.cash_balance = None;
        closed.last_synced_at = Some(synced_at);
        let saved = accounts::update(&mut *conn, &closed, state.clock.now()).await?;
        portfolio::replace_holdings(state, conn, saved.id, &[], Decimal::ZERO, Decimal::ZERO)
            .await?;
    }
    Ok(())
}
