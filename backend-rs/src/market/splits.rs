//! Share splits as Yahoo publishes them, stored by ticker (docs/features/share-splits.md). Yahoo
//! adjusts its past prices for a split whatever the window asked, but lists the split only when
//! its date falls inside that window: a reading counts only when it runs up to today.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use rust_decimal::Decimal;
use serde_json::{Map, Value};

use super::metals;
use super::num::{json_decimal, json_i64};
use super::yahoo::YahooFinance;
use crate::AppState;
use crate::db::{AsDbHandle, Db, DbExec, DbFromRow};
use crate::error::AppResult;
use crate::ledger::model::AccountType;

/// A ticker the pass asked for less than this ago is fresh. Short, so that a
/// pass made up during the week does not make the next one skip its tickers.
pub const REFRESH_AFTER: chrono::Duration = chrono::Duration::hours(12);
/// Readings in a row that leave a stored split out before it is doubted.
pub const MISSED_READS_BEFORE_DOUBT: i32 = 2;
/// Yahoo may move an event by a few days: a split this close to a stored one is the same one.
const SAME_EVENT_DAYS: i64 = 5;
/// A company does not repeat a ratio within a month: one missing and one listed are one event.
const SAME_RATIO_DAYS: i64 = 31;
/// An answer waits for its exchange rate at most this long before it is recorded. One received
/// longer than this before the last one means that the clock was set back.
const LATE_ANSWER: chrono::Duration = chrono::Duration::hours(1);
const PACING: Duration = Duration::from_millis(500);

/// One split: `numerator` new shares for `denominator` old ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub ex_date: NaiveDate,
    pub numerator: Decimal,
    pub denominator: Decimal,
}

/// A stored split.
#[derive(Debug, Clone, PartialEq, DbFromRow)]
pub struct StoredSplit {
    pub id: i64,
    pub ticker: String,
    pub ex_date: NaiveDate,
    pub numerator: Decimal,
    pub denominator: Decimal,
    pub doubtful: bool,
    pub missed_reads: i32,
    /// The day of the last reading that covered it, or cast doubt on it.
    pub read_on: NaiveDate,
}

/// The splits of one chart answer, the first day it can vouch for, and when it was received: what
/// is done with it afterwards (an exchange rate, say) may end on a later day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitReading {
    pub from: NaiveDate,
    pub read_at: DateTime<Utc>,
    pub splits: Vec<Split>,
}

/// What the yearly backfill of an ISIN covers at least: twelve months, less the days before its
/// first bar.
const FULL_ISIN_HISTORY_DAYS: i64 = 330;

/// What a reading was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// Some days of prices, by a backfill.
    Window,
    /// Everything since the first trade, on that day, by the weekly pass.
    SinceFirstTrade(NaiveDate),
    /// The history of a line known by its ISIN, by its backfill: a year, or since a recent first
    /// trade. Nothing else reads that key.
    IsinHistory,
}

/// The splits a chart lists, by date. None when the list is there but is no list, or when one of
/// them has no readable date or ratio: the answer is then no reading at all, never "no split".
/// Yahoo dates an event at the market open: its day is the exchange's, not the UTC one, which is
/// the day before in Sydney. Two events of one day (a split and a spin-off) are one ratio: the
/// prices are adjusted for both. A split announced for a later day is left for a later reading.
pub(super) fn parse(chart: &Value, now: DateTime<Utc>) -> Option<Vec<Split>> {
    // As the columns hold it, NUMERIC(20, 8): what is read again must equal what was stored.
    let ratio = |event: &Value, key: &str| {
        event
            .get(key)
            .and_then(json_decimal)
            .map(|n| n.round_dp(8))
            .filter(|n| storable(*n))
    };
    let offset = chart
        .pointer("/meta/gmtoffset")
        .and_then(json_i64)
        .unwrap_or(0);
    let day_at = |epoch: i64| {
        DateTime::from_timestamp(epoch.checked_add(offset)?, 0).map(|t| t.date_naive())
    };
    let today = day_at(now.timestamp());
    let mut by_date: BTreeMap<NaiveDate, Vec<Split>> = BTreeMap::new();
    let listed = match object_or_absent(chart.get("events"))? {
        Some(events) => object_or_absent(events.get("splits"))?,
        None => None,
    };
    for event in listed.into_iter().flat_map(Map::values) {
        let ex_date = event.get("date").and_then(json_i64).and_then(day_at)?;
        // Not read at all: what Yahoo says of it may still change.
        if today.is_some_and(|today| ex_date > today) {
            continue;
        }
        let split = Split {
            ex_date,
            numerator: ratio(event, "numerator")?,
            denominator: ratio(event, "denominator")?,
        };
        let day = by_date.entry(split.ex_date).or_default();
        if !day.iter().any(|known| known.same_ratio(&split)) {
            day.push(split);
        }
    }
    let product = |a: Decimal, b: Decimal| {
        a.checked_mul(b)
            .map(|n| n.round_dp(8))
            .filter(|n| storable(*n))
    };
    let mut splits = Vec::new();
    for day in by_date.into_values() {
        let mut events = day.into_iter();
        let mut all = events.next()?;
        for one in events {
            all.numerator = product(all.numerator, one.numerator)?;
            all.denominator = product(all.denominator, one.denominator)?;
        }
        splits.push(all);
    }
    Some(splits)
}

