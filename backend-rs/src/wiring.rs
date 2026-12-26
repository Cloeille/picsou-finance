//! Cross-track seam wiring: connects every domain's narrow seam traits to the real owning
//! implementations at AppState construction time so zero 501 NOT_IMPLEMENTED seams remain.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use crate::db::{Db, DbHandle};
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use serde_json::Value;

use crate::accounts::analysis::profiles::RefreshRunner;
use crate::accounts::analysis::seams::{
    EtfCompositionProvider, InstrumentTypeSource, IsinListing, SecurityProfileRefresher,
};
use crate::accounts::positions::CryptoLogoRead;
use crate::accounts::seams::{
    BankLogos as AccountBankLogos, ConnectionKind, ConnectionRef, ConnectionRemoval,
    DashboardGoals, IntradayPrices, IsinResolver as AccountIsinResolver, PropertyValuer,
    RemovalLock, RemovedConnection,
};
use crate::accounts::security::{
    AmbiguousSectorCollision as AccountAmbiguousSectorCollision,
    EtfComposition as AccountEtfComposition, FundFacts as AccountFundFacts, SecurityRef,
    WeightedSlice as AccountWeightedSlice,
};
use crate::clock::AppClock;
use crate::connectors;
use crate::connectors::corum::scpi_funds::RecordedScpiFunds;
use crate::connectors::seams::{
    AccountResponses as ConnectorAccountResponses, BankLogos as ConnectorBankLogos,
    IsinResolver as ConnectorIsinResolver, PriceBackfill, RecordedSecurityIdentities,
    SavingsAutoConfig, ScpiFundOutcome as ConnectorScpiOutcome, ScpiFunds as ConnectorScpiFunds,
    ScpiProvider as ConnectorScpiProvider, SecurityIdentities as ConnectorSecurityIdentities,
    SymbolCatalog, SyncedFund as ConnectorSyncedFund,
};
use crate::connectors::sidecar::session;
use crate::error::{AppError, AppResult};
use crate::ledger::instrument::{TickerResult, is_isin};
use crate::ledger::model::{Account, AccountType};
use crate::ledger::prices::PriceRead;
use crate::ledger::sidecar::{SidecarBank, SourceSyncResult};
use crate::ledger::sync_values::java_is_blank;
use crate::market::boursorama::Boursorama;
use crate::market::coingecko::CoinGecko;
use crate::market::justetf::{DistributionPolicy, JustEtf, Replication, proxy_isin_for_index};
use crate::market::openfigi::OpenFigi;
use crate::market::page_prices::one_at_a_time;
use crate::market::prices::PriceService;
use crate::market::yahoo::YahooFinance;
use crate::sync::enable_banking::hooks::{
    AccountResponses as EbAccountResponses, RecurringDetection,
};
use crate::sync::exchanges::seams::{AccountResponder as ExchangeAccountResponder, CryptoLogos};
use crate::sync::finary::IsinLookup as FinaryIsinLookup;
use crate::sync::ibkr::seams::{
    AccountResponses as IbkrAccountResponses, IsinResolver as IbkrIsinResolver,
    SecurityIdentities as IbkrSecurityIdentities,
};
use crate::sync::louve::scpi::{
    DistributionFrequency as LouveDistFreq, Outcome as LouveScpiOutcome, ScpiFunds as LouveScpi,
    SyncedFund as LouveSyncedFund, UnsupportedFund as LouveUnsupportedFund,
};
use crate::sync::member_sync::SidecarSources;
use crate::sync::simplefin::AccountResponses as SimplefinAccountResponses;
use crate::sync::wallets::WalletPrices;
use crate::sync::wise::AccountView as WiseAccountView;
use crate::transfer::IsinResolver as TransferIsinResolver;
use crate::wealth::history::{
    AccountPoint as WealthAccountPoint, HistorySource, NetWorthPoint as WealthNetWorthPoint,
};
use crate::wealth::savings::AccountResponses as WealthAccountResponses;
use crate::wealth::savings::model::{
    RateBasis, RegulatedRates, SavingsConfig, SavingsProduct, insert_if_absent,
};
use crate::wealth::scpi::Provider as WealthScpiProvider;
use crate::wealth::scpi::reconciler::{
    Outcome as WealthScpiOutcome, SyncedFund as WealthSyncedFund,
    UnsupportedFund as WealthUnsupportedFund,
};
use crate::{AppState, Inner};

/// Weak back-reference to `AppState` for seam traits whose signatures do not pass `&AppState`.
/// Populated once right after `Arc::new(inner)` so no reference cycle is ever created.
#[derive(Clone, Default)]
pub(crate) struct StateRef(Arc<OnceLock<Weak<Inner>>>);

impl StateRef {
    pub(crate) fn set(&self, state: &AppState) {
        let _ = self.0.set(state.downgrade());
    }

    fn get(&self) -> Option<AppState> {
        self.0.get().and_then(AppState::upgrade)
    }
}

/// Wires every cross-track seam on `inner`. Leaves `inner.budget.ai` untouched (owned by `ai`).
pub(crate) fn wire_all(inner: &mut Inner) -> StateRef {
    let state_ref = StateRef::default();

    let prices = inner.market.prices().clone();
    let openfigi = inner.market.openfigi().clone();
    let coingecko = inner.market.coingecko().clone();
    let yahoo = inner.market.yahoo().clone();
    let boursorama = inner.market.boursorama().clone();
    let justetf = inner.market.justetf().clone();

    let account_responses = Arc::new(AccountsToResponse);
    let isin_resolver = Arc::new(OpenFigiIsin(openfigi));
    let crypto_logos = Arc::new(CoinGeckoLogos {
        coingecko: coingecko.clone(),
        looking_up: Arc::default(),
    });
    let bank_logos = Arc::new(EnableBankingLogos(state_ref.clone()));

    // 1. Track T2 (accounts + analysis)
    inner.accounts.goals = Arc::new(WealthDashboardGoals);
    inner.accounts.intraday = Arc::new(MarketIntradayPrices {
        prices: prices.clone(),
        coingecko: coingecko.clone(),
    });
    inner.accounts.isin = isin_resolver.clone();
    inner.accounts.bank_logos = bank_logos.clone();
    inner.accounts.connections = Arc::new(SyncConnectionRemoval(state_ref.clone()));
    inner.accounts.property_valuation = Arc::new(WealthPropertyValuer);
    inner.accounts.crypto_logos = crypto_logos.clone();
    inner.accounts.analysis.instrument_types = Arc::new(YahooInstrumentTypes(yahoo.clone()));
    // Boursorama stays ahead of justETF (ADR 2026-08-15): up to 10 slices per axis with no large
    // residual, while justETF supplies fund facts (TER/distribution/replication) and synthetic-ETF
    // index-proxy fallback.
    inner.accounts.analysis.etf_compositions = vec![
        Arc::new(BoursoramaComposition(boursorama.clone())),
        Arc::new(JustEtfComposition {
            justetf,
            boursorama: boursorama.clone(),
        }),
    ];
    inner.accounts.analysis.profile_runner =
        Arc::new(RefreshRunner::new(Arc::new(MarketSecurityProfiles {
            state_ref: state_ref.clone(),
            yahoo: yahoo.clone(),
            boursorama,
            clock: inner.clock.clone(),
            pacing: Duration::from_millis(500),
        })));

    // 2. Track T4 (wealth)
    inner
        .wealth
        .savings
        .wire_account_responses(account_responses.clone());
    inner.wealth.history = Arc::new(AccountsHistorySource);

    // 3. Track T5 (sync)
    inner.sync.set_sidecars(Arc::new(ConnectorSidecars));
    inner.sync.enable_banking.recurring = Arc::new(BudgetRecurringDetection);
    inner.sync.enable_banking.accounts = account_responses.clone();
    inner.sync.exchanges.accounts = account_responses.clone();
    inner.sync.ibkr.account_responses = account_responses.clone();
    inner.sync.simplefin.accounts = account_responses.clone();
    inner.sync.wise.accounts = account_responses.clone();
    inner
        .sync
        .wallets
        .set_prices(Arc::new(MarketWalletPrices(prices.clone())));
    inner.sync.exchanges.logos = crypto_logos;
    inner.sync.ibkr.isin_resolver = isin_resolver.clone();
    inner.sync.finary.isin = isin_resolver.clone();
    inner.sync.ibkr.security_identities = Arc::new(RecordedIbkrIdentities {
        db: inner.db.clone(),
        clock: inner.clock.clone(),
    });
    inner.sync.louve.scpi = Arc::new(WealthLouveScpi);

    // 4. Track T6 (connectors)
    inner.connectors.seams.isin = isin_resolver.clone();
    inner.connectors.seams.price_backfill = Arc::new(MarketPriceBackfill(prices));
    inner.connectors.seams.symbol_catalog = Arc::new(YahooSymbolCatalog(yahoo));
    inner.connectors.seams.scpi_funds = Arc::new(WealthConnectorScpi);
    inner.connectors.seams.savings = Arc::new(WealthSavingsAutoConfig);
    inner.connectors.seams.accounts = account_responses;
    inner.connectors.seams.security_identities =
        Arc::new(RecordedSecurityIdentities::new(inner.db.clone()));
    inner.connectors.seams.bank_logos = bank_logos;

    // 5. Track T7 (transfer)
    inner.transfer.isin = isin_resolver;

    state_ref
}

