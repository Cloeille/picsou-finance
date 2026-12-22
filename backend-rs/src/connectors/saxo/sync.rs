//! SaxoSyncService and SaxoAdapter: the `/accounts` call, the strict validation of a portfolio
//! snapshot (all or nothing) and its write over the member's accounts.
//!
//! The sidecar reads the figures SaxoInvestor itself shows, through the Saxo OpenAPI: every line
//! comes valued by Saxo in EUR and the balance is cash plus those values. The lines are reconciled
//! here with Saxo's own total of them (`NonMarginPositionsValue` from `/balances`, sent as
//! `providerPositionsValueEur`), so a line the sidecar dropped or misread fails the snapshot. The
//! OpenAPI gives no ISIN, so lines are keyed by the Saxo symbol in Yahoo form.

use std::collections::HashSet;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::connectors::sidecar::portfolio::{self, PortfolioAccount};
use crate::connectors::sidecar::template::error;
use crate::connectors::sidecar::{
    JobResult, SessionStatusResponse, SidecarClient, SidecarSession, SyncError, SyncJob,
    SyncStrategy, SyncTemplate,
};
use crate::db::DbHandle;
use crate::error::{AppError, AppResult};
use crate::ledger::decimal::{HALF_UP, divide};
use crate::ledger::members;
use crate::ledger::model::{AccountType, HoldingDraft};
use crate::ledger::providers::SAXO as PROVIDER;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::sync_values::{
    UNIT_PRICE_SCALE, clean, limit, money_close, sum_complete, weighted_average,
};

const BANK: SidecarBank = SidecarBank::Saxo;
/// The sidecar opens the platform and reads each account's balance and positions in turn.
const PORTFOLIO_TIMEOUT: Duration = Duration::from_secs(150);
/// Prefix of every account's external id: `saxo_<AccountKey>`.
pub const EXTERNAL_ID_PREFIX: &str = "saxo_";
/// account_holding.ticker is VARCHAR(100); the sidecar sends at most 30 characters.
const MAX_TICKER_LENGTH: usize = 30;
/// What lots that cancel out may leave, as a share of their gross value: a long and a short one
/// can be priced a spread apart.
const SPREAD_TOLERANCE: Decimal = Decimal::from_parts(1, 0, 0, false, 2);

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Position {
    symbol: Option<String>,
    label: Option<String>,
    quantity: Option<Decimal>,
    buying_price_eur: Option<Decimal>,
    current_price: Option<Decimal>,
    current_value_eur: Option<Decimal>,
    pnl_eur: Option<Decimal>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountData {
    external_id: Option<String>,
    name: Option<String>,
    #[serde(rename = "type")]
    account_type: Option<AccountType>,
    balance_eur: Option<Decimal>,
    cash_balance: Option<Decimal>,
    provider_positions_value_eur: Option<Decimal>,
    positions: Option<Vec<Option<Position>>>,
    #[serde(default)]
    snapshot_complete: bool,
}

pub struct PreparedAccount {
    external_id: String,
    name: String,
    account_type: AccountType,
    balance_eur: Decimal,
    cash_balance: Decimal,
    invested_amount_eur: Decimal,
    positions: Vec<PreparedPosition>,
}

#[derive(Debug, Clone, PartialEq)]
struct PreparedPosition {
    ticker: String,
    name: String,
    quantity: Decimal,
    average_buy_in_eur: Option<Decimal>,
    current_price_eur: Option<Decimal>,
    current_value_eur: Decimal,
    pnl_eur: Option<Decimal>,
    /// What the line cost, summed over its lots; None as soon as one lot's cost is unknown.
    cost_basis_eur: Option<Decimal>,
    /// The absolute values of its lots, summed.
    gross_value_eur: Decimal,
}

impl PreparedPosition {
    /// Whether its lots cancel out and yet leave a value that would vanish with the line.
    fn is_squared_with_a_value_left(&self) -> bool {
        self.quantity.is_zero()
            && !money_close(self.current_value_eur, Decimal::ZERO)
            && self.current_value_eur.abs() > self.gross_value_eur * SPREAD_TOLERANCE
    }

    /// Saxo's own average, else the one the line's cost gives: without it, a cost known only
    /// through the P&L would be lost once written, the holding keeping a unit price alone.
    fn average_buy_in(&self) -> Option<Decimal> {
        self.average_buy_in_eur.or_else(|| {
            self.cost_basis_eur
                .map(|cost| divide(cost, self.quantity, UNIT_PRICE_SCALE, HALF_UP))
        })
    }
}

pub(super) fn client(state: &AppState) -> SidecarClient {
    SidecarClient::new(state, BANK, SidecarErrorCode::AuthAttemptExpired)
}

pub(super) fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, false)
}

