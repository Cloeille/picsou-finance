//! CryptoExchangeSyncService and CryptoExchangeStatusWriter.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use http::StatusCode;
use rust_decimal::Decimal;
use serde_json::Value;

use super::model::{
    ExchangeCredentials, ExchangePosition, ExchangePositionResponse, ExchangeStatusResponse,
    ExchangeType, Product, SessionRow,
};
use super::port::{self, ExchangePort, FetchError};
use super::store::{self, SessionDraft};
use crate::AppState;
use crate::connectors::sidecar::removals::SignIn;
use crate::db::{AsDbHandle, DbExec};
use crate::error::{AppError, AppResult};
use crate::ledger::accounts::{self, NewAccount};
use crate::ledger::decimal::{HALF_UP, set_scale};
use crate::ledger::model::{Account, AccountType, HoldingDraft};
use crate::ledger::sidecar::{SourceSyncResult, SyncStatus};
use crate::ledger::sync_values::{java_is_blank, java_strip, java_trim};
use crate::ledger::valuation::{self, SnapshotContext};
use crate::ledger::{holdings, members};

/// 500 plaintext bytes of varchar hold 347 bytes once AES-GCM encrypted and Base64 encoded.
const API_PASSPHRASE_MAX_BYTES: usize = 347;
const SOURCE: &str = "crypto-exchanges";

/// The credentials as the request carried them, before normalization.
#[derive(Debug, Default)]
pub struct SuppliedCredentials {
    pub api_key: Option<String>,
    pub api_secret: Option<String>,
    pub api_passphrase: Option<String>,
    pub region: Option<String>,
}

fn session_not_found() -> AppError {
    AppError::NotFound("Exchange session not found".to_owned())
}

fn sync_error(detail: impl Into<String>) -> AppError {
    AppError::status(StatusCode::UNPROCESSABLE_ENTITY, detail)
}

fn unsupported() -> AppError {
    sync_error("This exchange isn't supported yet.")
}

fn adapter_of(state: &AppState, exchange: ExchangeType) -> AppResult<Box<dyn ExchangePort + '_>> {
    port::adapter(state, exchange).ok_or_else(unsupported)
}

