//! The Linxea contracts as the backend writes them: one provider-valued account per contract,
//! its supports as holdings, its past valuations as snapshots and its operations as
//! budget-neutral transactions. Everything is checked again before anything is written: the
//! sidecar's answer crosses a trust boundary.

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use regex::Regex;
use rust_decimal::Decimal;
use serde::Deserialize;

use super::super::sidecar::portfolio::{self, PortfolioAccount};
use super::super::sidecar::template::error;
use super::super::sidecar::{JobResult, SyncError};
use crate::AppState;
use crate::ledger::accounts;
use crate::ledger::decimal::HALF_UP;
use crate::ledger::model::{
    AccountType, HoldingDraft, NewTransaction, RecurringCadence, TransactionType, WealthTier,
    normalize_isin,
};
use crate::ledger::providers::{LINXEA as PROVIDER, LINXEA_FUND_CODE_PREFIX};
use crate::ledger::sidecar::SidecarErrorCode;
use crate::ledger::snapshots::{self, NewSnapshot};
use crate::ledger::sync_values::{limit, lines_close};
use crate::ledger::transactions;

const EXTERNAL_ID_PREFIX: &str = crate::ledger::model::LINXEA_EXTERNAL_ID_PREFIX;
const OPERATION_ID_PREFIX: &str = "linxea:";
const ACCOUNT_COLOR: &str = "#f97316";
/// Linxea's operation categories that put money into the contract.
const CONTRIBUTIONS: &[&str] = &["PAYMENTS", "SCHEDULED_PAYMENTS", "INCOMING_TRANSFER"];
/// Categories that move nothing in or out: switches, income and fees stay in the contract.
const INTERNAL: &[&str] = &["ARBITRATIONS", "DIVIDENDS", "FEES"];

static ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[0-9A-Za-z-]{1,40}\z").expect("valid id regex"));
static CODE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9_.-]{0,39}\z").expect("valid code regex"));

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contract {
    external_id: Option<String>,
    name: Option<String>,
    kind: Option<String>,
    balance_eur: Option<Decimal>,
    valuation_line_count: Option<usize>,
    paid_in_eur: Option<Decimal>,
    withdrawn_eur: Option<Decimal>,
    gain_eur: Option<Decimal>,
    opened_on: Option<NaiveDate>,
    recurring: Option<Recurring>,
    #[serde(default)]
    holdings: Option<Vec<Holding>>,
    #[serde(default)]
    balance_history: Option<Vec<BalancePoint>>,
    operations: Option<Vec<Operation>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Holding {
    code: Option<String>,
    isin: Option<String>,
    label: Option<String>,
    asset_class: Option<String>,
    quantity: Option<Decimal>,
    unit_price: Option<Decimal>,
    value_eur: Option<Decimal>,
    #[serde(default)]
    euro_fund: bool,
    nav_date: Option<NaiveDate>,
    average_purchase_price: Option<Decimal>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recurring {
    amount_eur: Option<Decimal>,
    frequency: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BalancePoint {
    date: Option<NaiveDate>,
    balance_eur: Option<Decimal>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Operation {
    external_id: Option<String>,
    date: Option<NaiveDate>,
    amount_eur: Option<Decimal>,
    category: Option<String>,
    label: Option<String>,
}

pub struct Prepared {
    pub contracts: Vec<PreparedContract>,
}

pub struct PreparedContract {
    external_id: String,
    name: String,
    account_type: AccountType,
    balance_eur: Decimal,
    invested_eur: Decimal,
    paid_in_eur: Option<Decimal>,
    opened_on: Option<NaiveDate>,
    scheduled_payment: Option<(Decimal, RecurringCadence)>,
    holdings: Vec<PreparedHolding>,
    history: Vec<HistoryPoint>,
    operations: Option<Vec<PreparedOperation>>,
}

struct PreparedHolding {
    ticker: String,
    isin: Option<String>,
    name: String,
    quantity: Decimal,
    unit_price: Decimal,
    value_eur: Decimal,
    nav_date: Option<NaiveDate>,
    average_buy_in: Option<Decimal>,
    tier: Option<WealthTier>,
}

#[derive(Clone)]
struct PreparedOperation {
    external_id: String,
    date: NaiveDate,
    amount: Decimal,
    category: String,
    description: String,
}

fn invalid(what: &str) -> SyncError {
    error(
        SidecarErrorCode::InvalidData,
        format!("Linxea returned {what}"),
    )
}

/// Refuses an answer that cannot be written as it is, before anything is.
pub fn prepare(contracts: Option<Vec<Contract>>) -> Result<Prepared, SyncError> {
    let contracts = contracts.ok_or_else(|| invalid("no contract list"))?;
    let mut seen = HashSet::new();
    let prepared = contracts
        .into_iter()
        .map(|c| {
            let prepared = prepare_contract(c)?;
            if !seen.insert(prepared.external_id.clone()) {
                return Err(invalid("the same contract twice"));
            }
            Ok(prepared)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Prepared {
        contracts: prepared,
    })
}

fn prepare_contract(c: Contract) -> Result<PreparedContract, SyncError> {
    let id = c
        .external_id
        .filter(|id| ID_RE.is_match(id))
        .ok_or_else(|| invalid("a contract without a usable id"))?;
    let account_type = match c.kind.as_deref() {
        Some("ASSURANCE_VIE") => AccountType::AssuranceVie,
        Some("PER") => AccountType::Per,
        _ => return Err(invalid("a contract of an unknown kind")),
    };
    let balance = c
        .balance_eur
        .filter(|b| !b.is_sign_negative())
        .ok_or_else(|| invalid("a contract without a balance"))?;
    let lines = c
        .valuation_line_count
        .ok_or_else(|| invalid("a contract without its line count"))?;
    let holdings = c
        .holdings
        .ok_or_else(|| invalid("a contract without holdings"))?
        .into_iter()
        .map(prepare_holding)
        .collect::<Result<Vec<_>, _>>()?;
    let mut tickers = HashSet::new();
    if holdings.iter().any(|h| !tickers.insert(h.ticker.clone()))
        || lines < holdings.len()
        || (holdings.is_empty() && lines > 0)
    {
        return Err(invalid("repeated or uncounted supports"));
    }
    let total = holdings
        .iter()
        .try_fold(Decimal::ZERO, |sum, h| sum.checked_add(h.value_eur))
        .ok_or_else(|| invalid("supports that overflow"))?;
    if !lines_close(total, balance, i32::try_from(lines).unwrap_or(i32::MAX)) {
        return Err(error(
            SidecarErrorCode::PortfolioIncomplete,
            "Linxea supports do not add up to the contract",
        ));
    }
    // What Linxea counts as gained is the contract's own: the invested amount follows from it.
    // Overflowing or negative figures fall through to the next source, then to no gain at all.
    let usable = |d: Option<Decimal>| d.filter(|i| !i.is_sign_negative());
    let withdrawn = match c.withdrawn_eur {
        Some(w) if w.is_sign_negative() => None,
        Some(w) => Some(w),
        None => Some(Decimal::ZERO),
    };
    let net_paid_in = usable(c.paid_in_eur)
        .zip(withdrawn)
        .and_then(|(paid, w)| paid.checked_sub(w));
    let exact_invested =
        usable(c.gain_eur.and_then(|gain| balance.checked_sub(gain))).or(usable(net_paid_in));
    let invested = exact_invested.unwrap_or(balance);
    let operations = c
        .operations
        .and_then(|ops| match prepare_operations(&id, ops) {
            Ok(ops) => Some(ops),
            Err(e) => {
                tracing::warn!(
                    "Linxea operations dropped, the stored ones are kept ({})",
                    e.code().unwrap_or("?")
                );
                None
            }
        });
    let history = exact_invested
        .map(|invested_now| {
            history(
                c.balance_history.unwrap_or_default(),
                operations.as_deref(),
                invested_now,
            )
        })
        .unwrap_or_default();
    Ok(PreparedContract {
        external_id: format!("{EXTERNAL_ID_PREFIX}{id}"),
        name: limit(c.name.as_deref(), 100, "Linxea"),
        account_type,
        balance_eur: balance,
        invested_eur: invested,
        paid_in_eur: usable(c.paid_in_eur),
        opened_on: c
            .opened_on
            .filter(|d| NaiveDate::from_ymd_opt(1900, 1, 1).is_some_and(|min| *d > min)),
        scheduled_payment: c.recurring.as_ref().and_then(scheduled_payment),
        holdings,
        history,
        operations,
    })
}

fn prepare_holding(h: Holding) -> Result<PreparedHolding, SyncError> {
    let code = h
        .code
        .filter(|c| CODE_RE.is_match(c))
        .ok_or_else(|| invalid("a support without a usable code"))?;
    let non_negative = |d: Option<Decimal>| {
        d.filter(|v| !v.is_sign_negative())
            .ok_or_else(|| invalid("a support without its figures"))
    };
    let (quantity, unit_price, value) = (
        non_negative(h.quantity)?,
        non_negative(h.unit_price)?,
        non_negative(h.value_eur)?,
    );
    if h.euro_fund && (unit_price != Decimal::ONE || quantity != value) {
        return Err(invalid("a euro fund not in 1 EUR units"));
    }
    let isin = normalize_isin(h.isin.as_deref()).filter(|i| *i == code.to_ascii_uppercase());
    let ticker = isin
        .clone()
        .unwrap_or_else(|| format!("{LINXEA_FUND_CODE_PREFIX}{}", code.to_ascii_uppercase()));
    Ok(PreparedHolding {
        name: limit(h.label.as_deref(), 100, &code),
        ticker,
        isin,
        quantity,
        unit_price,
        value_eur: value,
        nav_date: h.nav_date,
        average_buy_in: h
            .average_purchase_price
            .filter(|p| !h.euro_fund && *p > Decimal::ZERO),
        tier: (h.asset_class.as_deref() == Some("REAL_ESTATE")).then_some(WealthTier::RealEstate),
    })
}

fn prepare_operations(
    contract_id: &str,
    ops: Vec<Operation>,
) -> Result<Vec<PreparedOperation>, SyncError> {
    let mut seen = HashSet::new();
    ops.into_iter()
        .map(|op| {
            let id = op
                .external_id
                .filter(|id| CODE_RE.is_match(id))
                .ok_or_else(|| invalid("an operation without a usable id"))?;
            if !seen.insert(id.clone()) {
                return Err(invalid("the same operation twice"));
            }
            let category = op
                .category
                .map(|c| c.trim().to_owned())
                .filter(|c| !c.is_empty() && c.len() <= 60)
                .ok_or_else(|| invalid("an operation without a category"))?;
            Ok(PreparedOperation {
                external_id: format!("{OPERATION_ID_PREFIX}{contract_id}:{id}"),
                date: op
                    .date
                    .ok_or_else(|| invalid("an operation without a date"))?,
                amount: op
                    .amount_eur
                    .ok_or_else(|| invalid("an operation without an amount"))?,
                description: limit(op.label.as_deref(), 255, &category),
                category,
            })
        })
        .collect()
}

/// The past valuations, each with what was invested that day: today's invested amount (exact,
/// from Linxea) minus the payments listed after that day. Linxea lists only recent operations,
/// so counting backwards from today stays right where counting forwards from zero would miss
/// the older payments. A point is skipped when that does not reconcile (negative, overflowing)
/// or when an operation of a category not known to move nothing (a withdrawal, say) came after
/// it. Without operations no history is written: a series against a wrong cost would show gains
/// that never happened.
fn history(
    points: Vec<BalancePoint>,
    operations: Option<&[PreparedOperation]>,
    invested_now: Decimal,
) -> Vec<HistoryPoint> {
    let Some(operations) = operations.filter(|ops| !ops.is_empty()) else {
        return Vec::new();
    };
    let flows: Vec<(NaiveDate, Decimal)> = operations
        .iter()
        .filter(|op| CONTRIBUTIONS.contains(&op.category.as_str()))
        .map(|op| (op.date, op.amount))
        .collect();
    let unknown_until = operations
        .iter()
        .filter(|op| {
            let category = op.category.as_str();
            !CONTRIBUTIONS.contains(&category) && !INTERNAL.contains(&category)
        })
        .map(|op| op.date)
        .max();
    points
        .into_iter()
        .filter_map(|p| {
            let date = p.date?;
            if unknown_until.is_some_and(|until| date < until) {
                return None;
            }
            let balance = p.balance_eur.filter(|b| !b.is_sign_negative())?;
            let later = flows
                .iter()
                .filter(|(d, _)| *d > date)
                .try_fold(Decimal::ZERO, |sum, (_, a)| sum.checked_add(*a))?;
            let invested = invested_now.checked_sub(later)?;
            (!invested.is_sign_negative()).then_some(HistoryPoint {
                date,
                balance,
                invested,
            })
        })
        .collect()
}

fn scheduled_payment(r: &Recurring) -> Option<(Decimal, RecurringCadence)> {
    let amount = r.amount_eur.filter(|a| *a > Decimal::ZERO)?;
    let cadence = match r.frequency.as_deref()?.trim().to_uppercase().as_str() {
        "MONTHLY" => RecurringCadence::Monthly,
        "QUARTERLY" => RecurringCadence::Quarterly,
        "ANNUAL" | "YEARLY" => RecurringCadence::Yearly,
        _ => {
            tracing::info!("Linxea savings plan frequency not recognised, plan left out");
            return None;
        }
    };
    Some((amount, cadence))
}

struct HistoryPoint {
    date: NaiveDate,
    balance: Decimal,
    invested: Decimal,
}

/// Writes every prepared contract; a contract the member deleted stays deleted.
pub async fn commit(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
    prepared: &Prepared,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    let today = state.clock.today();
    for contract in &prepared.contracts {
        let data = PortfolioAccount {
            external_id: &contract.external_id,
            name: &contract.name,
            account_type: contract.account_type,
            provider: PROVIDER,
            color: ACCOUNT_COLOR,
            balance_eur: contract.balance_eur,
            cash_balance: None,
            invested_eur: contract.invested_eur,
        };
        let drafts: Vec<HoldingDraft> = contract
            .holdings
            .iter()
            .map(|h| HoldingDraft {
                ticker: h.ticker.clone(),
                isin: h.isin.clone(),
                name: Some(h.name.clone()),
                quantity: h.quantity,
                average_buy_in: h.average_buy_in,
                current_price: Some(h.unit_price),
                quote_currency: Some("EUR".to_owned()),
                provider_value_eur: Some(h.value_eur),
                provider_price_date: h.nav_date,
                provider_pnl_eur: h.average_buy_in.and_then(|p| {
                    p.checked_mul(h.quantity)
                        .and_then(|cost| h.value_eur.checked_sub(cost))
                        .map(|pnl| pnl.round_dp_with_strategy(2, HALF_UP))
                }),
                provider_wealth_tier: h.tier,
                last_synced_at: Some(synced_at),
            })
            .collect();
        let Some(mut account) =
            portfolio::write(state, conn, member_id, &data, &drafts, synced_at).await?
        else {
            continue;
        };
        // The contract's own figures, as for CORUM Life: the live valuation then agrees with the
        // snapshots instead of summing the supports' purchase prices (none on the euro fund).
        let before = account.clone();
        account.provider_invested_eur = Some(contract.invested_eur);
        account.provider_paid_in_eur = contract.paid_in_eur;
        account.scheduled_payment_eur = contract.scheduled_payment.map(|(amount, _)| amount);
        account.scheduled_payment_cadence = contract.scheduled_payment.map(|(_, cadence)| cadence);
        // The member's own date wins: it may be the one their paperwork carries.
        if account.opened_at.is_none() {
            account.opened_at = contract.opened_on;
        }
        if account != before {
            account = accounts::update(&mut *conn, &account, state.clock.now()).await?;
        }
        let mut written = 0;
        for point in contract.history.iter().filter(|p| p.date < today) {
            let snapshot =
                NewSnapshot::derived(account.id, point.date, point.balance, point.invested);
            written +=
                snapshots::insert_if_absent(&mut *conn, &snapshot, state.clock.now()).await?;
        }
        if written > 0 {
            tracing::info!(
                "Linxea filled {written} past valuation(s) (member={member_id}; account={})",
                account.id
            );
        }
        if let Some(operations) = &contract.operations {
            reconcile_operations(state, conn, account.id, operations).await?;
        }
    }
    Ok(())
}

/// Upserts the operations by external id. Linxea lists only recent operations, so a stored one
/// it no longer lists is deleted only inside the listed period (from its oldest date on), and an
/// empty list deletes nothing. A member's category on a row is never touched.
async fn reconcile_operations(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    account_id: i64,
    operations: &[PreparedOperation],
) -> JobResult<()> {
    let deletable_from = operations.iter().map(|op| op.date).min();
    let incoming_ids: HashSet<&str> = operations
        .iter()
        .map(|op| op.external_id.as_str())
        .collect();
    let mut stored = BTreeMap::new();
    for row in transactions::find_synced_by_account(&mut *conn, account_id, None).await? {
        match row
            .external_id
            .clone()
            .filter(|id| id.starts_with(OPERATION_ID_PREFIX))
        {
            Some(id) if incoming_ids.contains(id.as_str()) => {
                stored.insert(id, row);
            }
            Some(_) if deletable_from.is_some_and(|from| row.date >= from) => {
                transactions::delete(&mut *conn, row.id).await?;
            }
            _ => {}
        }
    }
    for op in operations {
        let tx_type = tx_type(&op.category);
        match stored.remove(&op.external_id) {
            Some(mut row) => {
                row.date = op.date;
                row.amount = op.amount;
                row.description = op.description.clone();
                row.kind = Some(op.category.clone());
                row.tx_type = tx_type;
                row.native_currency = "EUR".to_owned();
                row.budget_neutral = true;
                transactions::update(&mut *conn, &row).await?;
            }
            None => {
                let mut row =
                    NewTransaction::new(account_id, op.date, op.description.clone(), op.amount);
                row.external_id = Some(op.external_id.clone());
                row.external_transaction_id = Some(op.external_id.clone());
                row.kind = Some(op.category.clone());
                row.is_manual = false;
                row.tx_type = tx_type;
                row.native_currency = "EUR".to_owned();
                row.budget_neutral = true;
                transactions::insert(&mut *conn, &row, state.clock.now()).await?;
            }
        }
    }
    Ok(())
}

fn tx_type(category: &str) -> Option<TransactionType> {
    match category {
        "PAYMENTS" | "SCHEDULED_PAYMENTS" | "INCOMING_TRANSFER" => Some(TransactionType::Deposit),
        "DIVIDENDS" => Some(TransactionType::Dividend),
        "FEES" => Some(TransactionType::Fee),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn contract(extra: serde_json::Value) -> Contract {
        let mut base = json!({
            "externalId": "C-1", "name": "Linxea Vie", "kind": "ASSURANCE_VIE",
            "balanceEur": "1100", "valuationLineCount": 2,
            "paidInEur": "1000", "withdrawnEur": "0", "gainEur": "100",
            "holdings": [
                {"code": "FONDS_EURO", "label": "Euro", "quantity": "600", "unitPrice": "1",
                 "valueEur": "600", "euroFund": true},
                {"code": "FR0000000001", "isin": "FR0000000001", "label": "Fund",
                 "quantity": "5", "unitPrice": "100", "valueEur": "500",
                 "averagePurchasePrice": "80", "assetClass": "REAL_ESTATE"}
            ],
            "balanceHistory": [
                {"date": "2025-12-31", "balanceEur": "10"},
                {"date": "2026-01-15", "balanceEur": "990"},
                {"date": "2026-03-01", "balanceEur": "1050"}
            ],
            "operations": [
                {"externalId": "op1", "date": "2026-01-10", "amountEur": "900", "category": "PAYMENTS", "label": "Versement"},
                {"externalId": "op2", "date": "2026-02-10", "amountEur": "100", "category": "SCHEDULED_PAYMENTS", "label": "Programmé"},
                {"externalId": "op3", "date": "2026-02-20", "amountEur": "-2", "category": "FEES", "label": "Frais"}
            ]
        });
        for (k, v) in extra.as_object().unwrap() {
            base[k] = v.clone();
        }
        serde_json::from_value(base).unwrap()
    }

    fn one(extra: serde_json::Value) -> Result<PreparedContract, SyncError> {
        prepare(Some(vec![contract(extra)])).map(|mut p| p.contracts.remove(0))
    }

    #[test]
    fn a_contract_becomes_an_account_with_holdings_history_and_operations() {
        let c = one(json!({})).unwrap();
        assert_eq!(c.external_id, "linxea_C-1");
        assert_eq!(c.invested_eur, Decimal::from(1000));
        assert_eq!(c.holdings[0].ticker, "LINXEA-FONDS_EURO");
        assert_eq!(c.holdings[0].average_buy_in, None);
        assert_eq!(c.holdings[1].ticker, "FR0000000001");
        assert_eq!(c.holdings[1].tier, Some(WealthTier::RealEstate));
        // Each point carries today's invested amount minus the payments listed after it.
        let history: Vec<_> = c
            .history
            .iter()
            .map(|p| (p.date.to_string(), p.invested))
            .collect();
        assert_eq!(
            history,
            [
                ("2025-12-31".to_owned(), Decimal::ZERO),
                ("2026-01-15".to_owned(), Decimal::from(900)),
                ("2026-03-01".to_owned(), Decimal::from(1000))
            ]
        );
        let ops = c.operations.unwrap();
        assert_eq!(ops[0].external_id, "linxea:C-1:op1");
        assert_eq!(tx_type(&ops[2].category), Some(TransactionType::Fee));
    }

    #[test]
    fn the_invested_amount_is_counted_back_from_today_and_unreconciled_points_are_skipped() {
        let invested = |gain: &str| {
            one(json!({"gainEur": gain}))
                .unwrap()
                .history
                .iter()
                .map(|p| p.invested)
                .collect::<Vec<_>>()
        };
        // Older payments Linxea no longer lists are what was invested before the first listed one.
        assert_eq!(invested("-400"), [500, 1400, 1500].map(Decimal::from));
        // More listed than invested today: the points before the surplus do not reconcile.
        assert_eq!(invested("300"), [700, 800].map(Decimal::from));
        let c = one(json!({"operations": null})).unwrap();
        assert!(c.history.is_empty() && c.operations.is_none());
        let c = one(json!({"operations": []})).unwrap();
        assert!(c.history.is_empty() && c.operations.as_ref().is_some_and(Vec::is_empty));
        // Without an established invested baseline (`gainEur` or `paidInEur`), live reporting falls
        // back to balance, and no guessed historical cost snapshots are derived.
        let c = one(json!({"gainEur": null, "paidInEur": null})).unwrap();
        assert_eq!(c.invested_eur, Decimal::from(1100));
        assert!(c.history.is_empty());
    }

    #[test]
    fn unusable_contracts_are_refused_before_anything_is_written() {
        let refused = |extra: serde_json::Value| one(extra).is_err();
        assert!(refused(json!({"kind": "CAPI"})));
        assert!(refused(json!({"externalId": "../x"})));
        assert!(refused(json!({"balanceEur": "2000"})));
        assert!(refused(json!({"valuationLineCount": 1})));
        assert!(refused(json!({"holdings": null})));
        let twice = prepare(Some(vec![contract(json!({})), contract(json!({}))]));
        assert!(twice.is_err());
        assert!(prepare(None).is_err());
        // Broken operations only drop the operations.
        let c = one(json!({"operations": [{"externalId": "x"}]})).unwrap();
        assert!(c.operations.is_none());
    }

    #[test]
    fn points_before_an_operation_of_an_unknown_category_are_skipped() {
        let mut ops = contract(json!({})).operations.unwrap();
        ops.push(Operation {
            external_id: Some("w1".to_owned()),
            date: NaiveDate::from_ymd_opt(2026, 2, 1),
            amount_eur: Some(Decimal::from(-50)),
            category: Some("WITHDRAWALS".to_owned()),
            label: None,
        });
        let c =
            one(json!({ "operations": serde_json::to_value(ops_json(&ops)).unwrap() })).unwrap();
        let dates: Vec<_> = c.history.iter().map(|p| p.date.to_string()).collect();
        assert_eq!(dates, ["2026-03-01"]);
    }

    fn ops_json(ops: &[Operation]) -> Vec<serde_json::Value> {
        ops.iter()
            .map(|op| {
                json!({
                    "externalId": op.external_id, "date": op.date, "category": op.category,
                    "amountEur": op.amount_eur.map(|a| a.to_string()), "label": op.label
                })
            })
            .collect()
    }

    #[test]
    fn a_gain_larger_than_the_balance_falls_back_to_the_net_paid_in_amount() {
        let c = one(json!({ "gainEur": "2000", "withdrawnEur": "200" })).unwrap();
        assert_eq!(c.invested_eur, Decimal::from(800));
        let c = one(json!({ "gainEur": "2000", "paidInEur": null })).unwrap();
        assert_eq!(
            c.invested_eur,
            Decimal::from(1100),
            "no usable figure: no gain at all"
        );
    }

    #[test]
    fn extreme_figures_never_panic() {
        let max = Decimal::MAX.to_string();
        let min = Decimal::MIN.to_string();
        let c = one(json!({ "gainEur": min })).unwrap();
        assert_eq!(
            c.invested_eur,
            Decimal::from(1000),
            "overflow falls back to paid in"
        );
        let c = one(json!({ "paidInEur": min, "withdrawnEur": max, "gainEur": null })).unwrap();
        assert_eq!(c.invested_eur, Decimal::from(1100));
        // Two huge payments after every point: the sums overflow and the points are skipped.
        let c = one(json!({ "operations": [
            {"externalId": "a", "date": "2026-04-01", "amountEur": max, "category": "PAYMENTS"},
            {"externalId": "b", "date": "2026-04-02", "amountEur": max, "category": "PAYMENTS"}
        ]}))
        .unwrap();
        assert!(c.history.is_empty());
    }

    #[test]
    fn the_scheduled_payment_keeps_only_known_frequencies_and_positive_amounts() {
        let plan = |amount: &str, frequency: &str| {
            one(json!({ "recurring": { "amountEur": amount, "frequency": frequency } }))
                .unwrap()
                .scheduled_payment
        };
        assert_eq!(
            plan("50", "MONTHLY"),
            Some((Decimal::from(50), RecurringCadence::Monthly))
        );
        assert_eq!(
            plan("50", "quarterly"),
            Some((Decimal::from(50), RecurringCadence::Quarterly))
        );
        assert_eq!(
            plan("50", "ANNUAL"),
            Some((Decimal::from(50), RecurringCadence::Yearly))
        );
        assert_eq!(
            plan("50", "YEARLY"),
            Some((Decimal::from(50), RecurringCadence::Yearly))
        );
        assert_eq!(plan("50", "WEEKLY"), None);
        assert_eq!(plan("0", "MONTHLY"), None);
        assert_eq!(one(json!({})).unwrap().scheduled_payment, None);
    }

    #[test]
    fn malformed_isin_sentinel_opened_on_and_negative_flows_never_cross_the_boundary() {
        // Non-ISIN codes matching `CODE_RE` (or crypto pseudo-ISINs) never enter `isin`.
        let c = one(json!({
            "balanceEur": "500",
            "valuationLineCount": 1,
            "holdings": [
                {"code": "NOT_AN_ISIN", "isin": "NOT_AN_ISIN", "label": "Custom",
                 "quantity": "5", "unitPrice": "100", "valueEur": "500"}
            ]
        }))
        .unwrap();
        assert_eq!(c.holdings[0].isin, None);
        assert_eq!(c.holdings[0].ticker, "LINXEA-NOT_AN_ISIN");

        // Sentinel dates at or before 1900-01-01 are dropped before `ck_account_opened_at`.
        assert_eq!(
            one(json!({ "openedOn": "1900-01-01" })).unwrap().opened_on,
            None
        );
        assert_eq!(
            one(json!({ "openedOn": "1899-12-31" })).unwrap().opened_on,
            None
        );
        assert_eq!(
            one(json!({ "openedOn": "2020-06-15" })).unwrap().opened_on,
            NaiveDate::from_ymd_opt(2020, 6, 15)
        );

        // Negative `withdrawnEur` or `paidInEur` cannot inflate `invested_eur`.
        let c =
            one(json!({ "gainEur": null, "paidInEur": "1000", "withdrawnEur": "-500" })).unwrap();
        assert_eq!(c.invested_eur, Decimal::from(1100));
        let c =
            one(json!({ "gainEur": null, "paidInEur": "-100", "withdrawnEur": "-500" })).unwrap();
        assert_eq!(c.invested_eur, Decimal::from(1100));
        assert_eq!(c.paid_in_eur, None);

        // Empty holdings with a positive `valuationLineCount` are refused.
        assert!(
            one(json!({ "balanceEur": "10", "valuationLineCount": 1000, "holdings": [] })).is_err()
        );

        // Operation categories are trimmed before matching.
        let c = one(json!({ "operations": [
            {"externalId": "op1", "date": "2026-01-10", "amountEur": "100", "category": " PAYMENTS ", "label": "V"}
        ]})).unwrap();
        assert_eq!(c.operations.unwrap()[0].category, "PAYMENTS");
    }
}
