//! RecurringDetectionService: groups the member's recent rows by merchant identity and upserts a
//! series for every regular one, with a confidence score, silent auto-confirmation of a
//! high-confidence fixed amount, price-change tracking and transaction back-links. An IGNORED
//! series is never resurrected and auto-confirmation only promotes a SUGGESTED one.
//!
//! Java computes the ratios and the score in double; they are computed here in Decimal, which
//! agrees except where a value lands within rounding noise of a threshold.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Days, NaiveDate};
use rust_decimal::{Decimal, RoundingStrategy};

use super::recurring::{self, RecurringStatus, Series};
use super::repo;
use crate::AppState;
use crate::db::{AsDbHandle, DbHandle};
use crate::error::AppResult;
use crate::ledger::model::{AccountType, RecurringCadence, Transaction};
use crate::ledger::sync_values::{java_is_blank, java_trim};
use crate::ledger::{accounts, merchants, transfers};

const MIN_OCCURRENCES: usize = 3;
const LOOKBACK_DAYS: u64 = 400;
const RECENT_WINDOW: usize = 4;
/// How far apart the due day typed by hand and the detected one may be.
const TYPED_DUE_DAYS: i64 = 3;
/// How far apart two connections may date the same payment.
const COPY_DAYS: i64 = 3;
const AUTO_CONFIRM_MIN_OCCURRENCES: usize = 3;

fn dec(text: &str) -> Decimal {
    text.parse().expect("a decimal literal")
}

/// Each gap must sit within this fraction of the median gap.
fn interval_tolerance() -> Decimal {
    dec("0.30")
}

fn fixed_tolerance() -> Decimal {
    dec("0.15")
}

fn variable_tolerance() -> Decimal {
    dec("0.40")
}

fn price_change_pct() -> Decimal {
    dec("0.05")
}

fn auto_confirm_confidence() -> Decimal {
    dec("0.80")
}

/// Lower case, trimmed, inner whitespace collapsed.
pub fn normalise(value: Option<&str>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    let lowered = java_trim(value).to_lowercase();
    let mut out = String::with_capacity(lowered.len());
    let mut in_space = false;
    for c in lowered.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r') {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

fn resolved_label(tx: &Transaction) -> Option<String> {
    if let Some(label) = tx.merchant_label.as_deref().filter(|s| !java_is_blank(s)) {
        return Some(java_trim(label).to_owned());
    }
    if let Some(counterparty) = tx.counterparty.as_deref().filter(|s| !java_is_blank(s)) {
        return Some(java_trim(counterparty).to_owned());
    }
    let cleaned = merchants::normalize(None, Some(&tx.description));
    (!java_is_blank(&cleaned)).then_some(cleaned)
}

/// The clean merchant label when present, else the raw counterparty, else the normalized
/// description.
pub fn identity_key(tx: &Transaction) -> String {
    normalise(resolved_label(tx).as_deref())
}

/// The label without the references of a payment known by its description only, else the usual one.
fn payee_label(tx: &Transaction) -> Option<String> {
    if tx.counterparty.as_deref().is_none_or(java_is_blank)
        && let Some(payee) = merchants::order_payee(&tx.description)
    {
        return Some(payee);
    }
    resolved_label(tx)
}

/// Groups by identity in first-seen order, each group by date then id.
pub fn group_by_identity(transactions: Vec<Transaction>) -> Vec<Vec<Transaction>> {
    let mut keys: Vec<String> = Vec::new();
    let mut groups: Vec<Vec<Transaction>> = Vec::new();
    for tx in transactions {
        let key = identity_key(&tx);
        if key.is_empty() {
            continue;
        }
        match keys.iter().position(|k| *k == key) {
            Some(i) => groups[i].push(tx),
            None => {
                keys.push(key);
                groups.push(vec![tx]);
            }
        }
    }
    for group in &mut groups {
        group.sort_by_key(|t| (t.date, t.id));
    }
    groups
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmountClass {
    Fixed,
    Variable,
    Unstable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub cadence: RecurringCadence,
    pub expected_amount: Decimal,
    pub amount_min: Decimal,
    pub amount_max: Decimal,
    pub is_variable: bool,
    pub confidence: Decimal,
    pub occurrences: usize,
    pub auto_confirm: bool,
    pub last_seen: NaiveDate,
    pub next_due: NaiveDate,
    pub label: String,
}

/// A regular series with its payments, oldest first.
type Detected = (Candidate, Vec<Transaction>);

fn clamp01(v: Decimal) -> Decimal {
    v.clamp(Decimal::ZERO, Decimal::ONE)
}

/// RecurringCadence.fromMedianDays: the closest period, if within 25% of it.
pub fn cadence_from_median_days(median: Decimal) -> Option<RecurringCadence> {
    let periods = [
        (RecurringCadence::Weekly, 7),
        (RecurringCadence::Biweekly, 14),
        (RecurringCadence::Monthly, 30),
        (RecurringCadence::Quarterly, 91),
        (RecurringCadence::Yearly, 365),
    ];
    let mut best: Option<(RecurringCadence, Decimal)> = None;
    for (cadence, days) in periods {
        let days = Decimal::from(days);
        let ratio = (median - days).abs() / days;
        if best.is_none_or(|(_, r)| ratio < r) {
            best = Some((cadence, ratio));
        }
    }
    best.filter(|(_, r)| *r <= dec("0.25")).map(|(c, _)| c)
}

fn median_days(gaps: &[i64]) -> Decimal {
    let mut sorted = gaps.to_vec();
    sorted.sort_unstable();
    if sorted.is_empty() {
        return Decimal::ZERO;
    }
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        Decimal::from(sorted[mid])
    } else {
        Decimal::from(sorted[mid - 1] + sorted[mid]) / Decimal::TWO
    }
}

/// medianAmount: BigDecimal's exact divide by two keeps the sum's scale unless it needs one more.
pub fn median_amount(amounts: &[Decimal]) -> Decimal {
    let mut sorted = amounts.to_vec();
    sorted.sort();
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        return sorted[mid];
    }
    let sum = sorted[mid - 1] + sorted[mid];
    let mantissa = sum.mantissa();
    if mantissa % 2 == 0 {
        Decimal::from_i128_with_scale(mantissa / 2, sum.scale())
    } else {
        Decimal::from_i128_with_scale(mantissa * 5, sum.scale() + 1)
    }
}

