//! ManualTransactionService: hand-entered transactions on a member's account, and the derived
//! state they drive (holdings of an investment account, balance and history of a ledger one).

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::accounts;
use super::categorize::{self, CategorizationContext};
use super::holding_compute;
use super::holdings;
use super::instrument::{self, TickerResult};
use super::manual_ledger;
use super::merchants::KnowledgeBase;
use super::model::{Account, AccountType, Category, NewTransaction, Transaction, TransactionType};
use super::prices::PriceRead;
use super::sync_values::{java_is_blank, java_trim};
use super::transactions;
use crate::db::DbExec;
use crate::error::{AppError, AppResult};
use crate::http::json::{Errors, Lang, Validate};

/// The TransactionRequest body of the manual-entry endpoints.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionRequest {
    pub date: Option<NaiveDate>,
    pub description: Option<String>,
    pub amount: Option<Decimal>,
    pub tx_type: Option<TransactionType>,
    pub ticker: Option<String>,
    pub name: Option<String>,
    pub quantity: Option<Decimal>,
    pub price_per_unit: Option<Decimal>,
    pub currency: Option<String>,
    pub category_id: Option<i64>,
    pub fees: Option<Decimal>,
    /// Set by the transaction hook for its idempotency key; never read from a request body.
    #[serde(skip)]
    pub external_id: Option<String>,
}

/// The body of the manual duplicate-merge endpoint: `keepId` stays, `removeId` is folded into it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeTransactionsRequest {
    pub keep_id: i64,
    pub remove_id: i64,
}

impl Validate for MergeTransactionsRequest {
    fn validate(&self, errors: &mut Errors) {
        errors.min("keepId", Some(self.keep_id), 1);
        errors.min("removeId", Some(self.remove_id), 1);
    }
}

/// How the member resolves an incoming LBP line held outside the ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TransactionImportConflictResolution {
    Merge,
    Distinct,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveTransactionImportConflictRequest {
    pub resolution: TransactionImportConflictResolution,
    pub keep_id: Option<i64>,
}

impl Validate for ResolveTransactionImportConflictRequest {
    fn validate(&self, errors: &mut Errors) {
        if self.resolution == TransactionImportConflictResolution::Merge {
            errors.min("keepId", self.keep_id, 1);
        }
    }
}

/// One unresolved incoming line. It is not in the ledger until resolved, so it is shown outside
/// transaction totals with the existing rows it could name.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionImportConflictResponse {
    pub id: i64,
    pub date: NaiveDate,
    pub description: String,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub amount: Decimal,
    pub native_currency: String,
    pub candidate_transaction_ids: Vec<i64>,
}

/// The @NotNull and @NotBlank fields once validated.
struct Required {
    date: NaiveDate,
    description: String,
    amount: Decimal,
}

impl TransactionRequest {
    fn required(&self, errors: &mut Errors) -> Option<Required> {
        let description = self.description.as_deref();
        errors
            .not_null("date", self.date.as_ref())
            .not_blank("description", description)
            .not_null("amount", self.amount.as_ref());
        Some(Required {
            date: self.date?,
            description: description
                .filter(|d| !crate::ledger::sync_values::java_trim(d).is_empty())?
                .to_owned(),
            amount: self.amount?,
        })
    }
}

impl Validate for TransactionRequest {
    fn validate(&self, errors: &mut Errors) {
        self.required(errors);
    }
}

/// The bean validation the controller runs, for callers that skipped the Json extractor.
fn validated(req: &TransactionRequest) -> AppResult<Required> {
    let mut errors = Errors::new(Lang::English);
    let required = req.required(&mut errors);
    errors.into_result()?;
    required.ok_or_else(|| AppError::BadRequest("Failed to read request".to_owned()))
}

/// A transaction's role in a peer loan, serialized as its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PeerLoanLinkKind {
    Lending,
    Repayment,
}

/// The peer loan a transaction belongs to, if any.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerLoanLink {
    pub kind: PeerLoanLinkKind,
    pub account_id: Option<i64>,
    pub account_name: Option<String>,
}

