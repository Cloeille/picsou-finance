//! Société Générale (SG) sign-in and account import (current accounts, Livret A, LDDS).
//!
//! Credentials go once to `sg-auth` and are never stored. Payment accounts already synced via
//! Enable Banking in SG's provider family are adopted in place by IBAN or by the 11-character
//! account number inside a 27-character French IBAN (positions 15..=25), preserving their logo.

use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
pub use crate::connectors::sidecar::SessionStatusResponse;
use crate::connectors::sidecar::pending::{Pending, PendingLogins};
use crate::connectors::sidecar::session::{self, SidecarSession, SidecarSyncStatus};
use crate::connectors::sidecar::{
    JobResult, SidecarClient, SidecarSessionState, SyncError, SyncJob, SyncStrategy, SyncTemplate,
};
use crate::db::{AsDbHandle, DbHandle};
use crate::error::{AppError, AppResult};
use crate::ledger::accounts::{self, NewAccount};
use crate::ledger::model::{Account, AccountType, SG_EXTERNAL_ID_PREFIX};
use crate::ledger::prices::PriceNeeds;
use crate::ledger::providers::SOCIETE_GENERALE as PROVIDER;
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::valuation::SnapshotContext;
use crate::ledger::{members, snapshots};

const BANK: SidecarBank = SidecarBank::SocieteGenerale;
const EXTERNAL_ID_PREFIX: &str = SG_EXTERNAL_ID_PREFIX;
/// The provider labels an Enable Banking link of Société Générale may carry; matched on payment
/// accounts by IBAN or 11-character account number, never by name.
const PROVIDER_FAMILY: &[&str] = &[
    PROVIDER,
    "Societe Generale",
    "SG",
    "SG (Société Générale)",
    "SG Particuliers",
    "Société Générale Particuliers",
    "Societe Generale Particuliers",
];
const MAX_EXTERNAL_ID_LENGTH: usize = 100;
const MAX_UNSUPPORTED: usize = 100;
const ATTEMPT_SECONDS: i64 = 600;
const INITIATE_TIMEOUT: Duration = Duration::from_secs(120);
const COMPLETE_TIMEOUT: Duration = Duration::from_secs(200);
const ACCOUNTS_TIMEOUT: Duration = Duration::from_secs(180);

static IBAN_SHAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[A-Z]{2}[0-9]{2}[A-Z0-9]{11,30}$").expect("regex"));

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitiateResponse {
    pub process_id: Option<String>,
    pub mfa_required: bool,
    pub mfa_type: Option<&'static str>,
}

fn to_status(session: &SidecarSession) -> SessionStatusResponse {
    SessionStatusResponse::of(session)
}

