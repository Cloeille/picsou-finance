//! Prices, FX, metals and instrument data providers (track T4).

pub mod boursorama;
pub mod cerema;
pub mod coingecko;
pub mod cooldown;
pub mod geocoding;
pub mod insee;
pub mod instrument_logos;
pub mod isin_prices;
pub mod justetf;
pub mod metals;
pub mod nasdaq;
pub mod num;
pub mod openfigi;
pub mod page_prices;
pub mod prices;
pub mod quote_page;
pub mod runners;
pub mod splits;
pub mod yahoo;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::db::Db;
use axum::extract::State;
use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::Decimal;
use serde_json::{Map, Value, json};

use self::boursorama::Boursorama;
use self::cerema::CeremaDv3f;
use self::coingecko::CoinGecko;
use self::cooldown::YahooCooldown;
use self::insee::InseeBdm;
use self::instrument_logos::InstrumentLogos;
use self::isin_prices::IsinPriceService;
use self::justetf::JustEtf;
use self::metals::PreciousMetals;
use self::openfigi::OpenFigi;
use self::page_prices::PagePrices;
use self::prices::PriceService;
use self::yahoo::YahooFinance;
use crate::AppState;
use crate::auth::Auth;
use crate::clock::AppClock;
use crate::config::Config;
use crate::error::AppResult;
use crate::http::json::Path;
use crate::ledger::prices::{PriceRead, price_history};
use crate::routes::Routes;
use crate::wealth::params::{self, Query};

/// A backfill can start on a member's first trade. Send a month boundary to price
/// providers and filter their response locally to the exact dates the ledger needs.
fn history_request_start(from: NaiveDate) -> NaiveDate {
    from.with_day(1).expect("first of month")
}

pub fn register(routes: &mut Routes) {
    routes
        .get("/api/prices", get_prices)
        .get("/api/prices/precious-metals", precious_metals)
        .get("/api/prices/{ticker}/history", price_history_of)
        .get("/api/prices/{ticker}/intraday", intraday);
}

/// The market domain's process state (provider clients, caches, cooldowns), held by AppState as
/// state.market.
pub struct Market {
    prices: Arc<PriceService>,
    page_prices: Arc<PagePrices>,
    openfigi: Arc<OpenFigi>,
    boursorama: Arc<Boursorama>,
    justetf: Arc<JustEtf>,
    cerema: Arc<CeremaDv3f>,
    insee: Arc<InseeBdm>,
    cooldown: Arc<YahooCooldown>,
    yahoo: Arc<YahooFinance>,
    coingecko: Arc<CoinGecko>,
    instrument_logos: Arc<InstrumentLogos>,
}

impl Market {
    pub fn new(config: &Config, db: &Db, http: &reqwest::Client, clock: &AppClock) -> Self {
        let cooldown = Arc::new(YahooCooldown::new(clock.clone()));
        let yahoo = Arc::new(YahooFinance::new(
            http.clone(),
            &config.yahoo_finance_base_url,
            cooldown.clone(),
            clock.clone(),
        ));
        let coingecko = Arc::new(
            CoinGecko::new(
                http.clone(),
                &config.coingecko_base_url,
                db.clone(),
                clock.clone(),
                Arc::new(YahooCooldown::new(clock.clone())),
            )
            .with_api_key(config.coingecko_api_key.clone()),
        );
        let openfigi = Arc::new(OpenFigi::new(
            http.clone(),
            &config.openfigi_base_url,
            yahoo.clone(),
            coingecko.clone(),
        ));
        let boursorama = if let Some(url) = config.boursorama_base_url.as_deref() {
            Arc::new(Boursorama::with_base_url(http.clone(), url))
        } else if config.justetf_base_url.contains("justetf.com") {
            Arc::new(Boursorama::new(http.clone()))
        } else {
            // In offline wiremock tests (where justetf_base_url is overridden to loopback),
            // avoid reaching out to live www.boursorama.com.
            Arc::new(Boursorama::with_base_url(http.clone(), ""))
        };
        let justetf = Arc::new(JustEtf::new(http.clone(), &config.justetf_base_url));
        let cerema = Arc::new(CeremaDv3f::new(http.clone(), &config.cerema_api_url));
        let insee = Arc::new(InseeBdm::new(
            http.clone(),
            &config.insee_api_url,
            clock.clone(),
        ));
        let instrument_logos = Arc::new(InstrumentLogos::new(
            db.clone(),
            clock.clone(),
            reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(std::time::Duration::from_secs(10))
                .build()
                .expect("the TLS backend the shared client already started"),
            &config.yahoo_quote_page_base_url,
            &config.yahoo_logo_image_base_url,
            instrument_logos::SharedClients {
                cooldown: cooldown.clone(),
                coingecko: coingecko.clone(),
                openfigi: openfigi.clone(),
            },
        ));
        let prices = Arc::new(PriceService::new(
            db.clone(),
            clock.clone(),
            yahoo.clone(),
            coingecko.clone(),
            Arc::new(PreciousMetals::new(
                http.clone(),
                &config.precious_metals_base_url,
                yahoo.clone(),
                clock.clone(),
            )),
            Arc::new(IsinPriceService::standard(
                http.clone(),
                &config.justetf_base_url,
                yahoo.clone(),
                clock.clone(),
            )),
        ));
        let page_prices = Arc::new(PagePrices::new(
            db.clone(),
            clock.clone(),
            prices.clone(),
            cooldown.clone(),
        ));
        Self {
            prices,
            page_prices,
            openfigi,
            boursorama,
            justetf,
            cerema,
            insee,
            cooldown,
            yahoo,
            coingecko,
            instrument_logos,
        }
    }