/// TransactionResponse: a transaction as the API returns it (nulls omitted, as Jackson's
/// non_null inclusion does).
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionResponse {
    pub id: i64,
    pub date: NaiveDate,
    pub description: String,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    pub amount: Decimal,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub category: Option<String>,
    pub native_currency: String,
    pub created_at: DateTime<Utc>,
    pub is_manual: bool,
    pub tx_type: Option<TransactionType>,
    pub ticker: Option<String>,
    pub name: Option<String>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub quantity: Option<Decimal>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub price_per_unit: Option<Decimal>,
    pub category_id: Option<i64>,
    pub category_name: Option<String>,
    pub counterparty: Option<String>,
    pub merchant_label: Option<String>,
    pub merchant_brand_id: Option<i64>,
    pub ai_suggested_category_id: Option<i64>,
    pub ai_confidence: Option<i32>,
    pub account_id: i64,
    pub account_name: String,
    #[serde(with = "rust_decimal::serde::arbitrary_precision_option")]
    pub fees: Option<Decimal>,
    pub budget_neutral: bool,
    pub peer_loan_link: Option<PeerLoanLink>,
}

impl TransactionResponse {
    /// TransactionResponse.from: the row with its account's name, its category's name and the
    /// peer-loan link the caller resolved.
    pub fn from_row(
        tx: &Transaction,
        account_name: &str,
        category_name: Option<String>,
        peer_loan_link: Option<PeerLoanLink>,
    ) -> Self {
        Self {
            id: tx.id,
            date: tx.date,
            description: tx.description.clone(),
            amount: tx.amount,
            kind: tx.kind.clone(),
            category: tx.category.clone(),
            native_currency: tx.native_currency.clone(),
            created_at: tx.created_at,
            is_manual: tx.is_manual,
            tx_type: tx.tx_type,
            ticker: tx.ticker.clone(),
            name: tx.name.clone(),
            quantity: tx.quantity,
            price_per_unit: tx.price_per_unit,
            category_id: tx.category_id,
            category_name,
            counterparty: tx.counterparty.clone(),
            merchant_label: tx.merchant_label.clone(),
            merchant_brand_id: tx.merchant_brand_id,
            ai_suggested_category_id: tx.ai_suggested_category_id,
            ai_confidence: tx.ai_confidence,
            account_id: tx.account_id,
            account_name: account_name.to_owned(),
            fees: tx.fees,
            budget_neutral: tx.budget_neutral,
            peer_loan_link,
        }
    }
}

/// What the writes read besides the database: prices for the ledger's FX, and the clock.
#[derive(Clone, Copy)]
pub struct ManualEntryContext<'a> {
    pub prices: &'a dyn PriceRead,
    pub today: NaiveDate,
    pub now: DateTime<Utc>,
}

/// The PreciousMetal catalogue tickers, in their canonical spelling.
const PRECIOUS_METAL_TICKERS: [&str; 16] = [
    "GOLD:GRAM",
    "GOLD:NAPOLEON-20F",
    "GOLD:NAPOLEON-10F",
    "GOLD:SWISS-20F",
    "GOLD:LATIN-UNION-20F",
    "GOLD:TUNISIA-20F",
    "GOLD:SOVEREIGN",
    "GOLD:SOVEREIGN-EII",
    "GOLD:HALF-SOVEREIGN",
    "GOLD:KRUGERRAND",
    "GOLD:USD-20",
    "GOLD:USD-10",
    "GOLD:USD-5",
    "GOLD:PESO-50",
    "GOLD:FLORIN-10",
    "GOLD:REICHSMARK-20",
];

/// PreciousMetal.canonicalTickerFor: a metals account takes catalogue tickers only, returned in
/// their canonical spelling; a blank ticker and any other account type pass through.
pub fn canonical_ticker_for(
    account_type: AccountType,
    ticker: Option<&str>,
) -> AppResult<Option<String>> {
    let Some(ticker) = ticker else {
        return Ok(None);
    };
    if account_type != AccountType::PreciousMetals || java_is_blank(ticker) {
        return Ok(Some(ticker.to_owned()));
    }
    let wanted = java_trim(ticker).to_uppercase();
    PRECIOUS_METAL_TICKERS
        .iter()
        .find(|t| **t == wanted)
        .map(|t| Some((*t).to_owned()))
        .ok_or_else(|| {
            AppError::BadRequest(format!(
                "'{}' is not a precious metals product",
                java_trim(ticker)
            ))
        })
}

/// The resolved (ticker, name, description) of a trade, None for a cash movement.
async fn instrument_fields(
    account_type: AccountType,
    req: &TransactionRequest,
    lookup: impl AsyncFnOnce(&str) -> TickerResult,
) -> AppResult<Option<instrument::ResolvedInstrument>> {
    let ticker = canonical_ticker_for(account_type, req.ticker.as_deref())?;
    Ok(instrument::resolve(ticker.as_deref(), req.name.as_deref(), lookup).await)
}

