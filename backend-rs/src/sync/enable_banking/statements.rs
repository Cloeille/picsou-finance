//! Deferred-debit cards an ASPSP publishes statement by statement (La Banque Postale through
//! Enable Banking): one card resource, with its own uid, per monthly statement, holding that
//! statement's operations and its amount as a negative balance. Imported as they come, every
//! statement became an account of its own whose balance stayed a debt after the current account
//! paid it, and a new pair of accounts appeared every month.
//!
//! The statements of one card (same identification hash) are folded into one card account:
//! - the account follows the uid of the latest statement, and an account an earlier sync stored
//!   for another statement of the same card is merged into it (operations moved, duplicate
//!   removed);
//! - its balance is what is still to be debited: the statements whose debit date is after today;
//! - the latest statement's amount and debit date are its payment due amount and date;
//! - the debit of a statement already settled is tagged on the current account as an internal
//!   transfer, since the card operations already count as expenses.
//!
//! Other ASPSPs publish a deferred-debit card as one resource (Boursorama) and book each operation
//! on its statement's debit date: its statements come from its operations (`settled_of`), their
//! debits are tagged the same way, and the latest whose debit was found is its payment due
//! (`latest_due`).

use std::collections::HashMap;

use chrono::{DateTime, Days, NaiveDate, Utc};
use rust_decimal::Decimal;

use super::balances::{AccountData, CardStatement};
use super::entries::Statement;
use super::error::EbError;
use super::service::AskedTransactions;
use super::wire::fingerprint;
use crate::db::{self, DbFromRow, DbHandle};
use crate::ledger::accounts;
use crate::ledger::bank_import::TransactionData;
use crate::ledger::categorize::{self, CategorizationContext, TRANSFER_SLUG};
use crate::ledger::model::{Account, AccountType, CardNature, CategoryKind, NewTransaction};

/// What a sync writes once the statements of each card are folded together.
pub(super) struct Folded {
    pub data: Vec<AccountData>,
    pub asked: Vec<Option<AskedTransactions>>,
    pub cards: Vec<Card>,
}

/// One card published statement by statement, as this session lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Card {
    /// Every statement uid of the card, latest statement first.
    pub uids: Vec<String>,
    /// The product name the account takes.
    pub name: Option<String>,
    /// Names an earlier sync gave the statements: a stored name equal to one was never typed.
    pub generated_names: Vec<String>,
    /// The latest statement: its amount (positive) and debit date.
    pub due: Option<(Decimal, NaiveDate)>,
    /// The latest statement's currency: the folded account takes it when the fold gives the card a
    /// balance.
    pub currency: String,
    /// Statements debited on or before today: debit date, the (negative) amount debited and the
    /// currency the statement is in.
    pub settled: Vec<(NaiveDate, Decimal, String)>,
}

impl Card {
    pub(super) fn latest_uid(&self) -> &str {
        &self.uids[0]
    }
}

/// One statement of a card, with the operations asked for it.
type Member = (AccountData, CardStatement, Option<AskedTransactions>);

/// The currency a statement's balance is in: the card account's, or EUR when the bank omits it.
fn card_currency(data: &AccountData) -> String {
    data.currency
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .unwrap_or("EUR")
        .to_uppercase()
}

