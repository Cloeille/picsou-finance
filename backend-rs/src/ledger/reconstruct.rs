//! BalanceHistoryReconstructor: rebuilds an account's past snapshots from its synced ledger,
//! since a sync writes one point dated today. It never overwrites an existing snapshot: a
//! same-date row is better evidence than a reconstruction, so it only fills holes. Manual rows
//! on a synced account are annotations (docs/features/manual-transactions.md): they never drive
//! the balance or the snapshot history, so the ledger walked here is the synced one only.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::db::{AsDbHandle, DbHandle};
use chrono::{DateTime, Days, NaiveDate, Utc};
use chrono_tz::Tz;
use http::StatusCode;
use rust_decimal::Decimal;
use unicode_normalization::UnicodeNormalization;

use super::cash_history::{self, CashByDay};
use super::decimal::{HALF_UP, divide};
use super::manual_ledger::to_eur_or_fail;
use super::model::{Account, AccountHolding, AccountType, Transaction, TransactionType};
use super::price_basis::{self, Basis};
use super::prices::{PriceNeeds, PriceRead};
use super::snapshots::{self, NewSnapshot};
use super::transactions;
use crate::AppState;
use crate::error::{AppError, AppResult};

mod drawn;
mod gaps;
pub use drawn::correct_drawn_history;
pub use gaps::{UnpricedLine, unpriced_lines};

/// Rebuilds the holes of one account's history inside the caller's transaction: a failed
/// reconstruction rolls back with the import. `balance_as_of_eur` is the balance recorded at
/// `as_of`; only ledger rows dated on or before `as_of` are walked back from it. Returns how many
/// snapshots were created.
pub async fn reconstruct(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    balance_as_of_eur: Decimal,
    as_of: NaiveDate,
    now: DateTime<Utc>,
    zone: Tz,
) -> AppResult<usize> {
    let no_cash = BTreeMap::new();
    reconstruct_with_cash(
        conn,
        account,
        prices,
        balance_as_of_eur,
        as_of,
        now,
        zone,
        &no_cash,
    )
    .await
}

/// [`reconstruct`], adding to each replayed securities day the account's cash that day, as the
/// provider reported it: the last entry of `cash` on or before the day (none before the first).
/// For a broker whose cash sits in the same account (IBKR's Cash Report), so the history meets
/// today's balance, which counts the cash too.
#[allow(clippy::too_many_arguments)]
pub async fn reconstruct_with_cash(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    balance_as_of_eur: Decimal,
    as_of: NaiveDate,
    now: DateTime<Utc>,
    zone: Tz,
    cash_by_day: &BTreeMap<NaiveDate, Decimal>,
) -> AppResult<usize> {
    let ledger = transactions::find_synced_by_account(&mut *conn, account.id, None).await?;
    reconstruct_with_ledger(
        conn,
        account,
        prices,
        &ledger,
        balance_as_of_eur,
        as_of,
        now,
        zone,
        cash_by_day,
    )
    .await
}

/// Draws the account's securities days again with the cash of each day: for days drawn before
/// their cash was known (IBKR's Cash Report broken out by day, stored after those days were
/// drawn), up to the day before `as_of` only. Replayed from the later of `as_of` and the day of
/// the account's last sync, as a price alias rebuild is: the stored holdings are the positions of
/// that sync, and an older anchor would leave today's unpriced lines out of every day. Only the
/// rows a reconstruction wrote are redrawn ([`persist_replacing`]), never removed: the day's own
/// sync points and MANUAL rows stay as they were, a day the replay no longer draws keeps its row,
/// and the holes are filled.
pub async fn redraw_with_cash(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    as_of: NaiveDate,
    now: DateTime<Utc>,
    zone: Tz,
    cash_by_day: &BTreeMap<NaiveDate, Decimal>,
) -> AppResult<Redrawn> {
    if !matches!(
        account.account_type,
        AccountType::Pea | AccountType::CompteTitres
    ) {
        return Ok(Redrawn::NoReplay);
    }
    let ledger = transactions::find_synced_by_account(&mut *conn, account.id, None).await?;
    if ledger.is_empty() {
        return Ok(Redrawn::NoReplay);
    }
    let anchor = account.last_synced_at.map_or(as_of, |synced| {
        as_of.max(synced.with_timezone(&zone).date_naive())
    });
    let mut replay = securities(
        conn,
        account,
        prices,
        &ledger,
        anchor,
        zone,
        cash_by_day,
        Purpose::Redraw,
    )
    .await?;
    if replay.from.is_none() {
        return Ok(Redrawn::NoReplay);
    }
    // Never past `as_of`: a later day could miss its trades.
    replay.days.retain(|day| day.date < as_of);
    let (written, undrawn) =
        persist_replacing(conn, account, &replay, as_of, now, zone, false).await?;
    Ok(Redrawn::Drawn { written, undrawn })
}

/// Whether the account's synced ledger holds a purchase dated `as_of` or later, with the ticker
/// and quantity the replay needs: positions describing an earlier day lack it, and a replay
/// anchored on them would read it as shares gone. A later sale is counted by the anchor already.
pub async fn stores_a_purchase_from(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    as_of: NaiveDate,
) -> AppResult<bool> {
    let ledger = transactions::find_synced_by_account(&mut *conn, account_id, None).await?;
    Ok(ledger.iter().any(|tx| {
        tx.date >= as_of
            && tx.tx_type == Some(TransactionType::Buy)
            && tx.ticker.is_some()
            && tx.quantity.is_some()
    }))
}

/// What [`redraw_with_cash`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redrawn {
    /// No replay could run (not a securities account, no trade the replay accepts, no price).
    NoReplay,
    Drawn {
        /// Snapshots written: drawn again or filled.
        written: usize,
        /// Rows a reconstruction wrote on days the replay could not draw, kept as they were.
        undrawn: usize,
    },
}

/// Draws the past days of a securities account whose cash is known (`cash`: before this read,
/// after), from one replay: the holes are filled, and the days a reconstruction drew are brought to
/// the cash now known.
///
/// - The day's cash was not known: its securities are right as they were drawn, so it moves by the
///   cash, on value and basis alike. No price is needed. Except when a trade up to that day was
///   stored after it was drawn (its shares are not in the row), or when no day written with it
///   whose cash was not known either shows a gain or a loss: it may be another import's total,
///   cash included (Finary).
/// - The day's cash was known and changed: a movement was posted late, moved or withdrawn, and
///   shares may have moved with it.
///
/// In both exceptions the day takes the replay's figures. It keeps its own if the replay has none,
/// or if shares it held have left since without a trade and the replay values it otherwise.
///
/// No row is removed; a day before the first trade, a point a sync wrote on its own day and a MANUAL
/// row are not touched. Returns how many days were written, and the days kept: their figure still
/// counts the cash known before, which the caller stores for them ([`cash_history::keeping`]) so
/// that the next sync sees the difference again.
#[allow(clippy::too_many_arguments)]
async fn draw_with_cash(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    ledger: &[Transaction],
    as_of: NaiveDate,
    now: DateTime<Utc>,
    zone: Tz,
    (before, after): (&CashByDay, &CashByDay),
) -> AppResult<(usize, Vec<NaiveDate>)> {
    let trades: Vec<&Transaction> = ledger
        .iter()
        .filter(|tx| {
            matches!(
                tx.tx_type,
                Some(TransactionType::Buy | TransactionType::Sell)
            )
        })
        .collect();
    let Some(from) = trades.iter().map(|tx| tx.date).min() else {
        return Ok((0, Vec::new()));
    };
    let replay = securities(
        conn,
        account,
        prices,
        ledger,
        as_of,
        zone,
        after,
        Purpose::Redraw,
    )
    .await?;
    let replayed: HashMap<NaiveDate, &NewSnapshot> =
        replay.days.iter().map(|day| (day.date, day)).collect();
    let stored =
        snapshots::find_by_account_between(&mut *conn, account.id, from, as_of - Days::new(1))
            .await?;
    let known = |cash: &CashByDay, day: NaiveDate| cash.range(..=day).next().is_some();
    // Another import's totals (Finary) count the cash already. It writes them all at once, each with
    // its value for basis: days written together with one that shows a gain or a loss are ours. One
    // whose cash was known proves nothing: a total drawn again shows a gain too.
    let ours: HashSet<DateTime<Utc>> = stored
        .iter()
        .filter(|row| is_drawn(row, zone) && !known(before, row.date))
        .filter(|row| row.balance != row.invested_amount)
        .map(|row| row.created_at)
        .collect();
    let (mut corrected, mut kept) = (0, Vec::new());
    for row in stored
        .iter()
        .filter(|row| is_drawn(row, zone) && known(after, row.date))
    {
        let (was, is) = (
            cash_history::on(before, row.date),
            cash_history::on(after, row.date),
        );
        let was_known = known(before, row.date);
        let late_trade = || {
            trades
                .iter()
                .any(|tx| tx.date <= row.date && tx.created_at > row.created_at)
        };
        if was_known && was == is {
            continue;
        }
        let maybe_a_total = !ours.contains(&row.created_at);
        let figures = if was_known || late_trade() || maybe_a_total {
            // Shares gone since without a trade are taken off every past day: a replay that then
            // values the day's securities otherwise than they were drawn may be the wrong one,
            // unless only the basis of a price tells them apart.
            replayed
                .get(&row.date)
                .filter(|day| {
                    let drawn = row.balance - was;
                    !replay.trimmed.contains(&row.date)
                        || day.balance - is == drawn
                        || replay.before_basis.get(&row.date) == Some(&drawn)
                })
                .map(|day| (day.balance, day.invested_amount))
        } else {
            Some((row.balance + is, row.invested_amount + is))
        };
        let Some((balance, invested)) = figures else {
            kept.push(row.date);
            continue;
        };
        if (balance, invested) != (row.balance, row.invested_amount) {
            snapshots::update_amounts(&mut *conn, row.id, balance, invested).await?;
            corrected += 1;
        }
    }
    if !kept.is_empty() {
        tracing::warn!(
            "{} past day(s) of account {} could not be drawn again with the cash now known, and keep \
             their balance until they can be",
            kept.len(),
            account.id
        );
    }
    let taken: HashSet<NaiveDate> = stored.iter().map(|row| row.date).collect();
    let holes: Vec<NewSnapshot> = replay
        .days
        .iter()
        .filter(|day| !taken.contains(&day.date))
        .cloned()
        .collect();
    let filled = persist(conn, account, &holes, now).await?;
    Ok((corrected + filled, kept))
}

/// Whether a reconstruction drew a day of the account before `as_of`: a row
/// [`persist_replacing`] would redraw.
pub async fn has_drawn_days(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    as_of: NaiveDate,
    zone: Tz,
) -> AppResult<bool> {
    let stored = snapshots::find_by_account_between(
        &mut *conn,
        account_id,
        // NaiveDate::MIN is out of PostgreSQL's range.
        NaiveDate::from_ymd_opt(1900, 1, 1).expect("a valid date"),
        as_of - Days::new(1),
    )
    .await?;
    Ok(stored.iter().any(|row| is_drawn(row, zone)))
}

/// A row a reconstruction wrote: DERIVED and written after its day. A sync's point of the day is
/// DERIVED too, but written on that day.
pub(crate) fn is_drawn(row: &super::model::BalanceSnapshot, zone: Tz) -> bool {
    row.source == super::model::SnapshotSource::Derived
        && row.created_at.with_timezone(&zone).date_naive() > row.date
}

/// [`reconstruct_with_cash`] with the synced ledger already fetched: the sweep loads the ledgers
/// of all its accounts in one query instead of one query per account.
#[allow(clippy::too_many_arguments)]
async fn reconstruct_with_ledger(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    ledger: &[Transaction],
    balance_as_of_eur: Decimal,
    as_of: NaiveDate,
    now: DateTime<Utc>,
    zone: Tz,
    cash_by_day: &BTreeMap<NaiveDate, Decimal>,
) -> AppResult<usize> {
    // Only a ledger-summed balance can be walked back from the anchor; position-valued accounts
    // are replayed from their trades (securities) or skipped entirely.
    let securities_replay = matches!(
        account.account_type,
        AccountType::Pea | AccountType::CompteTitres
    );
    // Liabilities are skipped too: their rows include pending card lines that are not settled
    // movements, and walking them back would shift every earlier day permanently.
    if !securities_replay
        && (!account.account_type.is_ledger() || account.account_type.is_liability())
    {
        return Ok(0);
    }
    if ledger.is_empty() {
        return Ok(0);
    }
    let created = if securities_replay {
        securities(
            conn,
            account,
            prices,
            ledger,
            as_of,
            zone,
            cash_by_day,
            Purpose::Fill,
        )
        .await?
        .days
    } else {
        cash(conn, account, prices, ledger, balance_as_of_eur, as_of).await?
    };
    persist(conn, account, &created, now).await
}