// ---------------------------------------------------------------------------
// Shared AccountService.toResponse adapter (T2 -> T4, T5, T6)
// ---------------------------------------------------------------------------

struct AccountsToResponse;

async fn account_to_json(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    account: &Account,
    today: NaiveDate,
) -> AppResult<Value> {
    let fixed = crate::accounts::scale::fixed(account.clone());
    let response =
        crate::accounts::dto::to_response(conn, prices, &fixed, None, None, today).await?;
    serde_json::to_value(response).map_err(AppError::internal)
}

#[async_trait]
impl WealthAccountResponses for AccountsToResponse {
    async fn to_response(&self, state: &AppState, account: &Account) -> AppResult<Value> {
        let mut conn = state.db.pool_handle();
        account_to_json(
            &mut conn,
            &*state.ledger.prices,
            account,
            state.clock.today(),
        )
        .await
    }

    async fn to_response_on(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        account: &Account,
    ) -> AppResult<Value> {
        account_to_json(conn, &*state.ledger.prices, account, state.clock.today()).await
    }

    async fn to_responses_on(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        accounts: &[Account],
        preloaded_batch: Option<&crate::ledger::valuation::ValuationBatch>,
    ) -> AppResult<std::collections::HashMap<i64, (Value, Option<rust_decimal::Decimal>)>> {
        let responses = crate::accounts::dto::to_responses_batch(
            conn,
            &*state.ledger.prices,
            accounts,
            preloaded_batch,
            state.clock.today(),
        )
        .await?;
        let mut out = std::collections::HashMap::with_capacity(responses.len());
        for (id, response) in responses {
            let live_eur = response.current_balance_eur;
            out.insert(
                id,
                (
                    serde_json::to_value(response).map_err(AppError::internal)?,
                    Some(live_eur),
                ),
            );
        }
        Ok(out)
    }
}

#[async_trait]
impl EbAccountResponses for AccountsToResponse {
    async fn to_response(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        account: &Account,
    ) -> AppResult<Value> {
        account_to_json(conn, &*state.ledger.prices, account, state.clock.today()).await
    }
}

#[async_trait]
impl ExchangeAccountResponder for AccountsToResponse {
    async fn account_response(&self, state: &AppState, account: &Account) -> AppResult<Value> {
        let mut conn = state.db.pool_handle();
        // Exchange sync returns the freshly written account with its computed balance scale
        // (Hibernate keeps the managed instance rather than re-reading numeric(20,8)).
        let response = crate::accounts::dto::to_response(
            &mut conn,
            &*state.ledger.prices,
            account,
            None,
            None,
            state.clock.today(),
        )
        .await?;
        serde_json::to_value(response).map_err(AppError::internal)
    }
}

#[async_trait]
impl IbkrAccountResponses for AccountsToResponse {
    async fn to_response(
        &self,
        conn: &mut DbHandle<'_>,
        prices: &dyn PriceRead,
        account: &Account,
        today: NaiveDate,
    ) -> AppResult<Value> {
        account_to_json(conn, prices, account, today).await
    }
}

#[async_trait]
impl SimplefinAccountResponses for AccountsToResponse {
    async fn to_response(
        &self,
        conn: &mut DbHandle<'_>,
        prices: &dyn PriceRead,
        account: &Account,
        today: NaiveDate,
    ) -> sqlx::Result<Value> {
        match account_to_json(conn, prices, account, today).await {
            Ok(v) => Ok(v),
            Err(other) => Err(sqlx::Error::Protocol(other.to_string())),
        }
    }
}

#[async_trait]
impl WiseAccountView for AccountsToResponse {
    async fn to_response(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        account: &Account,
    ) -> AppResult<Value> {
        account_to_json(conn, &*state.ledger.prices, account, state.clock.today()).await
    }
}

#[async_trait]
impl ConnectorAccountResponses for AccountsToResponse {
    async fn to_response(&self, state: &AppState, account: &Account) -> AppResult<Value> {
        let mut conn = state.db.pool_handle();
        account_to_json(
            &mut conn,
            &*state.ledger.prices,
            account,
            state.clock.today(),
        )
        .await
    }
}

// ---------------------------------------------------------------------------
// Shared OpenFIGI ISIN resolver (T4 -> T2, T5, T6, T7)
// ---------------------------------------------------------------------------

struct OpenFigiIsin(Arc<OpenFigi>);

#[async_trait]
impl AccountIsinResolver for OpenFigiIsin {
    async fn resolve(&self, isin: &str) -> TickerResult {
        self.0.resolve(isin).await
    }

    async fn resolve_fresh(&self, isin: &str) -> TickerResult {
        self.0.resolve_fresh(isin).await
    }
}

#[async_trait]
impl IbkrIsinResolver for OpenFigiIsin {
    async fn resolve(&self, isin: &str) -> TickerResult {
        self.0.resolve(isin).await
    }
}

#[async_trait]
impl FinaryIsinLookup for OpenFigiIsin {
    async fn resolve(&self, isin: &str) -> TickerResult {
        self.0.resolve(isin).await
    }
}

#[async_trait]
impl ConnectorIsinResolver for OpenFigiIsin {
    async fn resolve(&self, isin: &str) -> TickerResult {
        self.0.resolve(isin).await
    }
}

#[async_trait]
impl TransferIsinResolver for OpenFigiIsin {
    async fn resolve(&self, isin: &str) -> TickerResult {
        self.0.resolve(isin).await
    }
}

// ---------------------------------------------------------------------------
// Shared CoinGecko logos (T4 -> T2, T5)
// ---------------------------------------------------------------------------

struct CoinGeckoLogos {
    coingecko: Arc<CoinGecko>,
    /// Held by the lookup a page started: the others wait for it instead of repeating it.
    looking_up: Arc<tokio::sync::Mutex<()>>,
}

impl CoinGeckoLogos {
    /// A logo is worth no more of a page's wait than a price: a late one comes with the next read.
    async fn read(&self, tickers: &BTreeSet<String>) -> HashMap<String, String> {
        let (known, incomplete) = self.coingecko.cached_logo_urls(tickers).await;
        if !incomplete {
            return known;
        }
        let (coingecko, wanted) = (self.coingecko.clone(), tickers.clone());
        let lookup = async move { coingecko.logo_urls(&wanted).await };
        one_at_a_time(&self.looking_up, lookup)
            .await
            .unwrap_or(known)
    }
}

#[async_trait]
impl CryptoLogoRead for CoinGeckoLogos {
    async fn logo_urls(&self, tickers: &BTreeSet<String>) -> HashMap<String, String> {
        self.read(tickers).await
    }
}

#[async_trait]
impl CryptoLogos for CoinGeckoLogos {
    async fn logo_urls(&self, tickers: &BTreeSet<String>) -> HashMap<String, String> {
        self.read(tickers).await
    }
}

// ---------------------------------------------------------------------------
// Shared Enable Banking bank logo resolver (T5 -> T2, T6)
// ---------------------------------------------------------------------------

struct EnableBankingLogos(StateRef);

#[async_trait]
impl AccountBankLogos for EnableBankingLogos {
    async fn logo_url(
        &self,
        country: &str,
        institution_id: Option<&str>,
        provider: &str,
    ) -> Option<String> {
        let state = self.0.get()?;
        crate::sync::enable_banking::service::logo_url_or_null(
            &state,
            Some(country),
            institution_id,
            Some(provider),
        )
        .await
    }
}