/// A trade entered by ISIN keeps that ISIN as its instrument's identity (#703): the ticker it
/// resolved to is recorded against it, and the line built from it is priced by ISIN.
async fn remember_isin(
    conn: &mut DbHandle<'_>,
    account: &Account,
    resolved: &instrument::ResolvedInstrument,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    let Some(isin) = resolved.isin.as_deref() else {
        return Ok(());
    };
    // Only a security line can carry it. An ISIN OpenFIGI could not resolve stays the ticker,
    // and is recorded against itself so the line still takes it (as V156 does).
    if account.account_type == AccountType::Crypto || !account.account_type.is_investment() {
        return Ok(());
    }
    holdings::record_ticker_isin(&mut *conn, &resolved.ticker, isin, now).await
}

fn validate_fees(fees: Option<Decimal>) -> AppResult<()> {
    if fees.is_some_and(|f| f < Decimal::ZERO) {
        return Err(AppError::BadRequest("Fees cannot be negative".to_owned()));
    }
    Ok(())
}

/// Normalizes an optional request currency, defaulting omitted or blank values to the account's
/// currency (and EUR only if the account itself carries no currency).
fn resolved_currency(requested: Option<&str>, account_currency: &str) -> String {
    requested
        .filter(|c| !java_is_blank(c))
        .or_else(|| (!java_is_blank(account_currency)).then_some(account_currency))
        .map_or_else(|| "EUR".to_owned(), |c| java_trim(c).to_uppercase())
}

async fn resolve_category<'e>(
    db: impl DbExec<'e>,
    category_id: i64,
    member_id: i64,
) -> AppResult<Category> {
    categorize::category_of_member(db, category_id, member_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Category not found".to_owned()))
}

async fn find_manual_transaction<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    tx_id: i64,
    refusal: &str,
) -> AppResult<Transaction> {
    let tx = transactions::find_by_id_and_account(db, tx_id, account_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Transaction not found".to_owned()))?;
    if !tx.is_manual {
        return Err(AppError::BadRequest(refusal.to_owned()));
    }
    Ok(tx)
}

pub(crate) async fn respond<'e>(
    db: impl DbExec<'e>,
    tx: &Transaction,
    account: &Account,
) -> AppResult<TransactionResponse> {
    respond_with_link(db, tx, account, None).await
}

async fn respond_with_link<'e>(
    db: impl DbExec<'e>,
    tx: &Transaction,
    account: &Account,
    peer_loan_link: Option<PeerLoanLink>,
) -> AppResult<TransactionResponse> {
    let category_name = match tx.category_id {
        Some(id) => categorize::category_of_member(db, id, account.member_id)
            .await?
            .map(|c| c.name),
        None => None,
    };
    Ok(TransactionResponse::from_row(
        tx,
        &account.name,
        category_name,
        peer_loan_link,
    ))
}

/// addTransaction: records a manual row on the member's account (404 otherwise). An explicit
/// category is kept as a manual choice; without one the automatic pipeline runs. lookup is the
/// OpenFIGI resolution of an ISIN ticker.
pub async fn add_transaction(
    conn: &mut DbHandle<'_>,
    ctx: ManualEntryContext<'_>,
    categorization: &CategorizationContext,
    account_id: i64,
    member_id: i64,
    req: &TransactionRequest,
    lookup: impl AsyncFnOnce(&str) -> TickerResult,
) -> AppResult<TransactionResponse> {
    let required = validated(req)?;
    let account = accounts::get_or_throw(&mut *conn, account_id, member_id).await?;
    validate_fees(req.fees)?;

    let mut tx = NewTransaction::new(
        account.id,
        required.date,
        required.description,
        required.amount,
    );
    tx.tx_type = req.tx_type;
    tx.quantity = req.quantity;
    tx.price_per_unit = req.price_per_unit;
    tx.fees = req.fees;
    tx.is_manual = true;
    tx.external_id = req.external_id.clone();
    tx.native_currency = resolved_currency(req.currency.as_deref(), &account.currency);
    if let Some(resolved) = instrument_fields(account.account_type, req, lookup).await? {
        remember_isin(&mut *conn, &account, &resolved, ctx.now).await?;
        tx.ticker = Some(resolved.ticker);
        tx.name = resolved.name;
        tx.description = resolved.description;
    }

    match req.category_id {
        Some(category_id) => {
            let category = resolve_category(&mut *conn, category_id, member_id).await?;
            tx.category_id = Some(category.id);
            tx.category_manual = true;
            categorize::enrich(&mut tx, &categorization.knowledge_base);
        }
        None => {
            categorize::auto_categorize(&mut tx, categorization);
        }
    }

    let saved = transactions::insert(&mut *conn, &tx, ctx.now).await?;
    recompute_derived_state(&mut *conn, ctx, &account).await?;
    // Java answers with the entity it saved: the figures as entered, not at the column scale.
    let entered = Transaction {
        amount: tx.amount,
        quantity: tx.quantity,
        price_per_unit: tx.price_per_unit,
        fees: tx.fees,
        ..saved
    };
    respond(&mut *conn, &entered, &account).await
}

