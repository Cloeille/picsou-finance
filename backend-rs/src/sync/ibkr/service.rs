//! IbkrSyncService: stores the encrypted Flex credentials, pulls the open positions and maps
//! them onto one COMPTE_TITRES account per IBKR account, holdings replaced wholesale.

use crate::db::AsDbHandle;
use crate::db::DbHandle;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Datelike, Days, NaiveDate, Utc, Weekday};
use rust_decimal::Decimal;
use serde_json::Value;
use std::collections::HashMap;

use super::connection::{self, IbkrConnection};
use super::flex::{self, IbkrAccountData, IbkrPosition, IbkrTrade};
use super::response::IbkrConnectionStatusResponse;
use super::{SESSION_EXPIRED, SOURCE, masked_account, sync_error, sync_error_message};
use crate::AppState;
use crate::error::{AppError, AppResult};
use crate::ledger::accounts::{self, NewAccount};
use crate::ledger::decimal::{HALF_UP, jmul};
use crate::ledger::holding_dedup::{HoldingAgg, vwap_merge};
use crate::ledger::instrument::{TickerResult, is_isin};
use crate::ledger::model::{
    Account, AccountType, HoldingDraft, NewTransaction, TransactionType, normalize_isin,
};
use crate::ledger::prices::PriceNeeds;
use crate::ledger::sidecar::{SourceSyncResult, SyncStatus};
use crate::ledger::sync_values::{java_is_blank, java_trim};
use crate::ledger::valuation::{self, SnapshotContext};
use crate::ledger::{holdings, members, reconstruct, transactions};

/// account_holding.ticker is VARCHAR(30), name VARCHAR(100).
const MAX_TICKER_LEN: usize = 30;
const MAX_NAME_LEN: usize = 100;
/// transaction.description is VARCHAR(255).
const MAX_DESCRIPTION_LEN: usize = 255;
/// PostgreSQL transaction.{amount,quantity,price_per_unit,fees} are NUMERIC(20, 8):
/// 12 integer digits and 8 decimal places (|value| < 10^12 after rounding to 8 places).
const TRANSACTION_NUMERIC_LIMIT: Decimal = Decimal::from_parts(0xD4A5_1000, 0xE8, 0, false, 0);
/// Prefix of the external id of an imported trade, followed by IBKR's tradeID.
const TRADE_ID_PREFIX: &str = "ibkr_trade_";
/// Days asked again before the day the history was last fetched through: a trade IBKR reports
/// late is caught up; the ids keep it from being imported twice.
const TRADE_OVERLAP_DAYS: u64 = 7;
/// The external id an Open Positions export without Account ID used to produce.
const NUMBERLESS_EXTERNAL_ID: &str = "ibkr_";
/// The asset categories priced and cost-based correctly; derivatives ignore the contract
/// multiplier in their per-share cost basis and rarely price.
const REPORTABLE_ASSET_CATEGORIES: [&str; 4] = ["STK", "FUND", "BOND", "CRYPTO"];
const NOT_CONNECTED: &str =
    "No Interactive Brokers connection. Please connect from the Interactive Brokers page.";

fn member_not_found() -> AppError {
    AppError::NotFound("Family member not found".to_owned())
}

/// Stores (or replaces) the member's Flex token and query id, encrypted at rest.
pub async fn connect(
    state: &AppState,
    token: &str,
    query_id: &str,
    member_id: i64,
) -> AppResult<()> {
    if java_is_blank(token) || java_is_blank(query_id) {
        return Err(AppError::BadRequest(
            "Both the Flex token and the query id are required.".to_owned(),
        ));
    }
    members::find_by_id(&state.db, member_id)
        .await?
        .ok_or_else(member_not_found)?;
    let token = state.crypto.encrypt(java_trim(token))?;
    let query_id = state.crypto.encrypt(java_trim(query_id))?;
    let mut tx = state.db.begin().await?;
    connection::upsert_credentials(&mut tx, member_id, &token, &query_id, state.clock.now())
        .await?;
    // Another login or query may cover other accounts or dates: ask each from its opening again.
    connection::clear_trades_fetched(&mut tx, member_id).await?;
    tx.commit().await?;
    tracing::info!("IBKR Flex credentials stored for member {member_id}");
    Ok(())
}

/// Connected?, last sync and the masked token. A token that no longer decrypts reads as ERROR
/// rather than failing the page that always calls this.
pub async fn connection_status(
    state: &AppState,
    member_id: i64,
) -> AppResult<IbkrConnectionStatusResponse> {
    let Some(connection) = connection::find_by_member(&state.db, member_id).await? else {
        return Ok(IbkrConnectionStatusResponse {
            connected: false,
            connection_id: None,
            status: None,
            last_synced_at: None,
            masked_token: None,
        });
    };
    let (status, masked_token) = match state.crypto.decrypt(&connection.token) {
        Ok(token) => (connection.status, mask_token(&token)),
        Err(error) => {
            tracing::error!(
                "IBKR: cannot decrypt stored token for connection {}: {error}",
                connection.id
            );
            ("ERROR".to_owned(), "••••".to_owned())
        }
    };
    Ok(IbkrConnectionStatusResponse {
        connected: true,
        connection_id: Some(connection.id),
        status: Some(status),
        last_synced_at: connection.last_synced_at,
        masked_token: Some(masked_token),
    })
}

/// Clears the member's connection; whether one was there to delete.
pub async fn delete_connection(state: &AppState, member_id: i64) -> AppResult<bool> {
    let deleted = connection::delete_by_member(&state.db, member_id).await?;
    tracing::info!("IBKR connection cleared for member {member_id}");
    Ok(deleted)
}

/// Manual sync with the stored connection: the AccountResponse of every account it updated.
pub async fn sync(state: &AppState, member_id: i64) -> AppResult<Vec<Value>> {
    let connection = connection::find_by_member(&state.db, member_id)
        .await?
        .ok_or_else(|| sync_error(NOT_CONNECTED))?;
    sync_with_connection(state, &connection, member_id).await
}

/// The daily and member-wide sync: SKIPPED_NOT_CONNECTED without a connection, and every
/// failure reported rather than raised.
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    let outcome = async {
        match connection::find_by_member(&state.db, member_id).await? {
            None => Ok(false),
            Some(connection) => sync_with_connection(state, &connection, member_id)
                .await
                .map(|_| true),
        }
    }
    .await;
    match outcome {
        Ok(false) => result(SyncStatus::SkippedNotConnected, "No connection"),
        Ok(true) => result(SyncStatus::Synced, ""),
        Err(error) => match sync_error_message(&error) {
            Some((code, message)) => {
                SourceSyncResult::from_sync_exception(SOURCE, code, Some(message))
            }
            None => {
                tracing::error!(
                    "IBKR scheduled sync failed unexpectedly for member {member_id}: {error}"
                );
                result(SyncStatus::Failed, "Unexpected sync error")
            }
        },
    }
}

fn result(status: SyncStatus, message: &str) -> SourceSyncResult {
    SourceSyncResult {
        source: SOURCE.to_owned(),
        status,
        message: message.to_owned(),
    }
}

/// After rollback, record a refusal or a generic failure only for the credentials we tried.
/// The caller still receives the sync error if the connection changed or the status write failed.
async fn sync_with_connection(
    state: &AppState,
    connection: &IbkrConnection,
    member_id: i64,
) -> AppResult<Vec<Value>> {
    match do_sync(state, connection, member_id).await {
        Ok(responses) => Ok(responses),
        Err(error) => {
            let status = match sync_error_message(&error) {
                Some((Some(SESSION_EXPIRED), _)) => connection::STATUS_REAUTH_REQUIRED,
                _ => connection::STATUS_ERROR,
            };
            tracing::error!(
                "IBKR sync failed for connection {}, marking {status} status: {error}",
                connection.id
            );
            let now = state.clock.now();
            let generation = connection.credentials_generation;
            match connection::mark_error(&state.db, connection.id, generation, status, now).await {
                Ok(true) => {}
                Ok(false) => tracing::warn!(
                    "IBKR connection {} not marked {status}: removed, replaced or already refused",
                    connection.id
                ),
                Err(write) => tracing::error!(
                    "Cannot mark IBKR connection {} as {status}: {write}",
                    connection.id
                ),
            }
            Err(error)
        }
    }
}

