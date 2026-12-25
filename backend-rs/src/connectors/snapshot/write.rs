//! The one write of a checked snapshot: each account upserted under its source's prefix, its
//! positions replaced and the day's balance point, through `sidecar::portfolio` as the built-in
//! connectors do. The caller's transaction makes it all or nothing.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Days, Utc};
use serde::Serialize;

use super::classification::{self, LinesClassified};
use super::history::{self, PointsWritten};
use super::logo::{self, LogosWritten};
use super::model::SnapshotHolding;
use super::operations::{self, OperationsWritten};
use super::source::Target;
use super::validate::{Checked, CheckedAccount, Refusal, holds_positions};
use crate::AppState;
use crate::connectors::sidecar::portfolio::{self, PortfolioAccount};
use crate::connectors::sidecar::{JobError, JobResult};
use crate::db::DbHandle;
use crate::error::AppError;
use crate::ledger::categorize::{self, CategorizationContext};
use crate::ledger::model::{Account, HoldingDraft, WealthTier};
use crate::ledger::paypal;
use crate::ledger::prices::PriceNeeds;
use crate::ledger::valuation::{self, SnapshotContext};
use crate::ledger::{accounts, holdings, members, transactions};

/// A new account's colour, until its member picks one.
const COLOR: &str = "#6b7280";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Outcome {
    Created,
    Updated,
    /// The member deleted the account: a snapshot never brings it back.
    SkippedDeleted,
    /// The member made the account a manual one (a conversion to an SCPI or a peer loan keeps
    /// its key): it is theirs to keep by hand, and a snapshot leaves it as it is.
    SkippedManual,
}

/// What became of one account of the snapshot.
#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    /// The account's id in the snapshot.
    pub id: String,
    /// Its id in Picsou, unless the member deleted it.
    pub account_id: Option<i64>,
    pub status: Outcome,
    /// What became of its operations, when the snapshot carried some and the account was
    /// written.
    pub transactions: Option<OperationsWritten>,
    /// What became of its past days, when the snapshot carried some and the account was
    /// written.
    pub history: Option<PointsWritten>,
    /// What became of the sector and country its lines came with, when some did and the
    /// account was written.
    pub classified: Option<LinesClassified>,
    /// What became of the logos its lines came with, when some did and the account was
    /// written.
    pub logos: Option<LogosWritten>,
}

/// Writes every account of the snapshot inside the caller's transaction, in the document's
/// order. The member is locked first, so two snapshots of one member never interleave: the
/// second one finds the accounts the first one created.
pub async fn write(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    target: Target<'_>,
    snapshot: &Checked<'_>,
    synced_at: DateTime<Utc>,
) -> JobResult<Vec<Written>> {
    members::lock_or_throw(&mut *conn, target.member_id).await?;
    // The member's rules and categories, read once, when an account brings operations.
    let carries_operations =
        |checked: &CheckedAccount<'_>| checked.account().transactions.is_some();
    let categorization = if snapshot.accounts().iter().any(carries_operations) {
        let knowledge_base = state.ledger.knowledge_base_on(&mut *conn).await?;
        let now = state.clock.now();
        Some(categorize::load_context_on(&mut *conn, knowledge_base, target.member_id, now).await?)
    } else {
        None
    };
    let mut written = Vec::with_capacity(snapshot.accounts().len());
    for checked in snapshot.accounts() {
        let ctx = categorization.as_ref();
        written.push(write_account(state, conn, target, checked, ctx, synced_at).await?);
    }
    // The pass that follows an import reads recent and new rows alone. Once every account is written,
    // this one leaves out the rows a PayPal account carries too since a correction, and gives back
    // the redated ones alone. A row a few days before a corrected one may be the copy it hid.
    let operations = || {
        written
            .iter()
            .filter_map(|account| account.transactions.as_ref())
    };
    let corrected_from = operations()
        .filter_map(|written| written.corrected_from)
        .min();
    let redated: HashSet<i64> = operations()
        .flat_map(|written| written.redated.iter().copied())
        .collect();
    if let Some(day) = corrected_from {
        paypal::leave_paypal_copies_out_of_budget(
            &mut *conn,
            target.member_id,
            day - Days::new(paypal::MAX_DAY_GAP),
            state.clock.today(),
            |row| redated.contains(&row.id),
        )
        .await?;
    }
    Ok(written)
}

