//! The manual-ledger part of FinaryPersistenceHelper: the balance of a hand-kept account,
//! anchored on its latest hand-entered statement, and the balance history rebuilt from its
//! transactions around those statements.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use http::StatusCode;
use rust_decimal::Decimal;

use super::accounts;
use super::decimal::{HALF_UP, divide};
use super::model::{Account, AccountType, BalanceSnapshot, SnapshotSource};
use super::prices::PriceRead;
use super::purchase_history;
use super::reconstruct::is_drawn;
use super::snapshots;
use super::sync_values::{java_is_blank, java_trim};
use super::transactions;
use super::valuation;
use crate::error::{AppError, AppResult};

/// SyncException without a code: 422 with the message as detail.
fn sync_error(message: String) -> AppError {
    AppError::status(StatusCode::UNPROCESSABLE_ENTITY, message)
}

fn is_eur(currency: &str) -> bool {
    java_is_blank(currency) || java_trim(currency).eq_ignore_ascii_case("EUR")
}

fn canonical_currency(currency: &str) -> String {
    if is_eur(currency) {
        "EUR".to_owned()
    } else {
        java_trim(currency).to_uppercase()
    }
}

/// The answer to a figure that has to be kept in EUR while its currency has no rate.
pub fn no_rate(currency: &str) -> AppError {
    sync_error(format!(
        "No EUR rate for {currency} -- cannot rebuild the balance history, try again once the rate is available"
    ))
}

/// toEurOrFail: a native amount in EUR; a missing rate aborts rather than writing an
/// unconverted amount as EUR.
pub async fn to_eur_or_fail(
    prices: &dyn PriceRead,
    amount: Decimal,
    currency: &str,
) -> AppResult<Decimal> {
    if is_eur(currency) {
        return Ok(amount);
    }
    let code = java_trim(currency).to_uppercase();
    match prices.fx_rate_eur(&code).await {
        Some(rate) if rate > Decimal::ZERO => amount.checked_mul(rate).ok_or_else(|| {
            sync_error(format!(
                "{amount} {currency} is too large to convert to EUR"
            ))
        }),
        _ => Err(no_rate(currency)),
    }
}

async fn eur_to_currency_or_fail(
    prices: &dyn PriceRead,
    eur_amount: Decimal,
    currency: &str,
    reason: &str,
) -> AppResult<Decimal> {
    if is_eur(currency) {
        return Ok(eur_amount);
    }
    let code = java_trim(currency).to_uppercase();
    match prices.fx_rate_eur(&code).await {
        Some(rate) if rate > Decimal::ZERO => Ok(divide(eur_amount, rate, 8, HALF_UP)),
        _ => Err(sync_error(format!(
            "No EUR rate for {currency} -- {reason}, try again once the rate is available"
        ))),
    }
}

/// toNativeOrFail: a EUR snapshot value back in the account's currency, at scale 8 half-up.
pub async fn to_native_or_fail(
    prices: &dyn PriceRead,
    eur_amount: Decimal,
    currency: &str,
) -> AppResult<Decimal> {
    eur_to_currency_or_fail(
        prices,
        eur_amount,
        currency,
        "cannot anchor the balance on the hand-entered statement",
    )
    .await
}

/// Sums currency-grouped transaction amounts into the account's native currency.
/// Rows already in the account's currency are summed directly without touching FX rates;
/// foreign-currency rows convert through EUR, failing with 422 if a required rate is missing.
pub async fn sum_in_account_currency(
    totals: &[(String, Decimal)],
    account_currency: &str,
    prices: &dyn PriceRead,
) -> AppResult<Decimal> {
    let target = canonical_currency(account_currency);
    let mut native_total = Decimal::ZERO;
    let mut foreign_eur_total = Decimal::ZERO;
    let mut has_foreign = false;

    for (raw_currency, amount) in totals {
        let tx_currency = canonical_currency(raw_currency);
        if tx_currency == target {
            native_total += *amount;
        } else {
            has_foreign = true;
            foreign_eur_total += to_eur_or_fail(prices, *amount, &tx_currency).await?;
        }
    }

    if has_foreign {
        let converted = if is_eur(&target) {
            foreign_eur_total.round_dp_with_strategy(8, HALF_UP)
        } else {
            eur_to_currency_or_fail(
                prices,
                foreign_eur_total,
                &target,
                "cannot compute the account balance",
            )
            .await?
        };
        native_total += converted;
    }
    Ok(native_total)
}

