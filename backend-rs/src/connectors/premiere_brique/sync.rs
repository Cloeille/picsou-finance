//! The La Première Brique login, the queued import and how its answer becomes accounts.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::db::DbHandle;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::json;
use unicode_normalization::UnicodeNormalization;

use crate::AppState;
use crate::connectors::sidecar::portfolio::{self as portfolio_write, PortfolioAccount};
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
use crate::ledger::crowdfunding_loans::{self, LoanRecord};
use crate::ledger::model::{Account, AccountType, HoldingDraft};
use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult};
use crate::ledger::sidecar_import::{self, SidecarProvider};
use crate::ledger::transactions;
use crate::ledger::valuation::{self, SnapshotContext};
use crate::ledger::{holdings, members, providers, reconstruct, snapshots};

use super::history;
use super::loans::{self, LoanData};
use super::portfolio;

use super::wallet::{self, Instalment, WalletOperation};

const BANK: SidecarBank = SidecarBank::PremiereBrique;
pub const PROVIDER: &str = providers::PREMIERE_BRIQUE;
// Every account this connector writes has an external id starting with "premiere_brique_", which
// is how `accounts::connection` traces an account back to its connection.
const EXTERNAL_ID_PREFIX: &str = "premiere_brique_";
const PORTFOLIO_ID: &str = "premiere_brique_loans";
const PORTFOLIO_NAME: &str = "La Première Brique (prêts)";
/// The account per loan and per subscription that imports wrote before the single account: the
/// next import removes them.
const RETIRED_PREFIXES: [&str; 2] = ["premiere_brique_loan_", RETIRED_PENDING_PREFIX];
const RETIRED_PENDING_PREFIX: &str = "premiere_brique_pending_";
/// Before any La Première Brique account: where the history of the accounts per loan is read from.
const HISTORY_START: NaiveDate = NaiveDate::from_ymd_opt(2000, 1, 1).expect("a valid date");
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
    /// Each loan's own figures and schedule, read from the same answer (see [`loans`]); None
    /// when they could not be.
    #[serde(skip)]
    pub loan_data: Option<LoanData>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Loan {
    pub loan_id: String,
    /// `OPERATION` or `RENTAL`: the schedule names a project and a kind, not a loan.
    #[serde(default)]
    pub kind: Option<String>,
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
        // A name with no letter or digit has no project key: two of them would share a line.
        if loan.loan_id.trim().is_empty() || project_key(&loan.name).is_empty() {
            return Err(error(
                SidecarErrorCode::InvalidData,
                "La Première Brique returned a loan without an id or a name",
            ));
        }
        if !seen.insert(loan.loan_id.as_str()) {
            // The same loan twice would count its capital twice in its project's line.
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

fn wallet_line(snapshot: &Snapshot) -> Line {
    Line {
        external_id: WALLET_ID.to_owned(),
        name: WALLET_NAME.to_owned(),
        account_type: AccountType::Checking,
        balance: snapshot.wallet_eur.unwrap_or_default(),
        invested: None,
    }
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
        let answer: serde_json::Value = template()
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
        // Decoded twice: the lines read the loans' values, `loans` keeps each loan's details.
        // Decoder errors stay out of the logs: they may quote the payload.
        let mut snapshot = Snapshot::deserialize(&answer)
            .map_err(|_| error(SidecarErrorCode::UpstreamUnavailable, message))?;
        snapshot.loan_data = loans::read(&answer);
        validate(&snapshot)?;
        Ok(snapshot)
    }

    /// Stores the refreshed session, then writes the loans' account, the wallet, and removes the
    /// accounts per loan earlier imports wrote.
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
        let today = state.clock.today();
        let created = write_loans(state, conn, snapshot, job.member_id, synced_at).await?;
        let loans_stored = write_loan_data(conn, snapshot, job.member_id, today, synced_at).await?;
        upsert(
            state,
            conn,
            &wallet_line(snapshot),
            job.member_id,
            synced_at,
        )
        .await?;
        let retired = retired_accounts(conn, job.member_id).await?;
        let first = created.is_some();
        if let Some(account) = created {
            inherit_settings(state, conn, account, &retired).await?;
        }
        migrate_accounts_per_loan(state, conn, job.member_id, &retired, first).await?;
        import_wallet_operations(state, conn, snapshot, job.member_id, today).await?;
        if loans_stored {
            rebuild_loans_history(
                conn,
                snapshot,
                job.member_id,
                today,
                state.clock.zone(),
                synced_at,
            )
            .await?;
        }
        Ok(())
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
    today: NaiveDate,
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
    // A wallet soft-deleted or kept by hand was not written back: its operations are not either.
    let Some(account) = accounts::find_by_external_id_and_member(&mut *conn, WALLET_ID, member_id)
        .await?
        .filter(|a| !a.is_kept_by_hand())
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
    // The days before today's point, walked back from today's balance over the stored
    // transactions: checked first, so that nothing is written when they do not add up.
    let ledger = transactions::find_synced_by_account(&mut *conn, account.id, None).await?;
    let days = history::walk_back(
        ledger.iter().map(|t| (t.date, t.amount)),
        snapshot.wallet_eur.unwrap_or_default(),
        today,
    );
    if let Some(reason) = history::wallet_refusal(&days) {
        tracing::warn!(
            "La Première Brique wallet history not rebuilt, {reason} (account={})",
            account.id
        );
        return Ok(());
    }
    // The import wrote today's point; the reconstruction writes the days the wallet moved, and
    // every other day gets the balance it ended with.
    reconstruct::reconstruct(
        conn,
        &account,
        &*state.ledger.prices,
        snapshot.wallet_eur.unwrap_or_default(),
        today,
        now,
        state.clock.zone(),
    )
    .await?;
    history::fill(
        conn,
        account.id,
        "wallet",
        &days,
        today,
        state.clock.zone(),
        now,
    )
    .await?;
    Ok(())
}

/// The loans account's past days (see [`history`]), from the wallet's operations and the stored
/// loans' schedules, those this read omits included (they keep their paid instalments): only
/// when this import stored the loans and the wallet reconciled.
async fn rebuild_loans_history(
    conn: &mut DbHandle<'_>,
    snapshot: &Snapshot,
    member_id: i64,
    today: NaiveDate,
    zone: chrono_tz::Tz,
    synced_at: DateTime<Utc>,
) -> JobResult<()> {
    let Some(operations) = known_operations(snapshot) else {
        return Ok(());
    };
    let Some(account) =
        accounts::find_by_external_id_and_member(&mut *conn, PORTFOLIO_ID, member_id).await?
    else {
        return Ok(());
    };
    let mut instalments: HashMap<i64, Vec<_>> = HashMap::new();
    for line in crowdfunding_loans::instalments(&mut *conn, account.id, None).await? {
        instalments
            .entry(line.loan_id)
            .or_default()
            .push(line.instalment);
    }
    let records: Vec<LoanRecord> = crowdfunding_loans::find_by_account(&mut *conn, account.id)
        .await?
        .into_iter()
        .map(|loan| LoanRecord {
            instalments: instalments.remove(&loan.id).unwrap_or_default(),
            product: loan.product,
            project_key: loan.project_key,
            name: loan.name,
            status: loan.status,
            rate_percent: loan.rate_percent,
            collected_on: loan.collected_on,
            maturity_on: loan.maturity_on,
            invested_eur: loan.invested_eur,
            capital_repaid_eur: loan.capital_repaid_eur,
            repaid: loan.repaid,
            late: loan.late,
        })
        .collect();
    history::rebuild(conn, &account, operations, &records, today, zone, synced_at).await?;
    Ok(())
}

/// The single `CROWDFUNDING` account, one line per project still owing capital and per subscription
/// still collecting (see [`portfolio`]), each costing its value.
async fn write_loans(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    snapshot: &Snapshot,
    member_id: i64,
    synced_at: DateTime<Utc>,
) -> JobResult<Option<Account>> {
    // Locked until the import ends: a member who makes it manual meanwhile waits for it, or the
    // import sees the change and leaves it alone.
    let existing = accounts::find_all_by_member_and_external_id_prefix_for_update(
        &mut *conn,
        member_id,
        PORTFOLIO_ID,
    )
    .await?
    .into_iter()
    .find(|a| a.external_account_id.as_deref() == Some(PORTFOLIO_ID));
    if existing.as_ref().is_some_and(|a| a.is_manual) {
        // The member took the loans account over: it is theirs, never overwritten.
        tracing::warn!(
            "La Première Brique left the loans account alone: the member made it manual \
             (member={member_id})"
        );
        return Ok(None);
    }
    let retired = retired_accounts(conn, member_id).await?;
    // The subscriptions known before this read: the loans account's lines, or on the first import,
    // the subscription accounts per loan.
    let mut stored: Vec<HoldingDraft> = match &existing {
        Some(account) => holdings::find_by_account(&mut *conn, account.id)
            .await?
            .iter()
            .filter(|h| portfolio::is_subscription(&h.ticker))
            .map(HoldingDraft::from)
            .collect(),
        None => Vec::new(),
    };
    // Keyed by the external id, which a rename leaves alone: `le-sapin` is `le sapin`. Two old
    // accounts of one key both go in: `lines` adds them up.
    let first_import = existing.is_none();
    for a in retired
        .iter()
        .filter(|a| first_import && a.current_balance > Decimal::ZERO)
    {
        let Some(key) = a
            .external_account_id
            .as_deref()
            .and_then(|id| id.strip_prefix(RETIRED_PENDING_PREFIX))
            .map(|key| key.replace('-', " "))
        else {
            continue;
        };
        // Not confirmed by this read: it keeps the time it was last seen.
        let mut line = portfolio::subscription_line(&key, &a.name, a.current_balance, synced_at);
        line.last_synced_at = a.last_synced_at;
        stored.push(line);
    }
    let drafts = portfolio::lines(
        &snapshot.loans,
        known_subscriptions(snapshot),
        &stored,
        synced_at,
    );
    // The accounts per loan still to migrate need a loans account to take their history over, and
    // repaid loans one to be shown from, at 0.
    if drafts.is_empty() && existing.is_none() && retired.is_empty() && snapshot.loans.is_empty() {
        // Never lent and nothing collecting: no account at 0 in the member's list.
        return Ok(None);
    }
    let value: Decimal = drafts.iter().filter_map(|d| d.provider_value_eur).sum();
    let account = PortfolioAccount {
        external_id: PORTFOLIO_ID,
        name: PORTFOLIO_NAME,
        account_type: AccountType::Crowdfunding,
        provider: PROVIDER,
        color: COLOR,
        balance_eur: value,
        cash_balance: None,
        // A loan costs what it still owes: repaid capital is no loss, and the interest is the
        // wallet's (its transactions).
        invested_eur: value,
    };
    let saved =
        portfolio_write::write(state, conn, member_id, &account, &drafts, synced_at).await?;
    Ok(saved.filter(|_| existing.is_none()))
}

/// The loans account stays hidden when every account per loan it replaces was: the member had
/// chosen not to see LPB. Only on the import that creates it. (A crowdfunding account takes no
/// ownership shares, so there are none to carry over.)
async fn inherit_settings(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    mut account: Account,
    retired: &[Account],
) -> JobResult<()> {
    if !retired.is_empty() && retired.iter().all(|a| a.hidden) {
        account.hidden = true;
        accounts::update(&mut *conn, &account, state.clock.now()).await?;
    }
    Ok(())
}

/// Each loan's figures and schedule, on the loans account; none when there is no such account
/// (nothing lent yet, or the member deleted it). Returns whether they were stored.
async fn write_loan_data(
    conn: &mut DbHandle<'_>,
    snapshot: &Snapshot,
    member_id: i64,
    today: NaiveDate,
    synced_at: DateTime<Utc>,
) -> JobResult<bool> {
    let Some(data) = &snapshot.loan_data else {
        return Ok(false);
    };
    let Some(account) =
        accounts::find_by_external_id_and_member(&mut *conn, PORTFOLIO_ID, member_id).await?
    else {
        return Ok(false);
    };
    // An account the member made manual, or retyped, is theirs: the import writes nothing on it,
    // as `write_loans` leaves its lines alone.
    if account.is_manual || account.account_type != AccountType::Crowdfunding {
        return Ok(false);
    }
    let records = loans::records(data, today);
    if !loans::fits(&records) {
        tracing::warn!(
            "La Première Brique returned a loan figure out of range: loans not stored (member={member_id})"
        );
        return Ok(false);
    }
    crowdfunding_loans::write(
        conn,
        account.id,
        crowdfunding_loans::Provider::PremiereBrique,
        &records,
        synced_at,
    )
    .await?;
    Ok(true)
}

/// The member's live accounts per loan and per subscription, found by their external id: the
/// provider label is the member's to edit. One the member turned manual, or retyped, is theirs:
/// it is neither migrated nor deleted, with what its type carries (loan terms, a loan to a
/// relative's settlement account, a liability). Its loan may then count next to the loans
/// account's line: the member made it so. Read without a row lock: one the member makes manual
/// meanwhile is still migrated by this import, but the DELETE that ends the migration only removes
/// an account that is still not manual, else the import fails and rolls back, the migration with it.
async fn retired_accounts(conn: &mut DbHandle<'_>, member_id: i64) -> JobResult<Vec<Account>> {
    Ok(accounts::find_all_by_member_and_external_id_prefix(
        &mut *conn,
        member_id,
        EXTERNAL_ID_PREFIX,
    )
    .await?
    .into_iter()
    .filter(|a| {
        !a.is_manual
            && a.account_type == AccountType::Crowdfunding
            && a.external_account_id
                .as_deref()
                .is_some_and(|id| RETIRED_PREFIXES.iter().any(|p| id.starts_with(p)))
    })
    .collect())
}

/// The accounts per loan and per subscription earlier imports wrote, migrated into the loans
/// account: their history first, so the net-worth curve stays the same on every past day, then
/// the goals they counted in, then they are deleted for good (no restore that would count them
/// next to the loans account). The history is copied once, by the import that creates the loans
/// account, and only that of the old accounts hidden as it is. One point a day, from their first
/// point to yesterday: each day is the sum of every old account's latest value on or before it,
/// as `/history` carries values forward, with the amount invested equal to the value, as the loans
/// account writes it. The loans account was created by this import, so no day of it is written
/// yet but today's, which the sync writes. All of it runs in the import's transaction: an error
/// leaves the old accounts as they were.
async fn migrate_accounts_per_loan(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    member_id: i64,
    retired: &[Account],
    first: bool,
) -> JobResult<()> {
    if retired.is_empty() {
        return Ok(());
    }
    let Some(loans) = accounts::find_by_external_id_and_member(&mut *conn, PORTFOLIO_ID, member_id)
        .await?
        .filter(|a| !a.is_manual)
    else {
        // The member deleted the loans account, or took it over (manual): nothing to migrate
        // into; the old ones stay as they are.
        tracing::info!(
            "La Première Brique left {} accounts per loan: no loans account (member={member_id})",
            retired.len()
        );
        return Ok(());
    };
    // Only the import that creates the loans account copies history: an old account that shows
    // up later (one the member deleted before the migration, then restored) was in no curve the
    // member saw, and its days are the loans account's already. And only the accounts the curve
    // showed: hidden ones count in no net worth, so they are copied only into a hidden account.
    let copied_ids: Vec<i64> = retired
        .iter()
        .filter(|a| first && a.hidden == loans.hidden)
        .map(|a| a.id)
        .collect();
    let yesterday = state.clock.today() - chrono::Days::new(1);
    let mut rows = snapshots::forward_fill_data(&mut *conn, HISTORY_START, Some(&copied_ids))
        .await?
        .into_iter()
        .filter(|r| r.date <= yesterday)
        .collect::<Vec<_>>();
    rows.sort_by_key(|r| r.date);
    let now = state.clock.now();
    if let Some(first) = rows.first().map(|r| r.date) {
        let mut latest: HashMap<i64, Decimal> = HashMap::new();
        let mut pending = rows.iter().peekable();
        let mut day = first;
        while day <= yesterday {
            while let Some(row) = pending.next_if(|r| r.date <= day) {
                latest.insert(row.account_id, row.balance);
            }
            let value: Decimal = latest.values().copied().sum();
            snapshots::insert_if_absent(
                &mut *conn,
                &snapshots::NewSnapshot::derived(loans.id, day, value, value),
                now,
            )
            .await?;
            day = day + chrono::Days::new(1);
        }
    }
    // A goal that counted every old account holding money counts the loans account: the same
    // money (an old account at 0, a repaid loan, adds nothing either way). One that counted only
    // some of them loses La Première Brique rather than count all of it, which could be many
    // times what it counted; the member adds the loans account back if they want it. Only on the
    // import that creates the loans account: an old account restored later counted alone. Each
    // link is moved in one statement, so a goal the member took LPB out of meanwhile stays out.
    let ids: Vec<i64> = retired.iter().map(|a| a.id).collect();
    let funded: Vec<i64> = retired
        .iter()
        .filter(|a| a.current_balance != Decimal::ZERO)
        .map(|a| a.id)
        .collect();
    let linked: i64 = crate::db::query_scalar(
        "SELECT COUNT(DISTINCT goal_id) FROM goal_account WHERE account_id = ANY($1)",
    )
    .bind(&ids)
    .fetch_one(&mut *conn)
    .await?;
    let mut goals = 0;
    // With no old account holding money, every goal counted the same 0: all carry over, while the
    // loans account holds 0 too; holding money (a loan made since), none does, as with "some".
    let carry = first && (!funded.is_empty() || loans.current_balance.is_zero());
    if carry {
        for account in retired {
            let all = if funded.is_empty() {
                ""
            } else {
                "AND goal_id IN (SELECT goal_id FROM goal_account WHERE account_id = ANY($3) \
                 GROUP BY goal_id HAVING COUNT(*) = $4)"
            };
            let sql = format!(
                "UPDATE goal_account SET account_id = $1 WHERE account_id = $2 {all} \
                 AND goal_id NOT IN (SELECT goal_id FROM goal_account WHERE account_id = $1)"
            );
            let mut query = crate::db::query(&sql).bind(loans.id).bind(account.id);
            if !funded.is_empty() {
                query = query
                    .bind(&funded)
                    .bind(i64::try_from(funded.len()).unwrap_or(i64::MAX));
            }
            goals += query.execute(&mut *conn).await?.rows_affected();
        }
    }
    let dropped = u64::try_from(linked).unwrap_or(0).saturating_sub(goals);
    if dropped > 0 && first {
        tracing::warn!(
            "La Première Brique took the loans out of {dropped} goals that counted only some \
             accounts per loan (member={member_id})"
        );
    } else if dropped > 0 {
        tracing::warn!(
            "La Première Brique took the loans out of {dropped} goals that counted an account per \
             loan restored after the migration (member={member_id})"
        );
    }
    // What the member typed on an old account moves to the loans account: a crowdfunding account
    // like it, whose balance no transaction moves, so they stay recorded and change nothing, as
    // before. One whose external id the loans account already holds is the same line twice: it
    // stays, and goes with the old account.
    let mut moved = 0;
    for account in retired {
        // From a hidden account, they counted in no budget: they arrive budget-neutral, so they
        // stay out of it whether the loans account is hidden now or later shown.
        moved += crate::db::query(
            "UPDATE transaction SET account_id = $1, budget_neutral = (budget_neutral OR $3) \
             WHERE account_id = $2 \
             AND (external_id IS NULL OR external_id NOT IN (SELECT external_id FROM transaction \
             WHERE account_id = $1 AND external_id IS NOT NULL))",
        )
        .bind(loans.id)
        .bind(account.id)
        .bind(account.hidden)
        .execute(&mut *conn)
        .await?
        .rows_affected();
        // Only while still the connector's: an account turned manual (or given another external
        // id) since it was read is the member's; the import then fails and rolls back rather than
        // leave the account counted twice.
        let deleted = crate::db::query(
            "DELETE FROM account WHERE id = $1 AND member_id = $2 AND is_manual = FALSE \
             AND external_account_id = $3 AND type = 'CROWDFUNDING' AND deleted_at IS NULL",
        )
        .bind(account.id)
        .bind(member_id)
        .bind(account.external_account_id.as_deref())
        .execute(&mut *conn)
        .await?
        .rows_affected();
        if deleted == 0 {
            return Err(error(
                SidecarErrorCode::InvalidData,
                "A La Première Brique account per loan changed during the import",
            )
            .into());
        }
    }
    tracing::info!(
        "La Première Brique migrated {} accounts per loan into the loans account \
         (member={member_id}; goals carried={}; transactions moved={moved})",
        retired.len(),
        goals
    );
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
        Some(account) if accounts::kept_by_hand(&account, PROVIDER) => return Ok(()),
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
    }
}
