//! A PayPal purchase funded from a bank account is on both (#1160): a row on the PayPal account,
//! which names the merchant, and a PayPal Europe direct debit on the current account a few days
//! later. The PayPal row is the one counted; the bank row leaves the budget (`budget_neutral`).
//! A refund goes the same way, as a credit: a PayPal credit pairs only when the same PayPal
//! account holds a debit of the same amount up to REFUND_DAYS before it (the purchase) and no
//! other within transfer pairing's gap after it (a withdrawal of that money). A debit the same day
//! is the purchase only when there is no earlier one and it has its bank copy. Money received on
//! PayPal and then withdrawn to the bank is no refund, so the bank's credit stays to transfer
//! pairing; a partial refund stays on both accounts. Enable Banking's PayPal feed holds no row for
//! the bank funding of a purchase.
//!
//! Nothing shared but the amount, the currency and the date ties the two rows, so a bank row is
//! left out only when it and a PayPal row are each other's single candidate. A bank row without
//! one, from a PayPal account not linked here for instance, keeps counting. A bank row the member
//! typed or categorised by hand is never a copy, though it still makes a match ambiguous: a hand
//! categorisation is how a wrong match is put back, at the next sync. This pass owns the flag on
//! the synced bank rows it reads, whatever set it: nothing else sets it on such rows. A PayPal row
//! or bank row in a transfer category (a withdrawal, a top-up, or a row transfer pairing took
//! first because its copy synced late) takes no part, which is why the pass runs again after
//! transfer pairing.

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use chrono::{Days, NaiveDate};
use rust_decimal::Decimal;

use super::accounts;
use super::model::{AccountType, Transaction};
use super::transactions;
use super::transfers;
use crate::db::{Db, DbHandle};

/// The largest gap, in days, from the PayPal row (its purchase date) to the bank's debit.
pub const MAX_DAY_GAP: u64 = 5;
/// How long before a PayPal credit its purchase may be, for the credit to count as a refund:
/// PayPal's buyer protection runs 180 days.
const REFUND_DAYS: i64 = 180;
/// The institution name Enable Banking gives PayPal, stored as the account's provider.
const PAYPAL_PROVIDER: &str = "PayPal";
/// The SEPA creditor name on the bank's PayPal debits and credits, compared on letters and digits
/// only: banks write `PayPal Europe` or `PAYPAL (EUROPE)`.
const BANK_LABEL: &str = "PAYPALEUROPE";

/// What a run of the PayPal pass found.
#[derive(Debug, Default)]
pub struct Pass {
    /// The bank rows that are copies of a PayPal row, already out of the budget or not.
    pub copies: HashSet<i64>,
    /// How many rows it wrote.
    pub changed: usize,
}

