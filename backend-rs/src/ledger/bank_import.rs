//! BankTransactionImportService without the connector fetch: the deduplicating insert of bank
//! transactions shared by Enable Banking (importFor, EUR rows only) and SimpleFIN
//! (importProvided, native currency kept). It edits no existing row, so a manual category survives
//! every re-sync; only the day of a row stored without one is filled in ([`NO_DATE`]).

use std::collections::{HashMap, HashSet, VecDeque};

use chrono::{DateTime, Days, NaiveDate, NaiveTime, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::categorize::{self, CategorizationContext};
use super::decimal::{HALF_UP, set_scale};
use super::model::{Account, NewTransaction};
use super::sidecar_import::is_sidecar_key;
use super::sync_values::{java_is_blank, java_trim};
use super::transactions;
use crate::db::{AsDbHandle, DbExec, DbHandle};

pub const DEFAULT_INITIAL_HISTORY_DAYS: u64 = 90;
pub const OVERLAP_DAYS: u64 = 7;
/// What a bank sends for a day it leaves out: Crédit Agricole books entries on it through Enable
/// Banking (#1233). No entry a bank still lists is that old, so it is never read as a day.
pub const NO_DATE: NaiveDate = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap();
/// How far after a row was stored its entry's day can be: a bank lists an entry booked today with a
/// value date a few days ahead.
const VALUE_DATE_LEAD_DAYS: u64 = 3;
const DEFAULT_CURRENCY: &str = "EUR";
const FINGERPRINT_PREFIX: &str = "fp:";
const HASHED_ID_PREFIX: &str = "id:";
const EXTERNAL_TRANSACTION_ID_LIMIT: usize = 128;
const TEXT_LIMIT: usize = 255;
const AMOUNT_SCALE: u32 = 8;
const CATEGORY_MAX: usize = 100;

/// BankConnectorPort.TransactionData: one transaction as the bank reports it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionData {
    pub external_id: Option<String>,
    pub date: Option<NaiveDate>,
    pub description: Option<String>,
    pub counterparty: Option<String>,
    pub amount: Option<Decimal>,
    pub currency: Option<String>,
    pub category: Option<String>,
}

/// The first day to fetch: the newest synced row minus an overlap, or the initial history for
/// an account without one, when the newest row is dated in the future (a value-dated entry must
/// not stall the import), or while a row stored on [`NO_DATE`] may still be in the bank's answer:
/// only that answer tells its day (see [`date_undated`]).
pub async fn window_start(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    today: NaiveDate,
    initial_history_days: u64,
) -> sqlx::Result<NaiveDate> {
    let initial = minus_days(today, initial_history_days);
    let latest = transactions::latest_synced_date(&mut *conn, account_id).await?;
    let Some(latest) = latest.filter(|day| *day > NO_DATE) else {
        return Ok(initial);
    };
    // An entry happened before its row was stored, so an older row's is out of reach by now.
    let reachable = initial.and_time(NaiveTime::MIN).and_utc();
    if transactions::has_synced_on(conn, account_id, NO_DATE, reachable).await? {
        return Ok(initial);
    }
    let incremental = minus_days(latest, OVERLAP_DAYS);
    Ok(if incremental > today {
        initial
    } else {
        incremental
    })
}

/// sharedHistoryStart: how far back a first sync reaches.
pub fn shared_history_start(today: NaiveDate, initial_history_days: u64) -> NaiveDate {
    minus_days(today, initial_history_days)
}

fn minus_days(date: NaiveDate, days: u64) -> NaiveDate {
    date.checked_sub_days(Days::new(days))
        .unwrap_or(NaiveDate::MIN)
}