async fn do_sync(
    state: &AppState,
    connection: &IbkrConnection,
    member_id: i64,
) -> AppResult<Vec<Value>> {
    let credentials = state
        .crypto
        .decrypt(&connection.token)
        .and_then(|token| Ok((token, state.crypto.decrypt(&connection.query_id)?)));
    let Ok((token, query_id)) = credentials else {
        return Err(sync_error(
            "Could not decrypt the stored IBKR credentials — the encryption key may have changed. \
             Please reconnect with a fresh token.",
        ));
    };

    let statement = flex::fetch_open_positions(state, &token, &query_id).await?;

    let now = state.clock.now();
    let today = state.clock.today();
    // Asked before the transaction opens: OpenFIGI for the ticker of each position, then the
    // quotes of those tickers, which the valuation written below reads. Inside the transaction
    // these calls would keep SQLite's only writer for as long as the providers take to answer.
    let mut resolved = Vec::with_capacity(statement.len());
    let mut needs = PriceNeeds::default();
    let mut conn = state.db.pool_handle();
    for data in &statement {
        // An account in another base currency is refused below (or skipped, when deleted here):
        // nothing is asked for it.
        let tickers = if require_eur_base_currency(data).is_ok() {
            resolve_tickers(state, data).await
        } else {
            Vec::new()
        };
        needs.account(AccountType::CompteTitres, "EUR", None, [""; 0]);
        for (position, resolved) in data.positions.iter().zip(&tickers) {
            if let Some(ticker) = resolved.as_ref().and_then(|r| r.ticker.as_deref()) {
                needs.line(AccountType::CompteTitres, ticker, position.isin.as_deref());
            }
        }
        needs.merge(
            valuation::needs_of_external(
                &mut conn,
                member_id,
                &format!("ibkr_{}", data.account_id),
            )
            .await?,
        );
        resolved.push(tickers);
    }
    state.ledger.prices.prefetch(&needs, today).await;

    let mut tx = state.db.begin().await?;
    // Never interleaved with a background trade-history import of the same member.
    members::lock_or_throw(&mut tx.as_handle(), member_id).await?;
    // The positions and CONNECTED status belong to the same credentials. Lock the
    // generation before either write, just as the background trade import does.
    if !connection::still_owned(&mut tx, connection.id, connection.credentials_generation).await? {
        tx.rollback().await?;
        return Err(sync_error(
            "The Interactive Brokers connection changed during sync. The statement was discarded.",
        ));
    }
    let mut responses = Vec::with_capacity(statement.len());
    // The holdings each written account received from this statement, which the background
    // trade history compares with the holdings in place before drawing.
    let mut revisions = Vec::new();
    let mut every_account_known = !statement.is_empty();
    for (data, tickers) in statement.iter().zip(resolved) {
        let response = upsert_account(
            state,
            &mut tx.as_handle(),
            data,
            tickers,
            member_id,
            now,
            today,
        )
        .await?;
        let external_id = format!("ibkr_{}", data.account_id);
        let account =
            accounts::find_by_external_id_and_member(&mut tx.as_handle(), &external_id, member_id)
                .await?;
        every_account_known &= account.is_some();
        if let Some(response) = response {
            responses.push(response);
            if let Some(account) = account {
                let held = holdings_revision(&mut tx.as_handle(), account.id).await?;
                revisions.push((data.account_id.clone(), held));
            }
        }
    }
    // At least one account, every one written or kept by hand (none deleted), none under an empty
    // id: the positions an older parser filed under the numberless account now live on their own
    // account. A response that names no account says nothing about where they went, so it leaves
    // that account alone.
    if every_account_known && statement.iter().all(|d| !d.account_id.is_empty()) {
        empty_numberless_account(state, &mut tx.as_handle(), member_id, now, today).await?;
    }
    connection::mark_synced(&mut tx, connection.id, now).await?;
    tx.commit().await?;
    tracing::info!(
        "IBKR sync complete for member {member_id}: {} account(s) updated",
        responses.len()
    );
    let written = Written {
        statement,
        revisions,
    };
    start_trade_history(state, connection, (token, query_id), written, member_id);
    Ok(responses)
}

/// Whether the connection's trade history is still being imported in the background.
pub fn trade_history_running(state: &AppState, connection_id: i64) -> bool {
    state
        .sync
        .ibkr
        .history_running
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|(id, _)| *id == connection_id)
}

/// Clears the running flag however the import ends, a panic included. Keyed by credentials
/// generation too, so an import left over from previous credentials never clears the flag of the
/// one the new credentials started.
struct HistoryRun(Arc<Mutex<HashSet<(i64, i32)>>>, (i64, i32));

impl Drop for HistoryRun {
    fn drop(&mut self) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.1);
    }
}

/// What a positions sync wrote: its statement, and the holdings of each account it wrote.
struct Written {
    statement: Vec<IbkrAccountData>,
    revisions: Vec<(String, HoldingsRevision)>,
}

/// An account's holdings as quantity per ticker: what the replay compares the trades with.
type HoldingsRevision = BTreeMap<String, Decimal>;

async fn holdings_revision(
    conn: &mut DbHandle<'_>,
    account_id: i64,
) -> AppResult<HoldingsRevision> {
    let mut held = HoldingsRevision::new();
    for holding in holdings::find_by_account(&mut *conn, account_id).await? {
        *held.entry(holding.ticker).or_default() += holding.quantity;
    }
    Ok(held)
}

/// Imports the trade history in the background once the positions are committed: a first import
/// takes several Flex requests (and rate-limit waits), which a page waiting for the sync answer
/// would abandon, cancelling the work with it. One import per connection and credentials at a
/// time: after a reconnection, the new credentials' import starts even while the previous one
/// runs (that one then writes nothing).
fn start_trade_history(
    state: &AppState,
    connection: &IbkrConnection,
    (token, query_id): (String, String),
    written: Written,
    member_id: i64,
) {
    if !written.statement.iter().any(|data| data.reports_trades) {
        return;
    }
    let running = state.sync.ibkr.history_running.clone();
    let key = (connection.id, connection.credentials_generation);
    if !running
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key)
    {
        tracing::info!("IBKR: trade history already being imported for member {member_id}");
        return;
    }
    let run = HistoryRun(running, key);
    let state = state.clone();
    let connection = connection.clone();
    tokio::spawn(async move {
        let _run = run;
        let credentials = (token.as_str(), query_id.as_str());
        if let Err(e) =
            import_trade_history(&state, &connection, credentials, &written, member_id).await
        {
            tracing::warn!("IBKR: trade history import failed for member {member_id}: {e}");
        }
    });
}

