//! SyncTools (6 tools): refresh existing connections (with shared per-member cooldown) and read
//! connection sync status.

use std::collections::HashSet;

use serde_json::{Map, Value};

use crate::AppState;
use crate::auth::Auth;
use crate::error::{AppError, AppResult};
use crate::http::rate_limit::{Probe, policies};
use crate::ledger::sidecar::{SidecarBank, SourceSyncResult, SyncStatus};
use crate::mcp::sync_status;
use crate::mcp::tools::{ToolSpec, schema_empty};
use crate::sync::member_sync;

/// Answers to a sync that outlasts the tool call: it goes on, so a retry would only cost cooldown.
const STILL_RUNNING: &str = "The sync is still running on the server and finishes on its own: do not trigger it again. Call get_sync_status in a minute or two: it says when the sync has finished, with the result of each source.";
/// For a key that may not read the status.
const STILL_RUNNING_TRIGGER_ONLY: &str = "The sync is still running on the server and finishes on its own. Call this tool again in a few minutes, within a quarter of an hour of this call: it then starts nothing and answers with the result of each source.";
const STOPPED: &str = "The sync stopped on an unexpected error.";

const SHARED_COOLDOWN_DESCRIPTION: &str = " Cooldown is shared by all MCP trigger tools for this member: one sync every 15 minutes, and four per day.";

const BANK_SOURCES: &[&str] = &[
    "enable-banking",
    "enable-banking-retry",
    "simplefin",
    "wise",
];
// A scoped trigger remains an explicit subset of full sync. Adding a scheduled
// source must not silently expand which services this tool contacts.
const BROKER_SOURCES: &[&str] = &[
    SidecarBank::TradeRepublic.source(),
    SidecarBank::Bourso.source(),
    SidecarBank::BourseDirect.source(),
    SidecarBank::Amundi.source(),
    SidecarBank::Cmes.source(),
    SidecarBank::Corum.source(),
    SidecarBank::Sofidy.source(),
    SidecarBank::Natixis.source(),
    SidecarBank::Lbp.source(),
    SidecarBank::Bnp.source(),
    SidecarBank::SocieteGenerale.source(),
    SidecarBank::Bricks.source(),
    SidecarBank::Bienpreter.source(),
    SidecarBank::Fortuneo.source(),
    SidecarBank::Amex.source(),
    "ibkr",
    "yomoni",
    "degiro",
];
const EXCHANGE_SOURCES: &[&str] = &["crypto-exchanges"];
const WALLET_SOURCES: &[&str] = &["wallets"];

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            name: "trigger_full_sync",
            description: concat!(
                "Refresh every existing connector for the authenticated member, in the same order as the daily scheduler. Caisse d'Epargne, Banque Populaire and DEGIRO require an active session. Does not connect a new source. BoursoBank, Crédit Mutuel / CIC Épargne Salariale and CORUM (when the member chose to remember the credentials) log in again with their stored credentials when the session has expired; no source completes a new second factor. Returns one status line per source; a failure or a source that needs reauthentication is named, not hidden. ",
                " A sync that takes longer than the call goes on in the background: the answer then says so, and get_sync_status gives the outcome.",
                " Cooldown is shared by all MCP trigger tools for this member: one sync every 15 minutes, and four per day."
            ),
            scope: "sync:trigger",
            input_schema: schema_empty(),
        },
        ToolSpec {
            name: "trigger_bank_sync",
            description: concat!(
                "Refresh the authenticated member's existing Enable Banking connections, including the retry of connections that failed last time, and the SimpleFIN and Wise connections. Does not include Revolut — use trigger_full_sync for every source. Does not connect a new bank. Returns one status line per source; a failure is named, not hidden.",
                " A sync that takes longer than the call goes on in the background: the answer then says so, and get_sync_status gives the outcome.",
                " Cooldown is shared by all MCP trigger tools for this member: one sync every 15 minutes, and four per day."
            ),
            scope: "sync:trigger",
            input_schema: schema_empty(),
        },
        ToolSpec {
            name: "trigger_broker_sync",
            description: concat!(
                "Refresh the authenticated member's existing broker connections: Trade Republic, BoursoBank, Bourse Direct, Amundi, Crédit Mutuel / CIC Épargne Salariale, CORUM, Sofidy, Natixis Interépargne, La Banque Postale, BNP Paribas / Hello bank!, BienPrêter, Société Générale, Bricks, Fortuneo, American Express, IBKR, Yomoni, and DEGIRO when the session is still active. Does not connect a new source. BoursoBank, Crédit Mutuel / CIC Épargne Salariale and CORUM (when its credentials are remembered) log in again with their stored credentials when the session has expired; no source completes a new second factor. Returns one status line per source.",
                " A sync that takes longer than the call goes on in the background: the answer then says so, and get_sync_status gives the outcome.",
                " Cooldown is shared by all MCP trigger tools for this member: one sync every 15 minutes, and four per day."
            ),
            scope: "sync:trigger",
            input_schema: schema_empty(),
        },
        ToolSpec {
            name: "trigger_crypto_exchange_sync",
            description: concat!(
                "Refresh the authenticated member's existing crypto-exchange connections. Does not add an exchange. Returns one status line per source.",
                " A sync that takes longer than the call goes on in the background: the answer then says so, and get_sync_status gives the outcome.",
                " Cooldown is shared by all MCP trigger tools for this member: one sync every 15 minutes, and four per day."
            ),
            scope: "sync:trigger",
            input_schema: schema_empty(),
        },
        ToolSpec {
            name: "trigger_crypto_wallet_sync",
            description: concat!(
                "Refresh the authenticated member's existing on-chain wallets. Does not add a wallet. Returns one status line per source.",
                " A sync that takes longer than the call goes on in the background: the answer then says so, and get_sync_status gives the outcome.",
                " Cooldown is shared by all MCP trigger tools for this member: one sync every 15 minutes, and four per day."
            ),
            scope: "sync:trigger",
            input_schema: schema_empty(),
        },
        ToolSpec {
            name: "get_sync_status",
            description: "Read the last sync time, status and reauthentication flag for each existing connection the daily scheduler would touch. Also gives the result of the last sync started through these tools, or says that it is still running. Does not start a sync.",
            scope: "sync:read",
            input_schema: schema_empty(),
        },
    ]
}

