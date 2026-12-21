//! The loans account's and the wallet's past values, rebuilt at import: a sync writes one point
//! dated today, and the crowdfunding account is not one `ledger::reconstruct` can walk back (it
//! holds no transactions), so without this its curve is flat since the first import.
//!
//! The loans' value on a day is what was lent and not yet back: the wallet's subscriptions less
//! its cancellations up to that day (at their exact date), less the capital the paid instalments
//! returned up to it, less the loss of a finished loan that returned less capital than it was lent
//! (on its last payment, else its maturity). A paid instalment is dated by the wallet's repayment
//! of its project and rank, the day the money reached the wallet, else (when another loan shares
//! its project, or the rank was paid on several lines or days) by its payment date. The wallet's
//! value on a day is its balance less every transaction booked after it.
//!
//! Each account then gets a DERIVED point on every day from its first movement to yesterday, the
//! value at the end of that day, the amount invested equal to it, as the import writes it. A point
//! already stored that does not fit is replaced, unless it was read live (see `misfits`); a loss
//! LPB states later is dated on the loan's last payment, so the days after it are rewritten lower,
//! the points a sync read live there included (never one typed by hand). The net-worth history
//! reads an account only from its first point inside the window it shows (#1300): a point every
//! day keeps a window that starts between two movements from counting the account as nothing.
//!
//! Nothing is written, and a warning says why, when a loan's paid instalments do not add up to
//! the capital LPB says it returned (capital returned outside the schedule), when the loans' curve
//! misses today's value by more than a cent (a subscription the wallet export missed would shift
//! every day before it) or goes below zero, when the wallet's walk-back does not start from an
//! empty wallet or goes below zero, or when a point already stored does not fit the values
//! rebuilt for its day: a carried value would then be wrong for good.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use rust_decimal::Decimal;

use super::sync::project_key;
use super::wallet::WalletOperation;
use crate::db::DbHandle;
use crate::ledger::crowdfunding_loans::LoanRecord;
use crate::ledger::model::{Account, BalanceSnapshot, SnapshotSource};
use crate::ledger::snapshots::{self, NewSnapshot};

/// How far two figures of one amount may be apart: today's rebuilt value and the value the import
/// wrote, a loan's paid instalments and the capital LPB says it returned, a stored point and the
/// value rebuilt for its day.
const TOLERANCE: Decimal = Decimal::from_parts(1, 0, 0, false, 2);

/// How far the wallet's operations may be from its balance for the sidecar to call them
/// reconciled (`WALLET_TOLERANCE_EUR`): the walk-back may open that far from an empty wallet.
const WALLET_TOLERANCE: Decimal = Decimal::from_parts(5, 0, 0, false, 2);

/// The wallet operations that move money between the wallet and a loan.
const SUBSCRIBED: &str = "SUBSCRIPTION";
const CANCELLED: &str = "SUBSCRIPTION_CANCELLED";
const REPAID: &str = "REPAYMENT";
/// A loan's project key is cut to its column's length (`loans::key`): a repayment's is too.
const PROJECT_KEY_MAX: usize = 200;

/// One day's moves: their sum, the sums of those that raise and those that lower the value, and
/// how much of what they lower is a loan's loss (a positive amount; never on the wallet).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Flow {
    pub net: Decimal,
    pub up: Decimal,
    pub down: Decimal,
    pub lost: Decimal,
}

impl Flow {
    fn add(&mut self, amount: Decimal) {
        self.net += amount;
        if amount > Decimal::ZERO {
            self.up += amount;
        } else {
            self.down += amount;
        }
    }
}

/// The value at the end of each day something moved, with that day's moves.
pub(super) type Days = BTreeMap<NaiveDate, (Decimal, Flow)>;

/// The day each instalment's money reached the wallet: the successful repayments of its project
/// and rank, when they all came on one day. Repayments of one rank on several days (two
/// subscriptions to the project paid apart) cannot say which line came when: none is kept.
fn repayment_days(operations: &[WalletOperation]) -> HashMap<(String, i64), NaiveDate> {
    let mut days: HashMap<(String, i64), Option<NaiveDate>> = HashMap::new();
    for op in operations
        .iter()
        .filter(|o| o.succeeded && o.kind == REPAID)
    {
        let (Some(project), Some(number)) = (op.project.as_deref(), op.instalment_number) else {
            continue;
        };
        let key: String = project_key(project).chars().take(PROJECT_KEY_MAX).collect();
        let day = op.executed_at.date_naive();
        days.entry((key, i64::from(number)))
            .and_modify(|d| {
                if *d != Some(day) {
                    *d = None;
                }
            })
            .or_insert(Some(day));
    }
    days.into_iter()
        .filter_map(|(key, day)| Some((key, day?)))
        .collect()
}