/// updateTransaction: rewrites a manual row of the member's account; a synced row is refused.
/// Optional fields left null keep their stored value.
pub async fn update_transaction(
    conn: &mut DbHandle<'_>,
    ctx: ManualEntryContext<'_>,
    knowledge_base: &KnowledgeBase,
    (account_id, tx_id): (i64, i64),
    member_id: i64,
    req: &TransactionRequest,
    lookup: impl AsyncFnOnce(&str) -> TickerResult,
) -> AppResult<TransactionResponse> {
    let required = validated(req)?;
    let account = accounts::get_or_throw(&mut *conn, account_id, member_id).await?;
    let mut tx = find_manual_transaction(
        &mut *conn,
        account.id,
        tx_id,
        "Cannot edit a synced transaction",
    )
    .await?;
    validate_fees(req.fees)?;

    tx.date = required.date;
    let previous_description = std::mem::replace(&mut tx.description, required.description);
    tx.amount = required.amount;
    if req.tx_type.is_some() {
        tx.tx_type = req.tx_type;
    }
    if req.quantity.is_some() {
        tx.quantity = req.quantity;
    }
    if req.price_per_unit.is_some() {
        tx.price_per_unit = req.price_per_unit;
    }
    if req.fees.is_some() {
        tx.fees = req.fees;
    }
    if let Some(currency) = req.currency.as_deref().filter(|c| !java_is_blank(c)) {
        tx.native_currency = java_trim(currency).to_uppercase();
    }
    if let Some(resolved) = instrument_fields(account.account_type, req, lookup).await? {
        remember_isin(&mut *conn, &account, &resolved, ctx.now).await?;
        tx.ticker = Some(resolved.ticker);
        tx.name = resolved.name;
        tx.description = resolved.description;
    }
    if tx.description != previous_description {
        // The list displays the normalized label first. Enrichment keeps an existing brand
        // on a miss, so discard the previous merchant before matching the final description.
        tx.merchant_label = None;
        tx.merchant_brand_id = None;
        categorize::enrich(&mut tx, knowledge_base);
    }
    if let Some(category_id) = req.category_id {
        let category = resolve_category(&mut *conn, category_id, member_id).await?;
        tx.category_id = Some(category.id);
        tx.category_manual = true;
    }

    transactions::update(&mut *conn, &tx).await?;
    recompute_derived_state(&mut *conn, ctx, &account).await?;
    // The managed entity, as Java answers: entered figures as entered, stored ones as stored.
    respond(&mut *conn, &tx, &account).await
}