// --- adapter -----------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct InitiateResult {
    process_id: Option<String>,
    mfa_required: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountData {
    external_id: Option<String>,
    kind: Option<String>,
    name: Option<String>,
    balance: Option<Decimal>,
    currency: Option<String>,
    iban: Option<String>,
    snapshot_complete: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UnsupportedAccount {
    external_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct AccountsSnapshot {
    accounts: Option<Vec<AccountData>>,
    unsupported: Option<Vec<UnsupportedAccount>>,
}

async fn auth_post<T: serde::de::DeserializeOwned>(
    state: &AppState,
    path: &str,
    payload: &Value,
    timeout: Duration,
    message: &str,
) -> AppResult<T> {
    let client = SidecarClient::new(state, BANK, SidecarErrorCode::AuthAttemptExpired);
    let response = client
        .post_raw(path, payload, timeout)
        .await
        .map_err(|e| client.map_call_error(message, e))?;
    if !response.is_success() {
        return Err(client.map_status(message, &response, None).into());
    }
    Ok(client
        .decode(message, &response)?
        .ok_or_else(|| invalid("Société Générale returned an empty response"))?)
}

fn error(code: SidecarErrorCode, message: &str) -> SyncError {
    SyncError::with_code(code.as_str(), message)
}

fn expired() -> AppError {
    error(
        SidecarErrorCode::AuthAttemptExpired,
        "This Société Générale sign-in attempt expired. Start again.",
    )
    .into()
}

fn clean(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn limit(value: Option<&str>, max: usize, fallback: &str) -> String {
    match clean(value) {
        Some(text) => text.chars().take(max).collect(),
        None => fallback.to_owned(),
    }
}

/// The IBAN is a dedup key: anything that does not pass the mod-97 checksum is treated as absent.
fn verified_iban(raw: Option<&str>) -> Option<String> {
    let iban = clean(raw)?;
    let normalized: String = iban
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r'))
        .collect::<String>()
        .to_uppercase();
    if !IBAN_SHAPE.is_match(&normalized)
        || (normalized.starts_with("FR") && normalized.len() != 27)
    {
        return None;
    }
    let rearranged = format!("{}{}", &normalized[4..], &normalized[..4]);
    let mut remainder: u32 = 0;
    for c in rearranged.bytes() {
        remainder = if c.is_ascii_digit() {
            (remainder * 10 + u32::from(c - b'0')) % 97
        } else {
            let value = u32::from(c - b'A' + 10);
            (remainder * 100 + value) % 97
        };
    }
    (remainder == 1).then_some(normalized)
}

/// Extracts the 11-character French account number that sits at positions 15..=25 of a 27-character
/// French IBAN (`FRkk BBBBB GGGGG CCCCCCCCCCC KK`). Accepts the 11-char account number directly,
/// a 16-char `guichet + account`, or a 23-char full French RIB (`bank + guichet + account + key`).
fn fr_account_number(number: &str) -> Option<String> {
    let upper = number.to_ascii_uppercase();
    if !upper.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    match upper.len() {
        11 => Some(upper),
        16 => Some(upper[5..16].to_owned()),
        23 => Some(upper[10..21].to_owned()),
        _ => None,
    }
}

// --- login ---------------------------------------------------------------------------

fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, false)
}

fn logins(state: &AppState) -> &PendingLogins {
    &state.connectors.sg_logins
}

pub async fn initiate_auth(
    state: &AppState,
    identifier: &str,
    code: &str,
    member_id: i64,
) -> AppResult<InitiateResponse> {
    let generation = logins(state).generation(member_id);
    let result: InitiateResult = auth_post(
        state,
        "/initiate",
        &json!({ "identifier": identifier, "code": code }),
        INITIATE_TIMEOUT,
        "Could not start the Société Générale login",
    )
    .await?;
    let Some(process_id) = result.process_id.filter(|p| clean(Some(p)).is_some()) else {
        return Err(invalid("Société Générale returned no sign-in attempt").into());
    };
    if !result.mfa_required {
        finish_sign_in(state, &process_id, member_id, generation).await?;
        return Ok(InitiateResponse {
            process_id: None,
            mfa_required: false,
            mfa_type: None,
        });
    }
    let logins = logins(state);
    let _write = logins.write_lock().await;
    if generation != logins.generation(member_id) {
        return Err(expired());
    }
    let now = state.clock.now();
    logins.evict_expired(now);
    // Only the ownership of the attempt is remembered: neither the number nor the code.
    logins.put(
        process_id.clone(),
        Pending {
            login: String::new(),
            password: String::new(),
            site: None,
            expires_at: now + chrono::Duration::seconds(ATTEMPT_SECONDS),
            member_id,
            generation,
        },
    );
    Ok(InitiateResponse {
        process_id: Some(process_id),
        mfa_required: true,
        mfa_type: Some("APP_PUSH"),
    })
}

pub async fn complete_auth(
    state: &AppState,
    process_id: &str,
    member_id: i64,
) -> AppResult<SessionStatusResponse> {
    let logins = logins(state);
    let attempt = logins
        .get(process_id)
        .filter(|p| p.member_id == member_id && p.expires_at > state.clock.now())
        .ok_or_else(expired)?;
    // The sidecar consumes the attempt whatever the outcome.
    logins.remove(process_id);
    finish_sign_in(state, process_id, member_id, attempt.generation).await
}

async fn finish_sign_in(
    state: &AppState,
    process_id: &str,
    member_id: i64,
    generation: u64,
) -> AppResult<SessionStatusResponse> {
    let response: SidecarSessionState = auth_post(
        state,
        "/complete",
        &json!({ "processId": process_id }),
        COMPLETE_TIMEOUT,
        "Could not finish the Société Générale login",
    )
    .await?;
    let Some(plain_state) = response.session_state.filter(|s| clean(Some(s)).is_some()) else {
        return Err(invalid("Société Générale did not return a session").into());
    };
    let logins = logins(state);
    let template = template();
    let (job, stored) = {
        let _write = logins.write_lock().await;
        if generation != logins.generation(member_id) {
            return Err(expired());
        }
        let mut tx = state.db.begin().await?;
        let job = template
            .insert_queued(
                state,
                &mut tx.as_handle(),
                member_id,
                plain_state,
                false,
                |_| Ok(()),
            )
            .await?;
        let stored = session::find(&mut tx, BANK, member_id)
            .await?
            .ok_or_else(|| AppError::internal("queued sidecar session missing after insert"))?;
        tx.commit().await?;
        (job, stored)
    };
    template.submit(state, job)?;
    Ok(to_status(&stored))
}

// --- sync ------------------------------------------------------------------------------

pub async fn queue_sync(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    let session = template().queue(state, member_id, false).await?;
    Ok(to_status(&session))
}

pub struct Strategy;

pub struct Prepared {
    accounts: Vec<PreparedAccount>,
    unsupported: Vec<String>,
}

struct PreparedAccount {
    external_id: String,
    name: String,
    account_type: AccountType,
    balance_eur: Decimal,
    iban: Option<String>,
    fr_account_number: Option<String>,
}

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Prepared;

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Prepared> {
        let client = SidecarClient::new(state, BANK, SidecarErrorCode::SessionExpired);
        let message = "Could not fetch Société Générale accounts";
        let response = client
            .post_raw(
                "/accounts",
                &json!({ "sessionState": job.plain_state }),
                ACCOUNTS_TIMEOUT,
            )
            .await
            .map_err(|e| client.map_call_error(message, e))?;
        if !response.is_success() {
            return Err(client
                .map_status(message, &response, Some(SidecarErrorCode::SessionExpired))
                .into());
        }
        let raw_value: Value = serde_json::from_slice(&response.body).map_err(|_| {
            client.coded(
                SidecarErrorCode::UpstreamUnavailable,
                "Société Générale returned malformed JSON",
            )
        })?;
        // Persist any rotated cookie jar before decoding or validating account rows so a rejected
        // snapshot never leaves the session holding an invalidated jar.
        let session_state = raw_value
            .get("sessionState")
            .and_then(Value::as_str)
            .map(str::to_owned);
        store_refreshed_state(state, job, session_state).await?;
        let snapshot: AccountsSnapshot = serde_json::from_value(raw_value).map_err(|_| {
            client.coded(
                SidecarErrorCode::UpstreamUnavailable,
                "Could not decode the Société Générale sidecar answer",
            )
        })?;
        Ok(prepare(snapshot)?)
    }

    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        prepared: &Prepared,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        if members::find_by_id(&mut *conn, job.member_id)
            .await?
            .is_none()
        {
            return Err(AppError::NotFound("Family member not found".to_owned()).into());
        }
        // Read before the upserts: only what a previous SG sync imported can be closed.
        let imported = accounts::find_all_by_member_and_external_id_prefix(
            &mut *conn,
            job.member_id,
            EXTERNAL_ID_PREFIX,
        )
        .await?;
        let mut touched_ids = HashSet::new();
        for data in &prepared.accounts {
            if let Some(id) = upsert_account(state, conn, data, job.member_id, synced_at).await?
                && !touched_ids.insert(id)
            {
                return Err(invalid(
                    "Société Générale returned duplicate accounts resolving to the same row",
                )
                .into());
            }
        }
        close_unlisted_accounts(
            state,
            conn,
            prepared,
            imported,
            &touched_ids,
            job.member_id,
            synced_at,
        )
        .await
    }

    fn price_needs(&self, prepared: &Prepared) -> PriceNeeds {
        let mut needs = PriceNeeds::default();
        for account in &prepared.accounts {
            needs.account(account.account_type, "EUR", None, [""; 0]);
        }
        needs
    }

    fn describe(&self, prepared: &Prepared) -> String {
        format!(
            "accounts={}, unsupported={}",
            prepared.accounts.len(),
            prepared.unsupported.len()
        )
    }

    fn redacts_unexpected_failures(&self) -> bool {
        true
    }
}