pub struct Strategy;

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Vec<PreparedAccount>;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Vec<PreparedAccount>> {
        // A read only: a scheduled run may try it twice after an outage.
        let fetched: Vec<Option<AccountData>> = job
            .read_snapshot(state, || async {
                client(state)
                    .post_for_list(
                        "/accounts",
                        &json!({ "sessionState": job.plain_state }),
                        PORTFOLIO_TIMEOUT,
                        "Could not fetch the Saxo portfolio",
                        SidecarErrorCode::PortfolioIncomplete,
                        "Saxo returned no complete portfolio accounts",
                    )
                    .await
            })
            .await?;
        Ok(prepare_accounts(fetched)?)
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
        for data in prepared {
            write_account(state, conn, data, job.member_id, synced_at).await?;
        }
        Ok(())
    }

    fn describe(&self, prepared: &Vec<PreparedAccount>) -> String {
        format!("accounts={}", prepared.len())
    }
}

pub async fn queue_sync(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(SessionStatusResponse::of(
        &template().queue(state, member_id, false).await?,
    ))
}

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(template()
        .find(state, member_id)
        .await?
        .map_or_else(SessionStatusResponse::inactive, |s| {
            SessionStatusResponse::of(&s)
        }))
}

pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    template().recover_interrupted(state).await
}

/// The daily scheduler's entry.
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template().resync_reporting(state, member_id).await
}

fn invalid(message: &str) -> SyncError {
    error(SidecarErrorCode::InvalidData, message)
}

fn incomplete(message: &str) -> SyncError {
    error(SidecarErrorCode::PortfolioIncomplete, message)
}

fn prepare_accounts(fetched: Vec<Option<AccountData>>) -> Result<Vec<PreparedAccount>, SyncError> {
    if fetched.is_empty() {
        return Err(incomplete("Saxo returned no complete portfolio accounts"));
    }
    let mut external_ids = HashSet::new();
    let mut prepared = Vec::with_capacity(fetched.len());
    for account in fetched {
        let Some(account) = account.filter(|a| a.snapshot_complete) else {
            return Err(incomplete("Saxo returned an incomplete portfolio"));
        };
        let external_id = external_id(account.external_id.as_deref())?;
        if !external_ids.insert(external_id.clone()) {
            return Err(invalid("Saxo returned duplicate accounts"));
        }
        let account_type = match account.account_type {
            Some(t @ (AccountType::Pea | AccountType::CompteTitres)) => t,
            _ => return Err(invalid("Saxo returned an unsupported account type")),
        };
        let (Some(balance_eur), Some(cash_balance), Some(provider_positions), Some(raw_positions)) = (
            account.balance_eur,
            account.cash_balance,
            account.provider_positions_value_eur,
            account.positions,
        ) else {
            return Err(invalid("Saxo returned incomplete account values"));
        };
        let mut positions = prepare_positions(raw_positions)?;
        let position_value: Decimal = positions.iter().map(|p| p.current_value_eur).sum();
        // Saxo's own total of the lines: one dropped or misread on the way shows here.
        if !money_close(position_value, provider_positions) {
            return Err(incomplete("Saxo returned an incomplete portfolio"));
        }
        if !money_close(cash_balance + position_value, balance_eur) {
            return Err(invalid("Saxo returned a balance that does not add up"));
        }
        // Ticker by ticker: two of them could hide each other's, and the other lines have no say.
        if positions
            .iter()
            .any(PreparedPosition::is_squared_with_a_value_left)
        {
            return Err(incomplete("Saxo returned an incomplete portfolio"));
        }
        // Before the squared lines go: what they cost is still in the cash they left.
        let invested_amount_eur = invested_amount(balance_eur, cash_balance, &positions);
        positions.retain(|p| !p.quantity.is_zero());
        prepared.push(PreparedAccount {
            external_id,
            name: limit(account.name.as_deref(), 100, "Saxo"),
            account_type,
            balance_eur,
            cash_balance,
            invested_amount_eur,
            positions,
        });
    }
    Ok(prepared)
}