/// mergeTransactions: folds a synced duplicate into the kept row of the member's account.
/// Both rows must be synced and share date, amount and currency; the kept row keeps its id and
/// choices (a manual category from the duplicate wins over an automatic one), fills fields it
/// still lacks, receives every alias and linked reference, and the duplicate is deleted only
/// after all transfers in the caller's transaction.
pub async fn merge_transactions(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    member_id: i64,
    req: &MergeTransactionsRequest,
    now: DateTime<Utc>,
) -> AppResult<TransactionResponse> {
    // Account lock first: sync updates the same account before its transactions, and a merge
    // must see the imported rows after that sync commits.
    let account = accounts::find_by_id_and_member_for_update(&mut *conn, account_id, member_id)
        .await?
        .ok_or_else(accounts::account_not_found)?;
    if !account.is_synced_lbp() {
        return Err(AppError::BadRequest(
            "Duplicate merging is only available for La Banque Postale accounts".to_owned(),
        ));
    }
    if req.keep_id == req.remove_id {
        return Err(AppError::BadRequest(
            "Cannot merge a transaction with itself".to_owned(),
        ));
    }
    // Lock both selected rows in id order so two merges and loan linking serialize without
    // deadlocking. Re-read them after the lock: another request may have deleted one meanwhile.
    let (first_id, second_id) = if req.keep_id < req.remove_id {
        (req.keep_id, req.remove_id)
    } else {
        (req.remove_id, req.keep_id)
    };
    let first = transactions::find_by_id_and_account_for_update(&mut *conn, first_id, account.id)
        .await?
        .ok_or_else(|| AppError::NotFound("Transaction not found".to_owned()))?;
    let second = transactions::find_by_id_and_account_for_update(&mut *conn, second_id, account.id)
        .await?
        .ok_or_else(|| AppError::NotFound("Transaction not found".to_owned()))?;
    let (keep, remove) = if first.id == req.keep_id {
        (first, second)
    } else {
        (second, first)
    };
    if keep.is_manual || remove.is_manual {
        return Err(AppError::BadRequest(
            "Cannot merge a manual transaction".to_owned(),
        ));
    }
    if keep.date != remove.date
        || keep.amount != remove.amount
        || keep.native_currency != remove.native_currency
    {
        return Err(AppError::BadRequest(
            "Transactions to merge must share the same date, amount and currency".to_owned(),
        ));
    }
    let keep_external_id = keep.external_id.clone().ok_or_else(|| {
        AppError::BadRequest("Cannot merge a transaction without an external identifier".to_owned())
    })?;
    let remove_external_id = remove.external_id.clone().ok_or_else(|| {
        AppError::BadRequest("Cannot merge a transaction without an external identifier".to_owned())
    })?;
    if !keep_external_id.starts_with("lbp_") || !remove_external_id.starts_with("lbp_") {
        return Err(AppError::BadRequest(
            "Only La Banque Postale transactions can be merged".to_owned(),
        ));
    }
    let keep_links = peer_loan_link_count(&mut *conn, keep.id).await?;
    let remove_links = peer_loan_link_count(&mut *conn, remove.id).await?;
    if keep_links > 0 && remove_links > 0 {
        return Err(AppError::BadRequest(
            "Both transactions are linked to peer loans; unlink one before merging".to_owned(),
        ));
    }
    if keep_links > 1 || remove_links > 1 {
        return Err(AppError::BadRequest(
            "A transaction is linked to several peer loans; unlink them before merging".to_owned(),
        ));
    }

    let mut merged = keep.clone();
    // The kept row's own manual choices win; a category chosen by hand on the duplicate is
    // carried over when the kept row only had an automatic or no category, and an unset category
    // is always filled. A recurring link or other empty field keeps the same rule.
    let carry_category = if merged.category_manual {
        false
    } else {
        remove.category_manual || (merged.category_id.is_none() && merged.category.is_none())
    };
    if carry_category {
        merged.category_id = remove.category_id;
        merged.category = remove.category.clone();
        merged.category_manual = remove.category_manual;
    }
    if merged.recurring_series_id.is_none() {
        merged.recurring_series_id = remove.recurring_series_id;
    }
    if merged.merchant_label.is_none() {
        merged.merchant_label = remove.merchant_label.clone();
    }
    if merged.merchant_brand_id.is_none() {
        merged.merchant_brand_id = remove.merchant_brand_id;
    }
    if merged.kind.is_none() {
        merged.kind = remove.kind.clone();
    }
    if merged.counterparty.is_none() {
        merged.counterparty = remove.counterparty.clone();
    }
    if merged.external_transaction_id.is_none() {
        merged.external_transaction_id = remove.external_transaction_id.clone();
    }
    if merged.tx_type.is_none() {
        merged.tx_type = remove.tx_type;
    }
    if merged.ticker.is_none() {
        merged.ticker = remove.ticker.clone();
    }
    if merged.name.is_none() {
        merged.name = remove.name.clone();
    }
    if merged.quantity.is_none() {
        merged.quantity = remove.quantity;
    }
    if merged.price_per_unit.is_none() {
        merged.price_per_unit = remove.price_per_unit;
    }
    if merged.fees.is_none() {
        merged.fees = remove.fees;
    }
    if merged.ai_suggested_category_id.is_none() {
        merged.ai_suggested_category_id = remove.ai_suggested_category_id;
        merged.ai_confidence = remove.ai_confidence;
    }
    let merged = transactions::update(&mut *conn, &merged).await?;

    // Move aliases to the kept row, dropping an alias the kept row already has.
    crate::db::query(
        "DELETE FROM transaction_external_id_alias \
         WHERE transaction_id = $2 AND EXISTS ( \
             SELECT 1 FROM transaction_external_id_alias k \
             WHERE k.account_id = transaction_external_id_alias.account_id \
               AND k.external_id = transaction_external_id_alias.external_id \
               AND k.transaction_id = $1)",
    )
    .bind(merged.id)
    .bind(remove.id)
    .execute(&mut *conn)
    .await?;
    crate::db::query(
        "UPDATE transaction_external_id_alias \
         SET transaction_id = $1, merge_confirmed = TRUE WHERE transaction_id = $2",
    )
    .bind(merged.id)
    .bind(remove.id)
    .execute(&mut *conn)
    .await?;
    transactions::record_external_id_alias(
        &mut *conn,
        account.id,
        merged.id,
        &keep_external_id,
        true,
        now,
    )
    .await?;
    transactions::record_external_id_alias(
        &mut *conn,
        account.id,
        merged.id,
        &remove_external_id,
        true,
        now,
    )
    .await?;

    // Every table referencing a transaction is re-pointed before the duplicate is removed.
    crate::db::query(
        "UPDATE peer_loan_terms SET lending_transaction_id = $1 WHERE lending_transaction_id = $2",
    )
    .bind(merged.id)
    .bind(remove.id)
    .execute(&mut *conn)
    .await?;
    crate::db::query(
        "UPDATE peer_loan_repayment SET cash_transaction_id = $1 WHERE cash_transaction_id = $2",
    )
    .bind(merged.id)
    .bind(remove.id)
    .execute(&mut *conn)
    .await?;
    crate::db::query("UPDATE ai_call_log SET transaction_id = $1 WHERE transaction_id = $2")
        .bind(merged.id)
        .bind(remove.id)
        .execute(&mut *conn)
        .await?;

    transactions::delete(&mut *conn, remove.id).await?;
    let link = peer_loan_link_for(&mut *conn, merged.id).await?;
    respond_with_link(&mut *conn, &merged, &account, link).await
}