#[async_trait]
impl ConnectorBankLogos for EnableBankingLogos {
    async fn logo_url(&self, country: &str, institution_name: &str) -> Option<String> {
        let state = self.0.get()?;
        crate::sync::enable_banking::service::logo_url_or_null(
            &state,
            Some(country),
            None,
            Some(institution_name),
        )
        .await
    }
}

// ---------------------------------------------------------------------------
// Track T2 seams (goals, intraday, property valuation, connection removal, analysis)
// ---------------------------------------------------------------------------

struct WealthDashboardGoals;

#[async_trait]
impl DashboardGoals for WealthDashboardGoals {
    async fn summaries(&self, state: &AppState, member_id: i64) -> AppResult<Vec<Value>> {
        let goals = crate::wealth::goals::dashboard_summaries(state, member_id).await?;
        goals
            .into_iter()
            .map(|g| serde_json::to_value(g).map_err(AppError::internal))
            .collect()
    }

    async fn summaries_preloaded(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        visible_shares: &std::collections::HashMap<i64, Decimal>,
        visible_batch: &crate::ledger::valuation::ValuationBatch,
        visible_ids: &std::collections::HashSet<i64>,
    ) -> AppResult<Vec<Value>> {
        let goals = crate::wealth::goals::dashboard_summaries_preloaded(
            state,
            conn,
            member_id,
            visible_shares,
            visible_batch,
            visible_ids,
        )
        .await?;
        goals
            .into_iter()
            .map(|g| serde_json::to_value(g).map_err(AppError::internal))
            .collect()
    }
}

struct MarketIntradayPrices {
    prices: Arc<PriceService>,
    coingecko: Arc<CoinGecko>,
}

#[async_trait]
impl IntradayPrices for MarketIntradayPrices {
    async fn prices_eur(
        &self,
        ticker: &str,
        crypto: bool,
        from: NaiveDateTime,
        to: NaiveDateTime,
    ) -> BTreeMap<NaiveDateTime, Decimal> {
        if java_is_blank(ticker) || ticker.eq_ignore_ascii_case("EUR") {
            return BTreeMap::new();
        }
        let series = if crypto {
            self.coingecko
                .intraday_prices_eur(&ticker.to_uppercase(), from, to)
                .await
        } else {
            self.prices.intraday_prices_eur(ticker, from, to).await
        };
        series.into_iter().collect()
    }
}

struct WealthPropertyValuer;

#[async_trait]
impl PropertyValuer for WealthPropertyValuer {
    async fn estimate(
        &self,
        state: &AppState,
        account_id: i64,
        member_id: i64,
    ) -> AppResult<Value> {
        let resp =
            crate::wealth::real_estate::valuation::estimate(state, account_id, member_id).await?;
        serde_json::to_value(resp).map_err(AppError::internal)
    }
}

/// Removes the T5/T6 connection feeding a deleted account inside the account deletion's own
/// transaction so row locks (CORUM/Louve) never deadlock and rollback stays atomic.
struct SyncConnectionRemoval(StateRef);

#[async_trait]
impl ConnectionRemoval for SyncConnectionRemoval {
    fn requires_lock(&self, kind: ConnectionKind) -> bool {
        matches!(
            kind,
            ConnectionKind::Bnp
                | ConnectionKind::Cmes
                | ConnectionKind::Cic
                | ConnectionKind::Lbp
                | ConnectionKind::Natixis
                | ConnectionKind::SocieteGenerale
                | ConnectionKind::TradeRepublic
        )
    }

    async fn lock_for_removal(&self, kind: ConnectionKind) -> RemovalLock {
        let Some(state) = self.0.get() else {
            return RemovalLock::none();
        };
        use ConnectionKind as K;
        match kind {
            K::Bnp => RemovalLock::new(kind, connectors::bnp::write_lock_owned(&state).await),
            K::Lbp => RemovalLock::new(kind, connectors::lbp::write_lock_owned(&state).await),
            K::Cmes => {
                RemovalLock::new(kind, state.connectors.cmes_logins.write_lock_owned().await)
            }
            K::Cic => RemovalLock::new(kind, state.connectors.cic_logins.write_lock_owned().await),
            K::Natixis => RemovalLock::new(
                kind,
                state.connectors.natixis_logins.write_lock_owned().await,
            ),
            K::SocieteGenerale => {
                RemovalLock::new(kind, state.connectors.sg_logins.write_lock_owned().await)
            }
            K::TradeRepublic => RemovalLock::new(
                kind,
                state
                    .connectors
                    .trade_republic
                    .session_write_lock_owned()
                    .await,
            ),
            _ => RemovalLock::none(),
        }
    }

    async fn lock_connection(
        &self,
        conn: &mut DbHandle<'_>,
        connection: &ConnectionRef,
        member_id: i64,
    ) -> AppResult<()> {
        use ConnectionKind as K;
        if let Some(bank) = sidecar_bank(connection.kind) {
            session::find_for_update(conn, bank, member_id).await?;
            return Ok(());
        }
        match connection.kind {
            K::Lbp => connectors::lbp::lock_session(conn, member_id).await?,
            K::Degiro => {
                crate::db::query("SELECT id FROM degiro_session WHERE member_id = $1 FOR UPDATE")
                    .bind(member_id)
                    .fetch_optional(conn)
                    .await?;
            }
            K::Wallet => {
                if let Ok(wallet_id) = connection.discriminator.parse::<i64>() {
                    crate::sync::wallets::lock_wallet(conn, wallet_id, member_id).await?;
                }
            }
            K::Wise => {
                crate::db::query("SELECT id FROM wise_connection WHERE member_id = $1 FOR UPDATE")
                    .bind(member_id)
                    .fetch_optional(conn)
                    .await?;
            }
            K::Simplefin => {
                crate::db::query(
                    "SELECT id FROM simplefin_connection WHERE member_id = $1 FOR UPDATE",
                )
                .bind(member_id)
                .fetch_optional(conn)
                .await?;
            }
            K::Exchange => {
                crate::db::query(
                    "SELECT id FROM crypto_exchange_session \
                     WHERE exchange_type = $1 AND member_id = $2 FOR UPDATE",
                )
                .bind(&connection.discriminator)
                .bind(member_id)
                .fetch_all(conn)
                .await?;
            }
            K::External => {
                let key = session::SessionKey {
                    bank: SidecarBank::External,
                    connector_id: &connection.discriminator,
                };
                session::find_for_update(conn, key, member_id).await?;
            }
            // The syncs of the others write the accounts first, or lock the member before both.
            _ => {}
        }
        Ok(())
    }

    async fn is_stored(
        &self,
        conn: &mut DbHandle<'_>,
        connection: &ConnectionRef,
        member_id: i64,
    ) -> AppResult<bool> {
        if connection.kind != ConnectionKind::External {
            return Ok(true);
        }
        let key = session::SessionKey {
            bank: SidecarBank::External,
            connector_id: &connection.discriminator,
        };
        Ok(session::find(conn, key, member_id).await?.is_some())
    }

