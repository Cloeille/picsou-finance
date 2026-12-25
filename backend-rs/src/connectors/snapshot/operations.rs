//! The operations of an account, written from a checked snapshot: the movements of a cash
//! account; on one that holds positions, its trades, what its positions paid or cost, and the
//! cash paid in or taken out. An operation is known by its id: a new one is booked, one sent
//! again with other figures is corrected in place, and nothing is ever removed. What the
//! member set by hand stays.
//!
//! A trade is filed under the line its position is stored as, and changes no position: the
//! lines of a synced account are the snapshot's `holdings`, never a sum of its trades. A
//! dividend, an interest, a tax or a fee that names its position is filed under that line too.
//! They count as the built-in brokers count theirs (`fortuneo::writer::is_internal`): income
//! stays in the budget, a tax or a fee of a securities account only moves money inside it.

use std::collections::{HashMap, HashSet};

use chrono::{Days, NaiveDate};
use serde::Serialize;

use rust_decimal::Decimal;

use super::model::{self, OperationType, SnapshotHolding, SnapshotTransaction};
use super::source::Target;
use crate::connectors::sidecar::JobResult;
use crate::db::DbHandle;
use crate::ledger::categorize::{
    self, CAPITAL_INCOME_SLUG, CategorizationContext, TAX_SLUG, TRANSFER_SLUG,
};
use crate::ledger::model::{
    Account, AccountType, CategoryKind, NewTransaction, Transaction, TransactionType,
    normalize_isin,
};
use crate::ledger::providers::UNLISTED_LINE_PREFIX;
use crate::ledger::transfers::{self, MAX_DAY_GAP};
use crate::ledger::{accounts, liabilities, paypal, providers, transactions};

/// What became of the operations of one account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationsWritten {
    pub created: usize,
    /// Sent again with another date, amount, label, counterparty or type, or as a trade with
    /// another line, quantity, price or fees: corrected in place.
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

/// `securities` says the account is a securities account, where a tax or a fee is paid from
/// what is invested and is no spending of the household.
fn meaning(kind: OperationType, securities: bool) -> Meaning {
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
            securities,
            Some((TAX_SLUG, CategoryKind::Expense)),
        ),
        OperationType::Fee => (Some(TransactionType::Fee), securities, None),
        OperationType::Other => (None, false, None),
        // A trade is no spending: its cash became a position, or came back from one.
        OperationType::Buy => (Some(TransactionType::Buy), true, None),
        OperationType::Sell => (Some(TransactionType::Sell), true, None),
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

/// `transaction.name`, shorter than the name of a position (`account_holding.name`).
const LINE_NAME_MAX: usize = 100;

/// What an operation says of its position, as the row keeps it: the line, and for a trade its
/// units, price and fees. All absent on an operation that names no position.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Trade {
    ticker: Option<String>,
    name: Option<String>,
    quantity: Option<Decimal>,
    price_per_unit: Option<Decimal>,
    fees: Option<Decimal>,
}

/// The line an operation is filed under is the one its position is stored as: the position's
/// own when the snapshot lists it, else what the operation says of the instrument (a position
/// sold out is no longer listed), through the same rule (`model::stored_ticker`).
fn trade_of(
    account_key: &str,
    operation: &SnapshotTransaction,
    holdings: &[SnapshotHolding],
) -> Trade {
    let Some(id) = operation.holding_id.as_deref() else {
        return Trade::default();
    };
    let held = holdings.iter().find(|held| held.id == id);
    let ticker = match held {
        Some(held) => held.stored_ticker(account_key),
        None => model::stored_ticker(
            account_key,
            id,
            operation.ticker.as_deref(),
            operation.isin.as_deref(),
        ),
    };
    let name = operation
        .name
        .as_deref()
        .or(held.map(|held| held.name.as_str()))
        .map(|name| name.trim().chars().take(LINE_NAME_MAX).collect());
    Trade {
        ticker: Some(ticker),
        name,
        quantity: operation.quantity.map(|quantity| quantity.0),
        price_per_unit: operation.unit_price.map(|price| price.0),
        fees: operation.fees.map(|fees| fees.0),
    }
}

