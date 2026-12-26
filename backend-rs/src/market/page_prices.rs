//! The bounded price reads of a page. A `GET` under /api/ waits for the price sources at most
//! [`PAGE_WAIT`], counted once for the whole request, then answers with the last recorded prices
//! while the lookups go on in a task of their own and fill the caches for the next read. What has
//! nothing to fall back on (no recorded price, no value from the bank, a currency whose rate was
//! never read) waits up to [`NO_FALLBACK_WAIT`], as leaving it out would lower the total. The
//! ticker an account is counted in waits for its lookup to end: without it, the page would show
//! the number of units as euros.
//!
//! Outside a page read (syncs, imports, the daily snapshot, every other write), [`PagePrices`]
//! passes straight through to `PriceService`: a stored figure is never computed from a price the
//! deadline cut short.

use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::Response;
use chrono::{DateTime, NaiveDate, Utc};
use futures::stream::{self, StreamExt};
use rust_decimal::Decimal;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

use super::cooldown::YahooCooldown;
use super::prices::{ISIN_LOOKUPS_IN_FLIGHT, PriceService};
use crate::clock::AppClock;
use crate::db::Db;
use crate::ledger::decimal::{HALF_UP, divide};
use crate::ledger::prices::{MAX_FALLBACK_AGE_DAYS, PriceRead, Quote, RecordedPrices};
use crate::ledger::sync_values::java_is_blank;

/// How long a page waits for prices it can do without.
pub const PAGE_WAIT: Duration = Duration::from_secs(2);
/// How long it waits for a price or a rate nothing can stand in for.
pub const NO_FALLBACK_WAIT: Duration = Duration::from_secs(10);
/// What an answer already in memory needs to come back once the page's wait is spent.
const WARM_ANSWER: Duration = Duration::from_millis(100);
/// Requests for tickers one page has in flight at most, as `YahooFinance::prices_eur`.
const TICKER_LOOKUPS_IN_FLIGHT: usize = 4;
/// Set on the response of a page read that left lookups running: the figures may be a few
/// seconds from newer ones, and asking again shortly is worth it.
pub const PENDING_HEADER: HeaderName = HeaderName::from_static("x-prices-pending");

tokio::task_local! {
    static PAGE_READ: Arc<PageRead>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Kind {
    Ticker,
    Crypto,
    Isin,
}

/// One request's patience, and the answers it already gave: each price is settled once, so the
/// lines and the total of one response agree, and a lookup given up on is not waited for again.
pub struct PageRead {
    wait: Duration,
    no_fallback_wait: Duration,
    started: OnceLock<Instant>,
    quotes: Mutex<HashMap<(Kind, String), Option<Quote>>>,
    rates: Mutex<HashMap<String, Option<Decimal>>>,
    pending: AtomicBool,
}

impl PageRead {
    pub fn new(wait: Duration, no_fallback_wait: Duration) -> Arc<Self> {
        Arc::new(Self {
            wait,
            no_fallback_wait,
            started: OnceLock::new(),
            quotes: Mutex::new(HashMap::new()),
            rates: Mutex::new(HashMap::new()),
            pending: AtomicBool::new(false),
        })
    }

    /// Runs `read` with its price lookups bounded by this one deadline.
    pub async fn scope<F: Future>(self: &Arc<Self>, read: F) -> F::Output {
        PAGE_READ.scope(self.clone(), read).await
    }

    /// Whether a lookup was still running when the read stopped waiting for it.
    pub fn pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    /// The clock starts with the first price asked for, not with the request.
    fn started(&self) -> Instant {
        *self.started.get_or_init(Instant::now)
    }

    /// Never in the past: what a cache holds still gets the moment it takes to come back. Read it
    /// once per wait, or each answer would grant that moment again.
    fn deadline(&self) -> Instant {
        (self.started() + self.wait).max(Instant::now() + WARM_ANSWER)
    }

    /// Counted from each question, not from the first: a price nothing stands in for must not be
    /// given up on because another, asked before it, was slow. Read it once, when asking.
    fn last_deadline(&self) -> Instant {
        Instant::now() + self.no_fallback_wait
    }

    fn left_running(&self) {
        self.pending.store(true, Ordering::Release);
    }
}

fn current() -> Option<Arc<PageRead>> {
    PAGE_READ.try_with(Arc::clone).ok()
}

/// Bounds the price lookups of every page read. A write keeps the full patience.
pub async fn bound_page_reads(request: Request, next: Next) -> Response {
    if request.method() != Method::GET || !request.uri().path().starts_with("/api/") {
        return next.run(request).await;
    }
    let page = PageRead::new(PAGE_WAIT, NO_FALLBACK_WAIT);
    let mut response = page.scope(next.run(request)).await;
    if page.pending() {
        response
            .headers_mut()
            .insert(PENDING_HEADER, HeaderValue::from_static("true"));
    }
    response
}

/// Awaits `lookup`, or in a page read at most its deadline: None then, and the lookup runs on.
pub async fn within_page_wait<T, F>(lookup: F) -> Option<T>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let Some(page) = current() else {
        return Some(lookup.await);
    };
    match timeout_at(page.deadline(), tokio::spawn(lookup)).await {
        Ok(answer) => answer.ok(),
        Err(_) => {
            page.left_running();
            None
        }
    }
}

