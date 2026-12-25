//! The loans of a `CROWDFUNDING` account and their schedules, as the platform last reported them.
//!
//! A loan is a product and a project key, the identity of its line in the account, and belongs to
//! the account: removing the account removes its loans. Each import writes every loan it read,
//! finished ones included, and rewrites their instalments; a loan it did not read is kept with
//! its paid instalments, not the ones still scheduled, which would turn overdue unread. Only what
//! the platform reports is stored: the interest received, the gain and the capital still owed are
//! computed on read (`accounts::crowdfunding_loans`).

use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

use crate::db::{self, DbExec, DbFromRow, DbHandle};

use crate::ledger::model::UnknownVariant;
pub use crate::ledger::model::{LoanProduct as Product, LoanProvider as Provider};

impl Product {
    /// The product a platform names, in any case. Another product is one variant of
    /// [`Product`]: the column has no CHECK.
    pub fn parse(value: &str) -> Result<Self, UnknownVariant> {
        value.trim().to_uppercase().parse()
    }
}

/// One loan as an import read it.
#[derive(Debug, Clone, PartialEq)]
pub struct LoanRecord {
    pub product: Product,
    /// The platform's own key for the project, whatever it is (La Première Brique: the project
    /// name's key; another platform may use its property id).
    pub project_key: String,
    pub name: String,
    /// The platform's word for the loan, when it gives one.
    pub status: Option<String>,
    pub rate_percent: Option<Decimal>,
    pub collected_on: Option<NaiveDate>,
    pub maturity_on: Option<NaiveDate>,
    pub invested_eur: Decimal,
    pub capital_repaid_eur: Decimal,
    pub repaid: bool,
    pub late: bool,
    /// Paid and scheduled, in the platform's order.
    pub instalments: Vec<InstalmentRecord>,
}

/// One instalment, paid or scheduled; the amounts are gross of tax.
#[derive(Debug, Clone, Default, PartialEq, DbFromRow)]
pub struct InstalmentRecord {
    pub number: Option<i32>,
    pub status: String,
    pub paid: bool,
    pub due_on: Option<NaiveDate>,
    pub paid_on: Option<NaiveDate>,
    pub amount_eur: Option<Decimal>,
    pub capital_owed_before_eur: Option<Decimal>,
    pub capital_eur: Option<Decimal>,
    pub interest_eur: Option<Decimal>,
    pub bonus_eur: Option<Decimal>,
    pub penalty_eur: Option<Decimal>,
    pub extended: bool,
}

impl InstalmentRecord {
    /// Still owed: not paid and scheduled, exactly "Programmée" at La Première Brique (as the
    /// sidecar compares it). An unpaid line with any other status, such as a cancelled one, is
    /// not counted as due.
    /// A manual loan's instalment still owed carries `crowdfunding_schedule::SCHEDULED`.
    pub fn is_scheduled(&self) -> bool {
        !self.paid
            && matches!(
                self.status.trim().to_lowercase().as_str(),
                "programmée" | "scheduled"
            )
    }
}

/// A stored loan.
#[derive(Debug, Clone, DbFromRow)]
pub struct StoredLoan {
    pub id: i64,
    pub provider: Provider,
    pub product: Product,
    pub project_key: String,
    pub name: String,
    pub status: Option<String>,
    pub rate_percent: Option<Decimal>,
    pub collected_on: Option<NaiveDate>,
    pub maturity_on: Option<NaiveDate>,
    pub invested_eur: Decimal,
    pub capital_repaid_eur: Decimal,
    pub repaid: bool,
    pub late: bool,
    pub last_synced_at: DateTime<Utc>,
}

/// A stored instalment and the loan it belongs to.
#[derive(Debug, Clone, DbFromRow)]
pub struct StoredInstalment {
    pub loan_id: i64,
    #[db(flatten)]
    pub instalment: InstalmentRecord,
}