async fn peer_loan_link_count(db: impl DbExec<'_>, transaction_id: i64) -> sqlx::Result<i64> {
    crate::db::query_scalar(
        "SELECT (SELECT count(*) FROM peer_loan_terms WHERE lending_transaction_id = $1) \
              + (SELECT count(*) FROM peer_loan_repayment WHERE cash_transaction_id = $1)",
    )
    .bind(transaction_id)
    .fetch_one(db)
    .await
}

async fn peer_loan_link_for(
    db: &mut DbHandle<'_>,
    transaction_id: i64,
) -> sqlx::Result<Option<PeerLoanLink>> {
    let lending: Option<(i64, String)> = crate::db::query_as(
        "SELECT a.id, a.name FROM peer_loan_terms t \
         JOIN account a ON a.id = t.account_id AND a.deleted_at IS NULL \
         WHERE t.lending_transaction_id = $1 ORDER BY t.id LIMIT 1",
    )
    .bind(transaction_id)
    .fetch_optional(&mut *db)
    .await?;
    if let Some((account_id, account_name)) = lending {
        return Ok(Some(PeerLoanLink {
            kind: PeerLoanLinkKind::Lending,
            account_id: Some(account_id),
            account_name: Some(account_name),
        }));
    }
    let repayment: Option<(i64, String)> = crate::db::query_as(
        "SELECT a.id, a.name FROM peer_loan_repayment r \
         JOIN account a ON a.id = r.account_id AND a.deleted_at IS NULL \
         WHERE r.cash_transaction_id = $1 ORDER BY r.id LIMIT 1",
    )
    .bind(transaction_id)
    .fetch_optional(&mut *db)
    .await?;
    Ok(repayment.map(|(account_id, account_name)| PeerLoanLink {
        kind: PeerLoanLinkKind::Repayment,
        account_id: Some(account_id),
        account_name: Some(account_name),
    }))
}

/// Unresolved imported lines of the account, with the existing synced rows they could name.
pub async fn list_import_conflicts(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    member_id: i64,
) -> AppResult<Vec<TransactionImportConflictResponse>> {
    let account = accounts::get_or_throw(&mut *conn, account_id, member_id).await?;
    let conflicts = transactions::find_import_conflicts_by_account(&mut *conn, account.id).await?;
    if conflicts.is_empty() {
        return Ok(Vec::new());
    }
    let stored = transactions::find_synced_by_account(&mut *conn, account.id, None).await?;
    let aliases = transactions::find_external_id_aliases_by_account(&mut *conn, account.id).await?;
    let mut responses = Vec::with_capacity(conflicts.len());
    for conflict in conflicts {
        let mut candidates: Vec<i64> = stored
            .iter()
            .filter(|row| {
                !row.is_manual
                    && row
                        .external_id
                        .as_deref()
                        .is_some_and(|id| id.starts_with("lbp_"))
                    && (row.external_id.as_deref() == Some(conflict.external_id.as_str())
                        || (row.date == conflict.date
                            && row.amount == conflict.amount
                            && row.native_currency == conflict.native_currency))
            })
            .map(|row| row.id)
            .collect();
        if let Some(alias) = aliases
            .iter()
            .find(|alias| alias.external_id == conflict.external_id)
            && !candidates.contains(&alias.transaction_id)
            && stored
                .iter()
                .any(|row| row.id == alias.transaction_id && !row.is_manual)
        {
            candidates.push(alias.transaction_id);
        }
        candidates.sort_unstable();
        responses.push(TransactionImportConflictResponse {
            id: conflict.id,
            date: conflict.date,
            description: conflict.description,
            amount: conflict.amount,
            native_currency: conflict.native_currency,
            candidate_transaction_ids: candidates,
        });
    }
    Ok(responses)
}