fn gaps_are_regular(gaps: &[i64], median: Decimal) -> bool {
    let allowed = median * interval_tolerance();
    gaps.iter()
        .all(|g| (Decimal::from(*g) - median).abs() <= allowed)
}

pub fn classify_amounts(amounts: &[Decimal], median: Decimal) -> AmountClass {
    let med = median.abs();
    if med.is_zero() {
        return AmountClass::Unstable;
    }
    let max_rel = amounts
        .iter()
        .map(|a| (a.abs() - med).abs() / med)
        .fold(Decimal::ZERO, Decimal::max);
    if max_rel <= fixed_tolerance() {
        AmountClass::Fixed
    } else if max_rel <= variable_tolerance() {
        AmountClass::Variable
    } else {
        AmountClass::Unstable
    }
}

/// 0.45 regularity + 0.35 amount stability + 0.20 volume, rounded half-up to 3 decimals.
pub fn confidence(
    gaps: &[i64],
    median_gap: Decimal,
    recent: &[Decimal],
    median_amount: Decimal,
    occurrences: usize,
) -> Decimal {
    let mean_rel_gap = if gaps.is_empty() {
        Decimal::ZERO
    } else {
        gaps.iter()
            .map(|g| (Decimal::from(*g) - median_gap).abs() / median_gap)
            .sum::<Decimal>()
            / Decimal::from(gaps.len())
    };
    let regularity = clamp01(Decimal::ONE - mean_rel_gap / interval_tolerance());
    let med = median_amount.abs();
    let max_rel_amount = if med.is_zero() {
        Decimal::ONE
    } else {
        recent
            .iter()
            .map(|a| (a.abs() - med).abs() / med)
            .fold(Decimal::ZERO, Decimal::max)
    };
    let stability = clamp01(Decimal::ONE - max_rel_amount / variable_tolerance());
    let extra = Decimal::from(i64::try_from(occurrences).unwrap_or(i64::MAX) - 3);
    let volume = dec("0.4") + dec("0.6") * clamp01(extra / Decimal::from(3));
    let score = dec("0.45") * regularity + dec("0.35") * stability + dec("0.20") * volume;
    let mut rounded = score.round_dp_with_strategy(3, RoundingStrategy::MidpointAwayFromZero);
    rounded.rescale(3);
    rounded
}

fn clean_label(tx: &Transaction) -> String {
    resolved_label(tx).unwrap_or_default()
}

/// A step above 5% (and at least a cent) is a price change.
pub fn is_price_change(previous: Option<Decimal>, current: Decimal) -> bool {
    let Some(previous) = previous.filter(|p| !p.is_zero()) else {
        return false;
    };
    let diff = (current - previous).abs();
    if diff < dec("0.01") {
        return false;
    }
    diff / previous.abs() > price_change_pct()
}