/// Rebuilds the derived history of the member's synced securities accounts that hold or traded
/// `ticker`, after the price that line follows changed (price aliases, #1034): the reconstruction
/// only fills holes, so without this the days already drawn would keep the old prices. A line
/// sold or converted since is rebuilt too: its past days changed as well. Only an account the
/// replay can rebuild is touched (a PEA or securities account with a trade the replay accepts and
/// some price to draw with). Only the rows a reconstruction wrote are rebuilt
/// ([`persist_replacing`]): the bank's own daily balances and MANUAL rows stay as they were.
/// Each account runs in its own savepoint. Returns how many snapshots were written.
pub async fn rebuild_securities_history(
    state: &AppState,
    member_id: i64,
    ticker: &str,
) -> AppResult<usize> {
    let today = state.clock.today();
    let now = state.clock.now();
    let needs =
        super::valuation::currency_needs_of_member(&mut state.db.pool_handle(), member_id).await?;
    let prices = FrozenRates::resolve(state, &needs).await;
    let mut tx = state.db.begin().await?;
    super::members::lock_or_throw(&mut tx.as_handle(), member_id).await?;
    let list = super::accounts::find_all_by_member(&mut tx.as_handle(), member_id).await?;
    let mut total = 0usize;
    for account in list.iter().filter(|a| is_redrawable(a)) {
        let mut savepoint = tx.begin().await?;
        let outcome: AppResult<usize> = async {
            let ledger =
                transactions::find_synced_by_account(&mut savepoint.as_handle(), account.id, None)
                    .await?;
            let concerned =
                ledger.iter().any(|tx| {
                    tx.ticker
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(ticker))
                }) || super::holdings::find_by_account(&mut savepoint.as_handle(), account.id)
                    .await?
                    .iter()
                    .any(|h| h.ticker.eq_ignore_ascii_case(ticker));
            if !concerned {
                return Ok(0);
            }
            let Some(anchor) = snapshots::find_latest_on_or_before(
                &mut savepoint.as_handle(),
                account.id,
                today,
                None,
            )
            .await?
            else {
                return Ok(0);
            };
            // The known cash counts in the past days too (#1090), or the rebuild would drop it
            // from every day it redraws; empty for an account whose provider gives none.
            let cash_by_day =
                cash_history::of_account(&mut savepoint.as_handle(), account.id).await?;
            let replay = securities(
                &mut savepoint.as_handle(),
                account,
                &prices,
                &ledger,
                anchor.date,
                state.clock.zone(),
                &cash_by_day,
                Purpose::Redraw,
            )
            .await?;
            persist_replacing(
                &mut savepoint.as_handle(),
                account,
                &replay,
                anchor.date,
                now,
                state.clock.zone(),
                true,
            )
            .await
            .map(|(written, _)| written)
        }
        .await;
        match outcome {
            Ok(n) => {
                total += n;
                savepoint.commit().await?;
            }
            Err(e) => {
                tracing::warn!(
                    "History rebuild failed for account {} (member={member_id}) -- leaving its stored history as it was: {e}",
                    account.id
                );
                savepoint.rollback().await?;
            }
        }
    }
    tx.commit().await?;
    Ok(total)
}

/// Whether the past days of the account come from a replay of its trades that can be run again: a
/// synced securities account. Not a pushed one: its trades may start halfway, so no past day is
/// drawn from them.
fn is_redrawable(account: &Account) -> bool {
    !account.is_manual
        && matches!(
            account.account_type,
            AccountType::Pea | AccountType::CompteTitres
        )
        && !super::providers::is_pushed(account)
}

/// A PriceRead that answers only from rates resolved up front: lookups made while the sweep's
/// write transaction is open never reach a provider, whatever the live cache's TTL.
struct FrozenRates {
    rates: HashMap<String, Option<Decimal>>,
}

impl FrozenRates {
    /// Asks the providers for every rate of `needs`: call it before the transaction opens.
    async fn resolve(state: &AppState, needs: &PriceNeeds) -> Self {
        state
            .ledger
            .prices
            .prefetch(needs, state.clock.today())
            .await;
        let mut rates = HashMap::new();
        for currency in needs.currencies() {
            let trimmed = currency.trim();
            rates.insert(
                trimmed.to_uppercase(),
                state.ledger.prices.fx_rate_eur(trimmed).await,
            );
        }
        Self { rates }
    }
}

#[async_trait::async_trait]
impl PriceRead for FrozenRates {
    async fn quotes(
        &self,
        _tickers: &BTreeSet<String>,
        _crypto_only: bool,
        _today: NaiveDate,
    ) -> HashMap<String, super::prices::Quote> {
        HashMap::new()
    }

    async fn fx_rate_eur(&self, currency: &str) -> Option<Decimal> {
        let trimmed = currency.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("EUR") {
            return Some(Decimal::ONE);
        }
        self.rates.get(&trimmed.to_uppercase()).copied().flatten()
    }
}

/// Whether this account type can be reconstructed from a complete synced ledger: cash accounts
/// whose balance is a ledger sum (excluding liabilities, whose rows include pending card lines)
/// and securities wrappers (`Pea`, `CompteTitres`) replayed from their trade stream.
pub(crate) fn is_reconstructable_type(account_type: AccountType) -> bool {
    matches!(account_type, AccountType::Pea | AccountType::CompteTitres)
        || (account_type.is_ledger() && !account_type.is_liability())
}

/// Never a pushed account: its past is what its source states.
fn is_reconstructable_account(account: &Account) -> bool {
    !account.is_manual
        && !super::providers::is_pushed(account)
        && is_reconstructable_type(account.account_type)
}

/// Rebuilds the history holes of the given synced (non-manual) accounts of `member_id` (ids of
/// other members' accounts are ignored), anchored on each account's latest snapshot. Runs after
/// an import, in its own transaction under the same discipline as
/// [`reconstruct_member_accounts`]: member row lock at `READ COMMITTED`, one savepoint per
/// account, FX rates frozen before the transaction opens. A failure is logged by the callers and
/// never fails the sync. Returns how many snapshots were created.
pub async fn reconstruct_accounts(
    state: &AppState,
    member_id: i64,
    account_ids: &[i64],
) -> AppResult<usize> {
    reconstruct_accounts_with_cash(state, member_id, account_ids, &HashMap::new()).await
}

/// [`reconstruct_accounts`] for a provider that gives the cash of a securities account day by day.
/// `read` holds what this sync read for each account; `None` means its cash was asked and not
/// read. The cash is stored in the account's savepoint, with the days drawn from it: those already
/// drawn are corrected ([`draw_with_cash`]) and the holes are filled. An account whose cash is
/// known but was not read this time is left alone: its holes would be drawn with an outdated cash.
pub async fn reconstruct_accounts_with_cash(
    state: &AppState,
    member_id: i64,
    account_ids: &[i64],
    read: &HashMap<i64, Option<CashByDay>>,
) -> AppResult<usize> {
    if account_ids.is_empty() {
        return Ok(0);
    }
    sweep(state, member_id, Some(account_ids), read).await
}

/// Whether the once-per-cycle member sweep covers this account — an affirmative allow-list,
/// never a default: a feed that is not proven complete over its window must stay out, because
/// a silently dropped row would offset every earlier day and `ON CONFLICT DO NOTHING` would
/// keep the wrong days for good. Covered: Enable Banking accounts (requisition id; the feed
/// is the maximum window, ≈90 days, of booked rows — bank-sync.md) and the accounts whose
/// `external_account_id` carries one of the allow-listed prefixes of
/// [`super::providers::COMPLETE_LEDGER_ID_PREFIXES`] — never a `provider` label, which the
/// member can edit (#1447). An account with no provider label is never covered: no connector
/// writes one, so only a user clearing the label of a synced account would reach it.
/// Sidecar-bank accounts are swept by their own job when their prefix is in
/// [`super::providers::COMPLETE_LEDGER_PREFIXES`], never twice here; Fortuneo and IBKR have
/// their own guarded passes.
fn kept_by_member_sweep(account: &Account, explicit_ids: bool) -> bool {
    if explicit_ids {
        return true;
    }
    if account.requisition_id.is_some() {
        return true;
    }
    super::providers::has_complete_ledger_id(account.external_account_id.as_deref())
}

/// Rebuilds the history holes of every eligible synced (non-manual) account owned by `member_id`,
/// anchored on each account's latest snapshot. Runs after an import, in its own transaction that
/// takes the member row lock (`family_member FOR UPDATE`) at `READ COMMITTED` isolation: a waiting
/// sweep blocks until any in-flight member-locking sync commits, then reads the freshly committed
/// anchor and ledger while holding the lock through commit (under PostgreSQL `REPEATABLE READ`,
/// the snapshot is fixed before waiting on `FOR UPDATE`, which would read stale pre-commit data).
/// Each eligible account is wrapped in a savepoint, so one account's failure rolls back only its
/// own writes. Every FX rate the sweep can need is resolved before the write transaction opens and
/// served from a frozen in-memory view, so no provider is awaited while the transaction is held.
/// A failure is logged by the callers and never fails the sync. Returns how many snapshots were
/// created. Which accounts are eligible is decided by [`kept_by_member_sweep`].
pub async fn reconstruct_member_accounts(state: &AppState, member_id: i64) -> AppResult<usize> {
    sweep(state, member_id, None, &HashMap::new()).await
}

/// Rebuilds the history holes of the accounts one bank's job wrote for `member_id`, after that
/// job committed — scoped to the job's bank, not to every sidecar account of the member. The
/// source identity is the `external_account_id` prefix (which also covers sibling brands on the
/// same platform, e.g. Hello bank! under `bnp_`), never the user-editable `provider` label. Same
/// transaction discipline as [`reconstruct_member_accounts`].
pub async fn reconstruct_provider_accounts(
    state: &AppState,
    member_id: i64,
    id_prefix: &str,
) -> AppResult<usize> {
    // `requisition_id IS NULL` keeps Enable Banking rows out: their ids are opaque bank ids and
    // their `provider` holds the institution name.
    let ids: Vec<i64> = crate::db::query_scalar(
        "SELECT a.id FROM account a \
         WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.is_manual = false \
           AND a.requisition_id IS NULL \
           AND substr(a.external_account_id, 1, length($2)) = $2",
    )
    .bind(member_id)
    .bind(id_prefix)
    .fetch_all(&mut state.db.pool_handle())
    .await?;
    reconstruct_accounts(state, member_id, &ids).await
}

