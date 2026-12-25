//! Per-member account approval for the two CIC sites. Only a choice about an existing
//! Picsou account is durable. An unapproved listing stays in memory for ten minutes.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    Account, AppError, AppResult, AppState, Auth, AxumJson, BANK, Credentials, DbHandle,
    EXTERNAL_ID_PREFIX, Errors, Json, PreparedAccount, SidecarSession, SidecarSyncStatus, Site,
    SiteAccounts, SnapshotContext, SyncJob, Validate, accounts, session, upsert_account,
};
use crate::db::{self, AsDbHandle};

const LIFETIME: chrono::Duration = chrono::Duration::minutes(10);

impl Site {
    fn selection_key(self) -> &'static str {
        self.code().unwrap_or("CIC")
    }
}

struct Preview {
    session_id: i64,
    revision: String,
    synced_at: DateTime<Utc>,
    accounts: Vec<PreparedAccount>,
}

#[derive(Default)]
pub(in crate::connectors) struct Previews(Mutex<HashMap<i64, Arc<Preview>>>);

impl Previews {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Arc<Preview>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn evict_expired(&self, now: DateTime<Utc>) {
        self.entries().retain(|_, p| p.synced_at + LIFETIME > now);
    }

    pub(super) fn forget(&self, member_id: i64) {
        self.entries().remove(&member_id);
    }

    fn replace(&self, member: i64, preview: Preview) {
        if preview.accounts.is_empty() {
            self.forget(member);
        } else {
            self.entries().insert(member, Arc::new(preview));
        }
    }

    // A sync can publish another revision after the database releases the
    // session lock. Only update the preview this save actually consumed.
    fn finish_save(&self, member: i64, previous: Option<&str>, preview: Preview) {
        let mut entries = self.entries();
        let Some(current) = entries.get_mut(&member) else {
            return;
        };
        let same_revision = Some(current.revision.as_str()) == previous;
        if current.session_id != preview.session_id || !same_revision {
            return;
        }
        if preview.accounts.is_empty() {
            entries.remove(&member);
        } else {
            *current = Arc::new(preview);
        }
    }

    fn get(
        &self,
        session: &SidecarSession,
        policy: &Policy,
        now: DateTime<Utc>,
    ) -> Option<Arc<Preview>> {
        if !session.active || session.sync_status != SidecarSyncStatus::Success {
            return None;
        }
        self.entries()
            .get(&session.member_id)
            .filter(|p| {
                p.session_id == session.id
                    && Some(&p.revision) == policy.revision.as_ref()
                    && p.synced_at + LIFETIME > now
            })
            .cloned()
    }
}

/// A missing row preserves the old API's automatic imports until the user opts in.
pub(super) struct Policy {
    revision: Option<String>,
    paused: BTreeMap<i64, bool>,
}

impl Policy {
    pub(super) async fn load(
        conn: &mut DbHandle<'_>,
        member: i64,
        site: Site,
    ) -> sqlx::Result<Self> {
        let revision = db::query_scalar(
            "SELECT revision FROM cic_account_selection WHERE member_id = $1 AND site = $2",
        )
        .bind(member)
        .bind(site.selection_key())
        .fetch_optional(&mut *conn)
        .await?;
        let mut paused = BTreeMap::new();
        if revision.is_some() {
            let rows: Vec<(i64, bool)> = db::query_as(
                "SELECT account_id, restore_visibility FROM cic_account_pause \
                 WHERE member_id = $1 AND site = $2",
            )
            .bind(member)
            .bind(site.selection_key())
            .fetch_all(&mut *conn)
            .await?;
            paused.extend(rows);
        }
        Ok(Self { revision, paused })
    }

    pub(super) fn enabled(&self) -> bool {
        self.revision.is_some()
    }

    pub(super) fn paused(&self, account: &Account) -> bool {
        self.paused.contains_key(&account.id)
    }
}

/// The session lock serializes logins, selections and successful syncs. Changing the
/// revision invalidates both stale forms and any preview of the preceding session.
pub(super) async fn enable(
    conn: &mut DbHandle<'_>,
    member: i64,
    site: Site,
) -> sqlx::Result<String> {
    let revision = Uuid::new_v4().to_string();
    db::query(
        "INSERT INTO cic_account_selection (member_id, site, revision) VALUES ($1, $2, $3) \
         ON CONFLICT (member_id, site) DO UPDATE SET revision = EXCLUDED.revision",
    )
    .bind(member)
    .bind(site.selection_key())
    .bind(&revision)
    .execute(&mut *conn)
    .await?;
    Ok(revision)
}

/// A preview is readable only after its revision commits. A rollback cannot expose it.
pub(super) async fn publish(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    job: &SyncJob,
    site: Site,
    accounts: Vec<PreparedAccount>,
    synced_at: DateTime<Utc>,
) -> sqlx::Result<()> {
    let revision = enable(conn, job.member_id, site).await?;
    let preview = Preview {
        session_id: job.session_id,
        revision,
        synced_at,
        accounts,
    };
    state
        .connectors
        .cic_previews
        .replace(job.member_id, preview);
    Ok(())
}