/// Fetches the trades, stores the new ones, deletes the cancelled ones and redraws the past of
/// every account whose ledger changed, then records the day the history was fetched through.
async fn import_trade_history(
    state: &AppState,
    connection: &IbkrConnection,
    credentials: (&str, &str),
    written: &Written,
    member_id: i64,
) -> AppResult<()> {
    let today = state.clock.today();
    let Some(history) = fetch_trade_history(state, credentials, written, member_id, today).await
    else {
        return Ok(());
    };
    // Asked before the transaction opens, like the positions' prices.
    // The rebuild replays the account's whole stored ledger, not only this batch.
    let mut needs =
        valuation::currency_needs_of_member(&mut state.db.pool_handle(), member_id).await?;
    for line in &history.lines {
        // Kept in its own currency without a rate: the reconstruction converts it.
        if line.trade.fx_rate_to_base.is_none()
            && let Some(currency) = line.trade.currency.as_deref()
        {
            needs.currency(currency);
        }
    }
    state.ledger.prices.prefetch(&needs, today).await;
    backfill_trade_prices(state, &history, member_id).await;

    let now = state.clock.now();
    let mut tx = state.db.begin().await?;
    // A sync of the same member must not interleave its writes with these.
    members::lock_or_throw(&mut tx.as_handle(), member_id).await?;
    // A reconnect or refusal invalidates any trade history fetched before it.
    if !connection::still_owned(&mut tx, connection.id, connection.credentials_generation).await? {
        tracing::info!("IBKR: the connection changed during the trade history import; discarded");
        tx.rollback().await?;
        return Ok(());
    }
    for covered in &history.accounts {
        let Some(account) =
            accounts::find_by_id_and_member(&mut tx.as_handle(), covered.picsou_id, member_id)
                .await?
                .filter(|account| {
                    account.external_account_id.as_deref()
                        == Some(&format!("ibkr_{}", covered.ibkr_id))
                })
        else {
            continue;
        };
        apply_trades(&mut tx.as_handle(), &account, &history, now).await?;
        let cash_days: Vec<(NaiveDate, Decimal)> = history
            .cash_days
            .iter()
            .filter(|day| day.account_id == covered.ibkr_id)
            .map(|day| (day.date, day.cash))
            .collect();
        connection::record_cash_days(&mut tx.as_handle(), account.id, &cash_days).await?;
        // Every day's cash is stored once a fetch from the opening brought it by day. One that
        // brought none (a query without "Breakout by Day") marks nothing: the past is asked again
        // once later days of cash are stored (see fetch_trade_history), never in a loop. A single
        // day is no proof: without the option, a one-day window still gives one summary row. A
        // first import covering a single business day is asked from the opening once more.
        let from_opening = !covered.asked_again_failed
            && covered
                .opened
                .is_some_and(|opened| history.fetched_from <= opened);
        // Counted in the request that reached the opening: two one-day requests would give two
        // summary rows without the option.
        let reached_apart = history.opening_fetched
            && covered
                .opened
                .is_some_and(|opened| opened < history.usual_from);
        let days_of_cash: HashSet<NaiveDate> = if reached_apart {
            history
                .opening_cash_days
                .iter()
                .filter(|day| day.account_id == covered.ibkr_id)
                .map(|day| day.date)
                .collect()
        } else {
            cash_days.iter().map(|(day, _)| *day).collect()
        };
        let cash_from_opening =
            covered.cash_from_opening || (from_opening && days_of_cash.len() > 1);
        connection::mark_trades_fetched(
            &mut tx,
            account.id,
            connection::TradeProgress {
                fetched_through: history.fetched_through,
                cash_from_opening,
                // Set once the days drawn before that cash are drawn again with it, below.
                cash_drawn: covered.cash_drawn,
                // Through the last day of cash stored too: a fetch ending earlier than it (another
                // account's statement ends sooner) must not read that day as a later one.
                cash_asked_through: if from_opening || covered.asked_again_failed {
                    Some(
                        covered
                            .last_cash_day
                            .map_or(history.fetched_through, |day| {
                                day.max(history.fetched_through)
                            }),
                    )
                } else {
                    covered.cash_asked_through
                },
            },
        )
        .await?;
        // The days drawn before that cash was stored counted none (a history imported before,
        // or one whose query gained "Breakout by Day", reconnected or not): drawn again with it,
        // once. A first import has none: it draws its days with the cash.
        let redraw = cash_from_opening && !covered.cash_drawn;
        // The replay compares the trades with the stored holdings: they must be the ones the
        // statement the trades were fetched for wrote. If a sync changed them meanwhile, a sale
        // after `fetched_through` would read as shares gone without a trade; the next import,
        // fetched for the newer statement, draws the history instead. Compared by content, so a
        // sync that wrote the same holdings changes nothing.
        if holdings_revision(&mut tx.as_handle(), account.id).await? != covered.revision {
            tracing::info!(
                "IBKR: positions synced again during the trade history import; the history is \
                 drawn at the next import"
            );
            continue;
        }
        // Its positions describe a later day than the trades reach (another account's statement
        // ends earlier): a sale in between would read as shares gone without a trade.
        if covered.statement_day > history.fetched_through {
            tracing::info!(
                "IBKR: account {} describes a day after the trades fetched; its history is drawn \
                 at the next import",
                masked_account(&covered.ibkr_id)
            );
            continue;
        }
        // A sync writes one point dated today; the trades establish the days before. Asked on
        // every import, not only when the ledger changed, so a rebuild that failed (or a price
        // that arrived since) is retried: it only fills holes. In its own savepoint and never
        // fatal: the history is drawn from the trades, it is not the import. Drawn up to the day
        // the trades were fetched through, never past it: a later day could miss its trades, and
        // a drawn day is not drawn again, except once for days drawn before their cash was
        // stored: they are drawn again with it, as a price alias does (only the rows a
        // reconstruction wrote).
        // The cash of each day the Cash Report gave (every import so far), so the past meets
        // today's balance, which counts the cash too.
        let cash_by_day = connection::cash_history(&mut tx.as_handle(), account.id).await?;
        let as_of = history.fetched_through + Days::new(1);
        // Positions older than a purchase an earlier import stored (that import reached further):
        // the replay would read it as shares gone and lower every day it draws. Nothing is drawn
        // until they catch up; the redraw with the cash waits too, unmarked.
        if reconstruct::stores_a_purchase_from(&mut tx.as_handle(), account.id, as_of).await? {
            tracing::info!(
                "IBKR: the positions of account {} predate a stored purchase; its history is \
                 drawn once they catch up",
                masked_account(&covered.ibkr_id)
            );
            continue;
        }
        if redraw {
            let mut savepoint = tx.begin().await?;
            let redrawn = async {
                let drawn = reconstruct::has_drawn_days(
                    &mut savepoint.as_handle(),
                    account.id,
                    as_of,
                    state.clock.zone(),
                )
                .await?;
                let outcome = if drawn {
                    reconstruct::redraw_with_cash(
                        &mut savepoint.as_handle(),
                        &account,
                        &*state.ledger.prices,
                        as_of,
                        now,
                        state.clock.zone(),
                        &cash_by_day,
                    )
                    .await?
                } else {
                    reconstruct::Redrawn::Drawn {
                        written: 0,
                        undrawn: 0,
                    }
                };
                // Drawn once, whatever it could draw: never replayed again for nothing.
                connection::mark_cash_drawn(&mut savepoint, account.id).await?;
                AppResult::Ok(outcome)
            }
            .await;
            match redrawn {
                Ok(outcome) => {
                    match outcome {
                        reconstruct::Redrawn::NoReplay => tracing::warn!(
                            "IBKR: the past days of account {} could not be drawn again with \
                             their cash and keep their balance",
                            masked_account(&covered.ibkr_id)
                        ),
                        reconstruct::Redrawn::Drawn { undrawn, .. } if undrawn > 0 => {
                            tracing::warn!(
                                "IBKR: {undrawn} past day(s) of account {} could not be drawn \
                                 again with their cash and keep their balance",
                                masked_account(&covered.ibkr_id)
                            )
                        }
                        reconstruct::Redrawn::Drawn { .. } => {}
                    }
                    savepoint.commit().await?;
                }
                Err(e) => {
                    tracing::warn!("IBKR: could not draw the history again with its cash: {e}");
                    savepoint.rollback().await?;
                }
            }
        }
        // The holes, on every import (after a redraw, those it could not draw).
        let mut savepoint = tx.begin().await?;
        match reconstruct::reconstruct_with_cash(
            &mut savepoint.as_handle(),
            &account,
            &*state.ledger.prices,
            account.current_balance,
            as_of,
            now,
            state.clock.zone(),
            &cash_by_day,
        )
        .await
        {
            Ok(_) => savepoint.commit().await?,
            Err(e) => {
                tracing::warn!("IBKR: could not rebuild the balance history: {e}");
                savepoint.rollback().await?;
            }
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Empties the `ibkr_` account an older parser created when the query exported Open Positions
/// without Account ID: those positions now sync to their statement's account, so it would keep
/// its last holdings for good and count them twice. It is emptied like a liquidated account
/// (no holding, worth zero from today), not deleted: its history, name and goal links stay, and
/// the user deletes it when they wish. No IBKR account has an empty id.
async fn empty_numberless_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
    now: DateTime<Utc>,
    today: NaiveDate,
) -> AppResult<()> {
    let Some(mut account) =
        accounts::find_by_external_id_and_member(&mut *conn, NUMBERLESS_EXTERNAL_ID, member_id)
            .await?
            .filter(|a| !a.is_kept_by_hand())
    else {
        return Ok(());
    };
    if holdings::find_by_account(&mut *conn, account.id)
        .await?
        .is_empty()
        && account.current_balance.is_zero()
    {
        return Ok(());
    }
    holdings::delete_by_account(&mut *conn, account.id).await?;
    account.current_balance = Decimal::ZERO;
    let account = accounts::update(&mut *conn, &account, now).await?;
    let ctx = SnapshotContext {
        prices: &*state.ledger.prices,
        today,
        now,
    };
    valuation::upsert_snapshot(&mut *conn, &ctx, &account, Decimal::ZERO, today).await?;
    tracing::warn!(
        "IBKR: emptied account {} (no account number: its positions now sync to their own \
         account) for member {member_id}; it can be deleted",
        account.id
    );
    Ok(())
}

/// `tickers` is resolve_tickers' answer for `data`.
async fn upsert_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    data: &IbkrAccountData,
    tickers: Vec<Option<Resolved>>,
    member_id: i64,
    now: DateTime<Utc>,
    today: NaiveDate,
) -> AppResult<Option<Value>> {
    let external_id = format!("ibkr_{}", data.account_id);
    let existing =
        accounts::find_by_external_id_and_member(&mut *conn, &external_id, member_id).await?;
    if existing.is_none()
        && accounts::exists_soft_deleted_by_external_id(&mut *conn, &external_id, member_id).await?
    {
        tracing::info!(
            "IBKR: skipping resurrection of soft-deleted account {} for member {member_id}",
            masked_account(&data.account_id)
        );
        return Ok(None);
    }

    if let Some(account) = &existing
        && accounts::kept_by_hand(account, "IBKR")
    {
        return Ok(None);
    }

    require_eur_base_currency(data)?;
    // The positions fall back to EUR without AccountInformation, but an unconverted cash total
    // in an unknown base currency would be stored as euros: it needs a known EUR base.
    let cash = match (data.cash, data.base_currency.as_deref()) {
        (Some(_), None) => {
            tracing::warn!(
                "IBKR: account {} reports cash without AccountInformation/baseCurrency; cash ignored",
                masked_account(&data.account_id)
            );
            None
        }
        (cash, _) => cash,
    };

    let mut account = match existing {
        Some(mut account) => {
            account.last_synced_at = Some(now);
            // The statement's cash, or none when the query has no Cash Report section.
            account.cash_balance = cash;
            accounts::update(&mut *conn, &account, now).await?
        }
        None => {
            members::find_by_id(&mut *conn, member_id)
                .await?
                .ok_or_else(member_not_found)?;
            let mut draft = NewAccount::new(
                member_id,
                format!("IBKR {}", data.account_id),
                AccountType::CompteTitres,
            );
            draft.provider = Some("Interactive Brokers".to_owned());
            draft.current_balance = Decimal::ZERO;
            draft.cash_balance = cash;
            draft.last_synced_at = Some(now);
            draft.external_account_id = Some(external_id);
            draft.is_manual = false;
            draft.color = "#d81222".to_owned();
            accounts::insert(&mut *conn, &draft, now).await?
        }
    };

    // The statement is the full current picture.
    holdings::delete_by_account(&mut *conn, account.id).await?;

    let mut merged: Vec<(String, HoldingAgg)> = Vec::new();
    let mut isin_by_ticker: Vec<(String, String)> = Vec::new();
    // Each leg's own quantity x mark, summed per ticker: the merged display price keeps the
    // first mark, so merged quantity x merged price would depend on the statement order. One leg
    // without a mark leaves the sum unknown (None).
    let mut statement_values: HashMap<String, Option<Decimal>> = HashMap::new();
    for (position, resolved) in data.positions.iter().zip(tickers) {
        // None for a position that is not reportable.
        let Some(resolved) = resolved else {
            continue;
        };
        let Some(ticker) = resolved.ticker.filter(|t| !java_is_blank(t)) else {
            continue;
        };
        if let Some(isin) = normalize_isin(position.isin.as_deref())
            && !isin_by_ticker.iter().any(|(t, _)| *t == ticker)
        {
            isin_by_ticker.push((ticker.clone(), isin));
        }
        let length = ticker.encode_utf16().count();
        if length > MAX_TICKER_LEN {
            // Options and futures carry long symbols that overflow the column and never price.
            tracing::warn!(
                "IBKR: skipping position with over-long ticker '{ticker}' ({length} chars)"
            );
            continue;
        }
        let quantity = position.position.unwrap_or_default();
        let next = HoldingAgg {
            quantity,
            average_buy_in: in_base_currency(position, position.cost_basis_price)?,
            current_price: in_base_currency(position, position.mark_price)?,
            name: resolved.name,
        };
        let leg_value = next.current_price.map(|mark| jmul(next.quantity, mark));
        statement_values
            .entry(ticker.clone())
            .and_modify(|sum| *sum = sum.zip(leg_value).map(|(a, b)| a + b))
            .or_insert(leg_value);
        match merged.iter_mut().find(|(t, _)| *t == ticker) {
            Some((_, aggregate)) => *aggregate = vwap_merge(aggregate, &next),
            None => merged.push((ticker, next)),
        }
    }
    state
        .sync
        .ibkr
        .security_identities
        .record_on(&mut *conn, &isin_by_ticker)
        .await;

    let mut persisted = 0;
    for (ticker, aggregate) in merged {
        if aggregate.quantity.is_zero() {
            // Opposite legs can net to exactly zero: a flat position, not a holding.
            continue;
        }
        let isin = isin_by_ticker
            .iter()
            .find(|(t, _)| *t == ticker)
            .map(|(_, isin)| isin.clone());
        // A line with an ISIN is never priced through its ticker (#706): with no ISIN quote the
        // statement's own value (quantity x mark, already in EUR) is the one that remains.
        let provider_value_eur = isin
            .as_ref()
            .and(statement_values.get(&ticker).copied().flatten());
        let draft = HoldingDraft {
            isin,
            ticker,
            provider_value_eur,
            name: aggregate.name.map(|name| clip(&name, MAX_NAME_LEN)),
            quantity: aggregate.quantity,
            average_buy_in: aggregate.average_buy_in,
            current_price: aggregate.current_price,
            last_synced_at: Some(now),
            ..HoldingDraft::default()
        };
        holdings::insert(&mut *conn, account.id, &draft, now).await?;
        persisted += 1;
    }

    let prices = &*state.ledger.prices;
    // With nothing held the live path would fall back to the stored, now stale balance; a
    // holdings-driven account with no holding is worth its cash (zero without a Cash Report).
    // The valuation adds the cash to the holdings otherwise.
    let live_eur = if persisted == 0 {
        account.cash_balance.unwrap_or_default()
    } else {
        valuation::live_balance_eur(&mut *conn, prices, &account, today).await?
    };
    account.current_balance = live_eur;
    let mut account: Account = accounts::update(&mut *conn, &account, now).await?;
    // The response carries the balance as computed, not as the column rounds it.
    account.current_balance = live_eur;
    let ctx = SnapshotContext { prices, today, now };
    valuation::upsert_snapshot(&mut *conn, &ctx, &account, live_eur, today).await?;

    let response = state
        .sync
        .ibkr
        .account_responses
        .to_response(&mut *conn, prices, &account, today)
        .await?;
    Ok(Some(response))
}

/// A trade with the ticker and name its security resolves to, as the holdings would carry them.
struct TradeLine {
    trade: IbkrTrade,
    ticker: String,
    name: Option<String>,
}

/// An account the trade-history fetch covered.
struct Covered {
    ibkr_id: String,
    picsou_id: i64,
    /// The holdings the positions sync wrote: those the trades are for.
    revision: HoldingsRevision,
    /// The day its positions describe.
    statement_day: NaiveDate,
    /// Its opening (AccountInformation's dateOpened), when exported.
    opened: Option<NaiveDate>,
    /// Whether its history was already fetched from its opening since the day-by-day cash is
    /// stored.
    cash_from_opening: bool,
    /// Whether its days were drawn again with that cash.
    cash_drawn: bool,
    /// The last day a fetch from its opening asked.
    cash_asked_through: Option<NaiveDate>,
    /// The last day of its cash stored before this fetch.
    last_cash_day: Option<NaiveDate>,
    /// Whether this fetch asks its history from its opening again.
    asked_again: bool,
    /// Whether its days before the usual range are fetched apart (asked again, opened earlier).
    opening_apart: bool,
    /// Whether that fetch from the opening failed (the last days were fetched all the same).
    asked_again_failed: bool,
}

/// What the trade-history fetch brought back.
struct TradeHistory {
    lines: Vec<TradeLine>,
    /// tradeIDs IBKR cancelled: dropped from `lines` and from the stored history.
    cancelled: HashSet<String>,
    /// The IBKR accounts the fetch covered.
    accounts: Vec<Covered>,
    /// The first day asked, for every covered account.
    fetched_from: NaiveDate,
    /// The last day asked: recorded on each covered account.
    fetched_through: NaiveDate,
    /// Each covered account's cash by day, through `fetched_through` (Cash Report broken out by
    /// day; empty without it).
    cash_days: Vec<flex::IbkrCashDay>,
    /// Those of them the fetch of the days before the usual range brought.
    opening_cash_days: Vec<flex::IbkrCashDay>,
    /// Where the usual range starts, and whether the days before it were fetched too.
    usual_from: NaiveDate,
    opening_fetched: bool,
}

/// The trades of every account whose query carries the Trades section, through the day the
/// positions describe (the statement's toDate), each account from a week before the day its own
/// history was last fetched through (never before its opening, when exported), or from its opening
/// before its first import, after a reconnection, or, for a history whose days were drawn before
/// the day-by-day cash was stored, once days of cash are stored, the last one later than its last
/// fetch from the opening (`cash_asked_through`), until such a fetch brings two. An account without
/// `dateOpened` and no progress yet is left out: a partial history would draw its past far too low,
/// and drawn days are not drawn again. So is an account whose statement has no toDate: the trades
/// could not be matched with the positions. Asked before any transaction opens, like the tickers
/// they resolve to. None when there is nothing to fetch or the fetch failed (logged, nothing
/// recorded, the next sync asks again). Trades of a non-EUR or deleted account, of a derivative or
/// without a usable ticker are left out, as their positions are.
async fn fetch_trade_history(
    state: &AppState,
    (token, query_id): (&str, &str),
    written: &Written,
    member_id: i64,
    today: NaiveDate,
) -> Option<TradeHistory> {
    let statement = &written.statement;
    let mut accounts = Vec::new();
    let mut statement_days: Vec<NaiveDate> = Vec::new();
    // Where the fetch starts, without the accounts asked from their opening again.
    let mut incremental_from: Option<NaiveDate> = None;
    for data in statement {
        if !data.reports_trades || require_eur_base_currency(data).is_err() {
            continue;
        }
        let Some(statement_day) = data.statement_date else {
            tracing::warn!(
                "IBKR: the statement of account {} has no toDate; its trade history is not \
                 imported",
                masked_account(&data.account_id)
            );
            continue;
        };
        let external_id = format!("ibkr_{}", data.account_id);
        let mut conn = state.db.pool_handle();
        type Found = (
            Option<Account>,
            Option<connection::TradeProgress>,
            Vec<NaiveDate>,
        );
        let found: sqlx::Result<Found> = async {
            let account =
                accounts::find_by_external_id_and_member(&mut conn, &external_id, member_id)
                    .await?
                    .filter(|a| !a.is_kept_by_hand());
            let (progress, last_cash_days) = match &account {
                Some(account) => (
                    connection::trade_progress(&mut conn, account.id).await?,
                    connection::last_cash_days(&mut conn, account.id, 2).await?,
                ),
                None => (None, Vec::new()),
            };
            Ok((account, progress, last_cash_days))
        }
        .await;
        let (account, progress, last_cash_days) = match found {
            // No live account: deleted by the user (not resurrected), kept by hand or not written.
            Ok((None, _, _)) => continue,
            Ok((Some(account), progress, last_cash_days)) => (account, progress, last_cash_days),
            Err(e) => {
                // Progress read wrong would skip history for good: try again next sync.
                tracing::warn!("IBKR: trade history not fetched, positions still synced: {e}");
                return None;
            }
        };
        // Days of cash are stored, the last one later than the last fetch from the opening: the
        // query breaks the Cash Report out by day, and did not when that fetch ran (or none ran).
        // A lone day is no proof: without the option, a one-day window still gives one summary
        // row. A fetch that brought no cash stores none, so it is not asked again before then.
        let last_cash_day = last_cash_days.first().copied();
        let breaks_cash_out = |progress: &connection::TradeProgress| {
            last_cash_days.len() >= 2
                && last_cash_day
                    .is_some_and(|day| progress.cash_asked_through.is_none_or(|asked| day > asked))
        };
        let asked_again = progress
            .is_some_and(|progress| !progress.cash_from_opening && breaks_cash_out(&progress))
            && data.date_opened.is_some();
        let incremental = match (progress, data.date_opened) {
            (Some(progress), opened) => {
                if opened.is_none() && !progress.cash_from_opening {
                    tracing::warn!(
                        "IBKR: account {} reports no dateOpened; if its query breaks the cash \
                         out by day, its past cash cannot be asked again: enable dateOpened in \
                         the Flex Query's Account Information section",
                        masked_account(&data.account_id)
                    );
                }
                let start = progress.fetched_through - Days::new(TRADE_OVERLAP_DAYS);
                opened.map_or(start, |opened| start.max(opened))
            }
            (None, Some(opened)) => opened,
            (None, None) => {
                tracing::warn!(
                    "IBKR: account {} reports no dateOpened; enable it in the Flex Query's \
                     Account Information section to import its trade history",
                    masked_account(&data.account_id)
                );
                continue;
            }
        };
        // Not written by this sync (soft-deleted, refused): nothing to compare with.
        let Some((_, revision)) = written
            .revisions
            .iter()
            .find(|(id, _)| *id == data.account_id)
        else {
            continue;
        };
        incremental_from = Some(incremental_from.map_or(incremental, |from| from.min(incremental)));
        accounts.push(Covered {
            ibkr_id: data.account_id.clone(),
            picsou_id: account.id,
            revision: revision.clone(),
            statement_day,
            opened: data.date_opened,
            cash_from_opening: progress.is_some_and(|progress| progress.cash_from_opening),
            cash_drawn: progress.is_some_and(|progress| progress.cash_drawn),
            cash_asked_through: progress.and_then(|progress| progress.cash_asked_through),
            last_cash_day,
            asked_again,
            opening_apart: false,
            asked_again_failed: false,
        });
        statement_days.push(statement_day);
    }
    // Through the day the positions describe: the replay compares the trades with those
    // positions, and a sale of a later day missing from the trades would read as shares that
    // left without a trade, taken off every earlier day. Never today, whose trades are not final.
    let to = statement_days.into_iter().min()?.min(today - Days::new(1));
    // IBKR refuses a range ending on a Saturday, so the fetch ends the Friday before
    // (flex::windows): record that day, or a Saturday statement would be drawn without the
    // Saturday's trades. Its account then waits for a later import.
    let to = if to.weekday() == Weekday::Sat {
        to - Days::new(1)
    } else {
        to
    };
    let incremental = incremental_from.filter(|from| *from <= to);
    // Imported before the day-by-day cash was stored: its cash starts at its first sync after
    // that. Asked once more from the opening, so the days already drawn get theirs, as soon as
    // the query proves it breaks the cash out by day. The days before the usual range only, in a
    // fetch of their own: one IBKR refuses (an old window) does not stop the last days; the
    // attempt is recorded, and asked again once later days of cash are stored.
    let usual_from = incremental.unwrap_or(to + Days::new(1));
    for covered in accounts.iter_mut() {
        covered.opening_apart =
            covered.asked_again && covered.opened.is_some_and(|opened| opened < usual_from);
    }
    let opening = accounts
        .iter()
        .filter(|covered| covered.opening_apart)
        .filter_map(|covered| covered.opened)
        .min();
    if incremental.is_none() && opening.is_none() {
        return None;
    }
    let mut trades = match incremental {
        Some(from) => match flex::fetch_trades(state, token, query_id, from, to).await {
            Ok(trades) => trades,
            Err(e) => {
                tracing::warn!("IBKR: trade history not fetched, positions still synced: {e}");
                return None;
            }
        },
        None => flex::IbkrTrades::default(),
    };
    let mut fetched_from = usual_from;
    let mut opening_cash_days = Vec::new();
    let mut opening_fetched = false;
    if let Some(opening) = opening {
        let before = usual_from - Days::new(1);
        if incremental.is_some() {
            // IBKR allows about one request a second per token.
            tokio::time::sleep(flex::WINDOW_PAUSE).await;
        }
        match flex::fetch_trades(state, token, query_id, opening, before).await {
            Ok(older) => {
                trades.executions.extend(older.executions);
                trades.cancelled.extend(older.cancelled);
                opening_cash_days = older.cash_days;
                fetched_from = opening;
                opening_fetched = true;
            }
            // Nothing else fetched: nothing recorded, the next sync asks again.
            Err(e) if incremental.is_none() => {
                tracing::warn!("IBKR: trade history not fetched, positions still synced: {e}");
                return None;
            }
            Err(e) => {
                tracing::warn!(
                    "IBKR: the history before {usual_from} was not fetched again for its cash, \
                     the last days were: {e}"
                );
                for covered in accounts.iter_mut().filter(|covered| covered.opening_apart) {
                    covered.asked_again_failed = true;
                }
            }
        }
    }
    let cancelled: HashSet<String> = trades.cancelled.into_iter().collect();
    let mut lines = Vec::new();
    for trade in trades.executions {
        if !accounts
            .iter()
            .any(|covered| covered.ibkr_id == trade.account_id)
            || cancelled.contains(&trade.trade_id)
            || !is_reportable_trade(&trade)
        {
            continue;
        }
        let security = Security {
            isin: trade.isin.as_deref(),
            symbol: trade.symbol.as_deref(),
            description: trade.description.as_deref(),
        };
        let resolved = resolve_security(state, &security).await;
        let Some(ticker) = resolved
            .ticker
            .filter(|t| !java_is_blank(t) && t.encode_utf16().count() <= MAX_TICKER_LEN)
        else {
            continue;
        };
        lines.push(TradeLine {
            trade,
            ticker,
            name: resolved.name.map(|name| clip(&name, MAX_NAME_LEN)),
        });
    }
    tracing::info!(
        "IBKR: {} trade(s) reported since {fetched_from} for member {member_id}",
        lines.len()
    );
    let covered_day = |day: &flex::IbkrCashDay| {
        day.date <= to
            && accounts
                .iter()
                .any(|covered| covered.ibkr_id == day.account_id)
    };
    let opening_cash_days: Vec<flex::IbkrCashDay> =
        opening_cash_days.into_iter().filter(covered_day).collect();
    let cash_days = trades
        .cash_days
        .into_iter()
        .filter(covered_day)
        .chain(opening_cash_days.iter().cloned())
        .collect();
    Some(TradeHistory {
        lines,
        cancelled,
        accounts,
        fetched_from,
        fetched_through: to,
        opening_cash_days,
        usual_from,
        opening_fetched,
        cash_days,
    })
}

/// The asset categories of is_reportable: a stock, a fund, a bond or a crypto, never cash.
/// Unlike a position, a trade needs its category: without it a currency conversion
/// ("EUR.USD") would read as a purchase of shares.
fn is_reportable_trade(trade: &IbkrTrade) -> bool {
    trade.asset_category.as_deref().is_some_and(|category| {
        REPORTABLE_ASSET_CATEGORIES.contains(&category.to_uppercase().as_str())
    }) && (trade.isin.is_some() || trade.symbol.is_some())
}

/// Daily prices of every instrument the covered accounts traded, each from its own first trade,
/// sold lines included, so the reconstruction can value its days. The stored trades count too: a
/// backfill that failed when they were imported is asked again, while a ticker whose prices are
/// already complete is skipped by the backfill itself. Never fatal: the prices draw the history,
/// they are not the import.
async fn backfill_trade_prices(state: &AppState, history: &TradeHistory, member_id: i64) {
    let mut first: BTreeMap<String, NaiveDate> = BTreeMap::new();
    for line in &history.lines {
        note_first_trade(&mut first, &line.ticker, line.trade.trade_date);
    }
    let mut conn = state.db.pool_handle();
    for covered in &history.accounts {
        match transactions::find_synced_by_account(&mut conn, covered.picsou_id, None).await {
            Ok(rows) => {
                for row in rows.iter().filter(|row| {
                    matches!(
                        row.tx_type,
                        Some(TransactionType::Buy | TransactionType::Sell)
                    )
                }) {
                    if let Some(ticker) = row.ticker.as_deref() {
                        note_first_trade(&mut first, ticker, row.date);
                    }
                }
            }
            Err(e) => tracing::warn!("IBKR: stored trades not read for the price backfill: {e}"),
        }
    }
    // A line that follows another instrument's price (#1034) needs that instrument's history from
    // the line's first trade, or the replay drops every day before it.
    match crate::accounts::price_alias::aliases_of(&mut conn, member_id).await {
        Ok(aliases) => {
            let followed: Vec<(String, NaiveDate)> = first
                .iter()
                .filter_map(|(ticker, day)| {
                    aliases
                        .get(&ticker.to_uppercase())
                        .map(|target| (target.clone(), *day))
                })
                .collect();
            for (target, day) in followed {
                note_first_trade(&mut first, &target, day);
            }
        }
        Err(e) => tracing::warn!("IBKR: price aliases not read for the price backfill: {e}"),
    }
    // One backfill per first day: from one earlier start, a ticker first traded later would
    // never read as covered and would be fetched again on every sync.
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
                "IBKR backfilled {saved} price(s) for {} instrument(s) from {from}",
                tickers.len()
            ),
            Err(e) => tracing::warn!(
                "IBKR price backfill failed; the reconstructed history will be shorter: {e}"
            ),
        }
    }
}

