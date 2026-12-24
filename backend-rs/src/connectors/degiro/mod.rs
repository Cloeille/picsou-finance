//! DegiroController and DegiroSyncService (track T6): login with an optional TOTP code, then a
//! synchronous portfolio import. The DEGIRO sidecar does not speak the detail-code contract, so
//! every failure is a SyncException with a fixed message and no code.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;
use std::time::Duration;

use crate::db::AsDbHandle;
use crate::db::DbHandle;
use axum::Json as AxumJson;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use http::Method;
use regex::Regex;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::sidecar::client::CallError;
use super::sidecar::removals::SignIn;
use super::sidecar::web::consume;
use super::sidecar::{SidecarHttp, SyncError};
use crate::AppState;
use crate::auth::Auth;
use crate::db::{self, DbExec, DbFromRow};
use crate::error::{AppError, AppResult};
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Validate};
use crate::http::rate_limit::policies;
use crate::ledger::accounts::{self, NewAccount};
use crate::ledger::decimal::HALF_UP;
use crate::ledger::holding_dedup::{HoldingAgg, vwap_merge};
use crate::ledger::model::{Account, AccountType, HoldingDraft, normalize_isin};
use crate::ledger::prices::PriceNeeds;
use crate::ledger::sidecar::{SourceSyncResult, SyncStatus};
use crate::ledger::valuation::{self, SnapshotContext};
use crate::ledger::{holdings, members};
use crate::routes::Routes;

const EXTERNAL_ACCOUNT_ID: &str = "degiro-portfolio";
const PROVIDER: &str = "DEGIRO";
const COLOR: &str = "#f97316";
const SIDECAR_TIMEOUT: Duration = Duration::from_secs(30);
const NO_RESPONSE: &str = "No response from the DEGIRO service. Please try again later.";
const EXPIRED: &str = "Your DEGIRO session has expired. Please reconnect from the DEGIRO page.";
const RATE_LIMITED: &str = "Too many DEGIRO authentication attempts. Please wait before retrying.";

static SIX_DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{6}$").expect("regex"));

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/degiro/auth/initiate", initiate)
        .post("/api/degiro/auth/complete", complete)
        .post("/api/degiro/sync", sync_now)
        .get("/api/degiro/status", status)
        .delete("/api/degiro/session", clear);
}

#[derive(Debug, Deserialize)]
struct InitiateRequest {
    username: Option<String>,
    password: Option<String>,
}

impl Validate for InitiateRequest {
    fn validate(&self, e: &mut Errors) {
        let (username, password) = (self.username.as_deref(), self.password.as_deref());
        e.not_blank("username", username)
            .size("username", username, 0, 100);
        e.not_blank("password", password)
            .size("password", password, 0, 100);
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
            .pattern_default("code", code, &SIX_DIGITS, r"\d{6}");
    }
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthInitResponse {
    process_id: Option<String>,
    totp_required: bool,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatusResponse {
    is_active: bool,
    status: Option<String>,
    last_synced_at: Option<DateTime<Utc>>,
}

#[derive(DbFromRow)]
struct DegiroSession {
    session_blob: String,
    status: String,
    last_synced_at: Option<DateTime<Utc>>,
}

async fn find_session<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> sqlx::Result<Option<DegiroSession>> {
    db::query_as(
        "SELECT session_blob, status, last_synced_at FROM degiro_session WHERE member_id = $1",
    )
    .bind(member_id)
    .fetch_optional(db)
    .await
}

enum ImportOutcome {
    Success,
    FirstImportFailed,
    Expired,
}

// A member can reconnect or disconnect while the portfolio is in flight. The encrypted
// blob changes at each login. Only the active session that started the read may finish it.
async fn record_outcome<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    encrypted: &str,
    outcome: ImportOutcome,
    now: DateTime<Utc>,
) -> sqlx::Result<bool> {
    let (status, error, synced_at) = match outcome {
        ImportOutcome::Success => ("ACTIVE", None, Some(now)),
        ImportOutcome::FirstImportFailed => ("ACTIVE", Some("FIRST_IMPORT_FAILED"), None),
        ImportOutcome::Expired => ("REAUTH_REQUIRED", Some("SESSION_EXPIRED"), None),
    };
    Ok(db::query(
        "UPDATE degiro_session SET status = $2, last_error = $3, \
         last_synced_at = COALESCE($4, last_synced_at), updated_at = $5 \
         WHERE member_id = $1 AND session_blob = $6 AND status = 'ACTIVE'",
    )
    .bind(member_id)
    .bind(status)
    .bind(error)
    .bind(synced_at)
    .bind(now)
    .bind(encrypted)
    .execute(db)
    .await?
    .rows_affected()
        == 1)
}

fn sidecar(state: &AppState) -> SidecarHttp {
    SidecarHttp::new(state, "degiro-auth", "DEGIRO")
}

/// The failure a DEGIRO call ends with: `rejected` for an error status, unless `on_401` says
/// what a 401 means.
enum Failure {
    Sync(SyncError),
    SessionExpired,
}

impl From<Failure> for AppError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Sync(e) => e.into(),
            Failure::SessionExpired => SyncError::uncoded(EXPIRED).into(),
        }
    }
}