/// Whether the group forms a regular series (fixed or variable amount).
pub fn analyse(txs: &[Transaction]) -> Option<Candidate> {
    if txs.len() < MIN_OCCURRENCES {
        return None;
    }
    let gaps: Vec<i64> = txs
        .windows(2)
        .map(|w| (w[1].date - w[0].date).num_days())
        .collect();
    let median_gap = median_days(&gaps);
    if median_gap <= Decimal::ZERO || !gaps_are_regular(&gaps, median_gap) {
        return None;
    }
    let cadence = cadence_from_median_days(median_gap)?;
    let amounts: Vec<Decimal> = txs.iter().map(|t| t.amount).collect();
    let recent = &amounts[amounts.len().saturating_sub(RECENT_WINDOW)..];
    let expected = median_amount(recent);
    let class = classify_amounts(recent, expected);
    if class == AmountClass::Unstable {
        return None;
    }
    let variable = class == AmountClass::Variable;
    // Stream.min/max keep the first of equal values, as the scale of a tie matters on output.
    let min = amounts
        .iter()
        .copied()
        .reduce(|a, b| if b < a { b } else { a })
        .unwrap_or(expected);
    let max = amounts
        .iter()
        .copied()
        .reduce(|a, b| if b > a { b } else { a })
        .unwrap_or(expected);
    let confidence = confidence(&gaps, median_gap, recent, expected, txs.len());
    let auto_confirm = !variable
        && txs.len() >= AUTO_CONFIRM_MIN_OCCURRENCES
        && confidence >= auto_confirm_confidence();
    let last = txs.last()?;
    Some(Candidate {
        cadence,
        expected_amount: expected,
        amount_min: min,
        amount_max: max,
        is_variable: variable,
        confidence,
        occurrences: txs.len(),
        auto_confirm,
        last_seen: last.date,
        next_due: recurring::next(cadence, last.date),
        label: clean_label(last),
    })
}

/// The rows of a transfer category, and those without a category whose other leg is in another
/// account: a first import is detected before its transfers are categorised. That leg has no category
/// either, or a transfer one when the money comes in, since a false income costs more than a missed
/// bill. A loan's side of a repayment is no other leg, as when transfers are paired.
fn internal_transfers(
    transactions: &[Transaction],
    categories: &HashSet<i64>,
    loans: &HashSet<i64>,
) -> HashSet<i64> {
    let mut legs: HashMap<Decimal, Vec<&Transaction>> = HashMap::new();
    for t in transactions {
        let candidate = t.category_id.is_none_or(|id| categories.contains(&id));
        if candidate && !loans.contains(&t.account_id) {
            legs.entry(t.amount).or_default().push(t);
        }
    }
    let has_other_leg = |t: &Transaction| {
        legs.get(&-t.amount).is_some_and(|legs| {
            legs.iter().any(|leg| {
                leg.account_id != t.account_id
                    && (leg.category_id.is_none() || t.amount.is_sign_positive())
                    && (leg.date - t.date).num_days().unsigned_abs() <= transfers::MAX_DAY_GAP
            })
        })
    };
    transactions
        .iter()
        .filter(|t| match t.category_id {
            Some(id) => categories.contains(&id),
            None => has_other_leg(t),
        })
        .map(|t| t.id)
        .collect()
}

/// The regular series among the transactions. Identities that differ only by their references are one
/// series when their payments in one direction, taken together, are regular, unless two of them are
/// regular alone, or one at another cadence, or they already belong to two series. Those are contracts
/// with one payee, and each identity stands for itself. Internal transfers are not joined: both legs
/// bear the member's name, and one would be an income. A series that joins an identity regular alone
/// keeps the label of that one. Identities regular alone come first, then the income.
fn candidates(
    transactions: Vec<Transaction>,
    transfers: &HashSet<i64>,
) -> Vec<(Candidate, Vec<Transaction>)> {
    let is_transfer = |t: &Transaction| transfers.contains(&t.id);
    let mut payees: Vec<(_, Vec<Vec<Transaction>>)> = Vec::new();
    for group in group_by_identity(transactions) {
        let Some(latest) = group.last() else { continue };
        let payee = (
            latest.amount.is_sign_negative(),
            normalise(payee_label(latest).as_deref()),
        );
        match payees.iter_mut().find(|(key, _)| *key == payee) {
            Some((_, groups)) => groups.push(group),
            None => payees.push((payee, vec![group])),
        }
    }
    let mut found = Vec::new();
    let mut joined = Vec::new();
    for ((expense, _), groups) in payees {
        let merged = (groups.len() > 1).then(|| {
            let mut all = groups.concat();
            all.sort_by_key(|t| (t.date, t.id));
            all
        });
        // The latest payment decides for the payee: older transfers may show no other leg.
        let merged = merged.filter(|all| !all.last().is_some_and(is_transfer));
        let merged = merged.map(|mut all| {
            all.retain(|t| !is_transfer(t));
            all
        });
        let alone: Vec<(Candidate, Vec<Transaction>)> = groups
            .into_iter()
            .filter_map(|group| analyse(&group).map(|candidate| (candidate, group)))
            .collect();
        let one_contract = |all: &Vec<Transaction>| {
            let series: HashSet<i64> = all.iter().filter_map(|t| t.recurring_series_id).collect();
            alone.len() < 2
                && series.len() < 2
                && !alone.iter().any(|(_, group)| group.iter().any(is_transfer))
                && all.iter().all(|t| t.amount.is_sign_negative() == expense)
        };
        let together = merged.filter(one_contract).and_then(|all| {
            let mut candidate = analyse(&all)?;
            // An odd payment under an older reference does not take back what this one had earned.
            candidate.auto_confirm |= alone.first().is_some_and(|(c, _)| c.auto_confirm);
            candidate.label = match alone.first() {
                Some((c, _)) => c.label.clone(),
                None => all.last().and_then(payee_label)?,
            };
            alone
                .iter()
                .all(|(c, _)| c.cadence == candidate.cadence)
                .then_some((candidate, all))
        });
        match together {
            Some(one) => joined.push(one),
            None => found.extend(alone),
        }
    }
    joined.sort_by_key(|(c, _): &(Candidate, _)| c.expected_amount.is_sign_negative());
    found.extend(joined);
    found.retain(|(c, _)| !java_is_blank(&c.label));
    found
}

