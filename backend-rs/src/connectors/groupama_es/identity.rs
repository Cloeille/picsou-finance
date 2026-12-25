//! The portal identifies a plan by label only. Scope that label to the signed-in customer
//! without retaining the customer number. Older imports require an explicit owner decision.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use super::BANK;
use crate::AppState;
use crate::connectors::sidecar::plans::PreparedPlan;
use crate::connectors::sidecar::{JobResult, SyncError, session, template::error};
use crate::db::{self, DbHandle};
use crate::error::{AppError, AppResult};
use crate::ledger::providers::{GROUPAMA_ES_ID_PREFIX, groupama_login};
use crate::ledger::sidecar::SidecarErrorCode;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Choice {
    id: i64,
    same_login: bool,
}

#[derive(Serialize, db::DbFromRow)]
pub(super) struct LegacyAccount {
    id: i64,
    name: String,
    deleted: bool,
    #[serde(skip)]
    external_id: String,
}

/// Use the imported id even when the member has edited the account type or label.
/// Include deleted plans. Their exclusion belongs to one login too.
pub(super) async fn legacy_accounts(
    state: &AppState,
    member_id: i64,
) -> AppResult<Vec<LegacyAccount>> {
    let mut rows: Vec<LegacyAccount> = db::query_as(
        "SELECT id, name, deleted_at IS NOT NULL AS deleted, external_account_id AS external_id \
         FROM account WHERE member_id = $1 \
         AND substr(external_account_id, 1, length($2)) = $2 ORDER BY id",
    )
    .bind(member_id)
    .bind(GROUPAMA_ES_ID_PREFIX)
    .fetch_all(&state.db)
    .await?;
    rows.retain(|row| groupama_login(&row.external_id) == Some(""));
    Ok(rows)
}

fn needs_choice() -> SyncError {
    error(
        SidecarErrorCode::ActionRequired,
        "Confirm which earlier Groupama plans belong to this login",
    )
}

fn invalid_state() -> SyncError {
    error(
        SidecarErrorCode::InvalidSessionState,
        "Invalid Groupama session",
    )
}

#[derive(Serialize, Deserialize)]
struct Claim {
    id: i64,
    external_id: String,
}

/// Kept only in memory during SMS, then inside the encrypted browser session.
#[derive(Serialize, Deserialize)]
pub(super) struct Binding {
    owner: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    claims: Vec<Claim>,
}

impl Binding {
    pub(super) async fn for_login(
        state: &AppState,
        member_id: i64,
        login: &str,
        choices: &[Choice],
    ) -> AppResult<Self> {
        let accounts = legacy_accounts(state, member_id).await?;
        if accounts.len() != choices.len() {
            return Err(needs_choice().into());
        }
        let mut claims = Vec::new();
        for row in accounts {
            let choice = choices
                .iter()
                .find(|c| c.id == row.id)
                .ok_or_else(needs_choice)?;
            if choice.same_login {
                claims.push(Claim {
                    id: row.id,
                    external_id: row.external_id,
                });
            }
        }
        // This deployment's secret and the member are both part of the namespace. Never
        // put a customer number (or its enumerable unkeyed hash) into account identifiers.
        let mut mac = Hmac::<Sha256>::new_from_slice(state.config.crypto_key.as_bytes())
            .expect("HMAC accepts any key size");
        mac.update(b"picsou/groupama-es/login/v1\0");
        mac.update(&member_id.to_be_bytes());
        mac.update(login.as_bytes());
        let owner = hex::encode(&mac.finalize().into_bytes()[..16]);
        Ok(Self { owner, claims })
    }

    pub(super) fn pending(&self) -> AppResult<String> {
        serde_json::to_string(self).map_err(|_| AppError::internal("Cannot prepare Groupama login"))
    }

    pub(super) fn resume(data: &str) -> AppResult<Self> {
        Ok(serde_json::from_str(data).map_err(|_| invalid_state())?)
    }