/// `within_page_wait` for a lookup that does not share its requests: a page read waits for the
/// one `running` rather than starting another.
pub async fn one_at_a_time<T, F>(running: &Arc<tokio::sync::Mutex<()>>, lookup: F) -> Option<T>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let Some(page) = current() else {
        return Some(lookup.await);
    };
    let Ok(turn) = timeout_at(page.deadline(), running.clone().lock_owned()).await else {
        page.left_running();
        return None;
    };
    within_page_wait(async move {
        let answer = lookup.await;
        drop(turn);
        answer
    })
    .await
}

/// The last EUR rate read for each currency, and when. No rate is stored in the database.
type LastRates = Arc<Mutex<HashMap<String, (Decimal, DateTime<Utc>)>>>;

/// The ledger's `PriceRead`: `PriceService`, bounded inside a page read.
pub struct PagePrices {
    db: Db,
    clock: AppClock,
    prices: Arc<PriceService>,
    recorded: RecordedPrices,
    cooldown: Arc<YahooCooldown>,
    last_rates: LastRates,
}

impl PagePrices {
    pub fn new(
        db: Db,
        clock: AppClock,
        prices: Arc<PriceService>,
        cooldown: Arc<YahooCooldown>,
    ) -> Self {
        Self {
            recorded: RecordedPrices::new(db.clone()),
            db,
            clock,
            prices,
            cooldown,
            last_rates: LastRates::default(),
        }
    }

    async fn recorded(
        &self,
        kind: Kind,
        keys: &BTreeSet<String>,
        today: NaiveDate,
    ) -> HashMap<String, Quote> {
        match kind {
            Kind::Isin => self.recorded.isin_quotes(keys, today).await,
            _ => {
                self.recorded
                    .quotes(keys, kind == Kind::Crypto, today)
                    .await
            }
        }
    }

    /// Looks the keys up in a task of its own, which outlives the request: `PriceService` caches
    /// each answer and shares a lookup already in flight, so ten pages cost one. The keys without
    /// a `recorded` price go first, those that `units` counts an account in before all: they are the
    /// ones a page cannot do without.
    fn look_up(
        &self,
        kind: Kind,
        keys: BTreeSet<String>,
        recorded: BTreeSet<String>,
        units: BTreeSet<String>,
        today: NaiveDate,
    ) -> mpsc::UnboundedReceiver<(String, Option<Quote>)> {
        let (answers, receiver) = mpsc::unbounded_channel();
        let prices = self.prices.clone();
        let cooldown = self.cooldown.clone();
        let recorded_prices = self.recorded.clone();
        tokio::spawn(async move {
            let prices = &prices;
            if kind == Kind::Isin {
                let (dated, bare): (Vec<_>, Vec<_>) =
                    keys.into_iter().partition(|isin| recorded.contains(isin));
                let mut quotes = stream::iter(bare.into_iter().chain(dated))
                    .map(|isin| async move {
                        let one = BTreeSet::from([isin.clone()]);
                        let quote = prices.isin_quotes(&one, today).await.remove(&isin);
                        (isin, quote)
                    })
                    .buffer_unordered(ISIN_LOOKUPS_IN_FLIGHT);
                while let Some(answer) = quotes.next().await {
                    let _ = answers.send(answer);
                }
            } else {
                let crypto = kind == Kind::Crypto;
                let mut groups = prices.by_request(keys, crypto).await;
                groups.sort_by_key(|(group, _)| {
                    (group.is_disjoint(&units), group.is_subset(&recorded))
                });
                let (cooldown, dated, recorded_prices) = (&cooldown, &recorded, &recorded_prices);
                let mut lookups = stream::iter(groups)
                    .map(|(group, on_yahoo)| async move {
                        // Once Yahoo asks for a pause, only what a page cannot do without is asked.
                        let spare = on_yahoo && cooldown.active() && group.is_subset(dated);
                        let quotes = if spare {
                            recorded_prices.quotes(&group, crypto, today).await
                        } else {
                            prices.quotes(&group, crypto, today).await
                        };
                        (group, quotes)
                    })
                    .buffer_unordered(TICKER_LOOKUPS_IN_FLIGHT);
                while let Some((group, mut quotes)) = lookups.next().await {
                    for key in group {
                        let quote = quotes.remove(&key);
                        let _ = answers.send((key, quote));
                    }
                }
            }
        });
        receiver
    }