async fn sweep(
    state: &AppState,
    member_id: i64,
    account_ids: Option<&[i64]>,
    read: &HashMap<i64, Option<CashByDay>>,
) -> AppResult<usize> {
    let today = state.clock.today();
    let now = state.clock.now();
    let zone = state.clock.zone();
    // Resolve only the currencies of live, synced target accounts (and their synced rows) before
    // opening the write transaction.
    let needs = currency_needs(&mut state.db.pool_handle(), member_id, account_ids).await?;
    let prices = FrozenRates::resolve(state, &needs).await;
    // READ COMMITTED on purpose: under PostgreSQL REPEATABLE READ the snapshot is fixed before
    // waiting on `FOR UPDATE`, which would read stale pre-commit data from a concurrent sync.
    let mut tx = state.db.begin().await?;
    super::members::lock_or_throw(&mut tx.as_handle(), member_id).await?;
    let list = match account_ids {
        Some(ids) => {
            super::accounts::find_by_ids_and_member(&mut tx.as_handle(), ids, member_id).await?
        }
        None => super::accounts::find_all_by_member(&mut tx.as_handle(), member_id).await?,
    };
    let mut total = 0usize;
    // Skip manual, liability and non-ledger accounts before opening savepoints or querying
    // anchors, avoiding N+1 queries on accounts that reconstruct() would immediately ignore.
    let eligible: Vec<&Account> = list
        .iter()
        .filter(|a| is_reconstructable_account(a) && kept_by_member_sweep(a, account_ids.is_some()))
        .collect();
    // One round-trip for every anchor and one for every ledger instead of two per account.
    let eligible_ids: Vec<i64> = eligible.iter().map(|a| a.id).collect();
    let anchors: HashMap<i64, super::model::BalanceSnapshot> =
        snapshots::find_latest_on_or_before_many(&mut tx.as_handle(), &eligible_ids, today, None)
            .await?
            .into_iter()
            .map(|s| (s.account_id, s))
            .collect();
    let mut ledgers: HashMap<i64, Vec<Transaction>> = HashMap::new();
    for row in transactions::find_synced_by_accounts(&mut tx.as_handle(), &eligible_ids).await? {
        ledgers.entry(row.account_id).or_default().push(row);
    }
    let known_cash = cash_history::of_accounts(&mut tx.as_handle(), &eligible_ids).await?;
    let no_cash = CashByDay::new();
    for account in eligible {
        let stored_cash = known_cash.get(&account.id).unwrap_or(&no_cash);
        let read_cash = match read.get(&account.id) {
            Some(None) if !stored_cash.is_empty() => {
                tracing::info!(
                    "The cash of account {} was not read by this sync; its missing days are drawn \
                     once it is",
                    account.id
                );
                continue;
            }
            Some(Some(read)) => read,
            _ => &no_cash,
        };
        // A nested savepoint per account: a failed account rolls back alone, the others keep
        // their results.
        let mut savepoint = tx.begin().await?;
        // Walk back from the anchor's own date and balance: movements after the anchor belong to
        // later snapshots, and counting them would understate every earlier hole.
        let outcome: AppResult<Option<usize>> = async {
            let Some(anchor) = anchors.get(&account.id) else {
                return Ok(None);
            };
            let cash = cash_history::merged(stored_cash, read_cash);
            let ledger = ledgers.get(&account.id).map(Vec::as_slice).unwrap_or(&[]);
            if !cash.is_empty()
                && matches!(
                    account.account_type,
                    AccountType::Pea | AccountType::CompteTitres
                )
            {
                let (written, kept) = draw_with_cash(
                    &mut savepoint.as_handle(),
                    account,
                    &prices,
                    ledger,
                    anchor.date,
                    now,
                    zone,
                    (stored_cash, &cash),
                )
                .await?;
                let counted = cash_history::keeping(&cash, stored_cash, &kept);
                if counted != *stored_cash {
                    cash_history::store(&mut savepoint.as_handle(), account.id, &counted).await?;
                }
                return Ok(Some(written));
            }
            reconstruct_with_ledger(
                &mut savepoint.as_handle(),
                account,
                &prices,
                ledger,
                anchor.balance,
                anchor.date,
                now,
                zone,
                &cash,
            )
            .await
            .map(Some)
        }
        .await;
        match outcome {
            Ok(Some(n)) => {
                total += n;
                savepoint.commit().await?;
            }
            Ok(None) => {
                savepoint.commit().await?;
            }
            Err(e) => {
                tracing::warn!(
                    "History reconstruction failed for account {} (member={member_id}) -- leaving its stored history as it was: {e}",
                    account.id
                );
                savepoint.rollback().await?;
            }
        }
    }
    tx.commit().await?;
    Ok(total)
}

async fn currency_needs(
    conn: &mut DbHandle<'_>,
    member_id: i64,
    account_ids: Option<&[i64]>,
) -> sqlx::Result<PriceNeeds> {
    // Only account types the sweep can actually reconstruct: an excluded account must not add
    // provider work to the FX prefetch.
    let eligible_types: Vec<String> = AccountType::ALL
        .iter()
        .filter(|t| is_reconstructable_type(**t))
        .map(|t| t.as_str().to_owned())
        .collect();
    let currencies: Vec<String> = match account_ids {
        Some(ids) => {
            crate::db::query_scalar(
                "SELECT DISTINCT a.currency FROM account a \n                 WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.is_manual = false \
                   AND a.id = ANY($2) AND a.type::text = ANY($3) \
                 UNION SELECT DISTINCT t.native_currency FROM \"transaction\" t \
                 JOIN account a ON a.id = t.account_id \
                 WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.is_manual = false \
                   AND a.id = ANY($2) AND a.type::text = ANY($3) \
                   AND t.is_manual = false AND t.native_currency IS NOT NULL",
            )
            .bind(member_id)
            .bind(ids)
            .bind(&eligible_types)
            .fetch_all(&mut *conn)
            .await?
        }
        None => {
            // Same affirmative rule as kept_by_member_sweep: Enable Banking rows (requisition
            // id) and the allow-listed id prefixes only — never a user-editable provider
            // label (#1447). Exact prefix comparison via substr, not LIKE: `LIKE ANY` is not
            // translated for SQLite, and `_` would be a LIKE wildcard.
            let clauses: Vec<String> = super::providers::COMPLETE_LEDGER_ID_PREFIXES
                .iter()
                .enumerate()
                .map(|(i, _)| {
                    let p = 3 + i;
                    format!("substr(a.external_account_id, 1, length(${p})) = ${p}")
                })
                .collect();
            let prefix_clause = if clauses.is_empty() {
                "FALSE".to_owned()
            } else {
                clauses.join(" OR ")
            };
            let kept = format!("AND (a.requisition_id IS NOT NULL OR {prefix_clause})");
            let query = format!(
                "SELECT DISTINCT a.currency FROM account a \
                 WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.is_manual = false \
                   AND a.type::text = ANY($2) {kept} \
                 UNION SELECT DISTINCT t.native_currency FROM \"transaction\" t \
                 JOIN account a ON a.id = t.account_id \
                 WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.is_manual = false \
                   AND a.type::text = ANY($2) {kept} \
                   AND t.is_manual = false AND t.native_currency IS NOT NULL"
            );
            let mut q = crate::db::query_scalar(&query)
                .bind(member_id)
                .bind(&eligible_types);
            for prefix in super::providers::COMPLETE_LEDGER_ID_PREFIXES {
                q = q.bind(*prefix);
            }
            q.fetch_all(&mut *conn).await?
        }
    };
    let mut needs = PriceNeeds::default();
    for currency in &currencies {
        needs.currency(currency);
    }
    Ok(needs)
}

/// Net movement and positive/negative legs booked on one calendar day, in the walk's currency.
#[derive(Debug, Default, Clone, Copy)]
struct DayFlow {
    net: Decimal,
    /// Sum of positive movements (>= 0).
    credits: Decimal,
    /// Sum of negative movements (<= 0).
    debits: Decimal,
}

/// Walks a cash ledger backwards from the balance at `as_of`: the balance at the end of a day is
/// that anchor minus everything booked after it, exact as long as the ledger is complete. The
/// walk runs in the account's native currency and each derived day is converted to EUR once, at
/// one rate, so the anchor and the derived days share the same rate basis. An account whose
/// ledger does not reconcile with the snapshots already stored is skipped entirely: a partial
/// ledger would write permanently wrong days, and existing rows are never overwritten.
async fn cash(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    ledger: &[Transaction],
    balance_as_of_eur: Decimal,
    as_of: NaiveDate,
) -> AppResult<Vec<NewSnapshot>> {
    let account_currency = account.currency.trim();
    let native = !account_currency.is_empty() && !account_currency.eq_ignore_ascii_case("EUR");
    // On a foreign-currency account, one rate converts the anchor and every derived day alike.
    let rate = if native {
        match prices.fx_rate_eur(&account_currency.to_uppercase()).await {
            Some(r) if r <= Decimal::ZERO => {
                tracing::warn!(
                    "History reconstruction skipped account {}: the EUR rate of {} is not positive",
                    account.id,
                    account.currency
                );
                return Ok(Vec::new());
            }
            Some(r) => Some(r),
            None => {
                return Err(AppError::status(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!(
                        "No EUR rate for {account_currency} -- cannot rebuild the balance history, try again once the rate is available"
                    ),
                ));
            }
        }
    } else {
        None
    };
    let mut daily_movement: BTreeMap<NaiveDate, DayFlow> = BTreeMap::new();
    for tx in ledger.iter().filter(|tx| tx.date <= as_of) {
        let amount = match rate {
            Some(r)
                if !tx
                    .native_currency
                    .trim()
                    .eq_ignore_ascii_case(account_currency) =>
            {
                divide(
                    to_eur_or_fail(prices, tx.amount, &tx.native_currency).await?,
                    r,
                    8,
                    HALF_UP,
                )
            }
            Some(_) => tx.amount,
            None => to_eur_or_fail(prices, tx.amount, &tx.native_currency).await?,
        };
        let flow = daily_movement.entry(tx.date).or_default();
        flow.net += amount;
        if amount > Decimal::ZERO {
            flow.credits += amount;
        } else {
            flow.debits += amount;
        }
    }
    let Some(oldest) = daily_movement.keys().next().copied() else {
        return Ok(Vec::new());
    };
    let anchor_walk0 = match rate {
        Some(r) => divide(balance_as_of_eur, r, 8, HALF_UP),
        None => balance_as_of_eur,
    };
    // Opening-balance guard: a stored snapshot dated before the first movement must match the
    // implied opening balance (anchor minus every movement), or a movement missing from the
    // ledger would silently shift every reconstructed day. On a foreign-currency account the
    // stored snapshot is in EUR at its write-time rate and the implied one at today's rate, so
    // the comparison is not meaningful: skip the guard there rather than reject a reconciling
    // ledger on a rate move (#1447 review).
    if rate.is_none()
        && let Some(pre) =
            snapshots::find_latest_on_or_before(&mut *conn, account.id, oldest - Days::new(1), None)
                .await?
    {
        let total: Decimal = daily_movement.values().map(|f| f.net).sum();
        let implied = to_eur_pre(anchor_walk0 - total, rate);
        if (implied - pre.balance).abs() > Decimal::new(1, 2) {
            tracing::warn!(
                "History reconstruction skipped account {}: its ledger does not reconcile with the snapshot of {} before the first movement (implied {}, stored {})",
                account.id,
                pre.date,
                implied,
                pre.balance
            );
            return Ok(Vec::new());
        }
    }
    let existing_snaps =
        snapshots::find_by_account_between(conn, account.id, oldest, as_of).await?;
    let mut existing: HashSet<NaiveDate> = existing_snaps.iter().map(|s| s.date).collect();
    let anchor_walk = match rate {
        Some(r) => divide(balance_as_of_eur, r, 8, HALF_UP),
        None => balance_as_of_eur,
    };
    // Reconcile the walk against the snapshots already known. A past snapshot may have been
    // captured intraday (e.g. a morning sync before afternoon movements booked on that same day),
    // so any stored value between (eod - day_credits) and (eod - day_debits) is consistent with
    // the ledger. On quiet days and on as_of itself, the interval collapses to eod alone.
    let tolerance = Decimal::new(1, 2); // 0.01 EUR
    let to_eur = |v: Decimal| match rate {
        Some(r) => round8(v * r),
        None => round8(v),
    };
    for snap in &existing_snaps {
        let after: Decimal = daily_movement
            .range((
                std::ops::Bound::Excluded(snap.date),
                std::ops::Bound::Unbounded,
            ))
            .map(|(_, flow)| flow.net)
            .sum();
        let eod_walk = anchor_walk - after;
        let (min_walk, max_walk) = if snap.date < as_of {
            match daily_movement.get(&snap.date) {
                Some(flow) => (eod_walk - flow.credits, eod_walk - flow.debits),
                None => (eod_walk, eod_walk),
            }
        } else {
            (eod_walk, eod_walk)
        };
        let min_eur = to_eur(min_walk);
        let max_eur = to_eur(max_walk);
        if snap.balance < min_eur - tolerance || snap.balance > max_eur + tolerance {
            tracing::warn!(
                "History reconstruction skipped account {}: its ledger does not reconcile with the snapshot of {} (expected {}..={}, stored {})",
                account.id,
                snap.date,
                min_eur,
                max_eur,
                snap.balance
            );
            return Ok(Vec::new());
        }
    }
    let mut created = Vec::new();
    let mut running = anchor_walk;
    for (day, flow) in daily_movement.iter().rev() {
        // A cash account has no cost basis distinct from its balance.
        let balance = to_eur(running);
        add_if_absent(&mut created, account, *day, balance, balance, &mut existing);
        running -= flow.net;
    }
    Ok(created)
}

/// A position as the replay knows it; the cost basis is None once a purchase came without an
/// execution price, rather than a zero that would print the whole line as gain.
#[derive(Debug, Clone)]
struct Position {
    quantity: Decimal,
    cost_basis: Option<Decimal>,
}

/// What a securities replay is run for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// Draw the days without a row.
    Fill,
    /// Draw every day but the typed ones, to compare them with the rows stored.
    Redraw,
    /// [`Purpose::Redraw`] by the rules of 1.3.17 and before (#1651): a closed holding at the
    /// stored prices whatever its orders were paid at, a split under the line's own ticker not
    /// read. Says which rows those versions drew ([`drawn`]); never what to draw.
    AsBefore1651,
    /// Name the held lines without a price ([`gaps`]); nothing is stored.
    Gaps,
}