const LOAN_COLUMNS: &str = "id, provider, product, project_key, name, status, rate_percent, \
     collected_on, maturity_on, invested_eur, capital_repaid_eur, repaid, late, last_synced_at";
const INSTALMENT_COLUMNS: &str = "i.loan_id, i.number, i.status, i.paid, i.due_on, i.paid_on, \
     i.amount_eur, i.capital_owed_before_eur, i.capital_eur, i.interest_eur, i.bonus_eur, \
     i.penalty_eur, i.extended";

/// Writes each loan of `account_id` and replaces its instalments.
pub async fn write(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    provider: Provider,
    loans: &[LoanRecord],
    synced_at: DateTime<Utc>,
) -> sqlx::Result<()> {
    let mut written: Vec<i64> = Vec::with_capacity(loans.len());
    for loan in loans {
        let loan_id: i64 = db::query_scalar(
            "INSERT INTO crowdfunding_loan (account_id, provider, product, project_key, name, \
             status, rate_percent, collected_on, maturity_on, invested_eur, capital_repaid_eur, \
             repaid, late, last_synced_at, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $14, $14) \
             ON CONFLICT (account_id, product, project_key) DO UPDATE SET \
             provider = EXCLUDED.provider, name = EXCLUDED.name, status = EXCLUDED.status, \
             rate_percent = EXCLUDED.rate_percent, collected_on = EXCLUDED.collected_on, \
             maturity_on = EXCLUDED.maturity_on, invested_eur = EXCLUDED.invested_eur, \
             capital_repaid_eur = EXCLUDED.capital_repaid_eur, \
             repaid = CASE WHEN $15 THEN (crowdfunding_loan.repaid OR EXCLUDED.repaid) \
             ELSE EXCLUDED.repaid END, \
             late = CASE WHEN $15 AND NOT (crowdfunding_loan.repaid OR EXCLUDED.repaid) \
             THEN crowdfunding_loan.late ELSE EXCLUDED.late END, \
             last_synced_at = CASE WHEN $15 THEN crowdfunding_loan.last_synced_at \
             ELSE EXCLUDED.last_synced_at END, \
             updated_at = EXCLUDED.updated_at \
             RETURNING id",
        )
        .bind(account_id)
        .bind(provider.as_str())
        .bind(loan.product.as_str())
        .bind(&loan.project_key)
        .bind(&loan.name)
        .bind(&loan.status)
        .bind(loan.rate_percent)
        .bind(loan.collected_on)
        .bind(loan.maturity_on)
        .bind(loan.invested_eur)
        .bind(loan.capital_repaid_eur)
        .bind(loan.repaid)
        .bind(loan.late)
        .bind(synced_at)
        .bind(loan.instalments.is_empty())
        .fetch_one(&mut *conn)
        .await?;
        written.push(loan_id);
        // A loan the read gave no schedule row for is one the export did not cover, not a loan
        // without instalments: its stored schedule, paid history included, its late flag (unless
        // it is repaid) and its sync time stay, so the read side shows it stale; a repaid loan
        // never turns running again on such a read.
        if loan.instalments.is_empty() {
            continue;
        }
        db::query("DELETE FROM crowdfunding_instalment WHERE loan_id = $1")
            .bind(loan_id)
            .execute(&mut *conn)
            .await?;
        for line in &loan.instalments {
            db::query(
                "INSERT INTO crowdfunding_instalment (loan_id, number, status, paid, due_on, \
                 paid_on, amount_eur, capital_owed_before_eur, capital_eur, interest_eur, \
                 bonus_eur, penalty_eur, extended) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
            )
            .bind(loan_id)
            .bind(line.number)
            .bind(&line.status)
            .bind(line.paid)
            .bind(line.due_on)
            .bind(line.paid_on)
            .bind(line.amount_eur)
            .bind(line.capital_owed_before_eur)
            .bind(line.capital_eur)
            .bind(line.interest_eur)
            .bind(line.bonus_eur)
            .bind(line.penalty_eur)
            .bind(line.extended)
            .execute(&mut *conn)
            .await?;
        }
    }
    // The loans this read did not list keep their paid instalments only, and are no longer late:
    // nothing scheduled is left to be late on. A read that lists no loan, or brings no schedule
    // row at all, is far more likely a short export than a portfolio gone: it leaves the loans it
    // did not list as they were.
    if loans.iter().all(|loan| loan.instalments.is_empty()) {
        return Ok(());
    }
    let stored: Vec<i64> =
        db::query_scalar("SELECT id FROM crowdfunding_loan WHERE account_id = $1")
            .bind(account_id)
            .fetch_all(&mut *conn)
            .await?;
    for loan_id in stored.into_iter().filter(|id| !written.contains(id)) {
        db::query("DELETE FROM crowdfunding_instalment WHERE loan_id = $1 AND paid = $2")
            .bind(loan_id)
            .bind(false)
            .execute(&mut *conn)
            .await?;
        db::query("UPDATE crowdfunding_loan SET late = $1, updated_at = $2 WHERE id = $3")
            .bind(false)
            .bind(synced_at)
            .bind(loan_id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// The account's loans, by name (the same order on both engines, whatever their collation).
pub async fn find_by_account<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
) -> sqlx::Result<Vec<StoredLoan>> {
    let mut loans: Vec<StoredLoan> = db::query_as(&format!(
        "SELECT {LOAN_COLUMNS} FROM crowdfunding_loan WHERE account_id = $1"
    ))
    .bind(account_id)
    .fetch_all(db)
    .await?;
    loans.sort_by_cached_key(|loan| (loan.name.to_lowercase(), loan.id));
    Ok(loans)
}

/// One loan of the account.
pub async fn find_one<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    loan_id: i64,
) -> sqlx::Result<Option<StoredLoan>> {
    db::query_as(&format!(
        "SELECT {LOAN_COLUMNS} FROM crowdfunding_loan WHERE account_id = $1 AND id = $2"
    ))
    .bind(account_id)
    .bind(loan_id)
    .fetch_optional(db)
    .await
}

/// The instalments of the account's loans (of one loan when `loan_id` is set), loan by loan, then
/// by due date and rank, the undated ones last on both engines.
pub async fn instalments<'e>(
    db: impl DbExec<'e>,
    account_id: i64,
    loan_id: Option<i64>,
) -> sqlx::Result<Vec<StoredInstalment>> {
    db::query_as(&format!(
        "SELECT {INSTALMENT_COLUMNS} FROM crowdfunding_instalment i \
         JOIN crowdfunding_loan l ON l.id = i.loan_id \
         WHERE l.account_id = $1 AND ($2 IS NULL OR l.id = $2) \
         ORDER BY i.loan_id, i.due_on IS NULL, i.due_on, i.number IS NULL, i.number, i.id"
    ))
    .bind(account_id)
    .bind(loan_id)
    .fetch_all(db)
    .await
}