async fn call(
    state: &AppState,
    path: &str,
    body: &Value,
    rejected: &str,
    expires_on_401: bool,
) -> Result<Value, Failure> {
    let response = match sidecar(state)
        .send(Method::POST, path, Some(body), SIDECAR_TIMEOUT)
        .await
    {
        Ok(response) => response,
        Err(CallError::Unauthorized(e)) => return Err(Failure::Sync(e)),
        Err(_) => return Err(Failure::Sync(SyncError::uncoded(NO_RESPONSE))),
    };
    if !response.is_success() {
        if expires_on_401 && response.status == StatusCode::UNAUTHORIZED {
            return Err(Failure::SessionExpired);
        }
        tracing::error!("degiro-auth {path} failed ({})", response.status.as_u16());
        return Err(Failure::Sync(SyncError::uncoded(rejected)));
    }
    match response.json::<Value>() {
        Ok(value) if !value.is_null() => Ok(value),
        Ok(_) => Err(Failure::Sync(SyncError::uncoded(NO_RESPONSE))),
        Err(_) => Err(Failure::Sync(SyncError::uncoded(rejected))),
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<InitiateRequest>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    let sign_in = state.connectors.removals.sign_in(PROVIDER, auth.member_id);
    consume(&state, &policies::DEGIRO_AUTH, &ip, RATE_LIMITED)?;
    let response = call(
        &state,
        "/initiate",
        &json!({ "username": req.username, "password": req.password }),
        "DEGIRO authentication failed. Please check your credentials and try again.",
        false,
    )
    .await?;
    let process_id = text(&response, "processId").ok_or_else(|| {
        SyncError::uncoded("DEGIRO did not return a valid session. Please try again.")
    })?;
    if !response
        .get("totpRequired")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let blob = text(&response, "sessionBlob").ok_or_else(|| {
            SyncError::uncoded("DEGIRO authentication did not complete. Please try again.")
        })?;
        store_session_and_sync(&state, &blob, auth.member_id, sign_in).await?;
        return Ok(AxumJson(AuthInitResponse {
            process_id: None,
            totp_required: false,
        }));
    }
    let removals = &state.connectors.removals;
    removals.wait_for_code(PROVIDER, auth.member_id, &process_id, sign_in);
    Ok(AxumJson(AuthInitResponse {
        process_id: Some(process_id),
        totp_required: true,
    }))
}

async fn complete(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<CompleteRequest>,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    let process_id = req.process_id.as_deref().unwrap_or_default();
    let removals = &state.connectors.removals;
    let sign_in = removals.resume(PROVIDER, auth.member_id, process_id);
    consume(&state, &policies::DEGIRO_AUTH, &ip, RATE_LIMITED)?;
    let response = call(
        &state,
        "/complete",
        &json!({ "processId": req.process_id, "code": req.code }),
        "The verification code is invalid or has expired. Please request a new one.",
        false,
    )
    .await?;
    let blob = text(&response, "sessionBlob").ok_or_else(|| {
        SyncError::uncoded("DEGIRO verification did not complete. Please try again.")
    })?;
    Ok(AxumJson(
        store_session_and_sync(&state, &blob, auth.member_id, sign_in).await?,
    ))
}

async fn sync_now(State(state): State<AppState>, auth: Auth) -> AppResult<AxumJson<Value>> {
    Ok(AxumJson(sync(&state, auth.member_id).await?))
}

