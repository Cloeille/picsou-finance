//! The budget and cashflow queries of TransactionRepository and CategoryRepository.
//!
//! Hidden accounts are left out of the aggregates, as the dashboard does (a second connector
//! often syncs the same bank account), and budget-neutral rows (money moving inside an
//! investment wrapper) out of everything here. Soft-deleted accounts are never joined.

use std::collections::HashMap;

use crate::AppState;
use crate::db::{Db, DbFromRow};
use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::db::DbExec;
use crate::ledger::accounts;
use crate::ledger::categorize;
use crate::ledger::manual_transactions::TransactionResponse;
use crate::ledger::model::{
    Account, CATEGORY_COLUMNS, Category, CategoryKind, TRANSACTION_COLUMNS, Transaction,
};
use crate::ledger::prices::{PriceRead, prefetch_rates};

const TX: &str = TRANSACTION_COLUMNS;
const CATEGORY: &str = CATEGORY_COLUMNS;

/// The budget is in euros. A row in another currency (SimpleFIN, a manual or imported
/// transaction) is converted with the current EUR rate, as account balances are; without a rate
/// `PriceRead::to_eur` leaves it unconverted and logs it, like every other ledger total.
fn is_eur(currency: &str) -> bool {
    let currency = currency.trim();
    currency.is_empty() || currency.eq_ignore_ascii_case("EUR")
}

pub(super) async fn amount_in_eur(
    prices: &dyn PriceRead,
    today: NaiveDate,
    amount: Decimal,
    currency: &str,
) -> Decimal {
    if is_eur(currency) {
        amount
    } else {
        prices
            .to_eur(Some(amount), currency.trim(), None, today)
            .await
            .round_dp(2)
    }
}

/// The rows whose amount is known in euros, converted. For what gets stored: without a rate the
/// amount would stay unconverted there after the rate is back.
pub async fn known_in_eur(
    prices: &dyn PriceRead,
    today: NaiveDate,
    rows: Vec<Transaction>,
) -> Vec<Transaction> {
    let mut known = Vec::with_capacity(rows.len());
    for mut row in rows {
        if !is_eur(&row.native_currency) {
            let currency = row.native_currency.trim();
            let eur = prices.to_eur_if_known(row.amount, currency, None, today);
            let Some(eur) = eur.await else { continue };
            row.amount = eur.round_dp(2);
        }
        known.push(row);
    }
    known
}

/// Converts the amount of every non-EUR row to euros in place.
pub async fn amounts_in_eur(prices: &dyn PriceRead, today: NaiveDate, rows: &mut [Transaction]) {
    prefetch_rates(
        prices,
        today,
        rows.iter().map(|r| r.native_currency.as_str()),
    )
    .await;
    for row in rows {
        row.amount = amount_in_eur(prices, today, row.amount, &row.native_currency).await;
    }
}

async fn sum_in_eur(
    prices: &dyn PriceRead,
    today: NaiveDate,
    per_currency: impl IntoIterator<Item = (String, Decimal)>,
) -> Decimal {
    let mut total = Decimal::ZERO;
    for (currency, amount) in per_currency {
        total += amount_in_eur(prices, today, amount, &currency).await;
    }
    total
}

fn member_join() -> &'static str {
    "FROM \"transaction\" t JOIN account a ON a.id = t.account_id AND a.deleted_at IS NULL"
}

/// Both recurring detection and budget summaries use the same visibility and ordering rules.
fn member_range(columns: &str) -> String {
    format!(
        "SELECT {columns} {} WHERE a.member_id = $1 AND a.hidden = false AND t.budget_neutral = false \
         AND t.date BETWEEN $2 AND $3 ORDER BY t.date, t.id",
        member_join()
    )
}

pub async fn member_between<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    from: NaiveDate,
    to: NaiveDate,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as(&member_range(TX))
        .bind(member_id)
        .bind(from)
        .bind(to)
        .fetch_all(db)
        .await
}

/// Summaries only need six fields. The external id pairs a trade's cash and investment legs.
#[derive(DbFromRow)]
pub(super) struct Movement {
    pub account_id: i64,
    pub date: NaiveDate,
    pub amount: Decimal,
    native_currency: String,
    category_id: Option<i64>,
    pub external_id: Option<String>,
}