fn trim_to_null(value: Option<&str>) -> Option<String> {
    value
        .map(java_trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

fn validate_region(
    exchange: ExchangeType,
    supplied: Option<&str>,
    regions: &[&str],
) -> AppResult<Option<String>> {
    let region = java_strip(supplied.unwrap_or_default()).to_uppercase();
    if regions.is_empty() {
        if !region.is_empty() {
            return Err(AppError::BadRequest(format!(
                "{exchange} does not use a region."
            )));
        }
        return Ok(None);
    }
    if !regions.contains(&region.as_str()) {
        let requirement = if region.is_empty() {
            " requires a region."
        } else {
            " does not support the selected region."
        };
        return Err(AppError::BadRequest(format!(
            "{exchange}{requirement} Allowed regions: {}",
            regions.join(", ")
        )));
    }
    Ok(Some(region))
}

fn encrypt(state: &AppState, value: Option<&str>) -> AppResult<Option<String>> {
    Ok(value.map(|v| state.crypto.encrypt(v)).transpose()?)
}

fn decrypt(state: &AppState, value: Option<&str>) -> AppResult<Option<String>> {
    Ok(value.map(|v| state.crypto.decrypt(v)).transpose()?)
}

/// Validates the adapter's credential rules before any network call, tests the connection,
/// saves the encrypted session and runs its first sync, all or nothing.
pub async fn add_exchange(
    state: &AppState,
    exchange: ExchangeType,
    supplied: SuppliedCredentials,
    member_id: i64,
) -> AppResult<Value> {
    let adapter = adapter_of(state, exchange)?;
    let key = trim_to_null(supplied.api_key.as_deref());
    let secret = trim_to_null(supplied.api_secret.as_deref());
    let passphrase = supplied.api_passphrase.filter(|p| !java_is_blank(p));
    let Some(key) = key else {
        return Err(AppError::BadRequest("An API key is required.".into()));
    };
    if adapter.requires_api_secret() && secret.is_none() {
        return Err(AppError::BadRequest(format!(
            "{exchange} requires an API secret as well as an API key."
        )));
    }
    if !adapter.requires_api_secret() && secret.is_some() {
        return Err(AppError::BadRequest(format!(
            "{exchange} connects with a single read-only API key and takes no API secret."
        )));
    }
    if adapter.requires_api_passphrase() && passphrase.is_none() {
        return Err(AppError::BadRequest(format!(
            "{exchange} requires an API passphrase."
        )));
    }
    if !adapter.requires_api_passphrase() && passphrase.is_some() {
        return Err(AppError::BadRequest(format!(
            "{exchange} does not use an API passphrase."
        )));
    }
    if passphrase
        .as_ref()
        .is_some_and(|p| p.len() > API_PASSPHRASE_MAX_BYTES)
    {
        return Err(AppError::BadRequest(format!(
            "The API passphrase exceeds {API_PASSPHRASE_MAX_BYTES} UTF-8 bytes."
        )));
    }
    let region = validate_region(exchange, supplied.region.as_deref(), adapter.regions())?;
    let credentials = ExchangeCredentials {
        api_key: key,
        api_secret: secret,
        api_passphrase: passphrase,
        region,
    };
    let removals = &state.connectors.removals;
    let sign_in = removals.sign_in(exchange.as_str(), member_id);
    // Capture the session before the first network call, including the credential probe.
    let existing = store::session_by_type(&state.db, exchange.as_str(), member_id).await?;
    match adapter.test_connection(&credentials).await {
        Ok(true) => {}
        Ok(false) => return Err(connection_error(exchange)),
        Err(FetchError::Sync(detail)) => {
            tracing::warn!("Crypto exchange connection test failed for {exchange}: {detail}");
            return Err(sync_error(detail));
        }
        Err(FetchError::Coded { code, detail }) => {
            tracing::warn!("Crypto exchange connection test failed for {exchange}: {detail}");
            return Err(coded_sync_error(code, detail));
        }
        Err(FetchError::Unexpected(cause)) => {
            tracing::error!("Crypto exchange connection test failed for {exchange}: {cause}");
            return Err(connection_error(exchange));
        }
    }
    members::find_by_id(&state.db, member_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Family member not found".into()))?;
    let api_key = state.crypto.encrypt(&credentials.api_key)?;
    let api_secret = encrypt(state, credentials.api_secret.as_deref())?;
    let api_passphrase = encrypt(state, credentials.api_passphrase.as_deref())?;
    let draft = SessionDraft {
        member_id,
        exchange_type: exchange.as_str(),
        api_key: &api_key,
        api_secret: api_secret.as_deref(),
        api_passphrase: api_passphrase.as_deref(),
        region: credentials.region.as_deref(),
    };
    let account = run_sync(
        state,
        adapter.as_ref(),
        exchange,
        member_id,
        &credentials,
        Target::Save {
            existing: existing.as_ref(),
            draft,
            sign_in,
        },
    )
    .await?;
    respond(state, &account).await
}

fn connection_error(exchange: ExchangeType) -> AppError {
    sync_error(format!(
        "Could not connect to {exchange}. Please check your API keys."
    ))
}

fn coded_sync_error(code: &'static str, detail: String) -> AppError {
    AppError::coded(StatusCode::UNPROCESSABLE_ENTITY, code, detail)
}

/// Syncs one of the member's sessions.
pub async fn sync(state: &AppState, session_id: i64, member_id: i64) -> AppResult<Value> {
    let session = store::session_of_member(&state.db, session_id, member_id)
        .await?
        .ok_or_else(session_not_found)?;
    let exchange = ExchangeType::parse(&session.exchange_type).ok_or_else(unsupported)?;
    let adapter = adapter_of(state, exchange)?;
    let credentials = credentials_of(state, &session)?;
    let account = run_sync(
        state,
        adapter.as_ref(),
        exchange,
        member_id,
        &credentials,
        Target::Existing(&session),
    )
    .await?;
    respond(state, &account).await
}

fn credentials_of(state: &AppState, session: &SessionRow) -> AppResult<ExchangeCredentials> {
    Ok(ExchangeCredentials {
        api_key: state.crypto.decrypt(&session.api_key)?,
        api_secret: decrypt(state, session.api_secret.as_deref())?,
        api_passphrase: decrypt(state, session.api_passphrase.as_deref())?,
        region: session.region.clone(),
    })
}

async fn respond(state: &AppState, account: &Account) -> AppResult<Value> {
    state
        .sync
        .exchanges
        .accounts
        .account_response(state, account)
        .await
}

/// Which session a sync writes: one already saved, or credentials to save in the same
/// transaction (addExchange), unless the connection was removed since `sign_in`.
enum Target<'a> {
    Existing(&'a SessionRow),
    Save {
        existing: Option<&'a SessionRow>,
        draft: SessionDraft<'a>,
        sign_in: SignIn,
    },
}

/// What failed inside a sync. Specific messages name what to do and reach the user as-is;
/// anything else is logged and replaced by the generic "try again later".
enum Failure {
    Specific(String),
    Coded {
        code: &'static str,
        detail: String,
    },
    /// The member deleted the exchange's account, which no sync brings back.
    AccountDeleted,
    Generic(String),
}

impl From<FetchError> for Failure {
    fn from(error: FetchError) -> Self {
        match error {
            FetchError::Sync(message) => Self::Specific(message),
            FetchError::Coded { code, detail } => Self::Coded { code, detail },
            FetchError::Unexpected(message) => Self::Generic(message),
        }
    }
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        Self::Generic(format!("database: {error}"))
    }
}

impl From<AppError> for Failure {
    fn from(error: AppError) -> Self {
        Self::Generic(error.to_string())
    }
}

fn removed(exchange: ExchangeType, during: &str) -> Failure {
    Failure::Specific(format!(
        "The {exchange} connection was removed during the {during}."
    ))
}

/// The failure of a proposed replacement does not invalidate the saved credentials.
async fn fail(
    state: &AppState,
    exchange: ExchangeType,
    session: Option<&SessionRow>,
    failure: Failure,
) -> AppError {
    if let Some(session) = session
        && let Err(e) = store::mark_error(&state.db, session, state.clock.now()).await
    {
        tracing::error!(
            "Could not mark exchange session {} as ERROR: {e}",
            session.id
        );
    }
    match failure {
        Failure::Specific(message) => {
            tracing::warn!("Crypto exchange sync failed for {exchange}: {message}");
            sync_error(message)
        }
        Failure::Coded { code, detail } => {
            tracing::warn!("Crypto exchange sync failed for {exchange}: {detail}");
            coded_sync_error(code, detail)
        }
        Failure::AccountDeleted => {
            let mut message = format!(
                "Your {exchange} account was deleted. Restore it in Settings, Workspace & System, \
                 Deleted accounts, then try again."
            );
            // Removing an exchange deletes its account too: connecting it again has no session yet.
            if session.is_some() {
                message += &format!(" To stop syncing it, remove the {exchange} connection.");
            }
            sync_error(message)
        }
        Failure::Generic(cause) => {
            tracing::error!("Crypto exchange sync failed for {exchange}: {cause}");
            sync_error(format!(
                "Could not sync your {exchange} account. Please try again later."
            ))
        }
    }
}

async fn run_sync(
    state: &AppState,
    adapter: &dyn ExchangePort,
    exchange: ExchangeType,
    member_id: i64,
    credentials: &ExchangeCredentials,
    target: Target<'_>,
) -> AppResult<Account> {
    let used_session = match &target {
        Target::Existing(session) => Some(*session),
        Target::Save { .. } => None,
    };
    let positions = match adapter.fetch_positions(credentials).await {
        Ok(positions) => positions,
        Err(e) => return Err(fail(state, exchange, used_session, e.into()).await),
    };
    let now = state.clock.now();
    let today = state.clock.today();
    // Priced before the transaction opens: the snapshot it writes then finds the same quotes in
    // memory, and no provider is awaited while the writer is held.
    let renamed = adapter.renamed_tickers();
    let valued = match value(state, exchange, &positions, renamed, today).await {
        Ok(valued) => valued,
        Err(e) => return Err(fail(state, exchange, used_session, e.into()).await),
    };
    // The account is valued as stored too, with a ticker or a currency the member may have set.
    let stored = valuation::needs_of_external(
        &mut state.db.pool_handle(),
        member_id,
        &exchange.external_id(),
    )
    .await;
    match stored {
        Ok(needs) => state.ledger.prices.prefetch(&needs, today).await,
        Err(e) => return Err(fail(state, exchange, used_session, e.into()).await),
    }
    let mut tx = match state.db.begin().await {
        Ok(tx) => tx,
        Err(e) => return Err(fail(state, exchange, used_session, e.into()).await),
    };
    // The session first, then its account: the order a removal takes them in.
    let outcome = async {
        let (expected, operation) = match &target {
            Target::Existing(session) => (Some(*session), "sync"),
            Target::Save { existing, .. } => (*existing, "sign-in"),
        };
        let current = if let Some(session) = expected {
            store::lock_current(&mut tx, session).await?
        } else {
            // No session row yet. Serialize competing first logins on the member.
            members::lock_or_throw(&mut tx, member_id).await?;
            store::session_by_type(&mut tx, exchange.as_str(), member_id)
                .await?
                .is_none()
        };
        if !current {
            return Err(Failure::Specific(format!(
                "The {exchange} connection changed or was removed during the {operation}."
            )));
        }
        let session_id = match &target {
            Target::Existing(session) => session.id,
            Target::Save {
                existing, draft, ..
            } => store::save_session(&mut tx, existing.map(|s| s.id), draft, now).await?,
        };
        let account = apply(
            &mut tx.as_handle(),
            state,
            exchange,
            member_id,
            valued,
            now,
            today,
        )
        .await?;
        store::mark_connected(&mut tx, session_id, now).await?;
        Ok::<_, Failure>(account)
    }
    .await;
    let removals = &state.connectors.removals;
    let bank = exchange.as_str();
    let failure = match outcome {
        Ok(account) => {
            let committed = match &target {
                Target::Existing(_) => tx.commit().await.map(|()| true),
                Target::Save { sign_in, .. } => {
                    removals
                        .commit_unless_removed(tx, *sign_in, bank, member_id)
                        .await
                }
            };
            match committed {
                Ok(true) => return Ok(account),
                Ok(false) => removed(exchange, "sign-in"),
                Err(e) => e.into(),
            }
        }
        Err(failure) => {
            if let Err(e) = tx.rollback().await {
                tracing::warn!("Rollback of the {exchange} sync failed: {e}");
            }
            // The removal deleted the account too, and that is what stopped the import.
            match &target {
                Target::Save { sign_in, .. }
                    if removals.removed_since(*sign_in, bank, member_id) =>
                {
                    removed(exchange, "sign-in")
                }
                _ => failure,
            }
        }
    };
    Err(fail(state, exchange, used_session, failure).await)
}

/// The positions, their sum per asset, the EUR price of each asset that has one, and the tickers
/// the adapter reported under another name before (old, new).
struct Valued<'a> {
    positions: &'a [ExchangePosition],
    renamed: &'static [(&'static str, &'static str)],
    quantities: BTreeMap<String, Decimal>,
    prices: HashMap<String, AssetQuote>,
    total: Decimal,
}

struct AssetQuote {
    unit: Decimal,
    // Only the exchange's own quote is stored on the holding. Keep its original date.
    provider: Option<(Decimal, NaiveDate)>,
}

fn valuation_out_of_range(exchange: ExchangeType) -> FetchError {
    port::invalid_response(
        exchange,
        "The EUR valuation is outside the supported range.",
    )
}

fn add_line(
    total: &mut Decimal,
    exchange: ExchangeType,
    quantity: Decimal,
    unit: Decimal,
    provider_date: Option<NaiveDate>,
) -> Result<AssetQuote, FetchError> {
    let overflow = || valuation_out_of_range(exchange);
    let line = quantity.checked_mul(unit).ok_or_else(overflow)?;
    if provider_date.is_some() && !port::fits_numeric_20_8(line) {
        return Err(overflow());
    }
    *total = total
        .checked_add(set_scale(line, 2, HALF_UP))
        .ok_or_else(overflow)?;
    Ok(AssetQuote {
        unit,
        provider: provider_date.map(|date| (set_scale(line, 8, HALF_UP), date)),
    })
}

async fn value<'a>(
    state: &AppState,
    exchange: ExchangeType,
    positions: &'a [ExchangePosition],
    renamed: &'static [(&'static str, &'static str)],
    today: NaiveDate,
) -> Result<Valued<'a>, FetchError> {
    let quantities = port::quantities_in_range(exchange, positions)?;
    // Crypto-only: an unmapped coin must never be valued as the equity under the same symbol.
    let tickers: BTreeSet<String> = quantities.keys().cloned().collect();
    let quotes = state.ledger.prices.quotes(&tickers, true, today).await;
    // Keep Bitvavo quotes on this account. A stock can use the very same ticker.
    let markets = if exchange == ExchangeType::Bitvavo
        && tickers.iter().any(|ticker| !quotes.contains_key(ticker))
    {
        super::bitvavo::euro_prices(state).await.unwrap_or_default()
    } else {
        HashMap::new()
    };
    let mut prices = HashMap::new();
    let mut total = Decimal::ZERO;
    for (ticker, quantity) in &quantities {
        let (price, date) = if let Some(quote) = quotes.get(ticker) {
            (quote.price, None)
        } else if let Some(price) = markets.get(ticker) {
            (*price, Some(today))
        } else {
            continue;
        };
        let quote = add_line(&mut total, exchange, *quantity, price, date)?;
        prices.insert(ticker.clone(), quote);
    }
    if !port::fits_numeric_20_8(total) {
        return Err(valuation_out_of_range(exchange));
    }
    Ok(Valued {
        positions,
        renamed,
        quantities,
        prices,
        total,
    })
}

