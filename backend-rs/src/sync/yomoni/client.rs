use std::collections::HashSet;
use std::time::Duration;

use chrono::NaiveDate;
use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, StatusCode};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::ledger::bank_import::{clip, fits_ledger_amount};
use crate::ledger::instrument::normalize_isin;
use crate::ledger::model::RecurringCadence;
use crate::ledger::sync_values::lines_close;
use crate::native_sidecars::common::read_capped_bytes;

const CLIENT_ID: &str = "3j13mdv6j1hilb53thbf2bbk58";
const COGNITO_CONTENT_TYPE: &str = "application/x-amz-json-1.1";
const COGNITO_INITIATE_TARGET: &str = "AWSCognitoIdentityProviderService.InitiateAuth";
const HOLDING_NAME_MAX: usize = 255;

pub(super) const CODE_INVALID_CREDENTIALS: &str = "INVALID_CREDENTIALS";
pub(super) const CODE_REAUTH_REQUIRED: &str = "REAUTH_REQUIRED";
pub(super) const CODE_AUTH_CHALLENGE: &str = "AUTH_CHALLENGE";
pub(super) const CODE_RATE_LIMITED: &str = "RATE_LIMITED";
pub(super) const CODE_PORTFOLIO_INCOMPLETE: &str = "PORTFOLIO_INCOMPLETE";
pub(super) const CODE_UNSUPPORTED_CONTRACT: &str = "UNSUPPORTED_CONTRACT";

pub(super) fn http_client() -> Client {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .expect("Yomoni HTTP client")
}

fn unavailable() -> AppError {
    AppError::status(
        StatusCode::BAD_GATEWAY,
        "Yomoni could not complete the request.",
    )
}

fn rate_limited() -> AppError {
    AppError::coded(
        StatusCode::TOO_MANY_REQUESTS,
        CODE_RATE_LIMITED,
        "Yomoni rate-limited the request. Try again in a moment.",
    )
}

fn incomplete() -> AppError {
    AppError::coded(
        StatusCode::BAD_GATEWAY,
        CODE_PORTFOLIO_INCOMPLETE,
        "Yomoni returned an incomplete portfolio.",
    )
}

fn unsupported() -> AppError {
    AppError::coded(
        StatusCode::UNPROCESSABLE_ENTITY,
        CODE_UNSUPPORTED_CONTRACT,
        "This Yomoni contract type is not supported yet.",
    )
}

pub(super) enum AuthFlow<'a> {
    Login {
        username: &'a str,
        password: &'a str,
    },
    Refresh {
        refresh_token: &'a str,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Tokens {
    pub id_token: String,
    pub refresh_token: Option<String>,
}