fn note_first_trade(first: &mut BTreeMap<String, NaiveDate>, ticker: &str, day: NaiveDate) {
    first
        .entry(ticker.to_owned())
        .and_modify(|first| *first = (*first).min(day))
        .or_insert(day);
}

/// Inserts the trades the account does not hold yet, keyed on IBKR's tradeID, and deletes the
/// ones IBKR cancelled. Any other stored trade is kept as it is: a dated request only covers part
/// of the history. Whether the ledger changed.
async fn apply_trades(
    conn: &mut DbHandle<'_>,
    account: &Account,
    history: &TradeHistory,
    now: DateTime<Utc>,
) -> AppResult<bool> {
    let mut known = HashSet::new();
    let mut deleted = 0;
    for row in transactions::find_synced_by_account(&mut *conn, account.id, None).await? {
        let Some(external_id) = row.external_id else {
            continue;
        };
        let cancelled = external_id
            .strip_prefix(TRADE_ID_PREFIX)
            .is_some_and(|id| history.cancelled.contains(id));
        if cancelled {
            transactions::delete(&mut *conn, row.id).await?;
            deleted += 1;
        } else {
            known.insert(external_id);
        }
    }
    let mut inserted = 0;
    for line in history
        .lines
        .iter()
        .filter(|line| line.trade.account_id == account_ibkr_id(account))
    {
        let external_id = format!("{TRADE_ID_PREFIX}{}", line.trade.trade_id);
        if !known.insert(external_id.clone()) {
            continue;
        }
        let Some(row) = trade_row(account.id, line, external_id) else {
            tracing::warn!(
                "IBKR: skipping trade {} of account {}: its amounts overflow",
                line.trade.trade_id,
                account.id
            );
            continue;
        };
        transactions::insert(&mut *conn, &row, now).await?;
        inserted += 1;
    }
    tracing::info!(
        "IBKR: {inserted} new and {deleted} cancelled trade(s) for account {}",
        account.id
    );
    Ok(inserted + deleted > 0)
}

