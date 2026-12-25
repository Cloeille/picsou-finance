//! The operations of a cash account, written from a checked snapshot. An operation is known by
//! its id: a new one is booked, one sent again with other figures is corrected in place, and
//! nothing is ever removed. What the member set by hand stays.

use std::collections::HashMap;

use chrono::{Days, NaiveDate};
use serde::Serialize;

use super::model::{OperationType, SnapshotTransaction};
use super::source::Target;
use crate::connectors::sidecar::JobResult;
use crate::db::DbHandle;
use crate::ledger::categorize::{
    self, CAPITAL_INCOME_SLUG, CategorizationContext, TAX_SLUG, TRANSFER_SLUG,
};
use crate::ledger::model::{
    Account, AccountType, CategoryKind, NewTransaction, Transaction, TransactionType,
};
use crate::ledger::transfers::{self, MAX_DAY_GAP};
use crate::ledger::{accounts, liabilities, providers, transactions};

/// What became of the operations of one account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationsWritten {
    pub created: usize,
    /// Sent again with another date, amount, label, counterparty or type: corrected in place.
    pub updated: usize,
    pub unchanged: usize,
    /// Changed by the source, but a peer loan is built on the stored one: left as it is.
    pub skipped_linked: usize,
    /// The oldest day an operation of a current account corrected in place had or has: the passes
    /// that follow an import may not read it again.
    #[serde(skip)]
    pub corrected_from: Option<NaiveDate>,
    /// The rows among them whose day changed, which may be the copy of a PayPal purchase no more.
    /// Not an INVESTMENT, out of the budget by its type.
    #[serde(skip)]
    pub redated: Vec<i64>,
}

impl OperationsWritten {
    /// Whether the ledger moved, so the passes that follow an import have something to read.
    pub fn changed(&self) -> bool {
        self.created + self.updated > 0
    }
}

