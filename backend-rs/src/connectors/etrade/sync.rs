//! EtradeSyncService and EtradeAdapter: the sidecar calls, the strict validation of the stock-plan
//! snapshot, and its write: one BROKERAGE account per plan account with the ESPP and DRIP lots
//! merged by ticker, valued from the live EUR price path, plus each active lot as a dated purchase
//! so the ledger reconstructs the balance history before the first sync.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::connectors::sidecar::remote_view::{self, Viewport};
use crate::connectors::sidecar::template::error;
use crate::connectors::sidecar::{
    CallError, JobResult, SessionStatusResponse, SidecarClient, SidecarHttp, SidecarSession,
    SyncError, SyncJob, SyncStrategy, SyncTemplate,
};
use crate::db::{AsDbHandle, DbHandle};
use crate::error::{AppError, AppResult};
use crate::ledger::accounts::{self, NewAccount};
use crate::ledger::decimal::{HALF_UP, divide};
use crate::ledger::model::{
    AccountType, HoldingDraft, NewTransaction, Transaction, TransactionType,
};
use crate::ledger::prices::PriceNeeds;
use crate::ledger::providers::ETRADE as PROVIDER;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::sync_values::{clean, limit, weighted_average};
use crate::ledger::valuation::{self, SnapshotContext};
use crate::ledger::{holdings, members, reconstruct, transactions};
use crate::native_sidecars::is_native_url;

const BANK: SidecarBank = SidecarBank::Etrade;
const EXTERNAL_ID_PREFIX: &str = "etrade_";
const ACCOUNT_CURRENCY: &str = "USD";
const ACCOUNT_COLOR: &str = "#6633cc";
const ACCOUNTS_TIMEOUT: Duration = Duration::from_secs(120);
const WEBVIEW_TIMEOUT: Duration = Duration::from_secs(30);
/// The sidecar keeps a remote-browser attempt 10 minutes.
const REMOTE_ATTEMPT_SECONDS: i64 = 660;
const MAX_TICKER_LENGTH: usize = 30;
const MAX_NAME_LENGTH: usize = 100;
const LOT_ID_PREFIX: &str = "etrade_lot_";
const SALE_ID_PREFIX: &str = "etrade_sale_";
const MAX_LOT_ID_LENGTH: usize = 80;

fn is_desktop(state: &AppState) -> bool {
    state.config.desktop.eq_ignore_ascii_case("true")
}

fn remote_browser_available(state: &AppState) -> bool {
    let base = state.connectors.base_url(BANK.service_name());
    !base.is_empty() && !is_native_url(base)
}

fn webview_supported(state: &AppState) -> bool {
    !is_desktop(state) && remote_browser_available(state)
}

fn status_of(state: &AppState, session: &SidecarSession) -> SessionStatusResponse {
    SessionStatusResponse::of(session).with_webview_supported(webview_supported(state))
}

fn profile_key(member_id: i64) -> String {
    format!("member-{member_id}")
}

fn client(state: &AppState) -> SidecarClient {
    SidecarClient::new(state, BANK, SidecarErrorCode::AuthAttemptExpired)
}

fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, true)
}