/// The IBKR account id behind `ibkr_<accountId>`.
fn account_ibkr_id(account: &Account) -> &str {
    account
        .external_account_id
        .as_deref()
        .and_then(|id| id.strip_prefix("ibkr_"))
        .unwrap_or_default()
}

/// Whether `value` fits PostgreSQL NUMERIC(20, 8) (rounding ties away from zero at 8 places,
/// as PostgreSQL does before checking the 12 integer digits).
fn fits_transaction_numeric(value: Decimal) -> bool {
    value.round_dp_with_strategy(8, HALF_UP).abs() < TRANSACTION_NUMERIC_LIMIT
}

/// The ledger row of a trade, in EUR through fxRateToBase (the base currency is EUR); without a
/// rate a non-EUR trade stays in its own currency, which the valuation converts.
fn trade_row(account_id: i64, line: &TradeLine, external_id: String) -> Option<NewTransaction> {
    let trade = &line.trade;
    let native = trade
        .currency
        .as_deref()
        .filter(|c| !c.eq_ignore_ascii_case("EUR"));
    let (rate, currency) = match (trade.fx_rate_to_base, native) {
        (Some(rate), _) => (rate, "EUR".to_owned()),
        (None, Some(currency)) => (Decimal::ONE, currency.to_uppercase()),
        (None, None) => (Decimal::ONE, "EUR".to_owned()),
    };
    // Checked: a malformed row (absurd price or rate) is skipped, never a panic of the import.
    let price = match trade.trade_price {
        Some(price) => Some(price.checked_mul(rate)?),
        None => None,
    };
    // The commission can be charged in another currency than the trade's; netCash, in the
    // trade currency, then leaves it out.
    let same_currency = |c: &str| {
        trade
            .currency
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case(c))
    };
    let (fees, fees_outside_cash) = match (trade.commission, trade.commission_currency.as_deref()) {
        (None, _) => (None, Decimal::ZERO),
        (Some(c), None) => (Some(c.checked_mul(rate)?), Decimal::ZERO),
        (Some(c), Some(cur)) if same_currency(cur) => (Some(c.checked_mul(rate)?), Decimal::ZERO),
        // netCash leaves out a EUR commission only when it is in another currency.
        (Some(c), Some(cur)) if cur.eq_ignore_ascii_case("EUR") && currency == "EUR" => (
            Some(c),
            if trade.currency.is_some() {
                c
            } else {
                Decimal::ZERO
            },
        ),
        (Some(_), Some(_)) => (None, Decimal::ZERO),
    };
    let amount = match trade.net_cash {
        Some(cash) => cash.checked_mul(rate)?.checked_sub(fees_outside_cash)?,
        None => {
            let gross = match price {
                Some(price) => price.checked_mul(trade.quantity)?,
                None => Decimal::ZERO,
            };
            let fees = fees.unwrap_or_default();
            if trade.is_buy {
                -gross.checked_add(fees)?
            } else {
                gross.checked_sub(fees)?
            }
        }
    };
    // The rebuild multiplies the stored quantity by the price and by every day's quote: refuse a
    // row whose products would not fit, so a malformed one cannot stop the replay later.
    if let Some(price) = price {
        price
            .checked_mul(trade.quantity)?
            .checked_add(fees.unwrap_or_default())?;
    }
    // PostgreSQL transaction.{amount,quantity,price_per_unit,fees} are NUMERIC(20, 8): skip a
    // malformed row that would overflow any column instead of aborting the whole import.
    if !fits_transaction_numeric(trade.quantity)
        || !fits_transaction_numeric(amount)
        || price.is_some_and(|price| !fits_transaction_numeric(price))
        || fees.is_some_and(|fees| !fits_transaction_numeric(fees))
    {
        return None;
    }
    let side = if trade.is_buy { "Buy" } else { "Sell" };
    let description = format!("{side} {} {}", trade.quantity.normalize(), line.ticker);
    let mut row = NewTransaction::new(
        account_id,
        trade.trade_date,
        clip(&description, MAX_DESCRIPTION_LEN),
        amount,
    );
    row.external_id = Some(external_id);
    row.is_manual = false;
    row.budget_neutral = true;
    row.native_currency = currency;
    row.tx_type = Some(if trade.is_buy {
        TransactionType::Buy
    } else {
        TransactionType::Sell
    });
    row.ticker = Some(line.ticker.clone());
    row.name.clone_from(&line.name);
    row.quantity = Some(trade.quantity);
    row.price_per_unit = price;
    row.fees = fees;
    Some(row)
}