#[serde_with::skip_serializing_none]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct View {
    bank: &'static str,
    revision: Option<String>,
    preview_expires_in_ms: Option<i64>,
    accounts: Vec<Item>,
}

#[serde_with::skip_serializing_none]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: String,
    name: String,
    last_four: Option<String>,
    #[serde(with = "rust_decimal::serde::arbitrary_precision")]
    balance_eur: Decimal,
    selected: bool,
    is_new: bool,
}

fn suffix(number: &str) -> Option<String> {
    (number.len() > 4 && number.bytes().all(|c| c.is_ascii_digit()))
        .then(|| number[number.len() - 4..].to_owned())
}

fn current_site(state: &AppState, session: &SidecarSession) -> Option<Site> {
    match session.encrypted_credentials.as_deref() {
        Some(encrypted) => Credentials::decrypt(state, encrypted).map(|c| c.site),
        None if session.active => Some(Site::Cic),
        None => None,
    }
}

/// Use the server's own rows and pending balances for both display and confirmation.
/// A browser can only toggle the ids offered by this version of the list.
struct Choices {
    existing: SiteAccounts,
    new: Vec<(usize, PreparedAccount)>,
    synced_at: DateTime<Utc>,
    policy: Policy,
    site: Site,
}

impl Choices {
    async fn read(
        state: &AppState,
        conn: &mut DbHandle<'_>,
        session: &SidecarSession,
        site: Site,
        rows: Vec<Account>,
    ) -> AppResult<Self> {
        let policy = Policy::load(conn, session.member_id, site).await?;
        let now = state.clock.now();
        let preview = state.connectors.cic_previews.get(session, &policy, now);
        let listed = preview.as_ref().map_or(&[][..], |p| p.accounts.as_slice());
        let existing = SiteAccounts::resolve(rows, site, listed)?;
        // Keep the original index. Restoring one account must never shift another
        // proposal into the slot a member just approved.
        let new = listed
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                !existing.live.contains_key(&a.number) && !existing.excluded.contains(&a.number)
            })
            .map(|(index, a)| (index, a.clone()))
            .collect();
        Ok(Self {
            existing,
            new,
            synced_at: preview.map_or(now, |p| p.synced_at),
            policy,
            site,
        })
    }

    fn view(&self, now: DateTime<Utc>) -> View {
        let known = self.existing.live.iter().map(|(number, a)| Item {
            id: format!("account-{}", a.id),
            name: a.name.clone(),
            last_four: suffix(number),
            balance_eur: a.current_balance,
            selected: !self.policy.paused(a),
            is_new: false,
        });
        let new = self.new.iter().map(|(index, a)| Item {
            id: format!("new-{index}"),
            name: a.name.clone(),
            last_four: suffix(&a.number),
            balance_eur: a.balance_eur,
            selected: false,
            is_new: true,
        });
        View {
            bank: self.site.selection_key(),
            revision: self.policy.revision.clone(),
            preview_expires_in_ms: (!self.new.is_empty())
                .then(|| (self.synced_at + LIFETIME - now).num_milliseconds().max(1)),
            accounts: known.chain(new).collect(),
        }
    }
}

