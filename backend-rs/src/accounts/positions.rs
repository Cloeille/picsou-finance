//! CryptoExchangeSyncService.getPositions: a crypto exchange account's per-product breakdown
//! (spot, staking, lending...) from crypto_exchange_position, valued at crypto prices. Empty
//! for every other account and for spot-only exchanges, which keep the flat holdings table.

use std::collections::{BTreeSet, HashMap};

use async_trait::async_trait;
use axum::extract::State;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Serialize;

use crate::AppState;
use crate::auth::Auth;
use crate::db::{self, DbFromRow};
use crate::error::AppResult;
use crate::http::json::Path;
use crate::ledger::valuation::{self, position_valuation};
use crate::ledger::{accounts, holdings};
use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes.get("/api/accounts/{id}/positions", positions);
}

/// CryptoLogoService.getLogoUrls: a coin's image URL keyed by upper-cased ticker, absent when
/// the provider has none. Track T4 implements it over CoinGecko and its cache.
#[async_trait]
pub trait CryptoLogoRead: Send + Sync {
    async fn logo_urls(&self, tickers: &BTreeSet<String>) -> HashMap<String, String>;
}

/// What CryptoLogoService answers with no provider reachable: no mark for any coin.
pub struct NoCryptoLogos;

#[async_trait]
impl CryptoLogoRead for NoCryptoLogos {
    async fn logo_urls(&self, _: &BTreeSet<String>) -> HashMap<String, String> {
        HashMap::new()
    }
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangePositionResponse {
    pub product: String,
    pub ticker: String,
    pub logo_url: Option<String>,
    #[serde(with = "crate::accounts::jdecimal")]
    pub quantity: Decimal,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub principal: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub interest: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub average_buy_in: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub current_price_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub current_value_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub cost_basis_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub pnl_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    pub pnl_percent: Option<Decimal>,
    pub price_as_of: Option<NaiveDate>,
    pub price_stale: bool,
}

#[derive(DbFromRow)]
struct PositionRow {
    product: String,
    ticker: String,
    quantity: Decimal,
    principal: Option<Decimal>,
    interest: Option<Decimal>,
}

pub async fn positions(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<axum::Json<Vec<ExchangePositionResponse>>> {
    let account = accounts::get_or_throw(&state.db, id, auth.member_id).await?;
    if account.has_archived_exchange_positions() {
        return Ok(axum::Json(Vec::new()));
    }
    // Cost is tracked per asset on the holding, not per product: each line reuses the asset's
    // unit cost, so the lines still add up to the holding's cost and P&L.
    let by_ticker: HashMap<_, _> = holdings::find_by_account(&state.db, id)
        .await?
        .into_iter()
        .map(|h| (h.ticker.clone(), h))
        .collect();
    let rows: Vec<PositionRow> = db::query_as(
        "SELECT product, ticker, quantity, principal, interest FROM crypto_exchange_position \
         WHERE account_id = $1 ORDER BY product, ticker",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    if rows.iter().all(|p| p.product == "SPOT") {
        return Ok(axum::Json(Vec::new()));
    }

    let tickers: BTreeSet<String> = rows.iter().map(|p| p.ticker.clone()).collect();
    let today = state.clock.today();
    let quotes = state.ledger.prices.quotes(&tickers, true, today).await;
    let display = valuation::DisplayPrices::new(&account, by_ticker.values(), &quotes, today);
    let logos = state.accounts.crypto_logos.logo_urls(&tickers).await;

    let lines = rows
        .into_iter()
        .map(|position| {
            let key = position.ticker.to_uppercase();
            let holding = by_ticker.get(&position.ticker);
            let (price, price_as_of, price_stale) = display.position(&key, holding);
            let average_buy_in = holding.and_then(|h| h.average_buy_in);
            let valued = position_valuation(id, position.quantity, price, average_buy_in);
            ExchangePositionResponse {
                logo_url: logos.get(&key).cloned(),
                product: position.product,
                ticker: position.ticker,
                quantity: position.quantity,
                principal: position.principal,
                interest: position.interest,
                average_buy_in,
                current_price_eur: price,
                current_value_eur: valued.value,
                cost_basis_eur: valued.cost_basis,
                pnl_eur: valued.pnl,
                pnl_percent: valued.pnl_percent,
                price_as_of,
                price_stale,
            }
        })
        .collect();
    Ok(axum::Json(lines))
}