/// Folds the statements of each card into one entry, keeping every other entry as it is. The
/// folded entry is the latest statement's, with the operations of all of them and, as its
/// balance, what is still to be debited.
pub(super) fn fold(
    data: &[AccountData],
    asked: Vec<Option<AskedTransactions>>,
    today: NaiveDate,
) -> Folded {
    let mut folded = Folded {
        data: Vec::with_capacity(data.len()),
        asked: Vec::with_capacity(data.len()),
        cards: Vec::new(),
    };
    let mut groups: Vec<(String, Vec<Member>)> = Vec::new();
    for (d, a) in data.iter().zip(asked) {
        match &d.statement {
            Some(statement) => {
                let entry = (d.clone(), statement.clone(), a);
                match groups
                    .iter_mut()
                    .find(|(key, _)| *key == statement.card_key)
                {
                    Some((_, members)) => members.push(entry),
                    None => groups.push((statement.card_key.clone(), vec![entry])),
                }
            }
            None => {
                folded.data.push(d.clone());
                folded.asked.push(a);
            }
        }
    }
    for (_, mut members) in groups {
        // Latest debit date first; the uid breaks a tie so the choice never depends on order.
        members.sort_by(|(a, sa, _), (b, sb, _)| {
            sb.debit_date
                .cmp(&sa.debit_date)
                .then_with(|| a.external_id.cmp(&b.external_id))
        });
        let mut owed = Some(Decimal::ZERO);
        let mut settled = Vec::new();
        let mut generated_names = Vec::new();
        let mut since: Option<NaiveDate> = None;
        let mut rows = Vec::new();
        let mut fallbacks: Vec<Option<String>> = Vec::new();
        let mut any_asked = false;
        for (index, (d, statement, a)) in members.iter().enumerate() {
            if statement.debit_date > today {
                // A pending statement without a readable balance leaves the stored one as is.
                owed = owed.zip(d.balance).map(|(sum, b)| sum + b);
            } else if let Some(amount) = d.balance.filter(|b| *b < Decimal::ZERO)
                && a.as_ref().is_some_and(|a| !a.rows.is_empty())
            {
                // Tagged only once the statement's purchases are imported (its transactions
                // answered with at least one): tagging the debit while they are missing, or on an
                // empty answer, would drop both from the budget.
                settled.push((statement.debit_date, amount, card_currency(d)));
            }
            if let Some(name) = &d.legacy_name {
                generated_names.push(name.clone());
            }
            if let Some(a) = a {
                any_asked = true;
                since = Some(since.map_or(a.since, |s| s.min(a.since)));
                // The latest statement's operations import into the folded account, whose currency
                // they take when the bank sends none; an older statement's keep their own, so they
                // are not re-denominated in the latest one's. Two statements asked from the same
                // day may both list an operation near their boundary: it is one operation of the
                // card, kept once. Only a copy from another statement is dropped, one for one: two
                // identical purchases within one statement are two purchases, as the importer
                // keeps them.
                let currency = card_currency(d);
                let earlier = rows.len();
                let mut claimed = vec![false; earlier];
                for row in &a.rows {
                    let mut row = row.clone();
                    row.currency = row
                        .currency
                        .as_deref()
                        .map(str::trim)
                        .filter(|c| !c.is_empty())
                        .map(str::to_uppercase);
                    let copy = (0..earlier).find(|&i| {
                        let r: &TransactionData = &rows[i];
                        !claimed[i]
                            && r.external_id.is_some()
                            && r.external_id == row.external_id
                            && r.date == row.date
                            && r.amount == row.amount
                            && r.description == row.description
                            // A row with no currency of its own takes its account's, so it
                            // matches a copy the bank reported in any currency.
                            && (r.currency.is_none()
                                || row.currency.is_none()
                                || r.currency == row.currency)
                    });
                    match copy {
                        Some(i) => {
                            claimed[i] = true;
                            // The bank named the operation's currency in one statement and not
                            // the other: the copy kept takes what it reported, rather than the
                            // account's currency at import.
                            if rows[i].currency.is_none() {
                                rows[i].currency.clone_from(&row.currency);
                            }
                        }
                        None => {
                            rows.push(row);
                            fallbacks.push((index > 0).then(|| currency.clone()));
                        }
                    }
                }
            }
        }
        // A currency-less operation of an older statement takes that statement's currency; one of
        // the latest statement (the folded account) stays currency-less and takes the account's at
        // import. Applied after matching so an older fallback never overrides a reported currency
        // or a newer copy's account currency.
        for (row, fallback) in rows.iter_mut().zip(fallbacks) {
            if row.currency.is_none() {
                row.currency = fallback;
            }
        }
        let (latest, latest_statement, _) = &members[0];
        let card = Card {
            uids: members
                .iter()
                .map(|(d, _, _)| d.external_id.clone())
                .collect(),
            name: latest.name.clone(),
            generated_names,
            due: latest
                .balance
                .map(|b| (b.abs(), latest_statement.debit_date)),
            currency: card_currency(latest),
            settled,
        };
        let mut entry = latest.clone();
        entry.balance = owed;
        // The folded entry renames through `Card::name`, not the single-statement legacy rule.
        entry.legacy_name = None;
        entry.card_nature = Some(entry.card_nature.unwrap_or(CardNature::DeferredDebit));
        folded.data.push(entry);
        folded.asked.push(any_asked.then(|| AskedTransactions {
            since: since.unwrap_or(today),
            rows,
            statements: Vec::new(),
        }));
        folded.cards.push(card);
    }
    folded
}