pub struct Strategy;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Position {
    symbol: Option<String>,
    label: Option<String>,
    quantity: Option<Decimal>,
    buying_price_usd: Option<Decimal>,
    quote_currency: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Lot {
    external_id: Option<String>,
    symbol: Option<String>,
    acquired_date: Option<NaiveDate>,
    quantity: Option<Decimal>,
    buying_price_usd: Option<Decimal>,
    source: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountData {
    external_id: Option<String>,
    name: Option<String>,
    #[serde(rename = "type")]
    account_type: Option<String>,
    currency: Option<String>,
    positions: Option<Vec<Option<Position>>>,
    lots: Option<Vec<Option<Lot>>>,
    #[serde(default)]
    snapshot_complete: Option<bool>,
}

pub struct PreparedAccount {
    external_id: String,
    name: String,
    positions: Vec<PreparedPosition>,
    lots: Vec<PreparedLot>,
}

#[derive(Debug, Clone)]
struct PreparedLot {
    external_id: String,
    ticker: String,
    date: NaiveDate,
    quantity: Decimal,
    price_usd: Option<Decimal>,
    source: Option<String>,
}

struct PreparedPosition {
    ticker: String,
    name: String,
    quantity: Decimal,
    average_buy_in_usd: Option<Decimal>,
}

fn invalid(message: &str) -> SyncError {
    error(SidecarErrorCode::InvalidData, message)
}

fn incomplete(message: &str) -> SyncError {
    error(SidecarErrorCode::PortfolioIncomplete, message)
}

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Vec<PreparedAccount>;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Vec<PreparedAccount>> {
        let fetched: Vec<Option<AccountData>> = job
            .read_snapshot(state, || async {
                client(state)
                    .post(
                        "/accounts",
                        &json!({ "sessionState": job.plain_state }),
                        ACCOUNTS_TIMEOUT,
                        "Could not fetch E*TRADE stock-plan holdings",
                        None,
                    )
                    .await
            })
            .await?;
        prepare_accounts(fetched).map_err(Into::into)
    }

    fn price_needs(&self, prepared: &Self::Prepared) -> PriceNeeds {
        let mut needs = PriceNeeds::default();
        // `commit` always reads the USD rate, even for an empty or closing snapshot: prefetch it
        // before the write transaction so SQLite's writer is never held across the lookup.
        needs.currency(ACCOUNT_CURRENCY);
        for account in prepared {
            needs.account(AccountType::Brokerage, ACCOUNT_CURRENCY, None, [""; 0]);
            for position in &account.positions {
                needs.ticker(&position.ticker);
            }
        }
        needs
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Vec<PreparedAccount>,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        if members::find_by_id(&mut *conn, job.member_id)
            .await?
            .is_none()
        {
            return Err(AppError::NotFound("Family member not found".to_owned()).into());
        }
        let fx_usd = state.ledger.prices.fx_rate_eur("USD").await;
        if fx_usd.is_none()
            && prepared
                .iter()
                .any(|a| a.positions.iter().any(|p| p.average_buy_in_usd.is_some()))
        {
            tracing::warn!("E*TRADE sync has no EUR/USD rate: cost basis is left unknown");
        }
        let today = state.clock.today();
        for data in prepared {
            upsert_account(state, conn, data, job.member_id, synced_at, today, fx_usd).await?;
        }
        close_unlisted_accounts(state, conn, job.member_id, prepared, synced_at, today).await?;
        Ok(())
    }

    async fn after_commit(&self, state: &AppState, job: &SyncJob, prepared: &Vec<PreparedAccount>) {
        let history_external_ids: Vec<String> = prepared
            .iter()
            .map(|account| account.external_id.clone())
            .collect();
        if history_external_ids.is_empty() {
            return;
        }
        let account_ids: Vec<i64> = match crate::db::query_scalar(
            "SELECT id FROM account \
             WHERE member_id = $1 AND deleted_at IS NULL AND is_manual = false \
               AND requisition_id IS NULL AND external_account_id = ANY($2) \
             ORDER BY id",
        )
        .bind(job.member_id)
        .bind(&history_external_ids)
        .fetch_all(&state.db)
        .await
        {
            Ok(ids) => ids,
            Err(e) => {
                tracing::warn!(
                    "E*TRADE history reconstruction could not resolve synced accounts (member={}): {e}",
                    job.member_id
                );
                return;
            }
        };
        if account_ids.is_empty() {
            return;
        }
        backfill_lot_prices(state, prepared, &account_ids, job.member_id).await;
        if let Err(e) = reconstruct::reconstruct_accounts(state, job.member_id, &account_ids).await
        {
            tracing::warn!(
                "E*TRADE history reconstruction failed (member={}): {e}",
                job.member_id
            );
        }
    }

    fn describe(&self, prepared: &Vec<PreparedAccount>) -> String {
        format!("accounts={}", prepared.len())
    }
}

fn prepare_accounts(fetched: Vec<Option<AccountData>>) -> Result<Vec<PreparedAccount>, SyncError> {
    let mut external_ids = std::collections::HashSet::new();
    let mut prepared = Vec::with_capacity(fetched.len());
    for account in fetched {
        let Some(account) = account.filter(|a| a.snapshot_complete == Some(true)) else {
            return Err(incomplete(
                "E*TRADE returned an incomplete stock-plan portfolio",
            ));
        };
        let external_id = stable_external_id(account.external_id.as_deref())?;
        if !external_ids.insert(external_id.clone()) {
            return Err(invalid("E*TRADE returned duplicate stock-plan accounts"));
        }
        if account.account_type.as_deref() != Some("BROKERAGE") {
            return Err(invalid("E*TRADE returned an unsupported account type"));
        }
        if account.currency.as_deref() != Some("USD") {
            return Err(invalid("E*TRADE returned an unsupported account currency"));
        }
        let Some(raw_positions) = account.positions else {
            return Err(invalid("E*TRADE returned incomplete positions"));
        };
        let positions = prepare_positions(raw_positions)?;
        let Some(raw_lots) = account.lots else {
            return Err(invalid("E*TRADE returned no purchase history"));
        };
        let lots = prepare_lots(raw_lots)?;
        prepared.push(PreparedAccount {
            external_id,
            name: limit(account.name.as_deref(), 100, "E*TRADE Stock Plan"),
            positions,
            lots,
        });
    }
    Ok(prepared)
}

fn stable_external_id(raw: Option<&str>) -> Result<String, SyncError> {
    let cleaned =
        clean(raw).ok_or_else(|| invalid("E*TRADE returned an invalid account identifier"))?;
    let external_id = if cleaned.starts_with(EXTERNAL_ID_PREFIX) {
        cleaned
    } else {
        format!("{EXTERNAL_ID_PREFIX}{cleaned}")
    };
    if external_id.encode_utf16().count() > 100 {
        return Err(invalid("E*TRADE returned an invalid account identifier"));
    }
    Ok(external_id)
}

fn prepare_positions(raw: Vec<Option<Position>>) -> Result<Vec<PreparedPosition>, SyncError> {
    let mut positions: Vec<PreparedPosition> = Vec::new();
    for position in raw {
        let Some(position) = position else {
            return Err(invalid("E*TRADE returned an incomplete position"));
        };
        let Some(symbol) = clean(position.symbol.as_deref()) else {
            return Err(invalid("E*TRADE returned a position without a symbol"));
        };
        let ticker = symbol.to_uppercase();
        if ticker.encode_utf16().count() > MAX_TICKER_LENGTH {
            return Err(invalid("E*TRADE returned an invalid instrument identifier"));
        }
        let Some(quantity) = position.quantity else {
            return Err(invalid("E*TRADE returned a position without a quantity"));
        };
        if quantity.is_zero() {
            continue;
        }
        if quantity.is_sign_negative() {
            return Err(invalid("E*TRADE returned a negative quantity"));
        }
        if let Some(price) = position.buying_price_usd
            && price.is_sign_negative()
        {
            return Err(invalid("E*TRADE returned a negative cost price"));
        }
        if let Some(currency) = position.quote_currency.as_deref()
            && currency != "USD"
        {
            return Err(invalid("E*TRADE returned an unsupported quote currency"));
        }
        let name = limit(position.label.as_deref(), MAX_NAME_LENGTH, &ticker);
        let next = PreparedPosition {
            ticker: ticker.clone(),
            name,
            quantity,
            average_buy_in_usd: position.buying_price_usd,
        };
        match positions.iter_mut().find(|p| p.ticker == ticker) {
            Some(existing) => {
                let total = existing.quantity + next.quantity;
                existing.average_buy_in_usd = weighted_average(
                    existing.average_buy_in_usd,
                    existing.quantity,
                    next.average_buy_in_usd,
                    next.quantity,
                    total,
                );
                existing.quantity = total;
            }
            None => positions.push(next),
        }
    }
    positions.retain(|p| !p.quantity.is_zero());
    Ok(positions)
}

fn prepare_lots(raw: Vec<Option<Lot>>) -> Result<Vec<PreparedLot>, SyncError> {
    let mut ids = HashSet::new();
    let mut lots = Vec::new();
    for lot in raw {
        let Some(lot) = lot else {
            return Err(invalid("E*TRADE returned an incomplete purchase history"));
        };
        let Some(symbol) = clean(lot.symbol.as_deref()) else {
            return Err(invalid("E*TRADE returned a purchase without a symbol"));
        };
        let ticker = symbol.to_uppercase();
        if ticker.encode_utf16().count() > MAX_TICKER_LENGTH {
            return Err(invalid("E*TRADE returned an invalid purchase ticker"));
        }
        let Some(date) = lot.acquired_date else {
            return Err(invalid("E*TRADE returned a purchase without a date"));
        };
        let Some(quantity) = lot.quantity else {
            return Err(invalid("E*TRADE returned a purchase without a quantity"));
        };
        if quantity.is_sign_negative() {
            return Err(invalid("E*TRADE returned a negative purchase quantity"));
        }
        if quantity.is_zero() {
            continue;
        }
        if let Some(price) = lot.buying_price_usd
            && price.is_sign_negative()
        {
            return Err(invalid("E*TRADE returned a negative purchase price"));
        }
        if quantity
            .checked_mul(lot.buying_price_usd.unwrap_or_default())
            .is_none()
        {
            return Err(invalid("E*TRADE returned an out-of-range purchase"));
        }
        let Some(external_id) = clean(lot.external_id.as_deref()) else {
            return Err(invalid("E*TRADE returned a purchase without an identifier"));
        };
        if external_id.encode_utf16().count() > MAX_LOT_ID_LENGTH {
            return Err(invalid("E*TRADE returned an invalid purchase identifier"));
        }
        if !ids.insert(external_id.clone()) {
            return Err(invalid("E*TRADE returned duplicate purchase lots"));
        }
        let source =
            clean(lot.source.as_deref()).map(|source| limit(Some(&source), MAX_NAME_LENGTH, ""));
        lots.push(PreparedLot {
            external_id,
            ticker,
            date,
            quantity,
            price_usd: lot.buying_price_usd,
            source,
        });
    }
    Ok(lots)
}

fn lot_row(account_id: i64, lot: &PreparedLot, external_id: String) -> Option<NewTransaction> {
    let amount = match lot.price_usd {
        Some(price) => -lot.quantity.checked_mul(price)?,
        None => Decimal::ZERO,
    };
    let base = format!("Buy {} {}", lot.quantity.normalize(), lot.ticker);
    let description = match lot.source.as_deref() {
        Some(source) if !source.is_empty() => {
            limit(Some(&format!("{base} ({source})")), 255, &base)
        }
        _ => base,
    };
    let mut row = NewTransaction::new(account_id, lot.date, description, amount);
    row.external_id = Some(external_id);
    row.native_currency = "USD".to_owned();
    row.is_manual = false;
    row.budget_neutral = true;
    row.tx_type = Some(TransactionType::Buy);
    row.ticker = Some(lot.ticker.clone());
    row.name = Some(lot.ticker.clone());
    row.quantity = Some(lot.quantity);
    row.price_per_unit = lot.price_usd;
    Some(row)
}

async fn sync_lot_transactions(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    lots: &[PreparedLot],
    today: NaiveDate,
    now: DateTime<Utc>,
) -> JobResult<()> {
    let stored = transactions::find_synced_by_account(&mut *conn, account_id, None).await?;
    let mut buys: HashMap<String, Transaction> = HashMap::new();
    let mut sales: HashMap<String, Transaction> = HashMap::new();
    for row in stored {
        let Some(external_id) = row.external_id.as_deref() else {
            continue;
        };
        if let Some(raw) = external_id.strip_prefix(LOT_ID_PREFIX) {
            buys.insert(raw.to_owned(), row);
        } else if let Some(raw) = external_id.strip_prefix(SALE_ID_PREFIX) {
            sales.insert(raw.to_owned(), row);
        }
    }
    for lot in lots {
        let external_id = format!("{LOT_ID_PREFIX}{}", lot.external_id);
        let Some(buy) = buys.remove(&lot.external_id) else {
            let Some(next) = lot_row(account_id, lot, external_id) else {
                return Err(invalid("E*TRADE returned an out-of-range purchase").into());
            };
            transactions::insert(&mut *conn, &next, now).await?;
            if let Some(sale) = sales.remove(&lot.external_id) {
                transactions::delete(&mut *conn, sale.id).await?;
            }
            continue;
        };
        let bought = buy
            .quantity
            .ok_or_else(|| invalid("E*TRADE stored purchase has no quantity"))?;
        if buy.date != lot.date
            || buy.ticker.as_deref() != Some(lot.ticker.as_str())
            || buy.price_per_unit != lot.price_usd
        {
            return Err(invalid("E*TRADE changed a purchase lot already imported").into());
        }
        if lot.quantity > bought {
            return Err(invalid("E*TRADE reported more shares for an imported lot").into());
        }
        reconcile_lot_sale(
            conn,
            account_id,
            &buy,
            &lot.external_id,
            bought - lot.quantity,
            &mut sales,
            today,
            now,
        )
        .await?;
    }
    for (raw, buy) in buys {
        let Some(quantity) = buy.quantity else {
            continue;
        };
        reconcile_lot_sale(
            conn, account_id, &buy, &raw, quantity, &mut sales, today, now,
        )
        .await?;
    }
    Ok(())
}

/// Keeps one synthetic SELL per lot for the shares no longer reported, dated when first seen.
/// The purchase row itself is never rewritten, and zero proceeds stay unknown (no price).
#[allow(clippy::too_many_arguments)]
async fn reconcile_lot_sale(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    buy: &Transaction,
    raw_lot_id: &str,
    sold_quantity: Decimal,
    sales: &mut HashMap<String, Transaction>,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> JobResult<()> {
    if sold_quantity <= Decimal::ZERO {
        if let Some(sale) = sales.remove(raw_lot_id) {
            transactions::delete(&mut *conn, sale.id).await?;
        }
        return Ok(());
    }
    if let Some(mut sale) = sales.remove(raw_lot_id) {
        if sale.quantity != Some(sold_quantity) {
            let ticker = buy.ticker.clone().unwrap_or_default();
            sale.quantity = Some(sold_quantity);
            sale.description = limit(
                Some(&format!(
                    "Sell {} {ticker} (lot quantity reduced)",
                    sold_quantity.normalize()
                )),
                255,
                "Sell",
            );
            let read_category = sale.category_id;
            transactions::update_synced(&mut *conn, &sale, read_category).await?;
        }
        return Ok(());
    }
    let ticker = buy.ticker.clone().unwrap_or_default();
    let description = limit(
        Some(&format!(
            "Sell {} {ticker} (lot quantity reduced)",
            sold_quantity.normalize()
        )),
        255,
        "Sell",
    );
    let mut sale = NewTransaction::new(account_id, today, description, Decimal::ZERO);
    sale.external_id = Some(format!("{SALE_ID_PREFIX}{raw_lot_id}"));
    sale.native_currency = buy.native_currency.clone();
    sale.is_manual = false;
    sale.budget_neutral = true;
    sale.tx_type = Some(TransactionType::Sell);
    sale.ticker = buy.ticker.clone();
    sale.name = buy.name.clone();
    sale.quantity = Some(sold_quantity);
    transactions::insert(&mut *conn, &sale, now).await?;
    Ok(())
}

async fn backfill_lot_prices(
    state: &AppState,
    prepared: &[PreparedAccount],
    account_ids: &[i64],
    member_id: i64,
) {
    let mut first: BTreeMap<String, NaiveDate> = BTreeMap::new();
    for account in prepared {
        for lot in &account.lots {
            note_first_day(&mut first, &lot.ticker, lot.date);
        }
    }
    let mut conn = state.db.pool_handle();
    for id in account_ids {
        match transactions::find_synced_by_account(&mut conn, *id, None).await {
            Ok(rows) => {
                for row in rows {
                    if let Some(ticker) = row.ticker.as_deref() {
                        note_first_day(&mut first, ticker, row.date);
                    }
                }
            }
            Err(e) => {
                tracing::warn!("E*TRADE: stored purchases not read for the price backfill: {e}")
            }
        }
    }
    match crate::accounts::price_alias::aliases_of(&mut conn, member_id).await {
        Ok(aliases) => {
            let followed: Vec<(String, NaiveDate)> = first
                .iter()
                .filter_map(|(ticker, day)| {
                    aliases.get(ticker).map(|target| (target.clone(), *day))
                })
                .collect();
            for (target, day) in followed {
                note_first_day(&mut first, &target, day);
            }
        }
        Err(e) => tracing::warn!("E*TRADE price aliases unavailable for the backfill: {e}"),
    }
    let mut by_start: BTreeMap<NaiveDate, BTreeSet<String>> = BTreeMap::new();
    for (ticker, day) in first {
        by_start.entry(day).or_default().insert(ticker);
    }
    for (from, tickers) in by_start {
        match state
            .connectors
            .seams
            .price_backfill
            .backfill(&tickers, from)
            .await
        {
            Ok(saved) => tracing::info!(
                "E*TRADE backfilled {saved} price(s) for {} instrument(s) from {from}",
                tickers.len()
            ),
            Err(e) => tracing::warn!(
                "E*TRADE price backfill failed; the reconstructed history will be shorter: {e}"
            ),
        }
    }
}

fn note_first_day(first: &mut BTreeMap<String, NaiveDate>, ticker: &str, day: NaiveDate) {
    let ticker = ticker.trim().to_uppercase();
    if ticker.is_empty() {
        return;
    }
    first
        .entry(ticker)
        .and_modify(|first| *first = (*first).min(day))
        .or_insert(day);
}

async fn close_unlisted_accounts(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
    listed: &[PreparedAccount],
    synced_at: DateTime<Utc>,
    today: NaiveDate,
) -> JobResult<()> {
    let listed_ids: HashSet<&str> = listed.iter().map(|a| a.external_id.as_str()).collect();
    let existing = accounts::find_all_by_member_and_external_id_prefix(
        &mut *conn,
        member_id,
        EXTERNAL_ID_PREFIX,
    )
    .await?;
    for account in existing {
        let Some(external_id) = account.external_account_id.as_deref() else {
            continue;
        };
        if account.is_manual
            || listed_ids.contains(external_id)
            || accounts::kept_by_hand(&account, PROVIDER)
        {
            continue;
        }
        tracing::info!(
            "E*TRADE no longer lists a plan account, closing it at zero (member={member_id}; account={})",
            account.id
        );
        sync_lot_transactions(&mut *conn, account.id, &[], today, synced_at).await?;
        holdings::replace_all(&mut *conn, account.id, &[], synced_at).await?;
        let mut closed = account.clone();
        closed.currency = ACCOUNT_CURRENCY.to_owned();
        closed.current_balance = Decimal::ZERO;
        closed.cash_balance = None;
        closed.last_synced_at = Some(synced_at);
        let saved = accounts::update(&mut *conn, &closed, synced_at).await?;
        let ctx = SnapshotContext {
            prices: &*state.ledger.prices,
            today,
            now: synced_at,
        };
        valuation::upsert_snapshot(&mut *conn, &ctx, &saved, Decimal::ZERO, today).await?;
    }
    Ok(())
}

async fn upsert_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    data: &PreparedAccount,
    member_id: i64,
    synced_at: DateTime<Utc>,
    today: chrono::NaiveDate,
    fx_usd: Option<Decimal>,
) -> JobResult<()> {
    let existing =
        accounts::find_by_external_id_and_member(&mut *conn, &data.external_id, member_id).await?;
    if existing.is_none()
        && accounts::exists_soft_deleted_by_external_id(&mut *conn, &data.external_id, member_id)
            .await?
    {
        tracing::info!("E*TRADE skipped a soft-deleted account for member {member_id}");
        return Ok(());
    }
    if let Some(account) = &existing
        && accounts::kept_by_hand(account, PROVIDER)
    {
        return Ok(());
    }
    let mut account = match existing {
        Some(mut account) => {
            account.currency = ACCOUNT_CURRENCY.to_owned();
            account.last_synced_at = Some(synced_at);
            account.cash_balance = None;
            accounts::update(&mut *conn, &account, synced_at).await?
        }
        None => {
            members::find_by_id(&mut *conn, member_id)
                .await?
                .ok_or_else(|| AppError::NotFound("Family member not found".to_owned()))?;
            let mut draft = NewAccount::new(member_id, data.name.clone(), AccountType::Brokerage);
            draft.provider = Some(PROVIDER.to_owned());
            draft.currency = ACCOUNT_CURRENCY.to_owned();
            draft.current_balance = Decimal::ZERO;
            draft.cash_balance = None;
            draft.last_synced_at = Some(synced_at);
            draft.external_account_id = Some(data.external_id.clone());
            draft.is_manual = false;
            draft.color = ACCOUNT_COLOR.to_owned();
            accounts::insert(&mut *conn, &draft, synced_at).await?
        }
    };
    let drafts: Vec<HoldingDraft> = data
        .positions
        .iter()
        .map(|p| HoldingDraft {
            ticker: p.ticker.clone(),
            name: Some(p.name.clone()),
            quantity: p.quantity,
            average_buy_in: p
                .average_buy_in_usd
                .zip(fx_usd)
                .map(|(price, rate)| price * rate),
            current_price: None,
            quote_currency: None,
            last_synced_at: Some(synced_at),
            ..HoldingDraft::default()
        })
        .collect();
    holdings::replace_all(&mut *conn, account.id, &drafts, synced_at).await?;
    sync_lot_transactions(&mut *conn, account.id, &data.lots, today, synced_at).await?;
    let prices = &*state.ledger.prices;
    let live_eur = if drafts.is_empty() {
        Decimal::ZERO
    } else {
        valuation::live_balance_eur(&mut *conn, prices, &account, today).await?
    };
    let native_balance = if drafts.is_empty() {
        Decimal::ZERO
    } else if let Some(rate) = fx_usd.filter(|rate| *rate > Decimal::ZERO) {
        divide(live_eur, rate, 8, HALF_UP)
    } else {
        // Never label a EUR valuation as USD: keep the previous native balance without a rate.
        account.current_balance
    };
    account.current_balance = native_balance;
    let mut account = accounts::update(&mut *conn, &account, synced_at).await?;
    account.current_balance = native_balance;
    let ctx = SnapshotContext {
        prices,
        today,
        now: synced_at,
    };
    valuation::upsert_snapshot(&mut *conn, &ctx, &account, live_eur, today).await?;
    Ok(())
}

// ─── Remote login ───────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct PendingWebview {
    member_id: i64,
    deadline: DateTime<Utc>,
    generation: u64,
}