/// How the loans' value moved each day: a subscription (debited from the wallet, so negative
/// there) adds to it, a cancellation takes it back, a paid instalment's capital and a finished
/// loan's loss take from it. An error says which figure cannot be placed.
fn movements(
    operations: &[WalletOperation],
    records: &[LoanRecord],
) -> Result<BTreeMap<NaiveDate, Flow>, String> {
    let mut moved: BTreeMap<NaiveDate, Flow> = BTreeMap::new();
    for op in operations
        .iter()
        .filter(|o| o.succeeded && (o.kind == SUBSCRIBED || o.kind == CANCELLED))
    {
        // Paris time, offset included: its own date is the day the member saw it.
        moved
            .entry(op.executed_at.date_naive())
            .or_default()
            .add(-op.amount_eur);
    }
    let repaid_on = repayment_days(operations);
    // A repayment names its project, not its loan: on a project two loans share, it could be
    // either's, so their instalments keep their payment date.
    let mut loans_per_project: HashMap<&str, usize> = HashMap::new();
    for record in records {
        *loans_per_project
            .entry(record.project_key.as_str())
            .or_default() += 1;
    }
    for record in records {
        let own_project = loans_per_project.get(record.project_key.as_str()) == Some(&1);
        // A rank the loan pays on several lines (two subscriptions merged into one loan) keeps
        // each line's own payment date: one repayment day cannot stand for them all.
        let mut lines_per_rank: HashMap<i32, usize> = HashMap::new();
        for number in record
            .instalments
            .iter()
            .filter(|i| i.paid)
            .filter_map(|i| i.number)
        {
            *lines_per_rank.entry(number).or_default() += 1;
        }
        let mut returned = Decimal::ZERO;
        let mut last_paid: Option<NaiveDate> = None;
        for line in record.instalments.iter().filter(|i| i.paid) {
            let in_wallet = line
                .number
                .filter(|n| own_project && lines_per_rank.get(n) == Some(&1))
                .and_then(|n| repaid_on.get(&(record.project_key.clone(), i64::from(n))));
            let day = in_wallet.copied().or(line.paid_on);
            // Paid, even with no capital given: the loan's last payment, which a loss is dated on.
            last_paid = last_paid.max(day);
            let Some(capital) = line.capital_eur else {
                continue;
            };
            let Some(day) = day else {
                return Err("a paid instalment has no payment date".to_owned());
            };
            moved.entry(day).or_default().add(-capital);
            returned += capital;
        }
        if (returned - record.capital_repaid_eur).abs() > TOLERANCE {
            return Err(format!(
                "a loan's paid instalments return {returned} of the {} it repaid",
                record.capital_repaid_eur
            ));
        }
        // A finished loan that gave back less than it took: the rest is lost on its last
        // payment, or at its maturity when it paid nothing back.
        if record.repaid && returned < record.invested_eur {
            let due = record.instalments.iter().filter_map(|i| i.due_on).max();
            let Some(day) = last_paid.or(record.maturity_on).or(due) else {
                return Err("a lost loan has no date to lose it on".to_owned());
            };
            let flow = moved.entry(day).or_default();
            flow.add(returned - record.invested_eur);
            flow.lost += record.invested_eur - returned;
        }
    }
    moved.retain(|_, flow| !flow.up.is_zero() || !flow.down.is_zero());
    Ok(moved)
}

/// The loans' value at the end of each day something moved, up to `today` included.
pub(super) fn curve(
    operations: &[WalletOperation],
    records: &[LoanRecord],
    today: NaiveDate,
) -> Result<Days, String> {
    let mut value = Decimal::ZERO;
    Ok(movements(operations, records)?
        .into_iter()
        .take_while(|(day, _)| *day <= today)
        .map(|(day, flow)| {
            value += flow.net;
            (day, (value, flow))
        })
        .collect())
}

/// A ledger's value at the end of each day it moved, up to `today`, walked back from its value
/// today: each day ends at today's value less everything booked after it.
pub(super) fn walk_back(
    entries: impl IntoIterator<Item = (NaiveDate, Decimal)>,
    value_today: Decimal,
    today: NaiveDate,
) -> Days {
    let mut flows: BTreeMap<NaiveDate, Flow> = BTreeMap::new();
    for (day, amount) in entries.into_iter().filter(|(day, _)| *day <= today) {
        flows.entry(day).or_default().add(amount);
    }
    let mut running = value_today;
    let mut days = Days::new();
    for (day, flow) in flows.into_iter().rev() {
        days.insert(day, (running, flow));
        running -= flow.net;
    }
    days
}