    pub(super) fn with_browser(self, browser: String) -> AppResult<String> {
        BrowserSession {
            binding: self,
            browser,
        }
        .encode()
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct BrowserSession {
    binding: Binding,
    pub(super) browser: String,
}

impl BrowserSession {
    pub(super) fn read(raw: &str) -> Result<Self, SyncError> {
        if raw.trim_start().starts_with('{') {
            return serde_json::from_str(raw).map_err(|_| invalid_state());
        }
        // The prototype stored a cookie list with no owner. Its existing session can
        // only write the old namespace. A new login always receives a non-empty owner.
        Ok(Self {
            binding: Binding {
                owner: String::new(),
                claims: Vec::new(),
            },
            browser: raw.to_owned(),
        })
    }

    pub(super) fn encode(&self) -> AppResult<String> {
        serde_json::to_string(self)
            .map_err(|_| AppError::internal("Cannot prepare Groupama session"))
    }

    pub(super) fn plan_id(&self, external_id: &str) -> Result<String, SyncError> {
        if groupama_login(external_id) != Some("") {
            return Err(error(
                SidecarErrorCode::InvalidData,
                "Invalid Groupama plan identifier",
            ));
        }
        if self.binding.owner.is_empty() {
            return Ok(external_id.to_owned());
        }
        let plan = &external_id[GROUPAMA_ES_ID_PREFIX.len()..];
        Ok(format!(
            "{GROUPAMA_ES_ID_PREFIX}{}_{plan}",
            self.binding.owner
        ))
    }

    /// Run under the same row lock and transaction as the first successful snapshot.
    /// A mismatch leaves every balance, holding, deletion and history entry untouched.
    pub(super) async fn link_plans(
        &mut self,
        conn: &mut DbHandle<'_>,
        member_id: i64,
        plans: &[PreparedPlan],
    ) -> JobResult<bool> {
        if self.binding.claims.is_empty() {
            return Ok(false);
        }
        for claim in &self.binding.claims {
            let scoped = self.plan_id(&claim.external_id)?;
            if !plans.iter().any(|plan| plan.external_id == scoped) {
                return Err(needs_choice().into());
            }
            let changed = db::query(
                "UPDATE account SET external_account_id = $1 \
                 WHERE id = $2 AND member_id = $3 AND external_account_id = $4 \
                 AND NOT EXISTS \
                 (SELECT 1 FROM account WHERE member_id = $3 AND external_account_id = $1)",
            )
            .bind(&scoped)
            .bind(claim.id)
            .bind(member_id)
            .bind(&claim.external_id)
            .execute(&mut *conn)
            .await?;
            if changed.rows_affected() != 1 {
                return Err(needs_choice().into());
            }
        }
        self.binding.claims.clear();
        Ok(true)
    }
}

/// A legacy row has no customer reference until the first import commits.
/// Its id identifies the member's explicit choice in a given sign-in.
struct Plan {
    owner: String,
    id: i64,
}

impl Binding {
    fn owns(&self, plan: &Plan) -> bool {
        self.owner == plan.owner
            || (plan.owner.is_empty() && self.claims.iter().any(|claim| claim.id == plan.id))
    }
}

/// Each stored, parked or in-flight login can have a different set of claims.
/// Keep the other live plans as they were when this deletion committed.
pub(crate) struct PlanRemoval {
    removed: Plan,
    remaining: Vec<Plan>,
}

impl PlanRemoval {
    pub(super) fn ends(&self, binding: &Binding) -> bool {
        binding.owns(&self.removed) && !self.remaining.iter().any(|plan| binding.owns(plan))
    }
}

/// Preview and deletion use the same test. On deletion the caller holds the session lock.
pub(crate) async fn plan_removal(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
    owner: &str,
    account_id: i64,
) -> AppResult<(PlanRemoval, bool)> {
    let accounts = crate::ledger::accounts::find_all_by_member_and_external_id_prefix(
        &mut *conn,
        member_id,
        GROUPAMA_ES_ID_PREFIX,
    )
    .await?;
    let remaining = accounts
        .into_iter()
        .filter(|a| a.id != account_id && !a.is_kept_by_hand())
        .filter_map(|a| {
            let owner = groupama_login(a.external_account_id.as_deref()?)?;
            Some(Plan {
                owner: owner.to_owned(),
                id: a.id,
            })
        })
        .collect();
    let removal = PlanRemoval {
        removed: Plan {
            owner: owner.to_owned(),
            id: account_id,
        },
        remaining,
    };
    let Some(stored) = session::find(conn, BANK, member_id).await? else {
        return Ok((removal, false));
    };
    let raw = state.crypto.decrypt(&stored.session_state)?;
    let disconnects = removal.ends(&BrowserSession::read(&raw)?.binding);
    Ok((removal, disconnects))
}

/// An attempt can be awaiting the legacy lookup or a remote browser response when
/// a plan disappears. Retain committed changes only as long as that request runs.
/// A parked SMS has its own binding and can be checked directly after commit.
#[derive(Default)]
pub(crate) struct PlanRemovals(Mutex<Vec<Weak<RemovalWatch>>>);

pub(super) struct RemovalWatch {
    member_id: i64,
    changes: Mutex<Vec<Arc<PlanRemoval>>>,
}

impl RemovalWatch {
    pub(super) fn ended(&self, binding: &Binding) -> bool {
        self.changes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|change| change.ends(binding))
    }
}

impl PlanRemovals {
    pub(super) fn watch(&self, member_id: i64) -> Arc<RemovalWatch> {
        let watch = Arc::new(RemovalWatch {
            member_id,
            changes: Mutex::default(),
        });
        let mut active = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        active.retain(|entry| entry.strong_count() > 0);
        active.push(Arc::downgrade(&watch));
        watch
    }

    pub(super) fn record(&self, member_id: i64, removal: PlanRemoval) {
        let change = Arc::new(removal);
        let mut active = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        active.retain(|entry| {
            let Some(watch) = entry.upgrade() else {
                return false;
            };
            if watch.member_id == member_id {
                watch
                    .changes
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(Arc::clone(&change));
            }
            true
        });
    }
}