#[derive(Default)]
struct WebviewMaps {
    pending: HashMap<String, PendingWebview>,
    generations: HashMap<i64, u64>,
}

#[derive(Default)]
struct WebviewLogins {
    maps: Mutex<WebviewMaps>,
    write: std::sync::Arc<tokio::sync::Mutex<()>>,
}

impl WebviewLogins {
    fn maps(&self) -> MutexGuard<'_, WebviewMaps> {
        self.maps
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn generation(&self, member_id: i64) -> u64 {
        self.maps()
            .generations
            .get(&member_id)
            .copied()
            .unwrap_or(0)
    }

    fn evict_expired(&self, now: DateTime<Utc>) -> usize {
        let mut maps = self.maps();
        let before = maps.pending.len();
        maps.pending.retain(|_, p| p.deadline > now);
        before - maps.pending.len()
    }

    fn remove(&self, process_id: &str) {
        self.maps().pending.remove(process_id);
    }

    fn owned_attempt(
        &self,
        process_id: &str,
        member_id: i64,
        now: DateTime<Utc>,
    ) -> Result<PendingWebview, SyncError> {
        self.maps()
            .pending
            .get(process_id)
            .filter(|p| p.member_id == member_id && p.deadline > now)
            .cloned()
            .ok_or_else(|| {
                error(
                    SidecarErrorCode::AuthAttemptExpired,
                    "E*TRADE sign-in attempt expired",
                )
            })
    }

