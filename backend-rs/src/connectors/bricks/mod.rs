//! Bricks.co: the member signs in with e-mail and password, then the code Bricks e-mails. The
//! `bricks-auth` sidecar keeps the browser state as the session; each sync reads every
//! crowdfunding contract (one CROWDFUNDING account each) and the wallet (one CHECKING account),
//! and stores the refreshed browser state. Fail closed: nothing is written unless the contracts
//! add up to Bricks' own total.

use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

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
use serde_json::json;

use super::sidecar::flow::{self, Login};
use super::sidecar::portfolio::{self, PortfolioAccount};
use super::sidecar::template::error;
use super::sidecar::web::consume;
use super::sidecar::{
    AuthInitResponse, JobResult, SessionStatusResponse, SidecarClient, SidecarSession, SyncError,
    SyncJob, SyncStrategy, SyncTemplate,
};
use crate::AppState;
use crate::auth::Auth;
use crate::error::{AppError, AppResult};
use crate::http::client_ip::ClientIp;
use crate::http::json::{Errors, Json, Validate};
use crate::http::rate_limit::policies;
use crate::ledger::accounts;
use crate::ledger::members;
use crate::ledger::model::AccountType;
use crate::ledger::providers::BRICKS as PROVIDER;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::sync_values::limit;
use crate::routes::Routes;

const BANK: SidecarBank = SidecarBank::Bricks;
const ACCOUNT_COLOR: &str = "#f59e0b";
const CONTRACT_ID_PREFIX: &str = "bricks_property_";
const WALLET_ID: &str = "bricks_wallet";
const WALLET_NAME: &str = "Bricks wallet";
/// `account.name` is VARCHAR(100); the sidecar caps names at 200.
const MAX_NAME_LENGTH: usize = 100;
const AUTH_RATE_LIMITED: &str =
    "Too many Bricks authentication attempts. Please wait before retrying.";
const SYNC_RATE_LIMITED: &str =
    "Too many Bricks synchronization requests. Please wait before retrying.";
/// Each limit outlasts the sidecar's own: giving up first would lose a session whose e-mailed code
/// is spent, or leave a parked browser nobody can finish. Two page calls of 25 s, then the close.
const COMPLETE_TIMEOUT: Duration = Duration::from_secs(90);
/// Camoufox starts first, then one call per contract.
const PORTFOLIO_TIMEOUT: Duration = Duration::from_secs(150);
const LOGIN: Login = Login {
    timeout: Duration::from_secs(120),
    initiate_message: "Could not initiate Bricks authentication",
    complete_message: "Could not complete Bricks authentication",
    no_session: "Bricks did not return a session",
    complete_failure: Some(SidecarErrorCode::InvalidOtp),
};

static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{4,10}$").expect("regex"));

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/bricks/auth/initiate", initiate)
        .post("/api/bricks/auth/complete", complete)
        .post("/api/bricks/sync", sync_now)
        .get("/api/bricks/status", status)
        .delete("/api/bricks/session", clear);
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

fn client(state: &AppState) -> SidecarClient {
    SidecarClient::new(state, BANK, SidecarErrorCode::AuthAttemptExpired)
}

fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, false)
}