impl Movement {
    pub fn category<'a>(&self, refs: &'a Refs) -> Option<&'a Category> {
        self.category_id.and_then(|id| refs.by_id(id))
    }

    pub fn is_transfer(&self, refs: &Refs) -> bool {
        self.category(refs)
            .is_some_and(|c| c.kind == CategoryKind::Transfer)
    }
}

pub(super) enum Selection {
    All,
    Transfers,
}

pub(super) async fn movements(
    state: &AppState,
    member_id: i64,
    from: NaiveDate,
    to: NaiveDate,
    selection: Selection,
) -> sqlx::Result<(Vec<Movement>, Refs)> {
    const FIELDS: &str =
        "t.account_id, t.date, t.amount, t.native_currency, t.category_id, t.external_id";
    let sql = match selection {
        Selection::All => member_range(FIELDS),
        // Keep the transfer query's original order. Ties in the diagram retain insertion order.
        Selection::Transfers => format!(
            "SELECT {FIELDS} {} JOIN category c ON c.id = t.category_id WHERE a.member_id = $1 AND a.hidden = false \
             AND t.budget_neutral = false AND c.kind = 'TRANSFER'::category_kind AND t.date BETWEEN $2 AND $3",
            member_join()
        ),
    };
    let mut rows = crate::db::query_as::<Movement>(&sql)
        .bind(member_id)
        .bind(from)
        .bind(to)
        .fetch_all(&state.db)
        .await?;
    let today = state.clock.today();
    prefetch_rates(
        &*state.ledger.prices,
        today,
        rows.iter().map(|r| r.native_currency.as_str()),
    )
    .await;
    for row in &mut rows {
        // Convert before aggregation. Rounding a whole currency subtotal can change cents.
        row.amount = amount_in_eur(
            &*state.ledger.prices,
            today,
            row.amount,
            &row.native_currency,
        )
        .await;
    }
    let refs = Refs::from_ids(
        &state.db,
        rows.iter().map(|t| t.account_id).collect(),
        rows.iter().filter_map(|t| t.category_id).collect(),
    )
    .await?;
    Ok((rows, refs))
}

/// sumByCategoryIdInAndDateBetween: the signed sum over categories within [from, to], in euros.
pub async fn sum_by_categories_between<'e>(
    db: impl DbExec<'e>,
    prices: &dyn PriceRead,
    today: NaiveDate,
    category_ids: &[i64],
    from: NaiveDate,
    to: NaiveDate,
) -> sqlx::Result<Decimal> {
    let sums = sums_by_categories_between(db, prices, today, category_ids, from, to).await?;
    Ok(sums.values().copied().sum())
}

/// Signed sum per category_id over categories within [from, to], in euros.
pub async fn sums_by_categories_between<'e>(
    db: impl DbExec<'e>,
    prices: &dyn PriceRead,
    today: NaiveDate,
    category_ids: &[i64],
    from: NaiveDate,
    to: NaiveDate,
) -> sqlx::Result<HashMap<i64, Decimal>> {
    if category_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sum = if db.is_sqlite() {
        "dec_sum(t.amount)"
    } else {
        "COALESCE(SUM(t.amount), 0)"
    };
    let sql = format!(
        "SELECT t.category_id, t.native_currency, {sum} AS amount {} WHERE t.category_id = ANY($1) \
         AND a.hidden = false AND t.budget_neutral = false AND t.date BETWEEN $2 AND $3 \
         GROUP BY t.category_id, t.native_currency",
        member_join()
    );
    let rows: Vec<(i64, String, Option<Decimal>)> = crate::db::query_as(&sql)
        .bind(category_ids)
        .bind(from)
        .bind(to)
        .fetch_all(db)
        .await?;
    prefetch_rates(
        prices,
        today,
        rows.iter().map(|(_, currency, _)| currency.as_str()),
    )
    .await;
    let mut per_category: HashMap<i64, Vec<(String, Decimal)>> = HashMap::new();
    for (id, currency, amount) in rows {
        if let Some(amount) = amount {
            per_category.entry(id).or_default().push((currency, amount));
        }
    }
    let mut out = HashMap::with_capacity(per_category.len());
    for (id, parts) in per_category {
        out.insert(id, sum_in_eur(prices, today, parts).await);
    }
    Ok(out)
}