/// A field that must hold an object: Some(None) when it is absent, None when it is something else.
fn object_or_absent(field: Option<&Value>) -> Option<Option<&Map<String, Value>>> {
    match field {
        None | Some(Value::Null) => Some(None),
        Some(found) => found.as_object().map(Some),
    }
}

/// Whether NUMERIC(20, 8) holds it as a ratio's term.
fn storable(n: Decimal) -> bool {
    n > Decimal::ZERO && n < Decimal::from(1_000_000_000_000_i64)
}

/// The stored splits of the tickers, by ticker then date.
pub async fn of_tickers<'e>(
    db: impl DbExec<'e>,
    tickers: &[String],
) -> sqlx::Result<Vec<StoredSplit>> {
    crate::db::query_as(
        "SELECT id, ticker, ex_date, numerator, denominator, doubtful, missed_reads, read_on \
         FROM price_split WHERE ticker = ANY($1) ORDER BY ticker, ex_date",
    )
    .bind(tickers)
    .fetch_all(db)
    .await
}

/// What was established for a ticker before the current reading.
#[derive(DbFromRow)]
struct Established {
    checked_from: Option<NaiveDate>,
    checked_at: Option<DateTime<Utc>>,
}

impl Split {
    /// 2 for 1 and 4 for 2 are one ratio.
    fn same_ratio(&self, other: &Split) -> bool {
        self.numerator * other.denominator == other.numerator * self.denominator
    }

    /// The same event, listed with another date.
    fn same_event(&self, other: &Split) -> bool {
        self.same_ratio(other) && self.days_from(other) <= SAME_EVENT_DAYS
    }

    /// Whether this listed event may be what became of a stored split Yahoo no longer lists.
    fn may_replace(&self, stored: &Split) -> bool {
        let days = self.days_from(stored);
        days <= SAME_EVENT_DAYS || self.same_ratio_nearby(stored)
    }

    fn same_ratio_nearby(&self, stored: &Split) -> bool {
        self.same_ratio(stored) && self.days_from(stored) <= SAME_RATIO_DAYS
    }

    fn days_from(&self, other: &Split) -> i64 {
        (self.ex_date - other.ex_date).num_days().abs()
    }
}

impl StoredSplit {
    fn split(&self) -> Split {
        Split {
            ex_date: self.ex_date,
            numerator: self.numerator,
            denominator: self.denominator,
        }
    }
}