/// Scans the last 400 days and upserts the detected series; returns how many were written.
pub async fn detect(state: &AppState, member_id: i64, today: NaiveDate) -> AppResult<i32> {
    let from = today
        .checked_sub_days(Days::new(LOOKBACK_DAYS))
        .unwrap_or(NaiveDate::MIN);
    let transactions = repo::member_between(&state.db, member_id, from, today).await?;
    // A series keeps its amount in euros: a payment without a rate waits for a later run.
    let booked: Vec<(i64, Option<i64>)> = transactions
        .iter()
        .map(|t| (t.id, t.recurring_series_id))
        .collect();
    let transactions = repo::known_in_eur(&*state.ledger.prices, today, transactions).await;
    let known: HashSet<i64> = transactions.iter().map(|t| t.id).collect();
    let left_out_of: HashSet<i64> = booked
        .into_iter()
        .filter(|(id, _)| !known.contains(id))
        .filter_map(|(_, series)| series)
        .collect();
    let categories: Vec<i64> = transactions.iter().filter_map(|t| t.category_id).collect();
    let categories = transfers::transfer_category_ids(&state.db, &categories).await?;
    let loans: HashSet<i64> = accounts::find_visible_by_member(&state.db, member_id)
        .await?
        .into_iter()
        .filter(|a| matches!(a.account_type, AccountType::Loan | AccountType::PeerLoan))
        .map(|a| a.id)
        .collect();
    let transfers = internal_transfers(&transactions, &categories, &loans);
    // The grouping and the analysis are CPU only: done before the write transaction, so
    // SQLite's writer is held for the writes alone.
    let mut copies = unlinked_copies(&transactions);
    let candidates = candidates(transactions, &transfers);
    for t in candidates.iter().flat_map(|(_, group)| group) {
        copies.remove(&t.id);
    }
    if candidates.is_empty() && copies.is_empty() {
        return Ok(0);
    }
    let mut upserted = 0;
    let mut conn = state.db.begin().await?;
    let mut series = recurring::lock_by_label(&mut conn.as_handle(), member_id).await?;
    let mut labels: HashSet<String> = series.keys().cloned().collect();
    let stored: HashSet<i64> = series.values().map(|s| s.id).collect();
    let existing = assign(&mut series, &candidates, today);
    // One label is one series: a second candidate cannot start another under the same name.
    let detected: Vec<_> = candidates
        .iter()
        .zip(existing)
        .filter(|((c, _), existing)| {
            existing.is_some() || labels.insert(recurring::label_key(&c.label))
        })
        .collect();
    let held = held_back(&series, &detected, today);
    for (i, ((candidate, group), existing)) in detected.into_iter().enumerate() {
        // The payment left out may be the last one the series had: it is still paid.
        if existing.as_ref().is_some_and(|s| {
            left_out_of.contains(&s.id) && s.last_seen_date > Some(candidate.last_seen)
        }) {
            continue;
        }
        // What the member typed already counts this payment: they decide which one to keep.
        let suggested = existing
            .as_ref()
            .is_none_or(|s| s.status == RecurringStatus::Suggested);
        let auto_confirm = suggested && candidate.auto_confirm && !held.contains(&i);
        if upsert(
            state,
            &mut conn.as_handle(),
            existing,
            member_id,
            candidate,
            group,
            auto_confirm,
        )
        .await?
        {
            upserted += 1;
        }
    }
    // The member may have deleted a series since its payments were read.
    for (row, series) in copies.into_iter().filter(|(_, s)| stored.contains(s)) {
        link(&mut conn.as_handle(), series, &[row]).await?;
    }
    conn.commit().await?;
    Ok(upserted)
}

