//! SaxoSyncService and SaxoAdapter: the `/accounts` call, the strict validation of a portfolio
//! snapshot (all or nothing) and its write over the member's accounts.
//!
//! The sidecar reads the figures SaxoInvestor itself shows, through the Saxo OpenAPI: every line
//! comes valued by Saxo in EUR and the balance is cash plus those values, checked here again. The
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
use crate::ledger::members;
use crate::ledger::model::{AccountType, HoldingDraft};
use crate::ledger::providers::SAXO as PROVIDER;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::sync_values::{clean, limit, money_close, sum_complete, weighted_average};

const BANK: SidecarBank = SidecarBank::Saxo;
/// The sidecar opens the platform and reads each account's balance and positions in turn.
const PORTFOLIO_TIMEOUT: Duration = Duration::from_secs(150);
/// Prefix of every account's external id: `saxo_<AccountKey>`.
pub const EXTERNAL_ID_PREFIX: &str = "saxo_";
/// account_holding.ticker is VARCHAR(100); the sidecar sends at most 30 characters.
const MAX_TICKER_LENGTH: usize = 30;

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
        let fetched: Vec<Option<AccountData>> = client(state)
            .post_for_list(
                "/accounts",
                &json!({ "sessionState": job.plain_state }),
                PORTFOLIO_TIMEOUT,
                "Could not fetch the Saxo portfolio",
                SidecarErrorCode::PortfolioIncomplete,
                "Saxo returned no complete portfolio accounts",
            )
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
    template()
        .resync_reporting(member_id, "saxo", get_status(state, member_id), || async {
            queue_sync(state, member_id).await.map(|_| ())
        })
        .await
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
        let (Some(balance_eur), Some(cash_balance), Some(raw_positions)) =
            (account.balance_eur, account.cash_balance, account.positions)
        else {
            return Err(invalid("Saxo returned incomplete account values"));
        };
        let positions = prepare_positions(raw_positions)?;
        let position_value: Decimal = positions.iter().map(|p| p.current_value_eur).sum();
        if !money_close(position_value, balance_eur - cash_balance) {
            return Err(incomplete("Saxo returned an incomplete portfolio"));
        }
        prepared.push(PreparedAccount {
            external_id,
            name: limit(account.name.as_deref(), 100, "Saxo"),
            account_type,
            balance_eur,
            cash_balance,
            invested_amount_eur: invested_amount(balance_eur, cash_balance, &positions),
            positions,
        });
    }
    Ok(prepared)
}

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
        };
        match positions.iter_mut().find(|p| p.ticker == ticker) {
            Some(existing) => *existing = merge(existing, resolved),
            None => positions.push(resolved),
        }
    }
    positions.retain(|p| !p.quantity.is_zero());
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
        let cost_basis = match (position.average_buy_in_eur, position.pnl_eur) {
            (Some(average), _) => average * position.quantity,
            (None, Some(pnl)) => position.current_value_eur - pnl,
            (None, None) => return balance_eur,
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
            average_buy_in: p.average_buy_in_eur,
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
            "balanceEur": "2090.75", "cashBalance": "250.50", "positions": positions,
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
    fn a_balance_that_does_not_add_up_is_an_incomplete_portfolio() {
        let Err(failure) = prepare_accounts(vec![Some(account(json!([line(
            "AAPL", "10", "1000", "138"
        )])))]) else {
            panic!("refused");
        };
        assert_eq!(failure.code.as_deref(), Some("PORTFOLIO_INCOMPLETE"));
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