async fn status(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<AxumJson<SessionStatusResponse>> {
    Ok(AxumJson(get_status(&state, auth.member_id).await?))
}

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    remove_session(&state, &mut tx, auth.member_id).await?;
    tx.commit().await?;
    tracing::info!("DEGIRO session cleared for member {}", auth.member_id);
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes the session and voids the logins in flight. Whether there was a session to delete.
pub async fn remove_session(
    state: &AppState,
    db: impl DbExec<'_>,
    member_id: i64,
) -> AppResult<bool> {
    state.connectors.removals.record(PROVIDER, member_id).await;
    let deleted = db::query("DELETE FROM degiro_session WHERE member_id = $1")
        .bind(member_id)
        .execute(db)
        .await?;
    Ok(deleted.rows_affected() > 0)
}

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(match find_session(&state.db, member_id).await? {
        None => SessionStatusResponse {
            is_active: false,
            status: None,
            last_synced_at: None,
        },
        Some(session) => SessionStatusResponse {
            is_active: session.status == "ACTIVE",
            status: Some(session.status),
            last_synced_at: session.last_synced_at,
        },
    })
}

/// Stores the session, then imports at once; a failed first import still leaves it stored. A
/// connection removed since the login started stays removed.
async fn store_session_and_sync(
    state: &AppState,
    plain_blob: &str,
    member_id: i64,
    sign_in: SignIn,
) -> AppResult<SessionStatusResponse> {
    let now = state.clock.now();
    let encrypted = state.crypto.encrypt(plain_blob)?;
    {
        let mut tx = state.db.begin().await?;
        if members::find_by_id(&mut tx, member_id).await?.is_none() {
            return Err(AppError::NotFound("Family member not found".to_owned()));
        }
        db::query(
            "INSERT INTO degiro_session (member_id, session_blob, status, last_error, created_at, updated_at) \
             VALUES ($1, $2, 'ACTIVE', NULL, $3, $3) ON CONFLICT (member_id) DO UPDATE SET \
             session_blob = EXCLUDED.session_blob, status = 'ACTIVE', last_error = NULL, updated_at = EXCLUDED.updated_at",
        )
        .bind(member_id)
        .bind(&encrypted)
        .bind(now)
        .execute(&mut tx)
        .await?;
        let removals = &state.connectors.removals;
        let _storing = removals.storing().await;
        if removals.removed_since(sign_in, PROVIDER, member_id) {
            let removed = "The DEGIRO connection was removed during the login";
            return Err(SyncError::uncoded(removed).into());
        }
        tx.commit().await?;
    }
    tracing::info!("DEGIRO session stored for member {member_id}");

    // Run sidecar portfolio fetch, FX prefetch, and ISIN resolution completely outside any DB
    // transaction so SQLite's writer_gate is never held across external HTTP calls.
    match fetch_portfolio(state, plain_blob).await {
        Ok(data) => {
            let resolved = match resolve_portfolio(state, &data, member_id).await {
                Ok(resolved) => resolved,
                Err(error) => {
                    // Keep the session (the login worked), record why no account appeared (a
                    // missing FX rate, an unidentified position currency) and answer with that
                    // error, so the panel shows it instead of a silent "connected".
                    if let AppError::Status { detail, .. } = &error {
                        tracing::warn!(
                            "DEGIRO initial sync after auth failed for member {member_id}: {detail}"
                        );
                        // last_error holds a code (VARCHAR(40)), not the message: the answer
                        // carries the detail.
                        record_outcome(
                            &state.db,
                            member_id,
                            &encrypted,
                            ImportOutcome::FirstImportFailed,
                            state.clock.now(),
                        )
                        .await?;
                    }
                    return Err(error);
                }
            };
            commit_portfolio(state, member_id, &encrypted, &resolved).await?;
        }
        Err(Failure::SessionExpired) => {
            record_outcome(
                &state.db,
                member_id,
                &encrypted,
                ImportOutcome::Expired,
                state.clock.now(),
            )
            .await?;
        }
        Err(Failure::Sync(e)) => {
            tracing::warn!(
                "DEGIRO initial sync after auth failed for member {member_id}: {}",
                e.message
            );
        }
    }
    get_status(state, member_id).await
}

