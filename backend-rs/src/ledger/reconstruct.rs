//! BalanceHistoryReconstructor: rebuilds an account's past snapshots from its synced ledger,
//! since a sync writes one point dated today. It never overwrites an existing snapshot: a
//! same-date row is better evidence than a reconstruction, so it only fills holes. Manual rows
//! on a synced account are annotations (docs/features/manual-transactions.md): they never drive
//! the balance or the snapshot history, so the ledger walked here is the synced one only.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::db::{AsDbHandle, DbHandle, DbTx};
use chrono::{DateTime, Days, NaiveDate, Utc};
use http::StatusCode;
use rust_decimal::Decimal;

use super::decimal::{HALF_UP, divide};
use super::manual_ledger::to_eur_or_fail;
use super::model::{Account, AccountType, Transaction, TransactionType};
use super::prices::PriceRead;
use super::snapshots::{self, NewSnapshot};
use super::transactions;
use crate::AppState;
use crate::error::{AppError, AppResult};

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
    let ledger = transactions::find_synced_by_account(&mut *conn, account.id, None).await?;
    if ledger.is_empty() {
        return Ok(0);
    }
    let created = if securities_replay {
        securities(conn, account, prices, &ledger, as_of, false).await?
    } else {
        cash(conn, account, prices, &ledger, balance_as_of_eur, as_of).await?
    };
    persist(conn, account, &created, now).await
}