    /// The tickers an account is itself counted in: `to_eur` returns its balance unconverted when
    /// such a ticker has no quote.
    async fn units_of_accounts(&self, tickers: &BTreeSet<String>) -> BTreeSet<String> {
        let keys: Vec<&str> = tickers.iter().map(String::as_str).collect();
        let rows: sqlx::Result<Vec<String>> = crate::db::query_scalar(
            "SELECT DISTINCT upper(ticker) FROM account \
             WHERE upper(ticker) = ANY($1) AND deleted_at IS NULL",
        )
        .bind(keys.as_slice())
        .fetch_all(&self.db)
        .await;
        rows.unwrap_or_else(|e| {
            tracing::warn!("Could not read which tickers accounts are counted in: {e}");
            // Waiting for them all is slower, never wrong.
            tickers.iter().cloned().collect()
        })
        .into_iter()
        .collect()
    }

    /// The keys whose every line carries the bank's own value: without a quote they keep it. An
    /// account counted in units of the ticker has no such value, so its ticker is not one. Read over
    /// every live account, since `PriceRead` knows no member: it only says how long to wait.
    async fn valued_by_the_bank(&self, kind: Kind, keys: &BTreeSet<String>) -> BTreeSet<String> {
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        let sql = if kind == Kind::Isin {
            "SELECT h.isin FROM account_holding h JOIN account a ON a.id = h.account_id \
             WHERE h.isin = ANY($1) AND a.deleted_at IS NULL \
             GROUP BY h.isin HAVING COUNT(*) = COUNT(h.provider_value_eur)"
        } else {
            "SELECT upper(h.ticker) FROM account_holding h JOIN account a ON a.id = h.account_id \
             WHERE upper(h.ticker) = ANY($1) AND a.deleted_at IS NULL AND NOT EXISTS \
             (SELECT 1 FROM account u WHERE upper(u.ticker) = upper(h.ticker) AND u.deleted_at IS NULL) \
             GROUP BY upper(h.ticker) HAVING COUNT(*) = COUNT(h.provider_value_eur)"
        };
        let rows: sqlx::Result<Vec<String>> = crate::db::query_scalar(sql)
            .bind(keys.as_slice())
            .fetch_all(&self.db)
            .await;
        rows.unwrap_or_else(|e| {
            tracing::warn!("Could not read which lines the bank values: {e}");
            Vec::new()
        })
        .into_iter()
        .collect()
    }

    async fn page_quotes(
        &self,
        page: &PageRead,
        kind: Kind,
        keys: BTreeSet<String>,
        today: NaiveDate,
    ) -> HashMap<String, Quote> {
        let mut found = HashMap::new();
        let mut waiting = BTreeSet::new();
        {
            let settled = page.quotes.lock().unwrap_or_else(|e| e.into_inner());
            for key in keys {
                match settled.get(&(kind, key.clone())) {
                    Some(Some(quote)) => {
                        found.insert(key, *quote);
                    }
                    Some(None) => {}
                    None => {
                        waiting.insert(key);
                    }
                }
            }
        }
        if waiting.is_empty() {
            return found;
        }
        let asked = waiting.clone();
        let mut answers: HashMap<String, Quote> = HashMap::new();
        if kind != Kind::Isin {
            answers = self
                .prices
                .cached_quotes(&waiting, kind == Kind::Crypto, today)
                .await;
            waiting.retain(|key| !answers.contains_key(key));
            // A token no coin is known for never has a price: nothing to wait for.
            if kind == Kind::Crypto {
                waiting = self.prices.crypto_of(&waiting).await;
            }
            // While Yahoo asks for a pause, a page shows the price it has instead of asking again.
            if kind == Kind::Ticker && self.cooldown.active() {
                let on_yahoo = self.prices.by_request(waiting.clone(), false).await;
                let on_yahoo = on_yahoo
                    .into_iter()
                    .filter(|(_, yahoo)| *yahoo)
                    .flat_map(|(group, _)| group)
                    .collect();
                answers.extend(self.recorded(kind, &on_yahoo, today).await);
                waiting.retain(|key| !answers.contains_key(key));
            }
        }
        if !waiting.is_empty() {
            self.wait_for(page, kind, &mut waiting, &mut answers, today)
                .await;
        }
        let mut settled = page.quotes.lock().unwrap_or_else(|e| e.into_inner());
        for key in asked {
            let quote = answers.remove(&key);
            if let Some(quote) = quote {
                found.insert(key.clone(), quote);
            }
            settled.insert((kind, key), quote);
        }
        found
    }