/// Resolves one incoming line held outside the ledger: attach it to an existing synced row by
/// recording its alias, or create it as a distinct transaction. The conflict row is consumed in
/// the same database transaction.
pub async fn resolve_import_conflict(
    conn: &mut DbHandle<'_>,
    knowledge_base: &KnowledgeBase,
    account_id: i64,
    conflict_id: i64,
    member_id: i64,
    req: &ResolveTransactionImportConflictRequest,
    now: DateTime<Utc>,
) -> AppResult<TransactionResponse> {
    let account = accounts::find_by_id_and_member_for_update(&mut *conn, account_id, member_id)
        .await?
        .ok_or_else(accounts::account_not_found)?;
    if !account.is_synced_lbp() {
        return Err(AppError::BadRequest(
            "Import conflict resolution is only available for La Banque Postale accounts"
                .to_owned(),
        ));
    }
    let conflict =
        transactions::find_import_conflict_by_id_and_account(&mut *conn, conflict_id, account.id)
            .await?
            .ok_or_else(|| AppError::NotFound("Transaction conflict not found".to_owned()))?;
    match req.resolution {
        TransactionImportConflictResolution::Distinct => {
            if transactions::find_by_account_and_external_id(
                &mut *conn,
                account.id,
                &conflict.external_id,
            )
            .await?
            .is_some()
            {
                return Err(AppError::BadRequest(
                    "This identifier already belongs to a stored transaction".to_owned(),
                ));
            }
            transactions::delete_external_id_alias(&mut *conn, account.id, &conflict.external_id)
                .await?;
            let mut draft = NewTransaction::new(
                account.id,
                conflict.date,
                conflict.description,
                conflict.amount,
            );
            draft.external_id = Some(conflict.external_id.clone());
            draft.native_currency = conflict.native_currency.clone();
            let saved = transactions::insert(&mut *conn, &draft, now).await?;
            transactions::record_external_id_alias(
                &mut *conn,
                account.id,
                saved.id,
                &conflict.external_id,
                false,
                now,
            )
            .await?;
            let mut saved = saved;
            if account.is_immediate_debit_card() {
                let drawn_on =
                    transactions::find_card_budget_sources(&mut *conn, account.id).await?;
                transactions::leave_card_copies_out_of_budget(&mut *conn, &account, &drawn_on)
                    .await?;
                saved = transactions::find_by_id_and_account_for_update(
                    &mut *conn, saved.id, account.id,
                )
                .await?
                .unwrap_or(saved);
            }
            transactions::delete_import_conflict(&mut *conn, conflict.id).await?;
            let link = peer_loan_link_for(&mut *conn, saved.id).await?;
            respond_with_link(&mut *conn, &saved, &account, link).await
        }
        TransactionImportConflictResolution::Merge => {
            let keep_id = req.keep_id.ok_or_else(|| {
                AppError::BadRequest("keepId is required to attach the transaction".to_owned())
            })?;
            let mut keep =
                transactions::find_by_id_and_account_for_update(&mut *conn, keep_id, account.id)
                    .await?
                    .ok_or_else(|| AppError::NotFound("Transaction not found".to_owned()))?;
            if keep.is_manual
                || !keep
                    .external_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with("lbp_"))
            {
                return Err(AppError::BadRequest(
                    "Only a synced La Banque Postale transaction can receive this line".to_owned(),
                ));
            }
            let names_keep = (keep.date == conflict.date
                && keep.amount == conflict.amount
                && keep.native_currency == conflict.native_currency)
                || keep.external_id.as_deref() == Some(conflict.external_id.as_str())
                || crate::db::query_scalar::<bool>(
                    "SELECT EXISTS (SELECT 1 FROM transaction_external_id_alias \
                     WHERE account_id = $1 AND external_id = $2 AND transaction_id = $3)",
                )
                .bind(account.id)
                .bind(&conflict.external_id)
                .bind(keep.id)
                .fetch_one(&mut *conn)
                .await?;
            if !names_keep {
                return Err(AppError::BadRequest(
                    "The chosen transaction does not match this incoming line".to_owned(),
                ));
            }
            if let Some(existing) = transactions::find_by_account_and_external_id(
                &mut *conn,
                account.id,
                &conflict.external_id,
            )
            .await?
                && existing.id != keep.id
            {
                return Err(AppError::BadRequest(
                    "This identifier already belongs to another stored transaction".to_owned(),
                ));
            }
            if peer_loan_link_count(&mut *conn, keep.id).await? > 0
                && (keep.date != conflict.date || keep.amount != conflict.amount)
            {
                return Err(AppError::BadRequest(
                    "A peer-loan-linked transaction cannot take a different date or amount"
                        .to_owned(),
                ));
            }
            let description_changed = keep.description != conflict.description;
            keep.date = conflict.date;
            keep.description = conflict.description.clone();
            keep.amount = conflict.amount;
            keep.native_currency = conflict.native_currency.clone();
            if description_changed {
                // The list displays the normalized label first, so discard the previous
                // merchant before matching the final description; the category stays untouched.
                keep.merchant_label = None;
                keep.merchant_brand_id = None;
                categorize::enrich(&mut keep, knowledge_base);
            }
            let saved = transactions::update(&mut *conn, &keep).await?;
            let saved = if account.is_immediate_debit_card() {
                let drawn_on =
                    transactions::find_card_budget_sources(&mut *conn, account.id).await?;
                transactions::leave_card_copies_out_of_budget(&mut *conn, &account, &drawn_on)
                    .await?;
                transactions::find_by_id_and_account_for_update(&mut *conn, saved.id, account.id)
                    .await?
                    .unwrap_or(saved)
            } else {
                saved
            };
            if let Some(current) = saved.external_id.as_deref() {
                transactions::record_external_id_alias(
                    &mut *conn, account.id, saved.id, current, false, now,
                )
                .await?;
            }
            // Move the incoming identifier onto the chosen row, even when it was an alias of
            // another candidate (the member explicitly chose this survivor).
            transactions::delete_external_id_alias(&mut *conn, account.id, &conflict.external_id)
                .await?;
            transactions::record_external_id_alias(
                &mut *conn,
                account.id,
                saved.id,
                &conflict.external_id,
                true,
                now,
            )
            .await?;
            transactions::delete_import_conflict(&mut *conn, conflict.id).await?;
            let link = peer_loan_link_for(&mut *conn, saved.id).await?;
            respond_with_link(&mut *conn, &saved, &account, link).await
        }
    }
}