/// The sidecar rotates the cookie jar on every read: the new one replaces the stored one while
/// the job still owns the session.
async fn store_refreshed_state(
    state: &AppState,
    job: &SyncJob,
    plain_state: Option<String>,
) -> JobResult<()> {
    let Some(plain_state) = plain_state.filter(|s| clean(Some(s)).is_some()) else {
        return Ok(());
    };
    let mut tx = state.db.begin().await?;
    if let Some(mut current) =
        session::find_by_id_for_update(&mut tx, job.session_id, job.member_id).await?
        && current.active
        && current.sync_status == SidecarSyncStatus::Running
    {
        let now = state.clock.now();
        current.update_session_state(state.crypto.encrypt(&plain_state)?, now);
        session::save(&mut tx, &current, now).await?;
    }
    tx.commit().await?;
    Ok(())
}

fn invalid(message: &str) -> SyncError {
    error(SidecarErrorCode::InvalidData, message)
}

fn prepare(snapshot: AccountsSnapshot) -> Result<Prepared, SyncError> {
    let raw = snapshot.accounts.unwrap_or_default();
    if raw.is_empty() {
        return Err(error(
            SidecarErrorCode::PortfolioIncomplete,
            "Société Générale returned no account",
        ));
    }
    let mut seen = HashSet::new();
    let mut accounts = Vec::with_capacity(raw.len());
    for account in raw {
        if account.snapshot_complete != Some(true) {
            return Err(error(
                SidecarErrorCode::PortfolioIncomplete,
                "Société Générale returned an incomplete snapshot",
            ));
        }
        let prepared = prepare_account(account)?;
        if !seen.insert(prepared.external_id.clone()) {
            return Err(invalid("Société Générale returned duplicate accounts"));
        }
        accounts.push(prepared);
    }
    let raw_unsupported = snapshot.unsupported.unwrap_or_default();
    if raw_unsupported.len() > MAX_UNSUPPORTED {
        return Err(invalid(
            "Société Générale returned too many unsupported accounts",
        ));
    }
    let unsupported = raw_unsupported
        .into_iter()
        .filter_map(|u| clean(u.external_id.as_deref()))
        .collect();
    Ok(Prepared {
        accounts,
        unsupported,
    })
}