/// findByMemberIdAndCategoryIdInAndDateBetween: newest first.
pub async fn member_in_categories_between<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    category_ids: &[i64],
    from: NaiveDate,
    to: NaiveDate,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as::<Transaction>(&format!(
        "SELECT {TX} {} WHERE a.member_id = $1 AND a.hidden = false AND t.budget_neutral = false \
         AND t.category_id = ANY($2) AND t.date BETWEEN $3 AND $4 ORDER BY t.date DESC, t.id DESC",
        member_join()
    ))
    .bind(member_id)
    .bind(category_ids)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
}

/// findUncategorizedByMemberId: the categorization queue, rows with no managed category yet on
/// visible accounts, newest first. A hidden account counts nowhere in the budget, so a category
/// on its rows would move no figure (#838).
pub async fn uncategorized<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as::<Transaction>(&format!(
        "SELECT {TX} {} WHERE a.member_id = $1 AND a.hidden = false AND t.category_id IS NULL \
         AND t.budget_neutral = false ORDER BY t.date DESC, t.id DESC",
        member_join()
    ))
    .bind(member_id)
    .fetch_all(db)
    .await
}

/// findChangeable: rows on visible accounts a new rule could change (no category, or one not set
/// by hand).
pub async fn changeable<'e>(db: impl DbExec<'e>, member_id: i64) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as::<Transaction>(&format!(
        "SELECT {TX} {} WHERE a.member_id = $1 AND a.hidden = false \
         AND (t.category_id IS NULL OR t.category_manual = false) \
         AND t.budget_neutral = false ORDER BY t.date DESC, t.id DESC",
        member_join()
    ))
    .bind(member_id)
    .fetch_all(db)
    .await
}

/// searchByMember: hidden accounts are skipped unless asked for by id.
pub async fn search<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    from: NaiveDate,
    to: NaiveDate,
    account_id: Option<i64>,
    category_id: Option<i64>,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as::<Transaction>(&format!(
        "SELECT {TX} {} WHERE a.member_id = $1 AND t.budget_neutral = false AND t.date BETWEEN $2 AND $3 \
         AND (($4::bigint IS NULL AND a.hidden = false) OR t.account_id = $4) \
         AND ($5::bigint IS NULL OR t.category_id = $5) ORDER BY t.date DESC, t.id DESC",
        member_join()
    ))
    .bind(member_id)
    .bind(from)
    .bind(to)
    .bind(account_id)
    .bind(category_id)
    .fetch_all(db)
    .await
}

/// findRecentCategorizedByMemberId: the newest labelled, categorized rows (AI few-shot examples).
pub async fn recent_categorized<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    limit: i64,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as::<Transaction>(&format!(
        "SELECT {TX} {} WHERE a.member_id = $1 AND t.category_id IS NOT NULL AND t.merchant_label IS NOT NULL \
         AND t.budget_neutral = false ORDER BY t.date DESC, t.id DESC LIMIT $2",
        member_join()
    ))
    .bind(member_id)
    .bind(limit)
    .fetch_all(db)
    .await
}

/// Writes what the categorization pipeline sets on a stored row.
pub async fn save_categorization<'e>(db: impl DbExec<'e>, tx: &Transaction) -> sqlx::Result<()> {
    crate::db::query(
        "UPDATE \"transaction\" SET merchant_label = $2, merchant_brand_id = $3, category_id = $4, \
         category_manual = $5, ai_suggested_category_id = $6, ai_confidence = $7 WHERE id = $1",
    )
    .bind(tx.id)
    .bind(&tx.merchant_label)
    .bind(tx.merchant_brand_id)
    .bind(tx.category_id)
    .bind(tx.category_manual)
    .bind(tx.ai_suggested_category_id)
    .bind(tx.ai_confidence)
    .execute(db)
    .await?;
    Ok(())
}

/// [`save_categorization`] for a rule or the AI, unless a member filed the row by hand since it was
/// read: their choice wins. A row without a category stays theirs to file, even flagged as filed
/// by hand (the interest of a peer loan). false = left alone.
pub async fn save_automatic_categorization<'e>(
    db: impl DbExec<'e>,
    tx: &Transaction,
) -> sqlx::Result<bool> {
    let saved = crate::db::query(
        "UPDATE \"transaction\" SET merchant_label = $2, merchant_brand_id = $3, category_id = $4, \
         ai_suggested_category_id = $5, ai_confidence = $6 \
         WHERE id = $1 AND (category_manual = false OR category_id IS NULL)",
    )
    .bind(tx.id)
    .bind(&tx.merchant_label)
    .bind(tx.merchant_brand_id)
    .bind(tx.category_id)
    .bind(tx.ai_suggested_category_id)
    .bind(tx.ai_confidence)
    .execute(db)
    .await?;
    Ok(saved.rows_affected() > 0)
}