/// The cost basis is converted with fxRateToBase into the account's IBKR base currency, so it
/// is right only for a EUR-based account; a statement without AccountInformation assumes EUR.
fn require_eur_base_currency(data: &IbkrAccountData) -> AppResult<()> {
    match data.base_currency.as_deref() {
        None => {
            tracing::warn!(
                "IBKR: account {} statement has no AccountInformation/baseCurrency; assuming EUR",
                masked_account(&data.account_id)
            );
            Ok(())
        }
        Some(currency) if currency.eq_ignore_ascii_case("EUR") => Ok(()),
        Some(currency) => Err(sync_error(format!(
            "IBKR account base currency is {currency}; Picsou currently supports EUR-based \
             accounts — change the base currency in IBKR Account Settings, or reconnect after \
             conversion support lands."
        ))),
    }
}

/// Non-zero, summary-level (LOT rows duplicate it), not cash, an allowlisted (or absent) asset
/// category, and an ISIN or symbol to name it by.
fn is_reportable(position: &IbkrPosition) -> bool {
    if position.position.is_none_or(|q| q.is_zero()) {
        return false;
    }
    if position
        .level_of_detail
        .as_deref()
        .is_some_and(|level| level.eq_ignore_ascii_case("LOT"))
    {
        return false;
    }
    if let Some(category) = position.asset_category.as_deref() {
        if category.eq_ignore_ascii_case("CASH") {
            return false;
        }
        if !REPORTABLE_ASSET_CATEGORIES.contains(&category.to_uppercase().as_str()) {
            tracing::warn!(
                "IBKR: skipping unsupported assetCategory '{category}' for symbol '{}'",
                position.symbol.as_deref().unwrap_or("null")
            );
            return false;
        }
    }
    let present = |value: &Option<String>| value.as_deref().is_some_and(|v| !java_is_blank(v));
    present(&position.isin) || present(&position.symbol)
}