/// The lines of the positions the snapshot lists no more, by position id: a booked operation that
/// does not say its ticker stays under the line it was filed under while the position was there,
/// and the last sale of that position joins it. An `UNLISTED-…` code needs none of this: it is
/// worked out from the id.
fn kept_lines(
    operations: &[SnapshotTransaction],
    stored: &HashMap<String, Transaction>,
    holdings: &[SnapshotHolding],
) -> HashMap<String, String> {
    let listed: HashSet<&str> = holdings.iter().map(|held| held.id.as_str()).collect();
    let mut lines = HashMap::new();
    for operation in operations {
        let (Some(id), None) = (&operation.holding_id, &operation.ticker) else {
            continue;
        };
        let line = stored
            .get(&operation.external_id)
            .and_then(|row| row.ticker.as_deref())
            .filter(|line| !line.starts_with(UNLISTED_LINE_PREFIX))
            // An ISIN it does say settles a line that is an ISIN.
            .filter(|line| operation.isin.is_none() || normalize_isin(Some(line)).is_none());
        if let Some(line) = line
            && !listed.contains(id.as_str())
        {
            lines.entry(id.clone()).or_insert_with(|| line.to_owned());
        }
    }
    lines
}

/// The name the operations of each position the snapshot lists no more agree on, by position id: their
/// ticker, else their ISIN. With two of either, nothing says which is right. An operation without a
/// ticker takes it when its position has no kept line.
fn stated_lines<'a>(
    operations: &'a [SnapshotTransaction],
    holdings: &[SnapshotHolding],
) -> HashMap<&'a str, String> {
    let listed: HashSet<&str> = holdings.iter().map(|held| held.id.as_str()).collect();
    let mut names: HashMap<&str, [HashSet<String>; 2]> = HashMap::new();
    for operation in operations {
        if let Some(id) = operation.holding_id.as_deref()
            && !listed.contains(id)
        {
            let [tickers, isins] = names.entry(id).or_default();
            tickers.extend(
                operation
                    .ticker
                    .as_deref()
                    .map(|name| name.trim().to_owned()),
            );
            isins.extend(normalize_isin(operation.isin.as_deref()));
        }
    }
    let agreed = |[tickers, isins]: [HashSet<String>; 2]| {
        let one = tickers.len() <= 1 && isins.len() <= 1;
        one.then(|| tickers.into_iter().chain(isins).next())?
    };
    names
        .into_iter()
        .filter_map(|(id, names)| Some((id, agreed(names)?)))
        .collect()
}

/// The trade of an operation already booked: what it leaves out is what the row has.
/// `own` is the line the operation has by itself: joining another line of its position keeps its name.
fn completed(
    mut trade: Trade,
    own: Option<&str>,
    stored: &Transaction,
    operation: &SnapshotTransaction,
) -> Trade {
    if operation.holding_id.is_none() {
        return trade;
    }
    let filed = stored.ticker.as_deref();
    if trade.name.is_none() && (trade.ticker.as_deref() == filed || own == filed) {
        trade.name.clone_from(&stored.name);
    }
    if operation.operation_type.is_trade() {
        trade.fees = trade.fees.or(stored.fees);
    }
    trade
}

