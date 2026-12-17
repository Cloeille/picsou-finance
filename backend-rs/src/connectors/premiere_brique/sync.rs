//! The La Première Brique login, the queued import and how its answer becomes accounts.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::db::DbHandle;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::json;
use unicode_normalization::UnicodeNormalization;

use crate::AppState;
use crate::connectors::sidecar::session;
use crate::connectors::sidecar::template::error;
use crate::connectors::sidecar::{
    JobResult, SessionStatusResponse, SidecarClient, SidecarSession, SyncError, SyncJob,
    SyncStrategy, SyncTemplate,
};
use crate::db::AsDbHandle;
use crate::error::{AppError, AppResult};
use crate::ledger::accounts::{self, NewAccount};
use crate::ledger::categorize;
use crate::ledger::members;
use crate::ledger::model::{Account, AccountType};
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::sidecar_import::{self, SidecarProvider};
use crate::ledger::transactions;
use crate::ledger::valuation::{self, SnapshotContext};

use super::names::display_name_or;
use super::wallet::{self, Instalment, WalletOperation};

const BANK: SidecarBank = SidecarBank::PremiereBrique;
pub const PROVIDER: &str = "La Première Brique";
// Every account this connector writes has an external id starting with "premiere_brique_", which
// is how `accounts::connection` traces an account back to its connection.
const EXTERNAL_ID_PREFIX: &str = "premiere_brique_";
const LOAN_PREFIX: &str = "premiere_brique_loan_";
const PENDING_PREFIX: &str = "premiere_brique_pending_";
const WALLET_ID: &str = "premiere_brique_wallet";
const WALLET_NAME: &str = "La Première Brique";
const COLOR: &str = "#c2410c";
/// One sign-in in a headful browser, the reCAPTCHA wait included.
const AUTH_TIMEOUT: Duration = Duration::from_secs(120);
/// Two exports, each pushed by LPB once built: about 30 s on a live account, 90 s each at worst.
const PORTFOLIO_TIMEOUT: Duration = Duration::from_secs(300);
const NO_SESSION: &str = "La Première Brique opened no session";

/// Per member, how many times the connection was removed: a sign-in that started before a removal
/// must not store its session after it (the sidecar call can take a minute, reCAPTCHA included).
static GENERATIONS: LazyLock<Mutex<HashMap<(usize, i64), u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn generation_key(state: &AppState, member_id: i64) -> (usize, i64) {
    (std::ptr::from_ref(&state.connectors) as usize, member_id)
}

fn generations() -> MutexGuard<'static, HashMap<(usize, i64), u64>> {
    GENERATIONS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn generation(state: &AppState, member_id: i64) -> u64 {
    generations()
        .get(&generation_key(state, member_id))
        .copied()
        .unwrap_or(0)
}

/// Voids any sign-in in flight for the member: called when the session or the connection goes.
pub fn forget_member(state: &AppState, member_id: i64) {
    *generations()
        .entry(generation_key(state, member_id))
        .or_insert(0) += 1;
}

fn client(state: &AppState) -> SidecarClient {
    SidecarClient::new(state, BANK, SidecarErrorCode::SessionExpired)
}

fn template() -> SyncTemplate<Strategy> {
    SyncTemplate::new(BANK, Strategy, true)
}

pub async fn recover_interrupted_syncs(state: &AppState) -> sqlx::Result<u64> {
    template().recover_interrupted(state).await
}