/// Stores what one reading up to today says about `ticker`. A stored split follows Yahoo's date
/// and ratio, but any contradiction marks it doubtful: another ratio, two readings in a row on
/// different days without it ([`MISSED_READS_BEFORE_DOUBT`]), or one reading that lists a
/// possible replacement instead. A reading on a later day that lists it as stored clears the
/// doubt. An answer received just before the last one recorded is ignored ([`LATE_ANSWER`]). The
/// days are those of `zone`, the application's, as the first day of a reading is.
pub async fn record(
    db: &Db,
    zone: Tz,
    ticker: &str,
    reading: &SplitReading,
    asked: Asked,
) -> sqlx::Result<()> {
    let day_of = |at: DateTime<Utc>| at.with_timezone(&zone).date_naive();
    let today = day_of(reading.read_at);
    // An ISIN says what a member holds: it stays out of the logs, as in the price service.
    let label = if crate::ledger::instrument::is_isin(ticker) {
        "an ISIN line"
    } else {
        ticker
    };
    let mut tx = db.begin().await?;
    // Written first: it serialises two readings of one ticker on both engines.
    let before: Established = crate::db::query_as(
        "INSERT INTO price_split_check (ticker) VALUES ($1) \
         ON CONFLICT (ticker) DO UPDATE SET ticker = EXCLUDED.ticker \
         RETURNING checked_from, checked_at",
    )
    .bind(ticker)
    .fetch_one(&mut tx)
    .await?;
    // Two answers may be recorded in the other order. The older one is dropped, even when it covers
    // a longer period: the weekly pass reads that again, while old data could undo a correction.
    if before
        .checked_at
        .is_some_and(|at| at > reading.read_at && at - reading.read_at < LATE_ANSWER)
    {
        return tx.commit().await;
    }
    // A reading that starts after the day of the last one leaves a hole, and the period known before
    // stays as it was, unless what was read can stand for it. For the weekly pass, that is when the
    // line was first traded after its last reading: it would otherwise never be read up to today.
    // Traded before it, the chart should have joined the period: it is cut short. The weekly pass
    // never reads an ISIN: its own backfill starts the period again, when it covers as
    // many days, or a year.
    let from = match (before.checked_from, before.checked_at) {
        (Some(known), Some(at)) if reading.from <= day_of(at) => Some(known.min(reading.from)),
        (Some(known), Some(at)) => {
            let last = day_of(at);
            let starts_again = match asked {
                Asked::Window => false,
                Asked::SinceFirstTrade(first_day) => first_day > last,
                Asked::IsinHistory => {
                    (today - reading.from).num_days()
                        >= (last - known).num_days().min(FULL_ISIN_HISTORY_DAYS)
                }
            };
            starts_again.then_some(reading.from)
        }
        _ => Some(reading.from),
    };
    if let Some(from) = from {
        crate::db::query(
            "UPDATE price_split_check SET checked_from = $2, checked_at = $3 WHERE ticker = $1",
        )
        .bind(ticker)
        .bind(from)
        .bind(reading.read_at)
        .execute(&mut tx)
        .await?;
    }

    let stored = of_tickers(&mut tx.as_handle(), &[ticker.to_owned()]).await?;
    // Each listed event answers for one stored split at most: first the very same one, then the
    // same event with a moved date, then another ratio on the very same day. A trusted row is
    // served before a doubtful one, which may be what the event was before it moved. No row moves
    // to a date another one holds: that other row takes the event instead.
    let held_by_another =
        |date: NaiveDate, id: i64| stored.iter().any(|k| k.id != id && k.ex_date == date);
    let mut order: Vec<&StoredSplit> = stored.iter().collect();
    order.sort_by_key(|k| k.doubtful);
    let mut listed = reading.splits.clone();
    let mut matched: HashMap<i64, Split> = HashMap::new();
    for within in [0, SAME_EVENT_DAYS] {
        for known in &order {
            let split = known.split();
            let nearest = (0..listed.len())
                .filter(|i| listed[*i].same_ratio(&split) && listed[*i].days_from(&split) <= within)
                .filter(|i| !held_by_another(listed[*i].ex_date, known.id))
                .min_by_key(|i| listed[*i].days_from(&split));
            if let Some(i) = nearest.filter(|_| !matched.contains_key(&known.id)) {
                matched.insert(known.id, listed.remove(i));
            }
        }
    }
    for known in &order {
        let same_day = listed.iter().position(|s| s.ex_date == known.ex_date);
        if let Some(i) = same_day.filter(|_| !matched.contains_key(&known.id)) {
            matched.insert(known.id, listed.remove(i));
        }
    }
    // What is left is new, except an event listed twice a day or so apart.
    let mut new: Vec<Split> = Vec::new();
    for split in listed {
        if !matched.values().chain(&new).any(|k| k.same_event(&split)) {
            new.push(split);
        }
    }

    // Only what this reading brought, changed or brought back may be what became of a split of
    // another ratio it leaves out: an event listed as it was stored and trusted says nothing about
    // its neighbour. The same ratio within a month is one event, whichever way it is listed.
    let changed: Vec<Split> = stored
        .iter()
        .filter_map(|known| {
            let seen = matched.get(&known.id)?;
            let steady = !known.doubtful
                && known.missed_reads == 0
                && seen.ex_date == known.ex_date
                && seen.same_ratio(&known.split());
            (!steady).then_some(*seen)
        })
        .chain(new.iter().copied())
        .collect();
    for known in &stored {
        let before = known.split();
        let mut after = known.clone();
        let first_today = known.read_on != today;
        match matched.get(&known.id) {
            Some(seen) => {
                after.missed_reads = 0;
                after.read_on = today;
                if !seen.same_ratio(&before) {
                    after.numerator = seen.numerator;
                    after.denominator = seen.denominator;
                    after.doubtful = true;
                } else if first_today && seen.ex_date == known.ex_date {
                    // Listed as stored, on a later day. A moved date is confirmed by the next one.
                    after.doubtful = false;
                }
                after.ex_date = seen.ex_date;
            }
            // Out of the window asked: the reading says nothing about it, unless it brings a new
            // event that may be this one. That day cannot clear the doubt it brought.
            None if known.ex_date < reading.from => {
                if new.iter().any(|n| n.may_replace(&before)) {
                    after.doubtful = true;
                    after.read_on = today;
                }
            }
            None => {
                after.read_on = today;
                // At most one a day: two restarts in a minute are one piece of evidence.
                if first_today || known.missed_reads == 0 {
                    after.missed_reads = known.missed_reads.saturating_add(1);
                }
                let replaced = changed.iter().any(|n| n.may_replace(&before))
                    || matched.values().any(|n| n.same_ratio_nearby(&before));
                after.doubtful |= replaced || after.missed_reads >= MISSED_READS_BEFORE_DOUBT;
            }
        }
        if after == *known {
            continue;
        }
        if after.doubtful && !known.doubtful {
            tracing::warn!(
                "Split of {label} on {} is now in doubt: Yahoo changed or withdrew it",
                known.ex_date
            );
        }
        crate::db::query(
            "UPDATE price_split SET ex_date = $2, numerator = $3, denominator = $4, \
             doubtful = $5, missed_reads = $6, read_on = $7 WHERE id = $1",
        )
        .bind(known.id)
        .bind(after.ex_date)
        .bind(after.numerator)
        .bind(after.denominator)
        .bind(after.doubtful)
        .bind(after.missed_reads)
        .bind(after.read_on)
        .execute(&mut tx)
        .await?;
    }
    for split in &new {
        let inserted = crate::db::query(
            "INSERT INTO price_split \
             (ticker, ex_date, numerator, denominator, read_on, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (ticker, ex_date) DO NOTHING",
        )
        .bind(ticker)
        .bind(split.ex_date)
        .bind(split.numerator)
        .bind(split.denominator)
        .bind(today)
        .bind(reading.read_at)
        .execute(&mut tx)
        .await?
        .rows_affected();
        // Not expected: once the rows above have moved, the date of every new event is free.
        if inserted == 0 {
            tracing::warn!(
                "Split of {label} on {} not stored: its date is taken",
                split.ex_date
            );
            continue;
        }
        tracing::info!(
            "Recorded a {}-for-{} split of {label} on {}",
            split.numerator.normalize(),
            split.denominator.normalize(),
            split.ex_date
        );
    }
    tx.commit().await
}