/// importFor after the fetch: keeps the EUR rows only (the budget ledger is EUR-only) and
/// inserts the ones not stored yet. window_start is the date the rows were fetched from.
pub async fn import_fetched(
    conn: &mut DbHandle<'_>,
    account: &Account,
    window_start: NaiveDate,
    fetched: &[TransactionData],
    now: DateTime<Utc>,
    ctx: &CategorizationContext,
) -> sqlx::Result<usize> {
    if account.external_account_id.is_none() || fetched.is_empty() {
        return Ok(0);
    }
    let eur_only: Vec<TransactionData> = fetched
        .iter()
        .filter(|d| java_trim(currency_of(d, account)).eq_ignore_ascii_case(DEFAULT_CURRENCY))
        .cloned()
        .collect();
    let mut to_insert = select_new(&mut *conn, account, window_start, &eur_only).await?;
    date_undated(conn, account.id, &mut to_insert).await?;
    save_all(
        &mut conn.as_handle(),
        account,
        &mut to_insert,
        fetched.len(),
        window_start,
        now,
        ctx,
    )
    .await
}

/// Gives the rows an earlier version stored on [`NO_DATE`] the day their entry has now, and takes
/// that entry out of `to_insert`: inserted beside them, it would count twice. The row keeps its id,
/// so the member's category stays on it. One for one, as [`select_new`] matches: by stable bank id,
/// amount and description, since a bank can reuse an id, then by content for a row stored without a
/// stable id, never a later movement that reads the same ([`VALUE_DATE_LEAD_DAYS`]). A row whose
/// entry the bank no longer lists stays where it is, since nothing says when it happened.
async fn date_undated(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    to_insert: &mut Vec<NewTransaction>,
) -> sqlx::Result<()> {
    if to_insert.is_empty() {
        return Ok(());
    }
    let mut undated = transactions::synced_on(&mut *conn, account_id, NO_DATE).await?;
    let mut dated = 0;
    for by_id in [true, false] {
        let mut left = Vec::new();
        for stored in undated {
            let ids = stable_ids(&stored);
            let latest_day = stored.created_at.date_naive() + Days::new(VALUE_DATE_LEAD_DAYS);
            let amount = normalize_amount(stored.amount);
            let text = content_fingerprint(NO_DATE, amount, Some(&stored.description)).description;
            let entry = to_insert.iter().position(|row| {
                let key = row
                    .external_transaction_id
                    .as_deref()
                    .filter(|key| is_bank_stable_key(key));
                let incoming =
                    content_fingerprint(NO_DATE, amount, Some(&row.description)).description;
                row.amount == amount
                    && if by_id {
                        key.is_some_and(|key| ids.contains(key))
                            && (incoming == text || re_describes(&text, &incoming))
                    } else {
                        ids.is_empty() && incoming == text && row.date <= latest_day
                    }
            });
            let Some(entry) = entry else {
                left.push(stored);
                continue;
            };
            let row = to_insert.remove(entry);
            let key = row.external_transaction_id.as_deref();
            transactions::set_synced_date(&mut *conn, stored.id, row.date, key).await?;
            dated += 1;
        }
        undated = left;
    }
    if dated > 0 {
        tracing::info!("Dated {dated} transactions of account {account_id} stored without a day");
    }
    Ok(())
}

/// importProvided: rows a connector already fetched (SimpleFIN), any currency.
pub async fn import_provided(
    conn: &mut DbHandle<'_>,
    account: &Account,
    fetched: &[TransactionData],
    today: NaiveDate,
    initial_history_days: u64,
    now: DateTime<Utc>,
    ctx: &CategorizationContext,
) -> sqlx::Result<usize> {
    if fetched.is_empty() {
        return Ok(0);
    }
    let start = window_start(&mut *conn, account.id, today, initial_history_days).await?;
    let mut to_insert = select_new(&mut *conn, account, start, fetched).await?;
    save_all(
        &mut conn.as_handle(),
        account,
        &mut to_insert,
        fetched.len(),
        start,
        now,
        ctx,
    )
    .await
}

