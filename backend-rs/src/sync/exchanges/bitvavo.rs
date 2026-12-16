//! Read-only Bitvavo REST v2 balances. Fixed staking is separate from tradable funds.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use reqwest::StatusCode;
use reqwest::header::HeaderValue;
use rust_decimal::Decimal;
use serde::{Deserialize, de::DeserializeOwned};

use super::model::{ExchangeCredentials, ExchangePosition, ExchangeType, Product};
use super::port::{self, ExchangePort, FetchError};
use crate::AppState;
use crate::native_sidecars::common::read_capped_bytes;

const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const EXCHANGE: ExchangeType = ExchangeType::Bitvavo;

// Both endpoints return objects. Flattening the product fields also rejects positional arrays.
#[derive(Deserialize)]
struct Balance<T> {
    symbol: String,
    #[serde(flatten)]
    funds: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Spot {
    available: String,
    in_order: String,
}

#[derive(Deserialize)]
struct FixedStake {
    amount: String,
}

pub struct Bitvavo<'a> {
    state: &'a AppState,
}

impl<'a> Bitvavo<'a> {
    pub fn new(state: &'a AppState) -> Self {
        Self { state }
    }

    async fn get<T: DeserializeOwned>(
        &self,
        credentials: &ExchangeCredentials,
        path: &str,
    ) -> Result<Vec<Balance<T>>, FetchError> {
        let secret = credentials.api_secret.as_deref().ok_or_else(access_error)?;
        let timestamp = self.state.clock.now().timestamp_millis();
        let signature = super::sign_sha256_hex(secret, &format!("{timestamp}GET{path}"));
        let base = self.state.config.sync_url("bitvavo").trim_end_matches('/');
        let response = self
            .state
            .sync
            .exchanges
            .signed_http
            .get(format!("{base}{path}"))
            .header("Bitvavo-Access-Key", sensitive(&credentials.api_key)?)
            .header("Bitvavo-Access-Timestamp", timestamp.to_string())
            .header("Bitvavo-Access-Signature", sensitive(&signature)?)
            .send()
            .await
            .map_err(|_| FetchError::Sync("Could not reach Bitvavo. Try again later.".into()))?;
        // Never expose Bitvavo's response text, even on authentication failures.
        match response.status() {
            StatusCode::OK => {}
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                let body = read_capped_bytes(response, 4096).await.unwrap_or_default();
                let code = serde_json::from_slice::<serde_json::Value>(&body)
                    .ok()
                    .and_then(|v| v["errorCode"].as_u64());
                let message = match code {
                    Some(304) => "Bitvavo rejected the timestamp. Check the Picsou server clock.",
                    Some(305 | 306) => "Activate the API key in Bitvavo and confirm it by email.",
                    Some(307) => "Check the IP restrictions on the Bitvavo API key.",
                    _ => return Err(access_error()),
                };
                return Err(FetchError::Sync(message.into()));
            }
            StatusCode::TOO_MANY_REQUESTS => {
                return Err(FetchError::Sync(
                    "Bitvavo rate limit reached. Try again later.".into(),
                ));
            }
            status => {
                return Err(FetchError::Sync(format!(
                    "Bitvavo returned HTTP {}.",
                    status.as_u16()
                )));
            }
        }
        let body = read_capped_bytes(response, MAX_RESPONSE_BYTES)
            .await
            .map_err(|_| port::invalid_response(EXCHANGE, "Could not read the balances."))?;
        serde_json::from_slice(&body)
            .map_err(|_| port::invalid_response(EXCHANGE, "Expected a list of balances."))
    }
}

#[derive(Deserialize)]
struct Ticker {
    market: String,
    #[serde(flatten)]
    trade: LastTrade,
}

#[derive(Deserialize)]
struct LastTrade {
    price: String,
}

/// One unsigned public request for all markets. Never disclose which assets the member holds.
/// Missing or ambiguous prices leave the quantity visible without a valuation.
pub(super) async fn euro_prices(state: &AppState) -> Option<HashMap<String, Decimal>> {
    let base = state.config.sync_url("bitvavo").trim_end_matches('/');
    let response = state
        .sync
        .exchanges
        .signed_http
        .get(format!("{base}/v2/ticker/price"))
        .send()
        .await
        .ok()?;
    if response.status() != StatusCode::OK {
        return None;
    }
    let body = read_capped_bytes(response, MAX_RESPONSE_BYTES).await.ok()?;
    let rows: Vec<Ticker> = serde_json::from_slice(&body).ok()?;
    let mut prices = HashMap::new();
    let mut seen = HashSet::new();
    for tick in rows {
        let Some(symbol) = tick.market.strip_suffix("-EUR") else {
            continue;
        };
        if !seen.insert(symbol.to_owned()) {
            prices.remove(symbol);
            continue;
        }
        if let Ok(price) = amount(&tick.trade.price)
            && price > Decimal::ZERO
            && port::fits_numeric_20_8(price)
            && price.normalize().scale() <= 8
        {
            prices.insert(symbol.to_owned(), price);
        }
    }
    Some(prices)
}

fn access_error() -> FetchError {
    FetchError::Sync(
        "Bitvavo refused access. Check the API key, secret and View permission.".into(),
    )
}

fn sensitive(value: &str) -> Result<HeaderValue, FetchError> {
    let mut header = HeaderValue::from_str(value).map_err(|_| access_error())?;
    header.set_sensitive(true);
    Ok(header)
}

fn amount(text: &str) -> Result<Decimal, FetchError> {
    let invalid = || port::invalid_response(EXCHANGE, "Invalid balance amount.");
    if !text.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(invalid());
    }
    Decimal::from_str_exact(text).map_err(|_| invalid())
}

#[async_trait]
impl ExchangePort for Bitvavo<'_> {
    async fn test_connection(&self, credentials: &ExchangeCredentials) -> Result<bool, FetchError> {
        let positions = self.fetch_positions(credentials).await?;
        port::quantities_in_range(EXCHANGE, &positions)?;
        Ok(true)
    }

    async fn fetch_positions(
        &self,
        credentials: &ExchangeCredentials,
    ) -> Result<Vec<ExchangePosition>, FetchError> {
        let mut positions = Vec::new();
        let mut seen = HashSet::new();
        let mut push = |product, symbol: String, quantity: Decimal| {
            let symbol = symbol.to_ascii_uppercase();
            if symbol.is_empty()
                || symbol.len() > 30
                || !symbol.bytes().all(|b| b.is_ascii_alphanumeric())
            {
                return Err(port::invalid_response(EXCHANGE, "Invalid asset symbol."));
            }
            if !seen.insert((product, symbol.clone())) {
                return Err(port::invalid_response(
                    EXCHANGE,
                    "Duplicate asset within one product.",
                ));
            }
            if !quantity.is_zero() {
                positions.push(ExchangePosition {
                    product,
                    symbol,
                    quantity,
                    principal: None,
                    interest: None,
                });
            }
            Ok(())
        };

        for row in self.get::<Spot>(credentials, "/v2/balance").await? {
            let quantity = port::checked_quantity_sum(
                EXCHANGE,
                amount(&row.funds.available)?,
                amount(&row.funds.in_order)?,
            )?;
            push(Product::Spot, row.symbol, quantity)?;
        }
        for row in self
            .get::<FixedStake>(credentials, "/v2/stakingBalance")
            .await?
        {
            push(Product::Staking, row.symbol, amount(&row.funds.amount)?)?;
        }
        Ok(positions)
    }
}