/// Deletes an operation the card account already holds. A peer loan lent or repaid through the
/// copy keeps its cash movement: the operation that stays.
async fn drop_copy(conn: &mut DbHandle<'_>, copy: i64, stays: i64) -> Result<(), EbError> {
    db::query(
        "UPDATE peer_loan_terms SET lending_transaction_id = $2 WHERE lending_transaction_id = $1",
    )
    .bind(copy)
    .bind(stays)
    .execute(&mut *conn)
    .await?;
    db::query(
        "UPDATE peer_loan_repayment SET cash_transaction_id = $2 WHERE cash_transaction_id = $1",
    )
    .bind(copy)
    .bind(stays)
    .execute(&mut *conn)
    .await?;
    db::query("DELETE FROM transaction WHERE id = $1")
        .bind(copy)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Whether the folded entry of a card may be written.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Adopted {
    /// The card account to write into now carries the latest statement's uid (or there is none
    /// yet and the upsert creates it).
    Ready,
    /// The member deleted this card: a statement uid coming back is no consent to resurrect it.
    Deleted,
    /// One of its accounts was taken over by hand (#560): the folded entry is not written.
    Manual,
}

/// Before the upsert: the accounts an earlier sync stored for statements of this card become one,
/// the oldest (so the member's settings on it survive), now holding the latest statement's uid so
/// the upsert matches it.
pub(super) async fn adopt(
    conn: &mut DbHandle<'_>,
    card: &Card,
    member_id: i64,
    now: DateTime<Utc>,
    zone: chrono_tz::Tz,
) -> Result<Adopted, EbError> {
    // Only the card itself deleted is the member's decision: a deleted account holding the latest
    // statement, or one this fold already made a card (it set the deferred-debit nature). It wins
    // over an older statement account still live. A release before this fold made an account of
    // every statement, which members deleted one by one: an older one of those must not hide the
    // card.
    for uid in &card.uids {
        let card_deleted: bool = db::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM account WHERE member_id = $1 \
             AND external_account_id = $2 AND deleted_at IS NOT NULL \
             AND (external_account_id = $3 OR card_nature = 'DEFERRED_DEBIT'))",
        )
        .bind(member_id)
        .bind(uid)
        .bind(card.latest_uid())
        .fetch_one(&mut *conn)
        .await?;
        if card_deleted {
            return Ok(Adopted::Deleted);
        }
    }
    let mut live: Vec<Account> = Vec::new();
    for uid in &card.uids {
        match accounts::find_by_external_id_and_member(&mut *conn, uid, member_id).await? {
            Some(account) if !live.iter().any(|a| a.id == account.id) => live.push(account),
            _ => {}
        }
    }
    if live.is_empty() {
        return Ok(Adopted::Ready);
    }
    if live.iter().any(|a| a.is_manual) {
        // Taken over by hand (#560): the member manages the card; nothing is merged, re-pointed,
        // nor created next to it.
        return Ok(Adopted::Manual);
    }
    live.sort_by_key(|a| a.id);
    let mut kept = live.remove(0);
    for duplicate in &live {
        merge_into(&mut *conn, duplicate, &kept, member_id, now, zone).await?;
    }
    if kept.external_account_id.as_deref() != Some(card.latest_uid()) {
        kept.external_account_id = Some(card.latest_uid().to_owned());
        kept = accounts::update(&mut *conn, &kept, now).await?;
    }
    if !live.is_empty() {
        tracing::info!(
            "Enable Banking card {}: merged {} statement account(s) into account {}",
            fingerprint(Some(card.latest_uid())),
            live.len(),
            kept.id
        );
    }
    Ok(Adopted::Ready)
}