async fn save_all(
    conn: &mut DbHandle<'_>,
    account: &Account,
    rows: &mut [NewTransaction],
    fetched: usize,
    since: NaiveDate,
    now: DateTime<Utc>,
    ctx: &CategorizationContext,
) -> sqlx::Result<usize> {
    if rows.is_empty() {
        tracing::debug!(
            "No new transactions for account {} ({fetched} fetched, all known)",
            account.id
        );
        return Ok(0);
    }
    // Only new rows reach this point. A resync must leave manual categories and labels alone.
    for row in rows.iter_mut() {
        categorize::auto_categorize(row, ctx);
    }
    // saveAll: all rows or none (a savepoint inside the caller's transaction).
    let mut batch = conn.begin().await?;
    transactions::insert_batch(&mut batch.as_handle(), rows, now).await?;
    batch.commit().await?;
    tracing::info!(
        "Imported {} new transactions for account {} ({fetched} fetched since {since})",
        rows.len(),
        account.id
    );
    Ok(rows.len())
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Fingerprint {
    date: NaiveDate,
    amount: String,
    description: String,
}

/// The rows of fetched not stored yet. A stable bank id plus content matches one stored row
/// one-for-one; then the same stable id, date and amount when one description extends the other
/// (see [`re_describes`]); the rest overlaps by content only with rows that carry no stable id
/// (legacy and sidecar rows, and positional references, see [`is_positional_reference`]), each
/// stored row consuming at most one incoming row.
async fn select_new<'e>(
    db: impl DbExec<'e>,
    account: &Account,
    window_start: NaiveDate,
    fetched: &[TransactionData],
) -> sqlx::Result<Vec<NewTransaction>> {
    if fetched.is_empty() {
        return Ok(Vec::new());
    }
    let comparison_from = fetched
        .iter()
        .filter_map(|d| d.date)
        .min()
        .filter(|oldest| *oldest < window_start)
        .unwrap_or(window_start);
    let existing = transactions::synced_for_import(db, account.id, Some(comparison_from)).await?;
    Ok(select_against(account, &existing, fetched))
}

fn select_against(
    account: &Account,
    existing: &[transactions::StoredMovement],
    fetched: &[TransactionData],
) -> Vec<NewTransaction> {
    let mut consumed_existing = vec![false; existing.len()];
    let mut consumed_fetched = vec![false; fetched.len()];
    let mut by_stable: HashMap<(String, Fingerprint), VecDeque<usize>> = HashMap::new();
    let mut by_stable_date_amount: HashMap<(String, NaiveDate, String), Vec<(usize, String)>> =
        HashMap::new();
    let mut by_fingerprint: HashMap<Fingerprint, VecDeque<usize>> = HashMap::new();
    let mut overlap_by_fingerprint: HashMap<Fingerprint, VecDeque<usize>> = HashMap::new();

    for (index, stored) in existing.iter().enumerate() {
        let stable_ids = stable_ids(stored);
        let fingerprint =
            content_fingerprint(stored.date, stored.amount, Some(&stored.description));
        for id in &stable_ids {
            by_stable
                .entry((id.clone(), fingerprint.clone()))
                .or_default()
                .push_back(index);
            by_stable_date_amount
                .entry((id.clone(), fingerprint.date, fingerprint.amount.clone()))
                .or_default()
                .push((index, fingerprint.description.clone()));
        }
        by_fingerprint
            .entry(fingerprint.clone())
            .or_default()
            .push_back(index);
        if stable_ids.is_empty() {
            overlap_by_fingerprint
                .entry(fingerprint)
                .or_default()
                .push_back(index);
        }
    }

    for (index, data) in fetched.iter().enumerate() {
        let Some(external_id) = clean_external_id(data.external_id.as_deref()) else {
            continue;
        };
        let (Some(date), Some(amount)) = (data.date, data.amount) else {
            continue;
        };
        let key = (
            bounded_external_transaction_id(external_id),
            content_fingerprint(date, amount, data.description.as_deref()),
        );
        if let Some(stored) = consume_next(by_stable.get_mut(&key), &consumed_existing) {
            consumed_existing[stored] = true;
            consumed_fetched[index] = true;
        }
    }

    for (index, data) in fetched.iter().enumerate() {
        if consumed_fetched[index] {
            continue;
        }
        let Some(external_id) = clean_external_id(data.external_id.as_deref()) else {
            continue;
        };
        let (Some(date), Some(amount)) = (data.date, data.amount) else {
            continue;
        };
        let fingerprint = content_fingerprint(date, amount, data.description.as_deref());
        let incoming = fingerprint.description;
        let key = (
            bounded_external_transaction_id(external_id),
            fingerprint.date,
            fingerprint.amount,
        );
        let stored = by_stable_date_amount.get(&key).and_then(|candidates| {
            candidates.iter().find(|(stored, description)| {
                !consumed_existing[*stored] && re_describes(description, &incoming)
            })
        });
        if let Some(&(stored, _)) = stored {
            consumed_existing[stored] = true;
            consumed_fetched[index] = true;
        }
    }

    for (index, data) in fetched.iter().enumerate() {
        if consumed_fetched[index] {
            continue;
        }
        let (Some(date), Some(amount)) = (data.date, data.amount) else {
            continue;
        };
        let fingerprint = content_fingerprint(date, amount, data.description.as_deref());
        // A positional reference identifies nothing: such a row overlaps like one without an id.
        let candidates =
            if clean_external_id(data.external_id.as_deref()).is_none_or(is_positional_reference) {
                by_fingerprint.get_mut(&fingerprint)
            } else {
                overlap_by_fingerprint.get_mut(&fingerprint)
            };
        if let Some(stored) = consume_next(candidates, &consumed_existing) {
            consumed_existing[stored] = true;
            consumed_fetched[index] = true;
        }
    }

    let mut to_insert = Vec::new();
    for (index, data) in fetched.iter().enumerate() {
        if consumed_fetched[index] {
            continue;
        }
        let Some(amount) = data.amount.filter(|a| fits_ledger_amount(*a)) else {
            tracing::warn!(
                "Skipping a transaction on account {} — amount does not fit the ledger",
                account.id
            );
            continue;
        };
        // Java hands a dateless row to saveAll, where the NOT NULL column rejects the batch.
        let Some(date) = data.date else {
            continue;
        };
        let mut row = NewTransaction::new(
            account.id,
            date,
            bounded_text(data.description.as_deref().unwrap_or_default()),
            normalize_amount(amount),
        );
        row.counterparty = data.counterparty.as_deref().map(bounded_text);
        row.category = data.category.as_deref().map(|c| clip(c, CATEGORY_MAX));
        row.native_currency = currency_of(data, account).to_owned();
        row.external_transaction_id = Some(dedup_key(data));
        row.budget_neutral = account.account_type.is_investment();
        to_insert.push(row);
    }
    to_insert
}