/// What [`write`] is about to ask a price source: the rate of each account kept in another
/// currency than the euro, and the quote of the ticker its member may have set on it, which the
/// day's point is then valued by. Nothing else a snapshot writes is priced.
pub async fn rate_needs(
    conn: &mut DbHandle<'_>,
    target: Target<'_>,
    snapshot: &Checked<'_>,
) -> sqlx::Result<PriceNeeds> {
    let mut needs = PriceNeeds::default();
    for checked in snapshot.accounts() {
        let account = checked.account();
        if account.currency != "EUR" {
            needs.currency(&account.currency);
            let key = target.account_key(&account.id);
            needs.merge(valuation::needs_of_external(conn, target.member_id, &key).await?);
        }
    }
    Ok(needs)
}

/// The stored account, locked before it is read: the write puts every column back, so a deletion
/// or an edit by its member that is not committed yet is waited for, never undone.
async fn lock_stored(
    conn: &mut DbHandle<'_>,
    external_id: &str,
    member_id: i64,
) -> sqlx::Result<Option<Account>> {
    let Some(found) =
        accounts::find_by_external_id_and_member(&mut *conn, external_id, member_id).await?
    else {
        return Ok(None);
    };
    accounts::lock(&mut *conn, found.id).await?;
    accounts::find_by_external_id_and_member(&mut *conn, external_id, member_id).await
}

async fn write_account(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    target: Target<'_>,
    checked: &CheckedAccount<'_>,
    categorization: Option<&CategorizationContext>,
    synced_at: DateTime<Utc>,
) -> JobResult<Written> {
    let account = checked.account();
    let external_id = target.account_key(&account.id);
    let stored = lock_stored(conn, &external_id, target.member_id).await?;
    if let Some(stored) = &stored {
        if stored.is_manual {
            // The shared upsert would turn the member's own account into a synced one.
            return Ok(Written {
                id: account.id.clone(),
                account_id: Some(stored.id),
                status: Outcome::SkippedManual,
                transactions: None,
                history: None,
                classified: None,
                logos: None,
            });
        }
        // A new balance beside the positions of an earlier snapshot would show a wrong total.
        if account.holdings.is_none()
            && !holdings::find_by_account(&mut *conn, stored.id)
                .await?
                .is_empty()
        {
            return Err(refused(
                checked,
                "holdings",
                "is required: the account has stored positions ([] when it holds none any more)",
            ));
        }
    }
    // The point of today is the snapshot's balance, and no day after it has happened.
    let points = account.history.as_deref().unwrap_or_default();
    if let Some(index) = history::not_past(points, state.clock.today()) {
        return Err(refused(
            checked,
            &format!("history[{index}].date"),
            "must be before today: the balance of the snapshot is today's point",
        ));
    }
    if account
        .opened_at
        .is_some_and(|day| day > state.clock.today())
    {
        return Err(refused(checked, "openedAt", "must not be in the future"));
    }
    let balance = account.balance.0;
    let data = PortfolioAccount {
        external_id: &external_id,
        name: account.name.trim(),
        account_type: checked.kind(),
        provider: target.provider,
        color: COLOR,
        balance_eur: balance,
        cash_balance: account.cash.map(|cash| cash.0),
        invested_eur: checked.invested(),
    };
    let lines = target.line_scope(&external_id);
    let mut drafts: Vec<HoldingDraft> = account
        .holdings
        .iter()
        .flatten()
        .map(|holding| draft(holding, &lines, synced_at))
        .collect();
    if let Some(stored) = &stored {
        keep_tiers(conn, stored.id, &mut drafts).await?;
    }
    let mut saved = if account.currency == "EUR" {
        portfolio::write(state, conn, target.member_id, &data, &drafts, synced_at).await?
    } else {
        write_foreign_balance(state, conn, target, &data, &account.currency, synced_at).await?
    };
    // Kept only when the account has none: a day the member typed is never replaced, and a
    // source that stops giving one erases nothing.
    if let (Some(known), Some(opened)) = (&mut saved, account.opened_at)
        && known.opened_at.is_none()
    {
        known.opened_at = Some(opened);
        *known = accounts::update(&mut *conn, known, state.clock.now()).await?;
    }
    let held = account.holdings.as_deref().unwrap_or_default();
    // A tax or a fee counts by the account's type (`operations::meaning`), those not sent again too.
    if let (Some(saved), Some(stored)) = (&saved, &stored) {
        let securities = saved.account_type.is_investment();
        // The member may have changed the type before the source did: read on every snapshot. Not on
        // a cash account, whose copies of PayPal purchases are out of the budget for another reason.
        if holds_positions(saved.account_type) || securities != stored.account_type.is_investment()
        {
            transactions::set_synced_charges_neutral(&mut *conn, saved.id, securities).await?;
        }
    }
    let transactions = match (&saved, &account.transactions, categorization) {
        (Some(saved), Some(operations), Some(ctx)) => {
            let now = state.clock.now();
            Some(operations::write(conn, target, saved, operations, held, ctx, now).await?)
        }
        _ => None,
    };
    let classified = match &saved {
        Some(_) => {
            let now = state.clock.now();
            classification::write(conn, &lines, target.provider, held, now).await?
        }
        None => None,
    };
    let logos = match &saved {
        Some(_) => logo::write(conn, &lines, held, checked.logos(), state.clock.now()).await?,
        None => None,
    };
    let history = match (&saved, &account.history) {
        (Some(saved), Some(points)) => {
            Some(history::write(conn, saved.id, points, state.clock.now()).await?)
        }
        _ => None,
    };
    Ok(Written {
        id: account.id.clone(),
        account_id: saved.as_ref().map(|saved| saved.id),
        status: match (&saved, &stored) {
            (None, _) => Outcome::SkippedDeleted,
            (Some(_), Some(_)) => Outcome::Updated,
            (Some(_), None) => Outcome::Created,
        },
        transactions,
        history,
        classified,
        logos,
    })
}