/// An operation of the merged statement account and one of the card with the same reference,
/// date and label: ids, amounts, the first one's category, and whether each was set by hand.
type SamePair = (i64, i64, Decimal, Decimal, Option<i64>, bool, bool);

/// Moves a statement account's operations onto the card account and removes it. An operation the
/// card account already holds (same bank id) is dropped rather than duplicated, and the
/// statement's balance history goes with it: it only ever showed that one statement's debt.
async fn merge_into(
    conn: &mut DbHandle<'_>,
    duplicate: &Account,
    kept: &Account,
    member_id: i64,
    now: DateTime<Utc>,
    zone: chrono_tz::Tz,
) -> Result<(), EbError> {
    // The bank import keys an operation by `external_transaction_id` plus content, since some
    // banks reuse a reference (V88): a row is the same only with the same date, label and amount
    // too. Amounts compare in Rust: SQLite stores them as text. A category the member set by hand
    // on the copy that goes moves to the one that stays, unless that one has its own.
    let pairs: Vec<SamePair> = db::query_as(
        "SELECT d.id, k.id, d.amount, k.amount, d.category_id, d.category_manual, \
         k.category_manual FROM transaction d \
         JOIN transaction k ON k.external_transaction_id = d.external_transaction_id \
         AND k.date = d.date AND k.description = d.description \
         WHERE d.account_id = $1 AND k.account_id = $2 AND d.external_transaction_id IS NOT NULL \
         ORDER BY d.id, k.id",
    )
    .bind(duplicate.id)
    .bind(kept.id)
    .fetch_all(&mut *conn)
    .await?;
    let mut removed = Vec::new();
    let mut claimed = Vec::new();
    for (copy, stays, copy_amount, stays_amount, category, copy_manual, stays_manual) in pairs {
        if copy_amount != stays_amount || removed.contains(&copy) || claimed.contains(&stays) {
            continue;
        }
        if copy_manual && !stays_manual {
            db::query(
                "UPDATE transaction SET category_id = $2, category_manual = true WHERE id = $1",
            )
            .bind(stays)
            .bind(category)
            .execute(&mut *conn)
            .await?;
        }
        drop_copy(&mut *conn, copy, stays).await?;
        removed.push(copy);
        claimed.push(stays);
    }
    let same_id: Vec<(i64, i64)> = db::query_as(
        "SELECT d.id, MIN(k.id) FROM transaction d \
         JOIN transaction k ON k.external_id = d.external_id \
         WHERE d.account_id = $1 AND k.account_id = $2 AND d.external_id IS NOT NULL \
         GROUP BY d.id ORDER BY d.id",
    )
    .bind(duplicate.id)
    .bind(kept.id)
    .fetch_all(&mut *conn)
    .await?;
    for (copy, stays) in same_id {
        if !removed.contains(&copy) {
            drop_copy(&mut *conn, copy, stays).await?;
        }
    }
    db::query("UPDATE transaction SET account_id = $2 WHERE account_id = $1")
        .bind(duplicate.id)
        .bind(kept.id)
        .execute(&mut *conn)
        .await?;
    db::query("DELETE FROM balance_snapshot WHERE account_id = $1")
        .bind(duplicate.id)
        .execute(&mut *conn)
        .await?;
    // A debt linked to the statement account follows it to the card (a soft delete would unlink
    // it). A peer loan does not: it may only link a cash account, which the card is not, so the
    // soft delete unlinks it as before.
    db::query("UPDATE debt SET linked_account_id = $2 WHERE linked_account_id = $1")
        .bind(duplicate.id)
        .bind(kept.id)
        .execute(&mut *conn)
        .await?;
    // Without its uid, the removed row never reads as a card the member deleted.
    db::query("UPDATE account SET external_account_id = NULL WHERE id = $1")
        .bind(duplicate.id)
        .execute(&mut *conn)
        .await?;
    crate::accounts::connection::soft_delete(&mut *conn, duplicate, member_id, now, zone).await?;
    Ok(())
}