    fn require_generation(&self, member_id: i64, generation: u64) -> Result<(), SyncError> {
        if self.generation(member_id) != generation {
            return Err(error(
                SidecarErrorCode::AuthAttemptExpired,
                "The E*TRADE connection was removed during the login",
            ));
        }
        Ok(())
    }

    fn forget_member(&self, member_id: i64) -> Vec<String> {
        let mut maps = self.maps();
        *maps.generations.entry(member_id).or_insert(0) += 1;
        let webviews: Vec<String> = maps
            .pending
            .iter()
            .filter(|(_, p)| p.member_id == member_id)
            .map(|(id, _)| id.clone())
            .collect();
        maps.pending.retain(|_, p| p.member_id != member_id);
        webviews
    }
}

fn webview_logins(state: &AppState) -> std::sync::Arc<WebviewLogins> {
    state
        .connectors
        .jobs
        .local::<WebviewLogins>("etrade-webview")
}

pub fn evict_expired_pending_logins(state: &AppState) -> usize {
    webview_logins(state).evict_expired(state.clock.now())
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebviewStartResponse {
    pub process_id: String,
    pub status: String,
    pub remote_view: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct WebviewStartRequest {
    pub viewport: Option<Viewport>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebviewStatusResponse {
    pub status: String,
    pub error_code: Option<SidecarErrorCode>,
    pub session: Option<SessionStatusResponse>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebviewCancelResponse {
    pub cancelled: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct BridgeWebviewStart {
    process_id: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct BridgeWebviewStatus {
    status: Option<String>,
    session_state: Option<String>,
    error_code: Option<String>,
}

fn require_webview(state: &AppState) -> AppResult<()> {
    if webview_supported(state) {
        Ok(())
    } else {
        Err(AppError::NotFound(
            "E*TRADE interactive login is not available: no sidecar is configured".to_owned(),
        ))
    }
}

pub async fn start_webview(
    state: &AppState,
    member_id: i64,
    viewport: Option<Viewport>,
) -> AppResult<WebviewStartResponse> {
    require_webview(state)?;
    let logins = webview_logins(state);
    // Hold the login write lock across the sidecar start and registration so a concurrent clear
    // or connection removal cannot delete the profile of the login that is starting.
    let _write = logins.write.lock().await;
    let generation = logins.generation(member_id);
    let mut body = json!({ "profileKey": profile_key(member_id) });
    if let Some(viewport) = viewport {
        body["viewport"] = json!(viewport);
    }
    let started: BridgeWebviewStart = client(state)
        .post(
            "/remote/start",
            &body,
            WEBVIEW_TIMEOUT,
            "Could not start the E*TRADE stock-plan login",
            None,
        )
        .await?;
    let Some(process_id) = started.process_id.filter(|s| clean(Some(s)).is_some()) else {
        return Err(error(
            SidecarErrorCode::UpstreamFormatChanged,
            "The E*TRADE sidecar did not return a process identifier",
        )
        .into());
    };
    let status = started.status.unwrap_or_else(|| "WAITING_LOGIN".to_owned());
    let now = state.clock.now();
    if let Err(err) = logins.require_generation(member_id, generation) {
        drop(_write);
        cancel_sidecar_attempt(state, &process_id).await;
        return Err(err.into());
    }
    logins.evict_expired(now);
    logins.maps().pending.insert(
        process_id.clone(),
        PendingWebview {
            member_id,
            deadline: now + chrono::Duration::seconds(REMOTE_ATTEMPT_SECONDS),
            generation,
        },
    );
    Ok(WebviewStartResponse {
        process_id,
        status,
        remote_view: Some(true),
    })
}

pub async fn poll_webview_status(
    state: &AppState,
    process_id: &str,
    member_id: i64,
) -> AppResult<WebviewStatusResponse> {
    require_webview(state)?;
    let logins = webview_logins(state);
    let current = logins.owned_attempt(process_id, member_id, state.clock.now())?;
    let c = client(state);
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let path = format!("/remote/status/{process_id}");
    let raw = http
        .send::<()>(http::Method::GET, &path, None, WEBVIEW_TIMEOUT)
        .await
        .map_err(|e| c.map_call_error("Could not read E*TRADE login status", e))?;
    if !raw.is_success() {
        let mapped = c.map_status("Could not read E*TRADE login status", &raw, None);
        if raw.status == http::StatusCode::GONE || raw.status == http::StatusCode::NOT_FOUND {
            logins.remove(process_id);
        }
        return Err(mapped.into());
    }
    let bridge: BridgeWebviewStatus = c
        .decode("Could not decode E*TRADE login status", &raw)?
        .ok_or_else(|| {
            c.coded(
                SidecarErrorCode::UpstreamUnavailable,
                "Could not decode E*TRADE login status",
            )
        })?;
    let status = bridge.status.unwrap_or_else(|| "FAILED".to_owned());
    match status.as_str() {
        "WAITING_LOGIN" | "FETCHING" => Ok(WebviewStatusResponse {
            status,
            error_code: None,
            session: None,
        }),
        "CANCELLED" => {
            logins.remove(process_id);
            Ok(WebviewStatusResponse {
                status,
                error_code: None,
                session: None,
            })
        }
        "FAILED" => {
            logins.remove(process_id);
            let error_code = Some(
                BANK.parse(bridge.error_code.as_deref())
                    .unwrap_or(SidecarErrorCode::UpstreamUnavailable),
            );
            Ok(WebviewStatusResponse {
                status,
                error_code,
                session: None,
            })
        }
        "DONE" => {
            let Some(plain_state) = bridge.session_state.filter(|s| clean(Some(s)).is_some())
            else {
                logins.remove(process_id);
                return Err(error(
                    SidecarErrorCode::InvalidData,
                    "The E*TRADE login did not return a session",
                )
                .into());
            };
            let tpl = template();
            let job = {
                let _write = logins.write.lock().await;
                logins.require_generation(member_id, current.generation)?;
                let still_pending = logins.maps().pending.remove(process_id);
                if still_pending.is_none() {
                    return Ok(WebviewStatusResponse {
                        status: "SYNCING".to_owned(),
                        error_code: None,
                        session: Some(get_status(state, member_id).await?),
                    });
                }
                let mut tx = state.db.begin().await?;
                let job = tpl
                    .insert_queued(
                        state,
                        &mut tx.as_handle(),
                        member_id,
                        plain_state,
                        false,
                        |_| Ok(()),
                    )
                    .await?;
                tx.commit().await?;
                job
            };
            let session = get_status(state, member_id).await?;
            tpl.submit(state, job)?;
            Ok(WebviewStatusResponse {
                status: "SYNCING".to_owned(),
                error_code: None,
                session: Some(session),
            })
        }
        _ => {
            logins.remove(process_id);
            Err(error(
                SidecarErrorCode::UpstreamFormatChanged,
                "The E*TRADE sidecar returned an unexpected login status",
            )
            .into())
        }
    }
}

pub async fn cancel_webview(
    state: &AppState,
    process_id: &str,
    member_id: i64,
) -> AppResult<WebviewCancelResponse> {
    require_webview(state)?;
    let logins = webview_logins(state);
    let removed = {
        let mut maps = logins.maps();
        if maps
            .pending
            .get(process_id)
            .is_some_and(|p| p.member_id == member_id)
        {
            maps.pending.remove(process_id);
            true
        } else {
            false
        }
    };
    if !removed {
        return Ok(WebviewCancelResponse { cancelled: false });
    }
    cancel_sidecar_attempt(state, process_id).await;
    Ok(WebviewCancelResponse { cancelled: true })
}

async fn cancel_sidecar_attempt(state: &AppState, process_id: &str) {
    if !webview_supported(state) {
        return;
    }
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let path = format!("/remote/cancel/{process_id}");
    let _ = http
        .send::<Value>(http::Method::POST, &path, Some(&json!({})), WEBVIEW_TIMEOUT)
        .await;
}

/// Best effort: asks the sidecar to remove the member's Firefox profile. The sidecar itself
/// deletes the profile as soon as the login is read; this covers a cancelled or failed sidecar.
pub async fn forget_remote_profile(state: &AppState, member_id: i64) {
    if !webview_supported(state) {
        return;
    }
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let body = json!({ "profileKey": profile_key(member_id) });
    match http
        .send(
            http::Method::POST,
            "/remote/forget",
            Some(&body),
            WEBVIEW_TIMEOUT,
        )
        .await
    {
        Ok(response) if response.is_success() => {}
        Ok(response) => tracing::warn!(
            "E*TRADE remote profile was not deleted (member={member_id}; status={})",
            response.status.as_u16()
        ),
        Err(error) => tracing::warn!(
            "E*TRADE remote profile was not deleted (member={member_id}; {})",
            call_error_kind(&error)
        ),
    }
}

fn call_error_kind(error: &CallError) -> &'static str {
    match error {
        CallError::Unauthorized(_) => "key refused",
        CallError::Timeout => "timeout",
        CallError::Unreachable => "unreachable",
        CallError::Transport(_) => "transport",
    }
}

/// Idempotent cleanup of any E*TRADE Firefox profile the sidecar still holds. Unlike AMEX,
/// E*TRADE keeps no profile between logins, so the keep list is always empty.
pub async fn reconcile_remote_profiles(state: &AppState) -> Option<u64> {
    if !webview_supported(state) {
        return None;
    }
    let http = SidecarHttp::new(state, BANK.service_name(), BANK.label());
    let body = json!({ "keep": Vec::<String>::new() });
    match http
        .send(
            http::Method::POST,
            "/remote/reconcile",
            Some(&body),
            WEBVIEW_TIMEOUT,
        )
        .await
    {
        Ok(response) if response.is_success() => {
            let deleted = response
                .json::<Value>()
                .ok()
                .and_then(|body| body.get("deleted").and_then(Value::as_u64))
                .unwrap_or(0);
            if deleted > 0 {
                tracing::info!("E*TRADE remote profile reconcile deleted {deleted}");
            }
            Some(deleted)
        }
        Ok(response) => {
            tracing::warn!(
                "E*TRADE remote profile reconcile failed (status={})",
                response.status.as_u16()
            );
            None
        }
        Err(error) => {
            tracing::warn!(
                "E*TRADE remote profile reconcile failed (sidecar unreachable: {})",
                call_error_kind(&error)
            );
            None
        }
    }
}

pub fn authorize_remote_view(state: &AppState, process_id: &str, member_id: i64) -> AppResult<()> {
    if !webview_supported(state) {
        return Err(AppError::NotFound(
            "E*TRADE remote browser is not available".to_owned(),
        ));
    }
    webview_logins(state)
        .owned_attempt(process_id, member_id, state.clock.now())
        .map(|_| ())
        .map_err(|_| AppError::NotFound("E*TRADE sign-in attempt not found".to_owned()))
}

pub fn remote_view_target(state: &AppState, process_id: &str) -> (String, Option<String>) {
    let base = state.connectors.base_url(BANK.service_name());
    let url = format!(
        "{}/remote/view/{process_id}",
        remote_view::websocket_url(base)
    );
    (url, state.connectors.api_key().map(str::to_owned))
}

pub async fn queue_sync(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(status_of(
        state,
        &template().queue(state, member_id, false).await?,
    ))
}

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(match template().find(state, member_id).await? {
        Some(found) => status_of(state, &found),
        None => SessionStatusResponse::inactive().with_webview_supported(webview_supported(state)),
    })
}

pub async fn clear_session(state: &AppState, member_id: i64) -> AppResult<bool> {
    let logins = webview_logins(state);
    let _write = logins.write.lock().await;
    let cancelled = logins.forget_member(member_id);
    let removed = template().clear(state, member_id).await?;
    for process_id in cancelled {
        cancel_sidecar_attempt(state, &process_id).await;
    }
    forget_remote_profile(state, member_id).await;
    Ok(removed)
}

pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    template().recover_interrupted(state).await
}

pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template().resync_reporting(state, member_id).await
}

pub fn forget_member(state: &AppState, member_id: i64) -> Vec<String> {
    webview_logins(state).forget_member(member_id)
}

/// Held while a removal or clear runs, so no login can store a session or use the profile
/// between the check and the cleanup.
pub async fn write_lock_owned(state: &AppState) -> tokio::sync::OwnedMutexGuard<()> {
    std::sync::Arc::clone(&webview_logins(state).write)
        .lock_owned()
        .await
}

pub async fn cleanup_member_removed(state: &AppState, member_id: i64, process_ids: Vec<String>) {
    let logins = webview_logins(state);
    let _write = logins.write.lock().await;
    for process_id in process_ids {
        cancel_sidecar_attempt(state, &process_id).await;
    }
    // A newer login may already own the member's profile; only remove it when none is pending.
    let newer_login = logins
        .maps()
        .pending
        .values()
        .any(|pending| pending.member_id == member_id);
    if !newer_login {
        forget_remote_profile(state, member_id).await;
    }
}