/// Banks re-describe a movement between syncs by adding or removing a reference suffix (#1096):
/// `PRLV SEPA MERCHANT` and `PRLV SEPA MERCHANT 1111/MERCHANT 1111 RUM X`. The shorter text, not
/// blank, must end where a word of the longer one ends.
fn re_describes(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    !short.is_empty()
        && long.starts_with(short)
        && long[short.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric())
}

fn consume_next(candidates: Option<&mut VecDeque<usize>>, consumed: &[bool]) -> Option<usize> {
    let candidates = candidates?;
    while let Some(candidate) = candidates.pop_front() {
        if !consumed[candidate] {
            return Some(candidate);
        }
    }
    None
}

/// The bank ids a stored row can be recognised by, from either column.
fn stable_ids(stored: &transactions::StoredMovement) -> HashSet<String> {
    let stored_id = clean_external_id(stored.external_transaction_id.as_deref());
    let legacy_id = clean_external_id(stored.external_id.as_deref())
        .filter(|_| !stored_id.is_some_and(is_sidecar_key));
    [stored_id, legacy_id]
        .into_iter()
        .flatten()
        .filter(|id| is_bank_stable_key(id))
        .map(bounded_external_transaction_id)
        .collect()
}

fn is_bank_stable_key(key: &str) -> bool {
    !key.starts_with(FINGERPRINT_PREFIX) && !is_sidecar_key(key) && !is_positional_reference(key)
}

/// A reference that only says where the entry sits in the bank's answer, so the same movement
/// comes back under another one on the next sync (#442): La Banque Postale numbers each day's
/// entries in the order of the current answer (`2026-11-30.1`, the same salary `.2` one day and
/// `.1` the next), Caixa Geral sends `9__15` then `13__15`. Such a row is matched by its content,
/// one for one, like a row without an id; banks with stable references are not affected.
fn is_positional_reference(key: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if let Some((date, rank)) = key.split_once('.') {
        return digits(rank) && NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok();
    }
    key.split_once("__")
        .is_some_and(|(index, count)| digits(index) && digits(count))
}