fn prepare_account(account: AccountData) -> Result<PreparedAccount, SyncError> {
    let account_type = match account.kind.as_deref() {
        Some("CHECKING") => AccountType::Checking,
        Some("LIVRET_A") => AccountType::LivretA,
        Some("LDDS") => AccountType::Ldds,
        // Never guess: an unknown kind means the format moved under us.
        _ => {
            return Err(error(
                SidecarErrorCode::UpstreamFormatChanged,
                "Société Générale returned an unknown account kind",
            ));
        }
    };
    let number = clean(account.external_id.as_deref())
        .and_then(|id| id.strip_prefix(EXTERNAL_ID_PREFIX).map(str::to_owned))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric()))
        .ok_or_else(|| invalid("Société Générale returned an invalid account identifier"))?;
    let external_id = format!("{EXTERNAL_ID_PREFIX}{number}");
    if external_id.len() > MAX_EXTERNAL_ID_LENGTH {
        return Err(invalid(
            "Société Générale returned an invalid account identifier",
        ));
    }
    let Some(balance) = account.balance else {
        return Err(invalid(
            "Société Générale returned an account without a balance",
        ));
    };
    if !clean(account.currency.as_deref()).is_some_and(|c| c.eq_ignore_ascii_case("EUR")) {
        return Err(invalid("Société Générale returned a non-euro account"));
    }
    if account_type != AccountType::Checking && balance < Decimal::ZERO {
        return Err(invalid(
            "Société Générale returned a negative balance on a savings product",
        ));
    }
    let iban = verified_iban(account.iban.as_deref());
    let fr_number = (account_type == AccountType::Checking)
        .then(|| fr_account_number(&number))
        .flatten();
    Ok(PreparedAccount {
        external_id,
        name: limit(account.name.as_deref(), 100, "Société Générale account"),
        account_type,
        balance_eur: balance,
        iban,
        fr_account_number: fr_number,
    })
}