/// After the upsert: the card's name (unless the member typed one), its nature, and the latest
/// statement as its payment due.
pub(super) async fn finish(
    conn: &mut DbHandle<'_>,
    card: &Card,
    member_id: i64,
    now: DateTime<Utc>,
) -> Result<Option<Account>, EbError> {
    let Some(mut account) =
        accounts::find_by_external_id_and_member(&mut *conn, card.latest_uid(), member_id).await?
    else {
        return Ok(None);
    };
    if account.account_type != AccountType::CreditCard || account.is_manual {
        return Ok(None);
    }
    // An account an earlier release made for a statement is now the card: a peer loan may only
    // link a cash account, so its link to this one goes. Not before: an account left a current
    // account (no readable balance yet) keeps it.
    db::query("UPDATE peer_loan_terms SET linked_account_id = NULL WHERE linked_account_id = $1")
        .bind(account.id)
        .execute(&mut *conn)
        .await?;
    if let Some(name) = &card.name
        && (account.name == GENERIC_NAME || card.generated_names.contains(&account.name))
    {
        account.name = name.clone();
    }
    if account.card_nature.is_none() {
        account.card_nature = Some(CardNature::DeferredDebit);
    }
    // The due is shown in the account's currency, and the bank sends no rate from a statement's:
    // one in another currency is no due for this card.
    if let Some((amount, date)) = card.due
        && card.currency.eq_ignore_ascii_case(&account.currency)
    {
        account.payment_due_amount = Some(amount);
        account.payment_due_date = Some(date);
    }
    Ok(Some(accounts::update(&mut *conn, &account, now).await?))
}

#[derive(DbFromRow)]
struct SettlementRow {
    id: i64,
    account_id: i64,
    description: String,
    category_id: Option<i64>,
    category_manual: bool,
    counterparty: Option<String>,
    date: NaiveDate,
    amount: Decimal,
    external_transaction_id: Option<String>,
    native_currency: String,
}

impl SettlementRow {
    fn same_operation(&self, other: &Self) -> bool {
        self.external_transaction_id.is_some()
            && self.external_transaction_id == other.external_transaction_id
            && self.account_id == other.account_id
            && self.date == other.date
            && self.description == other.description
    }

    fn can_tag(&self, categories: &CategorizationContext) -> bool {
        if self.category_manual {
            return false;
        }
        if self.category_id.is_none() {
            return true;
        }
        // A statement can arrive after its debit. Only replace a category the importer
        // can reproduce, so even older choices without a manual marker survive.
        let mut debit =
            NewTransaction::new(self.account_id, self.date, &self.description, self.amount);
        debit.counterparty.clone_from(&self.counterparty);
        categorize::auto_categorize(&mut debit, categories);
        debit.category_id == self.category_id
    }
}

/// Days a one-resource card's statement closes at least before its debit date: more than a long
/// weekend, which a bank booking on the next business day groups on one date (observed at
/// Boursorama: six).
const STATEMENT_CLOSE_DAYS: u64 = 5;

/// Days around a statement's debit date where its settlement may be booked.
const SETTLEMENT_SLACK_DAYS: u64 = 3;

/// The name a release that could not read the account details gave every account.
const GENERIC_NAME: &str = "Account";