async fn commit_portfolio(
    state: &AppState,
    member_id: i64,
    encrypted: &str,
    resolved: &ResolvedPortfolio,
) -> AppResult<Option<Account>> {
    // Claim the same session row before writing holdings. Both changes roll back together.
    let mut tx = state.db.begin().await?;
    if !record_outcome(
        &mut tx,
        member_id,
        encrypted,
        ImportOutcome::Success,
        state.clock.now(),
    )
    .await?
    {
        return Ok(None);
    }
    let account = upsert_account(state, &mut tx.as_handle(), resolved, member_id).await?;
    tx.commit().await?;
    Ok(Some(account))
}

enum Refresh {
    Imported(Box<Account>),
    Expired,
    Superseded,
}

async fn refresh(state: &AppState, member_id: i64, stored: DegiroSession) -> AppResult<Refresh> {
    let encrypted = &stored.session_blob;
    let plain = state.crypto.decrypt(encrypted)?;
    match fetch_portfolio(state, &plain).await {
        Ok(data) => {
            let resolved = resolve_portfolio(state, &data, member_id).await?;
            match commit_portfolio(state, member_id, encrypted, &resolved).await? {
                Some(account) => Ok(Refresh::Imported(Box::new(account))),
                None => Ok(Refresh::Superseded),
            }
        }
        Err(Failure::SessionExpired) => {
            if record_outcome(
                &state.db,
                member_id,
                encrypted,
                ImportOutcome::Expired,
                state.clock.now(),
            )
            .await?
            {
                Ok(Refresh::Expired)
            } else {
                Ok(Refresh::Superseded)
            }
        }
        Err(e) => Err(e.into()),
    }
}

pub async fn sync(state: &AppState, member_id: i64) -> AppResult<Value> {
    let stored = find_session(&state.db, member_id).await?.ok_or_else(|| {
        SyncError::uncoded("No DEGIRO session. Please connect from the DEGIRO page.")
    })?;
    if stored.status == "REAUTH_REQUIRED" {
        return Err(SyncError::uncoded(EXPIRED).into());
    }
    match refresh(state, member_id, stored).await? {
        Refresh::Imported(account) => {
            state
                .connectors
                .seams
                .accounts
                .to_response(state, &account)
                .await
        }
        Refresh::Expired => Err(Failure::SessionExpired.into()),
        Refresh::Superseded => {
            Err(SyncError::uncoded("The DEGIRO session changed during sync.").into())
        }
    }
}

/// Read the saved portfolio session once. Only an interactive login can replace it.
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    let result = |status, message: &str| SourceSyncResult {
        source: "degiro".to_owned(),
        status,
        message: message.to_owned(),
    };
    let stored = match find_session(&state.db, member_id).await {
        Ok(None) => return result(SyncStatus::SkippedNotConnected, "No session"),
        Ok(Some(s)) if s.status == "REAUTH_REQUIRED" => {
            return result(SyncStatus::NeedsReauth, "SESSION_EXPIRED");
        }
        Ok(Some(s)) if s.status != "ACTIVE" => {
            return result(SyncStatus::SkippedNotConnected, "Session not active");
        }
        Ok(Some(s)) => s,
        Err(_) => return result(SyncStatus::Failed, "Unexpected sync error"),
    };
    match refresh(state, member_id, stored).await {
        Ok(Refresh::Imported(_)) => result(SyncStatus::Synced, ""),
        Ok(Refresh::Expired) => result(SyncStatus::NeedsReauth, "SESSION_EXPIRED"),
        Ok(Refresh::Superseded) => result(SyncStatus::Skipped, "Session changed during sync"),
        Err(_) => result(SyncStatus::Failed, "Unexpected sync error"),
    }
}

struct CashBalance {
    currency: String,
    amount: Decimal,
}

struct Position {
    isin: Option<String>,
    symbol: String,
    name: String,
    currency: Option<String>,
    quantity: Decimal,
    buying_price: Option<Decimal>,
    current_price: Option<Decimal>,
}

struct Portfolio {
    cash_balances: Vec<CashBalance>,
    positions: Vec<Position>,
}

/// Normalizes a DEGIRO currency tag while preserving the case-sensitive `GBp` pence marker.
fn normalize_currency(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "GBp" {
        "GBp".to_owned()
    } else {
        trimmed.to_ascii_uppercase()
    }
}

/// Returns the ISO currency to look up an FX rate for and whether amounts are in pence
/// (`GBp` / `GBX` -> `GBP / 100`, matching `wealth/dividends/receipt.rs`).
fn fx_currency(currency: &str) -> (&str, bool) {
    if currency == "GBp" || currency.eq_ignore_ascii_case("GBX") {
        ("GBP", true)
    } else {
        (currency, false)
    }
}