    /// Looks `waiting` up and fills `answers`: from the sources until the deadline, then from the
    /// recorded prices, then until the last deadline for the keys nothing stands in for.
    async fn wait_for(
        &self,
        page: &PageRead,
        kind: Kind,
        waiting: &mut BTreeSet<String>,
        answers: &mut HashMap<String, Quote>,
        today: NaiveDate,
    ) {
        let last_deadline = page.last_deadline();
        let recorded = self.recorded(kind, waiting, today).await;
        let mut units = match kind {
            Kind::Ticker => self.units_of_accounts(waiting).await,
            _ => BTreeSet::new(),
        };
        units.retain(|key| !recorded.contains_key(key));
        let dated = recorded.keys().cloned().collect();
        let mut lookups = self.look_up(kind, waiting.clone(), dated, units.clone(), today);
        let deadline = page.deadline();
        let mut take = |(key, quote): (String, Option<Quote>), waiting: &mut BTreeSet<String>| {
            waiting.remove(&key);
            if let Some(quote) = quote.or_else(|| recorded.get(&key).copied()) {
                answers.insert(key, quote);
            }
        };
        while !waiting.is_empty()
            && let Ok(Some(answer)) = timeout_at(deadline, lookups.recv()).await
        {
            take(answer, waiting);
        }
        if waiting.is_empty() {
            return;
        }
        let mut bare: BTreeSet<String> = waiting
            .iter()
            .filter(|key| !recorded.contains_key(*key))
            .cloned()
            .collect();
        if !bare.is_empty() {
            let valued = self.valued_by_the_bank(kind, &bare).await;
            bare.retain(|key| !valued.contains(key));
        }
        while !bare.is_empty() {
            let Ok(Some(answer)) = timeout_at(last_deadline, lookups.recv()).await else {
                break;
            };
            bare.remove(&answer.0);
            take(answer, waiting);
        }
        // Bounded by the timeouts of the sources, as every read was before the page deadline.
        while !units.is_disjoint(waiting)
            && let Some(answer) = lookups.recv().await
        {
            take(answer, waiting);
        }
        if !waiting.is_empty() {
            page.left_running();
        }
        for (key, quote) in &recorded {
            if waiting.contains(key) {
                answers.insert(key.clone(), *quote);
            }
        }
    }

    /// `PriceService::refresh_prices` for a page: the prices read by the deadline, those the cache
    /// holds included. A ticker left out keeps the figure the page already shows for it.
    pub async fn refresh(&self, tickers: &BTreeSet<String>) -> HashMap<String, Decimal> {
        let Some(page) = current() else {
            return self.prices.refresh_prices(tickers).await;
        };
        let mut waiting: BTreeSet<String> = tickers.iter().map(|t| t.to_uppercase()).collect();
        let mut known = HashMap::new();
        if waiting.remove("EUR") {
            known.insert("EUR".to_owned(), Decimal::ONE);
        }
        let (answers, mut receiver) = mpsc::unbounded_channel();
        let (prices, cooldown, wanted) =
            (self.prices.clone(), self.cooldown.clone(), waiting.clone());
        let today = self.clock.today();
        let cached = prices.cached_quotes(&waiting, false, today).await;
        let cached: BTreeSet<String> = cached
            .into_iter()
            .map(|(ticker, quote)| {
                known.insert(ticker.clone(), quote.price);
                ticker
            })
            .collect();
        tokio::spawn(async move {
            let (prices, cooldown) = (&prices, &cooldown);
            let missing = wanted.difference(&cached).cloned().collect();
            let mut groups = prices.by_request(missing, false).await;
            // Asks no provider, but records today's price of those that have none yet.
            groups.push((cached, false));
            let mut lookups = stream::iter(groups)
                .map(|(group, on_yahoo)| async move {
                    // The lines are already priced: nothing here is worth asking during a pause.
                    let fresh = if on_yahoo && cooldown.active() {
                        HashMap::new()
                    } else {
                        prices.refresh_prices(&group).await
                    };
                    (group, fresh)
                })
                .buffer_unordered(TICKER_LOOKUPS_IN_FLIGHT);
            while let Some(answer) = lookups.next().await {
                let _ = answers.send(answer);
            }
        });
        let deadline = page.deadline();
        while !waiting.is_empty()
            && let Ok(Some((group, fresh))) = timeout_at(deadline, receiver.recv()).await
        {
            waiting.retain(|ticker| !group.contains(ticker));
            known.extend(fresh);
        }
        if waiting.iter().any(|ticker| !known.contains_key(ticker)) {
            page.left_running();
        }
        known
    }