/// Recomputes, both ways, which of the member's bank rows booked from `from` on are copies of a
/// PayPal row. Only synced rows of visible current accounts labelled PayPal Europe are touched: a row
/// whose PayPal row is gone, or whose PayPal account is hidden, counts again when `may_give_back`
/// accepts it. Older rows keep their flag.
pub async fn leave_paypal_copies_out_of_budget(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    from: NaiveDate,
    today: NaiveDate,
    may_give_back: impl Fn(&Transaction) -> bool,
) -> sqlx::Result<Pass> {
    let (paypal, others): (Vec<_>, Vec<_>) =
        accounts::find_visible_by_member(&mut *conn, member_id)
            .await?
            .into_iter()
            .partition(|a| {
                a.provider
                    .as_deref()
                    .is_some_and(|p| p.trim().eq_ignore_ascii_case(PAYPAL_PROVIDER))
            });
    let banks: Vec<_> = others
        .into_iter()
        .filter(|a| a.account_type == AccountType::Checking)
        .collect();
    if banks.is_empty() {
        return Ok(Pass::default());
    }
    // Rows up to MAX_DAY_GAP days before the window are loaded only as rivals, and PayPal rows
    // REFUND_DAYS further back only as the purchases a refund in the window may follow.
    let load_from = from - Days::new(MAX_DAY_GAP);
    let history_from = load_from - Days::new(REFUND_DAYS.unsigned_abs());
    let paypal_ids: Vec<i64> = paypal.iter().map(|a| a.id).collect();
    let bank_ids: Vec<i64> = banks.iter().map(|a| a.id).collect();
    let paypal_rows: Vec<Transaction> =
        transactions::find_by_accounts_between(&mut *conn, &paypal_ids, history_from, today)
            .await?
            .into_iter()
            .filter(|t| !t.budget_neutral && !t.amount.is_zero())
            .collect();
    let bank_rows: Vec<Transaction> =
        transactions::find_by_accounts_between(&mut *conn, &bank_ids, load_from, today)
            .await?
            .into_iter()
            .filter(|t| is_paypal_label(&t.description))
            .collect();
    // A transfer leg (a withdrawal, or a row transfer pairing took first) is no purchase and no
    // copy.
    let categories: Vec<i64> = paypal_rows
        .iter()
        .chain(&bank_rows)
        .filter_map(|t| t.category_id)
        .collect();
    let transfer = transfers::transfer_category_ids(&mut *conn, &categories).await?;
    let transfer_legs: HashSet<i64> = paypal_rows
        .iter()
        .chain(&bank_rows)
        .filter(|t| t.category_id.is_some_and(|id| transfer.contains(&id)))
        .map(|t| t.id)
        .collect();
    let copies = copies_of(&paypal_rows, &transfer_legs, &bank_rows, load_from);
    let (out, back): (Vec<i64>, Vec<i64>) = bank_rows
        .iter()
        .filter(|t| !t.is_manual && t.date >= from && t.budget_neutral != copies.contains(&t.id))
        .filter(|t| copies.contains(&t.id) || may_give_back(t))
        .map(|t| t.id)
        .partition(|id| copies.contains(id));
    if out.is_empty() && back.is_empty() {
        return Ok(Pass { copies, changed: 0 });
    }
    // Opened only to write: on SQLite a transaction holds the one writer.
    let mut tx = conn.begin().await?;
    let mut changed = 0;
    // A row typed or categorised by hand since the read keeps counting; the second write is the
    // one that brings such a row back, so it re-checks nothing.
    for (ids, sql) in [
        (
            out,
            "UPDATE \"transaction\" SET budget_neutral = true \
             WHERE id = ANY($1) AND is_manual = false AND category_manual = false",
        ),
        (
            back,
            "UPDATE \"transaction\" SET budget_neutral = false WHERE id = ANY($1)",
        ),
    ] {
        if !ids.is_empty() {
            changed += crate::db::query(sql)
                .bind(&ids)
                .execute(&mut tx)
                .await?
                .rows_affected();
        }
    }
    tx.commit().await?;
    Ok(Pass {
        copies,
        changed: usize::try_from(changed).unwrap_or(usize::MAX),
    })
}

/// The same over the member's whole history, which `transfers::pair_all` pairs: run before it, so
/// that no copy is paired.
pub async fn leave_all_paypal_copies_out_of_budget(
    db: &Db,
    member_id: i64,
    today: NaiveDate,
) -> sqlx::Result<Pass> {
    let from = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or(today);
    leave_paypal_copies_out_of_budget(&mut db.pool_handle(), member_id, from, today, |_| true).await
}

/// Whether a bank row carries PayPal's creditor name: only such a row is read by the pass.
pub fn is_paypal_label(description: &str) -> bool {
    let letters: String = description
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    letters.to_uppercase().contains(BANK_LABEL)
}