/// The session is locked. Only this account's previous quotes can fill gaps. A missing
/// market on a coin we still own must not turn a partial price outage into a loss.
async fn fill_bitvavo_gaps(
    conn: &mut DbHandle<'_>,
    account: &Account,
    valued: &mut Valued<'_>,
    today: NaiveDate,
) -> Result<(), Failure> {
    if valued.prices.len() == valued.quantities.len() {
        return Ok(());
    }
    for holding in holdings::find_by_account(&mut *conn, account.id).await? {
        let Some(&quantity) = valued.quantities.get(&holding.ticker) else {
            continue; // Sold or withdrawn.
        };
        if holding.current_price.is_none() || valued.prices.contains_key(&holding.ticker) {
            continue;
        }
        let Some(quote) = valuation::recent_exchange_quote(account, &holding, today) else {
            return Err(Failure::Specific(
                "A Bitvavo asset has no recent EUR price. The previous balance was kept. Try again later.".into(),
            ));
        };
        let line = add_line(
            &mut valued.total,
            ExchangeType::Bitvavo,
            quantity,
            quote.price,
            Some(quote.as_of),
        )?;
        valued.prices.insert(holding.ticker, line);
    }
    if !port::fits_numeric_20_8(valued.total) {
        return Err(valuation_out_of_range(ExchangeType::Bitvavo).into());
    }
    Ok(())
}