/// Why the loans' curve is not written, if it should not be.
pub(super) fn refusal(curve: &Days, written_today: Decimal) -> Option<String> {
    let rebuilt = curve
        .values()
        .next_back()
        .map_or(Decimal::ZERO, |(value, _)| *value);
    if (rebuilt - written_today).abs() > TOLERANCE {
        return Some(format!(
            "it ends at {rebuilt} where the import wrote {written_today}"
        ));
    }
    if curve.values().any(|(value, _)| *value < Decimal::ZERO) {
        return Some("it goes below zero".to_owned());
    }
    None
}

/// Why the wallet's walked-back days are not written, if they should not be. Its reconciled
/// operations add up to today's balance from an empty wallet: the stored transactions must too (one
/// edited or deleted by hand, or dated after today, would shift every day before it), and never
/// leave it below zero.
pub(super) fn wallet_refusal(days: &Days) -> Option<String> {
    let opening = days
        .values()
        .next()
        .map_or(Decimal::ZERO, |(value, flow)| *value - flow.net);
    if opening.abs() > WALLET_TOLERANCE {
        return Some(format!("it starts at {opening}, not from an empty wallet"));
    }
    if days.values().any(|(value, _)| *value < -TOLERANCE) {
        return Some("it goes below zero".to_owned());
    }
    None
}

/// The value at the end of `day`: that of the last day that moved on or before it.
fn closing_on(days: &Days, day: NaiveDate) -> Option<Decimal> {
    days.range(..=day).next_back().map(|(_, (value, _))| *value)
}

/// A point already stored, as the rebuild sees it: its value, whether it was read live (typed
/// by hand, or written on its own day by a sync or the daily snapshot), and whether it was typed
/// by hand. A point not read live (a reconstruction, an earlier fill, a migrated copy) that does
/// not fit is replaced by the rebuilt value; a live one stops the rebuild, unless `misfits` finds
/// a loss stated later explains it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Stored {
    pub id: i64,
    pub balance: Decimal,
    pub live: bool,
    pub manual: bool,
}

impl Stored {
    fn of(point: &BalanceSnapshot, zone: Tz) -> Self {
        // A sync writes its points as DERIVED too: only the day it was written tells it apart.
        let written_on = point.created_at.with_timezone(&zone).date_naive();
        let manual = point.source == SnapshotSource::Manual;
        Self {
            id: point.id,
            balance: point.balance,
            live: manual || written_on <= point.date,
            manual,
        }
    }
}

/// A stored point that does not fit the rebuilt days, to be replaced by its day's closing value;
/// `live` when it was read live and a loss stated later explains it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Misfit {
    pub day: NaiveDate,
    pub was: Decimal,
    pub closing: Decimal,
    pub live: bool,
}

/// How many sums of losses `losses_explain` keeps at most: past it, no loss explains a point.
const LOSS_SUMS_MAX: usize = 16_384;

/// Whether taking the sum of some of the losses dated before `day` off `balance` brings it within
/// `low..=high` (a cent of tolerance): those losses LPB had not stated yet when the point was
/// read. A loss dated on `day` itself is already in its range. The losses of one day count as one:
/// two loans lost the same day and stated apart explain nothing, and the rebuild stops. Sums above
/// `balance - low` cannot help and are dropped; `false` when too many are left to try.
fn losses_explain(
    days: &Days,
    day: NaiveDate,
    balance: Decimal,
    low: Decimal,
    high: Decimal,
) -> bool {
    let most = balance - low + TOLERANCE;
    let fits = |sum: Decimal| {
        let left = balance - sum;
        left >= low - TOLERANCE && left <= high + TOLERANCE
    };
    let mut sums = vec![Decimal::ZERO];
    for (_, (_, flow)) in days.range(..day).filter(|(_, (_, f))| !f.lost.is_zero()) {
        let more: Vec<Decimal> = sums
            .iter()
            .map(|s| s + flow.lost)
            .filter(|s| *s <= most)
            .collect();
        if more.iter().any(|s| fits(*s)) {
            return true;
        }
        sums.extend(more);
        sums.sort_unstable();
        sums.dedup();
        if sums.len() > LOSS_SUMS_MAX {
            return false;
        }
    }
    false
}