/// Tags the current-account debit of each settled statement as an internal transfer: the debit
/// day, exactly the statement's amount in the statement's currency, on a non-card account of the
/// same connection, synced and without a manual category. All the candidates must be one
/// operation (one account, one label): the same debit imported twice is still that debit, two
/// different ones are left alone. Whether each statement's debit was found, in order.
pub(super) async fn tag_settlements(
    conn: &mut DbHandle<'_>,
    settled: &[(NaiveDate, Decimal, String)],
    requisition_id: i64,
    member_id: i64,
    categories: &CategorizationContext,
) -> Result<Vec<bool>, EbError> {
    let mut found = vec![false; settled.len()];
    if settled.is_empty() {
        return Ok(found);
    }
    let transfer = categories
        .categories_by_slug
        .get(TRANSFER_SLUG)
        .filter(|c| c.kind == CategoryKind::Transfer);
    if transfer.is_none() {
        // The debits are still looked for: a card's payment due follows the one found.
        tracing::warn!(
            "Enable Banking card settlements: no transfer category, debits looked for but not tagged (member={member_id})"
        );
    }
    let (mut tagged, mut left) = (0, 0);
    // A debit pays one statement: once taken, a later statement of the same pass looks further.
    let mut used: Vec<i64> = Vec::new();
    for (index, (date, amount, statement_currency)) in settled.iter().enumerate() {
        // Amounts compare in Rust: SQLite stores them as text, where `-120.00` and
        // `-120.00000000` differ. Only a current account pays a card, and only in the currency
        // the card is debited in.
        let rows: Vec<SettlementRow> = db::query_as(
            "SELECT t.id, t.account_id, t.description, t.category_id, t.category_manual, t.counterparty, t.date, t.amount, \
             t.external_transaction_id, t.native_currency FROM transaction t \
             JOIN account a ON a.id = t.account_id \
             WHERE a.requisition_id = $1 AND a.member_id = $2 AND a.deleted_at IS NULL \
             AND a.type = 'CHECKING' AND t.is_manual = false AND t.date BETWEEN $3 AND $4",
        )
        .bind(requisition_id)
        .bind(member_id)
        .bind(*date - Days::new(SETTLEMENT_SLACK_DAYS))
        .bind(*date + Days::new(SETTLEMENT_SLACK_DAYS))
        .fetch_all(&mut *conn)
        .await?;
        // A debit date on a weekend or a holiday is booked a day or two off: the nearest day
        // holding the amount is the settlement.
        let matching: Vec<_> = rows
            .into_iter()
            .filter(|row| {
                // A row stored before the currency was read carries the column's EUR default.
                let stored = row.native_currency.trim();
                let stored = if stored.is_empty() { "EUR" } else { stored };
                row.amount == *amount
                    && stored.eq_ignore_ascii_case(statement_currency.trim())
                    && !used.contains(&row.id)
            })
            .collect();
        let distance = |row: &SettlementRow| (row.date - *date).num_days().abs();
        let nearest = matching.iter().map(distance).min();
        let candidates: Vec<_> = matching
            .into_iter()
            .filter(|row| Some(distance(row)) == nearest)
            .collect();
        // Copies need the same bank reference, account, day and label. Two independent
        // debits on equally near days remain ambiguous.
        let one_operation = match candidates.as_slice() {
            [first, rest @ ..] => rest.iter().all(|other| first.same_operation(other)),
            [] => false,
        };
        if !one_operation {
            left += 1;
            continue;
        }
        used.extend(candidates.iter().map(|row| row.id));
        let already_tagged =
            |row: &SettlementRow| transfer.is_some_and(|t| row.category_id == Some(t.id));
        found[index] = candidates
            .iter()
            .all(|row| already_tagged(row) || row.can_tag(categories));
        let Some(transfer) = transfer.filter(|_| found[index]) else {
            continue;
        };
        let mut changed = false;
        for row in candidates.iter().filter(|row| !already_tagged(row)) {
            // A manual edit can commit between selection and update.
            let written = db::query(
                "UPDATE transaction SET category_id = $2 WHERE id = $1 AND category_manual = false \
                 AND (category_id IS NULL OR category_id = $3)",
            )
            .bind(row.id)
            .bind(transfer.id)
            .bind(row.category_id)
            .execute(&mut *conn)
            .await?
            .rows_affected();
            found[index] &= written > 0;
            changed |= written > 0;
        }
        if changed {
            tagged += 1;
        }
    }
    tracing::info!(
        "Enable Banking card settlements: tagged={tagged}, left alone={left} (member={member_id})"
    );
    Ok(found)
}