/// [`portfolio::write`] for an account in another currency, which is a balance alone: the amount
/// is kept in the account's own currency, as a bank sync keeps a dollar account, and the day's
/// point is its worth in euros. Without a rate no point is drawn, and the next snapshot draws it.
/// None when the member deleted the account or keeps it by hand.
async fn write_foreign_balance(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    target: Target<'_>,
    data: &PortfolioAccount<'_>,
    currency: &str,
    synced_at: DateTime<Utc>,
) -> JobResult<Option<Account>> {
    let Some(mut saved) =
        portfolio::upsert_account(state, conn, target.member_id, data, synced_at).await?
    else {
        return Ok(None);
    };
    let (today, now) = (state.clock.today(), state.clock.now());
    // The shared upsert writes an account in euros: here its balance is in `currency`.
    saved.currency = currency.to_owned();
    saved.cash_balance = None;
    let saved = accounts::update(&mut *conn, &saved, now).await?;
    // The type holds no positions: what an earlier snapshot left under another type goes.
    holdings::replace_all(&mut *conn, saved.id, &[], now).await?;
    let prices = &*state.ledger.prices;
    let ctx = SnapshotContext { prices, today, now };
    valuation::upsert_synced_snapshot(&mut *conn, &ctx, &saved, data.balance_eur, today).await?;
    Ok(Some(saved))
}

/// A tier the source leaves out is the one the line already has: absent never erases.
async fn keep_tiers(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    drafts: &mut [HoldingDraft],
) -> sqlx::Result<()> {
    if drafts
        .iter()
        .all(|line| line.provider_wealth_tier.is_some())
    {
        return Ok(());
    }
    let known: HashMap<String, WealthTier> = holdings::find_by_account(&mut *conn, account_id)
        .await?
        .into_iter()
        .filter_map(|line| Some((line.ticker, line.provider_wealth_tier?)))
        .collect();
    for line in drafts {
        let kept = known.get(&line.ticker).copied();
        line.provider_wealth_tier = line.provider_wealth_tier.or(kept);
    }
    Ok(())
}

fn refused(checked: &CheckedAccount<'_>, field: &str, message: &str) -> JobError {
    AppError::from(Refusal::field(
        format!("{}.{field}", checked.path()),
        message,
    ))
    .into()
}

fn draft(holding: &SnapshotHolding, account_key: &str, synced_at: DateTime<Utc>) -> HoldingDraft {
    HoldingDraft {
        ticker: holding.stored_ticker(account_key),
        isin: holding.stored_isin(),
        name: Some(holding.name.trim().to_owned()),
        quantity: holding.quantity.0,
        average_buy_in: holding.average_buy_in.map(|average| average.0),
        current_price: holding.unit_price.map(|price| price.0),
        quote_currency: holding.quote_currency.clone(),
        provider_value_eur: Some(holding.value.0),
        provider_price_date: holding.price_date,
        provider_pnl_eur: holding.pnl.map(|pnl| pnl.0),
        last_synced_at: Some(synced_at),
        // Checked with the document: a tier that is not one of the pyramid's never gets here.
        provider_wealth_tier: holding
            .wealth_tier
            .as_deref()
            .and_then(|tier| tier.parse().ok()),
    }
}