/// computeManualLedgerBalance: the latest statement dated on or before today (its stored
/// native figure, or its EUR value converted back for legacy rows) plus the transactions booked
/// after it; same-day rows count when created after the statement was typed. Without any
/// reached statement, the sum of every transaction. Transactions booked in another currency are
/// converted into the account's currency via EUR (failing with 422 if a required rate is missing).
pub async fn compute_manual_ledger_balance(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    today: NaiveDate,
) -> AppResult<Decimal> {
    let anchor = snapshots::find_latest_on_or_before(
        &mut *conn,
        account.id,
        today,
        Some(SnapshotSource::Manual),
    )
    .await?;
    let Some(statement) = anchor else {
        let totals = transactions::sum_amount_by_currency(&mut *conn, account.id).await?;
        return sum_in_account_currency(&totals, &account.currency, prices).await;
    };
    let anchor_native = match statement.native_balance {
        Some(native) => native,
        None => to_native_or_fail(prices, statement.balance, &account.currency).await?,
    };
    // A DERIVED row recycled into a statement keeps its old created_at: order on the entry.
    let entered_at = statement
        .statement_entered_at
        .unwrap_or(statement.created_at);
    let totals = transactions::sum_amount_by_currency_after_statement(
        &mut *conn,
        account.id,
        statement.date,
        entered_at,
    )
    .await?;
    let after = sum_in_account_currency(&totals, &account.currency, prices).await?;
    Ok(anchor_native + after)
}

/// The days whose rows a balance typed by the member already counts, and when it was typed: they are
/// stored at that instant, or a file would move that balance a second time. That is the balance the
/// account was added with, and any other typed on its own day, as the bank shows it at that moment.
/// One typed for an earlier day may be the figure of that morning, so a file's rows still move it.
pub async fn counted_days(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    zone: Tz,
) -> sqlx::Result<HashMap<NaiveDate, DateTime<Utc>>> {
    // A balance typed meanwhile would not know these rows, nor they it.
    accounts::lock(&mut *conn, account_id).await?;
    let stored = snapshots::find_by_account(conn, account_id).await?;
    let counted = stored.into_iter().filter_map(|s| {
        // None on a point a bank gave, which became a statement when its account was taken over.
        let typed_at = s.statement_entered_at?;
        let that_day = typed_at.with_timezone(&zone).date_naive() == s.date;
        let counts = s.source == SnapshotSource::Manual && (s.opening.is_some() || that_day);
        counts.then_some((s.date, typed_at))
    });
    Ok(counted.collect())
}

/// Makes the balance a source just gave a manual cash account its opening statement, once its rows
/// are stored: it rarely has the whole ledger, so what the member adds counts from that figure and
/// not from the sum of the rows. The previous opening is forgotten beforehand. Without a rate there
/// is none, and the next import tries again.
pub async fn open_from_source(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> AppResult<()> {
    if !account.opens_with_a_statement() {
        return Ok(());
    }
    let native = account.current_balance;
    let eur = prices.to_eur_if_known(native, &account.currency, None, today);
    if let Some(eur) = eur.await {
        // Finary also gives lines to an account it does not call an investment (precious metals).
        let invested = valuation::cost_from_lines(&mut *conn, account.id, eur).await?;
        snapshots::open(conn, account.id, today, eur, invested, native, now).await?;
    }
    Ok(())
}

/// What a rebuild writes: the derived rows to delete, then the rows to insert in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reconstruction {
    pub delete_ids: Vec<i64>,
    /// (date, EUR balance), today's anchor first, then the transaction days newest first.
    pub inserts: Vec<(NaiveDate, Decimal)>,
}

/// The points before today that a rebuild leaves alone. `reported` are the rows the source gave.
///
/// On a ledger, what the source gave ([`BalanceSnapshot::is_given`]) before its first row: from there
/// on its rows draw the history.
///
/// What another account is worth does not follow from its rows, so a value recorded on its own day
/// stays, but for two kinds the rows know better:
/// - one that repeats the value before: the daily job goes on writing the last one known. The zeros of
///   an account added before it had a balance are of that kind;
/// - one that misses a row, dated that day or before and stored since. A row older than all the source
///   had given by then is no such row: its amount was in the value already.
pub fn kept_points<'a>(
    kind: AccountType,
    stored: &'a [BalanceSnapshot],
    reported: &[StoredRow],
    today: NaiveDate,
    zone: Tz,
) -> Vec<&'a BalanceSnapshot> {
    if kind.is_ledger() {
        let first_row = reported.iter().map(|(date, _, _)| *date).min();
        let drawn_from = first_row.map_or(today, |date| date.min(today));
        let given = |s: &&BalanceSnapshot| s.is_given() && s.date < drawn_from;
        return stored.iter().filter(given).collect();
    }
    let written_that_day = |s: &&BalanceSnapshot| s.date < today && !is_drawn(s, zone);
    let mut recorded: Vec<&BalanceSnapshot> = stored.iter().filter(written_that_day).collect();
    recorded.sort_by_key(|s| s.date);
    let mut last = Decimal::ZERO;
    recorded.retain(|s| {
        let changed = s.balance != last;
        last = s.balance;
        changed && s.source == SnapshotSource::Derived
    });
    let Some(first) = recorded.first().map(|s| s.date) else {
        return recorded;
    };
    recorded.retain(|s| {
        let had = |row: &&StoredRow| row.2 <= s.created_at;
        let oldest_had = reported.iter().filter(had).map(|row| row.0).min();
        let followed_from = oldest_had.map_or(first, |date| date.min(first));
        let mut since = reported.iter().filter(|row| !had(row));
        !since.any(|row| (followed_from..=s.date).contains(&row.0))
    });
    recorded
}

