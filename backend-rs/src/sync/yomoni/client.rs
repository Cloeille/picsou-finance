use std::collections::HashSet;
use std::time::Duration;

use chrono::NaiveDate;
use reqwest::{Client, RequestBuilder, StatusCode};
use rust_decimal::Decimal;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::ledger::{instrument::normalize_isin, sync_values::lines_close};
use crate::native_sidecars::common::read_capped_bytes;

const COGNITO: &str = "https://cognito-idp.eu-central-1.amazonaws.com/";
const PORTFOLIO: &str = "https://yomoni.fr/private";
const CLIENT_ID: &str = "3j13mdv6j1hilb53thbf2bbk58";

pub(super) fn http() -> AppResult<Client> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| unavailable())
}

fn unavailable() -> AppError {
    AppError::status(
        StatusCode::BAD_GATEWAY,
        "Yomoni could not complete the request.",
    )
}

fn incomplete() -> AppError {
    AppError::coded(
        StatusCode::BAD_GATEWAY,
        "PORTFOLIO_INCOMPLETE",
        "Yomoni returned an incomplete or unsupported portfolio.",
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Tokens {
    pub id_token: String,
    pub refresh_token: Option<String>,
}

pub(super) async fn authenticate(
    client: &Client,
    flow: &str,
    parameters: Value,
) -> AppResult<Tokens> {
    initiate(client, COGNITO, flow, parameters).await
}

async fn initiate(client: &Client, url: &str, flow: &str, parameters: Value) -> AppResult<Tokens> {
    let reply = client
        .post(url)
        .header("Content-Type", "application/x-amz-json-1.1")
        .header(
            "X-Amz-Target",
            "AWSCognitoIdentityProviderService.InitiateAuth",
        )
        .json(&json!({"AuthFlow": flow, "ClientId": CLIENT_ID, "AuthParameters": parameters}))
        .send()
        .await
        .map_err(|_| unavailable())?;
    let status = reply.status();
    let body = read_capped_bytes(reply, 64 * 1024)
        .await
        .map_err(|_| unavailable())?;
    let data: Value = serde_json::from_slice(&body).map_err(|_| unavailable())?;
    if !status.is_success() {
        let kind = data["__type"].as_str().unwrap_or("").rsplit('#').next();
        if matches!(
            kind,
            Some("NotAuthorizedException" | "UserNotFoundException")
        ) {
            return Err(AppError::coded(
                StatusCode::BAD_REQUEST,
                "REAUTH_REQUIRED",
                "Yomoni refused the credentials.",
            ));
        }
        return Err(unavailable());
    }
    if data.get("ChallengeName").is_some() {
        return Err(AppError::coded(
            StatusCode::BAD_REQUEST,
            "AUTH_CHALLENGE",
            "This Yomoni authentication challenge is unsupported.",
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
    pub total: Decimal,
    pub invested: Decimal,
    pub supports: Vec<Support>,
}

async fn get<T: DeserializeOwned>(request: RequestBuilder, token: &str) -> AppResult<T> {
    let res = request
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| unavailable())?;
    if !res.status().is_success() {
        return Err(unavailable());
    }
    let bytes = read_capped_bytes(res, 4 * 1024 * 1024)
        .await
        .map_err(|_| unavailable())?;
    serde_json::from_slice(&bytes).map_err(|_| incomplete())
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
        if !isins.insert(s.isin.clone())
            || s.label.trim().is_empty()
            || s.label.chars().count() > 255
            || s.number_of_shares < Decimal::ZERO
            || s.share_price < Decimal::ZERO
            || s.outstanding < Decimal::ZERO
        {
            return Err(incomplete());
        }
        sum = sum.checked_add(s.outstanding).ok_or_else(incomplete)?;
    }
    if contract.amount_euros < Decimal::ZERO
        || compartment.outstanding < Decimal::ZERO
        || (supports.is_empty()
            && (!contract.amount_euros.is_zero() || !compartment.outstanding.is_zero()))
        || !lines_close(sum, compartment.outstanding, supports.len() as i32)
        || !lines_close(compartment.outstanding, contract.amount_euros, 1)
    {
        return Err(incomplete());
    }
    Ok(Snapshot {
        id: contract.id,
        total: contract.amount_euros,
        invested: compartment.contribution_withdrawal,
        supports,
    })
}

pub(super) async fn fetch(client: &Client, token: &str) -> AppResult<Vec<Snapshot>> {
    read_portfolio(client, PORTFOLIO, token).await
}

async fn read_portfolio(client: &Client, base: &str, token: &str) -> AppResult<Vec<Snapshot>> {
    let contracts: Vec<Contract> = get(client.get(format!("{base}/v2/contracts")), token).await?;
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for contract in contracts {
        if contract.fiscal_envelope != "ASSURANCE_VIE"
            || contract.partner != "SURAVENIR"
            || !seen.insert(contract.id)
        {
            return Err(incomplete());
        }
        let id = contract.id;
        let compartments: Vec<Compartment> = get(
            client.get(format!("{base}/v2/contracts/{id}/compartments")),
            token,
        )
        .await?;
        let [compartment]: [Compartment; 1] = compartments.try_into().map_err(|_| incomplete())?;
        if compartment.kind != "DISCRETIONARY" || compartment.status != "USED" {
            return Err(incomplete());
        }
        let supports = get(
            client.get(format!(
                "{base}/contracts/{id}/compartments/{}/supports",
                compartment.id
            )),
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