    /// The rate last read for the currency, while it is recent enough to stand in.
    fn last_rate(&self, currency: &str) -> Option<Decimal> {
        let rates = self.last_rates.lock().unwrap_or_else(|e| e.into_inner());
        let (rate, read_at) = rates.get(currency)?;
        let age = self.clock.now() - *read_at;
        (age <= chrono::Duration::days(MAX_FALLBACK_AGE_DAYS as i64)).then_some(*rate)
    }
}

/// Reads a rate and remembers it, whoever still waits for it.
async fn read_rate(
    prices: Arc<PriceService>,
    clock: AppClock,
    last_rates: LastRates,
    currency: String,
) -> Option<Decimal> {
    let rate = prices.fx_rate_eur(&currency).await;
    if let Some(rate) = rate {
        last_rates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(currency, (rate, clock.now()));
    }
    rate
}

#[async_trait]
impl PriceRead for PagePrices {
    async fn quotes(
        &self,
        tickers: &BTreeSet<String>,
        crypto_only: bool,
        today: NaiveDate,
    ) -> HashMap<String, Quote> {
        let Some(page) = current() else {
            return self.prices.quotes(tickers, crypto_only, today).await;
        };
        let mut keys: BTreeSet<String> = tickers
            .iter()
            .filter(|t| !java_is_blank(t))
            .map(|t| t.to_uppercase())
            .collect();
        let euro = keys.take("EUR");
        let kind = if crypto_only {
            Kind::Crypto
        } else {
            Kind::Ticker
        };
        let mut quotes = self.page_quotes(&page, kind, keys, today).await;
        if let Some(euro) = euro {
            let one = Quote {
                price: Decimal::ONE,
                as_of: today,
                live: true,
            };
            quotes.insert(euro, one);
        }
        quotes
    }

    async fn isin_quotes(
        &self,
        isins: &BTreeSet<String>,
        today: NaiveDate,
    ) -> HashMap<String, Quote> {
        match current() {
            Some(page) => {
                self.page_quotes(&page, Kind::Isin, isins.clone(), today)
                    .await
            }
            None => self.prices.isin_quotes(isins, today).await,
        }
    }

    /// Practically all of a page's rates at once: one left in the queue would add its wait to the
    /// others'. Bounded all the same, as an import can bring any currency code.
    fn rates_in_flight(&self) -> usize {
        if current().is_some() { 16 } else { 4 }
    }

    async fn fx_rate_eur(&self, currency: &str) -> Option<Decimal> {
        // Pence follow the pound, for every caller: one rate to wait for, and one to remember.
        if currency == "GBp" || currency.eq_ignore_ascii_case("GBX") {
            let pound = self.fx_rate_eur("GBP").await?;
            return Some(divide(pound, Decimal::ONE_HUNDRED, 10, HALF_UP));
        }
        // As `prefetch` asks it: a bank's `usd` must find the rate read for `USD`.
        let currency = &currency.to_uppercase();
        let read = read_rate(
            self.prices.clone(),
            self.clock.clone(),
            self.last_rates.clone(),
            currency.to_owned(),
        );
        let Some(page) = current() else {
            return read.await;
        };
        let settled = page
            .rates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(currency)
            .copied();
        if let Some(rate) = settled {
            return rate;
        }
        let last = self.last_rate(currency);
        let limit = if last.is_some() {
            page.deadline()
        } else {
            page.last_deadline()
        };
        let rate = match timeout_at(limit, tokio::spawn(read)).await {
            Ok(answer) => answer.ok().flatten(),
            Err(_) => {
                page.left_running();
                None
            }
        }
        .or(last);
        page.rates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(currency.to_owned(), rate);
        rate
    }
}