fn missing_fx_error(currency: &str) -> AppError {
    SyncError::uncoded(format!(
        "Could not fetch the EUR exchange rate for {currency}. Please try again later."
    ))
    .into()
}

fn overflow_error() -> AppError {
    SyncError::uncoded("DEGIRO portfolio amount overflows a decimal.").into()
}

fn convert_to_eur(
    amount: Decimal,
    currency: &str,
    rates: &HashMap<String, Decimal>,
) -> AppResult<Decimal> {
    if amount.is_zero() {
        return Ok(Decimal::ZERO);
    }
    let norm = normalize_currency(currency);
    if norm == "EUR" {
        return Ok(amount);
    }
    let (fx_ccy, pence) = fx_currency(&norm);
    let rate = rates
        .get(fx_ccy)
        .copied()
        .ok_or_else(|| missing_fx_error(fx_ccy))?;
    let major = if pence {
        amount
            .checked_div(Decimal::ONE_HUNDRED)
            .ok_or_else(overflow_error)?
    } else {
        amount
    };
    major
        .checked_mul(rate)
        .map(|v| v.round_dp_with_strategy(8, HALF_UP))
        .ok_or_else(overflow_error)
}

/// Jackson's JsonNode.decimalValue(): a number as is, anything else zero.
fn decimal(node: Option<&Value>) -> Decimal {
    node.filter(|v| v.is_number())
        .and_then(|v| {
            v.to_string()
                .parse::<Decimal>()
                .ok()
                .or_else(|| Decimal::from_scientific(&v.to_string()).ok())
        })
        .unwrap_or(Decimal::ZERO)
}

async fn fetch_portfolio(state: &AppState, blob: &str) -> Result<Portfolio, Failure> {
    let response = call(
        state,
        "/portfolio",
        &json!({ "sessionBlob": blob }),
        "Could not fetch your DEGIRO portfolio. Please try again later.",
        true,
    )
    .await?;
    let as_text = |p: &Value, key: &str| match p.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    let positions = response
        .get("positions")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|p| Position {
                    isin: Some(as_text(p, "isin")).filter(|s| !s.trim().is_empty()),
                    symbol: as_text(p, "symbol"),
                    name: as_text(p, "name"),
                    currency: Some(normalize_currency(&as_text(p, "currency")))
                        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("NULL")),
                    quantity: decimal(p.get("quantity")),
                    buying_price: Some(decimal(p.get("buyingPrice"))),
                    current_price: Some(decimal(p.get("currentPrice"))),
                })
                .collect()
        })
        .unwrap_or_default();
    let cash_balances = match response.get("cashBalances").and_then(Value::as_array) {
        Some(list) => list
            .iter()
            .filter_map(|entry| {
                let currency = normalize_currency(&as_text(entry, "currency"));
                if currency.is_empty() || currency.eq_ignore_ascii_case("NULL") {
                    return None;
                }
                let amount = decimal(entry.get("amount"));
                if amount.is_zero() {
                    return None;
                }
                Some(CashBalance { currency, amount })
            })
            .collect(),
        None => {
            let cash_eur = decimal(response.get("cashEur"));
            if cash_eur.is_zero() {
                Vec::new()
            } else {
                vec![CashBalance {
                    currency: "EUR".to_owned(),
                    amount: cash_eur,
                }]
            }
        }
    };
    Ok(Portfolio {
        cash_balances,
        positions,
    })
}

struct ResolvedPortfolio {
    cash_eur: Decimal,
    total: Decimal,
    deduped: HashMap<String, HoldingAgg>,
    isin_by_ticker: HashMap<String, String>,
    provider_values: HashMap<String, Option<Decimal>>,
}