/// Detects again around an account leaving the budget: before, so that the payments of another copy
/// join their series, and after, since what is left may be regular on its own now. A failure is
/// logged: it must not keep the member from hiding or deleting the account.
pub async fn refresh(state: &AppState, member_id: i64) {
    if let Err(e) = detect(state, member_id, state.clock.today()).await {
        tracing::warn!("Recurring detection skipped for member {member_id}: {e}");
    }
}

/// A second connection doubles each payment, so the payee is no longer regular. The copies of the
/// payments of a series belong to it too, and keep it when the first account is hidden: the series of
/// each copy, by row. A copy is in another account, with the same amount within [`COPY_DAYS`], under
/// the same identity, or else for the same payee, since a reference may change with each payment.
/// When the payments it may copy belong to several series, it joins none.
fn unlinked_copies(transactions: &[Transaction]) -> BTreeMap<i64, i64> {
    let mut linked: HashMap<Decimal, Vec<(&Transaction, i64)>> = HashMap::new();
    for t in transactions {
        if let Some(series) = t.recurring_series_id {
            linked.entry(t.amount).or_default().push((t, series));
        }
    }
    let copied = |t: &Transaction, name: &dyn Fn(&Transaction) -> String| {
        let key = name(t);
        linked
            .get(&t.amount)
            .into_iter()
            .flatten()
            .filter(|(l, _)| {
                !key.is_empty()
                    && l.account_id != t.account_id
                    && (l.date - t.date).num_days().abs() <= COPY_DAYS
                    && name(l) == key
            })
            .map(|(_, series)| *series)
            .collect::<HashSet<i64>>()
    };
    transactions
        .iter()
        .filter(|t| t.recurring_series_id.is_none())
        .filter_map(|t| {
            let mut series = copied(t, &identity_key);
            if series.is_empty() {
                series = copied(t, &|t| normalise(payee_label(t).as_deref()));
            }
            match Vec::from_iter(series)[..] {
                [one] => Some((t.id, one)),
                _ => None,
            }
        })
        .collect()
}

/// The series each candidate continues; one series goes to one candidate at most. In order: the one
/// with its label its payments are linked to, the one they are linked to, the one with its label and
/// direction, and the one with its label in the other direction, when it was typed by hand with the
/// wrong sign or has ended. The links come before the label because the label may be another payee's:
/// the member can rename a series, and both directions of one payee share a name. Payments that ended
/// still give way to a payee with that label, which could not be listed otherwise.
fn assign(
    series: &mut HashMap<String, Series>,
    candidates: &[(Candidate, Vec<Transaction>)],
    today: NaiveDate,
) -> Vec<Option<Series>> {
    type Take<'a> =
        &'a dyn Fn(&mut HashMap<String, Series>, &Candidate, &[Transaction]) -> Option<Series>;
    let labels: HashSet<String> = candidates
        .iter()
        .map(|(c, _)| recurring::label_key(&c.label))
        .collect();
    let ended = |c: &Candidate| recurring::is_stale(Some(c.next_due), Some(today), c.cadence);
    let rules: [Take; 4] = [
        &|series, c, group| {
            labelled(series, c, |s| {
                group.iter().any(|t| t.recurring_series_id == Some(s.id))
            })
        },
        &|series, c, group| continued(series, group, |label| !(ended(c) && labels.contains(label))),
        &|series, c, _| labelled(series, c, |s| same_direction(s, c)),
        &|series, c, _| {
            labelled(series, c, |s| {
                // An amount typed from memory is near, not exact.
                let gap = (s.expected_amount.abs() - c.expected_amount.abs()).abs();
                let wrong_sign = gap <= s.expected_amount.abs() * variable_tolerance();
                // Only a detected series ends: the due date of a typed one never moves.
                let ended = s.status != RecurringStatus::Ignored
                    && recurring::is_stale(s.next_due_date, Some(today), s.cadence);
                if s.confidence.is_none() {
                    wrong_sign
                } else {
                    ended
                }
            })
        },
    ];
    let mut existing = vec![None; candidates.len()];
    for take in rules {
        for (slot, (c, group)) in existing.iter_mut().zip(candidates) {
            if slot.is_none() {
                *slot = take(series, c, group);
            }
        }
    }
    existing
}

/// Takes the series with the candidate's label when it fits.
fn labelled(
    series: &mut HashMap<String, Series>,
    c: &Candidate,
    fits: impl Fn(&Series) -> bool,
) -> Option<Series> {
    let key = recurring::label_key(&c.label);
    if fits(series.get(&key)?) {
        series.remove(&key)
    } else {
        None
    }
}

fn same_direction(s: &Series, c: &Candidate) -> bool {
    s.expected_amount.is_sign_negative() == c.expected_amount.is_sign_negative()
}