/// Writes the account, its holdings (summed per asset), the per-product breakdown and today's
/// snapshot.
async fn apply(
    conn: &mut DbHandle<'_>,
    state: &AppState,
    exchange: ExchangeType,
    member_id: i64,
    mut valued: Valued<'_>,
    now: DateTime<Utc>,
    today: NaiveDate,
) -> Result<Account, Failure> {
    let external_id = exchange.external_id();

    let existing =
        accounts::find_by_external_id_and_member(&mut *conn, &external_id, member_id).await?;
    if let Some(account) = &existing
        && accounts::kept_by_hand(account, exchange.as_str())
    {
        return Ok(account.clone());
    }
    if exchange == ExchangeType::Bitvavo
        && let Some(account) = &existing
    {
        fill_bitvavo_gaps(conn, account, &mut valued, today).await?;
    }
    let Valued {
        positions,
        renamed,
        quantities,
        prices,
        total,
    } = &valued;
    let total = *total;
    let nothing_priced = !quantities.is_empty() && prices.is_empty();
    if prices.len() < quantities.len() {
        tracing::warn!("No EUR price for an exchange holding -- skipping in total");
    }
    // Nothing valued: refuse when there is a balance to overwrite (a zero snapshot is never
    // revisited); on the first sync create the account unvalued and write no snapshot.
    if nothing_priced && existing.is_some() {
        return Err(Failure::Specific(format!(
            "No EUR price available for any asset held on this exchange -- refusing to record a zero \
             balance for {exchange}"
        )));
    }
    if nothing_priced {
        tracing::warn!(
            "No EUR price for any asset on the first {exchange} sync -- creating the account unvalued, \
             and recording no snapshot for today"
        );
    }

    let mut account = match existing {
        Some(mut account) => {
            account.current_balance = total;
            account.last_synced_at = Some(now);
            accounts::update(&mut *conn, &account, now).await?
        }
        None => {
            if accounts::exists_soft_deleted_by_external_id(&mut *conn, &external_id, member_id)
                .await?
            {
                tracing::info!(
                    "Crypto exchange: account externalId={external_id} was soft-deleted, skipping sync"
                );
                return Err(Failure::AccountDeleted);
            }
            members::find_by_id(&mut *conn, member_id)
                .await?
                .ok_or_else(|| Failure::Generic("Family member not found".into()))?;
            let mut draft =
                NewAccount::new(member_id, format!("{exchange} Crypto"), AccountType::Crypto);
            draft.provider = Some(exchange.as_str().to_owned());
            draft.current_balance = total;
            draft.last_synced_at = Some(now);
            draft.external_account_id = Some(external_id);
            draft.is_manual = false;
            draft.color = "#f59e0b".to_owned();
            accounts::insert(&mut *conn, &draft, now).await?
        }
    };
    // The response reports the balance as computed, not at the column's scale.
    account.current_balance = total;

    // A coin the adapter now reports under a new ticker keeps its holding, and the cost basis
    // the member may have set, instead of being pruned and created again at today's price.
    for &(old, new) in *renamed {
        if !quantities.contains_key(new) || quantities.contains_key(old) {
            continue;
        }
        let Some(held) = holdings::find_by_account_and_ticker(&mut *conn, account.id, old).await?
        else {
            continue;
        };
        if holdings::find_by_account_and_ticker(&mut *conn, account.id, new)
            .await?
            .is_none()
        {
            let mut draft = HoldingDraft::from(&held);
            draft.ticker = new.to_owned();
            if draft.name.as_deref() == Some(old) {
                draft.name = Some(new.to_owned());
            }
            holdings::update(&mut *conn, held.id, &draft, now).await?;
        }
    }

    for (ticker, quantity) in quantities {
        let quote = prices.get(ticker);
        let price = quote.map(|q| q.unit);
        if price.is_some() || exchange == ExchangeType::Bitvavo {
            let holding = holdings::upsert_holding(
                &mut *conn,
                account.id,
                member_id,
                ticker,
                Some(ticker),
                *quantity,
                price,
                now,
            )
            .await?;
            let value = quote.and_then(|q| q.provider);
            if exchange == ExchangeType::Bitvavo
                && (value.is_some()
                    || holding.provider_price_date.is_some()
                    || (holding.average_buy_in.is_none() && price.is_some()))
            {
                let mut draft = HoldingDraft::from(&holding);
                // The first import may have had a quantity but no price to seed the cost.
                draft.average_buy_in = draft.average_buy_in.or(price);
                draft.provider_value_eur = value.map(|(amount, _)| amount);
                draft.provider_price_date = value.map(|(_, date)| date);
                holdings::update(&mut *conn, holding.id, &draft, now).await?;
            }
        }
    }
    // A coin sold or withdrawn is absent from the answer, and upsert never removes anything.
    let keep: Vec<String> = quantities.keys().cloned().collect();
    holdings::prune_holdings(&mut *conn, account.id, &keep).await?;
    store::replace_positions(&mut conn.as_handle(), account.id, positions, now).await?;
    if !nothing_priced {
        let ctx = SnapshotContext {
            prices: &*state.ledger.prices,
            today,
            now,
        };
        valuation::upsert_snapshot(&mut *conn, &ctx, &account, total, today).await?;
    }
    Ok(account)
}

