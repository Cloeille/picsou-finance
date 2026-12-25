//! Internal transfer pairing (InternalTransferPairingService) and the passes that run once an
//! import has committed (ReceivedDividendClassifier).
//!
//! Two legs pair when they sit on two different owned accounts, carry the same currency and
//! exactly opposite amounts, and are booked at most [MAX_DAY_GAP] days apart. A pair is taken
//! only when each leg is the other's single candidate; a leg categorised by hand never takes part.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use chrono::{DateTime, Days, NaiveDate, Utc};
use rust_decimal::Decimal;

use super::accounts;
use super::categorize::{self, TRANSFER_SLUG};
use super::model::{AccountType, CategoryKind, Transaction, TransactionType};
use super::transactions;
use crate::db::{AsDbHandle, Db, DbExec, DbTx};
use crate::error::AppResult;

/// The least a sync looks back; it goes further when it imported older rows.
pub const LOOKBACK_DAYS: u64 = 90;
/// The largest booking gap, in days, between the two legs of a transfer.
pub const MAX_DAY_GAP: u64 = 3;
/// Raw Trade Republic category of a trade row: its importer already pairs it.
const TRADING: &str = "TRADING";

/// Pairs transfer legs across the member's full history up to `today`.
/// Used by manual recategorization so historical cross-bank transfers older than
/// [LOOKBACK_DAYS] are also matched. The PayPal pass follows, as after an import.
pub async fn pair_all(
    db: &Db,
    member_id: i64,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> sqlx::Result<usize> {
    let from = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or(today);
    pair_then_give_back(db, member_id, from, today, |_, _| true, |_| true, now).await
}

/// [`pair_between`], then the PayPal pass, for the copies of the PayPal rows pairing took. In one
/// transaction: a purchase taken as a transfer while its copy stays out would count nowhere.
async fn pair_then_give_back(
    db: &Db,
    member_id: i64,
    from: NaiveDate,
    to: NaiveDate,
    may_pair: impl Fn(&Transaction, &Transaction) -> bool,
    may_give_back: impl Fn(&Transaction) -> bool,
    now: DateTime<Utc>,
) -> sqlx::Result<usize> {
    let mut tx = db.begin().await?;
    let changed = pair_on(&mut tx, member_id, from, to, may_pair, now).await?;
    super::paypal::leave_paypal_copies_out_of_budget(
        &mut tx.as_handle(),
        member_id,
        from,
        to,
        may_give_back,
    )
    .await?;
    tx.commit().await?;
    Ok(changed)
}

/// Pairs the transfer legs of the member's visible accounts booked from `from` to `to`, categorises
/// them virement-interne in one transaction and returns the number of rows it recategorised.
/// A second run changes nothing: a leg already in a TRANSFER category keeps it.
///
/// Rows up to MAX_DAY_GAP days past either end of the window are loaded only as rivals that make a
/// group ambiguous: a pair is taken only when both legs sit inside it and `may_pair` accepts them.
pub async fn pair_between(
    db: &Db,
    member_id: i64,
    from: NaiveDate,
    to: NaiveDate,
    may_pair: impl Fn(&Transaction, &Transaction) -> bool,
    now: DateTime<Utc>,
) -> sqlx::Result<usize> {
    let mut tx = db.begin().await?;
    let changed = pair_on(&mut tx, member_id, from, to, may_pair, now).await?;
    tx.commit().await?;
    Ok(changed)
}

/// [`pair_between`] in the caller's transaction.
async fn pair_on(
    tx: &mut DbTx<'_>,
    member_id: i64,
    from: NaiveDate,
    to: NaiveDate,
    may_pair: impl Fn(&Transaction, &Transaction) -> bool,
    now: DateTime<Utc>,
) -> sqlx::Result<usize> {
    // Locks the member, which an import does before it writes rows. The accounts and the legs are
    // read after it: they include every rival such an import stored.
    let Some(target) = categorize::categories_by_slug_on(&mut tx.as_handle(), member_id, now)
        .await?
        .remove(TRANSFER_SLUG)
        .filter(|c| c.kind == CategoryKind::Transfer)
    else {
        return Ok(0);
    };
    // A loan repayment is budgeted as an expense, and peer loans book their own transfer.
    let account_ids: Vec<i64> = accounts::find_visible_by_member(&mut *tx, member_id)
        .await?
        .into_iter()
        .filter(|a| !matches!(a.account_type, AccountType::Loan | AccountType::PeerLoan))
        .map(|a| a.id)
        .collect();
    if account_ids.len() < 2 {
        return Ok(0);
    }
    let gap = Days::new(MAX_DAY_GAP);
    let legs: Vec<Transaction> =
        transactions::find_by_accounts_between(&mut *tx, &account_ids, from - gap, to + gap)
            .await?
            .into_iter()
            .filter(is_candidate)
            .collect();
    let in_window = |leg: &Transaction| leg.date >= from && leg.date <= to;
    let pairs: Vec<(usize, usize)> = unique_pairs(&legs)
        .into_iter()
        .filter(|&(debit, credit)| in_window(&legs[debit]) && in_window(&legs[credit]))
        .filter(|&(debit, credit)| may_pair(&legs[debit], &legs[credit]))
        .collect();
    if pairs.is_empty() {
        return Ok(0);
    }
    let current: Vec<i64> = pairs
        .iter()
        .flat_map(|&(debit, credit)| [legs[debit].category_id, legs[credit].category_id])
        .flatten()
        .collect();
    let already_transfer = transfer_category_ids(&mut *tx, &current).await?;
    let is_filed = |i: usize| {
        legs[i]
            .category_id
            .is_some_and(|id| already_transfer.contains(&id))
    };
    let pairs: Vec<(usize, usize)> = pairs
        .into_iter()
        .filter(|&(debit, credit)| !(is_filed(debit) && is_filed(credit)))
        .collect();
    // A leg the member filed or a sync corrected since it was read may be no transfer any more:
    // both legs wait for a later pass, a recategorization when they are old.
    let ids: Vec<i64> = pairs
        .iter()
        .flat_map(|&(debit, credit)| [legs[debit].id, legs[credit].id])
        .collect();
    let mut automatic = transactions::lock_not_filed_by_hand(&mut *tx, &ids).await?;
    let as_read = |i: usize| {
        automatic
            .get(&legs[i].id)
            .is_some_and(|now| is_same_leg(&legs[i], now))
    };
    let to_file: Vec<usize> = pairs
        .into_iter()
        .filter(|&(debit, credit)| as_read(debit) && as_read(credit))
        .flat_map(|(debit, credit)| [debit, credit])
        .filter(|&i| !is_filed(i))
        .collect();
    let mut changed = 0;
    for i in to_file {
        let Some(mut leg) = automatic.remove(&legs[i].id) else {
            continue;
        };
        leg.category_id = Some(target.id);
        leg.ai_suggested_category_id = None;
        leg.ai_confidence = None;
        transactions::update(&mut *tx, &leg).await?;
        changed += 1;
    }
    Ok(changed)
}

/// Indices of the (debit, credit) pairs in which each leg is the other's only candidate. Every
/// cash leg counts as a candidate, a manual, typed or same-account one included, so it makes a
/// group ambiguous; the pair is then taken only when both legs are pairable and sit on two
/// different accounts.
fn unique_pairs(legs: &[Transaction]) -> Vec<(usize, usize)> {
    let mut credits_by_key: HashMap<(String, Decimal), Vec<usize>> = HashMap::new();
    for (i, leg) in legs.iter().enumerate() {
        if leg.amount > Decimal::ZERO {
            credits_by_key.entry(key(leg)).or_default().push(i);
        }
    }
    let mut candidates_by_debit: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut debit_count_by_credit: HashMap<usize, usize> = HashMap::new();
    for (debit, leg) in legs.iter().enumerate() {
        if leg.amount >= Decimal::ZERO {
            continue;
        }
        let candidates: Vec<usize> = credits_by_key
            .get(&key(leg))
            .into_iter()
            .flatten()
            .copied()
            .filter(|&credit| {
                (leg.date - legs[credit].date).num_days().unsigned_abs() <= MAX_DAY_GAP
            })
            .collect();
        for &credit in &candidates {
            *debit_count_by_credit.entry(credit).or_default() += 1;
        }
        candidates_by_debit.push((debit, candidates));
    }
    candidates_by_debit
        .into_iter()
        .filter_map(|(debit, candidates)| match candidates[..] {
            [credit] => Some((debit, credit)),
            _ => None,
        })
        .filter(|&(debit, credit)| {
            debit_count_by_credit[&credit] == 1
                && is_pairable(&legs[debit])
                && is_pairable(&legs[credit])
                && legs[debit].account_id != legs[credit].account_id
        })
        .collect()
}

/// Upper-cased currency and absolute amount; Decimal equality and hashing ignore the scale, so
/// -100.00 and 100 share a key as with Java's stripTrailingZeros.
fn key(tx: &Transaction) -> (String, Decimal) {
    (tx.native_currency.to_uppercase(), tx.amount.abs())
}

/// Any leg that could be the other side of a transfer. Budget-neutral rows and Trade Republic
/// TRADING rows are left out: their importer already pairs them.
fn is_candidate(tx: &Transaction) -> bool {
    !tx.amount.is_zero()
        && !tx.budget_neutral
        && !tx
            .category
            .as_deref()
            .is_some_and(|c| java_equals_ignore_case(c, TRADING))
}

/// Uncategorised or auto-categorised cash legs. A hand-entered row saved with a category before
/// category_manual existed carries the user's choice all the same; a trade leg is not a transfer.
fn is_pairable(tx: &Transaction) -> bool {
    !(tx.category_manual || (tx.is_manual && tx.category_id.is_some()))
        && matches!(
            tx.tx_type,
            None | Some(TransactionType::Deposit) | Some(TransactionType::Withdrawal)
        )
}

/// Whether a leg still makes the pair it was read for: a new label, for instance, changes nothing.
fn is_same_leg(read: &Transaction, now: &Transaction) -> bool {
    key(now) == key(read)
        && now.amount == read.amount
        && now.date == read.date
        && now.account_id == read.account_id
        && now.category_id == read.category_id
        && is_candidate(now)
        && is_pairable(now)
}

/// String.equalsIgnoreCase: char by char, equal after upper-casing or after lower-casing the
/// upper case (the Kelvin sign matches "k", the dotless i matches "I").
fn java_equals_ignore_case(a: &str, b: &str) -> bool {
    a.chars().count() == b.chars().count()
        && a.chars().zip(b.chars()).all(|(x, y)| {
            x == y
                || x.to_uppercase().eq(y.to_uppercase())
                || x.to_uppercase()
                    .flat_map(char::to_lowercase)
                    .eq(y.to_uppercase().flat_map(char::to_lowercase))
        })
}

/// Which of the categories are of kind TRANSFER, whoever owns them.
pub(crate) async fn transfer_category_ids<'e>(
    db: impl DbExec<'e>,
    ids: &[i64],
) -> sqlx::Result<HashSet<i64>> {
    let found: Vec<i64> = crate::db::query_scalar(
        "SELECT id FROM category WHERE id = ANY($1) AND kind::text = 'TRANSFER'",
    )
    .bind(ids)
    .fetch_all(db)
    .await?;
    Ok(found.into_iter().collect())
}