fn new_row(
    target: Target<'_>,
    account: &Account,
    operation: &SnapshotTransaction,
    trade: Trade,
    ctx: &CategorizationContext,
) -> NewTransaction {
    let meaning = meaning(
        operation.operation_type,
        account.account_type.is_investment(),
    );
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
    row.ticker = trade.ticker;
    row.name = trade.name;
    row.quantity = trade.quantity;
    row.price_per_unit = trade.price_per_unit;
    row.fees = trade.fees;
    if operation.operation_type.is_trade() {
        // Neither a merchant nor a category: the member's rules read spending, not trades.
        return row;
    }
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

/// Whether the stored row already says what the operation says. An operation that names no
/// position says nothing of the line: the one Picsou recognised by itself on a dividend
/// (`wealth::dividends::receipt`) is no difference.
fn says_the_same(stored: &Transaction, operation: &SnapshotTransaction, trade: &Trade) -> bool {
    let named = trade.ticker.is_some();
    let stored_trade = Trade {
        ticker: stored.ticker.clone().filter(|_| named),
        name: stored.name.clone().filter(|_| named),
        quantity: stored.quantity,
        price_per_unit: stored.price_per_unit,
        fees: stored.fees,
    };
    stored.date == operation.date
        && stored.amount == operation.amount.0
        && stored.description == operation.description.trim()
        && counterparty_of(operation).is_none_or(|name| stored.counterparty == Some(name))
        && stored.kind.as_deref() == Some(operation.operation_type.as_str())
        && stored_trade == *trade
}

/// Writes the operations of `account`, in the caller's transaction. `holdings` are the
/// positions the snapshot lists for it, which say where a trade is filed.
pub(super) async fn write(
    conn: &mut DbHandle<'_>,
    target: Target<'_>,
    account: &Account,
    operations: &[SnapshotTransaction],
    holdings: &[SnapshotHolding],
    ctx: &CategorizationContext,
    now: chrono::DateTime<chrono::Utc>,
) -> JobResult<OperationsWritten> {
    let account_key = target.line_scope(account.external_account_id.as_deref().unwrap_or_default());
    let mut written = OperationsWritten::default();
    let mut stored: HashMap<String, Transaction> =
        transactions::find_synced_by_account(&mut *conn, account.id, None)
            .await?
            .into_iter()
            .filter_map(|row| Some((row.external_id.clone()?, row)))
            .collect();
    let lines = kept_lines(operations, &stored, holdings);
    let stated = stated_lines(operations, holdings);
    // The lines of the operations this snapshot does not send again: they cannot follow.
    let sent: HashSet<&str> = operations
        .iter()
        .map(|sent| sent.external_id.as_str())
        .collect();
    let others: HashSet<String> = stored
        .iter()
        .filter(|(id, _)| !sent.contains(id.as_str()))
        .filter_map(|(_, row)| row.ticker.clone())
        .collect();
    let mut fresh = Vec::new();
    for operation in operations {
        let mut trade = trade_of(&account_key, operation, holdings);
        let own = trade.ticker.clone();
        if let Some(id) = &operation.holding_id
            && operation.ticker.is_none()
            && let Some(line) = lines.get(id).or_else(|| {
                let alone = own.as_ref().is_none_or(|own| !others.contains(own));
                stated.get(id.as_str()).filter(|_| alone)
            })
        {
            trade.ticker = Some(line.clone());
        }
        let Some(row) = stored.remove(&operation.external_id) else {
            fresh.push(new_row(target, account, operation, trade, ctx));
            written.created += 1;
            continue;
        };
        let trade = completed(trade, own.as_deref(), &row, operation);
        if says_the_same(&row, operation, &trade) {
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
            let securities = account.account_type.is_investment();
            correct(
                conn,
                target.member_id,
                securities,
                row,
                operation,
                trade,
                ctx,
            )
            .await?;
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
    securities: bool,
    mut row: Transaction,
    operation: &SnapshotTransaction,
    trade: Trade,
    ctx: &CategorizationContext,
) -> JobResult<()> {
    let before = row.clone();
    let meaning = meaning(operation.operation_type, securities);
    // A trade takes no merchant by itself: having none is not a choice of the member, and one it
    // has is the one they chose before it became a trade.
    let was_trade = before.quantity.is_some();
    let has_merchant = before.merchant_label.is_some() || before.merchant_brand_id.is_some();
    let merchant_by_hand = if was_trade {
        has_merchant
    } else {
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
    // That pass reads PayPal's label alone. A copy that loses the label is settled here, once it is too
    // far from its old day to follow the same purchase; nearer, it is that purchase under another name.
    let days = (before.date - row.date).num_days().unsigned_abs();
    let left_paypal = days > paypal::MAX_DAY_GAP
        && paypal::is_paypal_label(&before.description)
        && !paypal::is_paypal_label(&row.description);
    let settled_anew = before.kind != row.kind || before.amount != row.amount || left_paypal;
    row.budget_neutral = if settled_anew {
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
    // The line follows the position the operation names. When it names none, a line it once
    // named or Picsou recognised by itself stays, unless a trade left it or the operation is now
    // of a type that names no position (cash paid in).
    let nameless = before.kind != row.kind && !operation.operation_type.may_name_a_position();
    if trade.ticker.is_some() || was_trade || nameless {
        row.ticker = trade.ticker;
        row.name = trade.name;
    }
    row.quantity = trade.quantity;
    row.price_per_unit = trade.price_per_unit;
    row.fees = trade.fees;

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
    }
    if operation.operation_type.is_trade() {
        // Neither a merchant nor a category, as when it is booked: the rules read spending.
    } else if !row.category_manual && unsettled {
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
