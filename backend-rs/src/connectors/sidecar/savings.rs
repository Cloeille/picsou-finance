//! Standard import for employee savings connectors with a non-rotating
//! `/positions` list. A provider with token rotation or additional writes
//! implements its own strategy and can still use PlanRules and portfolio.

use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::json;

use super::plans::{PlanData, PlanRules, PreparedPlan};
use super::portfolio::{self, PortfolioAccount};
use super::{JobResult, SidecarClient, SidecarSession, SyncJob, SyncStrategy, SyncTemplate};
use crate::AppState;
use crate::db::DbHandle;
use crate::error::AppError;
use crate::ledger::members;
use crate::ledger::model::AccountType;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode};

pub struct SavingsImport {
    pub bank: SidecarBank,
    pub provider: &'static str,
    pub color: &'static str,
    pub timeout: Duration,
    pub rules: PlanRules,
    /// Opt in only after proving that reading twice cannot submit a login or rotate a token.
    pub repeatable: bool,
}

impl SavingsImport {
    pub fn template(self) -> SyncTemplate<Self> {
        SyncTemplate::new(self.bank, self, false)
    }

    pub(in crate::connectors) async fn positions(
        &self,
        state: &AppState,
        plain_state: &str,
    ) -> Result<Vec<Option<PlanData>>, super::SyncError> {
        SidecarClient::new(state, self.bank, SidecarErrorCode::AuthAttemptExpired)
            .post_for_list(
                "/positions",
                &json!({ "sessionState": plain_state }),
                self.timeout,
                &format!("Could not fetch {} savings plans", self.rules.label),
                SidecarErrorCode::PortfolioIncomplete,
                &self.rules.no_plan_message(),
            )
            .await
    }
}

#[async_trait]
impl SyncStrategy for SavingsImport {
    type Prepared = Vec<PreparedPlan>;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Vec<PreparedPlan>> {
        let fetched = if self.repeatable {
            job.read_snapshot(state, || self.positions(state, &job.plain_state))
                .await?
        } else {
            self.positions(state, &job.plain_state).await?
        };
        Ok(self.rules.prepare(fetched)?)
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Vec<PreparedPlan>,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        if members::find_by_id(&mut *conn, job.member_id)
            .await?
            .is_none()
        {
            return Err(AppError::NotFound("Family member not found".to_owned()).into());
        }
        for plan in prepared {
            let account = PortfolioAccount {
                external_id: &plan.external_id,
                name: &plan.name,
                account_type: AccountType::EmployeeSavings,
                provider: self.provider,
                color: self.color,
                balance_eur: plan.balance_eur,
                cash_balance: None,
                invested_eur: plan.invested_amount_eur,
            };
            portfolio::write(
                state,
                conn,
                job.member_id,
                &account,
                &plan.holdings(synced_at),
                synced_at,
            )
            .await?;
        }
        Ok(())
    }

    fn describe(&self, prepared: &Vec<PreparedPlan>) -> String {
        format!("plans={}", prepared.len())
    }
}