#[derive(DbFromRow)]
struct Traded {
    ticker: String,
    first_day: NaiveDate,
}

#[derive(DbFromRow)]
struct Checked {
    ticker: String,
    last_pass_at: Option<DateTime<Utc>>,
}

/// Reads the splits of at most `limit` traded tickers not asked for since [`REFRESH_AFTER`], from
/// their first trade. The instrument a traded line follows (price aliases, #1034) counts as
/// traded: the replay takes its prices. So does a line brought in by an untyped movement of
/// shares (an exchange or a conversion), which the replay counts too. Left out: a ticker the coin
/// registry knows, priced by CoinGecko, and the lines of accounts never priced from market
/// quotes, whose codes may be another company's symbol. Never asked goes first, held before sold
/// (what a held line follows is held), then the longest unread. Stops as soon as the Yahoo
/// cooldown is armed. Returns how many were read.
pub async fn refresh_stale(state: &AppState, limit: usize) -> AppResult<usize> {
    let cooldown = state.market.cooldown();
    if cooldown.active() {
        tracing::warn!("Split pass skipped: Yahoo cooldown armed");
        return Ok(0);
    }
    let traded: Vec<Traded> = crate::db::query_as(
        "SELECT traded.ticker, MIN(traded.date) AS first_day FROM ( \
         SELECT UPPER(t.ticker) AS ticker, t.date, t.account_id, t.tx_type, t.quantity FROM \"transaction\" t \
         JOIN account a ON a.id = t.account_id \
         WHERE (a.provider IS NULL OR NOT (a.provider = ANY($2))) \
         AND (a.is_manual = true OR a.external_account_id IS NULL \
              OR SUBSTR(a.external_account_id, 1, LENGTH($3)) <> $3) \
         UNION ALL \
         SELECT UPPER(p.target), t.date, t.account_id, t.tx_type, t.quantity FROM \"transaction\" t \
         JOIN account a ON a.id = t.account_id \
         JOIN price_alias p ON p.member_id = a.member_id AND UPPER(p.ticker) = UPPER(t.ticker) \
         ) traded JOIN account a ON a.id = traded.account_id \
         WHERE traded.ticker IS NOT NULL AND a.deleted_at IS NULL AND a.type <> $1::account_type \
         AND (traded.tx_type IN ('BUY', 'SELL') \
         OR (traded.tx_type IS NULL AND traded.quantity IS NOT NULL)) \
         AND traded.ticker NOT IN (SELECT UPPER(c.ticker) FROM crypto_asset c) \
         GROUP BY traded.ticker",
    )
    .bind(AccountType::Crypto)
    .bind(crate::ledger::providers::NEVER_MARKET_PRICED)
    .bind(crate::ledger::model::LINXEA_EXTERNAL_ID_PREFIX)
    .fetch_all(&state.db)
    .await?;
    let known: HashMap<String, Checked> =
        crate::db::query_as::<Checked>("SELECT ticker, last_pass_at FROM price_split_check")
            .fetch_all(&state.db)
            .await?
            .into_iter()
            .map(|c| (c.ticker.clone(), c))
            .collect();
    // The instrument a held line follows values that line: it is held too.
    let followed: Vec<String> = crate::db::query_scalar(
        "SELECT DISTINCT UPPER(p.target) FROM account_holding h \
         JOIN account a ON a.id = h.account_id \
         JOIN price_alias p ON p.member_id = a.member_id AND UPPER(p.ticker) = UPPER(h.ticker) \
         WHERE a.deleted_at IS NULL",
    )
    .fetch_all(&state.db)
    .await?;
    let held: HashSet<String> = crate::ledger::holdings::distinct_market_priced_tickers(&state.db)
        .await?
        .into_iter()
        .map(|t| t.to_uppercase())
        .chain(followed)
        .collect();
    let now = state.clock.now();
    let today = state.clock.today();
    let mut due: Vec<Traded> = traded
        .into_iter()
        .filter(|t| {
            // A trade typed for a later day has no period to read yet. EUR is cash, as for prices.
            t.first_day <= today
                && t.ticker != "EUR"
                && YahooFinance::supports(&t.ticker)
                && !metals::supports(&t.ticker)
                && t.ticker.chars().count() <= 30
        })
        .filter(|t| {
            known
                .get(&t.ticker)
                .and_then(|c| c.last_pass_at)
                .is_none_or(|at| at <= now - REFRESH_AFTER)
        })
        .collect();
    due.sort_by_key(|t| {
        let last = known.get(&t.ticker).and_then(|c| c.last_pass_at);
        (last, !held.contains(&t.ticker), t.ticker.clone())
    });
    due.truncate(limit);
    let mut read = 0;
    for (attempt, line) in due.iter().enumerate() {
        if attempt > 0 {
            tokio::time::sleep(PACING).await;
        }
        // Armed by this pass, or by another reader of Yahoo meanwhile: nothing more is sent.
        if cooldown.active() {
            tracing::info!("Stopping the split pass: Yahoo cooldown armed");
            break;
        }
        let reading = state
            .market
            .yahoo()
            .split_history(&line.ticker, line.first_day)
            .await;
        let now = state.clock.now();
        match reading {
            Ok(reading) => {
                let (zone, asked) = (state.clock.zone(), Asked::SinceFirstTrade(line.first_day));
                match record(&state.db, zone, &line.ticker, &reading, asked).await {
                    Ok(()) => read += 1,
                    // Answered but not stored: it keeps its place.
                    Err(e) => {
                        tracing::warn!("Could not record the splits of {}: {e}", line.ticker);
                        continue;
                    }
                }
            }
            // Not the ticker's fault: it keeps its place.
            Err(_) if cooldown.active() => continue,
            Err(e) => tracing::warn!("Split lookup failed for {}: {e}", line.ticker),
        }
        if let Err(e) = note_pass(&state.db, &line.ticker, now).await {
            tracing::warn!("Could not note the split pass of {}: {e}", line.ticker);
        }
    }
    Ok(read)
}

/// Asked, answered or not: the ticker goes to the back of the queue.
async fn note_pass(db: &Db, ticker: &str, now: DateTime<Utc>) -> sqlx::Result<()> {
    crate::db::query(
        "INSERT INTO price_split_check (ticker, last_pass_at) VALUES ($1, $2) \
         ON CONFLICT (ticker) DO UPDATE SET last_pass_at = EXCLUDED.last_pass_at",
    )
    .bind(ticker)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}