    /// The logo resolver of shares and funds: resolve_pending, due_tickers, lookup.
    pub fn instrument_logos(&self) -> &Arc<InstrumentLogos> {
        &self.instrument_logos
    }

    /// The Yahoo Finance client: fetch_dividend_history(ticker) -> Result<DividendHistory,
    /// YahooError>, fx_rate_to_eur(Some(currency)) -> Option<Decimal>, historical_prices_eur,
    /// intraday_prices_eur, probe_quote, search_symbols, equity_sector, instrument_type.
    pub fn yahoo(&self) -> &Arc<YahooFinance> {
        &self.yahoo
    }

    /// CoinGecko client: prices_eur, historical_prices_eur, intraday_prices_eur, logo_urls,
    /// resolve_by_symbol, learn.
    pub fn coingecko(&self) -> &Arc<CoinGecko> {
        &self.coingecko
    }

    /// YahooCooldown: active(), until(), arm(retry_after).
    pub fn cooldown(&self) -> &Arc<YahooCooldown> {
        &self.cooldown
    }

    /// The price service: refresh_prices, backfill_historical_prices, intraday_prices_eur.
    pub fn prices(&self) -> &Arc<PriceService> {
        &self.prices
    }

    /// OpenFIGI ISIN to ticker: resolve(isin), resolve_isin_or_symbol.
    pub fn openfigi(&self) -> &Arc<OpenFigi> {
        &self.openfigi
    }

    /// Boursorama public ETF composition provider (first in line, up to 10 slices per axis).
    pub fn boursorama(&self) -> &Arc<Boursorama> {
        &self.boursorama
    }

    /// justETF ETF composition & facts by ISIN.
    pub fn justetf(&self) -> &Arc<JustEtf> {
        &self.justetf
    }

    /// Cerema DV3F open-data property valuation provider.
    pub fn cerema(&self) -> &Arc<CeremaDv3f> {
        &self.cerema
    }

    /// INSEE BDM housing price index provider.
    pub fn insee(&self) -> &Arc<InseeBdm> {
        &self.insee
    }

    /// The price service the ledger's valuation reads through, bounded inside a page read.
    pub fn price_read(&self) -> Arc<dyn PriceRead> {
        self.page_prices.clone()
    }
}

/// A BigDecimal as Jackson writes it: a JSON number with its scale.
fn number(value: Decimal) -> Value {
    serde_json::from_str(&value.to_string()).unwrap_or(Value::Null)
}

/// Live EUR prices of the comma-separated tickers, each fetched one recorded as today's price.
async fn get_prices(
    State(state): State<AppState>,
    _auth: Auth,
    query: Query,
) -> AppResult<axum::Json<Map<String, Value>>> {
    let tickers: BTreeSet<String> = params::required(&query, "tickers")?
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();
    let prices = state.market.page_prices.refresh(&tickers).await;
    Ok(axum::Json(
        prices.into_iter().map(|(k, v)| (k, number(v))).collect(),
    ))
}

async fn precious_metals(_auth: Auth) -> axum::Json<Vec<metals::ProductResponse>> {
    axum::Json(metals::products())
}