/// Values the securities held day by day: quantities and cost replayed from the BUY/SELL stream,
/// prices from price_snapshot. A day where one held line has no price is skipped.
///
/// The replay is anchored to the holdings the account reports today: shares the replay still
/// counts but the account no longer holds left through a movement that is not a trade (a reverse
/// split, a conversion, a delisting), and the trade stream cannot tell when. They are taken off
/// every day, so the history never values more shares than were held.
///
/// What the replay cannot price is added at today's figure, so the history meets today's live
/// point instead of stepping up to it: a line held today that has no price at all (an unlisted
/// share, a loyalty-bonus line under its own ISIN) at the value the provider reports, from the
/// first day the ledger mentions it. The cash counts from the first day `cash_by_day` knows it,
/// never today's figure carried back.
///
/// A conversion the provider reports as untyped movements (the whole position out under one
/// ticker, a new line in under another, the same day) is replayed as a sale of the old line and,
/// when the new one is priced from that day on, a purchase of it: see [`conversions`]. The
/// holdings anchor is computed after those, so a converted line is not also taken off before its
/// conversion day.
#[allow(clippy::too_many_arguments)]
async fn securities(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    ledger: &[Transaction],
    as_of: NaiveDate,
    zone: Tz,
    cash_by_day: &BTreeMap<NaiveDate, Decimal>,
    purpose: Purpose,
) -> AppResult<Replay> {
    // Include trades up to `as_of` plus any settlement-dated SELL after `as_of` when comparing
    // against live holdings: a pending T+2 sell whose shares already left holdings is not an
    // unrecorded exit, while a pending T+2 buy not yet in holdings must not create a false excess.
    let mut anchor_trades: Vec<&Transaction> = ledger
        .iter()
        .filter(|tx| {
            matches!(
                tx.tx_type,
                Some(TransactionType::Buy | TransactionType::Sell)
            )
        })
        .filter(|tx| {
            tx.ticker.is_some()
                && tx.quantity.is_some()
                && (tx.date <= as_of || tx.tx_type == Some(TransactionType::Sell))
        })
        .collect();
    let mut trades: Vec<&Transaction> = anchor_trades
        .iter()
        .copied()
        .filter(|tx| tx.date <= as_of)
        .collect();
    trades.sort_by_key(|tx| tx.date);
    let Some(first_day) = trades.first().map(|tx| tx.date) else {
        return Ok(Replay::default());
    };
    if first_day >= as_of {
        return Ok(Replay::default());
    }
    let last_day = as_of - Days::new(1);
    let holdings = super::holdings::find_by_account(&mut *conn, account.id).await?;
    // One price load for the traded lines, today's holdings, and the lines a conversion could
    // bring in. A conversion on `as_of` itself is read too: the replay never applies it (it stops
    // the day before), but today's holdings already show it, so the anchor must count its sale.
    let movements = conversion_movements(ledger, as_of);
    let tickers: Vec<String> = trades
        .iter()
        .chain(movements.iter())
        .filter_map(|tx| tx.ticker.clone())
        .chain(holdings.iter().map(|h| h.ticker.clone()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    // A line may follow another instrument's price (price aliases, #1034): its days without a
    // price of their own take the target's.
    let aliases = crate::accounts::price_alias::aliases_of(&mut *conn, account.member_id).await?;
    let followed: Vec<(String, String)> = tickers
        .iter()
        .filter_map(|t| {
            aliases
                .get(&t.to_uppercase())
                .map(|target| (t.clone(), target.clone()))
        })
        .collect();
    let mut keys = tickers.clone();
    keys.extend(followed.iter().map(|(_, target)| target.clone()));
    keys.sort();
    keys.dedup();
    let rows = super::prices::price_history(&mut *conn, &keys, first_day, last_day).await?;
    let mut prices_map: HashMap<(String, NaiveDate), Decimal> = HashMap::new();
    for p in &rows {
        prices_map.insert((p.ticker.clone(), p.date), p.price_eur);
    }
    for (line, target) in &followed {
        for p in rows
            .iter()
            .filter(|p| p.ticker.eq_ignore_ascii_case(target))
        {
            prices_map
                .entry((line.clone(), p.date))
                .or_insert(p.price_eur);
        }
    }
    // No price data at all over the replay window (empty price_snapshot, or a failed backfill):
    // draw nothing rather than freezing flat fixed-line values a later sync could never overwrite.
    if prices_map.is_empty() && purpose != Purpose::Gaps {
        return Ok(Replay::default());
    }
    // "Without a price" means never priced, at any date and under any key: a listed line priced
    // only today, missing from a partial backfill of the window, or quoted under its ISIN (#702),
    // must not be frozen at its value. Tickers are compared upper-cased in this test.
    let lookup: Vec<String> = holdings
        .iter()
        .flat_map(|h| {
            [Some(h.ticker.clone()), h.isin.clone()]
                .into_iter()
                .flatten()
                .flat_map(|key| [key.to_uppercase(), key])
        })
        .chain(followed.iter().map(|(_, target)| target.to_uppercase()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let own_priced: HashSet<String> = if lookup.is_empty() {
        HashSet::new()
    } else {
        super::prices::priced_tickers(&mut *conn, &lookup)
            .await?
            .into_iter()
            .map(|t| t.to_uppercase())
            .collect()
    };
    // A line that follows a priced instrument is priced through it: never a fixed line. A traded
    // one is valued with the positions, an untraded one as a followed line (below).
    let follows_priced: HashSet<String> = followed
        .iter()
        .filter(|(_, target)| own_priced.contains(&target.to_uppercase()))
        .map(|(line, _)| line.to_uppercase())
        .collect();
    let ever_priced: HashSet<String> = own_priced.union(&follows_priced).cloned().collect();
    // The fixed lines are today's holdings: only an anchor at least as recent as their sync may
    // carry them back (the member sweep can anchor on an older snapshot). Both dates are in the
    // application timezone (`zone`) so midnight boundaries never skew the comparison.
    let current = account
        .last_synced_at
        .is_none_or(|synced| as_of >= synced.with_timezone(&zone).date_naive());
    let fixed = if current {
        fixed_lines(&holdings, ledger, &ever_priced, first_day)
    } else {
        Vec::new()
    };
    // A line counted at its fixed value is not also a position to price: a trade of it would
    // otherwise ask for a price it has none of and drop the whole day.
    let fixed_tickers: HashSet<String> = fixed.iter().map(|l| l.ticker.clone()).collect();
    let current_rules = purpose != Purpose::AsBefore1651;
    let converted = conversions(&movements, &trades, last_day, &prices_map, current_rules);
    trades.extend(converted.iter());
    // The holdings anchor sees the conversions too, or the converted line would also be taken off
    // before its conversion day.
    anchor_trades.extend(converted.iter());
    // Stable: on a conversion day the trades come first, then the conversion.
    trades.sort_by_key(|tx| tx.date);
    // The lines the trades move: such a line counts nothing before its first trade.
    let traded: HashSet<String> = trades
        .iter()
        .filter_map(|tx| tx.ticker.as_deref().map(str::to_uppercase))
        .collect();
    let mut existing = match purpose {
        // Only a typed balance is better evidence than the replay.
        Purpose::Redraw | Purpose::AsBefore1651 => {
            manual_dates(conn, account.id, first_day, last_day).await?
        }
        Purpose::Fill | Purpose::Gaps => {
            existing_dates(conn, account.id, first_day, last_day).await?
        }
    };
    // An account whose cash is known has read its positions in full: none means none, or the shares
    // it no longer holds would count along with what they were paid.
    let excess = if holdings.is_empty() && cash_by_day.is_empty() {
        HashMap::new()
    } else {
        unrecorded_exits(&holdings, &anchor_trades)
    };
    // A line the trades never move would otherwise be in neither `held` nor the fixed lines.
    let following = if current {
        followed_lines(
            &holdings,
            ledger,
            &own_priced,
            &follows_priced,
            &traded,
            zone,
        )
    } else {
        Vec::new()
    };

    // The source adjusts its past prices for splits and rights issues it does not all list. The
    // prices a line was traded at say on which basis the stored ones are: a closed holding is
    // valued on the basis of its own trades, and left out when they contradict each other. The
    // shares of before a split replayed under their ticker are another holding than those of
    // after.
    let breaks: BTreeSet<(String, NaiveDate)> = converted
        .iter()
        .filter(|tx| is_same_line_split(tx))
        .filter_map(|tx| Some((tx.ticker.clone()?, tx.date)))
        .collect();
    let mut contradicted: HashSet<(String, NaiveDate)> = HashSet::new();
    let mut contradicted_by_followed: HashSet<(String, NaiveDate)> = HashSet::new();
    let mut misled: HashMap<String, Vec<(NaiveDate, NaiveDate)>> = HashMap::new();
    let mut as_stored: HashMap<(String, NaiveDate), Decimal> = HashMap::new();
    let restated = if current_rules {
        price_basis::of_closed_holdings(&trades, &prices_map, &breaks)
    } else {
        Vec::new()
    };
    for period in restated {
        // Without any price of its own, a line is contradicted by the instrument it follows: it is
        // one without a price, and the member may have it follow another.
        let borrowed =
            period.basis == Basis::Unknown && !rows.iter().any(|p| p.ticker == period.ticker);
        if borrowed {
            misled
                .entry(period.ticker.to_uppercase())
                .or_default()
                .push((period.from, period.until - Days::new(1)));
        }
        let mut day = period.from;
        while day < period.until {
            let key = (period.ticker.clone(), day);
            match period.basis {
                Basis::Ratio(ratio) => {
                    if let Some(price) = prices_map.get_mut(&key) {
                        as_stored.insert(key, *price);
                        *price = price.checked_div(ratio).unwrap_or(*price);
                    }
                }
                Basis::Unknown => {
                    prices_map.remove(&key);
                    if borrowed {
                        contradicted_by_followed.insert(key);
                    } else {
                        contradicted.insert(key);
                    }
                }
            }
            day = day + Days::new(1);
        }
        note_basis(account, &period, borrowed, purpose == Purpose::Redraw);
    }

    let unseen = may_hold_unseen_shares(&holdings, ledger);
    let mut unproven = HashSet::new();
    let mut trimmed = HashSet::new();
    let mut withheld = HashSet::new();
    let mut misled_days = HashSet::new();
    let mut before_basis = HashMap::new();
    let mut at_today = HashMap::new();

    let mut created = Vec::new();
    let mut unpriced = BTreeMap::new();
    let mut held: BTreeMap<String, Position> = BTreeMap::new();
    let mut next = 0;
    let mut day = first_day;
    while day < as_of {
        while next < trades.len() && trades[next].date <= day {
            apply(&mut held, trades[next], prices).await?;
            next += 1;
        }
        // A line whose shares are all taken off needs no price: it leaves no day out.
        let counts_one_of = |lines: &HashSet<(String, NaiveDate)>| {
            held.iter().any(|(ticker, position)| {
                lines.contains(&(ticker.clone(), day))
                    && position.quantity
                        > excess
                            .get(&ticker.to_uppercase())
                            .copied()
                            .unwrap_or_default()
            })
        };
        if counts_one_of(&contradicted) {
            withheld.insert(day);
        }
        if counts_one_of(&contradicted_by_followed) {
            misled_days.insert(day);
        }
        if let Some(followed_today) = followed_on(&following, day, &prices_map)? {
            let (fixed_value, fixed_basis) = fixed_on(&fixed, day, &held, &excess, &traded)?;
            let extra = (
                fixed_value
                    .checked_add(followed_today.0)
                    .ok_or_else(overflow)?,
                fixed_basis
                    .checked_add(followed_today.1)
                    .ok_or_else(overflow)?,
            );
            if held.iter().any(|(ticker, position)| {
                !position.quantity.is_zero() && excess.contains_key(&ticker.to_uppercase())
            }) {
                trimmed.insert(day);
            }
            if let Some((value, invested, holds)) =
                value_on(day, &held, &excess, &fixed_tickers, extra, &prices_map)?
            {
                // Everything sold: the day is worth its cash, down to none, when that is known
                // and no share the replay cannot see was held.
                let cash_known = cash_by_day.range(..=day).next_back().is_some();
                if value.is_zero() && (holds || unseen || !cash_known) {
                    if cash_known {
                        unproven.insert(day);
                    }
                    day = day + Days::new(1);
                    continue;
                }
                if trimmed.contains(&day) {
                    let of_day = |ticker: &String| {
                        let key = (ticker.clone(), day);
                        let price = *as_stored.get(&key).or_else(|| prices_map.get(&key))?;
                        Some((key, price))
                    };
                    let stored_prices = held.keys().filter_map(of_day).collect();
                    if let Some((drawn, _, _)) =
                        value_on(day, &held, &excess, &fixed_tickers, extra, &stored_prices)?
                        && drawn != value
                    {
                        before_basis.insert(day, drawn);
                    }
                }
                if !fixed_value.is_zero() {
                    at_today.insert(day, fixed_value);
                }
                // The cash counts on both sides, as in today's valuation: held, not a gain.
                let cash = cash_history::on(cash_by_day, day);
                let value = value.checked_add(cash).ok_or_else(overflow)?;
                let invested = invested.checked_add(cash).ok_or_else(overflow)?;
                add_if_absent(&mut created, account, day, value, invested, &mut existing);
            }
        }
        if purpose == Purpose::Gaps {
            let missing = gaps::unpriced_on(
                day,
                &held,
                &excess,
                &fixed_tickers,
                &following,
                &prices_map,
                &contradicted,
            );
            if !missing.is_empty() {
                unpriced.insert(day, missing);
            }
        }
        day = day + Days::new(1);
    }
    Ok(Replay {
        from: Some(first_day),
        days: created,
        unpriced,
        unproven,
        trimmed,
        withheld,
        misled,
        misled_days,
        before_basis,
        at_today,
    })
}

/// One line per holding valued on another basis than its stored prices, or left out: at info
/// level for a rebuild, which rewrites days, at debug level for the replay after each sync.
fn note_basis(account: &Account, period: &price_basis::Period, borrowed: bool, rebuild: bool) {
    let line = if super::instrument::is_isin(&period.ticker) {
        "an ISIN line"
    } else {
        period.ticker.as_str()
    };
    let last = period.until - Days::new(1);
    let message = match period.basis {
        Basis::Ratio(ratio) => format!(
            "{line} from {} to {last} is valued at its stored prices divided by {}: what its \
             orders were paid at (account={})",
            period.from,
            ratio.round_sf(3).unwrap_or(ratio).normalize(),
            account.id
        ),
        Basis::Unknown => format!(
            "{line} from {} to {last} is not drawn: its orders contradict {} (account={})",
            period.from,
            if borrowed {
                "the prices of the instrument it follows"
            } else {
                "its stored prices"
            },
            account.id
        ),
    };
    if rebuild {
        tracing::info!("{message}");
    } else {
        tracing::debug!("{message}");
    }
}

/// What one securities replay drew. `from` is the first day it walked, `None` when it could not
/// run at all (no trade it accepts, or no price over the window): nothing is known then.
#[derive(Debug, Default)]
struct Replay {
    from: Option<NaiveDate>,
    days: Vec<NewSnapshot>,
    /// With [`Purpose::Gaps`] only: the held lines without a price on each day, stored or not (#1513).
    unpriced: BTreeMap<NaiveDate, Vec<String>>,
    /// Days whose cash is known but not proven to be all there was: no share is counted, and
    /// one may have been held. One drawn while it was keeps
    /// its row: no price is missing there.
    unproven: HashSet<NaiveDate>,
    /// Days a held line counts fewer shares than its trades, because they are gone today (a reverse
    /// split, a redemption): right after it, too low before.
    trimmed: HashSet<NaiveDate>,
    /// The days left out because the orders of a line contradict its stored prices: what was
    /// drawn on them before stays, and no price is missing there. Not those of a line contradicted
    /// by the instrument it follows, without any price of its own: that one has no price.
    withheld: HashSet<NaiveDate>,
    /// The first and last days of those holdings, by upper-cased line.
    misled: HashMap<String, Vec<(NaiveDate, NaiveDate)>>,
    /// Their days on which the line counts: what was drawn on them before stays too.
    misled_days: HashSet<NaiveDate>,
    /// The securities of a `trimmed` day at the stored prices, when a holding is valued on another
    /// basis: what a reconstruction that did not know the basis drew. A row drawn on a basis another
    /// order has moved since, or before a second holding had one, matches neither.
    before_basis: HashMap<NaiveDate, Decimal>,
    /// What the lines without any price add to each day at today's figure ([`FixedLine`]): a day
    /// drawn earlier counts the figure of then.
    at_today: HashMap<NaiveDate, Decimal>,
}

/// A held line the trades never move (a loyalty bonus attributed, shares transferred in) that has
/// no price of its own and follows a priced instrument (#1034): today's shares at the followed
/// price each day, from the first day the data shows the line held. That is its first own ledger
/// row (the grant), else the day the holding was first stored, never another instrument's first
/// trade: shares granted in 2025 must not add value to an account's days since 2021. A connector
/// that rewrites its holdings at each sync moves that stored day to its last sync, so without a
/// grant row the line is drawn late rather than early.
#[derive(Debug, Clone)]
struct FollowedLine {
    /// The key the replay's price map holds the followed prices under (the holding's ticker).
    key: String,
    from: NaiveDate,
    quantity: Decimal,
    /// The known cost of today's shares; unknown counts as the day's value (no gain claimed).
    basis: Option<Decimal>,
}

fn followed_lines(
    holdings: &[AccountHolding],
    ledger: &[Transaction],
    own_priced: &HashSet<String>,
    follows_priced: &HashSet<String>,
    traded: &HashSet<String>,
    zone: Tz,
) -> Vec<FollowedLine> {
    let mut lines: Vec<FollowedLine> = Vec::new();
    for holding in holdings {
        let ticker = holding.ticker.to_uppercase();
        let priced_itself = own_priced.contains(&ticker)
            || holding
                .isin
                .as_deref()
                .is_some_and(|isin| own_priced.contains(&isin.to_uppercase()));
        if holding.quantity <= Decimal::ZERO
            || priced_itself
            || traded.contains(&ticker)
            || !follows_priced.contains(&ticker)
        {
            continue;
        }
        let basis = super::valuation::provider_cost_basis_eur(holding).or_else(|| {
            holding
                .average_buy_in
                .map(|unit| round8(unit * holding.quantity))
        });
        if let Some(line) = lines
            .iter_mut()
            .find(|l| l.key.eq_ignore_ascii_case(&ticker))
        {
            line.quantity += holding.quantity;
            line.basis = line.basis.zip(basis).map(|(a, b)| a + b);
            continue;
        }
        let from = ledger
            .iter()
            .filter(|tx| {
                tx.ticker
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(&ticker))
            })
            .map(|tx| tx.date)
            .min()
            .unwrap_or_else(|| holding.created_at.with_timezone(&zone).date_naive());
        lines.push(FollowedLine {
            key: holding.ticker.clone(),
            from,
            quantity: holding.quantity,
            basis,
        });
    }
    lines
}

/// The value and basis the followed lines add on `day`, or `None` when one of them has no price
/// that day: like a held position, a line without a price drops the day rather than drawing it
/// short.
fn followed_on(
    lines: &[FollowedLine],
    day: NaiveDate,
    prices_map: &HashMap<(String, NaiveDate), Decimal>,
) -> AppResult<Option<(Decimal, Decimal)>> {
    let mut total = (Decimal::ZERO, Decimal::ZERO);
    for line in lines.iter().filter(|l| l.from <= day) {
        let Some(price) = prices_map.get(&(line.key.clone(), day)) else {
            return Ok(None);
        };
        let value = line.quantity.checked_mul(*price).ok_or_else(overflow)?;
        total.0 = total.0.checked_add(value).ok_or_else(overflow)?;
        total.1 = total
            .1
            .checked_add(line.basis.unwrap_or(value))
            .ok_or_else(overflow)?;
    }
    Ok(Some(total))
}

/// Shares per ticker that replaying every trade leaves beyond what the account holds today.
///
/// A broker reports a reverse split or a conversion as two movements that are neither a purchase
/// nor a sale (the old shares out, fewer new ones in). Those [`conversions`] cannot read (a label
/// it does not know, a count that is not the position) are not replayed, so the replay never sees
/// the old shares leave and keeps valuing them at the new line's price: after a 1-for-10,000 reverse split, a
/// position worth a few hundred euros is drawn as millions. Only an account that reports holdings, or whose cash is known, is anchored; for
/// another there is nothing to compare with and the replay stands as it is. A line held beyond the replay (shares transferred
/// in) is left alone: its date is unknown and adding it would invent value.
fn unrecorded_exits(
    holdings: &[AccountHolding],
    trades: &[&Transaction],
) -> HashMap<String, Decimal> {
    let held_today = held_today(holdings);
    let mut replayed: HashMap<String, Decimal> = HashMap::new();
    for tx in trades {
        let (Some(ticker), Some(quantity)) = (tx.ticker.as_deref(), tx.quantity) else {
            continue;
        };
        let quantity = quantity.abs();
        let entry = replayed.entry(ticker.to_uppercase()).or_default();
        if tx.tx_type == Some(TransactionType::Buy) {
            *entry += quantity;
        } else {
            *entry -= quantity;
        }
    }
    replayed
        .into_iter()
        .filter_map(|(ticker, quantity)| {
            let excess = quantity - held_today.get(&ticker).copied().unwrap_or_default();
            (excess > Decimal::ZERO).then_some((ticker, excess))
        })
        .collect()
}

/// Whether the account may have held shares the replay does not see, so that a day it holds nothing
/// is not proven to be all cash: a line held today beyond what its trades bought, or sold before
/// they bought it (shares transferred in, a short sale), a trade skipped for want of an instrument
/// or a quantity, a movement of shares that is no trade (a transfer, an exchange).
fn may_hold_unseen_shares(holdings: &[AccountHolding], ledger: &[Transaction]) -> bool {
    let mut rows: Vec<&Transaction> = ledger.iter().collect();
    // A purchase first on its day: selling the same day what was just bought is no shortfall.
    rows.sort_by_key(|tx| (tx.date, tx.tx_type != Some(TransactionType::Buy)));
    let mut replayed: HashMap<String, Decimal> = HashMap::new();
    for tx in rows {
        let quantity = tx.quantity.unwrap_or_default().abs();
        match (tx.tx_type, tx.ticker.as_deref()) {
            (Some(TransactionType::Buy | TransactionType::Sell), Some(ticker))
                if !quantity.is_zero() =>
            {
                let held = replayed.entry(ticker.to_uppercase()).or_default();
                *held += signed(tx.tx_type, quantity);
                if *held < Decimal::ZERO {
                    return true;
                }
            }
            (Some(TransactionType::Buy | TransactionType::Sell), _) => return true,
            (None, _) if !quantity.is_zero() => return true,
            _ => {}
        }
    }
    held_today(holdings)
        .into_iter()
        .any(|(ticker, quantity)| quantity > replayed.get(&ticker).copied().unwrap_or_default())
}

fn held_today(holdings: &[AccountHolding]) -> HashMap<String, Decimal> {
    let mut held: HashMap<String, Decimal> = HashMap::new();
    for holding in holdings {
        *held.entry(holding.ticker.to_uppercase()).or_default() += holding.quantity;
    }
    held
}

/// A held line the replay cannot draw from prices, at today's figure.
#[derive(Debug, Clone)]
struct FixedLine {
    /// Upper-cased ticker.
    ticker: String,
    /// From when the whole line counts, for a line the trades never move (shares transferred in).
    from: NaiveDate,
    value: Decimal,
    basis: Decimal,
    /// Today's quantity: a line the trades build up counts in proportion to the shares replayed
    /// as held each day, not at today's size from its first purchase on.
    quantity: Decimal,
}

/// The lines held today that have never had a price, one per ticker (two holdings of one ticker
/// add up). A line is valued as the provider reports it (else quantity x current price when
/// explicitly quoted in euros); its basis follows `valuation::cost_basis_of` (the provider's
/// value minus P&L, else the average buy-in, else the value, so no gain is invented). A line the
/// trades never move counts whole from the first ledger row naming it (the replay's first day
/// when none does). A line that has prices but no trades (shares transferred in) is left out, as
/// the replay always did. The cash is no fixed line: counting today's on past days would double
/// recent sale proceeds. The replay adds each day's own when it is known (`cash_history`).
fn fixed_lines(
    holdings: &[AccountHolding],
    ledger: &[Transaction],
    ever_priced: &HashSet<String>,
    first_day: NaiveDate,
) -> Vec<FixedLine> {
    let mut lines: Vec<FixedLine> = Vec::new();
    for holding in holdings {
        let ticker = holding.ticker.to_uppercase();
        let priced = ever_priced.contains(&ticker)
            || holding
                .isin
                .as_deref()
                .is_some_and(|isin| ever_priced.contains(&isin.to_uppercase()));
        if holding.quantity <= Decimal::ZERO || priced {
            continue;
        }
        let in_euros = holding
            .quote_currency
            .as_deref()
            .is_some_and(|c| c.trim().eq_ignore_ascii_case("EUR"));
        let Some(value) = holding.provider_value_eur.or_else(|| {
            holding
                .current_price
                .filter(|_| in_euros)
                .map(|price| price * holding.quantity)
        }) else {
            continue;
        };
        if value <= Decimal::ZERO {
            continue;
        }
        let basis = super::valuation::provider_cost_basis_eur(holding)
            .or_else(|| {
                holding
                    .average_buy_in
                    .map(|unit| round8(unit * holding.quantity))
            })
            .unwrap_or(value);
        if let Some(line) = lines.iter_mut().find(|l| l.ticker == ticker) {
            line.value += value;
            line.basis += basis;
            line.quantity += holding.quantity;
            continue;
        }
        let from = ledger
            .iter()
            .filter(|tx| {
                tx.ticker
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case(&ticker))
            })
            .map(|tx| tx.date)
            .min()
            .unwrap_or(first_day);
        lines.push(FixedLine {
            ticker,
            from,
            value,
            basis,
            quantity: holding.quantity,
        });
    }
    lines
}

/// The value and basis the fixed lines add on `day`: a line the trades move at today's unit value
/// and basis times the shares replayed as held that day minus any unrecorded exits (nothing before
/// its first trade); any other line whole, from its `from` day on.
fn fixed_on(
    lines: &[FixedLine],
    day: NaiveDate,
    held: &BTreeMap<String, Position>,
    excess: &HashMap<String, Decimal>,
    traded: &HashSet<String>,
) -> AppResult<(Decimal, Decimal)> {
    let mut total = (Decimal::ZERO, Decimal::ZERO);
    for line in lines {
        if traded.contains(&line.ticker) {
            let replayed: Decimal = held
                .iter()
                .filter(|(t, _)| t.eq_ignore_ascii_case(&line.ticker))
                .map(|(_, position)| position.quantity)
                .sum();
            let quantity = replayed - excess.get(&line.ticker).copied().unwrap_or_default();
            if quantity <= Decimal::ZERO {
                continue;
            }
            // Multiplied before dividing, so a whole line stays exact.
            let line_value = line.value.checked_mul(quantity).ok_or_else(overflow)?;
            let line_basis = line.basis.checked_mul(quantity).ok_or_else(overflow)?;
            total.0 = total
                .0
                .checked_add(divide(line_value, line.quantity, 8, HALF_UP))
                .ok_or_else(overflow)?;
            total.1 = total
                .1
                .checked_add(divide(line_basis, line.quantity, 8, HALF_UP))
                .ok_or_else(overflow)?;
        } else if line.from <= day {
            total.0 = total.0.checked_add(line.value).ok_or_else(overflow)?;
            total.1 = total.1.checked_add(line.basis).ok_or_else(overflow)?;
        }
    }
    Ok(total)
}

/// The longest run of days without a price that still counts as a priced series: a week, as the
/// market price backfill tolerates (weekends, holidays).
const MAX_PRICE_GAP_DAYS: i64 = 7;

/// Normalized operation-label prefixes (accent-folded, lowercased, single-spaced) that identify a
/// security exchange or conversion in provider ledgers (e.g. Fortuneo's `Opération` column stored
/// in `Transaction.kind`). Cancellations (`annul. ...`), transfers, splits and bonus attributions
/// are excluded so unsigned movements from unrelated corporate actions are never misread as
/// conversion legs.
const CONVERSION_KIND_PREFIXES: &[&str] = &[
    "echange",
    "ost de mutation - echange",
    "ost d'echange",
    "ost echange",
    "fusion",
];

fn normalize_operation_kind(raw: &str) -> String {
    let folded: String = raw
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .map(|c| match c {
            '\u{2019}' | '\u{2018}' => '\'',
            '\u{2013}' | '\u{2014}' => '-',
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Returns the normalized operation kind when `kind` labels an exchange or conversion movement,
/// else `None`.
fn conversion_kind(kind: Option<&str>) -> Option<String> {
    let normalized = normalize_operation_kind(kind?);
    let matched = CONVERSION_KIND_PREFIXES.iter().any(|prefix| {
        normalized == *prefix
            || normalized
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with([' ', '-', '/', ':']))
    });
    matched.then_some(normalized)
}

/// Whether `kind` labels the cancellation of an exchange or conversion (`annul. ` followed by a
/// label [`conversion_kind`] recognises).
fn is_cancelled_conversion_kind(kind: Option<&str>) -> bool {
    kind.map(normalize_operation_kind)
        .and_then(|normalized| {
            normalized
                .strip_prefix("annul. ")
                .map(|rest| conversion_kind(Some(rest)).is_some())
        })
        .unwrap_or(false)
}

/// The untyped zero-amount movements up to `through` whose operation label (`Transaction.kind`)
/// identifies a security exchange or conversion. A whole `(date, label)` group is left out when a
/// cancellation row (`annul. ` + an exchange label) names one of its tickers on that day or later:
/// the exchange it cancels is then not replayed at all, as if it had never been reported.
fn conversion_movements(ledger: &[Transaction], through: NaiveDate) -> Vec<&Transaction> {
    let eligible: Vec<&Transaction> = ledger
        .iter()
        .filter(|tx| {
            tx.tx_type.is_none()
                && tx.amount.is_zero()
                && tx.date <= through
                && tx.ticker.is_some()
                && tx.quantity.is_some_and(|q| !q.is_zero())
                && conversion_kind(tx.kind.as_deref()).is_some()
        })
        .collect();
    let cancellations: Vec<(NaiveDate, &str)> = ledger
        .iter()
        .filter(|tx| is_cancelled_conversion_kind(tx.kind.as_deref()))
        .filter_map(|tx| Some((tx.date, tx.ticker.as_deref()?)))
        .collect();
    if cancellations.is_empty() {
        return eligible;
    }
    let mut cancelled_groups: HashSet<(NaiveDate, String)> = HashSet::new();
    for tx in &eligible {
        let (Some(ticker), Some(kind)) =
            (tx.ticker.as_deref(), conversion_kind(tx.kind.as_deref()))
        else {
            continue;
        };
        if cancellations
            .iter()
            .any(|(date, cancelled)| *date >= tx.date && cancelled.eq_ignore_ascii_case(ticker))
        {
            cancelled_groups.insert((tx.date, kind));
        }
    }
    eligible
        .into_iter()
        .filter(|tx| {
            conversion_kind(tx.kind.as_deref())
                .is_none_or(|kind| !cancelled_groups.contains(&(tx.date, kind)))
        })
        .collect()
}

/// Whether `ticker` is priced over `[from, to]` with no run of more than [`MAX_PRICE_GAP_DAYS`]
/// without a price, at either end included. The tolerance is the market price backfill's
/// (weekends, holidays, a conversion effective on a Friday and quoted from the Monday): a day of
/// such a gap is left undrawn, as is any day a held line has no price. Refusing the line for it
/// would instead value the account without it for its whole holding.
fn priced_throughout(
    prices_map: &HashMap<(String, NaiveDate), Decimal>,
    ticker: &str,
    from: NaiveDate,
    to: NaiveDate,
) -> bool {
    let mut days: Vec<NaiveDate> = prices_map
        .keys()
        .filter(|(t, d)| t == ticker && *d >= from && *d <= to)
        .map(|(_, d)| *d)
        .collect();
    if days.is_empty() {
        return false;
    }
    days.sort();
    let mut cursor = from;
    for day in days {
        if (day - cursor).num_days() > MAX_PRICE_GAP_DAYS {
            return false;
        }
        cursor = day;
    }
    (to - cursor).num_days() <= MAX_PRICE_GAP_DAYS
}

/// Conversions read from untyped movements, as synthetic trades. A provider may report a
/// conversion (old shares exchanged for a new line, e.g. shares turned into a loyalty-bonus line
/// under its own ISIN) as two movements that are neither a purchase nor a sale, without amount:
/// the old ticker out, the new one in. Ignored, the old line was valued until today, or (with the
/// holdings anchor) never; read, it is held exactly until the conversion day.
///
/// Only movements whose provider operation label (`Transaction.kind`) identifies an exchange or
/// conversion are eligible (see [`conversion_kind`]): transfers, bonus-share attributions, splits
/// and unlabelled untyped rows are never read as conversions. Eligible movements are grouped by
/// `(date, normalized_kind)` so unrelated operations on the same day cannot mix. Within one group,
/// only the unambiguous shape is read: one movement whose quantity (signed negative exits take
/// precedence when present; otherwise positive unsigned quantities) is exactly the position held
/// in that ticker on that day (the whole line out), and at least one movement with a positive
/// quantity under another ticker (the new line in). An "out" that does not match the position (a
/// restructuring the ledger only partly shows) or a group where two lines go out whole is left
/// as it was.
///
/// A group of two movements under one ticker, one of them the position held that day and the
/// other another count, is a split or a reverse split ([`same_line_split`]): the line takes its
/// new count on that day and keeps what was paid for it. Without it the replay would keep the
/// old shares, and the holdings anchor would take them off every day of the line's history, the
/// holdings sold long before included. The same count twice (a change of form) is left as it was,
/// and so is every split unless `read_splits`.
///
/// A new line is bought only when its prices cover the days it is actually valued in the replay,
/// without a longer gap than [`MAX_PRICE_GAP_DAYS`]: a held line without a price would blank every
/// day it lacks one, for the whole account. That window is read from the replay itself (trades and
/// conversions, later conversions into the same line included) up to the day before its position
/// closes, else `last_day`; a conversion on `as_of` or closed by the end of its own day is never
/// valued by the replay and needs no price coverage (keeping the purchase so a same-day sale stays
/// balanced). Refusing a line changes what later conversions find (it is no longer there to go
/// out), so the schedule is read again until no other line is refused. The purchase carries no
/// execution price, so its basis is unknown and the day's basis falls back to its value (no gain
/// claimed for the day).
fn conversions(
    movements: &[&Transaction],
    trades: &[&Transaction],
    last_day: NaiveDate,
    prices_map: &HashMap<(String, NaiveDate), Decimal>,
    read_splits: bool,
) -> Vec<Transaction> {
    let mut by_group: BTreeMap<(NaiveDate, String), Vec<&Transaction>> = BTreeMap::new();
    for tx in movements {
        let Some(kind) = conversion_kind(tx.kind.as_deref()) else {
            continue;
        };
        by_group.entry((tx.date, kind)).or_default().push(tx);
    }
    // `unpriced_entries` only grows, and each element is a movement id: this ends.
    let mut unpriced_entries: HashSet<i64> = HashSet::new();
    loop {
        let synthetic = conversion_schedule(&by_group, trades, &unpriced_entries, read_splits);
        let mut events: Vec<&Transaction> =
            trades.iter().copied().chain(synthetic.iter()).collect();
        // Stable: on one day the trades come first, then the conversions, as in the replay.
        events.sort_by_key(|tx| tx.date);
        let newly_unpriced: Vec<i64> = synthetic
            .iter()
            // A split brings in no new line: the one it restates was held already.
            .filter(|tx| tx.tx_type == Some(TransactionType::Buy) && !is_same_line_split(tx))
            .filter(|purchase| {
                let Some(ticker) = purchase.ticker.as_deref() else {
                    return false;
                };
                let Some(until) = valued_until(&events, purchase, last_day) else {
                    return false;
                };
                !priced_throughout(prices_map, ticker, purchase.date, until)
            })
            .map(|purchase| purchase.id)
            .collect();
        if newly_unpriced.is_empty() {
            return synthetic;
        }
        unpriced_entries.extend(newly_unpriced);
    }
}

/// The synthetic sales and purchases of the conversions `movements_by_group` shows, given the
/// trades, leaving out the purchases of the `unpriced_entries` movements. Which line goes out
/// whole is read from the positions the ledger reports, unpriced lines included, so refusing a
/// line for missing prices never turns an ambiguous group into a conversion of another line; only
/// the shares the replay holds are sold.
fn conversion_schedule(
    movements_by_group: &BTreeMap<(NaiveDate, String), Vec<&Transaction>>,
    trades: &[&Transaction],
    unpriced_entries: &HashSet<i64>,
    read_splits: bool,
) -> Vec<Transaction> {
    let mut synthetic = Vec::new();
    let mut position: HashMap<&str, Decimal> = HashMap::new();
    // Shares of `position` that came in through a refused purchase: not held by the replay.
    let mut unbought: HashMap<&str, Decimal> = HashMap::new();
    let mut next = 0;
    for ((day, _kind), movements) in movements_by_group {
        while next < trades.len() && trades[next].date <= *day {
            let tx = trades[next];
            if let (Some(ticker), Some(quantity)) = (tx.ticker.as_deref(), tx.quantity) {
                *position.entry(ticker).or_default() += signed(tx.tx_type, quantity);
            }
            next += 1;
        }
        if read_splits
            && let Some((entry, ticker, shares)) = same_line_split(movements, &position, &unbought)
        {
            let before = position.insert(ticker, shares).unwrap_or_default();
            let mut restated = entry.clone();
            restated.tx_type = Some(if shares > before {
                TransactionType::Buy
            } else {
                TransactionType::Sell
            });
            restated.kind = Some(SAME_LINE_SPLIT.to_owned());
            restated.quantity = Some((shares - before).abs());
            restated.price_per_unit = None;
            restated.fees = None;
            synthetic.push(restated);
            continue;
        }
        let held = |tx: &Transaction| {
            let ticker = tx.ticker.as_deref().unwrap_or_default();
            position.get(ticker).copied().unwrap_or_default()
        };
        let signed_exits: Vec<&Transaction> = movements
            .iter()
            .copied()
            .filter(|tx| {
                let held = held(tx);
                held > Decimal::ZERO
                    && tx
                        .quantity
                        .is_some_and(|q| q < Decimal::ZERO && q.abs() == held)
            })
            .collect();
        let exits: Vec<&Transaction> = if !signed_exits.is_empty() {
            signed_exits
        } else {
            movements
                .iter()
                .copied()
                .filter(|tx| {
                    let held = held(tx);
                    held > Decimal::ZERO
                        && tx.quantity.is_some_and(|q| q > Decimal::ZERO && q == held)
                })
                .collect()
        };
        let [exit] = exits.as_slice() else {
            continue;
        };
        let entries = conversion_entries(movements, exit);
        if entries.is_empty() {
            continue;
        }
        if let Some(ticker) = exit.ticker.as_deref() {
            let reported = position.insert(ticker, Decimal::ZERO).unwrap_or_default();
            let held = reported - unbought.remove(ticker).unwrap_or_default();
            if held > Decimal::ZERO {
                let mut sale = (*exit).clone();
                sale.tx_type = Some(TransactionType::Sell);
                sale.price_per_unit = None;
                sale.quantity = Some(held);
                synthetic.push(sale);
            }
        }
        for entry in entries {
            let (Some(ticker), Some(quantity)) = (entry.ticker.as_deref(), entry.quantity) else {
                continue;
            };
            if unpriced_entries.contains(&entry.id) {
                *position.entry(ticker).or_default() += quantity;
                *unbought.entry(ticker).or_default() += quantity;
                continue;
            }
            let mut purchase = entry.clone();
            purchase.tx_type = Some(TransactionType::Buy);
            purchase.price_per_unit = None;
            *position.entry(ticker).or_default() += quantity;
            synthetic.push(purchase);
        }
    }
    synthetic
}

/// The `kind` of the synthetic trade that brings a line to its count of shares after a split
/// reported under its own ticker: it moves shares and no cost.
const SAME_LINE_SPLIT: &str = "split:same-line";

/// Whether `tx` restates the shares of a line after a split: what was paid for them stays whole.
fn is_same_line_split(tx: &Transaction) -> bool {
    tx.kind.as_deref() == Some(SAME_LINE_SPLIT)
}

/// The split a group shows under one ticker: its two movements, one the whole position held that
/// day (the old shares out, negative when the provider signs them), the other the new count in.
/// Returns the movement in, its ticker and its count. None when neither movement is the position
/// (a restructuring the ledger only partly shows), when both are (the same movement written
/// twice, as for a change of form or a transfer), or when part of the position is not held by the
/// replay.
fn same_line_split<'a>(
    movements: &[&'a Transaction],
    position: &HashMap<&str, Decimal>,
    unbought: &HashMap<&str, Decimal>,
) -> Option<(&'a Transaction, &'a str, Decimal)> {
    let [a, b] = movements else {
        return None;
    };
    let ticker = a.ticker.as_deref().filter(|_| a.ticker == b.ticker)?;
    let held = position.get(ticker).copied().unwrap_or_default();
    if held <= Decimal::ZERO || unbought.contains_key(ticker) {
        return None;
    }
    let (entry, shares) = match (a.quantity?, b.quantity?) {
        (out, shares) if out.abs() == held && shares.abs() != held => (*b, shares),
        (shares, out) if out.abs() == held && shares.abs() != held => (*a, shares),
        _ => return None,
    };
    (shares > Decimal::ZERO).then_some((entry, ticker, shares))
}

/// A trade's quantity as it moves the position: in for a purchase, out for anything else.
fn signed(tx_type: Option<TransactionType>, quantity: Decimal) -> Decimal {
    if tx_type == Some(TransactionType::Buy) {
        quantity.abs()
    } else {
        -quantity.abs()
    }
}

/// The new lines a conversion out of `exit` brings in: the group's other movements in, under
/// another ticker. None when another movement under the exit's ticker makes the group ambiguous
/// (such as a reverse split).
fn conversion_entries<'a>(
    movements: &[&'a Transaction],
    exit: &Transaction,
) -> Vec<&'a Transaction> {
    if movements
        .iter()
        .any(|tx| tx.id != exit.id && tx.ticker == exit.ticker)
    {
        return Vec::new();
    }
    movements
        .iter()
        .copied()
        .filter(|tx| tx.ticker != exit.ticker && tx.quantity.is_some_and(|q| q > Decimal::ZERO))
        .collect()
}

/// The last day in `purchase.date..=last_day` on which `value_on` actually values the position
/// `purchase` adds to, replaying `events` (trades and conversions, in replay order) in its ticker.
///
/// Returns `None` when the position is never valued in the replay — either because `purchase` is
/// dated after `last_day` (a conversion on `as_of`, only used for the holdings anchor) or because
/// the position is already closed (`held <= 0`) by the end of `purchase.date` (e.g. a same-day
/// full sale). Otherwise returns the day before the first later day whose end-of-day position is
/// `<= 0`, or `last_day` when the position stays open.
fn valued_until(
    events: &[&Transaction],
    purchase: &Transaction,
    last_day: NaiveDate,
) -> Option<NaiveDate> {
    if purchase.date > last_day {
        return None;
    }
    let ticker = purchase.ticker.as_deref();
    let mut held = Decimal::ZERO;
    let mut current_day: Option<NaiveDate> = None;
    for tx in events
        .iter()
        .filter(|tx| tx.ticker.as_deref() == ticker && tx.date <= last_day)
    {
        if let Some(day) = current_day
            && tx.date != day
            && day >= purchase.date
            && held <= Decimal::ZERO
        {
            return (day > purchase.date).then(|| day - Days::new(1));
        }
        current_day = Some(tx.date);
        held += signed(tx.tx_type, tx.quantity.unwrap_or_default());
    }
    if let Some(day) = current_day
        && day >= purchase.date
        && held <= Decimal::ZERO
    {
        return (day > purchase.date).then(|| day - Days::new(1));
    }
    Some(last_day)
}

/// A sum or product past Decimal's range: an error rather than a panic, so the caller's savepoint
/// rolls back this account's rebuild alone.
fn overflow() -> AppError {
    AppError::status(
        StatusCode::UNPROCESSABLE_ENTITY,
        "A trade is too large to replay -- the balance history of this account is not rebuilt",
    )
}

/// A purchase adds what it cost, fees included; a sale removes cost at the position's average.
async fn apply(
    held: &mut BTreeMap<String, Position>,
    tx: &Transaction,
    prices: &dyn PriceRead,
) -> AppResult<()> {
    let (Some(ticker), Some(quantity)) = (tx.ticker.as_ref(), tx.quantity) else {
        return Ok(());
    };
    let current = held.get(ticker).cloned().unwrap_or(Position {
        quantity: Decimal::ZERO,
        cost_basis: Some(Decimal::ZERO),
    });
    let quantity = quantity.abs();
    let next = if is_same_line_split(tx) {
        Position {
            quantity: current
                .quantity
                .checked_add(signed(tx.tx_type, quantity))
                .ok_or_else(overflow)?,
            cost_basis: current.cost_basis,
        }
    } else if tx.tx_type == Some(TransactionType::Buy) {
        let cost = match tx.price_per_unit {
            Some(price) => {
                let cost = quantity.checked_mul(price).ok_or_else(overflow)?;
                Some(match tx.fees {
                    Some(fees) => cost.checked_add(fees.abs()).ok_or_else(overflow)?,
                    None => cost,
                })
            }
            None => None,
        };
        let cost_eur = match cost {
            Some(cost) => Some(to_eur_or_fail(prices, cost, &tx.native_currency).await?),
            None => None,
        };
        // A position back at zero (or below, after a same-day sale ordered first) starts afresh:
        // an unknown basis from shares no longer held must not poison the next purchases.
        let held_basis = if current.quantity <= Decimal::ZERO {
            Some(Decimal::ZERO)
        } else {
            current.cost_basis
        };
        Position {
            quantity: current
                .quantity
                .checked_add(quantity)
                .ok_or_else(overflow)?,
            cost_basis: match (held_basis, cost_eur) {
                (Some(a), Some(b)) => Some(a.checked_add(b).ok_or_else(overflow)?),
                _ => None,
            },
        }
    } else {
        let remaining = current
            .quantity
            .checked_sub(quantity)
            .ok_or_else(overflow)?;
        Position {
            quantity: remaining,
            cost_basis: basis_after_sale(&current, remaining)?,
        }
    };
    held.insert(ticker.clone(), next);
    Ok(())
}

/// The same average per share over the shares still held; zero once nothing is, so a later
/// purchase can establish a fresh basis.
fn basis_after_sale(current: &Position, remaining: Decimal) -> AppResult<Option<Decimal>> {
    if remaining <= Decimal::ZERO || current.quantity <= Decimal::ZERO {
        return Ok(Some(Decimal::ZERO));
    }
    let Some(basis) = current.cost_basis else {
        return Ok(None);
    };
    let kept = basis.checked_mul(remaining).ok_or_else(overflow)?;
    Ok(Some(divide(kept, current.quantity, 8, HALF_UP)))
}

/// Values the day and the basis of the very same lines; an unknown basis falls back to the value,
/// so the day claims no gain rather than a wrong one. The flag tells whether any share was held: a
/// zero value with one means the only shares held are left out of it (they left through a movement
/// the replay cannot date). None when a held line has no price that day.
fn value_on(
    date: NaiveDate,
    held: &BTreeMap<String, Position>,
    excess: &HashMap<String, Decimal>,
    fixed_tickers: &HashSet<String>,
    (fixed_value, fixed_basis): (Decimal, Decimal),
    prices_map: &HashMap<(String, NaiveDate), Decimal>,
) -> AppResult<Option<(Decimal, Decimal, bool)>> {
    // The priced positions keep their rule (an unknown cost makes their basis their value, so no
    // gain is claimed on them); the fixed lines' basis is known and added apart, so one unknown
    // cost never discards it.
    let mut priced_value = Decimal::ZERO;
    let mut basis = Some(Decimal::ZERO);
    let mut holds = false;
    for (ticker, position) in held {
        let upper = ticker.to_uppercase();
        holds |= !position.quantity.is_zero();
        let quantity = position.quantity - excess.get(&upper).copied().unwrap_or_default();
        if quantity <= Decimal::ZERO || fixed_tickers.contains(&upper) {
            continue;
        }
        let Some(price) = prices_map.get(&(ticker.clone(), date)) else {
            return Ok(None);
        };
        priced_value = quantity
            .checked_mul(*price)
            .and_then(|line| priced_value.checked_add(line))
            .ok_or_else(overflow)?;
        // The basis follows the shares kept, at the position's average.
        let cost = match position.cost_basis {
            Some(cost) if quantity != position.quantity => Some(divide(
                cost.checked_mul(quantity).ok_or_else(overflow)?,
                position.quantity,
                8,
                HALF_UP,
            )),
            cost => cost,
        };
        basis = match (basis, cost) {
            (Some(a), Some(b)) => Some(a.checked_add(b).ok_or_else(overflow)?),
            _ => None,
        };
    }
    let value = priced_value.checked_add(fixed_value).ok_or_else(overflow)?;
    let invested = basis
        .unwrap_or(priced_value)
        .checked_add(fixed_basis)
        .ok_or_else(overflow)?;
    Ok(Some((round8(value), round8(invested), holds)))
}

async fn manual_dates(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    from: NaiveDate,
    to: NaiveDate,
) -> sqlx::Result<HashSet<NaiveDate>> {
    Ok(
        snapshots::find_by_account_between(conn, account_id, from, to)
            .await?
            .into_iter()
            .filter(|s| s.source == super::model::SnapshotSource::Manual)
            .map(|s| s.date)
            .collect(),
    )
}

/// Brings the rows a reconstruction wrote over the replay's window in line with `replay`. A row
/// the reconstruction wrote is a DERIVED row stored after its own day: a bank sync and the daily
/// job write the day they run, so their rows (which count the cash a securities replay does not
/// see) are the bank's figures and stay, like MANUAL rows. A reconstructed row on a replayed day
/// takes the new figures; one on a day the replay no longer draws (the line it priced lost its
/// price) is removed when `remove_undrawn`, and the next sync's reconstruction fills it again once
/// it can, else kept as it was. A day the replay left out because the orders of a line contradict
/// its stored prices ([`Replay::withheld`]), or those it follows, is always kept: nothing says its figure is worse than
/// none. A replay that could not run changes nothing. Returns how many rows were written and how
/// many were kept.
async fn persist_replacing(
    conn: &mut DbHandle<'_>,
    account: &Account,
    replay: &Replay,
    as_of: NaiveDate,
    now: DateTime<Utc>,
    zone: Tz,
    remove_undrawn: bool,
) -> AppResult<(usize, usize)> {
    let Some(from) = replay.from else {
        return Ok((0, 0));
    };
    let drawn: HashMap<NaiveDate, &NewSnapshot> = replay.days.iter().map(|s| (s.date, s)).collect();
    let stored =
        snapshots::find_by_account_between(&mut *conn, account.id, from, as_of - Days::new(1))
            .await?;
    let stored_days: HashSet<NaiveDate> = stored.iter().map(|s| s.date).collect();
    let (mut written, mut removed, mut kept) = (0usize, 0usize, 0usize);
    for row in stored.iter().filter(|s| is_drawn(s, zone)) {
        match drawn.get(&row.date) {
            Some(snapshot) => {
                if row.balance != snapshot.balance
                    || row.invested_amount != snapshot.invested_amount
                {
                    snapshots::update_amounts(
                        &mut *conn,
                        row.id,
                        snapshot.balance,
                        snapshot.invested_amount,
                    )
                    .await?;
                    written += 1;
                }
            }
            None if remove_undrawn
                && !replay.unproven.contains(&row.date)
                && !replay.withheld.contains(&row.date)
                && !replay.misled_days.contains(&row.date) =>
            {
                snapshots::delete(&mut *conn, row.id).await?;
                removed += 1;
            }
            None => kept += 1,
        }
    }
    let missing: Vec<NewSnapshot> = replay
        .days
        .iter()
        .filter(|s| !stored_days.contains(&s.date))
        .cloned()
        .collect();
    written += snapshots::insert_if_absent_batch(&mut *conn, &missing, now).await? as usize;
    tracing::info!(
        "Rebuilt {written} balance snapshot(s) from the ledger, {} {} it no longer draws (account={})",
        if remove_undrawn { "removed" } else { "kept" },
        if remove_undrawn { removed } else { kept },
        account.id
    );
    Ok((written, kept))
}

async fn existing_dates(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    from: NaiveDate,
    to: NaiveDate,
) -> sqlx::Result<HashSet<NaiveDate>> {
    Ok(
        snapshots::find_by_account_between(conn, account_id, from, to)
            .await?
            .into_iter()
            .map(|s| s.date)
            .collect(),
    )
}

/// Converts a walk-currency value to EUR at the anchor's rate basis.
fn to_eur_pre(value: Decimal, rate: Option<Decimal>) -> Decimal {
    match rate {
        Some(r) => round8(value * r),
        None => round8(value),
    }
}

/// Rounds a derived EUR value to 8 places, the column's scale, so PostgreSQL and SQLite agree.
fn round8(value: Decimal) -> Decimal {
    divide(value, Decimal::ONE, 8, HALF_UP)
}

fn add_if_absent(
    created: &mut Vec<NewSnapshot>,
    account: &Account,
    date: NaiveDate,
    balance: Decimal,
    invested: Decimal,
    existing: &mut HashSet<NaiveDate>,
) {
    if existing.insert(date) {
        created.push(NewSnapshot::derived(account.id, date, balance, invested));
    }
}

async fn persist(
    conn: &mut DbHandle<'_>,
    account: &Account,
    created: &[NewSnapshot],
    now: DateTime<Utc>,
) -> AppResult<usize> {
    if created.is_empty() {
        return Ok(0);
    }
    // ON CONFLICT DO NOTHING: a concurrent sync may have written the same date first, and a plain
    // INSERT conflict would abort the enclosing PostgreSQL transaction; batching avoids one SQL
    // round-trip per reconstructed day.
    let written = snapshots::insert_if_absent_batch(&mut *conn, created, now).await?;
    tracing::info!(
        "Reconstructed {} balance snapshot(s) from the ledger (account={})",
        written,
        account.id
    );
    Ok(written as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buy(quantity: &str, price: &str) -> Transaction {
        Transaction {
            id: 0,
            account_id: 1,
            date: NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(),
            description: String::new(),
            amount: Decimal::ZERO,
            kind: None,
            category: None,
            category_id: None,
            category_manual: false,
            counterparty: None,
            merchant_label: None,
            merchant_brand_id: None,
            ai_suggested_category_id: None,
            ai_confidence: None,
            external_id: None,
            recurring_series_id: None,
            native_currency: "EUR".to_owned(),
            created_at: DateTime::<Utc>::default(),
            is_manual: false,
            budget_neutral: false,
            external_transaction_id: None,
            tx_type: Some(TransactionType::Buy),
            ticker: Some("X".to_owned()),
            name: None,
            quantity: Some(quantity.parse().unwrap()),
            price_per_unit: Some(price.parse().unwrap()),
            fees: None,
        }
    }

    fn tx(
        id: i64,
        date: NaiveDate,
        tx_type: Option<TransactionType>,
        ticker: &str,
        quantity: &str,
    ) -> Transaction {
        Transaction {
            id,
            account_id: 1,
            date,
            description: String::new(),
            amount: Decimal::ZERO,
            kind: None,
            category: None,
            category_id: None,
            category_manual: false,
            counterparty: None,
            merchant_label: None,
            merchant_brand_id: None,
            ai_suggested_category_id: None,
            ai_confidence: None,
            external_id: None,
            recurring_series_id: None,
            native_currency: "EUR".to_owned(),
            created_at: DateTime::<Utc>::default(),
            is_manual: false,
            budget_neutral: false,
            external_transaction_id: None,
            tx_type,
            ticker: Some(ticker.to_owned()),
            name: None,
            quantity: Some(quantity.parse().unwrap()),
            price_per_unit: None,
            fees: None,
        }
    }

    #[tokio::test]
    async fn a_cost_basis_past_decimals_range_is_an_error_not_a_panic() {
        let prices = FrozenRates {
            rates: HashMap::new(),
        };
        let mut held = BTreeMap::new();
        let huge = buy("1", "40000000000000000000000000000");
        apply(&mut held, &huge, &prices).await.expect("one fits");
        assert!(apply(&mut held, &huge, &prices).await.is_err());
    }

    #[test]
    fn valued_until_returns_none_when_closed_same_day_or_on_anchor_day() {
        let d1 = NaiveDate::from_ymd_opt(2026, 1, 10).unwrap();
        let d2 = NaiveDate::from_ymd_opt(2026, 1, 12).unwrap();
        let last_day = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
        let as_of = NaiveDate::from_ymd_opt(2026, 1, 16).unwrap();

        // Same-day conversion Buy + full Sell: never held at end of day -> None.
        let same_day_sell = tx(1, d1, Some(TransactionType::Sell), "NEW", "5");
        let same_day_buy = tx(2, d1, Some(TransactionType::Buy), "NEW", "5");
        let later_buy = tx(3, d2, Some(TransactionType::Buy), "NEW", "5");
        assert_eq!(
            valued_until(
                &[&same_day_sell, &same_day_buy, &later_buy],
                &same_day_buy,
                last_day
            ),
            None
        );

        // Conversion on as_of (> last_day): outside replay window -> None, and conversions keeps it.
        let anchor_buy = tx(4, as_of, Some(TransactionType::Buy), "NEW", "5");
        assert_eq!(valued_until(&[&anchor_buy], &anchor_buy, last_day), None);
        let buy_old = tx(10, d1, Some(TransactionType::Buy), "OLD", "5");
        let mut out_old = tx(11, as_of, None, "OLD", "5");
        out_old.kind = Some("Echange".to_owned());
        let mut in_new = tx(12, as_of, None, "NEW", "5");
        in_new.kind = Some("Echange".to_owned());
        let synthetic = conversions(
            &[&out_old, &in_new],
            &[&buy_old],
            last_day,
            &HashMap::new(),
            true,
        );
        assert_eq!(synthetic.len(), 2);
        assert_eq!(synthetic[0].tx_type, Some(TransactionType::Sell));
        assert_eq!(synthetic[1].tx_type, Some(TransactionType::Buy));

        // Closed on a later day d2: last valued day is d2 - 1 (not d2).
        let open_buy = tx(5, d1, Some(TransactionType::Buy), "NEW", "5");
        let close_sell = tx(6, d2, Some(TransactionType::Sell), "NEW", "5");
        assert_eq!(
            valued_until(&[&open_buy, &close_sell], &open_buy, last_day),
            Some(NaiveDate::from_ymd_opt(2026, 1, 11).unwrap())
        );
    }

    #[test]
    fn conversion_kind_recognises_exchange_labels_and_rejects_other_operations() {
        for accepted in [
            "Echange",
            "Échange",
            "  ÉCHANGE  ",
            "Echange de titres",
            "OST de mutation - Echange automatique",
            "OST de mutation – Échange automatique",
            "OST d’échange de titres",
            "Fusion-absorption",
        ] {
            assert!(
                conversion_kind(Some(accepted)).is_some(),
                "expected conversion label to be accepted: {accepted:?}"
            );
        }
        for rejected in [
            None,
            Some(""),
            Some("   "),
            Some("ANNUL. Echange"),
            Some("ANNUL. OST de mutation - Echange automatique"),
            Some("Attribution gratuite"),
            Some("Attribution d'actions gratuites"),
            Some("Distribution d'actions"),
            Some("Transfert lieu de dépôt"),
            Some("Transfert de titres"),
            Some("Transfert sortant"),
            Some("Virement de titres"),
            Some("Division du nominal"),
            Some("Regroupement"),
            Some("Indemnisation"),
            Some("Echanger"),
            // A change of form (bearer to registered) keeps the same security.
            Some("Conversion forme de titre"),
            Some("Conversion"),
            Some("EXCHANGE"),
        ] {
            assert!(
                conversion_kind(rejected).is_none(),
                "expected non-conversion label to be rejected: {rejected:?}"
            );
        }
    }

    #[test]
    fn partial_negative_movement_in_same_group_does_not_suppress_unsigned_conversion() {
        let d1 = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let d2 = NaiveDate::from_ymd_opt(2026, 1, 10).unwrap();
        let last_day = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
        let buy_old = tx(1, d1, Some(TransactionType::Buy), "OLD", "5");
        let buy_other = tx(2, d1, Some(TransactionType::Buy), "OTHER", "10");
        let mut out_old = tx(3, d2, None, "OLD", "5");
        out_old.kind = Some("Echange".to_owned());
        let mut in_new = tx(4, d2, None, "NEW", "5");
        in_new.kind = Some("Echange".to_owned());
        let mut partial_other = tx(5, d2, None, "OTHER", "-2");
        partial_other.kind = Some("Echange".to_owned());
        let mut prices = HashMap::new();
        for offset in 0..=5 {
            prices.insert(
                ("NEW".to_owned(), d2 + Days::new(offset)),
                Decimal::from(20),
            );
        }
        let synthetic = conversions(
            &[&out_old, &in_new, &partial_other],
            &[&buy_old, &buy_other],
            last_day,
            &prices,
            true,
        );
        assert_eq!(synthetic.len(), 2);
        assert_eq!(synthetic[0].tx_type, Some(TransactionType::Sell));
        assert_eq!(synthetic[0].ticker.as_deref(), Some("OLD"));
        assert_eq!(synthetic[1].tx_type, Some(TransactionType::Buy));
        assert_eq!(synthetic[1].ticker.as_deref(), Some("NEW"));
    }
}
