//! POST /mcp/hooks/transactions: one plain REST call that records a payment on a manual account,
//! for automations that cannot speak MCP (iOS Shortcuts on a bank SMS or an Apple Pay payment).
//! It lives under /mcp/** so an access key still authenticates nothing under /api/**, and it
//! reuses the manual-entry service, so the automatic categorization runs as in the UI.

use std::sync::LazyLock;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::AppState;
use crate::auth::Auth;
use crate::budget::envelopes::{self, BudgetResponse};
use crate::db::AsDbHandle;
use crate::error::{AppError, AppResult};
use crate::http::json::{Errors, Json, Validate};
use crate::ledger::manual_transactions::{
    self, ManualEntryContext, TransactionRequest, TransactionResponse,
};
use crate::ledger::model::{Account, AccountType};
use crate::ledger::{accounts, categorize, transactions};

pub const PATH: &str = "/mcp/hooks/transactions";
const SCOPE: &str = "transactions:write";
/// Stored as `hook:<idempotencyKey>` so a key never collides with an importer's external id.
const EXTERNAL_ID_PREFIX: &str = "hook:";
const MAX_KEY: usize = 64;
/// `transaction.amount` is NUMERIC(20,8): twelve integer digits.
const MAX_AMOUNT_DIGITS: u32 = 12;

static CURRENCY: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new("^[A-Za-z]{3}$").expect("regex"));

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookRequest {
    account_id: Option<i64>,
    date: Option<NaiveDate>,
    amount: Option<Decimal>,
    description: Option<String>,
    currency: Option<String>,
    idempotency_key: Option<String>,
}

impl Validate for HookRequest {
    fn validate(&self, errors: &mut Errors) {
        errors
            .not_null("accountId", self.account_id.as_ref())
            .not_null("amount", self.amount.as_ref())
            .not_blank("description", self.description.as_deref())
            .size("description", self.description.as_deref(), 1, 255)
            .not_blank("idempotencyKey", self.idempotency_key.as_deref())
            .size(
                "idempotencyKey",
                self.idempotency_key.as_deref(),
                1,
                MAX_KEY,
            )
            .pattern(
                "currency",
                self.currency.as_deref(),
                &CURRENCY,
                "must be a three-letter ISO 4217 code",
            );
        let max = Decimal::from(10i64.pow(MAX_AMOUNT_DIGITS));
        if let Some(amount) = self.amount
            && (amount.is_zero() || amount.abs() >= max)
        {
            errors.add("amount", "must be non-zero and below 10^12");
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookResponse {
    transaction: TransactionResponse,
    /// The envelope covering the assigned category this cycle, when there is one.
    envelope: Option<BudgetResponse>,
}

/// 201 with the new row, or 200 with the row already recorded under the same idempotency key, so
/// an automation that fires twice for one payment never books it twice.
pub async fn add(
    State(state): State<AppState>,
    auth: Auth,
    Json(req): Json<HookRequest>,
) -> AppResult<Response> {
    if !state.config.mcp_enabled {
        return Ok(crate::http::not_found(PATH));
    }
    if !auth.has_scope(SCOPE) {
        return Err(AppError::Forbidden(format!(
            "Missing required scope: {SCOPE}"
        )));
    }
    let member_id = auth.member_id;
    let account =
        accounts::get_or_throw(&state.db, req.account_id.unwrap_or_default(), member_id).await?;
    if !account.is_manual
        || !account.account_type.is_ledger()
        || account.account_type == AccountType::Loan
    {
        // A synced account gets the same payment from its bank later; a manual investment, valued
        // asset, or loan (whose balance tracks amortized principal, not a transaction sum) has no
        // cash ledger for the row to move.
        return Err(AppError::BadRequest(
            "Transactions can only be added to a manual cash account".into(),
        ));
    }
    let external_id = format!(
        "{EXTERNAL_ID_PREFIX}{}",
        req.idempotency_key.as_deref().unwrap_or_default().trim()
    );
    if let Some(existing) = recorded(&state, &account, &external_id).await? {
        return respond(&state, member_id, StatusCode::OK, existing).await;
    }

    let today = state.clock.today();
    let entry = TransactionRequest {
        date: Some(req.date.unwrap_or(today)),
        description: req.description,
        amount: req.amount,
        currency: req.currency,
        external_id: Some(external_id.clone()),
        ..TransactionRequest::default()
    };
    let kb = state.ledger.knowledge_base(&state.db).await?;
    let categorization =
        categorize::load_context(&state.db, kb, member_id, state.clock.now()).await?;
    // Fetch first, then write: the FX rate of a foreign-currency row is read before the writer
    // opens, as the UI's manual entry does.
    crate::accounts::service::prefetch_entry_prices(&state, account.id, member_id, &entry, None)
        .await?;
    let ctx = ManualEntryContext {
        prices: &*state.ledger.prices,
        today,
        now: state.clock.now(),
        zone: state.clock.zone(),
    };
    let mut tx = state.db.begin().await?;
    let added = manual_transactions::add_transaction(
        &mut tx.as_handle(),
        ctx,
        &categorization,
        account.id,
        member_id,
        &entry,
        async |isin: &str| crate::ledger::instrument::TickerResult {
            ticker: isin.to_owned(),
            name: None,
        },
    )
    .await;
    match added {
        Ok(transaction) => {
            tx.commit().await?;
            respond(&state, member_id, StatusCode::CREATED, transaction).await
        }
        Err(error) => {
            tx.rollback().await?;
            // Two calls racing on one key: the unique (account_id, external_id) index let one
            // through, and the loser answers with the winner's row.
            match recorded(&state, &account, &external_id).await? {
                Some(existing) => respond(&state, member_id, StatusCode::OK, existing).await,
                None => Err(error),
            }
        }
    }
}

async fn recorded(
    state: &AppState,
    account: &Account,
    external_id: &str,
) -> AppResult<Option<TransactionResponse>> {
    match transactions::find_by_account_and_external_id(&state.db, account.id, external_id).await? {
        Some(row) => Ok(Some(
            manual_transactions::respond(&state.db, &row, account).await?,
        )),
        None => Ok(None),
    }
}

async fn respond(
    state: &AppState,
    member_id: i64,
    status: StatusCode,
    transaction: TransactionResponse,
) -> AppResult<Response> {
    let envelope = match transaction.category_id {
        Some(category_id) => envelopes::covering(state, member_id, category_id).await?,
        None => None,
    };
    Ok((
        status,
        axum::Json(HookResponse {
            transaction,
            envelope,
        }),
    )
        .into_response())
}