/// The detected payments that a series typed by hand under another name already counts, by index.
/// Each typed series holds back one: the payment it already does, else the one of the payee it was
/// typed for, else the closest amount. On a tie, the last one: the payments whose references change
/// come after the others, and those are the ones the member had to type. A payment ignored after the
/// series was typed still counts as held back, since the member kept the typed one instead. One
/// ignored before says nothing about it.
fn held_back(
    series: &HashMap<String, Series>,
    detected: &[(&Detected, Option<Series>)],
    today: NaiveDate,
) -> HashSet<usize> {
    let mut claims = Vec::new();
    for (i, ((c, group), existing)) in detected.iter().enumerate() {
        if !c.auto_confirm {
            continue;
        }
        for s in series.values().filter(|s| typed_alike(s, c, group, today)) {
            let already = match existing {
                None => false,
                Some(e) if e.status == RecurringStatus::Suggested => true,
                Some(e) if e.status == RecurringStatus::Ignored && e.id > s.id => true,
                Some(_) => continue,
            };
            let gap = (s.expected_amount - c.expected_amount).abs();
            claims.push((!already, s.counterparty.is_none(), gap, s.id, Reverse(i)));
        }
    }
    claims.sort_unstable();
    let mut taken = HashSet::new();
    let mut held = HashSet::new();
    for (.., typed, Reverse(i)) in claims {
        if !held.contains(&i) && taken.insert(typed) {
            held.insert(i);
        }
    }
    held
}

/// Never detected, not for another counterparty, same direction, cadence and amount, due the same
/// day give or take [`TYPED_DUE_DAYS`] when the member typed one, and both still going on. One recent
/// payment on that day is enough: a salary comes early before a holiday, and the member may type the
/// usual day as well as the last one. Another bill paid once near that day waits a little longer.
fn typed_alike(s: &Series, c: &Candidate, group: &[Transaction], today: NaiveDate) -> bool {
    let stale = |due: NaiveDate| recurring::is_stale(Some(due), Some(today), c.cadence);
    let same_day = |typed: NaiveDate| {
        group.iter().rev().take(RECENT_WINDOW).any(|t| {
            let due = recurring::next(c.cadence, t.date);
            let (mut early, late) = (typed.min(due), typed.max(due));
            while (late - early).num_days() > TYPED_DUE_DAYS {
                early = recurring::next(c.cadence, early);
            }
            (early - late).num_days() <= TYPED_DUE_DAYS
        })
    };
    let same_payee = |typed: &String| {
        let key = |name: &str| merchants::match_key(&merchants::normalize(Some(name), None));
        let (typed, found) = (key(typed), key(&c.label));
        found.contains(&typed) || typed.contains(&found)
    };
    s.confidence.is_none()
        && s.status == RecurringStatus::Confirmed
        && s.cadence == c.cadence
        && same_direction(s, c)
        && !is_price_change(Some(s.expected_amount), c.expected_amount)
        && s.counterparty.as_ref().is_none_or(same_payee)
        && !stale(c.next_due)
        && s.next_due_date
            .is_none_or(|due| !stale(due) && same_day(due))
}

/// Takes the series the group's payments already belong to, when it bears another label: the member
/// renamed it, or the bank started or stopped changing the reference. The latest linked payment
/// decides.
fn continued(
    series: &mut HashMap<String, Series>,
    group: &[Transaction],
    fits: impl Fn(&str) -> bool,
) -> Option<Series> {
    let label = group
        .iter()
        .rev()
        .filter_map(|t| t.recurring_series_id)
        .find_map(|id| series.iter().find(|(_, s)| s.id == id))
        .map(|(label, _)| label.clone())
        .filter(|label| fits(label))?;
    series.remove(&label)
}

async fn upsert(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    existing: Option<Series>,
    member_id: i64,
    c: &Candidate,
    group: &[Transaction],
    auto_confirm: bool,
) -> AppResult<bool> {
    // A payment the series does not know. One the bank books on another day, or that a second
    // connection also brings, is linked to it already.
    let brings_new = |series: &Series| {
        let is_new = |t: &Transaction| {
            t.recurring_series_id != Some(series.id) && Some(t.date) > series.last_seen_date
        };
        group.iter().any(is_new)
    };
    if let Some(ignored) = existing
        .as_ref()
        .filter(|s| s.status == RecurringStatus::Ignored)
    {
        // Linked, the payment is no longer new once the member follows the series again: what they
        // had typed ends here, or it would stand until the one after.
        if ignored.edited && brings_new(ignored) {
            recurring::end_edit(&mut *conn, ignored.id).await?;
        }
        link(conn, ignored.id, &unlinked(group, ignored.id)).await?;
        return Ok(false);
    }
    let mut series = existing.unwrap_or_else(|| Series {
        id: 0,
        label: c.label.clone(),
        counterparty: None,
        expected_amount: c.expected_amount,
        cadence: c.cadence,
        status: RecurringStatus::Suggested,
        next_due_date: None,
        last_seen_date: None,
        category_id: None,
        category_name: None,
        category_color: None,
        category_icon: None,
        confidence: None,
        amount_min: None,
        amount_max: None,
        is_variable: false,
        previous_amount: None,
        price_changed_at: None,
        auto_confirmed: false,
        edited: false,
        amount_typed: false,
    });
    // Every sync runs the detection: what the member typed stays until there is a new payment.
    if !series.edited || brings_new(&series) {
        observe(&mut series, c, group);
    }
    if auto_confirm {
        series.status = RecurringStatus::Confirmed;
        series.auto_confirmed = true;
    }
    let id = recurring::save(&mut *conn, member_id, &series, state.clock.now()).await?;
    link(conn, id, &unlinked(group, id)).await?;
    Ok(true)
}