/// How a type counts: the row's own type, whether it stays out of the budget, and the category
/// it settles over the member's rules.
struct Meaning {
    tx_type: Option<TransactionType>,
    budget_neutral: bool,
    category: Option<(&'static str, CategoryKind)>,
}

fn meaning(kind: OperationType) -> Meaning {
    let transfer = Some((TRANSFER_SLUG, CategoryKind::Transfer));
    let capital_income = Some((CAPITAL_INCOME_SLUG, CategoryKind::Income));
    let (tx_type, budget_neutral, category) = match kind {
        // Untyped, so transfer pairing can find its other leg.
        OperationType::Transfer => (None, false, transfer),
        // No account holds the other leg: out of the budget, and so out of pairing.
        OperationType::Investment => (None, true, transfer),
        OperationType::Interest => (Some(TransactionType::Interest), false, capital_income),
        OperationType::Dividend => (Some(TransactionType::Dividend), false, capital_income),
        OperationType::Tax => (
            Some(TransactionType::Fee),
            false,
            Some((TAX_SLUG, CategoryKind::Expense)),
        ),
        OperationType::Fee => (Some(TransactionType::Fee), false, None),
        OperationType::Other => (None, false, None),
    };
    Meaning {
        tx_type,
        budget_neutral,
        category,
    }
}

/// The category the type settles, when the member has it.
fn settled_category(meaning: &Meaning, ctx: &CategorizationContext) -> Option<i64> {
    let (slug, kind) = meaning.category?;
    ctx.categories_by_slug
        .get(slug)
        .filter(|category| category.kind == kind)
        .map(|category| category.id)
}

/// The dedup key of an operation, as the sidecar imports write theirs: `<source>:<id>`.
fn stored_key(target: Target<'_>, id: &str) -> String {
    format!("{}:{id}", target.id_prefix.trim_end_matches('_'))
}

fn new_row(
    target: Target<'_>,
    account: &Account,
    operation: &SnapshotTransaction,
    ctx: &CategorizationContext,
) -> NewTransaction {
    let meaning = meaning(operation.operation_type);
    let mut row = NewTransaction::new(
        account.id,
        operation.date,
        operation.description.trim(),
        operation.amount.0,
    );
    row.counterparty = counterparty_of(operation);
    row.kind = Some(operation.operation_type.as_str().to_owned());
    row.external_id = Some(operation.external_id.clone());
    row.external_transaction_id = Some(stored_key(target, &operation.external_id));
    row.tx_type = meaning.tx_type;
    row.budget_neutral = meaning.budget_neutral;
    categorize::auto_categorize(&mut row, ctx);
    if let Some(category) = settled_category(&meaning, ctx) {
        row.category_id = Some(category);
    }
    row
}

fn counterparty_of(operation: &SnapshotTransaction) -> Option<String> {
    operation
        .counterparty
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// Whether the stored row already says what the operation says.
fn says_the_same(stored: &Transaction, operation: &SnapshotTransaction) -> bool {
    stored.date == operation.date
        && stored.amount == operation.amount.0
        && stored.description == operation.description.trim()
        && counterparty_of(operation).is_none_or(|name| stored.counterparty == Some(name))
        && stored.kind.as_deref() == Some(operation.operation_type.as_str())
}

/// Writes the operations of `account`, in the caller's transaction.
pub(super) async fn write(
    conn: &mut DbHandle<'_>,
    target: Target<'_>,
    account: &Account,
    operations: &[SnapshotTransaction],
    ctx: &CategorizationContext,
    now: chrono::DateTime<chrono::Utc>,
) -> JobResult<OperationsWritten> {
    let mut written = OperationsWritten::default();
    let mut stored: HashMap<String, Transaction> =
        transactions::find_synced_by_account(&mut *conn, account.id, None)
            .await?
            .into_iter()
            .filter_map(|row| Some((row.external_id.clone()?, row)))
            .collect();
    let mut fresh = Vec::new();
    for operation in operations {
        let Some(row) = stored.remove(&operation.external_id) else {
            fresh.push(new_row(target, account, operation, ctx));
            written.created += 1;
            continue;
        };
        if says_the_same(&row, operation) {
            written.unchanged += 1;
            continue;
        }
        // Locked before its links are read: a repayment that has written it is waited for, then seen;
        // one that has not writes back the figures it read.
        let row = transactions::lock_to_correct(&mut *conn, row.id, account.id)
            .await?
            .ok_or(sqlx::Error::RowNotFound)?;
        let (row_id, stored_on) = (row.id, row.date);
        let linked = liabilities::linked_transaction_ids(&mut *conn, &[row.id]).await?;
        if linked.contains(&row.id) {
            written.skipped_linked += 1;
        } else {
            correct(conn, target.member_id, row, operation, ctx).await?;
            written.updated += 1;
            // The PayPal pass reads the operations of current accounts alone.
            if account.account_type == AccountType::Checking {
                let day = stored_on.min(operation.date);
                written.corrected_from = Some(written.corrected_from.map_or(day, |d| d.min(day)));
                if stored_on != operation.date
                    && operation.operation_type != OperationType::Investment
                {
                    written.redated.push(row_id);
                }
            }
        }
    }
    transactions::insert_batch(conn, &fresh, now).await?;
    Ok(written)
}

/// Corrects a stored operation in place. The source is the authority on its own operation; the
/// member is on what they set: a category chosen by hand stays, and so does a merchant that is
/// not the one the label gives by itself.
async fn correct(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    mut row: Transaction,
    operation: &SnapshotTransaction,
    ctx: &CategorizationContext,
) -> JobResult<()> {
    let before = row.clone();
    let meaning = meaning(operation.operation_type);
    let merchant_by_hand = {
        let mut automatic = before.clone();
        automatic.merchant_label = None;
        automatic.merchant_brand_id = None;
        categorize::enrich(&mut automatic, &ctx.knowledge_base);
        (&automatic.merchant_label, automatic.merchant_brand_id)
            != (&before.merchant_label, before.merchant_brand_id)
    };
    row.date = operation.date;
    row.amount = operation.amount.0;
    row.description = operation.description.trim().to_owned();
    // Absent never erases: a counterparty left out is the one already stored.
    row.counterparty = counterparty_of(operation).or(row.counterparty);
    row.kind = Some(operation.operation_type.as_str().to_owned());
    row.tx_type = meaning.tx_type;
    let moved = (before.date, before.amount) != (row.date, row.amount) || before.kind != row.kind;
    // A purchase left out because a PayPal account carries it too stays out, even relabelled. With
    // another amount or date it may be the copy of another one, or of none: `write::write` asks.
    row.budget_neutral = if before.kind != row.kind || before.amount != row.amount {
        meaning.budget_neutral
    } else {
        before.budget_neutral
    };
    // A dividend Picsou recognised by itself (`wealth::dividends::receipt`) stays one while the
    // operation can still be one: that pass does not read old rows again either.
    let recognised = before.tx_type == Some(TransactionType::Dividend)
        && before.kind.as_deref() != Some(OperationType::Dividend.as_str());
    let still_recognised = recognised && before.kind == row.kind && row.amount.is_sign_positive();
    if still_recognised {
        row.tx_type = before.tx_type;
    } else if recognised && row.tx_type != before.tx_type {
        row.ticker = None;
        row.name = None;
    }

    let was_transfer = match before.category_id {
        Some(id) => !transfers::transfer_category_ids(&mut *conn, &[id])
            .await?
            .is_empty(),
        None => false,
    };
    if !merchant_by_hand {
        // Enrichment keeps the known brand when a label has none: the old label's goes first.
        row.merchant_label = None;
        row.merchant_brand_id = None;
    }
    // The category follows the type; one the member chose follows nothing.
    // Where the rules file it, a new label is filed anew; a transfer that has its pair stays one.
    let relabelled = (&before.description, &before.counterparty)
        != (&row.description, &row.counterparty)
        && meaning.category.is_none()
        && !was_transfer
        && !still_recognised;
    let unsettled = before.kind != row.kind
        || relabelled
        || (moved && was_transfer)
        || (recognised && !still_recognised);
    if !row.category_manual && unsettled {
        row.category_id = None;
        row.ai_suggested_category_id = None;
        row.ai_confidence = None;
        categorize::auto_categorize(&mut row, ctx);
        if let Some(category) = settled_category(&meaning, ctx) {
            row.category_id = Some(category);
        }
    } else if row.category_manual {
        categorize::enrich(&mut row, &ctx.knowledge_base);
    } else {
        // A category already there stays; a row without one is read by the member's rules again.
        categorize::auto_categorize(&mut row, ctx);
    }
    if merchant_by_hand {
        row.merchant_label.clone_from(&before.merchant_label);
        row.merchant_brand_id = before.merchant_brand_id;
    }
    // The row was read a moment ago: a category the member filed since then is theirs.
    transactions::update_synced(&mut *conn, &row, before.category_id).await?;
    // An operation out of the budget (an INVESTMENT) was never paired: it has no leg to free.
    if moved && was_transfer && !before.category_manual && !before.budget_neutral {
        release_other_leg(conn, member_id, &before, ctx).await?;
    }
    Ok(())
}

/// Whether two rows are close enough in time to be the two legs of a transfer.
fn near(a: &Transaction, b: &Transaction) -> bool {
    (a.date - b.date).num_days().unsigned_abs() <= MAX_DAY_GAP
}

/// A transfer that moved leaves its other leg without a counterpart: that leg goes back to the
/// member's rules, and the pairing that follows an import takes both again if they still match.
/// Only a single candidate, filed automatically, is released; with none or several, nothing says which row
/// was the pair: nothing is changed, and the log says so.
async fn release_other_leg(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    before: &Transaction,
    ctx: &CategorizationContext,
) -> JobResult<()> {
    let others: Vec<Account> = accounts::find_visible_by_member(&mut *conn, member_id)
        .await?
        .into_iter()
        .filter(|account| account.id != before.account_id)
        .collect();
    // Its own account too: another row there may be what the other leg is paired with.
    let ids: Vec<i64> = others
        .iter()
        .map(|account| account.id)
        .chain([before.account_id])
        .collect();
    // Twice the gap: a rival is near the leg, which is itself near this operation.
    let window = Days::new(2 * MAX_DAY_GAP);
    let mut alike: Vec<Transaction> = transactions::find_by_accounts_between(
        &mut *conn,
        &ids,
        before.date - window,
        before.date + window,
    )
    .await?
    .into_iter()
    .filter(|leg| {
        leg.id != before.id
            && (leg.account_id != before.account_id || leg.amount == before.amount)
            && leg.amount.abs() == before.amount.abs()
            && leg
                .native_currency
                .eq_ignore_ascii_case(&before.native_currency)
            && !leg.budget_neutral
    })
    .collect();
    let categories: Vec<i64> = alike.iter().filter_map(|leg| leg.category_id).collect();
    let transfer = transfers::transfer_category_ids(&mut *conn, &categories).await?;
    alike.retain(|leg| leg.category_id.is_some_and(|id| transfer.contains(&id)));
    // Another row of the same amount going the same way: the leg may well be its pair.
    let (rivals, legs): (Vec<_>, Vec<_>) = alike
        .into_iter()
        .partition(|leg| leg.amount == before.amount);
    let mut paired = legs.into_iter().filter(|leg| near(leg, before));
    let is_rival = |rival: &Transaction, leg: &Transaction| {
        rival.account_id != leg.account_id && near(rival, leg)
    };
    // The category of a hand-entered row may be the member's: nothing tells it from an automatic one.
    let single = match (paired.next(), paired.next()) {
        (Some(leg), None) if !rivals.iter().any(|rival| is_rival(rival, &leg)) => Some(leg),
        _ => None,
    }
    .filter(|leg| !leg.category_manual && !leg.is_manual);
    let Some(leg) = single else {
        // Not silent: the member may have a transfer left without its counterpart to refile.
        tracing::warn!(
            "A corrected transfer has no single other leg to free: none was changed \
             (member={member_id}, account={})",
            before.account_id
        );
        return Ok(());
    };
    // A leg a source sent as a TRANSFER is one by its own type, whatever became of this one.
    let from_a_source = others
        .iter()
        .any(|account| account.id == leg.account_id && providers::is_pushed(account));
    if from_a_source && leg.kind.as_deref() == Some(OperationType::Transfer.as_str()) {
        return Ok(());
    }
    // The whole row is written back: as it is now, and only while it is still that leg.
    let current = transactions::lock_to_correct(&mut *conn, leg.id, leg.account_id).await?;
    let same_leg = |now: &Transaction| {
        !now.category_manual
            && (now.date, now.amount, now.category_id, now.budget_neutral)
                == (leg.date, leg.amount, leg.category_id, leg.budget_neutral)
    };
    let Some(mut leg) = current.filter(same_leg) else {
        tracing::warn!(
            "The other leg of a corrected transfer changed meanwhile: it was left as it is \
             (member={member_id}, account={})",
            leg.account_id
        );
        return Ok(());
    };
    let read_category = leg.category_id;
    let merchant = (leg.merchant_label.clone(), leg.merchant_brand_id);
    leg.category_id = None;
    leg.ai_suggested_category_id = None;
    leg.ai_confidence = None;
    categorize::auto_categorize(&mut leg, ctx);
    // Only its category is worked out again: the leg's merchant may be a name the member gave.
    (leg.merchant_label, leg.merchant_brand_id) = merchant;
    transactions::update_synced(&mut *conn, &leg, read_category).await?;
    Ok(())
}