pub(super) async fn authenticate(
    client: &Client,
    cognito_url: &str,
    flow: AuthFlow<'_>,
) -> AppResult<Tokens> {
    let (auth_flow, parameters, is_login) = match flow {
        AuthFlow::Login { username, password } => (
            "USER_PASSWORD_AUTH",
            json!({ "USERNAME": username, "PASSWORD": password }),
            true,
        ),
        AuthFlow::Refresh { refresh_token } => (
            "REFRESH_TOKEN_AUTH",
            json!({ "REFRESH_TOKEN": refresh_token }),
            false,
        ),
    };
    let payload = serde_json::to_vec(&json!({
        "AuthFlow": auth_flow,
        "ClientId": CLIENT_ID,
        "AuthParameters": parameters,
    }))
    .map_err(|_| unavailable())?;

    let reply = client
        .post(cognito_url)
        .header(CONTENT_TYPE, COGNITO_CONTENT_TYPE)
        .header("X-Amz-Target", COGNITO_INITIATE_TARGET)
        .body(payload)
        .send()
        .await
        .map_err(|_| unavailable())?;
    let status = reply.status();
    let body = read_capped_bytes(reply, 64 * 1024)
        .await
        .map_err(|_| unavailable())?;
    let data: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);

    if !status.is_success() {
        let kind = data
            .get("__type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .rsplit('#')
            .next();
        if status == StatusCode::TOO_MANY_REQUESTS
            || matches!(
                kind,
                Some("TooManyRequestsException" | "LimitExceededException")
            )
        {
            return Err(rate_limited());
        }
        if matches!(
            kind,
            Some(
                "NotAuthorizedException"
                    | "UserNotFoundException"
                    | "PasswordResetRequiredException"
                    | "UserNotConfirmedException"
            )
        ) {
            return Err(if is_login {
                AppError::coded(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    CODE_INVALID_CREDENTIALS,
                    "Yomoni refused the email or password.",
                )
            } else {
                AppError::coded(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    CODE_REAUTH_REQUIRED,
                    "Yomoni refused the stored session. Sign in again.",
                )
            });
        }
        return Err(unavailable());
    }

    if data
        .get("ChallengeName")
        .and_then(Value::as_str)
        .is_some_and(|name| !name.is_empty())
    {
        return Err(AppError::coded(
            StatusCode::UNPROCESSABLE_ENTITY,
            CODE_AUTH_CHALLENGE,
            "This Yomoni authentication challenge is not supported yet.",
        ));
    }

    serde_json::from_value::<Tokens>(data["AuthenticationResult"].clone())
        .ok()
        .filter(|t| !t.id_token.is_empty())
        .ok_or_else(unavailable)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contract {
    id: Uuid,
    fiscal_envelope: String,
    partner: String,
    amount_euros: Decimal,
    /// What is left once the management fees accrued since the last deduction are taken, the figure
    /// Yomoni's own site shows when it is given (#1417).
    #[serde(default)]
    estimated_amount_euros: Option<Decimal>,
    #[serde(default)]
    deposits: Option<Decimal>,
    #[serde(default)]
    opening_date: Option<NaiveDate>,
    #[serde(default)]
    scheduled_payment: Option<ScheduledPayment>,
    #[serde(default)]
    project: Option<ContractProject>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScheduledPayment {
    #[serde(default)]
    montant_euros: Option<Decimal>,
    #[serde(default)]
    periodicite: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContractProject {
    #[serde(default)]
    label: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Compartment {
    id: Uuid,
    #[serde(rename = "type")]
    kind: String,
    status: String,
    outstanding: Decimal,
    contribution_withdrawal: Decimal,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Support {
    pub isin: String,
    pub label: String,
    pub date: NaiveDate,
    pub number_of_shares: Decimal,
    pub share_price: Decimal,
    pub outstanding: Decimal,
}

pub(super) struct Snapshot {
    pub id: Uuid,
    pub label: Option<String>,
    pub total: Decimal,
    pub invested: Decimal,
    pub paid_in: Option<Decimal>,
    pub opened_at: Option<NaiveDate>,
    pub scheduled_payment_eur: Option<Decimal>,
    pub scheduled_payment_cadence: Option<RecurringCadence>,
    pub supports: Vec<Support>,
}

fn parse_scheduled_payment(
    payment: Option<&ScheduledPayment>,
) -> (Option<Decimal>, Option<RecurringCadence>) {
    let Some(payment) = payment else {
        return (None, None);
    };
    let (Some(amount), Some(frequency)) = (payment.montant_euros, payment.periodicite.as_deref())
    else {
        return (None, None);
    };
    if amount <= Decimal::ZERO || !fits_ledger_amount(amount) {
        return (None, None);
    }
    let cadence = match frequency.trim().to_ascii_uppercase().as_str() {
        "MENSUEL" | "MONTHLY" => Some(RecurringCadence::Monthly),
        "TRIMESTRIEL" | "QUARTERLY" => Some(RecurringCadence::Quarterly),
        "ANNUEL" | "ANNUAL" | "YEARLY" => Some(RecurringCadence::Yearly),
        _ => None,
    };
    match cadence {
        Some(cadence) => (Some(amount), Some(cadence)),
        None => (None, None),
    }
}

async fn get_json<T: DeserializeOwned>(client: &Client, url: &str, token: &str) -> AppResult<T> {
    let res = client
        .get(url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| unavailable())?;
    if res.status() == StatusCode::TOO_MANY_REQUESTS {
        return Err(rate_limited());
    }
    if !res.status().is_success() {
        return Err(unavailable());
    }
    let bytes = read_capped_bytes(res, 4 * 1024 * 1024)
        .await
        .map_err(|_| unavailable())?;
    serde_json::from_slice(&bytes).map_err(|_| incomplete())
}

/// The amount of the contract its support lines add up to, None when they add up to neither. Accrued
/// management fees part the contract's two amounts by more than cents, and nothing says which of the
/// two the compartment and its supports carry: each must close on one of them, so a missing line
/// still shows.
fn reconciled_total(
    contract: &Contract,
    outstanding: Decimal,
    sum: Decimal,
    lines: i32,
) -> Option<Decimal> {
    let estimated = contract
        .estimated_amount_euros
        .filter(|amount| *amount >= Decimal::ZERO && fits_ledger_amount(*amount));
    let stated = || std::iter::once(contract.amount_euros).chain(estimated);
    let Some(of_compartment) = stated().find(|amount| lines_close(outstanding, *amount, 1)) else {
        tracing::warn!("Yomoni portfolio unreconciled: the compartment is not worth its contract");
        return None;
    };
    let total = stated()
        .find(|amount| lines_close(sum, *amount, lines))
        // The cents lost between the lines and the compartment add to those lost above it.
        .or_else(|| lines_close(sum, outstanding, lines).then_some(of_compartment));
    if total.is_none() {
        tracing::warn!(
            "Yomoni portfolio unreconciled: the supports do not add up to their contract"
        );
    }
    total
}

fn assemble(
    contract: Contract,
    compartment: Compartment,
    mut supports: Vec<Support>,
) -> AppResult<Snapshot> {
    let mut isins = HashSet::new();
    let mut sum = Decimal::ZERO;
    for s in &mut supports {
        s.isin = normalize_isin(&s.isin).ok_or_else(incomplete)?;
        let trimmed = s.label.trim();
        if !isins.insert(s.isin.clone())
            || trimmed.is_empty()
            || s.number_of_shares < Decimal::ZERO
            || s.share_price < Decimal::ZERO
            || s.outstanding < Decimal::ZERO
            || !fits_ledger_amount(s.number_of_shares)
            || !fits_ledger_amount(s.share_price)
            || !fits_ledger_amount(s.outstanding)
        {
            return Err(incomplete());
        }
        s.label = clip(trimmed, HOLDING_NAME_MAX);
        sum = sum.checked_add(s.outstanding).ok_or_else(incomplete)?;
    }

    if contract.amount_euros < Decimal::ZERO
        || compartment.outstanding < Decimal::ZERO
        || !fits_ledger_amount(contract.amount_euros)
        || !fits_ledger_amount(compartment.outstanding)
        || !fits_ledger_amount(compartment.contribution_withdrawal)
        || (supports.is_empty()
            && (!contract.amount_euros.is_zero() || !compartment.outstanding.is_zero()))
    {
        return Err(incomplete());
    }
    let total = reconciled_total(
        &contract,
        compartment.outstanding,
        sum,
        supports.len() as i32,
    )
    .ok_or_else(incomplete)?;

    let paid_in = contract
        .deposits
        .filter(|d| *d >= Decimal::ZERO && fits_ledger_amount(*d));
    let (scheduled_payment_eur, scheduled_payment_cadence) =
        parse_scheduled_payment(contract.scheduled_payment.as_ref());
    let label = contract
        .project
        .and_then(|p| p.label)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    let min_opened_at = NaiveDate::from_ymd_opt(1900, 1, 1).expect("valid date");
    let opened_at = contract.opening_date.filter(|d| *d > min_opened_at);

    Ok(Snapshot {
        id: contract.id,
        label,
        total,
        invested: compartment.contribution_withdrawal,
        paid_in,
        opened_at,
        scheduled_payment_eur,
        scheduled_payment_cadence,
        supports,
    })
}

pub(super) async fn fetch(
    client: &Client,
    api_base: &str,
    token: &str,
) -> AppResult<Vec<Snapshot>> {
    let base = api_base.trim_end_matches('/');
    let contracts: Vec<Contract> = get_json(client, &format!("{base}/v2/contracts"), token).await?;
    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(contracts.len());
    for contract in contracts {
        if !seen.insert(contract.id) {
            return Err(incomplete());
        }
        if contract.fiscal_envelope != "ASSURANCE_VIE" || contract.partner != "SURAVENIR" {
            return Err(unsupported());
        }
        let id = contract.id;
        let compartments: Vec<Compartment> = get_json(
            client,
            &format!("{base}/v2/contracts/{id}/compartments"),
            token,
        )
        .await?;
        let [compartment]: [Compartment; 1] = compartments.try_into().map_err(|_| unsupported())?;
        if compartment.kind != "DISCRETIONARY" || compartment.status != "USED" {
            return Err(unsupported());
        }
        let supports: Vec<Support> = get_json(
            client,
            &format!(
                "{base}/contracts/{id}/compartments/{}/supports",
                compartment.id
            ),
            token,
        )
        .await?;
        result.push(assemble(contract, compartment, supports)?);
    }
    if result.is_empty() {
        return Err(incomplete());
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