fn snapshot_context(state: &AppState) -> SnapshotContext<'_> {
    SnapshotContext {
        prices: &*state.ledger.prices,
        today: state.clock.today(),
        now: state.clock.now(),
    }
}

async fn find_existing_account(
    conn: &mut DbHandle<'_>,
    data: &PreparedAccount,
    member_id: i64,
) -> JobResult<Option<Account>> {
    if let Some(account) =
        accounts::find_by_external_id_and_member(&mut *conn, &data.external_id, member_id).await?
    {
        return Ok(Some(account));
    }
    if data.account_type != AccountType::Checking {
        return Ok(None);
    }
    // Enable Banking rewrites external_account_id on its own sync, so run this reconciliation
    // on every sync for payment accounts of the member in SG's provider family. Only fall back to
    // the 11-character French account number when SG did not supply a verified IBAN.
    if let Some(iban) = &data.iban {
        if let Some(account) = accounts::find_first_payment_by_iban_member_and_providers(
            &mut *conn,
            iban,
            member_id,
            PROVIDER_FAMILY,
        )
        .await?
        {
            return Ok(Some(account));
        }
    } else if let Some(acct_num) = &data.fr_account_number
        && let Some(account) = accounts::find_first_payment_by_fr_account_number(
            &mut *conn,
            acct_num,
            member_id,
            PROVIDER_FAMILY,
        )
        .await?
    {
        return Ok(Some(account));
    }
    Ok(None)
}

async fn is_soft_deleted(
    conn: &mut DbHandle<'_>,
    data: &PreparedAccount,
    member_id: i64,
) -> JobResult<bool> {
    if accounts::exists_soft_deleted_by_external_id(&mut *conn, &data.external_id, member_id)
        .await?
    {
        return Ok(true);
    }
    if data.account_type != AccountType::Checking {
        return Ok(false);
    }
    if let Some(iban) = &data.iban {
        if accounts::exists_soft_deleted_by_iban(
            &mut *conn,
            iban,
            member_id,
            None,
            Some(PROVIDER_FAMILY),
        )
        .await?
        {
            return Ok(true);
        }
    } else if let Some(acct_num) = &data.fr_account_number
        && accounts::exists_soft_deleted_payment_by_fr_account_number(
            &mut *conn,
            acct_num,
            member_id,
            PROVIDER_FAMILY,
        )
        .await?
    {
        return Ok(true);
    }
    Ok(false)
}

async fn lock_live_account(
    conn: &mut DbHandle<'_>,
    account_id: i64,
) -> sqlx::Result<Option<Account>> {
    let live: Option<i64> = crate::db::query_scalar(
        "SELECT id FROM account WHERE id = $1 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(account_id)
    .fetch_optional(&mut *conn)
    .await?;
    if live.is_none() {
        return Ok(None);
    }
    accounts::find_by_id(&mut *conn, account_id).await
}

async fn upsert_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    data: &PreparedAccount,
    member_id: i64,
    synced_at: DateTime<Utc>,
) -> JobResult<Option<i64>> {
    let existing = find_existing_account(conn, data, member_id).await?;
    let mut account = match existing {
        Some(account) => {
            let Some(fresh) = lock_live_account(conn, account.id).await? else {
                return Ok(None);
            };
            // Respect a member who took over the account manually, even concurrently.
            if fresh.is_manual {
                return Ok(Some(fresh.id));
            }
            fresh
        }
        None => {
            // An account the member deleted, such as one held for someone else, stays deleted.
            if is_soft_deleted(conn, data, member_id).await? {
                return Ok(None);
            }
            let mut draft = NewAccount::new(member_id, data.name.clone(), data.account_type);
            draft.external_account_id = Some(data.external_id.clone());
            draft.provider = Some(PROVIDER.to_owned());
            draft.is_manual = false;
            draft.color = color_for(data.account_type).to_owned();
            accounts::insert(&mut *conn, &draft, state.clock.now()).await?
        }
    };
    account.name = data.name.clone();
    account.account_type = data.account_type;
    account.provider = Some(PROVIDER.to_owned());
    account.external_account_id = Some(data.external_id.clone());
    if let Some(iban) = &data.iban {
        account.iban = Some(iban.clone());
    }
    account.currency = "EUR".to_owned();
    account.is_manual = false;
    account.current_balance = data.balance_eur;
    account.cash_balance = None;
    account.last_synced_at = Some(synced_at);
    // Keep any existing logo_url (for example, adopted from Enable Banking).
    let saved = accounts::update(&mut *conn, &account, state.clock.now()).await?;
    let ctx: SnapshotContext<'_> = snapshot_context(state);
    snapshots::upsert(
        &mut *conn,
        saved.id,
        data.balance_eur,
        data.balance_eur,
        ctx.today,
        ctx.now,
    )
    .await?;
    Ok(Some(saved.id))
}

