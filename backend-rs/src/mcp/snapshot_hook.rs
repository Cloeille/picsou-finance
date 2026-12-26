//! POST /mcp/hooks/snapshots: a member's own script pushes what it read of a source Picsou has
//! no connector for, as one snapshot (`connectors::snapshot`). The accounts appear as synced
//! accounts of the key's owner, under `ext_<source>_`. Like the transaction hook, it lives under
//! /mcp/** so an access key still authenticates nothing under /api/**.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::AppState;
use crate::auth::Auth;
use crate::connectors::snapshot::{self, ExternalSource, Snapshot, Written};
use crate::db::AsDbHandle;
use crate::error::{AppError, AppResult, FieldErrors};
use crate::http::json::StrictJson;
use crate::ledger::transfers;

pub const PATH: &str = "/mcp/hooks/snapshots";
/// The largest body read: a snapshot of a few thousand positions is well under it.
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const SCOPE: &str = "accounts:write";
const OPERATIONS_SCOPE: &str = "transactions:write";

crate::strict_body! {
    /// The envelope of a pushed snapshot: who it comes from, then the snapshot as any sender
    /// writes it.
    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct HookRequest {
        source: String,
        /// The source's display name, shown on its accounts.
        provider: String,
        snapshot: Snapshot,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HookResponse {
    contract_version: u32,
    revision: u32,
    /// Present while the contract may still change without a transition period.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    experimental: bool,
    /// One entry per account of the snapshot, in its order.
    accounts: Vec<Written>,
}

/// 200 with what became of each account. Sending the same snapshot again writes the same
/// state: there is nothing to replay and nothing to undo.
pub async fn push(
    State(state): State<AppState>,
    auth: Auth,
    StrictJson(req): StrictJson<HookRequest>,
) -> AppResult<Response> {
    if !state.config.mcp_enabled {
        return Ok(crate::http::not_found(PATH));
    }
    if !auth.has_scope(SCOPE) {
        return Err(AppError::Forbidden(format!(
            "Missing required scope: {SCOPE}"
        )));
    }
    // Operations are booked under their own scope, as through the MCP tools.
    let carries_operations = req
        .snapshot
        .accounts
        .iter()
        .any(|a| a.transactions.is_some());
    if carries_operations && !auth.has_scope(OPERATIONS_SCOPE) {
        return Err(AppError::Forbidden(format!(
            "Missing required scope: {OPERATIONS_SCOPE}"
        )));
    }
    let source = ExternalSource::new(&req.source, &req.provider)?;
    // A declared connector owns its id: a script pushing under it would write into the accounts
    // that connector syncs, and the next sync would undo it.
    if state.connectors.external.find(&req.source).is_some() {
        let taken = "is the id of a declared external connector";
        let errors = FieldErrors::from([("source".to_owned(), taken.to_owned())]);
        return Err(AppError::Validation(errors));
    }
    let checked = snapshot::validate(&req.snapshot)?;
    // A balance in another currency is converted inside the write: its rate is asked first, so
    // no provider is awaited while the transaction holds the database.
    let target = source.target(auth.member_id);
    let rates = snapshot::rate_needs(&mut state.db.pool_handle(), target, &checked).await?;
    state
        .ledger
        .prices
        .prefetch(&rates, state.clock.today())
        .await;
    // Read before the first row is written: the pairing that follows looks back as far as the
    // oldest operation this snapshot books.
    let started = state.clock.now();
    let mut tx = state.db.begin().await?;
    let written = snapshot::write(
        &state,
        &mut tx.as_handle(),
        target,
        &checked,
        state.clock.now(),
    )
    .await;
    let accounts = match written {
        Ok(accounts) => {
            tx.commit().await?;
            accounts
        }
        Err(error) => {
            tx.rollback().await?;
            return Err(error.into());
        }
    };
    // What follows an import, once it is committed: dividends, then transfer pairing.
    if accounts
        .iter()
        .any(|a| a.transactions.as_ref().is_some_and(|t| t.changed()))
    {
        transfers::after_import(
            &state.db,
            &*state.ledger.dividends,
            auth.member_id,
            started,
            state.clock.today(),
            state.clock.now(),
        )
        .await;
    }
    tracing::info!(
        "Snapshot of {}: {} account(s) (member={})",
        req.source,
        accounts.len(),
        auth.member_id
    );
    Ok(axum::Json(HookResponse {
        contract_version: snapshot::CONTRACT_VERSION,
        revision: snapshot::REVISION,
        experimental: snapshot::EXPERIMENTAL,
        accounts,
    })
    .into_response())
}