/// A ticker and display name, possibly absent.
struct Resolved {
    ticker: Option<String>,
    name: Option<String>,
}

/// The ticker and name of each position of the account, None for one that is not reportable.
async fn resolve_tickers(state: &AppState, data: &IbkrAccountData) -> Vec<Option<Resolved>> {
    let mut resolved = Vec::with_capacity(data.positions.len());
    for position in &data.positions {
        resolved.push(if is_reportable(position) {
            Some(resolve_ticker(state, position).await)
        } else {
            None
        });
    }
    resolved
}

/// Prefers the ISIN (so the holding prices); falls back to the IBKR symbol and description when
/// there is no usable ISIN or OpenFIGI only echoes it back.
async fn resolve_ticker(state: &AppState, position: &IbkrPosition) -> Resolved {
    let security = Security {
        isin: position.isin.as_deref(),
        symbol: position.symbol.as_deref(),
        description: position.description.as_deref(),
    };
    resolve_security(state, &security).await
}

/// What names a security, on a position or a trade.
struct Security<'a> {
    isin: Option<&'a str>,
    symbol: Option<&'a str>,
    description: Option<&'a str>,
}

async fn resolve_security(state: &AppState, security: &Security<'_>) -> Resolved {
    match security.isin.filter(|isin| is_isin(isin)) {
        Some(isin) => {
            let result = state.sync.ibkr.isin_resolver.resolve(isin).await;
            fall_back_to_symbol(security, result)
        }
        None => Resolved {
            ticker: security.symbol.map(str::to_owned),
            name: security.description.map(str::to_owned),
        },
    }
}

fn fall_back_to_symbol(security: &Security<'_>, result: TickerResult) -> Resolved {
    if !is_isin(&result.ticker) {
        return Resolved {
            ticker: Some(result.ticker),
            name: result.name,
        };
    }
    Resolved {
        ticker: security.symbol.map(str::to_owned).or(Some(result.ticker)),
        name: result
            .name
            .or_else(|| security.description.map(str::to_owned)),
    }
}

/// A per-unit amount in the account base currency; None when unknown, including a non-EUR
/// position without fxRateToBase (taking 1 would store a USD price as EUR).
fn in_base_currency(
    position: &IbkrPosition,
    amount: Option<Decimal>,
) -> AppResult<Option<Decimal>> {
    let Some(amount) = amount else {
        return Ok(None);
    };
    let rate = match position.fx_rate_to_base {
        Some(rate) => rate,
        None => match position.currency.as_deref() {
            Some(currency) if !currency.eq_ignore_ascii_case("EUR") => {
                tracing::warn!(
                    "IBKR: position {} is in {currency} but the statement has no fxRateToBase; \
                     enable the 'FX Rate to Base' column on the Flex Query; storing cost basis as \
                     unknown",
                    position.symbol.as_deref().unwrap_or("null")
                );
                return Ok(None);
            }
            _ => Decimal::ONE,
        },
    };
    amount
        .checked_mul(rate)
        .map(Some)
        .ok_or_else(|| AppError::internal("IBKR amount overflows a decimal"))
}

/// The first max UTF-16 units, as String.substring.
fn clip(value: &str, max: usize) -> String {
    let mut units = 0;
    for (index, c) in value.char_indices() {
        units += c.len_utf16();
        if units > max {
            return value[..index].to_owned();
        }
    }
    value.to_owned()
}