/// Ids of the bank rows that are each one PayPal row's single candidate, and whose PayPal row is
/// theirs alone: same currency and signed amount, booked 0 to MAX_DAY_GAP days after it. Only
/// PayPal rows from `match_from` on that are no transfer leg take part, and a PayPal credit only
/// as a refund; a bank row typed or categorised by hand, or a transfer leg, is only a rival.
fn copies_of(
    paypal: &[Transaction],
    transfer_legs: &HashSet<i64>,
    bank: &[Transaction],
    match_from: NaiveDate,
) -> HashSet<i64> {
    let key = |t: &Transaction| (t.native_currency.to_uppercase(), t.amount);
    // A debit of the credit's PayPal account for the same amount, `days` days after the credit.
    let debit_of = |credit: &Transaction, debit: &Transaction, days: RangeInclusive<i64>| {
        debit.account_id == credit.account_id
            && key(debit) == (credit.native_currency.to_uppercase(), -credit.amount)
            && days.contains(&(debit.date - credit.date).num_days())
    };
    let mut bank_by_key: HashMap<(String, Decimal), Vec<&Transaction>> = HashMap::new();
    for row in bank {
        bank_by_key.entry(key(row)).or_default().push(row);
    }
    // The bank rows of the same currency and signed amount, booked 0 to MAX_DAY_GAP days after.
    let candidates = |row: &Transaction| -> Vec<i64> {
        bank_by_key
            .get(&key(row))
            .into_iter()
            .flatten()
            .filter(|b| {
                u64::try_from((b.date - row.date).num_days()).is_ok_and(|d| d <= MAX_DAY_GAP)
            })
            .map(|b| b.id)
            .collect()
    };
    let by_hand: HashSet<i64> = bank
        .iter()
        .filter(|b| b.is_manual || b.category_manual)
        .map(|b| b.id)
        .collect();
    let is_purchase = |p: &&Transaction| !transfer_legs.contains(&p.id);
    // A PayPal debit whose bank debit is its copy: its single candidate, of no other PayPal debit,
    // neither by hand nor a transfer leg.
    let has_copy = |debit: &Transaction| match candidates(debit)[..] {
        [id] => {
            !by_hand.contains(&id)
                && !transfer_legs.contains(&id)
                && paypal
                    .iter()
                    .filter(is_purchase)
                    .filter(|p| p.amount.is_sign_negative() && candidates(p).contains(&id))
                    .count()
                    == 1
        }
        _ => false,
    };
    let gap = i64::try_from(transfers::MAX_DAY_GAP).unwrap_or(i64::MAX);
    // A purchase before it, and no withdrawal (a transfer leg or not) right after. A debit the
    // same day is the purchase only when there is no earlier one and it has its bank copy: money
    // received and withdrawn that day has none.
    let is_refund = |credit: &Transaction| {
        let earlier = paypal
            .iter()
            .filter(is_purchase)
            .any(|p| debit_of(credit, p, -REFUND_DAYS..=-1));
        let after: Vec<&Transaction> = paypal
            .iter()
            .filter(|d| debit_of(credit, d, 0..=gap))
            .collect();
        match after[..] {
            [] => earlier,
            [same_day] => {
                !earlier
                    && same_day.date == credit.date
                    && is_purchase(&same_day)
                    && has_copy(same_day)
            }
            _ => false,
        }
    };
    let mut candidates_by_paypal: Vec<Vec<i64>> = Vec::new();
    let mut paypal_count_by_bank: HashMap<i64, usize> = HashMap::new();
    let matched = paypal.iter().filter(|p| {
        p.date >= match_from
            && !transfer_legs.contains(&p.id)
            && (p.amount.is_sign_negative() || is_refund(p))
    });
    for row in matched {
        let candidates = candidates(row);
        for &id in &candidates {
            *paypal_count_by_bank.entry(id).or_default() += 1;
        }
        candidates_by_paypal.push(candidates);
    }
    candidates_by_paypal
        .into_iter()
        .filter_map(|candidates| match candidates[..] {
            [id] if paypal_count_by_bank[&id] == 1
                && !by_hand.contains(&id)
                && !transfer_legs.contains(&id) =>
            {
                Some(id)
            }
            _ => None,
        })
        .collect()
}