/// The recorded daily prices of one ticker, or of one ISIN (#702), over the last months. A line
/// that follows another instrument's price (#1034) borrows the target's on the days it has no
/// price of its own, one hop, as the securities reconstruction does; those points carry
/// `followed`, the target, so the chart can say whose price it draws. `accountId` names the
/// account the line is on, whose owner's alias applies, and `line` its ticker; without an
/// account, only the instrument's own prices.
async fn price_history_of(
    State(state): State<AppState>,
    auth: Auth,
    Path(ticker): Path<String>,
    query: Query,
) -> AppResult<axum::Json<Vec<Value>>> {
    let months: i32 = params::or_default(&query, "months", 12)?;
    let account_id: Option<i64> = params::optional(&query, "accountId")?;
    let line: Option<String> = params::optional(&query, "line")?;
    let to = state.clock.today();
    let from = if months >= 0 {
        to.checked_sub_months(Months::new(months.unsigned_abs()))
    } else {
        to.checked_add_months(Months::new(months.unsigned_abs()))
    }
    .unwrap_or(to);
    let key = crate::ledger::sync_values::java_trim(&ticker).to_uppercase();
    let mut conn = state.db.pool_handle();
    let followed = crate::accounts::price_alias::followed_for_chart(
        &mut conn,
        auth.member_id,
        &key,
        account_id,
        line.as_deref(),
    )
    .await?;
    // ISIN first, then the verified ticker. Only the last source is borrowed.
    let mut keys = vec![key.clone()];
    if let Some(alias) = &followed {
        if alias.ticker != key {
            keys.push(alias.ticker.clone());
        }
        keys.push(alias.target.clone());
    }
    let rows = price_history(&mut conn, &keys, from, to).await?;
    let mut days = BTreeMap::new();
    for (index, instrument) in keys.iter().enumerate() {
        // First available quote wins, with the alias always last.
        let source = if index + 1 == keys.len() {
            followed.as_ref().map(|alias| alias.target.as_str())
        } else {
            None
        };
        for r in rows
            .iter()
            .filter(|r| r.ticker.eq_ignore_ascii_case(instrument))
        {
            days.entry(r.date).or_insert((r.price_eur, source));
        }
    }
    Ok(axum::Json(
        days.into_iter()
            .map(|(date, (price, from))| {
                let mut point = json!({"date": date.to_string(), "priceEur": number(price)});
                if let Some(target) = from {
                    point["followed"] = json!(target);
                }
                point
            })
            .collect(),
    ))
}

/// The provider's hourly prices of one ticker over the last 24 hours. A line with no hourly
/// series of its own (an ISIN, or a ticker no provider has ever priced) that follows another
/// instrument's price (#1034) draws the target's, each point carrying `followed`; a priced line
/// whose market is closed stays empty. `accountId` as for the daily history.
async fn intraday(
    State(state): State<AppState>,
    auth: Auth,
    Path(ticker): Path<String>,
    query: Query,
) -> AppResult<axum::Json<Vec<Value>>> {
    let account_id: Option<i64> = params::optional(&query, "accountId")?;
    let line: Option<String> = params::optional(&query, "line")?;
    let key = crate::ledger::sync_values::java_trim(&ticker).to_uppercase();
    // Resolved first, whatever the series: the account check must not depend on the market.
    let mut conn = state.db.pool_handle();
    let followed = crate::accounts::price_alias::followed_for_chart(
        &mut conn,
        auth.member_id,
        &key,
        account_id,
        line.as_deref(),
    )
    .await?;
    let to = state.clock.local_now();
    let from = to - chrono::Duration::hours(24);
    // An ISIN in the URL does not imply a missing hourly series. Use the held ticker,
    // even before its first daily backfill. An empty day on a priced line can just mean
    // the market is closed, so check both storage keys before borrowing.
    let own = followed.as_ref().map_or(&key, |alias| &alias.ticker);
    let mut series = hourly(&state, own, from, to).await;
    let mut borrowed = None;
    if series.is_empty()
        && let Some(alias) = followed
        && crate::ledger::prices::priced_tickers(&mut conn, &[key, alias.ticker])
            .await?
            .is_empty()
    {
        series = hourly(&state, &alias.target, from, to).await;
        borrowed = Some(alias.target);
    }
    Ok(axum::Json(
        series
            .into_iter()
            .map(|(at, price)| {
                let mut point =
                    json!({"timestamp": num::java_local_date_time(at), "priceEur": number(price)});
                if let Some(target) = &borrowed {
                    point["followed"] = json!(target);
                }
                point
            })
            .collect(),
    ))
}

/// An ISIN has no hourly series (#702): asking Yahoo would treat it as a ticker.
fn has_no_hourly_series(instrument: &str) -> bool {
    crate::ledger::instrument::normalize_isin(instrument)
        .is_some_and(|isin| !isin.starts_with("XF000"))
}

/// One instrument's hourly EUR prices; none for an ISIN.
async fn hourly(
    state: &AppState,
    instrument: &str,
    from: chrono::NaiveDateTime,
    to: chrono::NaiveDateTime,
) -> Vec<(chrono::NaiveDateTime, Decimal)> {
    if has_no_hourly_series(instrument) {
        return Vec::new();
    }
    state
        .market
        .prices
        .intraday_prices_eur(instrument, from, to)
        .await
}