/// A stored row: its day, its amount in EUR, when it was stored.
pub type StoredRow = (NaiveDate, Decimal, DateTime<Utc>);

/// What the rows of a point's day moved, of those stored when it was written: its figure counts them.
fn counted_by(point: &BalanceSnapshot, rows: &[StoredRow]) -> Decimal {
    let written_at = point.statement_entered_at.unwrap_or(point.created_at);
    rows.iter()
        .filter(|(date, _, stored_at)| *date == point.date && *stored_at <= written_at)
        .map(|(_, eur, _)| *eur)
        .sum()
}

/// What the account held when each day `kept` began, for the rows before to lead up to: its figure less
/// the rows of that day it counts. On an account that is no ledger, a value written before any of the
/// rows still `reported` came says nothing of them: they are the first movements given since, or those
/// of the right account where the value came from another one's file.
pub fn held_before(
    kind: AccountType,
    kept: &[&BalanceSnapshot],
    reported: &[StoredRow],
    rows: &[StoredRow],
) -> Vec<(NaiveDate, Decimal)> {
    let led_up_to = |s: &&&BalanceSnapshot| {
        kind.is_ledger() || reported.iter().any(|row| row.2 <= s.created_at)
    };
    kept.iter()
        .filter(led_up_to)
        .map(|s| (s.date, s.balance - counted_by(s, rows)))
        .collect()
}

/// The rebuild of reconstructSnapshotsFromDb, given the current balance and the ledger
/// (newest first) already in EUR. Each transaction day records its end-of-day balance; MANUAL
/// rows are never touched, their dates are skipped, and no derived row predates the oldest
/// statement reached by today (a future statement does not cut the past).
///
/// `known` are the days whose balance does not come from the rows, the opening's and those `kept`
/// ([`kept_points`], [`held_before`]), with what the account held in EUR when each began. The rows
/// before such a day lead up to that figure, whatever was typed since, so it cuts nothing.
pub fn plan_reconstruction(
    current_balance_eur: Decimal,
    ledger_newest_first: &[(NaiveDate, Decimal)],
    stored: &[BalanceSnapshot],
    kept: &[&BalanceSnapshot],
    known: &[(NaiveDate, Decimal)],
    today: NaiveDate,
) -> Reconstruction {
    let kept_dates: HashSet<NaiveDate> = kept.iter().map(|s| s.date).collect();
    let manual_dates: HashSet<NaiveDate> = stored
        .iter()
        .filter(|s| s.source == SnapshotSource::Manual)
        .map(|s| s.date)
        .collect();
    let oldest_manual = manual_dates
        .iter()
        .copied()
        .filter(|date| *date <= today)
        .min()
        .filter(|date| known.iter().all(|(day, _)| day != date));

    // Newest first, as the rows: the walk back starts again from each.
    let mut known = known.to_vec();
    known.sort_by_key(|(day, _)| Reverse(*day));
    let mut known = known.into_iter().peekable();

    let mut by_day: BTreeMap<NaiveDate, Decimal> = BTreeMap::new();
    let mut running = current_balance_eur;
    for (date, amount_eur) in ledger_newest_first {
        while let Some((_, held)) = known.next_if(|(day, _)| date < day) {
            running = held;
        }
        by_day.entry(*date).or_insert(running);
        running -= *amount_eur;
    }

    let mut inserts = Vec::new();
    if !manual_dates.contains(&today) {
        inserts.push((today, current_balance_eur));
    }
    inserts.extend(by_day.into_iter().rev().filter(|(date, _)| {
        *date != today
            && !manual_dates.contains(date)
            && !kept_dates.contains(date)
            && oldest_manual.is_none_or(|oldest| *date >= oldest)
    }));
    Reconstruction {
        delete_ids: stored
            .iter()
            .filter(|s| s.source != SnapshotSource::Manual && !kept_dates.contains(&s.date))
            .map(|s| s.id)
            .collect(),
        inserts,
    }
}

