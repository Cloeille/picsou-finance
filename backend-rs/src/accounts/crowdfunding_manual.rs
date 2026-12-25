//! Loans a member records by hand in a `CROWDFUNDING` account no connector imports into: a
//! platform Picsou has no connector for. The schedule is generated from the loan's terms
//! (`ledger::crowdfunding_schedule`) and the member marks its instalments as paid, in order. The
//! account's value stays the member's own: nothing here touches its balance or its history.

use axum::extract::State;
use axum::http::StatusCode;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::AppState;
use crate::accounts::crowdfunding_loans::{LoanDetail, load_detail};
use crate::auth::Auth;
use crate::db::{AsDbHandle, DbTx};
use crate::error::{AppError, AppResult};
use crate::http::json::{Errors, Json, Path, Validate};
use crate::ledger::accounts;
use crate::ledger::crowdfunding_loans::{self, InstalmentRecord, LoanRecord, Product, Provider};
use crate::ledger::crowdfunding_schedule::{self, PAID, Repayment, SCHEDULED, Terms};
use crate::ledger::model::{Account, AccountType};
use crate::routes::Routes;
use crate::wealth::validation::{decimal_max_msg, decimal_min, decimal_min_msg, digits};

pub fn register(routes: &mut Routes) {
    routes
        .post("/api/accounts/{id}/loans", create)
        .put("/api/accounts/{id}/loans/{loanId}", update)
        .delete("/api/accounts/{id}/loans/{loanId}", delete)
        .put(
            "/api/accounts/{id}/loans/{loanId}/instalments/{number}",
            set_paid,
        );
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualLoanRequest {
    pub name: Option<String>,
    pub invested_eur: Option<Decimal>,
    /// Annual, in percent.
    pub rate_percent: Option<Decimal>,
    /// The day the loan starts earning interest.
    pub start_on: Option<NaiveDate>,
    pub maturity_on: Option<NaiveDate>,
    pub repayment: Option<Repayment>,
    /// Paid by the platform with the last instalment.
    pub bonus_eur: Option<Decimal>,
}

impl Validate for ManualLoanRequest {
    fn validate(&self, errors: &mut Errors) {
        errors.not_blank("name", self.name.as_deref());
        errors.size("name", self.name.as_deref().map(str::trim), 0, 255);
        errors.not_null("investedEur", self.invested_eur.as_ref());
        decimal_min_msg(
            errors,
            "investedEur",
            self.invested_eur,
            "0.01",
            Some("The amount invested must be greater than zero"),
        );
        digits(
            errors,
            "investedEur",
            self.invested_eur,
            12,
            2,
            Some("The amount invested is too large"),
        );
        errors.not_null("ratePercent", self.rate_percent.as_ref());
        decimal_min(errors, "ratePercent", self.rate_percent, "0");
        decimal_max_msg(
            errors,
            "ratePercent",
            self.rate_percent,
            "100",
            Some("The rate is too high"),
        );
        digits(
            errors,
            "ratePercent",
            self.rate_percent,
            3,
            4,
            Some("The rate has too many digits"),
        );
        errors.not_null("startOn", self.start_on.as_ref());
        errors.not_null("maturityOn", self.maturity_on.as_ref());
        if let (Some(start), Some(maturity)) = (self.start_on, self.maturity_on)
            && maturity <= start
        {
            errors.add(
                "maturityOn",
                errors.default_message(
                    "The maturity must be after the start date",
                    "L'échéance doit être après la date de début",
                ),
            );
        }
        errors.not_null("repayment", self.repayment.as_ref());
        decimal_min(errors, "bonusEur", self.bonus_eur, "0");
        digits(
            errors,
            "bonusEur",
            self.bonus_eur,
            12,
            2,
            Some("The bonus is too large"),
        );
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalmentPaidRequest {
    pub paid: Option<bool>,
    /// The day it was paid; its due date when absent.
    pub paid_on: Option<NaiveDate>,
}

impl Validate for InstalmentPaidRequest {
    fn validate(&self, errors: &mut Errors) {
        errors.not_null("paid", self.paid.as_ref());
    }
}

fn bad(message: &str) -> AppError {
    AppError::BadRequest(message.to_owned())
}

fn loan_not_found() -> AppError {
    AppError::NotFound("Loan not found".to_owned())
}

/// The member's own account, refused unless it is a crowdfunding account no connector imports
/// into: an import rewrites the account's lines and judges its loans `stale` by its last run.
/// A manual account's `provider` is the platform's name as the member typed it, not a connector.
/// The account, locked for the rest of the transaction: a loan's read and its write are never
/// interleaved with another write to the account's loans.
async fn manual_account(tx: &mut DbTx<'_>, id: i64, member_id: i64) -> AppResult<Account> {
    // The owner's: a crowdfunding account takes no co-owner (ownership shares are refused on it).
    let account = accounts::lock_or_throw(&mut *tx, id, member_id).await?;
    if account.account_type != AccountType::Crowdfunding {
        return Err(bad("Loans can only be recorded in a crowdfunding account"));
    }
    let imported = !account.is_manual
        || account.last_synced_at.is_some()
        || crowdfunding_loans::has_imported(&mut *tx, account.id).await?;
    if imported {
        return Err(bad(
            "This account is imported by a connector: its loans come from the import",
        ));
    }
    Ok(account)
}

fn terms(req: &ManualLoanRequest) -> AppResult<Terms> {
    let (
        Some(invested_eur),
        Some(rate_percent),
        Some(start_on),
        Some(maturity_on),
        Some(repayment),
    ) = (
        req.invested_eur,
        req.rate_percent,
        req.start_on,
        req.maturity_on,
        req.repayment,
    )
    else {
        return Err(bad("The loan's terms are incomplete"));
    };
    Ok(Terms {
        invested_eur,
        rate_percent,
        start_on,
        maturity_on,
        repayment,
        bonus_eur: req.bonus_eur.unwrap_or_default(),
    })
}

fn record(
    req: &ManualLoanRequest,
    terms: &Terms,
    project_key: String,
    instalments: Vec<InstalmentRecord>,
) -> LoanRecord {
    LoanRecord {
        product: Product::Operation,
        project_key,
        name: req.name.as_deref().unwrap_or_default().trim().to_owned(),
        status: None,
        rate_percent: Some(terms.rate_percent),
        collected_on: Some(terms.start_on),
        maturity_on: Some(terms.maturity_on),
        invested_eur: terms.invested_eur,
        capital_repaid_eur: Decimal::ZERO,
        repaid: false,
        late: false,
        instalments,
    }
}

async fn create(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
    Json(req): Json<ManualLoanRequest>,
) -> AppResult<(StatusCode, axum::Json<LoanDetail>)> {
    let terms = terms(&req)?;
    let schedule = crowdfunding_schedule::generate(&terms, &[]).map_err(|e| bad(e.message()))?;
    // The key only has to be unique in the account: the member may record two loans to one project.
    let key = format!("manual-{}", uuid::Uuid::new_v4().simple());
    let loan = record(&req, &terms, key, schedule);
    let mut tx = state.db.begin().await?;
    let account = manual_account(&mut tx, id, auth.member_id).await?;
    let loan_id = crowdfunding_loans::save_manual(
        &mut tx.as_handle(),
        account.id,
        None,
        &loan,
        state.clock.now(),
    )
    .await?
    .ok_or_else(loan_not_found)?;
    tx.commit().await?;
    let detail = load_detail(&state.db, &account, loan_id, state.clock.today()).await?;
    Ok((StatusCode::CREATED, axum::Json(detail)))
}

/// The manual loan `loan_id` of the account and its schedule.
async fn manual_loan(
    tx: &mut DbTx<'_>,
    account: &Account,
    loan_id: i64,
    today: NaiveDate,
) -> AppResult<(crowdfunding_loans::StoredLoan, Vec<InstalmentRecord>)> {
    let loan = crowdfunding_loans::find_one(&mut *tx, account.id, loan_id)
        .await?
        .filter(|loan| loan.provider == Provider::Manual)
        .ok_or_else(loan_not_found)?;
    let mut instalments =
        crowdfunding_loans::instalments(&mut *tx, account.id, Some(loan.id)).await?;
    // As the reads show it: what fell due is paid, so a write keeps it paid.
    let mut loans = [loan];
    super::crowdfunding_loans::settle_manual(&mut loans, &mut instalments, today);
    let [loan] = loans;
    Ok((
        loan,
        instalments
            .into_iter()
            .map(|line| line.instalment)
            .collect(),
    ))
}

/// New terms for the loan: the instalments already paid stay as they were, the ones still owed
/// are regenerated on the capital they left.
async fn update(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, loan_id)): Path<(i64, i64)>,
    Json(req): Json<ManualLoanRequest>,
) -> AppResult<axum::Json<LoanDetail>> {
    let terms = terms(&req)?;
    let mut tx = state.db.begin().await?;
    let account = manual_account(&mut tx, id, auth.member_id).await?;
    let (stored, schedule) = manual_loan(&mut tx, &account, loan_id, state.clock.today()).await?;
    let paid: Vec<InstalmentRecord> = schedule.into_iter().filter(|line| line.paid).collect();
    let schedule = crowdfunding_schedule::generate(&terms, &paid).map_err(|e| bad(e.message()))?;
    let loan = record(&req, &terms, stored.project_key, schedule);
    save(&state, tx, &account, stored.id, &loan).await
}

async fn delete(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, loan_id)): Path<(i64, i64)>,
) -> AppResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    let account = manual_account(&mut tx, id, auth.member_id).await?;
    if !crowdfunding_loans::delete_manual(&mut tx.as_handle(), account.id, loan_id).await? {
        return Err(loan_not_found());
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Marks an instalment paid (the first one still owed) or back to owed (the last one paid), so the
/// paid instalments are always the first ones and editing the loan regenerates only the rest.
async fn set_paid(
    State(state): State<AppState>,
    auth: Auth,
    Path((id, loan_id, number)): Path<(i64, i64, i32)>,
    Json(req): Json<InstalmentPaidRequest>,
) -> AppResult<axum::Json<LoanDetail>> {
    let today = state.clock.today();
    let mut tx = state.db.begin().await?;
    let account = manual_account(&mut tx, id, auth.member_id).await?;
    let (stored, mut schedule) = manual_loan(&mut tx, &account, loan_id, today).await?;
    let paid = req.paid.unwrap_or_default();
    let index = schedule
        .iter()
        .position(|line| line.number == Some(number))
        .ok_or_else(|| AppError::NotFound("Instalment not found".to_owned()))?;
    let first_owed = schedule.iter().position(|line| !line.paid);
    let last_paid = schedule.iter().rposition(|line| line.paid);
    // A payment is dated after the loan started and after the payment before it: both, since an
    // edit may move the start past a payment already made.
    let earliest = [
        last_paid.and_then(|i| schedule[i].paid_on),
        stored.collected_on,
    ]
    .into_iter()
    .flatten()
    .max();
    let line = &mut schedule[index];
    if paid {
        if line.paid {
            return Err(bad("This instalment is already paid"));
        }
        if first_owed != Some(index) {
            return Err(bad("Mark the earlier instalments as paid first"));
        }
        // Unsaid, the due date, or today for an instalment paid ahead of it: the server's
        // today, so a browser in another time zone never sends a date it would refuse.
        let paid_on = req
            .paid_on
            .unwrap_or_else(|| line.due_on.map_or(today, |due| due.min(today)));
        if paid_on > today {
            return Err(bad("The payment date cannot be in the future"));
        }
        if earliest.is_some_and(|earliest| paid_on < earliest) {
            return Err(bad(
                "The payment date cannot be before the loan's start or the previous payment",
            ));
        }
        line.paid = true;
        line.paid_on = Some(paid_on);
        line.status = PAID.to_owned();
    } else {
        if !line.paid {
            return Err(bad("This instalment is not paid"));
        }
        if last_paid != Some(index) {
            return Err(bad("Mark the later instalments as not paid first"));
        }
        // Due, the platform paid it: only one marked paid ahead of its due date goes back.
        if line.due_on.is_none_or(|due| due <= today) {
            return Err(bad(
                "An instalment is paid on its due date: only an early payment can be undone",
            ));
        }
        line.paid = false;
        line.paid_on = None;
        line.status = SCHEDULED.to_owned();
    }
    let loan = LoanRecord {
        product: stored.product,
        project_key: stored.project_key.clone(),
        name: stored.name.clone(),
        status: None,
        rate_percent: stored.rate_percent,
        collected_on: stored.collected_on,
        maturity_on: stored.maturity_on,
        invested_eur: stored.invested_eur,
        capital_repaid_eur: Decimal::ZERO,
        repaid: false,
        late: false,
        instalments: schedule,
    };
    save(&state, tx, &account, stored.id, &loan).await
}

async fn save(
    state: &AppState,
    mut tx: DbTx<'_>,
    account: &Account,
    loan_id: i64,
    loan: &LoanRecord,
) -> AppResult<axum::Json<LoanDetail>> {
    crowdfunding_loans::save_manual(
        &mut tx.as_handle(),
        account.id,
        Some(loan_id),
        loan,
        state.clock.now(),
    )
    .await?
    .ok_or_else(loan_not_found)?;
    tx.commit().await?;
    load_detail(&state.db, account, loan_id, state.clock.today())
        .await
        .map(axum::Json)
}