/// Brings the series up to date with its payments.
fn observe(series: &mut Series, c: &Candidate, group: &[Transaction]) {
    let latest = group.last().expect("a detected group is never empty");
    series.counterparty.clone_from(&latest.counterparty);
    if !typed_and_paid(series, c, latest.amount) {
        // From an amount the member typed, it is no change of what the payee asks.
        if !series.amount_typed && is_price_change(Some(series.expected_amount), c.expected_amount)
        {
            series.previous_amount = Some(series.expected_amount);
            series.price_changed_at = Some(c.last_seen);
        }
        series.expected_amount = c.expected_amount;
        series.amount_typed = false;
    }
    series.edited = false;
    series.amount_min = Some(c.amount_min);
    series.amount_max = Some(c.amount_max);
    series.is_variable = c.is_variable;
    series.confidence = Some(c.confidence);
    series.cadence = c.cadence;
    series.last_seen_date = Some(c.last_seen);
    series.next_due_date = Some(c.next_due);
}

/// The detected amount is a median, which a new price moves only once paid several times. A member
/// who typed that price beforehand is right from its first payment on, as long as the last payment
/// is nearer to the typed amount than to the median.
fn typed_and_paid(series: &Series, c: &Candidate, latest: Decimal) -> bool {
    let gap = |amount: Decimal| (latest - amount).abs();
    series.amount_typed
        && !is_price_change(Some(series.expected_amount), latest)
        && gap(series.expected_amount) < gap(c.expected_amount)
}

/// The rows of the group that are not linked to the series yet.
fn unlinked(group: &[Transaction], series: i64) -> Vec<i64> {
    group
        .iter()
        .filter(|t| t.recurring_series_id != Some(series))
        .map(|t| t.id)
        .collect()
}