/// Removes the session and soft-deletes its account: balance_snapshot cascades on account, so
/// a row delete would erase the exchange's whole net-worth history.
pub async fn remove_exchange(state: &AppState, session_id: i64, member_id: i64) -> AppResult<()> {
    let now = state.clock.now();
    let mut tx = state.db.begin().await?;
    let session = store::lock_session(&mut tx, session_id, member_id)
        .await?
        .ok_or_else(session_not_found)?;
    let exchange = ExchangeType::parse(&session.exchange_type);
    if let Some(exchange) = exchange {
        let removals = &state.connectors.removals;
        removals.record(exchange.as_str(), member_id).await;
    }
    let external_id = exchange.map_or_else(
        || {
            format!(
                "crypto_exchange_{}",
                session.exchange_type.to_ascii_lowercase()
            )
        },
        ExchangeType::external_id,
    );
    if let Some(account) =
        accounts::find_by_external_id_and_member(&mut tx, &external_id, member_id).await?
    {
        store::soft_delete_account(&mut tx, account.id, now).await?;
    }
    store::delete_session(&mut tx, session.id).await?;
    tx.commit().await?;
    tracing::info!("Removed exchange session {session_id} and soft-deleted its account");
    Ok(())
}

/// For the deletion of the exchange's last account: whether a session was removed.
pub async fn delete_connection<'e>(
    state: &AppState,
    db: impl DbExec<'e>,
    exchange_type: &str,
    member_id: i64,
) -> sqlx::Result<bool> {
    if let Some(exchange) = ExchangeType::parse(exchange_type) {
        let removals = &state.connectors.removals;
        removals.record(exchange.as_str(), member_id).await;
    }
    store::delete_by_type(db, exchange_type, member_id).await
}