fn clean_external_id(id: Option<&str>) -> Option<&str> {
    id.filter(|id| !java_is_blank(id)).map(java_trim)
}

fn bounded_external_transaction_id(id: &str) -> String {
    if id.chars().count() <= EXTERNAL_TRANSACTION_ID_LIMIT {
        id.to_owned()
    } else {
        format!("{HASHED_ID_PREFIX}{}", sha256_hex(id))
    }
}

fn normalize_amount(amount: Decimal) -> Decimal {
    set_scale(amount, AMOUNT_SCALE, HALF_UP)
}

/// BigDecimal.stripTrailingZeros().toPlainString() of the 8-place amount.
fn canonical_amount(amount: Decimal) -> String {
    normalize_amount(amount).normalize().to_string()
}

fn bounded_text(text: &str) -> String {
    text.chars().take(TEXT_LIMIT).collect()
}

fn content_fingerprint(date: NaiveDate, amount: Decimal, description: Option<&str>) -> Fingerprint {
    let bounded = bounded_text(description.unwrap_or_default());
    Fingerprint {
        date,
        amount: canonical_amount(amount),
        description: collapse_whitespace(java_trim(&bounded)).to_lowercase(),
    }
}

/// Pattern.compile("\\s+").matcher(s).replaceAll(" "), with Java's ASCII \s.
pub(crate) fn collapse_whitespace(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut in_space = false;
    for c in value.chars() {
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

/// The stored dedup key: the bank's id (hashed past 128 characters), else a content fingerprint.
pub fn dedup_key(data: &TransactionData) -> String {
    if let Some(id) = clean_external_id(data.external_id.as_deref()) {
        return bounded_external_transaction_id(id);
    }
    let canonical = format!(
        "{}|{}|{}",
        data.date
            .map(|d| d.to_string())
            .unwrap_or_else(|| "null".to_owned()),
        data.amount.map(canonical_amount).unwrap_or_default(),
        data.description
            .as_deref()
            .map(java_trim)
            .unwrap_or_default()
    );
    format!("{FINGERPRINT_PREFIX}{}", sha256_hex(&canonical))
}

/// Whether the amount fits numeric(20, 8): strictly under 10^12 in absolute value.
pub fn fits_ledger_amount(value: Decimal) -> bool {
    value.abs() < Decimal::from(1_000_000_000_000_i64)
}

/// Cuts to max UTF-16 units without splitting a surrogate pair, as the Java clip does.
pub fn clip(value: &str, max: usize) -> String {
    let mut units = 0;
    let mut out = String::new();
    for c in value.chars() {
        let len = c.len_utf16();
        if units + len > max {
            break;
        }
        units += len;
        out.push(c);
    }
    out
}

pub(crate) fn sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn currency_of<'a>(data: &'a TransactionData, account: &'a Account) -> &'a str {
    if let Some(c) = data.currency.as_deref().filter(|c| !java_is_blank(c)) {
        return c;
    }
    if !java_is_blank(&account.currency) {
        return &account.currency;
    }
    DEFAULT_CURRENCY
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::sidecar_import::SidecarProvider;

    #[test]
    fn sidecar_and_fingerprint_keys_are_not_bank_stable_keys() {
        for &provider in SidecarProvider::ALL {
            let key = format!("{}:op-1", provider.key_prefix());
            assert!(!is_bank_stable_key(&key), "{key} must not be bank-stable");
        }
        assert!(!is_bank_stable_key("fp:0123456789abcdef"));
        assert!(is_bank_stable_key("eb-transaction-1"));
        assert!(is_bank_stable_key("id:0123456789abcdef"));
    }

    #[test]
    fn positional_references_are_not_bank_stable_keys() {
        for key in ["2026-11-30.1", "2026-11-30.12", "9__15", "13__15"] {
            assert!(is_positional_reference(key), "{key}");
            assert!(!is_bank_stable_key(key), "{key}");
        }
        for key in [
            "2026-11-30.A",
            "REF.12",
            "2026-13-40.1",
            "TX__",
            "__3",
            "a__1",
            "eb-1",
            "1_2",
        ] {
            assert!(!is_positional_reference(key), "{key}");
        }
    }
}