/// Writes a loan the member recorded by hand (`Provider::Manual`): inserts it when `loan_id` is
/// None, otherwise rewrites that loan of the account, and replaces its whole schedule. Its
/// capital repaid and `repaid` follow from the paid instalments; a manual loan is never late.
/// Returns the loan's id, or None when `loan_id` is not a manual loan of the account.
pub async fn save_manual(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    loan_id: Option<i64>,
    loan: &LoanRecord,
    saved_at: DateTime<Utc>,
) -> sqlx::Result<Option<i64>> {
    let capital_repaid: Decimal = loan
        .instalments
        .iter()
        .filter(|line| line.paid)
        .filter_map(|line| line.capital_eur)
        .sum();
    let repaid = !loan.instalments.is_empty() && loan.instalments.iter().all(|line| line.paid);
    let id: Option<i64> = match loan_id {
        None => Some(
            db::query_scalar(
                "INSERT INTO crowdfunding_loan (account_id, provider, product, project_key, name, \
                 status, rate_percent, collected_on, maturity_on, invested_eur, \
                 capital_repaid_eur, repaid, late, last_synced_at, created_at, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $14, $14) \
                 RETURNING id",
            )
            .bind(account_id)
            .bind(Provider::Manual.as_str())
            .bind(loan.product.as_str())
            .bind(&loan.project_key)
            .bind(&loan.name)
            .bind(&loan.status)
            .bind(loan.rate_percent)
            .bind(loan.collected_on)
            .bind(loan.maturity_on)
            .bind(loan.invested_eur)
            .bind(capital_repaid)
            .bind(repaid)
            .bind(false)
            .bind(saved_at)
            .fetch_one(&mut *conn)
            .await?,
        ),
        Some(loan_id) => {
            db::query_scalar(
                "UPDATE crowdfunding_loan SET name = $1, rate_percent = $2, collected_on = $3, \
                 maturity_on = $4, invested_eur = $5, capital_repaid_eur = $6, repaid = $7, \
                 last_synced_at = $8, updated_at = $8 \
                 WHERE id = $9 AND account_id = $10 AND provider = $11 RETURNING id",
            )
            .bind(&loan.name)
            .bind(loan.rate_percent)
            .bind(loan.collected_on)
            .bind(loan.maturity_on)
            .bind(loan.invested_eur)
            .bind(capital_repaid)
            .bind(repaid)
            .bind(saved_at)
            .bind(loan_id)
            .bind(account_id)
            .bind(Provider::Manual.as_str())
            .fetch_optional(&mut *conn)
            .await?
        }
    };
    let Some(id) = id else {
        return Ok(None);
    };
    db::query("DELETE FROM crowdfunding_instalment WHERE loan_id = $1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    for line in &loan.instalments {
        db::query(
            "INSERT INTO crowdfunding_instalment (loan_id, number, status, paid, due_on, \
             paid_on, amount_eur, capital_owed_before_eur, capital_eur, interest_eur, \
             bonus_eur, penalty_eur, extended) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        )
        .bind(id)
        .bind(line.number)
        .bind(&line.status)
        .bind(line.paid)
        .bind(line.due_on)
        .bind(line.paid_on)
        .bind(line.amount_eur)
        .bind(line.capital_owed_before_eur)
        .bind(line.capital_eur)
        .bind(line.interest_eur)
        .bind(line.bonus_eur)
        .bind(line.penalty_eur)
        .bind(line.extended)
        .execute(&mut *conn)
        .await?;
    }
    Ok(Some(id))
}

/// Removes a manual loan of the account and its schedule; false when there is no such loan.
pub async fn delete_manual(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    loan_id: i64,
) -> sqlx::Result<bool> {
    let found: Option<i64> = db::query_scalar(
        "SELECT id FROM crowdfunding_loan WHERE id = $1 AND account_id = $2 AND provider = $3",
    )
    .bind(loan_id)
    .bind(account_id)
    .bind(Provider::Manual.as_str())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(id) = found else {
        return Ok(false);
    };
    db::query("DELETE FROM crowdfunding_instalment WHERE loan_id = $1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    db::query("DELETE FROM crowdfunding_loan WHERE id = $1")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(true)
}

/// Whether the account holds a loan another provider than `Manual` wrote (a connector's import).
pub async fn has_imported<'e>(db: impl DbExec<'e>, account_id: i64) -> sqlx::Result<bool> {
    let count: i64 = db::query_scalar(
        "SELECT COUNT(*) FROM crowdfunding_loan WHERE account_id = $1 AND provider <> $2",
    )
    .bind(account_id)
    .bind(Provider::Manual.as_str())
    .fetch_one(db)
    .await?;
    Ok(count > 0)
}
