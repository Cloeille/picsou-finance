//! The contract's balance history from Yomoni's compartment `/positions` series: one point per
//! day with the value and the net invested amount, the series the customer space charts. It is
//! read after the portfolio and never fails a sync: a failed or malformed read only logs its
//! cause and the contract is written without history.

use std::collections::HashSet;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::NaiveDate;
use reqwest::Client;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use crate::ledger::bank_import::fits_ledger_amount;

/// One day of the series: `montantEstimeEuros` when Yomoni has it, else `montantEuros` (the
/// customer space's rule), and `sommeApportRetrait` as the net invested amount.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct HistoryPoint {
    pub date: NaiveDate,
    pub balance: Decimal,
    pub invested: Decimal,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Position {
    date: String,
    #[serde(default)]
    montant_euros: Option<Decimal>,
    #[serde(default)]
    montant_estime_euros: Option<Decimal>,
    #[serde(default)]
    somme_apport_retrait: Option<Decimal>,
}

/// The Yomoni user id the `/users/{id}/...` routes take: the ID token's `custom:yomoni_id`
/// claim, else its `sub`, as the customer space reads it. The token's signature is not checked:
/// Picsou only reads the id Yomoni put in it, and Yomoni checks the token on every call. `None`
/// when the token is not a JWT or the id is not a plain identifier.
pub(super) fn user_id(id_token: &str) -> Option<String> {
    let payload = id_token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let claims: Value = serde_json::from_slice(&bytes).ok()?;
    let id = claims
        .get("custom:yomoni_id")
        .or_else(|| claims.get("sub"))?
        .as_str()?;
    let plain = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    plain.then(|| id.to_owned())
}

fn parse_date(raw: &str) -> Option<NaiveDate> {
    // `YYYY-MM-DD`, or a date-time whose first ten characters are that date.
    let day = match raw.get(10..11) {
        None => raw,
        Some("T") => &raw[..10],
        Some(_) => return None,
    };
    NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()
}

/// The whole series, sorted by date, or the cause it was refused. One bad point refuses the
/// series: a partial history would draw a wrong curve.
fn parse_series(positions: Vec<Position>) -> Result<Vec<HistoryPoint>, &'static str> {
    let mut dates = HashSet::new();
    let mut points = Vec::with_capacity(positions.len());
    for p in positions {
        let date = parse_date(p.date.trim()).ok_or("unreadable date")?;
        if !dates.insert(date) {
            return Err("duplicate date");
        }
        let balance = p
            .montant_estime_euros
            .or(p.montant_euros)
            .ok_or("missing value")?;
        let invested = p.somme_apport_retrait.ok_or("missing net invested")?;
        if balance < Decimal::ZERO {
            return Err("negative value");
        }
        if !fits_ledger_amount(balance) || !fits_ledger_amount(invested) {
            return Err("amount out of range");
        }
        points.push(HistoryPoint {
            date,
            balance,
            invested,
        });
    }
    points.sort_by_key(|p| p.date);
    Ok(points)
}

/// Reads the series of one compartment. `None`, with the cause logged, when there is no user id,
/// the read fails or the payload does not parse.
pub(super) async fn read(
    client: &Client,
    base: &str,
    user_id: Option<&str>,
    contract: Uuid,
    compartment: Uuid,
    token: &str,
) -> Option<Vec<HistoryPoint>> {
    let Some(user_id) = user_id else {
        tracing::warn!("Yomoni balance history not read: no user id in the ID token");
        return None;
    };
    let url = format!(
        "{base}/users/{user_id}/patrimoine/enveloppes/{contract}/compartiments/{compartment}/positions"
    );
    let positions: Vec<Position> = match super::client::get_json(client, &url, token).await {
        Ok(positions) => positions,
        Err(e) => {
            tracing::warn!("Yomoni balance history not read: {e}");
            return None;
        }
    };
    match parse_series(positions) {
        Ok(points) => Some(points),
        Err(cause) => {
            tracing::warn!("Yomoni balance history rejected: {cause}");
            None
        }
    }
}

#[cfg(test)]
mod tests;