/// Rebuilds the derived history of the member's synced securities accounts that hold `ticker`,
/// after the price that line follows changed (price aliases, #1034): the reconstruction only fills
/// holes, so without this the days already drawn would keep the old prices. Only an account the
/// replay can rebuild is touched (a PEA or securities account with a trade the replay accepts).
/// The replay runs as if no DERIVED row existed, and its days replace the stored ones date by
/// date ([`persist_replacing`]): MANUAL rows, and DERIVED rows on days the replay does not draw
/// (weekends, holidays, days before the first trade, days without a price), stay as they were.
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
    state.ledger.prices.prefetch(&needs, today).await;
    let mut rates = HashMap::new();
    for currency in needs.currencies() {
        let trimmed = currency.trim();
        rates.insert(
            trimmed.to_uppercase(),
            state.ledger.prices.fx_rate_eur(trimmed).await,
        );
    }
    let prices = FrozenRates { rates };
    let mut tx = state.db.begin().await?;
    super::members::lock_or_throw(&mut tx.as_handle(), member_id).await?;
    let list = super::accounts::find_all_by_member(&mut tx.as_handle(), member_id).await?;
    let mut total = 0usize;
    for account in list.iter().filter(|a| {
        !a.is_manual && matches!(a.account_type, AccountType::Pea | AccountType::CompteTitres)
    }) {
        let mut savepoint = tx.begin().await?;
        let outcome: AppResult<usize> = async {
            let holds = super::holdings::find_by_account(&mut savepoint.as_handle(), account.id)
                .await?
                .iter()
                .any(|h| h.ticker.eq_ignore_ascii_case(ticker));
            if !holds {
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
            let ledger =
                transactions::find_synced_by_account(&mut savepoint.as_handle(), account.id, None)
                    .await?;
            let replayed = securities(
                &mut savepoint.as_handle(),
                account,
                &prices,
                &ledger,
                anchor.date,
                true,
            )
            .await?;
            persist_replacing(&mut savepoint.as_handle(), account, &replayed, now).await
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

/// A PriceRead that answers only from rates resolved up front: lookups made while the sweep's
/// write transaction is open never reach a provider, whatever the live cache's TTL.
struct FrozenRates {
    rates: HashMap<String, Option<Decimal>>,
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

/// Rebuilds the history holes of every synced (non-manual) account of a member, anchored on each
/// account's latest snapshot. Runs after an import, in its own transaction that takes the member
/// row lock and, on PostgreSQL, runs at REPEATABLE READ so the anchor, existing snapshots and
/// ledger are read from one consistent MVCC snapshot (no torn reads). Because PostgreSQL
/// establishes a REPEATABLE READ snapshot before waiting on `FOR UPDATE`, callers should invoke
/// the sweep after the sync transaction has committed. Each account is wrapped in a savepoint, so
/// one account's failure rolls back only its own writes. Every FX rate the sweep can need is
/// resolved before the write transaction opens and served from a frozen in-memory view, so no
/// provider is awaited while the transaction is held. A failure is logged by the callers and
/// never fails the sync. Returns how many snapshots were created.
pub async fn reconstruct_member_accounts(state: &AppState, member_id: i64) -> AppResult<usize> {
    let today = state.clock.today();
    let now = state.clock.now();
    // Resolve the rates of every account and transaction currency of the member first.
    let needs =
        super::valuation::currency_needs_of_member(&mut state.db.pool_handle(), member_id).await?;
    state.ledger.prices.prefetch(&needs, today).await;
    let mut rates = HashMap::new();
    for currency in needs.currencies() {
        let trimmed = currency.trim();
        rates.insert(
            trimmed.to_uppercase(),
            state.ledger.prices.fx_rate_eur(trimmed).await,
        );
    }
    let prices = FrozenRates { rates };
    let mut tx = state.db.begin().await?;
    if matches!(tx, DbTx::Postgres(_)) {
        crate::db::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ")
            .execute(&mut tx.as_handle())
            .await?;
    }
    super::members::lock_or_throw(&mut tx.as_handle(), member_id).await?;
    let list = super::accounts::find_all_by_member(&mut tx.as_handle(), member_id).await?;
    let mut total = 0usize;
    for account in list.iter().filter(|a| !a.is_manual) {
        // A nested savepoint per account: a failed account rolls back alone, the others keep
        // their results.
        let mut savepoint = tx.begin().await?;
        // Walk back from the anchor's own date and balance: movements after the anchor belong to
        // later snapshots, and counting them would understate every earlier hole.
        let outcome: AppResult<Option<usize>> = async {
            let Some(anchor) = snapshots::find_latest_on_or_before(
                &mut savepoint.as_handle(),
                account.id,
                today,
                None,
            )
            .await?
            else {
                return Ok(None);
            };
            reconstruct(
                &mut savepoint.as_handle(),
                account,
                &prices,
                anchor.balance,
                anchor.date,
                now,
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

/// Values the securities held day by day: quantities and cost replayed from the BUY/SELL stream,
/// prices from price_snapshot. A day where one held line has no price is skipped, and the cash
/// pocket is left out since this ledger never records what funded the account.
///
/// The replay is anchored to the holdings the account reports today: shares the replay still
/// counts but the account no longer holds left through a movement that is not a trade (a reverse
/// split, a conversion, a delisting), and the trade stream cannot tell when. They are taken off
/// every day, so the history never values more shares than were held.
async fn securities(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    ledger: &[Transaction],
    as_of: NaiveDate,
    replace: bool,
) -> AppResult<Vec<NewSnapshot>> {
    // Include trades up to `as_of` plus any settlement-dated SELL after `as_of` when comparing
    // against live holdings: a pending T+2 sell whose shares already left holdings is not an
    // unrecorded exit, while a pending T+2 buy not yet in holdings must not create a false excess.
    let anchor_trades: Vec<&Transaction> = ledger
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
        return Ok(Vec::new());
    };
    if first_day >= as_of {
        return Ok(Vec::new());
    }
    let last_day = as_of - Days::new(1);
    let tickers: Vec<String> = trades
        .iter()
        .filter_map(|tx| tx.ticker.clone())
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
    let mut existing = if replace {
        // Replacing: only a typed balance is better evidence than the replay.
        manual_dates(conn, account.id, first_day, last_day).await?
    } else {
        existing_dates(conn, account.id, first_day, last_day).await?
    };
    let excess = unrecorded_exits(conn, account, &anchor_trades).await?;

    let mut created = Vec::new();
    let mut held: BTreeMap<String, Position> = BTreeMap::new();
    let mut next = 0;
    let mut day = first_day;
    while day < as_of {
        while next < trades.len() && trades[next].date <= day {
            apply(&mut held, trades[next], prices).await?;
            next += 1;
        }
        value_on(
            &mut created,
            account,
            day,
            &held,
            &excess,
            &prices_map,
            &mut existing,
        )?;
        day = day + Days::new(1);
    }
    Ok(created)
}

/// Shares per ticker that replaying every trade leaves beyond what the account holds today.
///
/// A broker reports a reverse split or a conversion as two movements that are neither a purchase
/// nor a sale (the old shares out, fewer new ones in), so the replay never sees the old shares
/// leave and keeps valuing them at the new line's price: after a 1-for-10,000 reverse split, a
/// position worth a few hundred euros is drawn as millions. Only an account that reports holdings is anchored; without any, there is nothing to
/// compare with and the replay stands as it is. A line held beyond the replay (shares transferred
/// in) is left alone: its date is unknown and adding it would invent value.
async fn unrecorded_exits(
    conn: &mut DbHandle<'_>,
    account: &Account,
    trades: &[&Transaction],
) -> AppResult<HashMap<String, Decimal>> {
    let holdings = super::holdings::find_by_account(&mut *conn, account.id).await?;
    if holdings.is_empty() {
        return Ok(HashMap::new());
    }
    let mut held_today: HashMap<&str, Decimal> = HashMap::new();
    for holding in &holdings {
        *held_today.entry(holding.ticker.as_str()).or_default() += holding.quantity;
    }
    let mut replayed: HashMap<&str, Decimal> = HashMap::new();
    for tx in trades {
        let (Some(ticker), Some(quantity)) = (tx.ticker.as_deref(), tx.quantity) else {
            continue;
        };
        let quantity = quantity.abs();
        let entry = replayed.entry(ticker).or_default();
        if tx.tx_type == Some(TransactionType::Buy) {
            *entry += quantity;
        } else {
            *entry -= quantity;
        }
    }
    Ok(replayed
        .into_iter()
        .filter_map(|(ticker, quantity)| {
            let excess = quantity - held_today.get(ticker).copied().unwrap_or_default();
            (excess > Decimal::ZERO).then(|| (ticker.to_owned(), excess))
        })
        .collect())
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
    let next = if tx.tx_type == Some(TransactionType::Buy) {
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
        Position {
            quantity: current
                .quantity
                .checked_add(quantity)
                .ok_or_else(overflow)?,
            cost_basis: match (current.cost_basis, cost_eur) {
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
/// so the day claims no gain rather than a wrong one.
fn value_on(
    created: &mut Vec<NewSnapshot>,
    account: &Account,
    date: NaiveDate,
    held: &BTreeMap<String, Position>,
    excess: &HashMap<String, Decimal>,
    prices_map: &HashMap<(String, NaiveDate), Decimal>,
    existing: &mut HashSet<NaiveDate>,
) -> AppResult<()> {
    let mut value = Decimal::ZERO;
    let mut basis = Some(Decimal::ZERO);
    for (ticker, position) in held {
        let quantity = position.quantity - excess.get(ticker).copied().unwrap_or_default();
        if quantity <= Decimal::ZERO {
            continue;
        }
        let Some(price) = prices_map.get(&(ticker.clone(), date)) else {
            return Ok(());
        };
        value = quantity
            .checked_mul(*price)
            .and_then(|line| value.checked_add(line))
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
    let value = round8(value);
    if value > Decimal::ZERO {
        let invested = round8(basis.unwrap_or(value));
        add_if_absent(created, account, date, value, invested, existing);
    }
    Ok(())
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

/// Writes a replayed history over the stored one, day by day: a DERIVED row on a replayed day
/// takes the new figures, a missing day is inserted, and every other row (MANUAL ones, days the
/// replay does not draw such as weekends, holidays or days before the first trade) is left alone.
async fn persist_replacing(
    conn: &mut DbHandle<'_>,
    account: &Account,
    replayed: &[NewSnapshot],
    now: DateTime<Utc>,
) -> AppResult<usize> {
    let mut written = 0usize;
    for snapshot in replayed {
        let updated = crate::db::query(
            "UPDATE balance_snapshot SET balance = $3, invested_amount = $4 \
             WHERE account_id = $1 AND date = $2 AND source = 'DERIVED'",
        )
        .bind(account.id)
        .bind(snapshot.date)
        .bind(snapshot.balance)
        .bind(snapshot.invested_amount)
        .execute(&mut *conn)
        .await?
        .rows_affected();
        written += if updated > 0 {
            1
        } else {
            snapshots::insert_if_absent(&mut *conn, snapshot, now).await? as usize
        };
    }
    tracing::info!(
        "Rebuilt {written} balance snapshot(s) from the ledger (account={})",
        account.id
    );
    Ok(written)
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
    // INSERT conflict would abort the enclosing PostgreSQL transaction.
    let mut written = 0u64;
    for snapshot in created {
        written += snapshots::insert_if_absent(&mut *conn, snapshot, now).await?;
    }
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
}
