//! Use the same validated plan and snapshot writer as the other employee savings
//! connectors. Only the browser cookies cross the service boundary.

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::identity::BrowserSession;
use crate::AppState;
use crate::connectors::sidecar::plans::PreparedPlan;
use crate::connectors::sidecar::savings::SavingsImport;
use crate::connectors::sidecar::template::error;
use crate::connectors::sidecar::{JobResult, SidecarSession, SyncJob, SyncStrategy};
use crate::db::DbHandle;
use crate::error::AppError;
use crate::ledger::providers::is_groupama_fund_code;
use crate::ledger::sidecar::SidecarErrorCode;

pub(crate) struct GroupamaImport(pub(super) SavingsImport);

#[async_trait]
impl SyncStrategy for GroupamaImport {
    type Prepared = Vec<PreparedPlan>;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Self::Prepared> {
        let session = BrowserSession::read(&job.plain_state)?;
        let positions = self.0.positions(state, &session.browser).await?;
        let mut plans = self.0.rules.prepare(positions)?;
        for plan in &mut plans {
            // A malformed code or label fallback could otherwise reach a public lookup.
            if !plan.tickers().all(is_groupama_fund_code) {
                return Err(error(
                    SidecarErrorCode::InvalidData,
                    "Invalid Groupama fund reference",
                )
                .into());
            }
            plan.external_id = session.plan_id(&plan.external_id)?;
        }
        Ok(plans)
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        session: &mut SidecarSession,
        job: &SyncJob,
        plans: &Self::Prepared,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        let mut browser = BrowserSession::read(&job.plain_state)?;
        if browser.link_plans(conn, job.member_id, plans).await? {
            let encrypted = state
                .crypto
                .encrypt(&browser.encode()?)
                .map_err(AppError::from)?;
            session.update_session_state(encrypted, synced_at);
        }
        self.0
            .commit(state, conn, session, job, plans, synced_at)
            .await
    }

    fn redacts_unexpected_failures(&self) -> bool {
        true
    }

    fn describe(&self, plans: &Self::Prepared) -> String {
        self.0.describe(plans)
    }
}