/// A deferred-debit card published as one resource (Boursorama) books every operation on its
/// statement's debit date, the pending ones too: the operations of a debit date before today (on
/// the day, the forecast still shows it to come), all imported in one currency, bought over
/// several days and at least [`STATEMENT_CLOSE_DAYS`] before it, are a settled statement. Debit
/// date, the (negative) amount debited and its currency; none unless an operation is already
/// booked on a future debit date. A bank booking each purchase on its day, or the next business
/// day, has no such statement.
pub(super) fn settled_of(
    statements: &[Statement],
    today: NaiveDate,
) -> Vec<(NaiveDate, Decimal, String)> {
    let closed = |last: NaiveDate, debit: NaiveDate| {
        last.checked_add_days(Days::new(STATEMENT_CLOSE_DAYS))
            .is_some_and(|closed| closed <= debit)
    };
    if !statements.iter().any(|s| s.debit_date > today) {
        return Vec::new();
    }
    statements
        .iter()
        .filter(|s| {
            s.debit_date < today
                && s.amount < Decimal::ZERO
                && s.purchased
                    .is_some_and(|(first, last)| first < last && closed(last, s.debit_date))
        })
        .filter_map(|s| {
            s.currency
                .as_ref()
                .map(|currency| (s.debit_date, s.amount, currency.clone()))
        })
        .collect()
}

/// The payment due a card takes from the statements whose debit was found (so they add up): the
/// latest, unless the stored due is a later one. Amount (positive) and debit date.
pub(super) fn latest_due(
    stored: Option<NaiveDate>,
    debited: &[(NaiveDate, Decimal)],
) -> Option<(Decimal, NaiveDate)> {
    let (date, amount) = debited.iter().max_by_key(|(date, _)| *date)?;
    (stored.is_none_or(|stored| stored <= *date)).then_some((-*amount, *date))
}

/// The statement uids of every folded card, to tell a card entry apart in the upsert loop.
pub(super) fn card_by_uid(cards: &[Card]) -> HashMap<&str, &Card> {
    cards.iter().map(|c| (c.latest_uid(), c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 1, d).unwrap()
    }

    fn amount(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    /// Debited on January `d`, bought from 20 to 27 December, in `currency` when imported.
    fn statement(d: u32, debited: &str, currency: Option<&str>) -> Statement {
        let december = |d| NaiveDate::from_ymd_opt(2025, 12, d).unwrap();
        Statement {
            debit_date: day(d),
            amount: if currency.is_some() {
                amount(debited)
            } else {
                Decimal::ZERO
            },
            currency: currency.map(str::to_owned),
            purchased: Some((december(20), december(27))),
        }
    }

    #[test]
    fn a_booked_statement_debited_before_today_is_settled_once_one_is_booked_ahead() {
        let mut statements = vec![
            statement(2, "-10", Some("EUR")),
            statement(14, "-20", Some("EUR")),
            statement(15, "-25", Some("EUR")),
            statement(5, "-30", None),
            // A weekend's purchases booked on Monday: no statement.
            Statement {
                purchased: Some((day(10), day(11))),
                ..statement(12, "-40", Some("EUR"))
            },
            // One purchase day (a subscription), and refunds netting to a credit: no statement.
            Statement {
                purchased: Some((day(1), day(1))),
                ..statement(9, "-50", Some("EUR"))
            },
            statement(8, "60", Some("EUR")),
        ];
        assert_eq!(settled_of(&statements, day(15)), []);
        statements.push(statement(31, "-5", None));
        assert_eq!(
            settled_of(&statements, day(15)),
            [
                (day(2), amount("-10"), "EUR".to_owned()),
                (day(14), amount("-20"), "EUR".to_owned())
            ]
        );
    }

    #[test]
    fn the_latest_debited_statement_is_due_unless_a_later_one_is_stored() {
        let debited = [(day(2), amount("-10")), (day(5), amount("-30"))];
        let due = Some((amount("30"), day(5)));
        assert_eq!(latest_due(None, &debited), due);
        assert_eq!(latest_due(Some(day(5)), &debited), due);
        assert_eq!(latest_due(Some(day(6)), &debited), None);
        assert_eq!(latest_due(None, &[]), None);
    }
}