/// Every session of the member, each in its own transaction; the failed exchanges are named,
/// never their error text, which may carry request details.
pub async fn resync_all_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    let result = |status, message: &str| SourceSyncResult {
        source: SOURCE.to_owned(),
        status,
        message: message.to_owned(),
    };
    let sessions = match store::sessions_of_member(&state.db, member_id).await {
        Ok(sessions) => sessions,
        Err(e) => {
            tracing::error!("Crypto exchange session lookup failed for member {member_id}: {e}");
            return result(SyncStatus::Failed, "Unexpected sync error");
        }
    };
    if sessions.is_empty() {
        return result(SyncStatus::SkippedNotConnected, "No connected exchange");
    }
    let mut failed = Vec::new();
    for session in sessions {
        if sync(state, session.id, member_id).await.is_err() {
            tracing::warn!(
                "Crypto exchange resync failed for {}",
                session.exchange_type
            );
            failed.push(session.exchange_type);
        }
    }
    if failed.is_empty() {
        result(SyncStatus::Synced, "")
    } else {
        result(SyncStatus::Failed, &failed.join(", "))
    }
}

/// The member's exchange connections.
pub async fn get_status(
    state: &AppState,
    member_id: i64,
) -> AppResult<Vec<ExchangeStatusResponse>> {
    Ok(store::sessions_of_member(&state.db, member_id)
        .await?
        .into_iter()
        .map(|s| ExchangeStatusResponse {
            id: s.id,
            exchange_type: s.exchange_type,
            status: s.status,
            last_synced_at: s.last_synced_at,
            region: s.region,
        })
        .collect())
}