pub(super) async fn get(
    State(state): State<AppState>,
    auth: Auth,
) -> AppResult<AxumJson<Option<View>>> {
    let mut tx = state.db.begin_read().await?;
    let Some(session) = session::find(&mut tx, BANK, auth.member_id).await? else {
        return Ok(AxumJson(None));
    };
    let Some(site) = current_site(&state, &session) else {
        return Ok(AxumJson(None));
    };
    let rows = accounts::find_all_by_member_and_external_id_prefix(
        &mut tx,
        auth.member_id,
        EXTERNAL_ID_PREFIX,
    )
    .await?;
    let choices = Choices::read(&state, &mut tx.as_handle(), &session, site, rows).await?;
    tx.commit().await?;
    Ok(AxumJson(Some(choices.view(state.clock.now()))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    bank: String,
    revision: Option<String>,
    accounts: Vec<Decision>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    id: String,
    selected: bool,
}

impl Validate for Selection {
    fn validate(&self, errors: &mut Errors) {
        // An existing connection can opt in before its first successful listing.
        // Save checks the exact set of accounts under the session lock.
        if self.revision.is_some() {
            errors.not_empty("accounts", Some(&self.accounts));
        }
        if Site::parse(Some(&self.bank)).is_none() {
            let message = errors.default_message("Unknown bank", "Banque inconnue");
            errors.add("bank", message);
        }
    }
}

fn stale() -> AppError {
    AppError::coded(
        StatusCode::CONFLICT,
        "CIC_SELECTION_CHANGED",
        "Refresh the account list before saving",
    )
}

#[derive(Clone, Copy)]
enum TrackingChange {
    Pause,
    Resume { was_visible: bool },
}

impl TrackingChange {
    fn hidden(self) -> bool {
        match self {
            Self::Pause => true,
            Self::Resume { was_visible } => !was_visible,
        }
    }
}

async fn set_tracking(
    conn: &mut DbHandle<'_>,
    site: Site,
    account: &Account,
    change: TrackingChange,
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    let member = account.member_id;
    match change {
        TrackingChange::Pause => {
            db::query(
                "INSERT INTO cic_account_pause (member_id, site, account_id, restore_visibility) \
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(member)
            .bind(site.selection_key())
            .bind(account.id)
            .bind(!account.hidden)
            .execute(&mut *conn)
            .await?;
        }
        TrackingChange::Resume { .. } => {
            db::query(
                "DELETE FROM cic_account_pause \
                 WHERE member_id = $1 AND site = $2 AND account_id = $3",
            )
            .bind(member)
            .bind(site.selection_key())
            .bind(account.id)
            .execute(&mut *conn)
            .await?;
        }
    }
    if account.hidden == change.hidden() {
        return Ok(());
    }
    db::query(
        "UPDATE account SET hidden = $1, updated_at = $2 \
         WHERE id = $3 AND member_id = $4 AND deleted_at IS NULL",
    )
    .bind(change.hidden())
    .bind(now)
    .bind(account.id)
    .bind(member)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub(super) async fn save(
    State(state): State<AppState>,
    auth: Auth,
    Json(input): Json<Selection>,
) -> AppResult<StatusCode> {
    let member = auth.member_id;
    let mut refreshed = false;
    while let SaveStep::RefreshBeforeHiding = save_step(&state, member, &input, refreshed).await? {
        crate::budget::detection::refresh(&state, member).await;
        refreshed = true;
    }
    if refreshed {
        crate::budget::detection::refresh(&state, member).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

enum SaveStep {
    RefreshBeforeHiding,
    Saved,
}

async fn save_step(
    state: &AppState,
    member: i64,
    input: &Selection,
    refreshed: bool,
) -> AppResult<SaveStep> {
    let _write = super::logins(state).write_lock().await;
    let mut tx = state.db.begin().await?;
    let session = session::find_for_update(&mut tx, BANK, member)
        .await?
        .ok_or_else(stale)?;
    let site = current_site(state, &session).ok_or_else(stale)?;
    if session.is_sync_in_flight() || input.bank != site.selection_key() {
        return Err(stale());
    }
    let rows = accounts::lock_cic_accounts(&mut tx, member).await?;
    let choices = Choices::read(state, &mut tx.as_handle(), &session, site, rows).await?;
    let decisions: HashMap<_, _> = input
        .accounts
        .iter()
        .map(|d| (d.id.as_str(), d.selected))
        .collect();
    if input.revision != choices.policy.revision
        || input.accounts.len() != choices.existing.live.len() + choices.new.len()
        || decisions.len() != input.accounts.len()
    {
        return Err(stale());
    }
    let selected = |id: String| decisions.get(id.as_str()).copied().ok_or_else(stale);
    let mut changes = Vec::new();
    for account in choices.existing.live.values() {
        let track = selected(format!("account-{}", account.id))?;
        let change = match (track, choices.policy.paused.get(&account.id)) {
            (false, None) => TrackingChange::Pause,
            (true, Some(&was_visible)) => TrackingChange::Resume { was_visible },
            _ => continue,
        };
        changes.push((account, change));
    }
    let mut proposals = Vec::new();
    for (index, account) in choices.new {
        proposals.push((account, selected(format!("new-{index}"))?));
    }

    // As in accounts::set_hidden, link copies before hiding and detect the
    // remaining series afterwards. Detection needs its own SQLite writer.
    // Release both locks and revalidate the whole selection when we return.
    if !refreshed
        && changes
            .iter()
            .any(|(a, change)| !a.hidden && change.hidden())
    {
        tx.rollback().await?;
        return Ok(SaveStep::RefreshBeforeHiding);
    }
    let revision = enable(&mut tx.as_handle(), member, site).await?;
    let now = state.clock.now();
    for (account, change) in changes {
        set_tracking(&mut tx.as_handle(), site, account, change, now).await?;
    }

    let ctx = SnapshotContext {
        prices: &*state.ledger.prices,
        today: choices
            .synced_at
            .with_timezone(&state.clock.zone())
            .date_naive(),
        now,
    };
    let mut remaining = Vec::new();
    for (account, approved) in proposals {
        if approved {
            upsert_account(
                &mut tx.as_handle(),
                &ctx,
                &account,
                None,
                site,
                member,
                choices.synced_at,
            )
            .await?;
        } else {
            remaining.push(account);
        }
    }
    // Editing the list never extends the lifetime of the unconfirmed balances.
    let preview = Preview {
        session_id: session.id,
        revision,
        synced_at: choices.synced_at,
        accounts: remaining,
    };
    // Keep the previous revision available for retry if the commit fails.
    tx.commit().await?;
    state
        .connectors
        .cic_previews
        .finish_save(member, input.revision.as_deref(), preview);
    Ok(SaveStep::Saved)
}