pub async fn call(
    state: &AppState,
    auth: &Auth,
    name: &str,
    _args: &Map<String, Value>,
) -> AppResult<String> {
    let _ = SHARED_COOLDOWN_DESCRIPTION;
    match name {
        "trigger_full_sync" => trigger(state, auth, None).await,
        "trigger_bank_sync" => trigger(state, auth, Some(BANK_SOURCES)).await,
        "trigger_broker_sync" => trigger(state, auth, Some(BROKER_SOURCES)).await,
        "trigger_crypto_exchange_sync" => trigger(state, auth, Some(EXCHANGE_SOURCES)).await,
        "trigger_crypto_wallet_sync" => trigger(state, auth, Some(WALLET_SOURCES)).await,
        "get_sync_status" => {
            let connections = sync_status::describe(state, auth.member_id).await;
            Ok(match state.mcp.last_triggered_sync(auth.member_id) {
                Some(sync) => format!("{connections}\n\n{sync}"),
                None => connections,
            })
        }
        other => Err(AppError::BadRequest(format!("Unknown sync tool: {other}"))),
    }
}

async fn trigger(state: &AppState, auth: &Auth, sources: Option<&[&str]>) -> AppResult<String> {
    let member_id = auth.member_id;
    // The limiter counts in fixed periods, one of which can end a minute after a sync started. The
    // whole cooldown runs from that start, so that asking again within it gives its result and never
    // starts another sync over it.
    let policy = &policies::MCP_MEMBER_SYNC;
    let too_soon = state.mcp.last_triggered_at(member_id).and_then(|started| {
        let elapsed = (state.clock.now() - started).to_std().unwrap_or_default();
        policy.limits[0].period.checked_sub(elapsed)
    });
    let key = member_id.to_string();
    let refused = match too_soon.filter(|wait| !wait.is_zero()) {
        // The four syncs of the day may be used up too: that wait is the longer one.
        Some(wait) => Some(wait.max(state.limits.wait(policy, &key))),
        None => match state.limits.probe(policy, &key) {
            Probe::Refused { retry_after } => Some(retry_after),
            Probe::Consumed => None,
        },
    };
    if let Some(retry_after) = refused {
        let nanos = retry_after.as_nanos();
        let minutes = nanos.div_ceil(60_000_000_000).max(1);
        let last = state.mcp.last_triggered_sync(member_id).unwrap_or_default();
        return Ok(format!(
            "MCP sync cooldown is shared by all trigger tools for this member. Try again in {minutes} min.\n{last}"
        ));
    }
    let filter: Option<HashSet<String>> =
        sources.map(|list| list.iter().map(|s| (*s).to_owned()).collect());
    let run = state.mcp.sync_started(member_id, state.clock.now());
    // Its own task: the tool call's timeout used to drop the sync with the last banks not read yet,
    // and each retry started again from the first one (#975).
    let task = tokio::spawn({
        let state = state.clone();
        async move {
            // Spawned again, so that a panic ends the run too for whoever asks about it.
            let sync = tokio::spawn({
                let state = state.clone();
                async move { member_sync::resync_for_user(&state, member_id, filter.as_ref()).await }
            });
            let summary = sync.await.map(|results| format_summary(&results));
            let outcome = summary.as_deref().unwrap_or(STOPPED);
            state.mcp.sync_finished(member_id, run, outcome);
            summary
        }
    });
    // Answers before that timeout, which would report an error.
    match tokio::time::timeout(state.mcp.tool_call_timeout().mul_f64(0.8), task).await {
        Ok(summary) => summary.flatten().map_err(AppError::internal),
        Err(_) if auth.has_scope("sync:read") => Ok(STILL_RUNNING.to_owned()),
        Err(_) => Ok(STILL_RUNNING_TRIGGER_ONLY.to_owned()),
    }
}

fn status_str(status: SyncStatus) -> &'static str {
    match status {
        SyncStatus::Synced => "SYNCED",
        SyncStatus::Queued => "QUEUED",
        SyncStatus::SkippedNotConnected => "SKIPPED_NOT_CONNECTED",
        SyncStatus::NeedsReauth => "NEEDS_REAUTH",
        SyncStatus::Failed => "FAILED",
        SyncStatus::Skipped => "SKIPPED",
    }
}

pub(crate) fn format_summary(results: &[SourceSyncResult]) -> String {
    if results.is_empty() {
        return "No sync sources ran.".to_owned();
    }
    let mut lines = Vec::with_capacity(results.len());
    for result in results {
        let mut line = format!("{}: {}", result.source, status_str(result.status));
        if !result.message.trim().is_empty() {
            line.push_str(" — ");
            line.push_str(&result.message);
        }
        lines.push(line);
    }
    lines.join("\n")
}