/// The days before today whose stored point does not fit the rebuilt days, to be replaced, or why
/// nothing may be written when one of them was read live. On a day that moved, a point read live
/// may have been read partway through it: anything between the value before its first move and
/// after its last one fits. Any other point must hold the closing value. Points before the first
/// move are not checked.
///
/// A point a sync or the daily snapshot read live (never one typed by hand) is replaced too when
/// a loss LPB stated later explains it: a loss is dated on the loan's last payment, so a point
/// read between that day and the day LPB stated it still counts the lost capital. It must then be
/// back in its range once the sum of some of the losses dated before its day is taken off, within
/// a cent. Any other live misfit stops the rebuild.
pub(super) fn misfits(
    days: &Days,
    stored: &BTreeMap<NaiveDate, Stored>,
    today: NaiveDate,
) -> Result<Vec<Misfit>, String> {
    let Some(first) = days.keys().next().copied() else {
        return Ok(Vec::new());
    };
    let mut replaced = Vec::new();
    for (day, point) in stored.range(first..today) {
        let Some(closing) = closing_on(days, *day) else {
            continue;
        };
        // Only a point read live may have been read partway through its day.
        let (low, high) = match days.get(day) {
            Some((_, flow)) if point.live => (closing - flow.up, closing - flow.down),
            _ => (closing, closing),
        };
        if point.balance >= low - TOLERANCE && point.balance <= high + TOLERANCE {
            continue;
        }
        if point.live {
            let explained = !point.manual
                && point.balance > high
                && losses_explain(days, *day, point.balance, low, high);
            if !explained {
                return Err(format!(
                    "its point of {day} ({}) does not fit {low}..={high}",
                    point.balance
                ));
            }
        }
        replaced.push(Misfit {
            day: *day,
            was: point.balance,
            closing,
            live: point.live,
        });
    }
    Ok(replaced)
}

/// Gives the account a DERIVED point on every day from its first move to yesterday, the value at
/// the end of that day: where it has none, and where a point not read live, or one a later loss
/// explains, does not fit `days` (deleted, then written again; each live one logged). Nothing is
/// written when any other point read live does not fit. Returns
/// how many points were written. `what` names the account in the logs.
pub(super) async fn fill(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    what: &str,
    days: &Days,
    today: NaiveDate,
    zone: Tz,
    now: DateTime<Utc>,
) -> sqlx::Result<u64> {
    let Some(first) = days.keys().next().copied() else {
        return Ok(0);
    };
    // Read once, every point: a lower bound such as `NaiveDate::MIN` is out of PostgreSQL's range.
    let mut stored: BTreeMap<NaiveDate, Stored> =
        snapshots::find_by_account(&mut *conn, account_id)
            .await?
            .iter()
            .map(|p| (p.date, Stored::of(p, zone)))
            .collect();
    let replaced = match misfits(days, &stored, today) {
        Ok(replaced) => replaced,
        Err(reason) => {
            tracing::warn!(
                "La Première Brique {what} history not rebuilt, {reason} (account={account_id})"
            );
            return Ok(0);
        }
    };
    let mut deleted = 0;
    for misfit in &replaced {
        let Some(point) = stored.remove(&misfit.day) else {
            continue;
        };
        // Typed by the member since it was read: theirs, and `insert_if_absent` leaves it.
        if !snapshots::delete_derived(&mut *conn, point.id).await? {
            continue;
        }
        deleted += 1;
        // A point read live is the only one worth a line: the others are counted below.
        if misfit.live {
            tracing::info!(
                "La Première Brique replaced the {what} point of {} ({} -> {}), a loss stated \
                 later explains it (account={account_id})",
                misfit.day,
                misfit.was,
                misfit.closing
            );
        }
    }
    let mut written = 0;
    let mut day = first;
    while day < today {
        if !stored.contains_key(&day)
            && let Some(value) = closing_on(days, day)
        {
            let point = NewSnapshot::derived(account_id, day, value, value);
            written += snapshots::insert_if_absent(&mut *conn, &point, now).await?;
        }
        let Some(next) = day.succ_opt() else { break };
        day = next;
    }
    if written > 0 {
        tracing::info!(
            "La Première Brique rebuilt {written} days of the {what} history, {} of them replaced \
             (account={account_id})",
            deleted
        );
    }
    Ok(written)
}