/// Signs in once and queues the first import. A refused sign-in leaves the member's session as
/// it was: only a session the sidecar opened replaces it.
pub async fn authenticate(
    state: &AppState,
    email: &str,
    password: &str,
    member_id: i64,
) -> AppResult<SessionStatusResponse> {
    let started = generation(state, member_id);
    let result: crate::connectors::sidecar::SidecarInitiate = client(state)
        .post(
            "/initiate",
            &json!({ "email": email, "password": password }),
            AUTH_TIMEOUT,
            "Could not sign in to La Première Brique",
            Some(SidecarErrorCode::InvalidCredentials),
        )
        .await?;
    let plain_state = result
        .session_state
        .filter(|s| !s.trim().is_empty() && !result.mfa_required)
        .ok_or_else(|| error(SidecarErrorCode::InvalidData, NO_SESSION))?;
    let mut tx = state.db.begin().await?;
    members::lock_or_throw(&mut tx, member_id).await?;
    if generation(state, member_id) != started {
        return Err(error(
            SidecarErrorCode::SessionExpired,
            "The La Première Brique connection was removed during the sign-in",
        )
        .into());
    }
    let job = template()
        .insert_queued(
            state,
            &mut tx.as_handle(),
            member_id,
            plain_state,
            false,
            |_| Ok(()),
        )
        .await?;
    // Read before the commit: once it is committed, nothing fallible may stand between it and
    // the job's submission, or the session would stay QUEUED with no job behind it.
    let status = SessionStatusResponse::of(
        &session::find(&mut tx, BANK, member_id)
            .await?
            .ok_or_else(|| AppError::internal("queued La Première Brique session missing"))?,
    );
    tx.commit().await?;
    template().submit(state, job)?;
    Ok(status)
}

pub async fn queue_sync(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(SessionStatusResponse::of(
        &template().queue(state, member_id, false).await?,
    ))
}

pub async fn get_status(state: &AppState, member_id: i64) -> AppResult<SessionStatusResponse> {
    Ok(template()
        .find(state, member_id)
        .await?
        .map_or_else(SessionStatusResponse::inactive, |s| {
            SessionStatusResponse::of(&s)
        }))
}

pub async fn clear_session(state: &AppState, member_id: i64) -> AppResult<bool> {
    forget_member(state, member_id);
    template().clear(state, member_id).await
}

/// The scheduled sync: it reuses the stored session and never signs in.
pub async fn resync_reporting(state: &AppState, member_id: i64) -> SourceSyncResult {
    template().resync_reporting(state, member_id).await
}

/// What `/portfolio` answers; only the fields the import uses are read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub currency: Option<String>,
    #[serde(default)]
    pub loans: Vec<Loan>,
    pub loans_total_eur: Option<Decimal>,
    /// The schedule, paid instalments included: it splits a repayment into capital and interest.
    /// None when absent or unreadable: the wallet operations are then not imported, the rest is.
    #[serde(default, deserialize_with = "lenient")]
    pub instalments: Option<Vec<Instalment>>,
    pub wallet_eur: Option<Decimal>,
    /// Every wallet operation since the account opened; None when the wallet export failed, or
    /// when an operation could not be read (the loans and balances are still written).
    #[serde(default, deserialize_with = "lenient")]
    pub wallet_operations: Option<Vec<WalletOperation>>,
    /// None when the sidecar could not read the wallet export: the loans and the wallet balance
    /// are still written, the pending subscriptions are left as they were.
    pub pending_subscriptions: Option<Vec<PendingSubscription>>,
    /// False when the wallet's operations do not add up to its balance: a subscription made
    /// between the two reads would then be counted in both. The subscriptions are left as they
    /// were until a read agrees.
    pub wallet_reconciled: Option<bool>,
    #[serde(default)]
    pub snapshot_complete: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Loan {
    pub loan_id: String,
    pub name: String,
    pub invested_eur: Decimal,
    pub value_eur: Decimal,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingSubscription {
    pub project: String,
    pub amount_eur: Decimal,
}

/// A field only the wallet import reads: one that does not parse leaves that import out, not the
/// whole read. Only the kind of error is logged, never the values (labels, amounts).
fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|v| match serde_json::from_value(v) {
        Ok(parsed) => Some(parsed),
        Err(e) => {
            tracing::warn!(
                "La Première Brique sent a wallet field that could not be read ({:?}): the wallet \
                 operations are not imported",
                e.classify()
            );
            None
        }
    }))
}