async fn resolve_portfolio(
    state: &AppState,
    data: &Portfolio,
    member_id: i64,
) -> AppResult<ResolvedPortfolio> {
    let today = state.clock.today();
    let active_positions: Vec<&Position> = data
        .positions
        .iter()
        .filter(|p| !p.quantity.is_zero())
        .collect();

    let mut fx_currencies: BTreeSet<String> = BTreeSet::new();
    let mut collect_fx = |currency: &str| {
        let (fx_ccy, _) = fx_currency(currency);
        if !fx_ccy.eq_ignore_ascii_case("EUR") {
            fx_currencies.insert(fx_ccy.to_owned());
        }
    };
    for pocket in data.cash_balances.iter().filter(|p| !p.amount.is_zero()) {
        collect_fx(&pocket.currency);
    }
    for p in &active_positions {
        if let Some(currency) = p.currency.as_deref() {
            collect_fx(currency);
        }
    }

    // Prefetch every needed FX rate outside any DB transaction, and fail the account sync rather
    // than writing unconverted foreign-currency amounts as EUR when a rate is missing.
    let mut rates: HashMap<String, Decimal> = HashMap::new();
    if !fx_currencies.is_empty() {
        let mut fx_needs = PriceNeeds::default();
        for currency in &fx_currencies {
            fx_needs.currency(currency);
        }
        state.ledger.prices.prefetch(&fx_needs, today).await;
        for currency in fx_currencies {
            let Some(rate) = state
                .ledger
                .prices
                .fx_rate_eur(&currency)
                .await
                .filter(|r| *r > Decimal::ZERO)
            else {
                tracing::warn!(
                    "DEGIRO: missing EUR FX rate for {currency}; aborting sync for member {member_id}"
                );
                return Err(missing_fx_error(&currency));
            };
            rates.insert(currency, rate);
        }
    }

    let mut cash_eur = Decimal::ZERO;
    for pocket in &data.cash_balances {
        let converted = convert_to_eur(pocket.amount, &pocket.currency, &rates)?;
        cash_eur = cash_eur.checked_add(converted).ok_or_else(overflow_error)?;
    }

    let mut deduped: HashMap<String, HoldingAgg> = HashMap::new();
    let mut isin_by_ticker: HashMap<String, String> = HashMap::new();
    // Each leg's own quantity x currentPrice (already EUR), summed per ticker before vwap_merge so
    // the stored provider value never depends on payload order. A leg with no positive price leaves
    // the merged line's provider value unknown (None).
    let mut provider_values: HashMap<String, Option<Decimal>> = HashMap::new();
    let mut leg_totals: HashMap<String, Decimal> = HashMap::new();
    for p in active_positions {
        let currency = p.currency.as_deref().unwrap_or("EUR");
        let buying_price = p
            .buying_price
            .map(|price| convert_to_eur(price, currency, &rates))
            .transpose()?;
        let current_price = p
            .current_price
            .map(|price| convert_to_eur(price, currency, &rates))
            .transpose()?;
        let (ticker, name) = state
            .connectors
            .seams
            .isin
            .resolve_isin_or_symbol(p.isin.as_deref(), Some(&p.symbol), Some(&p.name))
            .await;
        let leg_value = current_price
            .filter(|price| *price > Decimal::ZERO)
            .map(|price| {
                p.quantity
                    .checked_mul(price)
                    .map(|v| v.round_dp_with_strategy(8, HALF_UP))
                    .ok_or_else(overflow_error)
            })
            .transpose()?;
        let next = HoldingAgg {
            quantity: p.quantity,
            average_buy_in: buying_price,
            current_price,
            name,
        };
        let ticker = ticker.unwrap_or_default();
        if let Some(isin) = normalize_isin(p.isin.as_deref()) {
            isin_by_ticker.entry(ticker.clone()).or_insert(isin);
        }
        match provider_values.entry(ticker.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(leg_value);
            }
            Entry::Occupied(mut entry) => {
                *entry.get_mut() = match (*entry.get(), leg_value) {
                    (Some(sum), Some(value)) => {
                        Some(sum.checked_add(value).ok_or_else(overflow_error)?)
                    }
                    _ => None,
                };
            }
        }
        let leg_total = leg_value.unwrap_or(Decimal::ZERO);
        let prev_total = leg_totals.get(&ticker).copied().unwrap_or(Decimal::ZERO);
        leg_totals.insert(
            ticker.clone(),
            prev_total
                .checked_add(leg_total)
                .ok_or_else(overflow_error)?,
        );
        let merged = match deduped.get(&ticker) {
            Some(prev) => vwap_merge(prev, &next),
            None => next,
        };
        deduped.insert(ticker, merged);
    }

    let mut positions_value = Decimal::ZERO;
    for (ticker, _) in deduped.iter().filter(|(_, agg)| !agg.quantity.is_zero()) {
        let line_value = leg_totals.get(ticker).copied().unwrap_or(Decimal::ZERO);
        positions_value = positions_value
            .checked_add(line_value)
            .ok_or_else(overflow_error)?;
    }
    let total = cash_eur
        .checked_add(positions_value)
        .ok_or_else(overflow_error)?;

    // The snapshot written with this portfolio values its holdings through the price seam:
    // asked here, outside any transaction, so the write finds the quotes in memory. The account
    // as stored too, with a ticker or a currency the member may have set.
    let mut needs =
        valuation::needs_of_external(&mut state.db.pool_handle(), member_id, EXTERNAL_ACCOUNT_ID)
            .await?;
    needs.account(AccountType::CompteTitres, "EUR", None, [""; 0]);
    for (ticker, _) in deduped.iter().filter(|(_, agg)| !agg.quantity.is_zero()) {
        needs.line(
            AccountType::CompteTitres,
            ticker,
            isin_by_ticker.get(ticker).map(String::as_str),
        );
    }
    state.ledger.prices.prefetch(&needs, today).await;
    Ok(ResolvedPortfolio {
        cash_eur,
        total,
        deduped,
        isin_by_ticker,
        provider_values,
    })
}