/// Writes the day's point of a balance a source gave, unless the member typed one. No rebuild comes
/// after to replace it, so it says what the lines cost. Returns the number of rows written.
pub async fn record_today(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    stored: &[BalanceSnapshot],
    balance_eur: Decimal,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> sqlx::Result<usize> {
    let typed = |s: &BalanceSnapshot| s.source == SnapshotSource::Manual && s.date == today;
    if stored.iter().any(typed) {
        return Ok(0);
    }
    let invested = valuation::cost_from_lines(&mut *conn, account_id, balance_eur).await?;
    snapshots::upsert(conn, account_id, balance_eur, invested, today, now).await?;
    Ok(1)
}

/// reconstructSnapshotsFromDb: rebuilds the account's DERIVED balance history from its
/// persisted transactions, anchored on account.current_balance today. Every amount is
/// converted to EUR before the stored history is touched, so a missing rate leaves it as it
/// was. Returns the number of rows written.
pub async fn reconstruct_snapshots_from_db(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    now: DateTime<Utc>,
    zone: Tz,
) -> AppResult<usize> {
    let today = now.with_timezone(&zone).date_naive();
    accounts::lock(&mut *conn, account.id).await?;
    let ledger = crate::db::query_as::<(NaiveDate, Decimal, String, DateTime<Utc>, bool)>(
        "SELECT date, amount, native_currency, created_at, is_manual FROM \"transaction\" \
         WHERE account_id = $1 ORDER BY date DESC, id DESC",
    )
    .bind(account.id)
    .fetch_all(&mut *conn)
    .await?;
    let current = to_eur_or_fail(prices, account.current_balance, &account.currency).await?;
    let stored = snapshots::find_by_account(&mut *conn, account.id).await?;
    let mut rows = Vec::with_capacity(ledger.len());
    let mut reported = Vec::new();
    for (date, amount, currency, stored_at, is_manual) in ledger {
        let eur = to_eur_or_fail(prices, amount, &currency).await?;
        rows.push((date, eur, stored_at));
        if !is_manual {
            reported.push((date, eur, stored_at));
        }
    }
    let kept = kept_points(account.account_type, &stored, &reported, today, zone);

    let mut known = held_before(account.account_type, &kept, &reported, &rows);
    if let Some(first) = stored.iter().find(|s| s.opening.is_some()) {
        // At today's rate, like the rows and the balance the other days are drawn from.
        let native = first.native_balance.unwrap_or(account.current_balance);
        let held = to_eur_or_fail(prices, native, &account.currency).await?;
        known.push((first.date, held - counted_by(first, &rows)));
    }
    let ledger_eur: Vec<(NaiveDate, Decimal)> =
        rows.iter().map(|(date, eur, _)| (*date, *eur)).collect();

    let plan = plan_reconstruction(current, &ledger_eur, &stored, &kept, &known, today);
    if !plan.delete_ids.is_empty() {
        crate::db::query("DELETE FROM balance_snapshot WHERE account_id = $1 AND id = ANY($2) AND source = 'DERIVED'")
            .bind(account.id)
            .bind(&plan.delete_ids)
            .execute(&mut *conn)
            .await?;
    }
    // Preserve the planner's order and the enclosing transaction. No FX lookup happens
    // between removing the old derived rows and writing the replacement history.
    for days in plan.inserts.chunks(100) {
        let sql = format!(
            "INSERT INTO balance_snapshot (account_id,date,balance,invested_amount,created_at,source) VALUES {}",
            crate::db::values_list(days.len(), 6),
        );
        let mut query = crate::db::query(&sql);
        for &(date, balance) in days {
            query = query
                .bind(account.id)
                .bind(date)
                .bind(balance)
                .bind(balance)
                .bind(now)
                .bind(SnapshotSource::Derived);
        }
        query.execute(&mut *conn).await?;
    }
    if !account.account_type.is_ledger() {
        record_today(&mut *conn, account.id, &stored, current, today, now).await?;
    }
    // The rebuild deleted what a schedule or a purchase had drawn: a loan's days before its rebuilt
    // history come from its schedule again (#1490).
    purchase_history::refresh(conn, prices, account, today, now).await?;
    Ok(plan.inserts.len())
}
