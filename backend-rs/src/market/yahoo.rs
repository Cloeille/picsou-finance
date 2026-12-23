//! YahooFinancePriceProvider: stock and ETF quotes, FX pairs, daily and hourly series, dividend
//! history and the symbol catalog (SymbolCatalogPort), all from the unauthenticated chart and
//! search endpoints.
//!
//! Prices are converted to EUR with Yahoo's own {CURRENCY}EUR=X pair, cached 15 minutes (a miss
//! 60 seconds). London pence (GBp, GBX) is GBP/100.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Offset, Utc};
use futures::stream::{self, StreamExt};
use percent_encoding::{AsciiSet, CONTROLS, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use rust_decimal::Decimal;
use serde_json::Value;
use tokio::sync::watch;

use crate::clock::AppClock;
use crate::ledger::decimal::{HALF_UP, divide, set_scale};
use crate::ledger::instrument::normalize_isin;
use crate::ledger::providers;

use super::cooldown::YahooCooldown;
use super::num::{self, json_double, json_i64};
use super::splits::{self, SplitReading};

const TIMEOUT: Duration = Duration::from_secs(10);
/// The symbol-catalog calls run on write paths, where a verification is worth less than a price.
const VERIFY_TIMEOUT: Duration = Duration::from_secs(3);
const SERIES_TIMEOUT: Duration = Duration::from_secs(15);
/// Dividend events kept per ticker, newest ex-dates.
pub const MAX_DIVIDEND_EVENTS: usize = 200;
const FX_CACHE_TTL: chrono::Duration = chrono::Duration::minutes(15);
const FX_MISS_CACHE_TTL: chrono::Duration = chrono::Duration::seconds(60);
/// Maximum concurrent Yahoo chart fetches inside one `prices_eur` batch.
/// Keeps latency low on multi-ticker portfolios without triggering Yahoo burst rate limits.
const PRICE_LOOKUPS_IN_FLIGHT: usize = 4;

/// The tickers Yahoo defers to CoinGecko.
const CRYPTO_TICKERS: [&str; 10] = [
    "BTC", "ETH", "SOL", "BNB", "ADA", "XRP", "DOGE", "DOT", "MATIC", "AVAX",
];

static SYMBOL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:\^[A-Z0-9][A-Z0-9.=-]{0,18}|[A-Z0-9][A-Z0-9.=-]{0,19})$").expect("regex")
});
static ISIN_SHAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Z]{2}[A-Z0-9]{9}[A-Z0-9]$").expect("regex"));

/// Yahoo's sector as the key the breakdowns use: lower-cased and underscored.
fn sector_key(sector: &str) -> String {
    sector.to_lowercase().replace(' ', "_")
}

/// The first sector the search quotes carry, as Yahoo spells it.
fn listing_sector(quotes: &[Value]) -> Option<&str> {
    quotes
        .iter()
        .filter_map(|q| q.get("sector").and_then(Value::as_str))
        .map(str::trim)
        .find(|sector| !sector.is_empty())
}

/// What Spring's URI template encoding escapes in a path variable.
pub(crate) const PATH_SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');
/// A query value: everything but the unreserved characters.
pub(crate) const QUERY_VALUE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// A rate or a miss, and when it was read.
type CachedRate = (Option<Decimal>, DateTime<Utc>);

/// A failed Yahoo call.
#[derive(Debug, thiserror::Error)]
pub enum YahooError {
    #[error("HTTP {status}")]
    Status {
        status: u16,
        retry_after: Option<String>,
    },
    #[error("{0}")]
    Transport(String),
}

impl YahooError {
    fn is_rate_limited(&self) -> bool {
        matches!(self, Self::Status { status: 429, .. })
    }
}

/// What Yahoo knows about a ticker's dividends: an empty list means the symbol pays nothing.
/// Amounts are in currency, not euros.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DividendHistory {
    pub currency: Option<String>,
    pub events: Vec<DividendPoint>,
}

/// One ex-date and its cash amount in the history's currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DividendPoint {
    pub ex_date: NaiveDate,
    pub amount: Decimal,
}

/// What a quote probe can conclude; Unavailable is "cannot tell", never "no".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteProbe {
    Quoted,
    UnknownSymbol,
    Unavailable,
}

/// A symbol Yahoo carries, with the name it displays for it (SymbolCatalogPort.SymbolMatch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolMatch {
    pub symbol: String,
    pub name: Option<String>,
}

/// A listing's last price in its own trading currency, as Yahoo reports it (ListingQuote).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingQuote {
    pub price: Decimal,
    pub currency: Option<String>,
    pub as_of: Option<NaiveDate>,
}

#[derive(Clone, Debug)]
enum FxFlight {
    Pending,
    Done(Option<Decimal>),
    RateLimited(Option<String>),
    Cancelled,
}