async fn upsert_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    data: &ResolvedPortfolio,
    member_id: i64,
) -> AppResult<crate::ledger::model::Account> {
    let total = data.total;
    let now = state.clock.now();
    let account =
        match accounts::find_by_external_id_and_member(&mut *conn, EXTERNAL_ACCOUNT_ID, member_id)
            .await?
        {
            Some(account) if accounts::kept_by_hand(&account, PROVIDER) => return Ok(account),
            Some(mut account) => {
                account.current_balance = total;
                account.cash_balance = Some(data.cash_eur);
                account.last_synced_at = Some(now);
                accounts::update(&mut *conn, &account, now).await?
            }
            None => {
                if members::find_by_id(&mut *conn, member_id).await?.is_none() {
                    return Err(AppError::NotFound("Family member not found".to_owned()));
                }
                let mut draft = NewAccount::new(member_id, "DEGIRO", AccountType::CompteTitres);
                draft.provider = Some(PROVIDER.to_owned());
                draft.current_balance = total;
                draft.cash_balance = Some(data.cash_eur);
                draft.last_synced_at = Some(now);
                draft.external_account_id = Some(EXTERNAL_ACCOUNT_ID.to_owned());
                draft.is_manual = false;
                draft.color = COLOR.to_owned();
                accounts::insert(&mut *conn, &draft, now).await?
            }
        };
    let drafts: Vec<HoldingDraft> = data
        .deduped
        .iter()
        .filter(|(_, agg)| !agg.quantity.is_zero())
        .map(|(ticker, agg)| HoldingDraft {
            ticker: ticker.clone(),
            isin: data.isin_by_ticker.get(ticker).cloned(),
            name: agg.name.clone(),
            quantity: agg.quantity,
            average_buy_in: agg.average_buy_in,
            current_price: agg.current_price,
            quote_currency: agg.current_price.map(|_| "EUR".to_owned()),
            provider_value_eur: data.provider_values.get(ticker).copied().flatten(),
            last_synced_at: Some(now),
            ..HoldingDraft::default()
        })
        .collect();
    holdings::replace_all(&mut *conn, account.id, &drafts, now).await?;
    let ctx = SnapshotContext {
        prices: &*state.ledger.prices,
        today: state.clock.today(),
        now,
    };
    valuation::upsert_snapshot(&mut *conn, &ctx, &account, total, state.clock.today()).await?;
    Ok(account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_currencies_and_pence_and_rejects_missing_rates() {
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        let rates = HashMap::from([
            ("USD".to_owned(), d("0.90")),
            ("GBP".to_owned(), d("1.15")),
            ("CHF".to_owned(), d("1.05")),
        ]);
        for (amt, ccy, want) in [
            ("125.50", "EUR", "125.50"),
            ("100", "USD", "90"),
            ("-50", "USD", "-45"),
            ("80", "CHF", "84"),
            ("100", "GBP", "115"),
            ("1200", "GBp", "13.80"),
            ("500", "GBX", "5.75"),
            ("500", "gbx", "5.75"),
        ] {
            assert_eq!(convert_to_eur(d(amt), ccy, &rates).unwrap(), d(want));
        }
        for ccy in ["USD", "GBp", "CHF"] {
            assert!(convert_to_eur(d("100"), ccy, &HashMap::new()).is_err());
        }
    }
}