/// One line per ticker, a ticker whose lots cancel out (a long and a short one Saxo has not netted
/// yet) included, with a zero quantity.
fn prepare_positions(raw: Vec<Option<Position>>) -> Result<Vec<PreparedPosition>, SyncError> {
    let mut positions: Vec<PreparedPosition> = Vec::new();
    for position in raw {
        let Some((position, quantity, current_value_eur)) = position.and_then(|p| {
            let (quantity, value) = (p.quantity?, p.current_value_eur?);
            Some((p, quantity, value))
        }) else {
            return Err(invalid("Saxo returned an incomplete position"));
        };
        if quantity.is_zero() {
            continue;
        }
        let ticker = clean(position.symbol.as_deref())
            .filter(|t| t.encode_utf16().count() <= MAX_TICKER_LENGTH)
            .ok_or_else(|| invalid("Saxo returned an invalid instrument identifier"))?;
        let resolved = PreparedPosition {
            name: limit(position.label.as_deref(), 100, &ticker),
            ticker: ticker.clone(),
            quantity,
            average_buy_in_eur: position.buying_price_eur,
            current_price_eur: position.current_price,
            current_value_eur,
            pnl_eur: position.pnl_eur,
            cost_basis_eur: lot_cost(
                position.buying_price_eur,
                quantity,
                current_value_eur,
                position.pnl_eur,
            ),
            gross_value_eur: current_value_eur.abs(),
        };
        match positions.iter_mut().find(|p| p.ticker == ticker) {
            Some(existing) => *existing = merge(existing, resolved),
            None => positions.push(resolved),
        }
    }
    Ok(positions)
}

/// Two lots of one instrument: summed quantity, value and P&L, weighted unit figures.
fn merge(left: &PreparedPosition, right: PreparedPosition) -> PreparedPosition {
    let quantity = left.quantity + right.quantity;
    PreparedPosition {
        ticker: left.ticker.clone(),
        name: right.name,
        quantity,
        average_buy_in_eur: weighted_average(
            left.average_buy_in_eur,
            left.quantity,
            right.average_buy_in_eur,
            right.quantity,
            quantity,
        ),
        current_price_eur: weighted_average(
            left.current_price_eur,
            left.quantity,
            right.current_price_eur,
            right.quantity,
            quantity,
        ),
        current_value_eur: left.current_value_eur + right.current_value_eur,
        pnl_eur: sum_complete(left.pnl_eur, right.pnl_eur),
        // Each lot's own cost, so a lot known only through its P&L still counts once merged.
        cost_basis_eur: sum_complete(left.cost_basis_eur, right.cost_basis_eur),
        gross_value_eur: left.gross_value_eur + right.gross_value_eur,
    }
}

/// One lot's cost: its average price times its quantity, else its value less its P&L.
fn lot_cost(
    average_buy_in_eur: Option<Decimal>,
    quantity: Decimal,
    current_value_eur: Decimal,
    pnl_eur: Option<Decimal>,
) -> Option<Decimal> {
    match (average_buy_in_eur, pnl_eur) {
        (Some(average), _) => Some(average * quantity),
        (None, Some(pnl)) => Some(current_value_eur - pnl),
        (None, None) => None,
    }
}

/// Cash plus each line's cost basis; the balance itself as soon as one line has none.
fn invested_amount(
    balance_eur: Decimal,
    cash_balance: Decimal,
    positions: &[PreparedPosition],
) -> Decimal {
    let mut invested = cash_balance;
    for position in positions {
        let Some(cost_basis) = position.cost_basis_eur else {
            return balance_eur;
        };
        invested += cost_basis;
    }
    invested
}

async fn write_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    data: &PreparedAccount,
    member_id: i64,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    let drafts: Vec<HoldingDraft> = data
        .positions
        .iter()
        .map(|p| HoldingDraft {
            ticker: p.ticker.clone(),
            name: Some(p.name.clone()),
            quantity: p.quantity,
            average_buy_in: p.average_buy_in(),
            current_price: p.current_price_eur,
            quote_currency: Some("EUR".to_owned()),
            provider_value_eur: Some(p.current_value_eur),
            provider_pnl_eur: p.pnl_eur,
            provider_price_date: Some(state.clock.today()),
            last_synced_at: Some(synced_at),
            ..HoldingDraft::default()
        })
        .collect();
    let account = PortfolioAccount {
        external_id: &data.external_id,
        name: &data.name,
        account_type: data.account_type,
        provider: PROVIDER,
        color: if data.account_type == AccountType::Pea {
            "#10b981"
        } else {
            "#1f3a93"
        },
        balance_eur: data.balance_eur,
        cash_balance: Some(data.cash_balance),
        invested_eur: data.invested_amount_eur,
    };
    portfolio::write(state, conn, member_id, &account, &drafts, synced_at).await?;
    Ok(())
}