    async fn remove(
        &self,
        conn: &mut DbHandle<'_>,
        connection: &ConnectionRef,
        member_id: i64,
        lock: &RemovalLock,
    ) -> AppResult<RemovedConnection> {
        use ConnectionKind as K;
        let state = self
            .0
            .get()
            .ok_or_else(|| AppError::internal("AppState unavailable during connection removal"))?;
        let removed = match connection.kind {
            K::Wallet => {
                let Ok(wallet_id) = connection.discriminator.parse::<i64>() else {
                    return Ok(RemovedConnection::simple(false));
                };
                let exists: bool = crate::db::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM wallet_address WHERE id = $1 AND member_id = $2)",
                )
                .bind(wallet_id)
                .bind(member_id)
                .fetch_one(&mut *conn)
                .await?;
                if !exists {
                    return Ok(RemovedConnection::simple(false));
                }
                crate::sync::wallets::remove_wallet(conn, state.clock.now(), wallet_id, member_id)
                    .await?;
                true
            }
            K::Exchange => {
                let exchange = &connection.discriminator;
                crate::sync::exchanges::delete_connection(&state, conn, exchange, member_id).await?
            }
            K::Amundi => delete_sidecar(&state, &mut *conn, SidecarBank::Amundi, member_id).await?,
            K::Cmes => {
                debug_assert!(lock.covers(K::Cmes));
                state.connectors.cmes_logins.forget_member(member_id);
                delete_sidecar(&state, &mut *conn, SidecarBank::Cmes, member_id).await?
            }
            K::Cic => {
                debug_assert!(lock.covers(K::Cic));
                state.connectors.cic_logins.forget_member(member_id);
                delete_sidecar(&state, &mut *conn, SidecarBank::Cic, member_id).await?
            }
            K::Natixis => {
                debug_assert!(lock.covers(K::Natixis));
                state.connectors.natixis_logins.forget_member(member_id);
                delete_sidecar(&state, &mut *conn, SidecarBank::Natixis, member_id).await?
            }
            K::Linxea => delete_sidecar(&state, &mut *conn, SidecarBank::Linxea, member_id).await?,
            K::TradeRepublic => {
                debug_assert!(lock.covers(K::TradeRepublic));
                delete_sidecar(&state, &mut *conn, SidecarBank::TradeRepublic, member_id).await?
            }
            K::BourseDirect => {
                delete_sidecar(&state, &mut *conn, SidecarBank::BourseDirect, member_id).await?
            }
            K::Bourso => delete_sidecar(&state, &mut *conn, SidecarBank::Bourso, member_id).await?,
            K::Fortuneo => {
                delete_sidecar(&state, &mut *conn, SidecarBank::Fortuneo, member_id).await?
            }
            K::Corum => delete_sidecar(&state, &mut *conn, SidecarBank::Corum, member_id).await?,
            K::Bnp => {
                debug_assert!(lock.covers(K::Bnp));
                let webviews = connectors::bnp::forget_member(&state, member_id);
                let removed =
                    delete_sidecar(&state, &mut *conn, SidecarBank::Bnp, member_id).await?;
                let state = state.clone();
                return Ok(RemovedConnection {
                    removed,
                    after_commit: Some(Box::new(move || {
                        tokio::spawn(async move {
                            connectors::bnp::cancel_webviews(&state, webviews).await;
                        });
                    })),
                });
            }
            K::Bricks => delete_sidecar(&state, &mut *conn, SidecarBank::Bricks, member_id).await?,
            K::PremiereBrique => {
                // A sign-in still waiting on the sidecar must not bring the connection back: the
                // member lock orders this removal with the sign-in's own check and insert.
                crate::ledger::members::lock_or_throw(&mut *conn, member_id).await?;
                delete_sidecar(&state, &mut *conn, SidecarBank::PremiereBrique, member_id).await?
            }
            K::SocieteGenerale => {
                debug_assert!(lock.covers(K::SocieteGenerale));
                state.connectors.sg_logins.forget_member(member_id);
                delete_sidecar(&state, &mut *conn, SidecarBank::SocieteGenerale, member_id).await?
            }
            K::Degiro => connectors::degiro::remove_session(&state, &mut *conn, member_id).await?,
            K::Lbp => {
                debug_assert!(lock.covers(K::Lbp));
                connectors::lbp::forget_member(&state, member_id);
                let rows = crate::db::query("DELETE FROM lbp_session WHERE member_id = $1")
                    .bind(member_id)
                    .execute(&mut *conn)
                    .await?
                    .rows_affected();
                rows > 0
            }
            K::Ibkr => {
                let rows = crate::db::query("DELETE FROM ibkr_connection WHERE member_id = $1")
                    .bind(member_id)
                    .execute(&mut *conn)
                    .await?
                    .rows_affected();
                rows > 0
            }
            K::Simplefin => {
                crate::sync::simplefin::delete_connection(&state, conn, member_id).await?
            }
            K::Yomoni => crate::sync::yomoni::delete_connection(&mut *conn, member_id).await?,
            K::Wise => crate::sync::wise::delete_connection(&state, conn, member_id).await?,
            K::Louve => {
                let removal =
                    crate::sync::louve::service::delete_connection_in(&state, conn, member_id)
                        .await?;
                let removed = removal.removed;
                let after_commit = removed.then(|| {
                    let revoke_state = state.clone();
                    Box::new(move || {
                        tokio::spawn(async move {
                            removal.revoke_after_commit(&revoke_state).await;
                        });
                    }) as Box<dyn FnOnce() + Send>
                });
                return Ok(RemovedConnection {
                    removed,
                    after_commit,
                });
            }
            K::EnableBanking => false,
            K::External => {
                // The deletion holds the member's lock, as a sign-in and a sync of the connector
                // do. A source that is a script's has no session: nothing is removed.
                let source = connection.discriminator.clone();
                let taken =
                    connectors::external::connection::take_stored(&state, conn, &source, member_id)
                        .await?;
                let removed = taken.is_some();
                let after_commit = taken.map(|session| {
                    let state = state.clone();
                    Box::new(move || {
                        tokio::spawn(async move {
                            let connection = connectors::external::connection::sign_out;
                            connection(&state, &source, &session, member_id).await;
                        });
                    }) as Box<dyn FnOnce() + Send>
                });
                return Ok(RemovedConnection {
                    removed,
                    after_commit,
                });
            }
        };
        Ok(RemovedConnection::simple(removed))
    }
}

/// The bank whose `sidecar_session` row a connection is.
fn sidecar_bank(kind: ConnectionKind) -> Option<SidecarBank> {
    use ConnectionKind as K;
    match kind {
        K::Amundi => Some(SidecarBank::Amundi),
        K::Bnp => Some(SidecarBank::Bnp),
        K::BourseDirect => Some(SidecarBank::BourseDirect),
        K::Bourso => Some(SidecarBank::Bourso),
        K::Bricks => Some(SidecarBank::Bricks),
        K::Cic => Some(SidecarBank::Cic),
        K::Cmes => Some(SidecarBank::Cmes),
        K::Corum => Some(SidecarBank::Corum),
        K::Fortuneo => Some(SidecarBank::Fortuneo),
        K::Linxea => Some(SidecarBank::Linxea),
        K::Natixis => Some(SidecarBank::Natixis),
        K::PremiereBrique => Some(SidecarBank::PremiereBrique),
        K::SocieteGenerale => Some(SidecarBank::SocieteGenerale),
        K::TradeRepublic => Some(SidecarBank::TradeRepublic),
        K::Degiro
        | K::EnableBanking
        | K::Exchange
        | K::External
        | K::Ibkr
        | K::Lbp
        | K::Louve
        | K::Simplefin
        | K::Wallet
        | K::Wise
        | K::Yomoni => None,
    }
}

/// Deletes the session row, locked since the deletion started, and voids the sign-ins in flight.
async fn delete_sidecar(
    state: &AppState,
    exec: impl crate::db::DbExec<'_>,
    bank: SidecarBank,
    member_id: i64,
) -> AppResult<bool> {
    let removals = &state.connectors.removals;
    removals.record(bank.as_str(), member_id).await;
    Ok(session::delete_of_member(exec, bank, member_id).await?)
}

// ---------------------------------------------------------------------------
// Track T2 analysis seams (instrument types, ETF compositions, security profiles)
// ---------------------------------------------------------------------------

struct YahooInstrumentTypes(Arc<YahooFinance>);

#[async_trait]
impl InstrumentTypeSource for YahooInstrumentTypes {
    async fn instrument_type(&self, upper_ticker: &str) -> Option<String> {
        self.0.instrument_type(upper_ticker).await
    }

    async fn isin_listing(&self, isin: &str) -> Option<IsinListing> {
        let (instrument_type, sector) = self.0.isin_listing(isin).await?;
        Some(IsinListing {
            instrument_type,
            sector,
        })
    }

    fn rate_limited(&self) -> bool {
        self.0.cooldown().active()
    }
}

fn map_etf_slices(items: Vec<crate::market::justetf::WeightedSlice>) -> Vec<AccountWeightedSlice> {
    items
        .into_iter()
        .map(|s| AccountWeightedSlice {
            label: Some(s.label),
            percent: Some(s.percent),
        })
        .collect()
}

fn map_ambiguous_sectors(
    items: Vec<crate::market::justetf::AmbiguousSectorCollision>,
) -> Vec<AccountAmbiguousSectorCollision> {
    items
        .into_iter()
        .map(|c| AccountAmbiguousSectorCollision {
            raw_label: c.raw_label,
            sector_a: c.sector_a,
            sector_b: c.sector_b,
            weights: c.weights,
        })
        .collect()
}

struct BoursoramaComposition(Arc<Boursorama>);