/// Categories by id, whoever owns them (a transaction's category is read through its id).
pub async fn categories_by_ids<'e>(
    db: impl DbExec<'e>,
    ids: &[i64],
) -> sqlx::Result<HashMap<i64, Category>> {
    let rows: Vec<Category> = crate::db::query_as::<Category>(&format!(
        "SELECT {CATEGORY} FROM category c WHERE c.id = ANY($1)"
    ))
    .bind(ids)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|c| (c.id, c)).collect())
}

/// findAllByMemberIdAndParentIdOrderBySortOrderAscIdAsc (archived children included).
pub async fn children<'e>(
    db: impl DbExec<'e>,
    member_id: i64,
    parent_id: i64,
) -> sqlx::Result<Vec<Category>> {
    crate::db::query_as::<Category>(&format!(
        "SELECT {CATEGORY} FROM category c WHERE c.member_id = $1 AND c.parent_id = $2 ORDER BY c.sort_order, c.id"
    ))
    .bind(member_id)
    .bind(parent_id)
    .fetch_all(db)
    .await
}

pub use categorize::category_of_member;

/// The accounts and categories a list of rows points at.
pub struct Refs {
    pub accounts: HashMap<i64, Account>,
    pub categories: HashMap<i64, Category>,
}

impl Refs {
    pub async fn load(db: &Db, rows: &[Transaction]) -> sqlx::Result<Self> {
        Self::from_ids(
            db,
            rows.iter().map(|t| t.account_id).collect(),
            rows.iter().filter_map(|t| t.category_id).collect(),
        )
        .await
    }

    async fn from_ids(
        db: &Db,
        mut account_ids: Vec<i64>,
        mut category_ids: Vec<i64>,
    ) -> sqlx::Result<Self> {
        account_ids.sort_unstable();
        account_ids.dedup();
        category_ids.sort_unstable();
        category_ids.dedup();
        let accounts = accounts::find_by_ids(db, &account_ids)
            .await?
            .into_iter()
            .map(|a| (a.id, a))
            .collect();
        let mut categories = categories_by_ids(db, &category_ids).await?;
        let parent_ids: Vec<i64> = categories
            .values()
            .filter_map(|c| c.parent_id)
            .filter(|id| !categories.contains_key(id))
            .collect();
        if !parent_ids.is_empty() {
            categories.extend(categories_by_ids(db, &parent_ids).await?);
        }
        Ok(Self {
            accounts,
            categories,
        })
    }

    pub fn account(&self, tx: &Transaction) -> Option<&Account> {
        self.accounts.get(&tx.account_id)
    }

    pub fn category(&self, tx: &Transaction) -> Option<&Category> {
        tx.category_id.and_then(|id| self.categories.get(&id))
    }

    pub fn by_id(&self, id: i64) -> Option<&Category> {
        self.categories.get(&id)
    }

    /// TransactionResponse.from, without a peer-loan link. Returns None if the row's account was
    /// soft-deleted after the transactions were loaded.
    pub fn response(&self, tx: &Transaction) -> Option<TransactionResponse> {
        let account = self.account(tx)?;
        Some(TransactionResponse::from_row(
            tx,
            &account.name,
            self.category(tx).map(|c| c.name.clone()),
            None,
        ))
    }
}

/// The member's rows with the given ids (findAllByIdInAndAccountMemberId).
pub async fn member_rows_by_ids<'e>(
    db: impl DbExec<'e>,
    ids: &[i64],
    member_id: i64,
) -> sqlx::Result<Vec<Transaction>> {
    crate::db::query_as::<Transaction>(&format!(
        "SELECT {TX} FROM \"transaction\" t WHERE t.id = ANY($1) \
         AND EXISTS (SELECT 1 FROM account a WHERE a.id = t.account_id AND a.member_id = $2 AND a.deleted_at IS NULL) \
         ORDER BY t.id"
    ))
    .bind(ids)
    .bind(member_id)
    .fetch_all(db)
    .await
}

/// The value of a NUMERIC(p, scale) column as JDBC reads it: sqlx decodes a zero without its
/// scale (0.00 comes back as 0).
pub fn column_scale(value: Decimal, scale: u32) -> Decimal {
    let mut v = value;
    if v.is_zero() {
        v.rescale(scale);
    }
    v
}