/// A project name as a key both exports agree on: lower case, letters and digits only. The
/// wallet's labels carry emoji the loans' names do not; this drops them (and any variation
/// selector). Composed first (NFC), so an accent written as a combining mark is not dropped
/// from one name and kept in the other, as the sidecar's own key does.
pub(super) fn project_key(name: &str) -> String {
    name.nfc()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn pending_external_id(project: &str) -> String {
    format!("{PENDING_PREFIX}{}", project_key(project).replace(' ', "-"))
}

/// Refuses a snapshot that cannot be written as it is.
fn validate(snapshot: &Snapshot) -> Result<(), SyncError> {
    if snapshot.currency.as_deref() != Some("EUR") {
        return Err(error(
            SidecarErrorCode::InvalidData,
            "La Première Brique returned a portfolio not in euros",
        ));
    }
    let mut seen = HashSet::new();
    for loan in &snapshot.loans {
        if loan.loan_id.trim().is_empty() || loan.name.trim().is_empty() {
            return Err(error(
                SidecarErrorCode::InvalidData,
                "La Première Brique returned a loan without an id or a name",
            ));
        }
        if !seen.insert(loan.loan_id.as_str()) {
            // One account per loan: the same id twice would write it from two lines.
            return Err(error(
                SidecarErrorCode::InvalidData,
                "La Première Brique returned the same loan twice",
            ));
        }
        if loan.value_eur < Decimal::ZERO || loan.invested_eur < Decimal::ZERO {
            return Err(error(
                SidecarErrorCode::InvalidData,
                "La Première Brique returned a negative loan amount",
            ));
        }
    }
    // The sidecar's own total, checked again: a stale sidecar image is what would skip it.
    let total: Decimal = snapshot.loans.iter().map(|l| l.value_eur).sum();
    if snapshot.loans_total_eur != Some(total) {
        return Err(error(
            SidecarErrorCode::PortfolioIncomplete,
            "The La Première Brique loans do not add up to their total",
        ));
    }
    if snapshot.wallet_eur.is_none_or(|w| w < Decimal::ZERO) {
        return Err(error(
            SidecarErrorCode::InvalidData,
            "La Première Brique returned no valid wallet balance",
        ));
    }
    if snapshot
        .pending_subscriptions
        .iter()
        .flatten()
        .any(|p| p.amount_eur <= Decimal::ZERO || project_key(&p.project).is_empty())
    {
        return Err(error(
            SidecarErrorCode::InvalidData,
            "La Première Brique returned an invalid pending subscription",
        ));
    }
    Ok(())
}

/// The wallet operations this read can be trusted with: none when the export failed or did not
/// add up to the balance, within the sidecar's 5 cents (LPB rounds each withholding line to the
/// cent). A line missing beyond that would shift the numbered ids of the identical lines after it.
fn known_operations(snapshot: &Snapshot) -> Option<&Vec<WalletOperation>> {
    snapshot
        .wallet_operations
        .as_ref()
        .filter(|_| snapshot.wallet_reconciled == Some(true))
}

/// The subscriptions this read can be trusted with: none when the wallet export failed, or when
/// the wallet's operations did not add up to its balance (a subscription made between the two
/// reads would be counted in both). The accounts already written are then left as they were.
fn known_subscriptions(snapshot: &Snapshot) -> Option<&Vec<PendingSubscription>> {
    snapshot
        .pending_subscriptions
        .as_ref()
        .filter(|_| snapshot.wallet_reconciled != Some(false))
}

/// One account to write: its external id, name, type, balance and the amount invested.
struct Line {
    external_id: String,
    name: String,
    account_type: AccountType,
    balance: Decimal,
    invested: Option<Decimal>,
}

/// The accounts a snapshot writes. A repaid loan gets no new account (dozens of them would
/// crowd the list at 0); one already imported is still written, at its value, 0 once repaid.
fn lines(snapshot: &Snapshot, imported: &HashSet<String>) -> Vec<Line> {
    let mut lines: Vec<Line> = snapshot
        .loans
        .iter()
        .map(|loan| Line {
            external_id: format!("{LOAN_PREFIX}{}", loan.loan_id),
            name: display_name_or(&loan.name, PROVIDER),
            account_type: AccountType::Crowdfunding,
            balance: loan.value_eur,
            invested: Some(loan.invested_eur),
        })
        .filter(|line| line.balance > Decimal::ZERO || imported.contains(&line.external_id))
        .collect();
    // A subscription whose project already has a loan is that loan: the collection closed,
    // whatever the wallet's label made of the name. Two subscriptions with one key add up.
    let with_loan: HashSet<String> = snapshot
        .loans
        .iter()
        .map(|l| project_key(&l.name))
        .collect();
    let mut subscriptions: Vec<Line> = Vec::new();
    for pending in known_subscriptions(snapshot).into_iter().flatten() {
        if with_loan.contains(&project_key(&pending.project)) {
            continue;
        }
        let external_id = pending_external_id(&pending.project);
        match subscriptions
            .iter_mut()
            .find(|l| l.external_id == external_id)
        {
            Some(line) => {
                line.balance += pending.amount_eur;
                line.invested = Some(line.balance);
            }
            None => subscriptions.push(Line {
                external_id,
                name: display_name_or(&pending.project, PROVIDER),
                account_type: AccountType::Crowdfunding,
                balance: pending.amount_eur,
                invested: Some(pending.amount_eur),
            }),
        }
    }
    lines.extend(subscriptions);
    lines.push(Line {
        external_id: WALLET_ID.to_owned(),
        name: WALLET_NAME.to_owned(),
        account_type: AccountType::Checking,
        balance: snapshot.wallet_eur.unwrap_or_default(),
        invested: None,
    });
    lines
}

pub struct Strategy;

#[async_trait]
impl SyncStrategy for Strategy {
    type Prepared = Snapshot;

    fn renewal_only_error(
        &self,
        original: &str,
        replacement: &str,
        code: &str,
    ) -> Option<SidecarErrorCode> {
        crate::connectors::sidecar::cookie_renewal::verified_renewal(
            BANK,
            original,
            replacement,
            code,
        )
    }

    async fn fetch(&self, state: &AppState, job: &SyncJob) -> JobResult<Snapshot> {
        let message = "Could not read the La Première Brique portfolio";
        let snapshot = template()
            .read_rotating_snapshot(
                state,
                job,
                client(state),
                "/portfolio",
                PORTFOLIO_TIMEOUT,
                message,
            )
            .await?
            .ok_or_else(|| error(SidecarErrorCode::UpstreamUnavailable, message))?;
        validate(&snapshot)?;
        Ok(snapshot)
    }

    /// A subscription account whose project now has a loan becomes that loan's account,
    /// so its history carries on. Accounts no longer listed are kept at zero.
    async fn commit(
        &self,
        state: &AppState,
        conn: &mut DbHandle<'_>,
        _session: &mut SidecarSession,
        job: &SyncJob,
        snapshot: &Snapshot,
        synced_at: DateTime<Utc>,
    ) -> JobResult<()> {
        if members::find_by_id(&mut *conn, job.member_id)
            .await?
            .is_none()
        {
            return Err(AppError::NotFound("Family member not found".to_owned()).into());
        }
        let mut imported: HashMap<String, Account> =
            accounts::find_all_by_member_and_external_id_prefix(
                &mut *conn,
                job.member_id,
                EXTERNAL_ID_PREFIX,
            )
            .await?
            .into_iter()
            .filter_map(|a| a.external_account_id.clone().map(|id| (id, a)))
            .collect();
        adopt_collected_subscriptions(conn, snapshot, &mut imported, synced_at).await?;
        let ids: HashSet<String> = imported.keys().cloned().collect();
        let written = lines(snapshot, &ids);
        for line in &written {
            upsert(state, conn, line, job.member_id, synced_at).await?;
        }
        let listed: HashSet<&str> = written.iter().map(|l| l.external_id.as_str()).collect();
        // Compared by external id, never by the account's name: the name is shown without emoji
        // (`display_name`), which drops some characters the project key keeps.
        let with_loan: HashSet<String> = snapshot
            .loans
            .iter()
            .map(|l| pending_external_id(&l.name))
            .collect();
        for (external_id, account) in imported {
            let unlisted = !listed.contains(external_id.as_str());
            // Without the wallet export a subscription is unknown, not gone, unless its project
            // has a loan by now.
            let unknown = external_id.starts_with(PENDING_PREFIX)
                && known_subscriptions(snapshot).is_none()
                && !with_loan.contains(&external_id);
            if unlisted
                && !unknown
                && !account.is_manual
                && account.current_balance != Decimal::ZERO
            {
                close(state, conn, account, synced_at).await?;
            }
        }
        import_wallet_operations(state, conn, snapshot, job.member_id).await
    }

    fn describe(&self, snapshot: &Snapshot) -> String {
        format!(
            "loans={}; pending={}; complete={}",
            snapshot.loans.len(),
            snapshot.pending_subscriptions.as_ref().map_or(0, Vec::len),
            snapshot.snapshot_complete
        )
    }
}

/// The wallet's operations as transactions on its account, gross, the withholdings as lines of
/// their own; one already stored (same key) is not written again.
async fn import_wallet_operations(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    snapshot: &Snapshot,
    member_id: i64,
) -> JobResult<()> {
    let Some(operations) = known_operations(snapshot) else {
        if snapshot.wallet_operations.is_some() {
            match snapshot.wallet_reconciled {
                Some(false) => tracing::warn!(
                    "La Première Brique wallet operations do not add up to the balance: \
                     none imported (member={member_id})"
                ),
                _ => tracing::warn!(
                    "La Première Brique sent no reconciliation of the wallet operations: \
                     none imported (member={member_id})"
                ),
            }
        }
        return Ok(());
    };
    let Some(instalments) = snapshot.instalments.as_deref() else {
        // Without the schedule every repayment would be stored whole, and never split later.
        tracing::warn!(
            "La Première Brique sent no readable schedule: no wallet operation imported \
             (member={member_id})"
        );
        return Ok(());
    };
    // A soft-deleted wallet was not written back: its operations are not either.
    let Some(account) =
        accounts::find_by_external_id_and_member(&mut *conn, WALLET_ID, member_id).await?
    else {
        return Ok(());
    };
    let now = state.clock.now();
    // Every operation's three forms, in one query: a number written under any of them stays
    // as written, whatever operation holds it now.
    let candidate_keys: Vec<String> = wallet::keys(operations)
        .into_iter()
        .flat_map(|key| [format!("{key}:capital"), format!("{key}:interest"), key])
        .collect();
    let stored: HashSet<String> =
        transactions::stored_external_ids(&mut *conn, member_id, &candidate_keys)
            .await?
            .into_iter()
            .filter(|t| t.account_id == account.id)
            .map(|t| t.external_id)
            .collect();
    let rows = wallet::transactions(operations, instalments, &stored);
    let knowledge_base = state.ledger.knowledge_base_on(&mut *conn).await?;
    let context = categorize::load_context_on(&mut *conn, knowledge_base, member_id, now).await?;
    let inserted = sidecar_import::import(
        conn,
        &account,
        &rows,
        &context,
        SidecarProvider::PremiereBrique,
        now,
    )
    .await?;
    if inserted > 0 {
        tracing::info!(
            "La Première Brique imported {inserted} wallet transactions (account={})",
            account.id
        );
    }
    Ok(())
}

/// A subscription account whose project now has a loan with no account of its own takes that
/// loan's external id: the collection closed, the money is the same. The loan's arrival is the
/// proof, so this runs even when the wallet export (and so the pending list) could not be read.
async fn adopt_collected_subscriptions(
    conn: &mut DbHandle<'_>,
    snapshot: &Snapshot,
    imported: &mut HashMap<String, Account>,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    for loan in &snapshot.loans {
        let loan_id = format!("{LOAN_PREFIX}{}", loan.loan_id);
        if imported.contains_key(&loan_id) {
            continue;
        }
        let Some(mut account) = imported.remove(&pending_external_id(&loan.name)) else {
            continue;
        };
        account.external_account_id = Some(loan_id.clone());
        let account = accounts::update(&mut *conn, &account, synced_at).await?;
        tracing::info!(
            "La Première Brique subscription became a loan (account={})",
            account.id
        );
        imported.insert(loan_id, account);
    }
    Ok(())
}

async fn upsert(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    line: &Line,
    member_id: i64,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    let existing =
        accounts::find_by_external_id_and_member(&mut *conn, &line.external_id, member_id).await?;
    let mut account = match existing {
        Some(account) => account,
        None => {
            if accounts::exists_soft_deleted_by_external_id(
                &mut *conn,
                &line.external_id,
                member_id,
            )
            .await?
            {
                tracing::info!(
                    "La Première Brique skipped a soft-deleted account (member={member_id})"
                );
                return Ok(());
            }
            let mut draft = NewAccount::new(member_id, line.name.clone(), line.account_type);
            draft.provider = Some(PROVIDER.to_owned());
            draft.external_account_id = Some(line.external_id.clone());
            draft.is_manual = false;
            draft.color = COLOR.to_owned();
            draft.current_balance = line.balance;
            draft.last_synced_at = Some(synced_at);
            accounts::insert(&mut *conn, &draft, synced_at).await?
        }
    };
    account.name = line.name.clone();
    account.account_type = line.account_type;
    account.provider = Some(PROVIDER.to_owned());
    account.currency = "EUR".to_owned();
    account.is_manual = false;
    account.current_balance = line.balance;
    account.provider_invested_eur = line.invested;
    account.last_synced_at = Some(synced_at);
    let account = accounts::update(&mut *conn, &account, synced_at).await?;
    snapshot(state, conn, &account, line.balance, synced_at).await
}

/// An account the snapshot no longer lists (a cancelled subscription): kept, at 0.
async fn close(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    mut account: Account,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    account.current_balance = Decimal::ZERO;
    account.last_synced_at = Some(synced_at);
    let account = accounts::update(&mut *conn, &account, synced_at).await?;
    snapshot(state, conn, &account, Decimal::ZERO, synced_at).await
}

async fn snapshot(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    account: &Account,
    balance: Decimal,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    let today = state.clock.today();
    let ctx = SnapshotContext {
        prices: &*state.ledger.prices,
        today,
        now: synced_at,
    };
    valuation::upsert_snapshot(&mut *conn, &ctx, account, balance, today).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_keys_ignore_emoji_selectors_and_case() {
        assert_eq!(project_key("Le Sapin 🎄"), "le sapin");
        assert_eq!(
            project_key("Résidence  Sapin \u{1F3D7}\u{FE0F}"),
            "résidence sapin"
        );
        assert_eq!(project_key("LE SAPIN"), project_key("le sapin"));
        // A combining accent matches the precomposed letter.
        assert_eq!(project_key("Cafe\u{301} Lyon"), project_key("Café Lyon"));
        assert_eq!(project_key("Cafe\u{301} Lyon"), "café lyon");
        assert_eq!(
            pending_external_id("Le Sapin 🎄"),
            "premiere_brique_pending_le-sapin"
        );
    }
}