#[async_trait]
impl EtfCompositionProvider for BoursoramaComposition {
    fn supports(&self, security: &SecurityRef) -> bool {
        security
            .isin
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || !security.ticker.trim().is_empty()
    }

    async fn fetch(&self, security: &SecurityRef) -> Option<AccountEtfComposition> {
        let identifier = security
            .isin
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(security.ticker.as_str());
        let comp = self.0.fetch_composition(identifier).await?;
        Some(AccountEtfComposition {
            companies: map_etf_slices(comp.companies),
            countries: map_etf_slices(comp.countries),
            sectors: map_etf_slices(comp.sectors),
            source: Some(comp.source),
            as_of: comp.as_of,
            facts: None,
            index_proxy_isin: None,
            countries_other: comp.countries_other,
            sectors_other: comp.sectors_other,
            ambiguous_sectors: map_ambiguous_sectors(comp.ambiguous_sectors),
            dropped_substitution_basket: false,
        })
    }
}

struct JustEtfComposition {
    justetf: Arc<JustEtf>,
    boursorama: Arc<Boursorama>,
}

#[async_trait]
impl EtfCompositionProvider for JustEtfComposition {
    fn supports(&self, security: &SecurityRef) -> bool {
        JustEtf::supports(security.isin.as_deref())
    }

    async fn fetch(&self, security: &SecurityRef) -> Option<AccountEtfComposition> {
        let isin = security.isin.as_deref()?;
        let mut comp = self.justetf.fetch(isin).await?;
        let candidate_proxy =
            proxy_isin_for_index(comp.index_name.as_deref(), comp.investment_focus.as_deref());
        let mut used_proxy = false;
        if comp.countries.is_empty()
            && comp.sectors.is_empty()
            && let Some(proxy_isin) = candidate_proxy
            && !proxy_isin.eq_ignore_ascii_case(isin)
        {
            let proxy = match self.boursorama.fetch_composition(proxy_isin).await {
                Some(p) => Some(p),
                None => self.justetf.fetch(proxy_isin).await,
            };
            if let Some(p) = proxy
                && (!p.countries.is_empty()
                    || !p.sectors.is_empty()
                    || !p.ambiguous_sectors.is_empty())
            {
                comp.countries = p.countries;
                comp.sectors = p.sectors;
                comp.countries_other = p.countries_other;
                comp.sectors_other = p.sectors_other;
                comp.ambiguous_sectors = p.ambiguous_sectors;
                if comp.companies.is_empty() {
                    comp.companies = p.companies;
                }
                comp.source = format!("{} (proxy)", p.source);
                if comp.as_of.is_none() {
                    comp.as_of = p.as_of;
                }
                used_proxy = true;
            }
        }
        let facts = comp.facts.map(|f| AccountFundFacts {
            ter_percent: f.ter_percent,
            distribution_policy: f.distribution_policy.map(|p| {
                match p {
                    DistributionPolicy::Accumulating => "ACCUMULATING",
                    DistributionPolicy::Distributing => "DISTRIBUTING",
                }
                .to_owned()
            }),
            replication: f.replication.map(|r| {
                match r {
                    Replication::Physical => "PHYSICAL",
                    Replication::Synthetic => "SYNTHETIC",
                }
                .to_owned()
            }),
            domicile_country_key: f.domicile_country_key,
            source: Some(f.source),
        });
        Some(AccountEtfComposition {
            companies: map_etf_slices(comp.companies),
            countries: map_etf_slices(comp.countries),
            sectors: map_etf_slices(comp.sectors),
            source: Some(comp.source),
            as_of: comp.as_of,
            facts,
            index_proxy_isin: (!used_proxy)
                .then_some(candidate_proxy)
                .flatten()
                .map(str::to_owned),
            countries_other: comp.countries_other,
            sectors_other: comp.sectors_other,
            ambiguous_sectors: map_ambiguous_sectors(comp.ambiguous_sectors),
            dropped_substitution_basket: false,
        })
    }

    async fn fetch_index_proxy(&self, proxy_isin: &str) -> Option<AccountEtfComposition> {
        let proxy = match self.boursorama.fetch_composition(proxy_isin).await {
            Some(p) => Some(p),
            None => self.justetf.fetch(proxy_isin).await,
        }?;
        if proxy.countries.is_empty()
            && proxy.sectors.is_empty()
            && proxy.ambiguous_sectors.is_empty()
        {
            return None;
        }
        Some(AccountEtfComposition {
            companies: map_etf_slices(proxy.companies),
            countries: map_etf_slices(proxy.countries),
            sectors: map_etf_slices(proxy.sectors),
            source: Some(format!("{} (proxy)", proxy.source)),
            as_of: proxy.as_of,
            facts: None,
            index_proxy_isin: None,
            countries_other: proxy.countries_other,
            sectors_other: proxy.sectors_other,
            ambiguous_sectors: map_ambiguous_sectors(proxy.ambiguous_sectors),
            dropped_substitution_basket: false,
        })
    }
}

/// SecurityProfileService.refreshStale: refreshes stale security_profile rows from Yahoo +
/// Boursorama + justETF, committing each ticker in its own short transaction.
struct MarketSecurityProfiles {
    state_ref: StateRef,
    yahoo: Arc<YahooFinance>,
    boursorama: Arc<Boursorama>,
    clock: AppClock,
    pacing: Duration,
}

const PROFILE_REFRESH_AFTER_DAYS: i64 = 30;
const PROFILE_RETRY_FAILURE_DAYS: i64 = 3;

#[derive(crate::db::DbFromRow)]
struct ProfileFreshness {
    ticker: String,
    status: String,
    refreshed_at: Option<DateTime<Utc>>,
    last_attempt_at: Option<DateTime<Utc>>,
    isin: Option<String>,
}

fn profile_is_due(
    row: Option<&ProfileFreshness>,
    success_cutoff: DateTime<Utc>,
    failure_cutoff: DateTime<Utc>,
) -> bool {
    let Some(p) = row else {
        return true;
    };
    if p.status == "FAILED" {
        return p.last_attempt_at.is_none_or(|at| at < failure_cutoff);
    }
    let Some(refreshed_at) = p.refreshed_at else {
        return true;
    };
    if refreshed_at >= success_cutoff {
        return false;
    }
    // An expired OK profile whose last retry failed transiently keeps its old refreshed_at and
    // status = 'OK'; wait failure_cutoff before retrying again.
    p.last_attempt_at
        .is_none_or(|at| at <= refreshed_at || at < failure_cutoff)
}

#[async_trait]
impl SecurityProfileRefresher for MarketSecurityProfiles {
    async fn refresh_stale(&self, db: &Db, tickers: &BTreeSet<String>, limit: usize) -> usize {
        if tickers.is_empty() || limit == 0 {
            return 0;
        }
        let Some(state) = self.state_ref.get() else {
            return 0;
        };
        let upper: BTreeSet<String> = tickers
            .iter()
            .filter(|t| !java_is_blank(t) && crate::ledger::providers::has_security_profile(t))
            .map(|t| t.to_uppercase())
            .collect();
        if upper.is_empty() {
            return 0;
        }
        let keys: Vec<&str> = upper.iter().map(String::as_str).collect();
        let known: HashMap<String, ProfileFreshness> =
            match crate::db::query_as::<ProfileFreshness>(
                "SELECT ticker, status, refreshed_at, last_attempt_at, isin \
             FROM security_profile WHERE ticker = ANY($1)",
            )
            .bind(keys.as_slice())
            .fetch_all(db)
            .await
            {
                Ok(rows) => rows
                    .into_iter()
                    .map(|r| (r.ticker.to_uppercase(), r))
                    .collect(),
                Err(e) => {
                    tracing::warn!("Could not load security profiles: {e}");
                    return 0;
                }
            };

        let now = self.clock.now();
        let success_cutoff = now - chrono::Duration::days(PROFILE_REFRESH_AFTER_DAYS);
        let failure_cutoff = now - chrono::Duration::days(PROFILE_RETRY_FAILURE_DAYS);

        let mut due: Vec<String> = upper
            .into_iter()
            .filter(|t| profile_is_due(known.get(t), success_cutoff, failure_cutoff))
            .collect();
        // Prioritize never-fetched profiles (no row, NEVER_FETCHED, or NULL refreshed_at) ahead of
        // expired FAILED/NO_DATA and expired OK profiles so newly added holdings classify first.
        due.sort_by(|a, b| {
            let key = |t: &str| {
                let row = known.get(t);
                let tier: u8 = match row {
                    None => 0,
                    Some(p) if p.status == "NEVER_FETCHED" || p.refreshed_at.is_none() => 0,
                    Some(p) if p.status == "FAILED" || p.status == "NO_DATA" => 1,
                    Some(_) => 2,
                };
                let refreshed = row.and_then(|p| p.refreshed_at);
                (tier, refreshed)
            };
            key(a).cmp(&key(b)).then_with(|| a.cmp(b))
        });
        due.truncate(limit);

        let mut refreshed = 0usize;
        for (attempt, ticker) in due.iter().enumerate() {
            if self.yahoo.cooldown().active() {
                tracing::info!(
                    "Yahoo cooldown active; pausing security profile refresh after {attempt} ticker(s)"
                );
                break;
            }
            if attempt > 0 && !self.pacing.is_zero() {
                tokio::time::sleep(self.pacing).await;
            }
            let existing = known.get(ticker);
            let known_isin = existing.and_then(|p| p.isin.clone());
            let existing_status = existing.map(|p| p.status.as_str());
            match self
                .refresh_one(&state, db, ticker, known_isin.as_deref(), existing_status)
                .await
            {
                Ok(true) => refreshed += 1,
                Ok(false) => {}
                Err(e) => {
                    tracing::warn!("Security profile refresh failed for {ticker}: {e}");
                }
            }
        }
        refreshed
    }
}

