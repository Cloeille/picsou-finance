//! A PayPal purchase funded from a bank account is on both (#1160): a row on the PayPal account,
//! which names the merchant, and a PayPal Europe direct debit on the current account a few days
//! later. The PayPal row is the one counted; the bank row leaves the budget (`budget_neutral`).
//! Refunds go the same way, as credits.
//!
//! Nothing shared but the amount, the currency and the date ties the two rows, so a bank row is
//! left out only when it and a PayPal row are each other's single candidate. A bank row without
//! one, from a PayPal account not linked here for instance, keeps counting. An amount the PayPal
//! account shows both ways in the window (a purchase and its refund, money received then
//! withdrawn) is left alone on the bank side: those rows count as they did, twice but with the
//! right net, and a withdrawal stays to transfer pairing. A bank row the member categorised by
//! hand is never a copy, though it still makes a match ambiguous: that is how a wrong match is
//! put back, at the next sync. This pass owns the flag on the bank rows it reads.

use std::collections::{HashMap, HashSet};

use chrono::{Days, NaiveDate};
use rust_decimal::Decimal;

use super::accounts;
use super::model::{AccountType, Transaction};
use super::transactions;
use super::transfers::LOOKBACK_DAYS;
use crate::db::Db;

/// The largest gap, in days, from the PayPal row (its purchase date) to the bank's debit.
pub const MAX_DAY_GAP: u64 = 5;
/// The institution name Enable Banking gives PayPal, stored as the account's provider.
const PAYPAL_PROVIDER: &str = "PayPal";
/// The SEPA creditor name on the bank's PayPal debits and credits, compared on letters and digits
/// only: banks write `PayPal Europe` or `PAYPAL (EUROPE)`.
const BANK_LABEL: &str = "PAYPALEUROPE";

/// Recomputes, both ways, which of the member's recent bank rows are copies of a PayPal row, and
/// returns how many rows changed. Only synced rows of visible current accounts labelled PayPal
/// Europe are touched: a row whose PayPal row is gone, or whose PayPal account is hidden, counts
/// again. Rows older than the window keep their flag.
pub async fn leave_paypal_copies_out_of_budget(
    db: &Db,
    member_id: i64,
    today: NaiveDate,
) -> sqlx::Result<usize> {
    let (paypal, others): (Vec<_>, Vec<_>) = accounts::find_visible_by_member(db, member_id)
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
        return Ok(0);
    }
    let from = today - Days::new(LOOKBACK_DAYS);
    // Rows up to MAX_DAY_GAP days before the window are loaded only as rivals.
    let load_from = from - Days::new(MAX_DAY_GAP);
    let paypal_ids: Vec<i64> = paypal.iter().map(|a| a.id).collect();
    let bank_ids: Vec<i64> = banks.iter().map(|a| a.id).collect();
    let paypal_rows: Vec<Transaction> =
        transactions::find_by_accounts_between(db, &paypal_ids, load_from, today)
            .await?
            .into_iter()
            .filter(|t| !t.budget_neutral && !t.amount.is_zero())
            .collect();
    let bank_rows: Vec<Transaction> =
        transactions::find_by_accounts_between(db, &bank_ids, load_from, today)
            .await?
            .into_iter()
            .filter(|t| !t.is_manual && is_paypal_label(&t.description))
            .collect();
    let copies = copies_of(&paypal_rows, &bank_rows);
    let (out, back): (Vec<i64>, Vec<i64>) = bank_rows
        .iter()
        .filter(|t| t.date >= from && t.budget_neutral != copies.contains(&t.id))
        .map(|t| t.id)
        .partition(|id| copies.contains(id));
    if out.is_empty() && back.is_empty() {
        return Ok(0);
    }
    // Opened only to write: on SQLite a transaction holds the one writer.
    let mut tx = db.begin().await?;
    let mut changed = 0;
    // A hand categorisation made since the read wins.
    for (ids, sql) in [
        (
            out,
            "UPDATE \"transaction\" SET budget_neutral = true WHERE id = ANY($1) AND category_manual = false",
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
    Ok(usize::try_from(changed).unwrap_or(usize::MAX))
}

fn is_paypal_label(description: &str) -> bool {
    let letters: String = description
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    letters.to_uppercase().contains(BANK_LABEL)
}

/// Ids of the bank rows that are each one PayPal row's single candidate, and whose PayPal row is
/// theirs alone: same currency and signed amount, booked 0 to MAX_DAY_GAP days after it. An amount
/// the PayPal rows hold both ways pairs nothing; a bank row categorised by hand is only a rival.
fn copies_of(paypal: &[Transaction], bank: &[Transaction]) -> HashSet<i64> {
    let key = |t: &Transaction| (t.native_currency.to_uppercase(), t.amount);
    let paypal_keys: HashSet<(String, Decimal)> = paypal.iter().map(key).collect();
    let one_way =
        |t: &Transaction| !paypal_keys.contains(&(t.native_currency.to_uppercase(), -t.amount));
    let by_hand: HashSet<i64> = bank
        .iter()
        .filter(|b| b.category_manual)
        .map(|b| b.id)
        .collect();
    let mut bank_by_key: HashMap<(String, Decimal), Vec<&Transaction>> = HashMap::new();
    for row in bank {
        bank_by_key.entry(key(row)).or_default().push(row);
    }
    let mut candidates_by_paypal: Vec<Vec<i64>> = Vec::new();
    let mut paypal_count_by_bank: HashMap<i64, usize> = HashMap::new();
    for row in paypal.iter().filter(|p| one_way(p)) {
        let candidates: Vec<i64> = bank_by_key
            .get(&key(row))
            .into_iter()
            .flatten()
            .filter(|b| {
                u64::try_from((b.date - row.date).num_days()).is_ok_and(|d| d <= MAX_DAY_GAP)
            })
            .map(|b| b.id)
            .collect();
        for &id in &candidates {
            *paypal_count_by_bank.entry(id).or_default() += 1;
        }
        candidates_by_paypal.push(candidates);
    }
    candidates_by_paypal
        .into_iter()
        .filter_map(|candidates| match candidates[..] {
            [id] if paypal_count_by_bank[&id] == 1 && !by_hand.contains(&id) => Some(id),
            _ => None,
        })
        .collect()
}
