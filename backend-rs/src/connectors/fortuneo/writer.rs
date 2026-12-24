//! FortuneoTransactionWriter, and the dividend recognitions an import must carry over
//! (DividendReceiptService.Recognition): a recognised dividend row the provider rewrites keeps its
//! ticker, name and category, since the classifier only revisits recent rows.

use std::collections::HashSet;

use crate::db::DbHandle;
use rust_decimal::Decimal;

use crate::ledger::model::{AccountType, NewTransaction, Transaction, TransactionType};
use crate::ledger::sync_values::java_is_blank;
use crate::ledger::transactions;

/// DividendReceiptService.CATEGORY_SLUG: the automatic category of a recognised dividend.
const DIVIDEND_CATEGORY_SLUG: &str = "revenus-capital";

/// What tells a movement inside a securities account, on a stored row or one about to be inserted.
pub trait LedgerRow {
    fn amount(&self) -> Decimal;
    fn tx_type(&self) -> Option<TransactionType>;
    fn ticker(&self) -> Option<&str>;
    fn quantity(&self) -> Option<Decimal>;
}

macro_rules! ledger_row {
    ($row:ty) => {
        impl LedgerRow for $row {
            fn amount(&self) -> Decimal {
                self.amount
            }
            fn tx_type(&self) -> Option<TransactionType> {
                self.tx_type
            }
            fn ticker(&self) -> Option<&str> {
                self.ticker.as_deref()
            }
            fn quantity(&self) -> Option<Decimal> {
                self.quantity
            }
        }
    };
}

ledger_row!(Transaction);
ledger_row!(NewTransaction);

fn blank(value: Option<&str>) -> bool {
    value.is_none_or(java_is_blank)
}

/// Whether a row of a securities account only moves money or shares inside it: a trade, a tax or
/// fee, a corporate action. Income (dividends, interest) and cash coming in or going out stay in
/// the budget. An untyped row naming no instrument may be such a cash leg: it stays too, so
/// transfer pairing can still match it with the current account. Cash accounts have no such row.
pub fn is_internal(account_type: AccountType, row: &impl LedgerRow) -> bool {
    use TransactionType::*;
    account_type.is_investment()
        && match row.tx_type() {
            Some(Buy | Sell | Fee) => true,
            Some(Dividend | Interest | Deposit | Withdrawal) => false,
            None => {
                !blank(row.ticker())
                    || row.quantity().is_some_and(|q| !q.is_zero())
                    || row.amount().is_zero()
            }
        }
}

/// The member's categories carrying the dividend slug.
pub async fn dividend_categories<'e>(
    db: impl crate::db::DbExec<'e>,
    member_id: i64,
) -> sqlx::Result<HashSet<i64>> {
    let ids: Vec<i64> =
        crate::db::query_scalar("SELECT id FROM category WHERE member_id = $1 AND slug = $2")
            .bind(member_id)
            .bind(DIVIDEND_CATEGORY_SLUG)
            .fetch_all(db)
            .await?;
    Ok(ids.into_iter().collect())
}

/// What a recognised dividend row carries beyond the provider's fields.
#[derive(Debug, Clone)]
pub struct Recognition {
    ticker: String,
    name: Option<String>,
}

impl Recognition {
    /// The recognition a stored row carries, or None when it is not a dividend.
    pub fn of(row: &Transaction) -> Option<Self> {
        if row.tx_type != Some(TransactionType::Dividend) || blank(row.ticker.as_deref()) {
            return None;
        }
        Some(Self {
            ticker: row.ticker.clone()?,
            name: row.name.clone(),
        })
    }

    /// Restores it on the row once it holds the provider's version, unless the provider types or
    /// names it otherwise; then the automatic dividend category the row still carries goes.
    pub fn restore_on(&self, row: &mut Transaction, dividend_categories: &HashSet<i64>) {
        let provider_typed = row
            .tx_type
            .is_some_and(|t| t != TransactionType::Deposit && t != TransactionType::Dividend);
        let ticker = row.ticker.as_deref().filter(|t| !java_is_blank(t));
        let provider_named = ticker.is_some_and(|t| t.to_uppercase() != self.ticker.to_uppercase());
        if provider_typed || provider_named {
            if !row.category_manual
                && row
                    .category_id
                    .is_some_and(|id| dividend_categories.contains(&id))
            {
                row.category_id = None;
            }
            return;
        }
        row.tx_type = Some(TransactionType::Dividend);
        if ticker.is_none() {
            row.ticker = Some(self.ticker.clone());
        }
        if blank(row.name.as_deref()) {
            row.name.clone_from(&self.name);
        }
    }
}

/// One row of a full-history reconciliation: a stored row updated in place, or a new one.
pub enum Upsert {
    Update {
        row: Box<Transaction>,
        /// The category the row had when it was read.
        read_category: Option<i64>,
    },
    Insert(Box<NewTransaction>),
}

/// reconcileHistory: drops the obsolete rows first, so a replaced row releases its
/// (account_id, external_id) slot, then writes every reported row; all inside the caller's
/// transaction, so a failure leaves the account's history as it was.
pub async fn reconcile_history(
    conn: &mut DbHandle<'_>,
    obsolete: &[Transaction],
    upserts: &[Upsert],
    now: chrono::DateTime<chrono::Utc>,
) -> sqlx::Result<()> {
    for row in obsolete {
        transactions::delete(&mut *conn, row.id).await?;
    }
    for upsert in upserts {
        match upsert {
            Upsert::Update { row, read_category } => {
                transactions::update_synced(&mut *conn, row, *read_category).await?;
            }
            Upsert::Insert(row) => {
                transactions::insert(&mut *conn, row, now).await?;
            }
        }
    }
    Ok(())
}