impl MarketSecurityProfiles {
    async fn refresh_one(
        &self,
        state: &AppState,
        db: &Db,
        upper: &str,
        stored_isin: Option<&str>,
        existing_status: Option<&str>,
    ) -> AppResult<bool> {
        let now = self.clock.now();
        let mut isin = stored_isin
            .filter(|i| is_isin(i))
            .or_else(|| is_isin(upper).then_some(upper))
            .map(str::to_owned);

        let insight = crate::accounts::security::get_insight(
            db,
            &state.accounts.analysis,
            upper,
            None,
            isin.as_deref(),
            now,
        )
        .await?;

        let mut sector_key: Option<String> = None;
        let mut country_key: Option<String> = None;
        let mut source: Option<String> = None;
        let mut as_of: Option<NaiveDate> = None;
        let mut slices: Vec<(&'static str, String, Decimal)> = Vec::new();
        let mut replace_slices = false;
        let mut ter_percent: Option<Decimal> = None;
        let mut distribution_policy: Option<String> = None;
        let mut replication: Option<String> = None;
        let mut domicile_country: Option<String> = None;

        let resolved = if let Some(comp) = insight.composition {
            source = comp.source;
            as_of = comp.as_of;
            collect_slices(&mut slices, "COMPANY", &comp.companies, None);
            collect_slices(
                &mut slices,
                "COUNTRY",
                &comp.countries,
                comp.countries_other,
            );
            collect_slices(&mut slices, "SECTOR", &comp.sectors, comp.sectors_other);
            if !slices.is_empty() || comp.dropped_substitution_basket {
                replace_slices = true;
            }
            let has_facts = comp.facts.is_some();
            if let Some(facts) = comp.facts {
                ter_percent = facts.ter_percent;
                distribution_policy = facts.distribution_policy;
                replication = facts.replication;
                domicile_country = facts.domicile_country_key;
            }
            !slices.is_empty() || has_facts
        } else if insight.asset_type == "STOCK" {
            let mut sources: Vec<&'static str> = Vec::new();
            // The answer that said an ISIN is a share's carried its sector: it is not asked again.
            let mut sector = insight.listing_sector.clone();
            if sector.is_none() {
                sector = self.yahoo.equity_sector(upper).await;
            }
            if sector.is_none()
                && let Some(known_isin) = isin.as_deref().filter(|i| *i != upper)
            {
                // A ticker Yahoo does not chart has no search quote of its own; the ISIN's
                // listing names the same company.
                sector = self.yahoo.equity_sector(known_isin).await;
            }
            if let Some(sector) = sector {
                sector_key = Some(sector);
                sources.push("Yahoo Finance");
            }
            if let Some(known_isin) = isin.as_deref() {
                // ISIN is already known (even if supranational such as XS…): derive country from
                // its prefix without issuing a redundant Boursorama quote lookup.
                if let Some(code) = crate::market::boursorama::country_from_isin(known_isin) {
                    country_key = Some(code);
                    if sources.is_empty() {
                        sources.push("ISIN");
                    }
                }
            } else if let Some(found_isin) = self.boursorama.fetch_equity_isin(upper).await {
                if let Some(code) = crate::market::boursorama::country_from_isin(&found_isin) {
                    country_key = Some(code);
                    sources.push("Boursorama");
                }
                isin = Some(found_isin);
            }
            if !sources.is_empty() {
                source = Some(sources.join(" · "));
            }
            let has_any = sector_key.is_some() || country_key.is_some();
            if has_any {
                replace_slices = true;
            }
            has_any
        } else {
            false
        };

        if !resolved && self.yahoo.cooldown().active() {
            match existing_status {
                None | Some("NEVER_FETCHED") => {
                    tracing::debug!(
                        "Yahoo cooldown active; leaving new/never-fetched security profile untouched for {upper}"
                    );
                    return Ok(false);
                }
                Some("OK") => {
                    // Fall through to the upsert below, which preserves status='OK',
                    // refreshed_at, asset_type, and slices while recording last_attempt_at.
                }
                Some(_) => {
                    crate::db::query(
                        "UPDATE security_profile \
                            SET status = 'FAILED', \
                                last_error = $2, \
                                last_attempt_at = $3, \
                                updated_at = $3 \
                          WHERE ticker = $1 AND status <> 'OK'",
                    )
                    .bind(upper)
                    .bind("rate limited")
                    .bind(now)
                    .execute(db)
                    .await?;
                    return Ok(false);
                }
            }
        }

        let status = if resolved { "OK" } else { "NO_DATA" };
        let preserving_ok = !resolved && existing_status == Some("OK");
        let mut tx = db.begin().await?;
        let profile_id: i64 = crate::db::query_scalar(
            "INSERT INTO security_profile \
             (ticker, asset_type, isin, sector_key, country_key, source, as_of, status, last_error, \
              last_attempt_at, refreshed_at, ter_percent, distribution_policy, replication, domicile_country, \
              created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NULL, $9, $9, $10, $11, $12, $13, $9, $9) \
             ON CONFLICT (ticker) DO UPDATE SET \
              asset_type = CASE \
                  WHEN EXCLUDED.asset_type = 'UNKNOWN' AND security_profile.asset_type <> 'UNKNOWN' THEN security_profile.asset_type \
                  ELSE EXCLUDED.asset_type \
              END, \
              isin = COALESCE(security_profile.isin, EXCLUDED.isin), \
              sector_key = CASE \
                  WHEN $14 AND EXCLUDED.asset_type = 'STOCK' THEN COALESCE(EXCLUDED.sector_key, security_profile.sector_key) \
                  WHEN $14 THEN EXCLUDED.sector_key \
                  ELSE security_profile.sector_key \
              END, \
              country_key = CASE \
                  WHEN $14 AND EXCLUDED.asset_type = 'STOCK' THEN COALESCE(EXCLUDED.country_key, security_profile.country_key) \
                  WHEN $14 THEN EXCLUDED.country_key \
                  ELSE security_profile.country_key \
              END, \
              source = COALESCE(EXCLUDED.source, security_profile.source), \
              as_of = COALESCE(EXCLUDED.as_of, security_profile.as_of), \
              status = CASE \
                  WHEN EXCLUDED.status = 'NO_DATA' AND security_profile.status = 'OK' THEN security_profile.status \
                  ELSE EXCLUDED.status \
              END, \
              last_error = CASE \
                  WHEN EXCLUDED.status = 'NO_DATA' AND security_profile.status = 'OK' THEN security_profile.last_error \
                  ELSE NULL \
              END, \
              last_attempt_at = EXCLUDED.last_attempt_at, \
              refreshed_at = CASE \
                  WHEN EXCLUDED.status = 'NO_DATA' AND security_profile.status = 'OK' THEN security_profile.refreshed_at \
                  ELSE EXCLUDED.refreshed_at \
              END, \
              ter_percent = COALESCE(EXCLUDED.ter_percent, security_profile.ter_percent), \
              distribution_policy = COALESCE(EXCLUDED.distribution_policy, security_profile.distribution_policy), \
              replication = COALESCE(EXCLUDED.replication, security_profile.replication), \
              domicile_country = COALESCE(EXCLUDED.domicile_country, security_profile.domicile_country), \
              updated_at = EXCLUDED.updated_at \
             RETURNING id",
        )
        .bind(upper)
        .bind(&insight.asset_type)
        .bind(&isin)
        .bind(&sector_key)
        .bind(&country_key)
        .bind(&source)
        .bind(as_of)
        .bind(status)
        .bind(now)
        .bind(ter_percent)
        .bind(&distribution_policy)
        .bind(&replication)
        .bind(&domicile_country)
        .bind(replace_slices)
        .fetch_one(&mut tx)
        .await?;

        if replace_slices {
            crate::db::query("DELETE FROM security_composition_slice WHERE profile_id = $1")
                .bind(profile_id)
                .execute(&mut tx)
                .await?;
            for (kind, label, percent) in &slices {
                crate::db::query(
                    "INSERT INTO security_composition_slice (profile_id, kind, label, percent) \
                     VALUES ($1, $2, $3, $4)",
                )
                .bind(profile_id)
                .bind(*kind)
                .bind(label)
                .bind(percent)
                .execute(&mut tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(!preserving_ok)
    }
}

fn collect_slices(
    target: &mut Vec<(&'static str, String, Decimal)>,
    kind: &'static str,
    source: &[AccountWeightedSlice],
    explicit_other: Option<Decimal>,
) {
    let mut index_by_label: HashMap<String, usize> = HashMap::new();
    let push_or_sum_other = |target: &mut Vec<(&'static str, String, Decimal)>,
                             index_by_label: &mut HashMap<String, usize>,
                             percent: Decimal| {
        if let Some(&pos) = index_by_label.get("other") {
            target[pos].2 += percent;
        } else {
            let pos = target.len();
            index_by_label.insert("other".to_owned(), pos);
            target.push((kind, "other".to_owned(), percent));
        }
    };
    for slice in source {
        let Some(label) = slice.label.as_deref().filter(|l| !java_is_blank(l)) else {
            continue;
        };
        let Some(percent) = slice.percent.filter(|p| *p > Decimal::ZERO) else {
            continue;
        };
        if label == "other" && kind != "COMPANY" {
            push_or_sum_other(target, &mut index_by_label, percent);
            continue;
        }
        if index_by_label.contains_key(label) {
            // Parsers already sum distinct raw labels mapping to one canonical key and
            // disambiguate known collisions; never silently add a duplicate named slice here.
            if kind != "COMPANY" {
                tracing::debug!(
                    kind,
                    label,
                    "Unexpected duplicate canonical slice during persistence; routing to other"
                );
                push_or_sum_other(target, &mut index_by_label, percent);
            }
            continue;
        }
        let pos = target.len();
        index_by_label.insert(label.to_owned(), pos);
        target.push((kind, label.to_owned(), percent));
    }
    if let Some(other_pct) = explicit_other.filter(|p| *p > Decimal::ZERO)
        && kind != "COMPANY"
    {
        push_or_sum_other(target, &mut index_by_label, other_pct);
    }
}

// ---------------------------------------------------------------------------
// Track T4 wealth history seam (T2 -> T4)
// ---------------------------------------------------------------------------

struct AccountsHistorySource;

#[async_trait]
impl HistorySource for AccountsHistorySource {
    async fn build_history(
        &self,
        state: &AppState,
        account_ids: &[i64],
        months: i32,
        split: bool,
        member_id: i64,
    ) -> AppResult<Vec<WealthNetWorthPoint>> {
        let mut conn = state.db.pool_handle();
        let points = crate::accounts::history::build_history(
            state,
            &mut conn,
            account_ids,
            months,
            split,
            member_id,
        )
        .await?;
        Ok(points
            .into_iter()
            .map(|p| WealthNetWorthPoint {
                date: p.date,
                total: Some(p.total),
                invested: p.invested,
                pnl: p.pnl,
                accounts: p.accounts.map(|map| {
                    map.into_iter()
                        .map(|(id, ap)| {
                            (
                                id,
                                WealthAccountPoint {
                                    total: Some(ap.total),
                                    invested: ap.invested,
                                    pnl: ap.pnl,
                                },
                            )
                        })
                        .collect()
                }),
            })
            .collect())
    }
}

// ---------------------------------------------------------------------------
// Track T5 sync seams (T6 sidecars, T3 recurring, T4 prices/SCPI, T2 identities)
// ---------------------------------------------------------------------------

struct ConnectorSidecars;

#[async_trait]
impl SidecarSources for ConnectorSidecars {
    async fn resync_reporting(
        &self,
        state: &AppState,
        source: &'static str,
        member_id: i64,
    ) -> SourceSyncResult {
        use crate::connectors;
        use SidecarBank as Bank;
        match Bank::from_source(source) {
            Some(Bank::Amex) => connectors::amex::resync_reporting(state, member_id).await,
            Some(Bank::Amundi) => connectors::amundi::resync_reporting(state, member_id).await,
            Some(Bank::Bnp) => connectors::bnp::resync_reporting(state, member_id).await,
            Some(Bank::BourseDirect) => {
                connectors::bourse_direct::resync_reporting(state, member_id).await
            }
            Some(Bank::Bourso) => connectors::bourso::resync_reporting(state, member_id).await,
            Some(Bank::Bricks) => connectors::bricks::resync_reporting(state, member_id).await,
            Some(Bank::Lbp) => connectors::lbp::resync_reporting(state, member_id).await,
            Some(Bank::Cic) => connectors::cic::resync_reporting(state, member_id).await,
            Some(Bank::Cmes) => connectors::cmes::resync_reporting(state, member_id).await,
            Some(Bank::Corum) => connectors::corum::resync_reporting(state, member_id).await,
            Some(Bank::Fortuneo) => connectors::fortuneo::resync_reporting(state, member_id).await,
            Some(Bank::Linxea) => connectors::linxea::resync_reporting(state, member_id).await,
            Some(Bank::Natixis) => connectors::natixis::resync_reporting(state, member_id).await,
            Some(Bank::PremiereBrique) => {
                connectors::premiere_brique::resync_reporting(state, member_id).await
            }
            Some(Bank::SocieteGenerale) => connectors::sg::resync_reporting(state, member_id).await,
            Some(Bank::Sofidy) => connectors::sofidy::resync_reporting(state, member_id).await,
            Some(Bank::TradeRepublic) => {
                connectors::trade_republic::resync_reporting(state, member_id).await
            }
            Some(Bank::BanquePopulaire) => {
                connectors::banque_populaire::BANK
                    .resync_reporting(state, member_id)
                    .await
            }
            Some(Bank::CaisseEpargne) => {
                connectors::caisse_epargne::BANK
                    .resync_reporting(state, member_id)
                    .await
            }
            None if source == "revolut" => {
                connectors::revolut::resync_reporting(state, member_id).await
            }
            None if source == "degiro" => {
                connectors::degiro::resync_reporting(state, member_id).await
            }
            // A missing dispatch must never look like a member who has no account. No source
            // names the external connectors as a whole: each one has a source of its own.
            None | Some(Bank::External) => {
                let declared = state.connectors.external.declared();
                match declared.iter().find(|c| c.owner().source() == source) {
                    Some(connector) => {
                        connectors::external::sync::resync_reporting(state, connector, member_id)
                            .await
                    }
                    None => SourceSyncResult {
                        source: source.to_owned(),
                        status: crate::ledger::sidecar::SyncStatus::Failed,
                        message: "Unknown sync source".to_owned(),
                    },
                }
            }
        }
    }
}

struct BudgetRecurringDetection;

#[async_trait]
impl RecurringDetection for BudgetRecurringDetection {
    async fn detect(&self, state: &AppState, member_id: i64, today: NaiveDate) -> AppResult<()> {
        crate::budget::detection::detect(state, member_id, today)
            .await
            .map(|_| ())
    }
}

struct MarketWalletPrices(Arc<PriceService>);

#[async_trait]
impl WalletPrices for MarketWalletPrices {
    async fn refresh_prices(
        &self,
        tickers: &BTreeSet<String>,
        _today: NaiveDate,
    ) -> HashMap<String, Decimal> {
        self.0.refresh_prices(tickers).await
    }
}

struct RecordedIbkrIdentities {
    db: Db,
    clock: AppClock,
}

#[async_trait]
impl IbkrSecurityIdentities for RecordedIbkrIdentities {
    async fn record(&self, isin_by_ticker: &[(String, String)]) {
        let map: BTreeMap<String, String> = isin_by_ticker.iter().cloned().collect();
        RecordedSecurityIdentities::new(self.db.clone())
            .record(&map, self.clock.now())
            .await;
    }

    async fn record_on(&self, conn: &mut DbHandle<'_>, isin_by_ticker: &[(String, String)]) {
        let map: BTreeMap<String, String> = isin_by_ticker.iter().cloned().collect();
        RecordedSecurityIdentities::new(self.db.clone())
            .record_on(conn, &map, self.clock.now())
            .await;
    }
}

struct WealthLouveScpi;

#[async_trait]
impl LouveScpi for WealthLouveScpi {
    async fn reconcile(
        &self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        funds: &[LouveSyncedFund],
        unsupported: &[LouveUnsupportedFund],
        synced_at: DateTime<Utc>,
    ) -> AppResult<Vec<(String, LouveScpiOutcome)>> {
        let mapped_funds: Vec<WealthSyncedFund> = funds
            .iter()
            .map(|f| WealthSyncedFund {
                fund_code: f.fund_code.clone(),
                label: f.label.clone(),
                quantity: f.quantity,
                subscription_price: f.subscription_price,
                withdrawal_price: f.withdrawal_price,
                management_company: f.management_company.clone(),
                isin: f.isin.clone(),
                annual_distribution_per_share: f.annual_distribution_per_share,
                distribution_frequency: f.distribution_frequency.map(|d| {
                    match d {
                        LouveDistFreq::Monthly => "MONTHLY",
                        LouveDistFreq::Quarterly => "QUARTERLY",
                    }
                    .to_owned()
                }),
            })
            .collect();
        let mapped_unsupported: Vec<WealthUnsupportedFund> = unsupported
            .iter()
            .map(|u| WealthUnsupportedFund {
                fund_code: u.fund_code.clone(),
                label: u.label.clone(),
            })
            .collect();
        let outcomes = crate::wealth::scpi::reconciler::reconcile(
            conn,
            member_id,
            WealthScpiProvider::Louve,
            &mapped_funds,
            &mapped_unsupported,
            synced_at,
        )
        .await?;
        Ok(outcomes
            .into_iter()
            .map(|(code, o)| (code, map_louve_outcome(o)))
            .collect())
    }
}

fn map_louve_outcome(o: WealthScpiOutcome) -> LouveScpiOutcome {
    match o {
        WealthScpiOutcome::Created => LouveScpiOutcome::Created,
        WealthScpiOutcome::Linked => LouveScpiOutcome::Linked,
        WealthScpiOutcome::Updated => LouveScpiOutcome::Updated,
        WealthScpiOutcome::PriceIncomplete => LouveScpiOutcome::PriceIncomplete,
        WealthScpiOutcome::Ambiguous => LouveScpiOutcome::Ambiguous,
        WealthScpiOutcome::Ignored => LouveScpiOutcome::Ignored,
        WealthScpiOutcome::MissingAtProvider => LouveScpiOutcome::MissingAtProvider,
        WealthScpiOutcome::UnsupportedOwnership => LouveScpiOutcome::UnsupportedOwnership,
    }
}

// ---------------------------------------------------------------------------
// Track T6 connector seams (T4 prices, symbol catalog, SCPI, savings)
// ---------------------------------------------------------------------------

struct MarketPriceBackfill(Arc<PriceService>);

#[async_trait]
impl PriceBackfill for MarketPriceBackfill {
    async fn backfill(&self, tickers: &BTreeSet<String>, from: NaiveDate) -> anyhow::Result<usize> {
        // Yahoo refuses ISINs: an ISIN-keyed line (or a price alias target) takes the ISIN route
        // and is stored under the ISIN, as the startup backfill does (#702).
        let (isins, others): (BTreeSet<String>, BTreeSet<String>) = tickers
            .iter()
            .cloned()
            .partition(|key| crate::ledger::instrument::is_isin(key));
        let mut saved = 0;
        if !others.is_empty() {
            saved += self
                .0
                .backfill_historical_prices(&others, from, false)
                .await;
        }
        if !isins.is_empty() {
            saved += self.0.backfill_isin_history(&isins, from).await;
        }
        Ok(saved)
    }
}

struct YahooSymbolCatalog(Arc<YahooFinance>);

#[async_trait]
impl SymbolCatalog for YahooSymbolCatalog {
    async fn has_quote(&self, ticker: &str) -> bool {
        self.0.has_quote(ticker).await
    }
}

struct WealthConnectorScpi;

#[async_trait]
impl ConnectorScpiFunds for WealthConnectorScpi {
    async fn reconcile(
        &self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        provider: ConnectorScpiProvider,
        funds: &[ConnectorSyncedFund],
        synced_at: DateTime<Utc>,
    ) -> AppResult<Vec<(String, ConnectorScpiOutcome)>> {
        let wealth_provider = match provider {
            ConnectorScpiProvider::Corum => WealthScpiProvider::Corum,
            ConnectorScpiProvider::Sofidy => WealthScpiProvider::Sofidy,
        };
        let mapped: Vec<WealthSyncedFund> = funds
            .iter()
            .map(|f| WealthSyncedFund {
                fund_code: f.fund_code.clone(),
                label: f.label.clone(),
                quantity: f.quantity,
                subscription_price: f.subscription_price,
                withdrawal_price: f.withdrawal_price,
                management_company: None,
                isin: None,
                annual_distribution_per_share: None,
                distribution_frequency: None,
            })
            .collect();
        let outcomes = crate::wealth::scpi::reconciler::reconcile(
            conn,
            member_id,
            wealth_provider,
            &mapped,
            &[],
            synced_at,
        )
        .await?;
        Ok(outcomes
            .into_iter()
            .map(|(code, o)| (code, map_connector_scpi_outcome(o)))
            .collect())
    }

    async fn close_unlisted(
        &self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        provider: ConnectorScpiProvider,
        listed: &HashSet<String>,
        now: DateTime<Utc>,
    ) -> AppResult<usize> {
        RecordedScpiFunds
            .close_unlisted(conn, member_id, provider, listed, now)
            .await
    }
}

fn map_connector_scpi_outcome(o: WealthScpiOutcome) -> ConnectorScpiOutcome {
    match o {
        WealthScpiOutcome::Created => ConnectorScpiOutcome::Created,
        WealthScpiOutcome::Linked => ConnectorScpiOutcome::Linked,
        WealthScpiOutcome::Updated => ConnectorScpiOutcome::Updated,
        WealthScpiOutcome::PriceIncomplete => ConnectorScpiOutcome::PriceIncomplete,
        WealthScpiOutcome::Ambiguous => ConnectorScpiOutcome::Ambiguous,
        WealthScpiOutcome::Ignored => ConnectorScpiOutcome::Ignored,
        WealthScpiOutcome::MissingAtProvider | WealthScpiOutcome::UnsupportedOwnership => {
            ConnectorScpiOutcome::MissingAtProvider
        }
    }
}

struct WealthSavingsAutoConfig;

#[async_trait]
impl SavingsAutoConfig for WealthSavingsAutoConfig {
    async fn configure_if_missing(
        &self,
        conn: &mut DbHandle<'_>,
        account_id: i64,
        account_type: AccountType,
    ) -> sqlx::Result<bool> {
        let (product, rate, ceiling) = match account_type {
            AccountType::LivretA => (
                SavingsProduct::LivretA,
                RegulatedRates::LIVRET_A,
                RegulatedRates::LIVRET_A_CEILING,
            ),
            AccountType::Ldds => (
                SavingsProduct::Ldds,
                RegulatedRates::LDDS,
                RegulatedRates::LDDS_CEILING,
            ),
            AccountType::Lep => (
                SavingsProduct::Lep,
                RegulatedRates::LEP,
                RegulatedRates::LEP_CEILING,
            ),
            _ => return Ok(false),
        };
        insert_if_absent(
            conn,
            &SavingsConfig {
                account_id,
                product,
                annual_rate: rate.parse().expect("regulated rate literal"),
                rate_basis: RateBasis::Net,
                tax_rate_pct: None,
                ceiling: Some(ceiling.parse().expect("regulated ceiling literal")),
            },
        )
        .await
    }
}