async fn link(conn: &mut DbHandle<'_>, series: i64, rows: &[i64]) -> AppResult<()> {
    if !rows.is_empty() {
        crate::db::query("UPDATE \"transaction\" SET recurring_series_id = $1 WHERE id = ANY($2)")
            .bind(series)
            .bind(rows)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_amount_divides_like_big_decimal() {
        assert_eq!(
            median_amount(&[dec("-9.99"), dec("-10.00")]).to_string(),
            "-9.995"
        );
        assert_eq!(
            median_amount(&[dec("-10.00"), dec("-12.00")]).to_string(),
            "-11.00"
        );
        assert_eq!(
            median_amount(&[dec("1"), dec("2"), dec("9")]).to_string(),
            "2"
        );
    }

    #[test]
    fn normalise_collapses_case_and_whitespace() {
        assert_eq!(normalise(Some("  NETFLIX   EU \t")), "netflix eu");
        assert_eq!(normalise(None), "");
    }

    #[test]
    fn price_change_needs_more_than_five_percent_and_a_cent() {
        assert!(is_price_change(Some(dec("-10.00")), dec("-11.00")));
        assert!(!is_price_change(Some(dec("-10.00")), dec("-10.40")));
        assert!(!is_price_change(Some(dec("0.10")), dec("0.105")));
        assert!(!is_price_change(None, dec("-11.00")));
        assert!(!is_price_change(Some(Decimal::ZERO), dec("-11.00")));
    }

    #[test]
    fn cadence_matches_the_closest_period_within_a_quarter() {
        assert_eq!(
            cadence_from_median_days(dec("31")),
            Some(RecurringCadence::Monthly)
        );
        assert_eq!(
            cadence_from_median_days(dec("7")),
            Some(RecurringCadence::Weekly)
        );
        assert_eq!(cadence_from_median_days(dec("200")), None);
    }

    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a date literal")
    }

    fn make_tx(
        id: i64,
        date: &str,
        description: &str,
        counterparty: Option<&str>,
        merchant_label: Option<&str>,
    ) -> Transaction {
        Transaction {
            id,
            account_id: 1,
            date: day(date),
            description: description.to_owned(),
            amount: dec("-19.99"),
            kind: None,
            category: None,
            category_id: None,
            category_manual: false,
            counterparty: counterparty.map(str::to_owned),
            merchant_label: merchant_label.map(str::to_owned),
            merchant_brand_id: None,
            ai_suggested_category_id: None,
            ai_confidence: None,
            external_id: None,
            recurring_series_id: None,
            native_currency: "EUR".to_owned(),
            created_at: chrono::DateTime::<chrono::Utc>::default(),
            is_manual: false,
            budget_neutral: false,
            external_transaction_id: None,
            tx_type: None,
            ticker: None,
            name: None,
            quantity: None,
            price_per_unit: None,
            fees: None,
        }
    }

    #[test]
    fn identity_and_label_fall_back_to_normalized_description_without_merchant_or_counterparty() {
        let sepa = make_tx(
            1,
            "2026-02-01",
            "  PRLV SEPA FREE MOBILE 01/02/2026 987654  ",
            None,
            None,
        );
        assert_eq!(identity_key(&sepa), "free mobile");
        assert_eq!(clean_label(&sepa), "Free Mobile");

        let card = make_tx(
            2,
            "2026-01-05",
            "CB NETFLIX.COM 05/01/2026 123456******7",
            Some("\t "),
            Some("   "),
        );
        assert_eq!(identity_key(&card), "netflix.com");
        assert_eq!(clean_label(&card), "Netflix.com");

        let blank = make_tx(3, "2026-01-05", "   \t  ", None, None);
        assert_eq!(identity_key(&blank), "");
        assert_eq!(clean_label(&blank), "");
    }

    #[test]
    fn identity_key_precedence_keeps_merchant_label_then_counterparty_before_description() {
        let with_label = make_tx(
            1,
            "2026-01-05",
            "PRLV SEPA OTHER 05/01/2026 1001",
            Some("SPOTIFY AB"),
            Some("  Spotify  "),
        );
        assert_eq!(identity_key(&with_label), "spotify");
        assert_eq!(clean_label(&with_label), "Spotify");

        let with_counterparty = make_tx(
            2,
            "2026-01-05",
            "PRLV SEPA OTHER 05/01/2026 1002",
            Some("  EDF   SA "),
            Some("   "),
        );
        assert_eq!(identity_key(&with_counterparty), "edf sa");
        assert_eq!(clean_label(&with_counterparty), "EDF   SA");

        let from_description = make_tx(
            3,
            "2026-01-05",
            "PRLV SEPA NAVIGO 05/10/2025 1001",
            Some("   "),
            None,
        );
        assert_eq!(identity_key(&from_description), "navigo");
        assert_eq!(clean_label(&from_description), "Navigo");
    }

    #[test]
    fn group_by_identity_merges_unenriched_descriptions_with_varying_dates_and_enriched_rows() {
        let txs = vec![
            make_tx(
                3,
                "2025-12-05",
                "PRLV SEPA NAVIGO 05/12/2025 1003",
                None,
                None,
            ),
            make_tx(
                1,
                "2025-10-05",
                "PRLV SEPA NAVIGO 05/10/2025 1001",
                None,
                None,
            ),
            make_tx(
                4,
                "2026-01-05",
                "NAVIGO PASS JANVIER",
                Some("IDF MOBILITES"),
                Some("Navigo"),
            ),
            make_tx(
                2,
                "2025-11-05",
                "PRLV SEPA NAVIGO 05/11/2025 1002",
                None,
                None,
            ),
        ];

        let groups = group_by_identity(txs);
        assert_eq!(groups.len(), 1);
        let ids: Vec<i64> = groups[0].iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![1, 2, 3, 4]);

        let candidate = analyse(&groups[0]).expect("expected recurring candidate");
        assert_eq!(candidate.label, "Navigo");
        assert_eq!(candidate.cadence, RecurringCadence::Monthly);
        assert_eq!(candidate.occurrences, 4);
        assert!(candidate.auto_confirm);
    }

    #[test]
    fn group_by_identity_skips_blank_descriptions_and_keeps_opaque_dated_rows_separate() {
        let opaque_oct = make_tx(3, "2025-10-05", "CB 05/10/2025 123456******7", None, None);
        assert_eq!(identity_key(&opaque_oct), "cb 05/10/2025 123456******7");
        assert_eq!(clean_label(&opaque_oct), "Cb 05/10/2025 123456******7");

        let txs = vec![
            make_tx(1, "2025-10-05", "", None, None),
            make_tx(2, "2025-11-05", "   \t  ", Some(" "), Some("")),
            opaque_oct,
            make_tx(4, "2025-11-05", "CB 05/11/2025 123456******7", None, None),
            make_tx(5, "2025-12-05", "CB 05/12/2025 123456******7", None, None),
        ];

        let groups = group_by_identity(txs);
        assert_eq!(groups.len(), 3);
        assert!(groups.iter().all(|g| g.len() == 1));
        assert!(groups.iter().all(|g| analyse(g).is_none()));
    }
}