/// The account's per-product breakdown at crypto prices (AccountController's
/// GET /api/accounts/{id}/positions). Empty for a spot-only exchange, which keeps the flat
/// holdings table, and for any other account.
pub async fn get_positions(
    state: &AppState,
    account_id: i64,
    member_id: i64,
) -> AppResult<Vec<ExchangePositionResponse>> {
    let account = accounts::get_or_throw(&state.db, account_id, member_id).await?;
    // Cost is tracked per asset: each line reuses the asset's unit cost on its own quantity.
    let by_ticker: HashMap<_, _> = holdings::find_by_account(&state.db, account_id)
        .await?
        .into_iter()
        .map(|h| (h.ticker.clone(), h))
        .collect();
    let rows = store::positions_of_account(&state.db, account_id).await?;
    let mut positions = Vec::with_capacity(rows.len());
    for row in rows {
        let product = Product::parse(&row.product)
            .ok_or_else(|| AppError::internal(format!("unknown product {}", row.product)))?;
        positions.push((product, row));
    }
    if positions
        .iter()
        .all(|(product, _)| *product == Product::Spot)
    {
        return Ok(Vec::new());
    }
    let tickers: BTreeSet<String> = positions.iter().map(|(_, r)| r.ticker.clone()).collect();
    let quotes = state
        .ledger
        .prices
        .quotes(&tickers, true, state.clock.today())
        .await;
    let logos = state.sync.exchanges.logos.logo_urls(&tickers).await;
    Ok(positions
        .into_iter()
        .map(|(product, row)| {
            let key = row.ticker.to_uppercase();
            let holding = by_ticker.get(&row.ticker);
            let quote = quotes
                .get(&key)
                .copied()
                .or_else(|| holding.and_then(|h| valuation::exchange_quote(&account, h)));
            let price = quote.map(|q| q.price);
            let average_buy_in = holding.and_then(|h| h.average_buy_in);
            let valued =
                valuation::position_valuation(account_id, row.quantity, price, average_buy_in);
            ExchangePositionResponse {
                product: product.as_str().to_owned(),
                logo_url: logos.get(&key).cloned(),
                ticker: row.ticker,
                quantity: row.quantity,
                principal: row.principal,
                interest: row.interest,
                average_buy_in,
                current_price_eur: price,
                current_value_eur: valued.value,
                cost_basis_eur: valued.cost_basis,
                pnl_eur: valued.pnl,
                pnl_percent: valued.pnl_percent,
                price_as_of: quote.map(|q| q.as_of),
                price_stale: quote.is_some_and(|q| !q.live),
            }
        })
        .collect())
}