struct FxFlightGuard<'a> {
    map: &'a Mutex<HashMap<String, watch::Sender<FxFlight>>>,
    currency: String,
    tx: Option<watch::Sender<FxFlight>>,
}

impl<'a> FxFlightGuard<'a> {
    fn complete(mut self, state: FxFlight) {
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(&self.currency);
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(state);
        }
    }
}

impl Drop for FxFlightGuard<'_> {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(&self.currency);
            let _ = tx.send(FxFlight::Cancelled);
        }
    }
}

/// The instance's Yahoo Finance client (state.market.yahoo()).
#[derive(Debug)]
pub struct YahooFinance {
    http: reqwest::Client,
    base_url: String,
    cooldown: Arc<YahooCooldown>,
    clock: AppClock,
    fx_cache: Mutex<HashMap<String, CachedRate>>,
    fx_in_flight: Mutex<HashMap<String, watch::Sender<FxFlight>>>,
}

impl YahooFinance {
    pub fn new(
        http: reqwest::Client,
        base_url: &str,
        cooldown: Arc<YahooCooldown>,
        clock: AppClock,
    ) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
            cooldown,
            clock,
            fx_cache: Mutex::new(HashMap::new()),
            fx_in_flight: Mutex::new(HashMap::new()),
        }
    }

    /// The cooldown this client arms on a 429.
    pub fn cooldown(&self) -> &Arc<YahooCooldown> {
        &self.cooldown
    }

    /// Whether the ticker is a symbol Yahoo can be asked for: not a coin CoinGecko prices, not an
    /// ISIN, and within the chart endpoint's symbol syntax.
    pub fn supports(ticker: &str) -> bool {
        if ticker.trim().is_empty() {
            return false;
        }
        let upper = ticker.to_uppercase();
        if CRYPTO_TICKERS.contains(&upper.as_str()) {
            return false;
        }
        if providers::is_fund_code(&upper) {
            return false;
        }
        if upper.chars().count() == 12 && ISIN_SHAPE.is_match(&upper) {
            return false;
        }
        SYMBOL.is_match(&upper)
    }

    async fn get_json(&self, path_and_query: &str, timeout: Duration) -> Result<Value, YahooError> {
        let response = self
            .http
            .get(format!("{}{path_and_query}", self.base_url))
            .header("Accept", "application/json")
            .header("User-Agent", "Mozilla/5.0")
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| YahooError::Transport(transport_message(&e)))?;
        let status = response.status();
        if !status.is_success() {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            return Err(YahooError::Status {
                status: status.as_u16(),
                retry_after,
            });
        }
        response
            .json::<Value>()
            .await
            .map_err(|_| YahooError::Transport("unreadable response body".to_owned()))
    }

    /// The first chart result, None when the payload carries none.
    async fn fetch_chart(
        &self,
        symbol: &str,
        query: &str,
        timeout: Duration,
    ) -> Result<Option<Value>, YahooError> {
        let path = format!(
            "/v8/finance/chart/{}?{query}",
            utf8_percent_encode(symbol, PATH_SEGMENT)
        );
        let body = self.get_json(&path, timeout).await?;
        Ok(body
            .get("chart")
            .and_then(|c| c.get("result"))
            .and_then(Value::as_array)
            .and_then(|r| r.first())
            .filter(|r| !r.is_null())
            .cloned())
    }

    /// getPricesEur: EUR prices of the supported tickers, up to `PRICE_LOOKUPS_IN_FLIGHT`
    /// chart calls in flight at once. A failure is a missing price; a 429 arms the shared
    /// cooldown (which `prices_eur` never reads on entry so logo lookups cannot block prices)
    /// and stops dispatching the remaining tickers in this batch.
    pub async fn prices_eur(&self, tickers: &BTreeSet<String>) -> HashMap<String, Decimal> {
        let supported: Vec<String> = tickers
            .iter()
            .filter(|t| Self::supports(t))
            .map(|t| t.to_uppercase())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut result = HashMap::new();
        if supported.is_empty() {
            return result;
        }
        let rate_limited = AtomicBool::new(false);
        let mut fetches = stream::iter(supported)
            .map(|ticker| {
                let rate_limited = &rate_limited;
                async move {
                    if rate_limited.load(Ordering::Acquire) {
                        return (ticker, None, false);
                    }
                    match self.single_price(&ticker).await {
                        Ok(price) => (ticker, price, false),
                        Err(e) => {
                            let is_429 = if let YahooError::Status {
                                status: 429,
                                retry_after,
                            } = &e
                            {
                                self.cooldown.arm(retry_after.as_deref());
                                rate_limited.store(true, Ordering::Release);
                                true
                            } else {
                                false
                            };
                            tracing::warn!(
                                "Yahoo Finance price fetch failed for {}: {e}",
                                safe(&ticker)
                            );
                            (ticker, None, is_429)
                        }
                    }
                }
            })
            .buffer_unordered(PRICE_LOOKUPS_IN_FLIGHT);
        while let Some((ticker, price, is_429)) = fetches.next().await {
            if let Some(price) = price {
                result.insert(ticker, price);
            }
            if is_429 || rate_limited.load(Ordering::Acquire) {
                break;
            }
        }
        result
    }

    async fn single_price(&self, ticker: &str) -> Result<Option<Decimal>, YahooError> {
        let Some(chart) = self
            .fetch_chart(ticker, "range=1d&interval=1d", TIMEOUT)
            .await?
        else {
            return Ok(None);
        };
        let Some(meta) = chart.get("meta").filter(|m| m.is_object()) else {
            return Ok(None);
        };
        let Some(price) = market_price(meta).filter(|p| *p > Decimal::ZERO) else {
            return Ok(None);
        };
        let currency = meta.get("currency").and_then(Value::as_str);
        match self.fx_rate_to_eur_checked(currency).await? {
            Some(rate) => Ok(Some(price * rate)),
            None => {
                tracing::warn!(
                    "Skipping price {price} in {}: FX rate unavailable",
                    currency.unwrap_or("null")
                );
                Ok(None)
            }
        }
    }

    /// fetchDividendHistory: the dividends Yahoo published over the last two years, by ex-date.
    /// An event missing its amount or date is skipped. A transport failure, 429 included, is an
    /// error, and a 429 arms the cooldown so a weekly pass stops instead of asking forty times.
    pub async fn fetch_dividend_history(
        &self,
        ticker: &str,
    ) -> Result<DividendHistory, YahooError> {
        let chart = match self
            .fetch_chart(ticker, "range=2y&interval=1mo&events=div", SERIES_TIMEOUT)
            .await
        {
            Ok(chart) => chart,
            Err(e) => {
                if let YahooError::Status { retry_after, .. } = &e
                    && e.is_rate_limited()
                {
                    self.cooldown.arm(retry_after.as_deref());
                }
                return Err(e);
            }
        };
        let Some(chart) = chart else {
            return Ok(DividendHistory {
                currency: None,
                events: Vec::new(),
            });
        };
        let currency = chart
            .get("meta")
            .and_then(|m| m.get("currency"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let mut events = Vec::new();
        if let Some(dividends) = chart
            .get("events")
            .and_then(|e| e.get("dividends"))
            .and_then(Value::as_object)
        {
            for event in dividends.values() {
                let amount = event.get("amount").and_then(json_double);
                let date = event.get("date").and_then(json_i64);
                let (Some(amount), Some(date)) = (amount, date) else {
                    continue;
                };
                if amount <= Decimal::ZERO || date <= 0 {
                    continue;
                }
                // Epoch seconds read in UTC: a midnight-UTC ex-date must not move a day back.
                let Some(ex_date) = DateTime::from_timestamp(date, 0).map(|t| t.date_naive())
                else {
                    continue;
                };
                events.push(DividendPoint { ex_date, amount });
            }
        }
        events.sort_by_key(|p| p.ex_date);
        if events.len() > MAX_DIVIDEND_EVENTS {
            events.drain(..events.len() - MAX_DIVIDEND_EVENTS);
        }
        Ok(DividendHistory { currency, events })
    }

    /// hasQuote: whether Yahoo quotes the ticker; false on any failure.
    pub async fn has_quote(&self, ticker: &str) -> bool {
        Self::supports(ticker) && self.probe_quote(ticker).await == QuoteProbe::Quoted
    }

    /// probeQuote: Quoted, UnknownSymbol (404 or an empty chart) or Unavailable (could not ask,
    /// or no positive price). Nothing is sent while the cooldown is active; no supports() gate.
    pub async fn probe_quote(&self, ticker: &str) -> QuoteProbe {
        if self.cooldown.active() {
            return QuoteProbe::Unavailable;
        }
        match self
            .fetch_chart(ticker, "range=1d&interval=1d", VERIFY_TIMEOUT)
            .await
        {
            Ok(None) => QuoteProbe::UnknownSymbol,
            Ok(Some(chart)) => match chart.get("meta").filter(|m| m.is_object()) {
                None => QuoteProbe::Unavailable,
                Some(meta) => {
                    if market_price(meta).is_some_and(|p| p > Decimal::ZERO) {
                        QuoteProbe::Quoted
                    } else {
                        QuoteProbe::Unavailable
                    }
                }
            },
            Err(e) => {
                if let YahooError::Status {
                    status,
                    retry_after,
                } = &e
                {
                    if *status == 404 {
                        return QuoteProbe::UnknownSymbol;
                    }
                    if *status == 429 {
                        self.cooldown.arm(retry_after.as_deref());
                    }
                }
                tracing::debug!("Yahoo quote probe failed for {}: {e}", safe(ticker));
                QuoteProbe::Unavailable
            }
        }
    }

    async fn search(&self, query: &str) -> Result<Vec<Value>, YahooError> {
        let path = format!(
            "/v1/finance/search?q={}&quotesCount=6&newsCount=0&listsCount=0&enableFuzzyQuery=false",
            utf8_percent_encode(query, QUERY_VALUE)
        );
        let body = self.get_json(&path, VERIFY_TIMEOUT).await?;
        Ok(body
            .get("quotes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// searchSymbols: Yahoo's own matches for a query (an ISIN), in its relevance order, limited
    /// to entries it indexes itself and symbols this client can request. Empty on failure, and
    /// while the cooldown is armed (nothing is sent); a 429 arms it, as for the quote probe.
    pub async fn search_symbols(&self, query: &str) -> Vec<SymbolMatch> {
        if query.trim().is_empty() || self.cooldown.active() {
            return Vec::new();
        }
        let quotes = match self.search(query).await {
            Ok(quotes) => quotes,
            Err(e) => {
                if let YahooError::Status { retry_after, .. } = &e
                    && e.is_rate_limited()
                {
                    self.cooldown.arm(retry_after.as_deref());
                }
                tracing::debug!("Yahoo symbol search failed for {}: {e}", safe(query));
                return Vec::new();
            }
        };
        quotes
            .iter()
            .filter(|q| q.get("isYahooFinance").and_then(Value::as_bool) == Some(true))
            .filter_map(|q| {
                let symbol = q.get("symbol").and_then(Value::as_str)?;
                if !Self::supports(symbol) {
                    return None;
                }
                let name = q
                    .get("longname")
                    .and_then(Value::as_str)
                    .or_else(|| q.get("shortname").and_then(Value::as_str))
                    .map(str::to_owned);
                Some(SymbolMatch {
                    symbol: symbol.to_uppercase(),
                    name,
                })
            })
            .collect()
    }

    /// listingQuote: the last price of `symbol` in its own trading currency. Unlike `prices_eur`
    /// the currency is returned rather than converted away, so a caller can check that a listing
    /// trades in the currency it expects before trusting it. `Ok(None)` when Yahoo has no data
    /// or does not know the symbol, `Err` when it did not answer; a 429 arms the cooldown.
    pub async fn listing_quote(&self, symbol: &str) -> Result<Option<ListingQuote>, YahooError> {
        if !Self::supports(symbol) {
            return Ok(None);
        }
        let chart = match self
            .fetch_chart(symbol, "range=1d&interval=1d", VERIFY_TIMEOUT)
            .await
        {
            Ok(Some(chart)) => chart,
            Ok(None) => return Ok(None),
            Err(e) => {
                if let YahooError::Status {
                    status: 429,
                    retry_after,
                } = &e
                {
                    self.cooldown.arm(retry_after.as_deref());
                }
                if matches!(e, YahooError::Status { status: 404, .. }) {
                    return Ok(None);
                }
                tracing::debug!("Yahoo listing quote failed for {}: {e}", safe(symbol));
                return Err(e);
            }
        };
        let Some(meta) = chart.get("meta").filter(|m| m.is_object()) else {
            return Ok(None);
        };
        let Some(price) = market_price(meta).filter(|p| *p > Decimal::ZERO) else {
            return Ok(None);
        };
        let zone = self.clock.zone();
        let as_of = chart
            .get("timestamp")
            .and_then(Value::as_array)
            .and_then(|stamps| stamps.last())
            .and_then(json_i64)
            .and_then(|epoch| local_time(epoch, zone))
            .map(|at| at.date());
        Ok(Some(ListingQuote {
            price,
            currency: meta
                .get("currency")
                .and_then(Value::as_str)
                .map(str::to_owned),
            as_of,
        }))
    }

    /// EquityProfileProvider.fetch: the sector key (Yahoo's taxonomy, lower-cased and
    /// underscored) of the search quote whose symbol is the ticker itself, never quotes[0].
    /// For a line held under its ISIN, the sector of the listing Yahoo indexes under that ISIN.
    /// The caller builds EquityProfile(sector, null, "Yahoo Finance", false) from it.
    pub async fn equity_sector(&self, ticker: &str) -> Option<String> {
        let quotes = if let Some(isin) = normalize_isin(ticker) {
            self.isin_listings(&isin).await?
        } else {
            if !Self::supports(ticker) {
                return None;
            }
            let mut quotes = self.profile_search(ticker).await?;
            quotes.retain(|q| {
                q.get("symbol")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case(ticker))
            });
            quotes
        };
        listing_sector(&quotes).map(sector_key)
    }

    /// What Yahoo indexes under an ISIN, for a line held under its ISIN (the chart endpoint
    /// `instrument_type` reads takes no ISIN): the security's instrument type ("EQUITY", "ETF",
    /// "MUTUALFUND"...) and the sector key its listings carry, read from one answer. Yahoo files
    /// an exchange-traded commodity or note as a share on some exchanges, so a fund on any listing
    /// is a fund, and "EQUITY" is believed only when a listing carries the sector a share's has.
    /// None when `isin` is not one, on failure, without a match or when nothing says what the
    /// security is.
    pub async fn isin_listing(&self, isin: &str) -> Option<(String, Option<String>)> {
        let listings = self.isin_listings(isin).await?;
        let kinds: Vec<&str> = listings
            .iter()
            .filter_map(|q| q.get("quoteType").and_then(Value::as_str))
            .map(str::trim)
            .filter(|kind| !kind.is_empty())
            .collect();
        let kind = kinds
            .iter()
            .find(|kind| {
                ["ETF", "MUTUALFUND"]
                    .iter()
                    .any(|f| kind.eq_ignore_ascii_case(f))
            })
            .or(kinds.first())?;
        let sector = listing_sector(&listings).map(sector_key);
        if kind.eq_ignore_ascii_case("EQUITY") && sector.is_none() {
            return None;
        }
        Some(((*kind).to_owned(), sector))
    }

    /// The quotes Yahoo indexes itself under an ISIN, in its relevance order: an ISIN names one
    /// security, so each of them is a listing of it. None when `isin` is not one (its check digit
    /// included: a 12-character symbol is not searched as an ISIN) or the search failed.
    async fn isin_listings(&self, isin: &str) -> Option<Vec<Value>> {
        let isin = normalize_isin(isin)?;
        let mut quotes = self.profile_search(&isin).await?;
        quotes.retain(|q| q.get("isYahooFinance").and_then(Value::as_bool) == Some(true));
        Some(quotes)
    }

    /// `search` for a profile lookup: None on failure, a 429 arming the cooldown.
    async fn profile_search(&self, query: &str) -> Option<Vec<Value>> {
        match self.search(query).await {
            Ok(quotes) => Some(quotes),
            Err(e) => {
                if let YahooError::Status { retry_after, .. } = &e
                    && e.is_rate_limited()
                {
                    self.cooldown.arm(retry_after.as_deref());
                }
                tracing::debug!("Yahoo equity profile fetch failed for {}: {e}", safe(query));
                None
            }
        }
    }

    /// getInstrumentType: "ETF", "EQUITY", "MUTUALFUND"... from the chart meta; None when
    /// unavailable.
    pub async fn instrument_type(&self, ticker: &str) -> Option<String> {
        if !Self::supports(ticker) {
            return None;
        }
        match self
            .fetch_chart(ticker, "range=1d&interval=1d", TIMEOUT)
            .await
        {
            Ok(chart) => chart?
                .get("meta")?
                .get("instrumentType")?
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned),
            Err(e) => {
                if let YahooError::Status { retry_after, .. } = &e
                    && e.is_rate_limited()
                {
                    self.cooldown.arm(retry_after.as_deref());
                }
                tracing::debug!(
                    "Yahoo instrumentType fetch failed for {}: {e}",
                    safe(ticker)
                );
                None
            }
        }
    }

    /// getFxRateToEur: EUR per unit of the currency. One for EUR, a blank or absent currency;
    /// GBp and GBX are GBP/100 at scale 10 half-up; None when the pair cannot be read.
    pub async fn fx_rate_to_eur(&self, currency: Option<&str>) -> Option<Decimal> {
        self.fx_rate_to_eur_checked(currency).await.ok().flatten()
    }

    async fn fx_rate_to_eur_checked(
        &self,
        currency: Option<&str>,
    ) -> Result<Option<Decimal>, YahooError> {
        let Some(currency) = currency.filter(|c| !c.trim().is_empty()) else {
            return Ok(Some(Decimal::ONE));
        };
        if currency.eq_ignore_ascii_case("EUR") {
            return Ok(Some(Decimal::ONE));
        }
        if currency == "GBp" || currency.eq_ignore_ascii_case("GBX") {
            let Some(gbp) = self.cached_fx_checked("GBP").await? else {
                return Ok(None);
            };
            return Ok(Some(divide(gbp, Decimal::from(100), 10, HALF_UP)));
        }
        self.cached_fx_checked(&currency.to_uppercase()).await
    }

    fn store_fx_cache(&self, upper: &str, rate: Option<Decimal>) -> Option<Decimal> {
        let fetched_at = self.clock.now();
        let mut cache = self.fx_cache.lock().unwrap_or_else(|e| e.into_inner());
        // Never let a late miss overwrite a fresh hit written by a concurrent caller.
        if rate.is_none()
            && let Some((Some(existing), at)) = cache.get(upper)
            && fetched_at < *at + FX_CACHE_TTL
        {
            return Some(*existing);
        }
        cache.insert(upper.to_owned(), (rate, fetched_at));
        rate
    }

    async fn cached_fx_checked(&self, upper: &str) -> Result<Option<Decimal>, YahooError> {
        loop {
            let role = {
                // Lock order is strictly `fx_in_flight` -> `fx_cache`.
                let mut flights = self.fx_in_flight.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(tx) = flights.get(upper) {
                    Err(tx.subscribe())
                } else {
                    let now = self.clock.now();
                    let cached = {
                        let cache = self.fx_cache.lock().unwrap_or_else(|e| e.into_inner());
                        cache.get(upper).and_then(|(rate, at)| {
                            let ttl = if rate.is_some() {
                                FX_CACHE_TTL
                            } else {
                                FX_MISS_CACHE_TTL
                            };
                            (now < *at + ttl).then_some(*rate)
                        })
                    };
                    if let Some(rate) = cached {
                        return Ok(rate);
                    }
                    let (tx, _rx) = watch::channel(FxFlight::Pending);
                    flights.insert(upper.to_owned(), tx.clone());
                    Ok(tx)
                }
            };

            let tx = match role {
                Ok(tx) => tx,
                Err(mut rx) => {
                    let state = rx
                        .wait_for(|s| !matches!(s, FxFlight::Pending))
                        .await
                        .map(|s| s.clone())
                        .unwrap_or(FxFlight::Cancelled);
                    match state {
                        FxFlight::Done(rate) => return Ok(rate),
                        FxFlight::RateLimited(retry_after) => {
                            return Err(YahooError::Status {
                                status: 429,
                                retry_after,
                            });
                        }
                        FxFlight::Cancelled | FxFlight::Pending => continue,
                    }
                }
            };

            let guard = FxFlightGuard {
                map: &self.fx_in_flight,
                currency: upper.to_owned(),
                tx: Some(tx),
            };
            match self.fetch_fx_rate(upper).await {
                Ok(rate) => {
                    let stored = self.store_fx_cache(upper, rate);
                    guard.complete(FxFlight::Done(stored));
                    return Ok(stored);
                }
                Err(YahooError::Status {
                    status: 429,
                    retry_after,
                }) => {
                    // Cache the miss for `FX_MISS_CACHE_TTL` so follow-up calls (e.g.
                    // `close_series_eur`) do not keep hitting the rate-limited FX pair, while
                    // still propagating 429 so `prices_eur` bails out early.
                    let _ = self.store_fx_cache(upper, None);
                    guard.complete(FxFlight::RateLimited(retry_after.clone()));
                    return Err(YahooError::Status {
                        status: 429,
                        retry_after,
                    });
                }
                Err(e) => {
                    guard.complete(FxFlight::Done(None));
                    return Err(e);
                }
            }
        }
    }

    async fn fetch_fx_rate(&self, currency: &str) -> Result<Option<Decimal>, YahooError> {
        let pair = format!("{currency}EUR=X");
        match self
            .fetch_chart(&pair, "range=1d&interval=1d", TIMEOUT)
            .await
        {
            Ok(chart) => Ok(chart
                .as_ref()
                .and_then(|c| c.get("meta"))
                .filter(|m| m.is_object())
                .and_then(market_price)
                .filter(|r| *r > Decimal::ZERO)),
            Err(e) => {
                if let YahooError::Status {
                    status: 429,
                    retry_after,
                } = &e
                {
                    self.cooldown.arm(retry_after.as_deref());
                    tracing::warn!("FX fetch rate-limited for {pair}: {e}");
                    return Err(e);
                }
                tracing::debug!("FX fetch failed for {pair}: {e}");
                Ok(None)
            }
        }
    }

    /// The chart's close series in EUR (today's rate for every point), scale 8 half-up; empty when
    /// the FX rate is unavailable.
    async fn close_series_eur<K: PartialEq>(
        &self,
        chart: Option<Value>,
        ticker: &str,
        series_name: &str,
        key_of: impl Fn(i64) -> Option<K>,
        in_range: impl Fn(&K) -> bool,
    ) -> Vec<(K, Decimal)> {
        let Some(chart) = chart else {
            return Vec::new();
        };
        let Some(timestamps) = chart.get("timestamp").and_then(Value::as_array) else {
            return Vec::new();
        };
        let Some(closes) = chart
            .get("indicators")
            .and_then(|i| i.get("quote"))
            .and_then(Value::as_array)
            .and_then(|q| q.first())
            .and_then(|q| q.get("close"))
            .and_then(Value::as_array)
        else {
            return Vec::new();
        };
        let meta = chart.get("meta").filter(|m| m.is_object());
        let fx = match meta {
            Some(meta) => {
                let currency = meta.get("currency").and_then(Value::as_str);
                let rate = self.fx_rate_to_eur(currency).await;
                if rate.is_none() {
                    tracing::warn!(
                        "Skipping {series_name} series for {}: FX rate unavailable for {}",
                        safe(ticker),
                        safe(currency.unwrap_or("null"))
                    );
                    return Vec::new();
                }
                rate
            }
            None => Some(Decimal::ONE),
        };
        let fx = fx.unwrap_or(Decimal::ONE);
        let mut prices = Vec::new();
        for (timestamp, close) in timestamps.iter().zip(closes.iter()) {
            let Some(close) = json_double(close).filter(|c| *c > Decimal::ZERO) else {
                continue;
            };
            let Some(key) = json_i64(timestamp).and_then(&key_of) else {
                continue;
            };
            if in_range(&key) {
                num::put(&mut prices, key, set_scale(close * fx, 8, HALF_UP));
            }
        }
        prices
    }

    /// getIntradayPricesEur: hourly closes of the last day within [from, to], in local time.
    pub async fn intraday_prices_eur(
        &self,
        ticker: &str,
        from: NaiveDateTime,
        to: NaiveDateTime,
    ) -> Vec<(NaiveDateTime, Decimal)> {
        if !Self::supports(ticker) {
            return Vec::new();
        }
        match self
            .fetch_chart(ticker, "range=1d&interval=1h", SERIES_TIMEOUT)
            .await
        {
            Ok(chart) => {
                let zone = self.clock.zone();
                self.close_series_eur(
                    chart,
                    ticker,
                    "intraday",
                    |epoch| local_time(epoch, zone),
                    |at| *at >= from && *at <= to,
                )
                .await
            }
            Err(e) => {
                tracing::warn!(
                    "Yahoo intraday price fetch failed for {}: {e}",
                    safe(ticker)
                );
                Vec::new()
            }
        }
    }

    /// getHistoricalPricesEur: daily closes within [from, to], from the smallest Yahoo range that
    /// covers them.
    pub async fn historical_prices_eur(
        &self,
        ticker: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Vec<(NaiveDate, Decimal)> {
        self.historical_series_eur(ticker, from, to).await.0
    }

    /// [`Self::historical_prices_eur`] with the splits the same answer lists: None when Yahoo did
    /// not answer or the window stops before today, which says nothing about later splits.
    pub async fn historical_series_eur(
        &self,
        ticker: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> (Vec<(NaiveDate, Decimal)>, Option<SplitReading>) {
        self.closes_eur(ticker, None, from, to)
            .await
            .unwrap_or_default()
    }

    /// `historical_series_eur` of a listing that must trade in `reference`: None when the answer
    /// is in another currency, or names none.
    pub async fn listing_series_eur(
        &self,
        symbol: &str,
        reference: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Option<(Vec<(NaiveDate, Decimal)>, Option<SplitReading>)> {
        self.closes_eur(symbol, Some(reference), from, to).await
    }

    async fn closes_eur(
        &self,
        ticker: &str,
        reference: Option<&str>,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Option<(Vec<(NaiveDate, Decimal)>, Option<SplitReading>)> {
        if !Self::supports(ticker) {
            return Some((Vec::new(), None));
        }
        let days = (to - from).num_days() + 1;
        let window = match days {
            ..=7 => "range=5d".to_owned(),
            8..=30 => "range=1mo".to_owned(),
            31..=90 => "range=3mo".to_owned(),
            91..=365 => "range=1y".to_owned(),
            // Named ranges stop at five years. Bound a longer series by local midnights
            // so the day used for each bar matches the application's calendar.
            _ => {
                let zone = self.clock.zone();
                let start = super::history_request_start(from);
                format!(
                    "period1={}&period2={}",
                    super::coingecko::local_start_of_day_epoch(zone, start),
                    super::coingecko::local_start_of_day_epoch(zone, to + chrono::Days::new(1))
                )
            }
        };
        match self
            .fetch_chart(
                ticker,
                &format!("{window}&interval=1d&events=split"),
                SERIES_TIMEOUT,
            )
            .await
        {
            Ok(chart) => {
                if let (Some(reference), Some(chart)) = (reference, &chart) {
                    let currency = chart
                        .get("meta")
                        .and_then(|meta| meta.get("currency"))
                        .and_then(Value::as_str);
                    if !super::isin_prices::trades_in(currency, reference) {
                        tracing::warn!(
                            "Refusing the Yahoo history of {}: quoted in {}, not in {reference}",
                            safe(ticker),
                            safe(currency.unwrap_or("null"))
                        );
                        return None;
                    }
                }
                let zone = self.clock.zone();
                // Before the exchange rate is awaited: the answer is evidence of this day.
                let read_at = self.clock.now();
                let day_of = |epoch| local_time(epoch, zone).map(|at| at.date());
                // A chart without a single bar vouches for nothing. Nor does it for the days before
                // its first one: a named range, or a share listed later. The first day is not
                // vouched for: an exchange ahead of this zone may have opened before the window did.
                let reading = chart
                    .as_ref()
                    .filter(|_| to >= self.clock.today())
                    .and_then(|c| {
                        let first = first_covered(c).and_then(day_of)?;
                        Some(SplitReading {
                            // Yahoo may date a bar at the end of the calendar.
                            from: first.max(from).checked_add_days(chrono::Days::new(1))?,
                            read_at,
                            splits: splits::parse(c, read_at)?,
                        })
                    })
                    .filter(|reading| reading.from <= self.clock.today());
                let series = self
                    .close_series_eur(chart, ticker, "historical", day_of, |date| {
                        *date >= from && *date <= to
                    })
                    .await;
                Some((series, reading))
            }
            Err(e) => {
                tracing::warn!(
                    "Yahoo historical price fetch failed for {}: {e}",
                    safe(ticker)
                );
                Some((Vec::new(), None))
            }
        }
    }

    /// The splits of `ticker` from the month of `from`, or from its first trade when it is listed
    /// later, up to today, in one light monthly chart.
    /// A 429 arms the cooldown; a chart without a bar is an error, never "no split".
    pub async fn split_history(
        &self,
        ticker: &str,
        from: NaiveDate,
    ) -> Result<SplitReading, YahooError> {
        let zone = self.clock.zone();
        // The month boundary: the exact day of a first trade stays here. One day more, for an
        // exchange ahead of this zone, which opens before the day starts here.
        let from = super::history_request_start(from);
        let query = format!(
            "period1={}&period2={}&interval=1mo&events=split",
            super::coingecko::local_start_of_day_epoch(zone, from - chrono::Days::new(1)),
            super::coingecko::local_start_of_day_epoch(
                zone,
                self.clock.today() + chrono::Days::new(1)
            )
        );
        match self.fetch_chart(ticker, &query, SERIES_TIMEOUT).await {
            Ok(chart) => chart
                .and_then(|chart| {
                    let first = local_time(first_covered(&chart)?, zone)?.date();
                    let read_at = self.clock.now();
                    Some(SplitReading {
                        from: first.max(from),
                        read_at,
                        splits: splits::parse(&chart, read_at)?,
                    })
                })
                // A chart that starts after today vouches for no day: it must not start the
                // period known again.
                .filter(|reading| reading.from <= self.clock.today())
                .ok_or_else(|| YahooError::Transport("empty or unreadable chart".to_owned())),
            Err(e) => {
                if let YahooError::Status { retry_after, .. } = &e
                    && e.is_rate_limited()
                {
                    self.cooldown.arm(retry_after.as_deref());
                }
                Err(e)
            }
        }
    }
}

/// A Yahoo timestamp on the clock of `zone`. None at the very end of the calendar, where the UTC
/// time exists and the local one does not: `DateTime::date_naive` panics there.
fn local_time(epoch: i64, zone: chrono_tz::Tz) -> Option<NaiveDateTime> {
    let at = DateTime::from_timestamp(epoch, 0)?;
    let offset = at.with_timezone(&zone).offset().fix();
    at.naive_utc().checked_add_offset(offset)
}

/// The epoch a chart covers from: its first bar, or the first trade when the share was listed after
/// it (a monthly bar is stamped on the 1st). None without a bar.
fn first_covered(chart: &Value) -> Option<i64> {
    let bar = chart.pointer("/timestamp/0").and_then(json_i64)?;
    let listed = chart.pointer("/meta/firstTradeDate").and_then(json_i64);
    Some(listed.map_or(bar, |listed| listed.max(bar)))
}

/// meta.regularMarketPrice as BigDecimal.valueOf(double); Jackson's primitive default is 0.
fn market_price(meta: &Value) -> Option<Decimal> {
    Some(
        meta.get("regularMarketPrice")
            .and_then(json_double)
            .unwrap_or(Decimal::ZERO),
    )
}

/// An upstream failure as a log line, without the URL (it can carry a user's ticker list).
pub(crate) fn transport_message(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "timed out".to_owned()
    } else if error.is_connect() {
        "could not connect".to_owned()
    } else {
        "request failed".to_owned()
    }
}

/// LogSanitizer.safe: control characters out of user data before it reaches a log line.
pub(crate) fn safe(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect()
}