/// deleteTransaction: removes a manual row of the member's account; a synced row is refused.
pub async fn delete_transaction(
    conn: &mut DbHandle<'_>,
    ctx: ManualEntryContext<'_>,
    account_id: i64,
    tx_id: i64,
    member_id: i64,
) -> AppResult<()> {
    let account = accounts::get_or_throw(&mut *conn, account_id, member_id).await?;
    let tx = find_manual_transaction(
        &mut *conn,
        account.id,
        tx_id,
        "Cannot delete a synced transaction",
    )
    .await?;
    transactions::delete(&mut *conn, tx.id).await?;
    recompute_derived_state(&mut *conn, ctx, &account).await
}

/// Only a manual account derives state from its rows: an investment one its holdings, a ledger
/// one its balance and history. A valued account (SCPI, property, crowdfunding, employee
/// savings) keeps its valuation, and a synced one its provider's figures.
pub async fn recompute_derived_state(
    conn: &mut DbHandle<'_>,
    ctx: ManualEntryContext<'_>,
    account: &Account,
) -> AppResult<()> {
    if !account.is_manual {
        return Ok(());
    }
    if account.account_type.is_investment() {
        holding_compute::recompute_holdings(&mut *conn, account.id, ctx.now).await?;
    } else if account.account_type.is_ledger() {
        let balance = manual_ledger::compute_manual_ledger_balance(
            &mut *conn, account, ctx.prices, ctx.today,
        )
        .await?;
        accounts::set_balance(&mut *conn, account.id, balance, None, ctx.now).await?;
        let rebalanced = Account {
            current_balance: balance,
            ..account.clone()
        };
        manual_ledger::reconstruct_snapshots_from_db(
            &mut *conn,
            &rebalanced,
            ctx.prices,
            ctx.today,
            ctx.now,
        )
        .await?;
    }
    Ok(())
}