async fn initiate(
    State(state): State<AppState>,
    auth: Auth,
    ip: ClientIp,
    Json(req): Json<InitiateRequest>,
) -> AppResult<AxumJson<AuthInitResponse>> {
    consume(&state, &policies::BRICKS_AUTH, &ip, AUTH_RATE_LIMITED)?;
    let body = json!({ "email": req.email, "password": req.password });
    let response = flow::initiate(
        &state,
        &client(&state),
        &template(),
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
    // A wrong e-mailed code can be typed again, so codes get a bucket of their own.
    consume(&state, &policies::BRICKS_COMPLETE, &ip, AUTH_RATE_LIMITED)?;
    let body = json!({ "processId": req.process_id, "code": req.code });
    let session = flow::complete(
        &state,
        &client(&state),
        &template(),
        &LOGIN,
        COMPLETE_TIMEOUT,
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
    Ok(AxumJson(get_status(&state, auth.member_id).await?))
}

async fn clear(State(state): State<AppState>, auth: Auth) -> AppResult<StatusCode> {
    template().clear(&state, auth.member_id).await?;
    Ok(StatusCode::NO_CONTENT)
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

/// The daily scheduler's entry.
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template().resync_reporting(state, member_id).await
}

// --- the sidecar's portfolio ---------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawContract {
    property_id: Option<String>,
    name: Option<String>,
    refunded: Option<bool>,
    value_eur: Option<Decimal>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPortfolio {
    currency: Option<String>,
    contracts: Option<Vec<RawContract>>,
    contracts_total_eur: Option<Decimal>,
    wallet_eur: Option<Decimal>,
    #[serde(default)]
    snapshot_complete: bool,
    session_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Contract {
    external_id: String,
    name: String,
    refunded: bool,
    value_eur: Decimal,
}

pub struct Prepared {
    contracts: Vec<Contract>,
    wallet_eur: Decimal,
    session_state: String,
}

fn amount(value: Option<Decimal>) -> Result<Decimal, SyncError> {
    match value {
        Some(v) if !v.is_sign_negative() && v.scale() <= 2 => Ok(v),
        _ => Err(error(
            SidecarErrorCode::InvalidData,
            "Bricks returned an invalid amount",
        )),
    }
}

/// The sidecar's own rule (`portfolio_parser._property_id`): a stricter one here would stop every
/// contract's sync over one id the sidecar passed.
fn accepted_property_id(id: String) -> Option<String> {
    let id = id.trim();
    (!id.is_empty() && id.chars().count() <= 100 && id != "." && id != "..").then(|| id.to_owned())
}

/// The sidecar already reconciles to the cent; the same checks here keep a sidecar bug or an
/// older image from writing a partial portfolio.
fn prepare(raw: RawPortfolio) -> Result<Prepared, SyncError> {
    let format_changed =
        |message: &str| error(SidecarErrorCode::UpstreamFormatChanged, message.to_owned());
    if raw.currency.as_deref() != Some("EUR") {
        return Err(format_changed("Bricks reported a currency other than EUR"));
    }
    if !raw.snapshot_complete {
        return Err(error(
            SidecarErrorCode::PortfolioIncomplete,
            "Bricks returned an incomplete portfolio",
        ));
    }
    let session_state = raw
        .session_state
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            error(
                SidecarErrorCode::InvalidData,
                "Bricks did not return a session",
            )
        })?;
    let raw_contracts = raw
        .contracts
        .ok_or_else(|| format_changed("Bricks returned no contract list"))?;
    let mut seen = HashSet::new();
    let mut contracts = Vec::with_capacity(raw_contracts.len());
    for raw in raw_contracts {
        let property_id = raw
            .property_id
            .and_then(accepted_property_id)
            .ok_or_else(|| format_changed("Bricks returned an unexpected contract id"))?;
        if !seen.insert(property_id.clone()) {
            return Err(format_changed("Bricks returned the same contract twice"));
        }
        let refunded = raw
            .refunded
            .ok_or_else(|| format_changed("Bricks returned a contract without its status"))?;
        let value_eur = amount(raw.value_eur)?;
        if refunded && !value_eur.is_zero() {
            return Err(error(
                SidecarErrorCode::InvalidData,
                "Bricks valued a refunded contract",
            ));
        }
        contracts.push(Contract {
            external_id: format!("{CONTRACT_ID_PREFIX}{property_id}"),
            name: limit(raw.name.as_deref(), MAX_NAME_LENGTH, "Bricks"),
            refunded,
            value_eur,
        });
    }
    let total = amount(raw.contracts_total_eur)?;
    if contracts.iter().map(|c| c.value_eur).sum::<Decimal>() != total {
        return Err(error(
            SidecarErrorCode::PortfolioIncomplete,
            "Bricks contracts do not add up to the portfolio total",
        ));
    }
    Ok(Prepared {
        contracts,
        wallet_eur: amount(raw.wallet_eur)?,
        session_state,
    })
}

pub struct Strategy;

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Prepared;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Prepared> {
        let raw: RawPortfolio = client(state)
            .post(
                "/portfolio",
                &json!({ "sessionState": job.plain_state }),
                PORTFOLIO_TIMEOUT,
                "Could not fetch the Bricks portfolio",
                Some(SidecarErrorCode::SessionExpired),
            )
            .await?;
        Ok(prepare(raw)?)
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Prepared,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        if members::find_by_id(&mut *conn, job.member_id)
            .await?
            .is_none()
        {
            return Err(AppError::NotFound("Family member not found".to_owned()).into());
        }
        for contract in &prepared.contracts {
            let account = PortfolioAccount {
                external_id: &contract.external_id,
                name: &contract.name,
                account_type: AccountType::Crowdfunding,
                provider: PROVIDER,
                color: ACCOUNT_COLOR,
                balance_eur: contract.value_eur,
                cash_balance: None,
                // Bricks values a contract at the capital still invested; interest goes to the wallet.
                invested_eur: contract.value_eur,
            };
            // A contract refunded before the first sync would only add an empty account.
            if contract.refunded
                && accounts::find_by_external_id_and_member(
                    &mut *conn,
                    &contract.external_id,
                    job.member_id,
                )
                .await?
                .is_none()
            {
                continue;
            }
            portfolio::write(state, conn, job.member_id, &account, &[], synced_at).await?;
        }
        // The snapshot is complete and reconciled, so a contract it no longer lists is no longer held.
        let listed: HashSet<&str> = prepared
            .contracts
            .iter()
            .map(|c| c.external_id.as_str())
            .collect();
        for gone in accounts::find_all_by_member_and_external_id_prefix(
            &mut *conn,
            job.member_id,
            CONTRACT_ID_PREFIX,
        )
        .await?
        {
            let Some(external_id) = gone.external_account_id.clone() else {
                continue;
            };
            // A member who converted the account to an SCPI or a peer loan keeps it by hand now.
            if gone.is_manual || listed.contains(external_id.as_str()) {
                continue;
            }
            let name = gone.name.clone();
            let account = PortfolioAccount {
                external_id: &external_id,
                name: &name,
                account_type: AccountType::Crowdfunding,
                provider: PROVIDER,
                color: ACCOUNT_COLOR,
                balance_eur: Decimal::ZERO,
                cash_balance: None,
                invested_eur: Decimal::ZERO,
            };
            portfolio::write(state, conn, job.member_id, &account, &[], synced_at).await?;
        }
        let wallet = PortfolioAccount {
            external_id: WALLET_ID,
            name: WALLET_NAME,
            account_type: AccountType::Checking,
            provider: PROVIDER,
            color: ACCOUNT_COLOR,
            balance_eur: prepared.wallet_eur,
            cash_balance: None,
            invested_eur: prepared.wallet_eur,
        };
        portfolio::write(state, conn, job.member_id, &wallet, &[], synced_at).await?;
        // Bricks may rotate its session cookie on every visit; the template saves the row.
        session.update_session_state(state.crypto.encrypt(&prepared.session_state)?, synced_at);
        Ok(())
    }

    fn describe(&self, prepared: &Prepared) -> String {
        format!("contracts={}", prepared.contracts.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(contracts: serde_json::Value, total: &str) -> RawPortfolio {
        serde_json::from_value(json!({
            "currency": "EUR",
            "contracts": contracts,
            "contractsTotalEur": total,
            "walletEur": "20.05",
            "snapshotComplete": true,
            "sessionState": "{\"cookies\":[]}",
        }))
        .unwrap()
    }

    fn contract(id: &str, refunded: bool, value: &str) -> serde_json::Value {
        json!({ "propertyId": id, "name": "Résidence A", "refunded": refunded, "valueEur": value })
    }

    fn code(result: Result<Prepared, SyncError>) -> String {
        result.err().expect("refused").code.expect("coded")
    }

    #[test]
    fn contracts_become_prefixed_accounts_and_the_wallet_is_kept() {
        let prepared = prepare(raw(
            json!([
                contract("p-1", false, "450.00"),
                contract("p-2", true, "0.00")
            ]),
            "450.00",
        ))
        .unwrap();
        assert_eq!(
            prepared.contracts[0],
            Contract {
                external_id: "bricks_property_p-1".to_owned(),
                name: "Résidence A".to_owned(),
                refunded: false,
                value_eur: Decimal::new(45_000, 2),
            }
        );
        assert!(prepared.contracts[1].refunded);
        assert_eq!(prepared.wallet_eur, Decimal::new(2_005, 2));
        assert_eq!(prepared.session_state, "{\"cookies\":[]}");
    }

    #[test]
    fn contracts_that_miss_the_total_by_a_cent_are_refused() {
        let result = prepare(raw(json!([contract("p-1", false, "450.00")]), "450.01"));
        assert_eq!(code(result), SidecarErrorCode::PortfolioIncomplete.as_str());
    }

    #[test]
    fn an_incomplete_snapshot_is_refused() {
        let mut portfolio = raw(json!([]), "0");
        portfolio.snapshot_complete = false;
        assert_eq!(
            code(prepare(portfolio)),
            SidecarErrorCode::PortfolioIncomplete.as_str()
        );
    }

    #[test]
    fn malformed_contracts_are_refused() {
        let cases = [
            (
                json!([contract("..", false, "1.00")]),
                "1.00",
                SidecarErrorCode::UpstreamFormatChanged,
            ),
            (
                json!([
                    contract("p-1", false, "1.00"),
                    contract("p-1", false, "0.00")
                ]),
                "1.00",
                SidecarErrorCode::UpstreamFormatChanged,
            ),
            (
                json!([contract("p-1", false, "-1.00")]),
                "-1.00",
                SidecarErrorCode::InvalidData,
            ),
            (
                json!([contract("p-1", false, "1.001")]),
                "1.001",
                SidecarErrorCode::InvalidData,
            ),
            (
                json!([contract("p-1", true, "1.00")]),
                "1.00",
                SidecarErrorCode::InvalidData,
            ),
        ];
        for (contracts, total, expected) in cases {
            assert_eq!(code(prepare(raw(contracts, total))), expected.as_str());
        }
    }

    #[test]
    fn another_currency_or_a_missing_session_is_refused() {
        let mut portfolio = raw(json!([]), "0");
        portfolio.currency = Some("USD".to_owned());
        assert_eq!(
            code(prepare(portfolio)),
            SidecarErrorCode::UpstreamFormatChanged.as_str()
        );
        let mut portfolio = raw(json!([]), "0");
        portfolio.session_state = Some(" ".to_owned());
        assert_eq!(
            code(prepare(portfolio)),
            SidecarErrorCode::InvalidData.as_str()
        );
    }

    #[test]
    fn a_property_id_up_to_the_sidecars_cap_is_accepted() {
        let longest = "a".repeat(100);
        let prepared = prepare(raw(json!([contract(&longest, false, "0")]), "0")).unwrap();
        assert_eq!(
            prepared.contracts[0].external_id,
            format!("bricks_property_{longest}")
        );
        // Python's `len` counts code points, not bytes.
        let accented = "é".repeat(100);
        assert!(prepare(raw(json!([contract(&accented, false, "0")]), "0")).is_ok());
        for too_long in ["a".repeat(101), "é".repeat(101)] {
            assert_eq!(
                code(prepare(raw(json!([contract(&too_long, false, "0")]), "0"))),
                SidecarErrorCode::UpstreamFormatChanged.as_str()
            );
        }
    }

    #[test]
    fn any_property_id_the_sidecar_passes_is_accepted() {
        let prepared = prepare(raw(
            json!([contract("p_1", false, "0"), contract("p/1 é", false, "0")]),
            "0",
        ))
        .unwrap();
        assert_eq!(prepared.contracts[0].external_id, "bricks_property_p_1");
        assert_eq!(prepared.contracts[1].external_id, "bricks_property_p/1 é");
        for refused in [".", " .. ", " "] {
            assert_eq!(
                code(prepare(raw(json!([contract(refused, false, "0")]), "0"))),
                SidecarErrorCode::UpstreamFormatChanged.as_str()
            );
        }
    }

    #[test]
    fn a_long_name_is_capped_to_the_column() {
        let mut long = contract("p-1", false, "0");
        long["name"] = json!("x".repeat(150));
        let prepared = prepare(raw(json!([long]), "0")).unwrap();
        assert_eq!(prepared.contracts[0].name.len(), MAX_NAME_LENGTH);
    }
}