/// An account previously imported by SG that a complete snapshot no longer lists is closed at 0.
async fn close_unlisted_accounts(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    prepared: &Prepared,
    imported: Vec<Account>,
    touched_ids: &HashSet<i64>,
    member_id: i64,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    let present: HashSet<&str> = prepared
        .accounts
        .iter()
        .map(|a| a.external_id.as_str())
        .chain(prepared.unsupported.iter().map(String::as_str))
        .collect();
    let ctx: SnapshotContext<'_> = snapshot_context(state);
    for account in imported {
        if account.is_manual || touched_ids.contains(&account.id) {
            continue;
        }
        let Some(mut account) = lock_live_account(conn, account.id).await? else {
            continue;
        };
        if account.is_manual {
            continue;
        }
        let Some(external_id) = account.external_account_id.as_deref() else {
            continue;
        };
        if !external_id.starts_with(EXTERNAL_ID_PREFIX) || present.contains(external_id) {
            continue;
        }
        account.current_balance = Decimal::ZERO;
        account.cash_balance = None;
        account.last_synced_at = Some(synced_at);
        let saved = accounts::update(&mut *conn, &account, state.clock.now()).await?;
        snapshots::upsert(
            &mut *conn,
            saved.id,
            Decimal::ZERO,
            Decimal::ZERO,
            ctx.today,
            ctx.now,
        )
        .await?;
        tracing::info!(
            "Société Générale closed unlisted account (member={member_id}; id={})",
            saved.id
        );
    }
    Ok(())
}

fn color_for(account_type: AccountType) -> &'static str {
    match account_type {
        AccountType::Checking => "#0284c7",
        _ => "#16a34a",
    }
}

// --- status ----------------------------------------------------------------------------

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(template()
        .find(state, member_id)
        .await?
        .map_or_else(SessionStatusResponse::inactive, |s| to_status(&s)))
}

/// Forgets the stored session in Picsou only and cancels any login in flight.
pub async fn clear_session(state: &AppState, member_id: i64) -> AppResult<bool> {
    {
        let logins = logins(state);
        let _write = logins.write_lock().await;
        logins.forget_member(member_id);
    }
    template().clear(state, member_id).await
}

pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    template().recover_interrupted(state).await
}

/// The daily scheduler's entry.
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template().resync_reporting(state, member_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_iban_accepts_only_valid_checksums() {
        assert_eq!(
            verified_iban(Some("FR31 3000 3012 3400 0501 2345 699")).as_deref(),
            Some("FR3130003012340005012345699")
        );
        // Tampered check digit fails mod-97.
        assert_eq!(verified_iban(Some("FR3230003012340005012345699")), None);
        assert_eq!(verified_iban(Some("not-an-iban")), None);
        assert_eq!(verified_iban(None), None);
    }

    #[test]
    fn fr_account_number_extracts_eleven_char_segment() {
        assert_eq!(
            fr_account_number("00050123456").as_deref(),
            Some("00050123456")
        );
        assert_eq!(
            fr_account_number("0123400050123456").as_deref(),
            Some("00050123456")
        );
        assert_eq!(
            fr_account_number("30003012340005012345699").as_deref(),
            Some("00050123456")
        );
        assert_eq!(fr_account_number("1234"), None);
    }
}