/// DividendReceiptService.classifyRecent, owned by the dividend track.
#[async_trait]
pub trait DividendClassifier: Send + Sync {
    /// Classifies the member's recent cash credits that match a dividend; returns how many changed.
    async fn classify_recent(
        &self,
        db: &Db,
        member_id: i64,
        today: NaiveDate,
        now: DateTime<Utc>,
    ) -> AppResult<usize>;
}

/// The classifier when the dividend feature is absent: classifies nothing.
pub struct NoDividendClassifier;

#[async_trait]
impl DividendClassifier for NoDividendClassifier {
    async fn classify_recent(
        &self,
        _db: &Db,
        _member_id: i64,
        _today: NaiveDate,
        _now: DateTime<Utc>,
    ) -> AppResult<usize> {
        Ok(0)
    }
}

/// ReceivedDividendClassifier.afterImport: classifies dividends, leaves PayPal copies out of the
/// budget, then pairs transfers, so neither a recognised dividend nor a copy is ever paired; the
/// PayPal pass runs again after, so a PayPal row pairing just took gives its copy back at once.
/// Pairing and the PayPal pass look back LOOKBACK_DAYS, or to the oldest row stored since
/// `import_started` and the other leg it may have before it: a connector may read a year at once.
/// Past LOOKBACK_DAYS, a pair needs a leg this import stored, and a bank row an earlier sync left out
/// of the budget stays out unless pairing takes its PayPal row. That takes the copies the first PayPal
/// pass found: when it fails, only recent legs are paired, and older ones wait for a recategorization.
/// They wait as well when the second one fails, which undoes the pairing.
/// Best effort: a failure, a commit's included, is logged and never reaches the caller.
pub async fn after_import(
    db: &Db,
    classifier: &dyn DividendClassifier,
    member_id: i64,
    import_started: DateTime<Utc>,
    today: NaiveDate,
    now: DateTime<Utc>,
) {
    let recent = today - Days::new(LOOKBACK_DAYS);
    let from = match transactions::oldest_synced_since(db, member_id, import_started).await {
        Ok(oldest) => oldest.map_or(recent, |date| recent.min(date - Days::new(MAX_DAY_GAP))),
        Err(e) => {
            tracing::error!("Import window unknown for member {member_id}: {e}");
            recent
        }
    };
    let is_recent = |t: &Transaction| t.date >= recent;
    let is_new = |t: &Transaction| t.created_at >= import_started;
    if let Err(e) = classifier.classify_recent(db, member_id, today, now).await {
        tracing::error!("Dividend classification failed for member {member_id}: {e}");
    }
    let may_give_back = |t: &Transaction| is_recent(t) || is_new(t);
    let before = super::paypal::leave_paypal_copies_out_of_budget(
        &mut db.pool_handle(),
        member_id,
        from,
        today,
        may_give_back,
    )
    .await
    .inspect_err(|e| {
        tracing::error!("PayPal copy detection failed for member {member_id}: {e}");
    })
    .ok()
    .map(|pass| pass.copies);
    let may_pair = |debit: &Transaction, credit: &Transaction| {
        (is_recent(debit) && is_recent(credit))
            || (before.is_some() && (is_new(debit) || is_new(credit)))
    };
    // A copy that is one no more lost its PayPal row to pairing.
    let was_copy = |t: &Transaction| before.as_ref().is_some_and(|ids| ids.contains(&t.id));
    let may_give_back = |t: &Transaction| may_give_back(t) || was_copy(t);
    if let Err(e) =
        pair_then_give_back(db, member_id, from, today, may_pair, may_give_back, now).await
    {
        tracing::error!("Internal transfer pairing failed for member {member_id}: {e}");
    }
}