/// Writes the loans account's past days from the wallet's reconciled operations and the stored
/// loans' schedules; returns how many points were added. `account` is the loans account as the
/// import just wrote it.
pub(super) async fn rebuild(
    conn: &mut DbHandle<'_>,
    account: &Account,
    operations: &[WalletOperation],
    records: &[LoanRecord],
    today: NaiveDate,
    zone: Tz,
    now: DateTime<Utc>,
) -> sqlx::Result<u64> {
    let checked = curve(operations, records, today)
        .and_then(|curve| refusal(&curve, account.current_balance).map_or(Ok(curve), Err));
    match checked {
        Ok(curve) => fill(conn, account.id, "loans", &curve, today, zone, now).await,
        Err(reason) => {
            tracing::warn!(
                "La Première Brique loans history not rebuilt, {reason} (account={})",
                account.id
            );
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::crowdfunding_loans::{InstalmentRecord, Product};

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    fn day(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    fn values(days: &Days) -> Vec<(NaiveDate, Decimal)> {
        days.iter()
            .map(|(day, (value, _))| (*day, *value))
            .collect()
    }

    fn at(days: &Days, on: &str) -> Option<Decimal> {
        days.get(&day(on)).map(|(value, _)| *value)
    }

    fn days(points: &[(&str, &str)]) -> Days {
        points
            .iter()
            .map(|(on, value)| (day(on), (d(value), Flow::default())))
            .collect()
    }

    fn op(kind: &str, amount: &str, at: &str) -> WalletOperation {
        WalletOperation {
            operation_id: format!("{kind}-{at}"),
            kind: kind.to_owned(),
            label: kind.to_owned(),
            amount_eur: d(amount),
            succeeded: true,
            status: "Réussi".to_owned(),
            executed_at: at.parse().unwrap(),
            project: None,
            instalment_number: None,
        }
    }

    fn paid(on: &str, capital: &str) -> InstalmentRecord {
        InstalmentRecord {
            number: Some(1),
            status: "Payée".to_owned(),
            paid: true,
            due_on: Some(day(on)),
            paid_on: Some(day(on)),
            amount_eur: Some(d(capital)),
            capital_owed_before_eur: None,
            capital_eur: Some(d(capital)),
            interest_eur: Some(Decimal::ZERO),
            bonus_eur: None,
            penalty_eur: None,
            extended: false,
        }
    }

    /// A loan whose capital repaid is what its paid instalments returned.
    fn record(invested: &str, repaid: bool, instalments: Vec<InstalmentRecord>) -> LoanRecord {
        let capital_repaid_eur = instalments
            .iter()
            .filter(|i| i.paid)
            .filter_map(|i| i.capital_eur)
            .sum();
        LoanRecord {
            product: Product::Operation,
            project_key: "alpha".to_owned(),
            name: "Alpha".to_owned(),
            status: None,
            rate_percent: None,
            collected_on: None,
            maturity_on: None,
            invested_eur: d(invested),
            capital_repaid_eur,
            repaid,
            late: false,
            instalments,
        }
    }

    #[test]
    fn subscriptions_add_cancellations_and_returned_capital_take_back() {
        let operations = [
            op("TOP_UP", "1000", "2026-01-02T09:00:00+01:00"),
            op(SUBSCRIBED, "-1000", "2026-01-05T09:00:00+01:00"),
            op(SUBSCRIBED, "-200", "2026-02-01T23:30:00+01:00"),
            op(CANCELLED, "200", "2026-02-10T09:00:00+01:00"),
        ];
        let records = [record("1000", false, vec![paid("2026-06-01", "400")])];
        let curve = curve(&operations, &records, day("2026-12-15")).unwrap();
        assert_eq!(
            values(&curve),
            vec![
                (day("2026-01-05"), d("1000")),
                // Late in the evening, Paris time: still the 1st.
                (day("2026-02-01"), d("1200")),
                (day("2026-02-10"), d("1000")),
                (day("2026-06-01"), d("600")),
            ]
        );
    }

    #[test]
    fn a_finished_loan_short_of_its_capital_loses_the_rest_on_its_last_payment() {
        let operations = [op(SUBSCRIBED, "-500", "2025-03-01T10:00:00+01:00")];
        let records = [record(
            "500",
            true,
            vec![paid("2026-01-10", "100"), paid("2026-04-10", "300")],
        )];
        let curve = curve(&operations, &records, day("2026-12-15")).unwrap();
        assert_eq!(at(&curve, "2026-01-10"), Some(d("400")));
        assert_eq!(at(&curve, "2026-04-10"), Some(d("0")));
        assert_eq!(refusal(&curve, Decimal::ZERO), None);
    }

    #[test]
    fn a_running_loan_short_of_its_capital_loses_nothing_yet() {
        let operations = [op(SUBSCRIBED, "-500", "2025-03-01T10:00:00+01:00")];
        let records = [record("500", false, vec![paid("2026-01-10", "100")])];
        let curve = curve(&operations, &records, day("2026-12-15")).unwrap();
        assert_eq!(values(&curve).last().map(|p| p.1), Some(d("400")));
    }

    #[test]
    fn failed_operations_and_days_after_today_are_left_out() {
        let mut failed = op(SUBSCRIBED, "-300", "2026-03-01T10:00:00+01:00");
        failed.succeeded = false;
        let operations = [op(SUBSCRIBED, "-500", "2026-01-01T10:00:00+01:00"), failed];
        let records = [record("500", false, vec![paid("2027-01-10", "100")])];
        let curve = curve(&operations, &records, day("2026-12-15")).unwrap();
        assert_eq!(values(&curve), vec![(day("2026-01-01"), d("500"))]);
    }

    #[test]
    fn returned_capital_counts_the_day_the_wallet_got_it() {
        let mut repayment = op(REPAID, "450", "2026-06-02T09:00:00+02:00");
        repayment.project = Some("Alpha 🏠".to_owned());
        repayment.instalment_number = Some(1);
        let operations = [
            op(SUBSCRIBED, "-1000", "2026-01-05T09:00:00+01:00"),
            repayment,
        ];
        let records = [record("1000", false, vec![paid("2026-06-01", "400")])];
        let curve = curve(&operations, &records, day("2026-12-15")).unwrap();
        assert_eq!(at(&curve, "2026-06-01"), None);
        assert_eq!(at(&curve, "2026-06-02"), Some(d("600")));
    }

    #[test]
    fn a_finished_loan_that_paid_nothing_back_is_lost_at_its_maturity() {
        let operations = [op(SUBSCRIBED, "-300", "2025-03-01T10:00:00+01:00")];
        let mut lost = record("300", true, vec![]);
        lost.maturity_on = Some(day("2026-03-01"));
        let curve = curve(&operations, &[lost], day("2026-12-15")).unwrap();
        assert_eq!(at(&curve, "2026-03-01"), Some(d("0")));
    }

    #[test]
    fn capital_returned_outside_the_schedule_is_refused() {
        let operations = [op(SUBSCRIBED, "-1000", "2026-01-05T09:00:00+01:00")];
        let mut early = record("1000", true, vec![paid("2026-09-01", "400")]);
        early.capital_repaid_eur = d("1000");
        assert!(curve(&operations, &[early], day("2026-12-15")).is_err());
    }

    #[test]
    fn a_curve_more_than_a_cent_from_today_or_below_zero_is_refused() {
        let curve = days(&[("2026-01-01", "500.00")]);
        assert_eq!(refusal(&curve, d("500.01")), None);
        assert!(refusal(&curve, d("500.02")).is_some());
        let negative = days(&[("2026-01-01", "-10"), ("2026-02-01", "0")]);
        assert!(refusal(&negative, Decimal::ZERO).is_some());
    }

    #[test]
    fn a_ledger_walks_back_from_today_one_closing_value_a_day() {
        let entries = [
            (day("2026-01-02"), d("1000")),
            (day("2026-01-05"), d("-500")),
            (day("2026-01-05"), d("30")),
            (day("2027-01-01"), d("99")),
        ];
        let walked = walk_back(entries, d("530"), day("2026-12-15"));
        assert_eq!(
            values(&walked),
            vec![
                (day("2026-01-02"), d("1000")),
                (day("2026-01-05"), d("530"))
            ]
        );
        let flow = walked[&day("2026-01-05")].1;
        assert_eq!(
            (flow.net, flow.up, flow.down),
            (d("-470"), d("30"), d("-500"))
        );
    }

    #[test]
    fn a_repayment_on_a_project_two_loans_share_dates_neither() {
        let mut repayment = op(REPAID, "450", "2026-06-02T09:00:00+02:00");
        repayment.project = Some("Alpha".to_owned());
        repayment.instalment_number = Some(1);
        let operations = [
            op(SUBSCRIBED, "-1500", "2026-01-05T09:00:00+01:00"),
            repayment,
        ];
        let records = [
            record("1000", false, vec![paid("2026-06-01", "400")]),
            record("500", false, vec![paid("2026-06-15", "100")]),
        ];
        let curve = curve(&operations, &records, day("2026-12-15")).unwrap();
        assert_eq!(at(&curve, "2026-06-01"), Some(d("1100")));
        assert_eq!(at(&curve, "2026-06-02"), None);
        assert_eq!(at(&curve, "2026-06-15"), Some(d("1000")));
    }

    #[test]
    fn a_rank_paid_on_two_lines_or_two_days_keeps_each_line_s_payment_date() {
        // Two subscriptions to one project, merged into one loan: rank 1 paid on two lines, its
        // repayments reaching the wallet on two days.
        let mut first = op(REPAID, "200", "2026-06-01T09:00:00+02:00");
        first.project = Some("Alpha".to_owned());
        first.instalment_number = Some(1);
        let mut second = op(REPAID, "300", "2026-06-15T09:00:00+02:00");
        second.project = Some("Alpha".to_owned());
        second.instalment_number = Some(1);
        second.operation_id = "second".to_owned();
        let operations = [
            op(SUBSCRIBED, "-1000", "2026-01-05T09:00:00+01:00"),
            first,
            second,
        ];
        let records = [record(
            "1000",
            false,
            vec![paid("2026-05-31", "200"), paid("2026-06-14", "300")],
        )];
        let curve = curve(&operations, &records, day("2026-12-15")).unwrap();
        assert_eq!(at(&curve, "2026-05-31"), Some(d("800")));
        assert_eq!(at(&curve, "2026-06-01"), None);
        assert_eq!(at(&curve, "2026-06-14"), Some(d("500")));
    }

    #[test]
    fn a_loss_is_dated_on_the_last_payment_even_one_with_no_capital() {
        let operations = [op(SUBSCRIBED, "-500", "2025-03-01T10:00:00+01:00")];
        let mut interest_only = paid("2026-05-01", "0");
        interest_only.capital_eur = None;
        let mut lost = record("500", true, vec![interest_only]);
        lost.maturity_on = Some(day("2026-12-01"));
        let curve = curve(&operations, &[lost], day("2026-12-15")).unwrap();
        assert_eq!(at(&curve, "2026-05-01"), Some(d("0")));
        assert_eq!(at(&curve, "2026-12-01"), None);
    }

    #[test]
    fn a_wallet_walked_back_from_anything_but_empty_or_below_zero_is_refused() {
        let entries = [
            (day("2026-01-02"), d("1000")),
            (day("2026-01-05"), d("-500")),
        ];
        assert_eq!(
            wallet_refusal(&walk_back(entries, d("500"), day("2026-12-15"))),
            None
        );
        // A top-up edited from 1000 to 100: the walk starts at 900.
        let edited = [
            (day("2026-01-02"), d("100")),
            (day("2026-01-05"), d("-500")),
        ];
        assert!(wallet_refusal(&walk_back(edited, d("500"), day("2026-12-15"))).is_some());
        // Spent before it came in: below zero on the way.
        let early = [
            (day("2026-01-02"), d("-500")),
            (day("2026-01-05"), d("1000")),
        ];
        assert!(wallet_refusal(&walk_back(early, d("500"), day("2026-12-15"))).is_some());
        assert_eq!(wallet_refusal(&Days::new()), None);
        // Reconciled by the sidecar within 5 cents: opening 3 cents off still fits, 6 does not.
        let near = [(day("2026-01-02"), d("499.97"))];
        assert_eq!(
            wallet_refusal(&walk_back(near, d("500"), day("2026-12-15"))),
            None
        );
        let off = [(day("2026-01-02"), d("499.94"))];
        assert!(wallet_refusal(&walk_back(off, d("500"), day("2026-12-15"))).is_some());
    }

    fn stored(points: &[(&str, &str, bool)]) -> BTreeMap<NaiveDate, Stored> {
        points
            .iter()
            .enumerate()
            .map(|(id, (on, balance, live))| {
                let point = Stored {
                    id: id as i64,
                    balance: d(balance),
                    live: *live,
                    manual: false,
                };
                (day(on), point)
            })
            .collect()
    }

    #[test]
    fn a_point_read_live_must_fit_and_any_other_is_replaced() {
        let walked = walk_back(
            [
                (day("2026-01-02"), d("1000")),
                (day("2026-01-05"), d("450")),
            ],
            d("1450"),
            day("2026-12-15"),
        );
        let today = day("2026-12-15");
        // Read on the 5th before the repayment landed: 1 000 fits that day.
        let partway = stored(&[("2026-01-05", "1000", true)]);
        assert_eq!(misfits(&walked, &partway, today), Ok(vec![]));
        // A quiet day after it must hold the closing value: read live, it stops the rebuild.
        assert!(misfits(&walked, &stored(&[("2026-01-06", "1000", true)]), today).is_err());
        // Written after its day (a fill, a migrated copy), a point must hold its day's closing
        // value, even on a day that moved; one that does not is replaced.
        let copied = stored(&[
            ("2026-01-05", "1000", false),
            ("2026-01-06", "1000", false),
            ("2026-01-07", "1450", false),
        ]);
        assert_eq!(
            replaced_days(misfits(&walked, &copied, today)),
            Ok(vec![day("2026-01-05"), day("2026-01-06")])
        );
        // Today's point is the import's own, a point before the first move is not checked.
        let outside = stored(&[("2025-12-01", "7", true), ("2026-12-15", "7", true)]);
        assert_eq!(misfits(&walked, &outside, today), Ok(vec![]));
    }

    fn replaced_days(found: Result<Vec<Misfit>, String>) -> Result<Vec<NaiveDate>, String> {
        found.map(|all| all.into_iter().map(|m| m.day).collect())
    }

    /// 1 000 lent on 2 January, 300 back on 1 March, then nothing: LPB later calls the loan
    /// finished, and its 700 left is lost on its last payment, 1 March.
    fn a_loss_stated_later() -> Days {
        let lost = record("1000", true, vec![paid("2026-03-01", "300")]);
        let ops = [op(SUBSCRIBED, "-1000", "2026-01-02T10:00:00+01:00")];
        curve(&ops, &[lost], day("2026-12-15")).unwrap()
    }

    #[test]
    fn a_point_a_sync_read_before_a_later_loss_is_replaced_but_never_one_typed_by_hand() {
        let days = a_loss_stated_later();
        let today = day("2026-12-15");
        assert_eq!(at(&days, "2026-03-01"), Some(d("0")));
        // Read live on 1 April while LPB still counted the 700 owed: the loss explains it.
        let read = stored(&[("2026-04-01", "700", true)]);
        assert_eq!(
            misfits(&days, &read, today),
            Ok(vec![Misfit {
                day: day("2026-04-01"),
                was: d("700"),
                closing: d("0"),
                live: true,
            }])
        );
        // Typed by hand, the same point stops the rebuild.
        let mut typed = read.clone();
        typed.values_mut().for_each(|p| p.manual = true);
        assert!(misfits(&days, &typed, today).is_err());
        // Not the sum of some losses dated up to its day, or below the range: none explains it.
        assert!(misfits(&days, &stored(&[("2026-04-01", "700.02", true)]), today).is_err());
        assert!(misfits(&days, &stored(&[("2026-04-01", "50", true)]), today).is_err());
        assert!(misfits(&days, &stored(&[("2026-04-01", "-5", true)]), today).is_err());
        // Before the loss's day, no loss counts yet.
        assert!(misfits(&days, &stored(&[("2026-02-01", "1700", true)]), today).is_err());
    }

    #[test]
    fn only_the_sum_of_some_losses_before_the_day_explains_a_gap() {
        let lost = |amount: &str| {
            (
                d("0"),
                Flow {
                    lost: d(amount),
                    ..Flow::default()
                },
            )
        };
        let days: Days = [
            (day("2026-02-01"), lost("700")),
            (day("2026-05-01"), lost("200")),
        ]
        .into_iter()
        .collect();
        let on = day("2026-06-01");
        let quiet = |balance: &str| losses_explain(&days, on, d(balance), d("600"), d("600"));
        for balance in ["800", "1300", "1500", "1499.99"] {
            assert!(quiet(balance), "{balance}");
        }
        for balance in ["603.47", "1100", "1700"] {
            assert!(!quiet(balance), "{balance}");
        }
        // On a day that moved, the point may sit anywhere in the day's range once a loss is off.
        assert!(losses_explain(&days, on, d("1300"), d("600"), d("900")));
        assert!(losses_explain(&days, on, d("1550"), d("600"), d("900")));
        assert!(!losses_explain(&days, on, d("1850"), d("600"), d("900")));
        // A loss dated on the point's day or after it is not one LPB stated later.
        assert!(!losses_explain(
            &days,
            day("2026-05-01"),
            d("800"),
            d("600"),
            d("600")
        ));
        assert!(!losses_explain(
            &days,
            day("2026-03-01"),
            d("800"),
            d("600"),
            d("600")
        ));
    }

    #[test]
    fn many_losses_are_tried_within_a_bound_and_past_it_explain_nothing() {
        // Sixty losses of 1.00 to 60.00 €, one a day: 2^60 subsets, but only the sums up to the gap
        // are kept, deduplicated, so a small gap is found at once.
        let days: Days = (1..=60)
            .map(|n| {
                let flow = Flow {
                    lost: Decimal::from(n),
                    ..Flow::default()
                };
                (day("2026-01-01") + chrono::Days::new(n), (d("0"), flow))
            })
            .collect();
        let on = day("2026-06-01");
        assert!(!losses_explain(&days, on, d("612.50"), d("600"), d("600")));
        assert!(losses_explain(&days, on, d("612"), d("600"), d("600")));
        assert!(losses_explain(&days, on, d("1800"), d("600"), d("600")));
        // Sixty losses whose sums never repeat (powers of two cents) fill the bound before the
        // gap they would match: the point counts as unexplained, and the rebuild stops.
        let apart: Days = (0..60)
            .map(|n| {
                let flow = Flow {
                    lost: Decimal::new(1_i64 << n.min(40), 2) + Decimal::new(n, 4),
                    ..Flow::default()
                };
                (
                    day("2026-01-01") + chrono::Days::new(n as u64),
                    (d("0"), flow),
                )
            })
            .collect();
        let all: Decimal = apart.values().map(|(_, f)| f.lost).sum();
        assert!(!losses_explain(
            &apart,
            on,
            d("600") + all,
            d("600"),
            d("600")
        ));
    }
}