fn external_id(raw: Option<&str>) -> Result<String, SyncError> {
    let cleaned =
        clean(raw).ok_or_else(|| invalid("Saxo returned an invalid account identifier"))?;
    let external_id = format!("{EXTERNAL_ID_PREFIX}{cleaned}");
    if external_id.encode_utf16().count() > 100 {
        return Err(invalid("Saxo returned an invalid account identifier"));
    }
    Ok(external_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn d(value: &str) -> Decimal {
        value.parse().expect("decimal")
    }

    fn account(positions: Value) -> AccountData {
        serde_json::from_value(json!({
            "externalId": "ak-1", "name": "Saxo 9000001", "type": "COMPTE_TITRES",
            "balanceEur": "2090.75", "cashBalance": "250.50",
            "providerPositionsValueEur": "1840.25", "positions": positions,
            "snapshotComplete": true
        }))
        .expect("account")
    }

    fn line(symbol: &str, quantity: &str, value: &str, buying: &str) -> Value {
        json!({"symbol": symbol, "label": "Synthetic", "quantity": quantity, "buyingPriceEur": buying,
            "currentPrice": "1", "currentValueEur": value, "pnlEur": "10"})
    }

    #[test]
    fn a_complete_snapshot_is_prepared_and_lots_are_merged() {
        let prepared = prepare_accounts(vec![Some(account(json!([
            line("AAPL", "6", "1104.15", "138"),
            line("AAPL", "4", "736.10", "138"),
        ])))])
        .expect("prepared");
        let account = &prepared[0];
        assert_eq!(account.external_id, "saxo_ak-1");
        assert_eq!(account.positions.len(), 1);
        assert_eq!(account.positions[0].quantity, d("10"));
        assert_eq!(account.positions[0].current_value_eur, d("1840.25"));
        assert_eq!(account.positions[0].pnl_eur, Some(d("20")));
        assert_eq!(account.invested_amount_eur, d("1630.50"));
    }

    #[test]
    fn lines_short_of_saxos_own_total_are_an_incomplete_portfolio() {
        // The sidecar's balance adds up (cash + the line it sent), Saxo's total does not.
        let mut short = account(json!([line("AAPL", "10", "1000", "138")]));
        short.balance_eur = Some(d("1250.50"));
        let Err(failure) = prepare_accounts(vec![Some(short)]) else {
            panic!("refused");
        };
        assert_eq!(failure.code.as_deref(), Some("PORTFOLIO_INCOMPLETE"));
    }

    #[test]
    fn a_snapshot_without_saxos_total_or_with_a_balance_that_does_not_add_up_is_invalid() {
        let mut no_total = account(json!([line("AAPL", "10", "1840.25", "138")]));
        no_total.provider_positions_value_eur = None;
        let mut wrong_balance = account(json!([line("AAPL", "10", "1840.25", "138")]));
        wrong_balance.balance_eur = Some(d("3000"));
        for snapshot in [no_total, wrong_balance] {
            let failure = prepare_accounts(vec![Some(snapshot)])
                .err()
                .expect("refused");
            assert_eq!(failure.code.as_deref(), Some("INVALID_DATA"));
        }
    }

    #[test]
    fn a_lot_known_only_by_its_pnl_keeps_its_cost_once_merged() {
        let priced = line("AAPL", "6", "1104.15", "138");
        let by_pnl = json!({"symbol": "AAPL", "label": "Synthetic", "quantity": "4",
            "currentValueEur": "736.10", "pnlEur": "100.10"});
        let prepared =
            prepare_accounts(vec![Some(account(json!([priced, by_pnl])))]).expect("prepared");
        // 250.50 cash + 6 × 138 + (736.10 − 100.10)
        assert_eq!(prepared[0].invested_amount_eur, d("1714.50"));
    }

    #[test]
    fn partial_duplicate_or_unknown_accounts_are_refused() {
        let mut partial = account(json!([]));
        partial.snapshot_complete = false;
        let incomplete = prepare_accounts(vec![Some(partial)])
            .err()
            .expect("refused");
        assert_eq!(incomplete.code.as_deref(), Some("PORTFOLIO_INCOMPLETE"));
        let twice = vec![
            Some(account(json!([line("AAPL", "10", "1840.25", "138")]))),
            Some(account(json!([line("AAPL", "10", "1840.25", "138")]))),
        ];
        assert_eq!(
            prepare_accounts(twice)
                .err()
                .expect("refused")
                .code
                .as_deref(),
            Some("INVALID_DATA")
        );
        let mut checking = account(json!([]));
        checking.account_type = Some(AccountType::Checking);
        assert_eq!(
            prepare_accounts(vec![Some(checking)])
                .err()
                .expect("refused")
                .code
                .as_deref(),
            Some("INVALID_DATA")
        );
        assert_eq!(
            prepare_accounts(vec![])
                .err()
                .expect("refused")
                .code
                .as_deref(),
            Some("PORTFOLIO_INCOMPLETE")
        );
    }

    #[test]
    fn a_position_without_a_value_or_symbol_is_invalid() {
        let no_value = json!([{"symbol": "AAPL", "label": "x", "quantity": "1"}]);
        let no_symbol = json!([{"label": "x", "quantity": "1", "currentValueEur": "1"}]);
        for positions in [no_value, no_symbol] {
            let failure = prepare_accounts(vec![Some(account(positions))])
                .err()
                .expect("refused");
            assert_eq!(failure.code.as_deref(), Some("INVALID_DATA"));
        }
    }
}