/// Only the last four characters: "••••••3F29".
fn mask_token(token: &str) -> String {
    let units: Vec<u16> = token.encode_utf16().collect();
    if units.len() <= 4 {
        return "••••".to_owned();
    }
    format!(
        "••••••{}",
        String::from_utf16_lossy(&units[units.len() - 4..])
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().expect("decimal")
    }

    fn position(isin: Option<&str>, symbol: &str, category: Option<&str>) -> IbkrPosition {
        IbkrPosition {
            account_id: Some("U1".into()),
            isin: isin.map(str::to_owned),
            symbol: Some(symbol.to_owned()),
            description: Some(format!("{symbol} INC")),
            currency: Some("USD".into()),
            asset_category: category.map(str::to_owned),
            level_of_detail: Some("SUMMARY".into()),
            position: Some(d("10")),
            mark_price: Some(d("200")),
            cost_basis_price: Some(d("150")),
            fx_rate_to_base: Some(d("0.92")),
        }
    }

    #[test]
    fn keeps_only_summary_rows_of_priceable_categories() {
        assert!(is_reportable(&position(None, "AAPL", Some("STK"))));
        assert!(is_reportable(&position(None, "AAPL", Some("fund"))));
        assert!(is_reportable(&position(None, "AAPL", None)));
        for category in ["OPT", "FUT", "FOP", "CFD", "WAR", "CASH"] {
            assert!(
                !is_reportable(&position(None, "X", Some(category))),
                "{category}"
            );
        }
        let mut lot = position(None, "AAPL", Some("STK"));
        lot.level_of_detail = Some("lot".into());
        assert!(!is_reportable(&lot));
        let mut flat = position(None, "AAPL", Some("STK"));
        flat.position = Some(d("0"));
        assert!(!is_reportable(&flat));
        let mut nameless = position(None, " ", Some("STK"));
        nameless.symbol = None;
        assert!(!is_reportable(&nameless));
    }

    #[test]
    fn an_openfigi_hit_wins_and_a_miss_falls_back_to_the_symbol() {
        let p = position(Some("US0378331005"), "AAPL", Some("STK"));
        let security = Security {
            isin: p.isin.as_deref(),
            symbol: p.symbol.as_deref(),
            description: p.description.as_deref(),
        };
        let hit = fall_back_to_symbol(
            &security,
            TickerResult {
                ticker: "AAPL".into(),
                name: Some("Apple".into()),
            },
        );
        assert_eq!(hit.ticker.as_deref(), Some("AAPL"));
        assert_eq!(hit.name.as_deref(), Some("Apple"));
        let miss = fall_back_to_symbol(
            &security,
            TickerResult {
                ticker: "US0378331005".into(),
                name: None,
            },
        );
        assert_eq!(miss.ticker.as_deref(), Some("AAPL"));
        assert_eq!(miss.name.as_deref(), Some("AAPL INC"));
    }

    #[test]
    fn converts_to_the_base_currency_only_with_a_known_rate() {
        let p = position(None, "AAPL", Some("STK"));
        assert_eq!(
            in_base_currency(&p, Some(d("150"))).unwrap(),
            Some(d("138.00"))
        );
        let mut no_rate = p.clone();
        no_rate.fx_rate_to_base = None;
        assert_eq!(in_base_currency(&no_rate, Some(d("40"))).unwrap(), None);
        no_rate.currency = Some("eur".into());
        assert_eq!(
            in_base_currency(&no_rate, Some(d("40"))).unwrap(),
            Some(d("40"))
        );
        no_rate.currency = None;
        assert_eq!(
            in_base_currency(&no_rate, Some(d("40"))).unwrap(),
            Some(d("40"))
        );
    }

    fn trade(currency: &str, rate: Option<&str>, commission_currency: Option<&str>) -> TradeLine {
        TradeLine {
            trade: IbkrTrade {
                trade_id: "1".into(),
                account_id: "U1".into(),
                trade_date: NaiveDate::from_ymd_opt(2025, 3, 3).unwrap(),
                is_buy: true,
                isin: None,
                symbol: Some("AAPL".into()),
                description: None,
                currency: Some(currency.into()),
                asset_category: Some("STK".into()),
                quantity: d("2"),
                trade_price: Some(d("150")),
                commission: Some(d("1")),
                commission_currency: commission_currency.map(str::to_owned),
                net_cash: None,
                fx_rate_to_base: rate.map(d),
            },
            ticker: "AAPL".into(),
            name: None,
        }
    }

    #[test]
    fn a_trade_is_stored_in_eur_with_its_commission_in_the_right_currency() {
        let row = trade_row(
            7,
            &trade("USD", Some("0.9"), Some("USD")),
            "ibkr_trade_1".into(),
        )
        .unwrap();
        assert_eq!(row.native_currency, "EUR");
        assert_eq!(row.price_per_unit, Some(d("135")));
        assert_eq!(row.fees, Some(d("0.9")));
        // No netCash: the gross plus the commission leaves the account.
        assert_eq!(row.amount, d("-270.9"));
        assert_eq!(row.tx_type, Some(TransactionType::Buy));
        assert!(row.budget_neutral && !row.is_manual);
        // A commission charged in EUR is kept as it is; in a third currency it is unknown.
        let mut eur_fee = trade("USD", Some("0.9"), Some("EUR"));
        eur_fee.trade.net_cash = Some(d("-300"));
        let eur_fee = trade_row(7, &eur_fee, "x".into()).unwrap();
        assert_eq!(eur_fee.fees, Some(d("1")));
        // netCash leaves out a commission charged in another currency.
        assert_eq!(eur_fee.amount, d("-271"));
        // Without a trade currency netCash is taken as EUR, commission included.
        let mut bare = trade("EUR", Some("1"), Some("EUR"));
        bare.trade.currency = None;
        bare.trade.net_cash = Some(d("-642"));
        assert_eq!(trade_row(7, &bare, "x".into()).unwrap().amount, d("-642"));
        let lower = trade_row(7, &trade("usd", Some("0.9"), Some("USD")), "x".into()).unwrap();
        assert_eq!(lower.fees, Some(d("0.9")));
        let other = trade_row(7, &trade("USD", Some("0.9"), Some("GBP")), "x".into()).unwrap();
        assert_eq!(other.fees, None);
    }

    #[test]
    fn a_trade_without_category_is_not_reported() {
        let mut line = trade("USD", Some("0.9"), None);
        assert!(is_reportable_trade(&line.trade));
        line.trade.asset_category = None;
        line.trade.symbol = Some("EUR.USD".into());
        assert!(!is_reportable_trade(&line.trade));
        line.trade.asset_category = Some("CASH".into());
        assert!(!is_reportable_trade(&line.trade));
    }

    #[test]
    fn a_trade_whose_amounts_overflow_is_skipped() {
        let mut absurd = trade("USD", Some("2"), None);
        absurd.trade.trade_price = Some(Decimal::MAX);
        assert!(trade_row(7, &absurd, "x".into()).is_none());
        // With netCash set, the gross is not computed: quantity × price is still checked.
        let mut product = trade("EUR", Some("1"), None);
        product.trade.net_cash = Some(d("-1"));
        product.trade.trade_price = Some(Decimal::MAX / d("2"));
        product.trade.quantity = d("4");
        assert!(trade_row(7, &product, "x".into()).is_none());
        assert_eq!(TRANSACTION_NUMERIC_LIMIT, d("1000000000000"));
        let mut huge_qty = trade("EUR", Some("1"), None);
        huge_qty.trade.quantity = TRANSACTION_NUMERIC_LIMIT;
        huge_qty.trade.trade_price = Some(Decimal::ONE);
        huge_qty.trade.net_cash = Some(d("-1"));
        assert!(trade_row(7, &huge_qty, "x".into()).is_none());

        let mut huge_price = trade("EUR", Some("1"), None);
        huge_price.trade.quantity = Decimal::ONE;
        huge_price.trade.trade_price = Some(TRANSACTION_NUMERIC_LIMIT);
        huge_price.trade.net_cash = Some(d("-1"));
        assert!(trade_row(7, &huge_price, "x".into()).is_none());

        let mut huge_fees = trade("EUR", Some("1"), Some("EUR"));
        huge_fees.trade.quantity = Decimal::ONE;
        huge_fees.trade.trade_price = Some(Decimal::ONE);
        huge_fees.trade.commission = Some(TRANSACTION_NUMERIC_LIMIT);
        huge_fees.trade.net_cash = Some(d("-1"));
        assert!(trade_row(7, &huge_fees, "x".into()).is_none());

        let mut huge_amount = trade("EUR", Some("1"), None);
        huge_amount.trade.quantity = Decimal::ONE;
        huge_amount.trade.trade_price = Some(Decimal::ONE);
        huge_amount.trade.net_cash = Some(-TRANSACTION_NUMERIC_LIMIT);
        assert!(trade_row(7, &huge_amount, "x".into()).is_none());

        // Rounding to 8 places turns 999_999_999_999.999999995 into 10^12 on PostgreSQL.
        let mut rounds_over = trade("EUR", Some("1"), None);
        rounds_over.trade.quantity = d("999999999999.999999995");
        rounds_over.trade.trade_price = Some(Decimal::ONE);
        rounds_over.trade.net_cash = Some(d("-1"));
        assert!(trade_row(7, &rounds_over, "x".into()).is_none());

        let mut max_fitting = trade("EUR", Some("1"), None);
        max_fitting.trade.quantity = d("999999999999.99999999");
        max_fitting.trade.trade_price = Some(Decimal::ONE);
        max_fitting.trade.net_cash = Some(d("-1"));
        assert!(trade_row(7, &max_fitting, "x".into()).is_some());
    }

    #[test]
    fn a_trade_without_rate_stays_in_its_own_currency() {
        let row = trade_row(7, &trade("usd", None, None), "x".into()).unwrap();
        assert_eq!(row.native_currency, "USD");
        assert_eq!(row.price_per_unit, Some(d("150")));
        assert_eq!(row.amount, d("-301"));
        let eur = trade_row(7, &trade("EUR", None, None), "x".into()).unwrap();
        assert_eq!(eur.native_currency, "EUR");
    }

    #[test]
    fn masks_and_clips_like_java() {
        assert_eq!(mask_token("abcd"), "••••");
        assert_eq!(mask_token("123456783F29"), "••••••3F29");
        assert_eq!(clip("abcdef", 4), "abcd");
        assert_eq!(clip("ab😀cd", 3), "ab");
        assert_eq!(clip("abc", 4), "abc");
    }
}
