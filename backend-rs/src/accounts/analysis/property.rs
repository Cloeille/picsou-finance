//! The slice of RealEstateSummaryService.summarizeVisible the pyramid reads: what is still owed
//! on the visible properties and SCPI shares, and the physical loan-to-value.

use std::collections::HashMap;

use crate::db::DbHandle;
use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::ledger::access::{self, weigh};
use crate::ledger::decimal::{HALF_UP, divide};
use crate::ledger::model::{Account, AccountType};
use crate::ledger::prices::PriceRead;
use crate::ledger::valuation::ValuationBatch;
use crate::ledger::{accounts, liabilities, loans, valuation};

pub struct PropertyDebt {
    /// Visible debt at the member's share of each loan, keyed by the asset it finances.
    pub by_account: HashMap<i64, Decimal>,
    /// loanToValue in percent, 2 places; None without a physical property.
    pub loan_to_value: Option<Decimal>,
}

pub async fn visible_property_debt(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    visible: &[Account],
    shares: &HashMap<i64, Decimal>,
    batch: &ValuationBatch,
    member_id: i64,
    today: NaiveDate,
) -> sqlx::Result<PropertyDebt> {
    let mut gross_total = Decimal::ZERO;
    let mut debt_total = Decimal::ZERO;
    let mut by_account = HashMap::new();
    for account in visible {
        let share = shares.get(&account.id).copied().unwrap_or_default();
        match account.account_type {
            AccountType::Scpi if share > Decimal::ZERO => {
                by_account.insert(
                    account.id,
                    loans_for(conn, prices, account, member_id, today).await?,
                );
            }
            AccountType::RealEstate if share > Decimal::ZERO => {
                let live = valuation::valuation_from_batch(prices, account, batch, today)
                    .await
                    .live_eur;
                gross_total += weigh(live, share);
                let debt = loans_for(conn, prices, account, member_id, today).await?;
                debt_total += debt;
                by_account.insert(account.id, debt);
            }
            _ => {}
        }
    }
    let loan_to_value = (gross_total > Decimal::ZERO)
        .then(|| divide(debt_total * Decimal::ONE_HUNDRED, gross_total, 2, HALF_UP));
    Ok(PropertyDebt {
        by_account,
        loan_to_value,
    })
}

/// The visible loans pointing at the property, each converted to EUR and weighted by the member's
/// share of the loan.
async fn loans_for(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    property: &Account,
    member_id: i64,
    today: NaiveDate,
) -> sqlx::Result<Decimal> {
    let debts = liabilities::debts_linked_to(&mut *conn, property.id).await?;
    if debts.is_empty() {
        return Ok(Decimal::ZERO);
    }
    let loan_ids: Vec<i64> = debts.iter().map(|d| d.account_id).collect();
    let present = accounts::find_by_ids(&mut *conn, &loan_ids).await?;
    let loan_shares = access::shares_for(&mut *conn, &present, member_id).await?;
    let by_id: HashMap<i64, &Account> = present.iter().map(|a| (a.id, a)).collect();
    let mut total = Decimal::ZERO;
    for debt in &debts {
        let Some(loan) = by_id.get(&debt.account_id).copied().filter(|l| !l.hidden) else {
            continue;
        };
        let share = loan_shares.get(&loan.id).copied().unwrap_or_default();
        if share <= Decimal::ZERO {
            continue;
        }
        let remaining = if loans::has_schedule(debt) {
            loans::compute_remaining_balance(debt, today)
        } else {
            loan.current_balance
        };
        let remaining_eur = prices
            .to_eur(Some(remaining), &loan.currency, None, today)
            .await;
        total += weigh(remaining_eur, share);
    }
    Ok(total)
}
