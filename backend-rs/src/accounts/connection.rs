//! AccountConnectionService: deleting an account also removes the sync connection feeding it
//! once no other live account is left on it, so the sync stops rebuilding what was deleted.

use std::collections::HashSet;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use serde::Serialize;

use super::dto::AccountResponse;
use super::jdecimal;
use super::meta::detach_scpi_funds;
use super::seams::{ConnectionKind, ConnectionRef, RemovalLock};
use crate::AppState;
use crate::auth::Auth;
use crate::db::{self, AsDbHandle, DbExec, DbHandle};
use crate::error::{AppError, AppResult};
use crate::http::json::Path;
use crate::ledger::accounts;
use crate::ledger::locks::LockedConnection;
use crate::ledger::model::{
    Account, AccountType, CORUM_LIFE_EXTERNAL_ID_PREFIX, YOMONI_LIFE_EXTERNAL_ID_PREFIX,
};
use crate::ledger::providers;

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletedAccountResponse {
    pub id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub account_type: AccountType,
    pub provider: Option<String>,
    pub institution_name: Option<String>,
    pub currency: String,
    #[serde(with = "jdecimal")]
    pub current_balance: Decimal,
    pub is_manual: bool,
    pub deleted_at: DateTime<Utc>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletionImpact {
    pub removes_connection: bool,
    pub connection_label: Option<String>,
}

impl DeletionImpact {
    fn none() -> Self {
        Self {
            removes_connection: false,
            connection_label: None,
        }
    }
}

/// Accounts of the member's SCPI positions linked to a CORUM, then a Louve fund.
struct ScpiLinks {
    corum: HashSet<i64>,
    louve: HashSet<i64>,
}

async fn scpi_links(db: impl DbExec<'_>, member_id: i64) -> sqlx::Result<ScpiLinks> {
    let rows: Vec<(i64, bool, bool)> = db::query_as(
        "SELECT p.account_id, p.corum_fund_code IS NOT NULL, p.louve_fund_code IS NOT NULL FROM scpi_position p \
         JOIN account a ON a.id = p.account_id AND a.deleted_at IS NULL WHERE a.member_id = $1",
    )
    .bind(member_id)
    .fetch_all(db)
    .await?;
    Ok(ScpiLinks {
        corum: rows.iter().filter(|r| r.1).map(|r| r.0).collect(),
        louve: rows.iter().filter(|r| r.2).map(|r| r.0).collect(),
    })
}

/// The external-id prefixes of the syncs that own one connection per member.
const SINGLETON_PREFIXES: [(&str, ConnectionKind); 18] = [
    ("amundi_", ConnectionKind::Amundi),
    ("cmes_", ConnectionKind::Cmes),
    ("cic_", ConnectionKind::Cic),
    ("natixis_", ConnectionKind::Natixis),
    ("linxea_", ConnectionKind::Linxea),
    ("tr_", ConnectionKind::TradeRepublic),
    ("bd_", ConnectionKind::BourseDirect),
    ("bourso_", ConnectionKind::Bourso),
    ("ft_", ConnectionKind::Fortuneo),
    ("ibkr_", ConnectionKind::Ibkr),
    ("sfin_", ConnectionKind::Simplefin),
    (YOMONI_LIFE_EXTERNAL_ID_PREFIX, ConnectionKind::Yomoni),
    ("wise_jar_", ConnectionKind::Wise),
    ("lbp_", ConnectionKind::Lbp),
    ("bnp_", ConnectionKind::Bnp),
    ("bricks_", ConnectionKind::Bricks),
    ("premiere_brique_", ConnectionKind::PremiereBrique),
    ("sg_", ConnectionKind::SocieteGenerale),
];

fn singleton(kind: ConnectionKind) -> Option<ConnectionRef> {
    Some(ConnectionRef {
        kind,
        discriminator: String::new(),
    })
}

fn resolve(account: &Account, links: &ScpiLinks) -> Option<ConnectionRef> {
    if !account.is_manual
        && let Some(requisition) = account.requisition_id
    {
        return Some(ConnectionRef {
            kind: ConnectionKind::EnableBanking,
            discriminator: requisition.to_string(),
        });
    }
    if let Some(external) = account.external_account_id.as_deref() {
        if external.starts_with("wallet_") {
            let wallet = external.rsplit('_').next().unwrap_or_default();
            return Some(ConnectionRef {
                kind: ConnectionKind::Wallet,
                discriminator: wallet.to_owned(),
            });
        }
        if let Some(exchange) = external.strip_prefix("crypto_exchange_") {
            return Some(ConnectionRef {
                kind: ConnectionKind::Exchange,
                discriminator: exchange.to_uppercase(),
            });
        }
        if let Some(owner) = providers::groupama_login(external) {
            return Some(ConnectionRef {
                kind: ConnectionKind::GroupamaEs,
                discriminator: owner.to_owned(),
            });
        }
        if let Some((_, kind)) = SINGLETON_PREFIXES
            .iter()
            .find(|(p, _)| external.starts_with(p))
        {
            return singleton(*kind);
        }
        if external == "degiro-portfolio" {
            return singleton(ConnectionKind::Degiro);
        }
        if external.starts_with(CORUM_LIFE_EXTERNAL_ID_PREFIX) {
            return singleton(ConnectionKind::Corum);
        }
    }
    if links.corum.contains(&account.id) {
        return singleton(ConnectionKind::Corum);
    }
    if links.louve.contains(&account.id) {
        return singleton(ConnectionKind::Louve);
    }
    None
}

/// Whether the provider is the only record of the synced account's bank: BNP Paribas and Hello
/// bank!, like CIC and Crédit Mutuel, share a connector and its id prefix, and a sync closes only
/// the accounts of the bank it read. An account already under another label may take the bank's
/// name back.
pub(super) fn provider_names_the_bank(account: &Account) -> bool {
    !account.is_manual
        && matches!(
            account.provider.as_deref(),
            Some(
                providers::BNP | providers::HELLO_BANK | providers::CIC | providers::CREDIT_MUTUEL
            )
        )
        && account
            .external_account_id
            .as_deref()
            .is_some_and(|id| id.starts_with("bnp_") || id.starts_with("cic_"))
}

async fn needs_removal_check(
    conn: &mut DbHandle<'_>,
    connection: &ConnectionRef,
    deleted_id: i64,
    member_id: i64,
    links: &ScpiLinks,
) -> sqlx::Result<bool> {
    // Older Groupama plans share an empty discriminator. Only the login's
    // confirmed links tell us which of them are siblings until the first import.
    if connection.kind == ConnectionKind::GroupamaEs {
        return Ok(true);
    }
    Ok(!accounts::find_all_by_member(conn, member_id)
        .await?
        .iter()
        .filter(|other| other.id != deleted_id)
        .any(|other| {
            resolve(other, links).as_ref() == Some(connection)
                || (connection.kind == ConnectionKind::SocieteGenerale
                    && !other.is_manual
                    && other
                        .external_account_id
                        .as_deref()
                        .is_some_and(|id| id.starts_with("sg_")))
        }))
}

async fn label(
    db: impl DbExec<'_>,
    connection: &ConnectionRef,
    account: &Account,
    member_id: i64,
) -> sqlx::Result<String> {
    use ConnectionKind as K;
    Ok(match connection.kind {
        K::Wallet => {
            let wallet: Option<(Option<String>, String)> =
                match connection.discriminator.parse::<i64>() {
                    Ok(id) => db::query_as(
                        "SELECT label, chain FROM wallet_address WHERE id = $1 AND member_id = $2",
                    )
                    .bind(id)
                    .bind(member_id)
                    .fetch_optional(db)
                    .await?,
                    Err(_) => None,
                };
            match wallet {
                Some((Some(label), _)) => label,
                Some((None, chain)) => format!("{chain} Wallet"),
                None => account.name.clone(),
            }
        }
        K::Exchange => connection.discriminator.clone(),
        K::Amundi => "Amundi".to_owned(),
        K::Cmes => "Crédit Mutuel / CIC Épargne Salariale".to_owned(),
        K::GroupamaEs => providers::GROUPAMA_ES.to_owned(),
        // One connector for two banks: the connection is named after the one it logged in to.
        K::Cic if account.provider.as_deref() == Some(providers::CREDIT_MUTUEL) => {
            providers::CREDIT_MUTUEL.to_owned()
        }
        K::Cic => providers::CIC.to_owned(),
        K::Natixis => "Natixis Interépargne".to_owned(),
        K::Linxea => "Linxea".to_owned(),
        K::TradeRepublic => "Trade Republic".to_owned(),
        K::BourseDirect => "Bourse Direct".to_owned(),
        K::Bourso => "BoursoBank".to_owned(),
        K::Fortuneo => "Fortuneo".to_owned(),
        K::Degiro => "DEGIRO".to_owned(),
        K::Corum => "CORUM".to_owned(),
        K::Louve => "Louve Invest".to_owned(),
        K::Lbp => "La Banque Postale".to_owned(),
        K::Bnp => "BNP Paribas".to_owned(),
        K::Bricks => "Bricks".to_owned(),
        K::PremiereBrique => "La Première Brique".to_owned(),
        K::SocieteGenerale => "Société Générale".to_owned(),
        K::Ibkr => "Interactive Brokers".to_owned(),
        K::Simplefin => "SimpleFIN".to_owned(),
        K::Yomoni => "Yomoni".to_owned(),
        K::Wise => "Wise Jars".to_owned(),
        K::EnableBanking => {
            let name: Option<Option<String>> =
                match connection.discriminator.parse::<i64>() {
                    Ok(id) => db::query_scalar(
                        "SELECT institution_name FROM requisition WHERE id = $1 AND member_id = $2",
                    )
                    .bind(id)
                    .bind(member_id)
                    .fetch_optional(db)
                    .await?,
                    Err(_) => None,
                };
            name.flatten()
                .filter(|n| !n.trim().is_empty())
                .or_else(|| account.provider.clone())
                .unwrap_or_default()
        }
    })
}

pub async fn deletion_impact(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<axum::Json<DeletionImpact>> {
    let mut conn = state.db.pool_handle();
    let account = find_owned(&mut conn, id, auth.member_id).await?;
    let links = scpi_links(&mut conn, auth.member_id).await?;
    let Some(connection) = resolve(&account, &links) else {
        return Ok(axum::Json(DeletionImpact::none()));
    };
    if !needs_removal_check(&mut conn, &connection, id, auth.member_id, &links).await?
        || !state
            .accounts
            .connections
            .would_remove_session(&mut conn, &connection, auth.member_id, id)
            .await?
    {
        return Ok(axum::Json(DeletionImpact::none()));
    }
    Ok(axum::Json(DeletionImpact {
        removes_connection: true,
        connection_label: Some(label(&mut conn, &connection, &account, auth.member_id).await?),
    }))
}

async fn find_owned(conn: &mut DbHandle<'_>, id: i64, member_id: i64) -> AppResult<Account> {
    accounts::find_by_id_and_member(conn, id, member_id)
        .await?
        .ok_or_else(|| AppError::NotFound("Account not found".to_owned()))
}

pub async fn delete_account(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    delete_account_with_impact(&state, auth.member_id, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// AccountConnectionService.deleteAccount: soft-deletes the account, removes the underlying
/// connection if no other live account uses it, and reports what was actually removed.
pub async fn delete_account_with_impact(
    state: &AppState,
    member_id: i64,
    id: i64,
) -> AppResult<DeletionImpact> {
    crate::budget::detection::refresh(state, member_id).await;
    // Inspect the account's connection kind BEFORE opening a DB write transaction so any
    // in-process connector write lock is acquired before SQLite's `writer_gate`, matching the
    // lock order of connector login/disconnect handlers (connector write lock -> DB transaction).
    let pre_kind = {
        let mut read = state.db.pool_handle();
        if let Some(account) = accounts::find_by_id_and_member(&mut read, id, member_id).await? {
            let links = scpi_links(&mut read, member_id).await?;
            resolve(&account, &links).map(|c| c.kind)
        } else {
            None
        }
    };
    let mut removal_lock = match pre_kind {
        Some(kind) => state.accounts.connections.lock_for_removal(kind).await,
        None => RemovalLock::none(),
    };
    let (mut tx, account, mut links, connection) =
        loop {
            let mut tx = state.db.begin().await?;
            let account = find_owned(&mut tx.as_handle(), id, member_id).await?;
            let links = scpi_links(&mut tx, member_id).await?;
            let connection = resolve(&account, &links);
            if let Some(kind) = connection.as_ref().map(|c| c.kind).filter(|k| {
                state.accounts.connections.requires_lock(*k) && !removal_lock.covers(*k)
            }) {
                // Account became live or changed kind between pre-read and `tx`: release `tx`
                // (and SQLite's `writer_gate`) before acquiring the connector write lock, then retry.
                drop(tx);
                drop(removal_lock);
                removal_lock = state.accounts.connections.lock_for_removal(kind).await;
                continue;
            }
            break (tx, account, links, connection);
        };
    let locked = match connection.as_ref().map(|c| c.kind) {
        Some(ConnectionKind::Corum) => Some(LockedConnection::Corum),
        Some(ConnectionKind::Fortuneo) => Some(LockedConnection::Fortuneo),
        Some(ConnectionKind::Ibkr) => Some(LockedConnection::Ibkr),
        Some(ConnectionKind::Louve) => Some(LockedConnection::Louve),
        Some(ConnectionKind::PremiereBrique) => Some(LockedConnection::PremiereBrique),
        Some(ConnectionKind::Yomoni) => Some(LockedConnection::Yomoni),
        _ => None,
    };
    if let Some(locked) = locked {
        // Serialize with a running sync that locks the member first, then read its links again.
        state
            .ledger
            .connection_locks
            .lock_member_for_account_deletion(&mut tx.as_handle(), locked, member_id)
            .await?;
        links = scpi_links(&mut tx, member_id).await?;
    }
    if let Some(connection) = &connection {
        state
            .accounts
            .connections
            .lock_connection(&mut tx.as_handle(), connection, member_id)
            .await?;
    }
    // The first import can have linked this account while we waited for the session
    // row. Use the committed owner for both the sibling count and the removal decision.
    let connection = if connection
        .as_ref()
        .is_some_and(|c| c.kind == ConnectionKind::GroupamaEs && c.discriminator.is_empty())
    {
        let linked = find_owned(&mut tx.as_handle(), id, member_id).await?;
        resolve(&linked, &links).filter(|c| c.kind == ConnectionKind::GroupamaEs)
    } else {
        connection
    };
    soft_delete(
        &mut tx.as_handle(),
        &account,
        member_id,
        state.clock.now(),
        state.clock.zone(),
    )
    .await?;
    let mut impact = DeletionImpact::none();
    let mut after_commit: Option<Box<dyn FnOnce() + Send>> = None;
    if let Some(connection) = connection
        && needs_removal_check(&mut tx.as_handle(), &connection, id, member_id, &links).await?
    {
        // The stored session and the pending sign-in may have different owners.
        // Let the connector check both while the write and session locks are held.
        let connection_label = label(&mut tx, &connection, &account, member_id).await?;
        let removed = if connection.kind == ConnectionKind::EnableBanking {
            if let Ok(requisition) = connection.discriminator.parse::<i64>() {
                db::query("DELETE FROM requisition WHERE id = $1 AND member_id = $2")
                    .bind(requisition)
                    .bind(member_id)
                    .execute(&mut tx)
                    .await?
                    .rows_affected()
                    > 0
            } else {
                false
            }
        } else {
            let outcome = state
                .accounts
                .connections
                .remove(
                    &mut tx.as_handle(),
                    &connection,
                    member_id,
                    id,
                    &removal_lock,
                )
                .await?;
            after_commit = outcome.after_commit;
            outcome.removed
        };
        if removed {
            tracing::info!(
                "Removed {:?} connection after deleting its last account",
                connection.kind
            );
            impact = DeletionImpact {
                removes_connection: true,
                connection_label: Some(connection_label),
            };
        }
    }
    tx.commit().await?;
    if let Some(run) = after_commit {
        // Apply in-memory revocations before a waiting sign-in can store its result.
        // Remote cancellation runs on a separate task.
        run();
    }
    drop(removal_lock);
    crate::budget::detection::refresh(state, member_id).await;
    Ok(impact)
}

/// AccountService.delete: soft-deletes the row after detaching what still points at it.
pub(crate) async fn soft_delete(
    conn: &mut DbHandle<'_>,
    account: &Account,
    member_id: i64,
    now: chrono::DateTime<chrono::Utc>,
    zone: chrono_tz::Tz,
) -> AppResult<()> {
    // The fund-code unique indexes do not exclude soft-deleted rows, and a sync would recreate
    // the account of a fund it has not seen: detach and tombstone the funds.
    detach_scpi_funds(&mut *conn, account.id, member_id, now).await?;
    // ON DELETE SET NULL never fires on a soft delete.
    db::query("UPDATE debt SET linked_account_id = NULL WHERE linked_account_id = $1")
        .bind(account.id)
        .execute(&mut *conn)
        .await?;
    db::query("UPDATE peer_loan_terms SET linked_account_id = NULL WHERE linked_account_id = $1")
        .bind(account.id)
        .execute(&mut *conn)
        .await?;
    // deleted_at is a TIMESTAMP without zone, written as Hibernate writes an Instant there: the
    // wall-clock time of the JVM zone, which TimeZoneConfig pins to app.timezone.
    db::query("UPDATE account SET deleted_at = $2, updated_at = $3 WHERE id = $1")
        .bind(account.id)
        .bind(now.with_timezone(&zone).naive_local())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

fn deleted_at_utc(local: NaiveDateTime, zone: chrono_tz::Tz) -> DateTime<Utc> {
    local
        .and_local_timezone(zone)
        .earliest()
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|| local.and_utc())
}

/// The `wallet_address` id inside a wallet account's external id (`wallet_<chain>_<id>`).
fn wallet_address_id(external_id: &str) -> Option<i64> {
    let rest = external_id.strip_prefix("wallet_")?;
    let (_, id) = rest.rsplit_once('_')?;
    id.parse().ok()
}

async fn wallet_address_exists<'e>(
    db: impl crate::db::DbExec<'e>,
    id: i64,
    member_id: i64,
) -> AppResult<bool> {
    Ok(crate::db::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM wallet_address WHERE id = $1 AND member_id = $2)",
    )
    .bind(id)
    .bind(member_id)
    .fetch_one(db)
    .await?)
}

/// `GET /api/accounts/deleted`: lists the authenticated member's own soft-deleted accounts.
pub async fn list_deleted_accounts(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<axum::Json<Vec<DeletedAccountResponse>>> {
    let zone = state.clock.zone();
    let rows = accounts::find_soft_deleted_by_member(&state.db, auth.member_id).await?;
    Ok(axum::Json(
        rows.into_iter()
            .map(|row| DeletedAccountResponse {
                id: row.id,
                name: row.name,
                account_type: row.account_type,
                provider: row.provider,
                institution_name: row.institution_name,
                currency: row.currency,
                current_balance: super::scale::column(row.current_balance, 8),
                is_manual: row.is_manual,
                deleted_at: deleted_at_utc(row.deleted_at, zone),
            })
            .collect(),
    ))
}

/// `POST /api/accounts/{id}/restore`: restores an owned soft-deleted account, refusing live
/// duplicates (same external id or same IBAN + currency) with 409 Conflict.
pub async fn restore_account(
    State(state): State<AppState>,
    auth: Auth,
    Path(id): Path<i64>,
) -> AppResult<axum::Json<AccountResponse>> {
    let mut tx = state.db.begin().await?;
    let row = accounts::find_soft_deleted_by_id_and_member(&mut tx, id, auth.member_id)
        .await?
        .ok_or_else(accounts::account_not_found)?;
    if let Some(ext) = row
        .external_account_id
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        && accounts::exists_live_by_external_id_other_than(&mut tx, ext, auth.member_id, id).await?
    {
        return Err(AppError::coded(
            StatusCode::CONFLICT,
            "ACCOUNT_RESTORE_DUPLICATE",
            "A live account with the same external identifier already exists",
        ));
    }
    // A wallet account's external id embeds its wallet_address row id. Once that row is gone,
    // adding the address again gives another id, so the restored account could never sync and
    // would sit beside the new one, counting the same coins twice.
    if let Some(wallet_id) = row
        .external_account_id
        .as_deref()
        .and_then(wallet_address_id)
        && !wallet_address_exists(&mut tx, wallet_id, auth.member_id).await?
    {
        return Err(AppError::coded(
            StatusCode::CONFLICT,
            "ACCOUNT_RESTORE_WALLET_REMOVED",
            "The wallet behind this account was removed; add the wallet again instead",
        ));
    }
    if let Some(iban) = row.iban.as_deref().filter(|s| !s.trim().is_empty())
        && accounts::exists_by_iban_currency_and_member_other_than(
            &mut tx,
            iban,
            &row.currency,
            auth.member_id,
            id,
        )
        .await?
    {
        return Err(AppError::coded(
            StatusCode::CONFLICT,
            "ACCOUNT_RESTORE_DUPLICATE",
            "A live account with the same IBAN and currency already exists",
        ));
    }
    let restored =
        accounts::restore_soft_deleted_by_id(&mut tx, id, auth.member_id, state.clock.now())
            .await?;
    if restored == 0 {
        return Err(accounts::account_not_found());
    }
    let account = super::scale::fixed(accounts::get_or_throw(&mut tx, id, auth.member_id).await?);
    tx.commit().await?;
    let response = super::service::viewer_response(
        &state,
        &mut state.db.pool_handle(),
        &account,
        auth.member_id,
    )
    .await?;
    Ok(axum::Json(response))
}
