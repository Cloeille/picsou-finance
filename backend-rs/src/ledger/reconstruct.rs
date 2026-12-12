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

use super::decimal::{HALF_UP, divide};
use super::manual_ledger::to_eur_or_fail;
use super::model::{Account, AccountHolding, AccountType, Transaction, TransactionType};
use super::prices::{PriceNeeds, PriceRead};
use super::snapshots::{self, NewSnapshot};
use super::transactions;
use crate::AppState;
use crate::error::{AppError, AppResult};

/// Whether this account type can be reconstructed from a complete synced ledger: cash accounts
/// whose balance is a ledger sum (excluding liabilities, whose rows include pending card lines)
/// and securities wrappers (`Pea`, `CompteTitres`) replayed from their trade stream.
fn is_reconstructable_type(account_type: AccountType) -> bool {
    matches!(account_type, AccountType::Pea | AccountType::CompteTitres)
        || (account_type.is_ledger() && !account_type.is_liability())
}

fn is_reconstructable_account(account: &Account) -> bool {
    !account.is_manual && is_reconstructable_type(account.account_type)
}

/// Rebuilds the holes of one account's history inside the caller's transaction: a failed
/// reconstruction rolls back with the import. `balance_as_of_eur` is the balance recorded at
/// `as_of`; only ledger rows dated on or before `as_of` are walked back from it. Returns how many
/// snapshots were created. `holdings_only_anchor` states that the anchor balance is exactly the
/// holdings value (IBKR/TR securities accounts): trades are then internal share/cash conversions
/// and are not walked as cash movements.
#[allow(clippy::too_many_arguments)]
pub async fn reconstruct(
    conn: &mut DbHandle<'_>,
    account: &Account,
    prices: &dyn PriceRead,
    balance_as_of_eur: Decimal,
    holdings_only_anchor: bool,
    as_of: NaiveDate,
    now: DateTime<Utc>,
    zone: Tz,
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
        securities(
            conn,
            account,
            prices,
            &ledger,
            balance_as_of_eur,
            holdings_only_anchor,
            as_of,
            zone,
        )
        .await?
    } else {
        cash(conn, account, prices, &ledger, balance_as_of_eur, as_of).await?
    };
    persist(conn, account, &created, now).await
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
/// row lock at READ COMMITTED: under PostgreSQL REPEATABLE READ the snapshot would be fixed before
/// waiting on `FOR UPDATE`, reading stale pre-commit data from a concurrent sync. Each account is
/// wrapped in a savepoint, so
/// one account's failure rolls back only its own writes. Every FX rate the sweep can need is
/// resolved before the write transaction opens and served from a frozen in-memory view, so no
/// provider is awaited while the transaction is held. A failure is logged by the callers and
/// never fails the sync. Returns how many snapshots were created.
pub async fn reconstruct_accounts(
    state: &AppState,
    member_id: i64,
    account_ids: &[i64],
) -> AppResult<usize> {
    if account_ids.is_empty() {
        return Ok(0);
    }
    sweep(state, member_id, Some(account_ids)).await
}

/// Fortuneo's stable provenance: its external account ids carry the `ft_` prefix, which survives
/// a provider-label rename (the provider column is user-editable). The provider fallback only
/// applies to non-Enable-Banking rows: an Enable Banking account at Fortuneo carries the
/// institution name in `provider` but is identified by its requisition, not by Fortuneo.
pub fn is_fortuneo_account(account: &Account) -> bool {
    account
        .external_account_id
        .as_deref()
        .is_some_and(|id| id.starts_with("ft_"))
        || (account.requisition_id.is_none()
            && account.provider.as_deref() == Some(super::providers::FORTUNEO))
}

/// Whether the once-per-cycle member sweep covers this account. Sidecar-bank accounts are
/// reconstructed by their own job's post-commit sweep, Fortuneo by its own after_commit pass
/// (scoped to complete ledgers) and IBKR by its guarded trade-history importer, so the sweep
/// leaves them out to never reconstruct an account twice. Enable Banking accounts are identified
/// by their requisition id, never by the institution name stored in `provider`: an Enable Banking
/// account at BNP Paribas or Fortuneo is not a sidecar/Fortuneo account.
fn kept_by_member_sweep(account: &Account, explicit_ids: bool) -> bool {
    if explicit_ids {
        return true;
    }
    if account.requisition_id.is_some() {
        return true;
    }
    let external = account.external_account_id.as_deref();
    if is_fortuneo_account(account)
        || external.is_some_and(|id| id.starts_with("ibkr_"))
        || account.provider.as_deref() == Some("Interactive Brokers")
    {
        return false;
    }
    // Sidecar job accounts are recognised by their stable external-id prefix (bnp_ covers
    // Hello bank! too); the provider fallback only catches prefixed-less rows of those same
    // connectors and never an Enable Banking row (requisition_id checked above).
    if external.is_some_and(|id| {
        super::providers::SIDECAR_ID_PREFIXES
            .iter()
            .any(|p| id.starts_with(p))
    }) {
        return false;
    }
    !account.provider.as_deref().is_some_and(|p| {
        super::sidecar::SidecarBank::ALL
            .iter()
            .any(|b| b.provider() == p)
    })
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
/// created. Sidecar-bank accounts are left out: their own queued job sweeps them after its
/// commit, so an account is never reconstructed by two sweeps.
pub async fn reconstruct_member_accounts(state: &AppState, member_id: i64) -> AppResult<usize> {
    sweep(state, member_id, None).await
}

/// Rebuilds the history holes of the accounts one bank's job wrote for `member_id`, after that
/// job committed — scoped to the job's bank, not to every sidecar account of the member. The
/// source identity is the `external_account_id` prefix (which also covers sibling brands on the
/// same platform, e.g. Hello bank! under `bnp_`); the provider label is only a fallback for rows
/// without a prefixed id. Same transaction discipline as [`reconstruct_member_accounts`].
pub async fn reconstruct_provider_accounts(
    state: &AppState,
    member_id: i64,
    id_prefix: &str,
    provider: &str,
) -> AppResult<usize> {
    // `requisition_id IS NULL` keeps Enable Banking rows out: their `provider` holds the
    // institution name, which can coincide with a sidecar bank's display name.
    let ids: Vec<i64> = crate::db::query_scalar(
        "SELECT a.id FROM account a \
         WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.is_manual = false \
           AND a.requisition_id IS NULL \
           AND (substr(a.external_account_id, 1, length($2)) = $2 OR a.provider = $3)",
    )
    .bind(member_id)
    .bind(id_prefix)
    .bind(provider)
    .fetch_all(&mut state.db.pool_handle())
    .await?;
    reconstruct_accounts(state, member_id, &ids).await
}

async fn sweep(state: &AppState, member_id: i64, account_ids: Option<&[i64]>) -> AppResult<usize> {
    let today = state.clock.today();
    let now = state.clock.now();
    let zone = state.clock.zone();
    // Resolve only the currencies of live, synced target accounts (and their synced rows) before
    // opening the write transaction.
    let needs = currency_needs(&mut state.db.pool_handle(), member_id, account_ids).await?;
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
    for account in list
        .iter()
        .filter(|a| is_reconstructable_account(a) && kept_by_member_sweep(a, account_ids.is_some()))
    {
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
                // Explicit signal: a securities account whose connector reports no cash balance
                // has a holdings-only anchor (IBKR/TR-style); one with a cash balance carries
                // the pocket in its anchor.
                // None means the connector never reports a cash pocket (IBKR/TR);
                // Some(0) is a real, emptied pocket whose deposits must still replay.
                account.cash_balance.is_none(),
                anchor.date,
                now,
                zone,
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
            let providers: Vec<String> = super::sidecar::SidecarBank::ALL
                .iter()
                .map(|b| b.provider().to_string())
                .collect();
            let prefixes: Vec<String> = super::providers::SIDECAR_ID_PREFIXES
                .iter()
                .map(|p| p.to_string())
                .collect();
            // Enable Banking rows (requisition_id set) always belong to the member sweep, even
            // when the institution name matches a sidecar bank or Fortuneo. Sidecar rows are
            // excluded by their stable external-id prefix, with the provider label as fallback.
            let mut prefix_conds = String::new();
            for i in 0..prefixes.len() {
                prefix_conds.push_str(&format!(
                    " OR substr(a.external_account_id, 1, length(${p})) = ${p}",
                    p = i + 4
                ));
            }
            let provider_sql = format!(
                "AND (a.requisition_id IS NOT NULL OR (a.provider IS NULL OR (a.provider <> ALL($3) AND a.provider <> 'Interactive Brokers')))                  AND (a.requisition_id IS NOT NULL OR a.external_account_id IS NULL OR (substr(a.external_account_id, 1, 3) <> 'ft_' AND substr(a.external_account_id, 1, 4) <> 'ibkr' AND NOT (FALSE{prefix_conds}))) ",
            );
            let query = format!(
                "SELECT DISTINCT a.currency FROM account a
                 WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.is_manual = false
                   AND a.type::text = ANY($2)
                   {provider_sql}
                 UNION SELECT DISTINCT t.native_currency FROM \"transaction\" t
                 JOIN account a ON a.id = t.account_id
                 WHERE a.member_id = $1 AND a.deleted_at IS NULL AND a.is_manual = false
                   AND a.type::text = ANY($2)
                   {provider_sql}
                   AND t.is_manual = false AND t.native_currency IS NOT NULL"
            );
            let mut q = crate::db::query_scalar(&query)
                .bind(member_id)
                .bind(&eligible_types)
                .bind(&providers);
            for prefix in &prefixes {
                q = q.bind(prefix);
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
    // Opening-balance guard, same as the securities path: a stored snapshot dated before the
    // first movement must match the implied opening balance (anchor minus every movement), or a
    // movement missing from the ledger would silently shift every reconstructed day.
    if let Some(pre) =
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
    let mut existing: HashMap<NaiveDate, Decimal> =
        existing_snaps.iter().map(|s| (s.date, s.balance)).collect();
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
/// first day the ledger mentions it. The cash pocket stays out (see [`fixed_lines`]).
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
    balance_as_of_eur: Decimal,
    holdings_only_anchor: bool,
    as_of: NaiveDate,
    zone: Tz,
) -> AppResult<Vec<NewSnapshot>> {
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
        return Ok(Vec::new());
    };
    if first_day >= as_of {
        return Ok(Vec::new());
    }
    let last_day = as_of - Days::new(1);
    // The walk starts at the first cash event (a deposit can precede the first trade), not at the
    // first trade: the days in between are cash-only and still belong to the history.
    let first_event_day = ledger
        .iter()
        .filter(|tx| tx.date <= as_of)
        .map(|tx| tx.date)
        .min()
        .unwrap_or(first_day);
    let holdings = super::holdings::find_by_account(&mut *conn, account.id).await?;
    // One price load for the traded lines, today's holdings, and the lines a conversion could
    // bring in. A conversion on `as_of` itself is read too: the replay never applies it (it stops
    // the day before), but today's holdings already show it, so the anchor must count its sale.
    let movements = conversion_movements(ledger, as_of);
    // Both spellings of every ticker: price_snapshot may store the upper-cased one.
    let tickers: Vec<String> = trades
        .iter()
        .chain(movements.iter())
        .filter_map(|tx| tx.ticker.clone())
        .chain(holdings.iter().map(|h| h.ticker.clone()))
        .flat_map(|t| [t.clone(), t.to_uppercase()])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    // The anchor date is priced too, to value the holdings there and derive the cash at anchor.
    let prices_map: HashMap<(String, NaiveDate), Decimal> =
        super::prices::price_history(&mut *conn, &tickers, first_day, as_of)
            .await?
            .into_iter()
            .map(|p| ((p.ticker, p.date), p.price_eur))
            .collect();
    // No price data at all over the replay window (empty price_snapshot, or a failed backfill):
    // draw nothing rather than freezing flat fixed-line values a later sync could never overwrite.
    // The anchor date's own price does not count: it is outside the replayed days.
    let window_has_prices = prices_map
        .keys()
        .any(|(_, d)| *d >= first_day && *d <= last_day);
    if !window_has_prices {
        return Ok(Vec::new());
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
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let ever_priced: HashSet<String> = if lookup.is_empty() {
        HashSet::new()
    } else {
        super::prices::priced_tickers(&mut *conn, &lookup)
            .await?
            .into_iter()
            .map(|t| t.to_uppercase())
            .collect()
    };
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
    let converted = conversions(&movements, &trades, last_day, &prices_map);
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
    let mut existing = existing_dates(conn, account.id, first_event_day, last_day).await?;
    let excess = unrecorded_exits(&holdings, &anchor_trades);

    // Cash pocket: every synced row dated on or before the anchor is a cash event -- trades move
    // cash through their execution price and fees, any other row (deposit, dividend, fee...) by
    // its amount. A BUY/SELL row without ticker or quantity cannot be replayed: skip the account
    // rather than write history from an incomplete trade stream.
    let is_trade = |tx: &&Transaction| {
        matches!(
            tx.tx_type,
            Some(TransactionType::Buy | TransactionType::Sell)
        ) && tx.ticker.is_some()
            && tx.quantity.is_some()
    };
    let mut events: Vec<&Transaction> = ledger.iter().filter(|tx| tx.date <= as_of).collect();
    events.sort_by_key(|tx| tx.date);
    if events.iter().any(|tx| {
        matches!(
            tx.tx_type,
            Some(TransactionType::Buy | TransactionType::Sell)
        ) && (tx.ticker.is_none() || tx.quantity.is_none())
    }) {
        tracing::warn!(
            "History reconstruction skipped account {}: a synced trade lacks ticker or quantity, the position replay is unknown",
            account.id
        );
        return Ok(Vec::new());
    }
    // Replay the whole trade stream once to value the holdings at the anchor; a held line with no
    // price on the anchor date makes the cash at anchor unknown: skip the account. A holdings-only
    // anchor has no cash to derive, so it needs no anchor price.
    let mut final_held: BTreeMap<String, Position> = BTreeMap::new();
    for trade in &trades {
        apply(&mut final_held, trade, prices).await?;
    }
    // A sale beyond the replayed quantity drives the position negative: the trade stream is
    // incomplete (or wrong), so the account is skipped. Lines that left through a conversion are
    // exempt: their shares arrive via a non-trade movement the trade replay never sees.
    let converted: std::collections::HashSet<&str> = movements
        .iter()
        .filter_map(|tx| tx.ticker.as_deref())
        .collect();
    if final_held
        .iter()
        .any(|(ticker, p)| p.quantity < Decimal::ZERO && !converted.contains(ticker.as_str()))
    {
        tracing::warn!(
            "History reconstruction skipped account {}: the replay drives a position negative",
            account.id
        );
        return Ok(Vec::new());
    }
    let mut anchor_value = Decimal::ZERO;
    for (ticker, position) in &final_held {
        if holdings_only_anchor {
            break;
        }
        let upper = ticker.to_uppercase();
        let quantity = position.quantity - excess.get(&upper).copied().unwrap_or_default();
        if quantity <= Decimal::ZERO || fixed_tickers.contains(&upper) {
            continue;
        }
        // The anchor date is priced when it has a snapshot; otherwise the latest price on or
        // before it stands in for it.
        // The anchor date is priced when it has a snapshot; otherwise the latest price on or
        // before it stands in for it (both spellings of the ticker).
        let upper = ticker.to_uppercase();
        let price = prices_map
            .get(&(ticker.clone(), as_of))
            .copied()
            .or_else(|| {
                prices_map
                    .iter()
                    .filter(|((t, d), _)| t.to_uppercase() == upper && *d <= as_of)
                    .max_by_key(|((_, d), _)| *d)
                    .map(|(_, p)| *p)
            });
        let Some(price) = price else {
            tracing::warn!(
                "History reconstruction skipped account {}: no price for {} on or before the anchor date, the cash is unknown",
                account.id,
                ticker
            );
            return Ok(Vec::new());
        };
        anchor_value = anchor_value
            .checked_add(quantity.checked_mul(price).ok_or_else(overflow)?)
            .ok_or_else(overflow)?;
    }
    anchor_value = anchor_value
        .checked_add(fixed_on(&fixed, as_of, &final_held, &excess, &traded)?.0)
        .ok_or_else(overflow)?;
    // A holdings-only anchor has no cash pocket to derive: the balance is the securities value.
    let cash_at_anchor = if holdings_only_anchor {
        Decimal::ZERO
    } else {
        balance_as_of_eur - anchor_value
    };
    // A live quote or FX rate that differs from price_snapshot would turn the gap into phantom
    // cash; a negative implied cash means the anchor cannot be explained by the replay at all, so
    // the account is skipped rather than written with wrong days.
    if !holdings_only_anchor && cash_at_anchor < Decimal::new(-1, 2) {
        tracing::warn!(
            "History reconstruction skipped account {}: implied cash at the anchor is negative ({cash_at_anchor} EUR)",
            account.id
        );
        return Ok(Vec::new());
    }

    let mut effects: Vec<Decimal> = Vec::with_capacity(events.len());
    for event in &events {
        if holdings_only_anchor && is_trade(event) {
            // No cash pocket: the trade's cash leg is discarded, not converted.
            effects.push(Decimal::ZERO);
            continue;
        }
        if is_trade(event) {
            // A trade without an execution price still moved cash by its recorded amount.
            let effect = match event.price_per_unit {
                Some(price) => {
                    let quantity = event.quantity.unwrap_or(Decimal::ZERO).abs();
                    let gross = to_eur_or_fail(
                        prices,
                        quantity.checked_mul(price).ok_or_else(overflow)?,
                        &event.native_currency,
                    )
                    .await?;
                    let fees = to_eur_or_fail(
                        prices,
                        event.fees.map(|f| f.abs()).unwrap_or(Decimal::ZERO),
                        &event.native_currency,
                    )
                    .await?;
                    if event.tx_type == Some(TransactionType::Buy) {
                        Decimal::ZERO
                            .checked_sub(gross.checked_add(fees).ok_or_else(overflow)?)
                            .ok_or_else(overflow)?
                    } else {
                        gross.checked_sub(fees).ok_or_else(overflow)?
                    }
                }
                None => to_eur_or_fail(prices, event.amount, &event.native_currency).await?,
            };
            effects.push(effect);
        } else {
            effects.push(to_eur_or_fail(prices, event.amount, &event.native_currency).await?);
        }
    }
    // A holdings-only anchor has no cash pocket: trades are internal share/cash conversions and
    // must not be walked as cash movements, or earlier days would be double-counted.
    if holdings_only_anchor {
        for (event, effect) in events.iter().zip(effects.iter_mut()) {
            if is_trade(event) {
                *effect = Decimal::ZERO;
            }
        }
    }
    // Walk the cash backward: before the first event the account held only that cash.
    let effects_total = effects.iter().try_fold(Decimal::ZERO, |acc, e| {
        acc.checked_add(*e).ok_or_else(overflow)
    })?;
    let mut cash = cash_at_anchor
        .checked_sub(effects_total)
        .ok_or_else(overflow)?;
    // Reconcile against the latest stored snapshot before the first event too: a movement
    // missing between it and the anchor would otherwise go unnoticed.
    if let Some(pre) =
        snapshots::find_latest_on_or_before(conn, account.id, first_event_day - Days::new(1), None)
            .await?
    {
        let implied = round8(cash);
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

    let mut created = Vec::new();
    let mut held: BTreeMap<String, Position> = BTreeMap::new();
    let mut next = 0;
    let mut ev = 0;
    let mut day = first_event_day;
    while day < as_of {
        while next < trades.len() && trades[next].date <= day {
            apply(&mut held, trades[next], prices).await?;
            next += 1;
        }
        while ev < events.len() && events[ev].date <= day {
            cash = cash.checked_add(effects[ev]).ok_or_else(overflow)?;
            ev += 1;
        }
        // The derived balance is the full account value: securities plus the cash pocket. A
        // stored day the replay cannot reconcile skips the whole account instead of filling
        // holes from an unreconciled replay.
        // A stored day the replay cannot value (e.g. a weekend or holiday with no
        // price_snapshot) is skipped, not reconciled: it cannot contradict the replay.
        if let Some((value, invested)) = value_on(
            day,
            &held,
            &excess,
            &fixed_tickers,
            fixed_on(&fixed, day, &held, &excess, &traded)?,
            &prices_map,
            cash,
        )? {
            if let Some(stored) = existing.get(&day) {
                if (value - stored).abs() > Decimal::new(1, 2) {
                    tracing::warn!(
                        "History reconstruction skipped account {}: its ledger does not reconcile with the stored snapshot of {}",
                        account.id,
                        day
                    );
                    return Ok(Vec::new());
                }
            } else if value > Decimal::ZERO {
                add_if_absent(&mut created, account, day, value, invested, &mut existing);
            }
        }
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
fn unrecorded_exits(
    holdings: &[AccountHolding],
    trades: &[&Transaction],
) -> HashMap<String, Decimal> {
    if holdings.is_empty() {
        return HashMap::new();
    }
    let mut held_today: HashMap<String, Decimal> = HashMap::new();
    for holding in holdings {
        *held_today.entry(holding.ticker.to_uppercase()).or_default() += holding.quantity;
    }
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
/// the replay always did. The cash pocket is left out: the ledger records no deposit, so its
/// past balance is unknown, and counting today's on past days would double recent sale proceeds.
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
/// quantity under another ticker (the new line in). A movement under the same ticker (a reverse
/// split: old count out, new count in) is not a conversion and is left as it was, and so is an
/// "out" that does not match the position (a restructuring the ledger only partly shows) or a
/// group where two lines go out whole.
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
        let synthetic = conversion_schedule(&by_group, trades, &unpriced_entries);
        let mut events: Vec<&Transaction> =
            trades.iter().copied().chain(synthetic.iter()).collect();
        // Stable: on one day the trades come first, then the conversions, as in the replay.
        events.sort_by_key(|tx| tx.date);
        let newly_unpriced: Vec<i64> = synthetic
            .iter()
            .filter(|tx| tx.tx_type == Some(TransactionType::Buy))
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
/// so the day claims no gain rather than a wrong one.
fn value_on(
    date: NaiveDate,
    held: &BTreeMap<String, Position>,
    excess: &HashMap<String, Decimal>,
    fixed_tickers: &HashSet<String>,
    (fixed_value, fixed_basis): (Decimal, Decimal),
    prices_map: &HashMap<(String, NaiveDate), Decimal>,
    cash: Decimal,
) -> AppResult<Option<(Decimal, Decimal)>> {
    // The priced positions keep their rule (an unknown cost makes their basis their value, so no
    // gain is claimed on them); the fixed lines' basis is known and added apart, so one unknown
    // cost never discards it.
    let mut priced_value = Decimal::ZERO;
    let mut basis = Some(Decimal::ZERO);
    for (ticker, position) in held {
        let upper = ticker.to_uppercase();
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
    // The derived balance is the full account value: securities plus the cash pocket, rounded
    // once so both engines agree.
    let value = priced_value
        .checked_add(fixed_value)
        .and_then(|v| v.checked_add(cash))
        .ok_or_else(overflow)?;
    let invested = basis
        .unwrap_or(priced_value)
        .checked_add(fixed_basis)
        .and_then(|v| v.checked_add(cash))
        .ok_or_else(overflow)?;
    Ok(Some((round8(value), round8(invested))))
}

async fn existing_dates(
    conn: &mut DbHandle<'_>,
    account_id: i64,
    from: NaiveDate,
    to: NaiveDate,
) -> sqlx::Result<HashMap<NaiveDate, Decimal>> {
    Ok(
        snapshots::find_by_account_between(conn, account_id, from, to)
            .await?
            .into_iter()
            .map(|s| (s.date, s.balance))
            .collect(),
    )
}

/// Rounds a derived EUR value to 8 places, the column's scale, so PostgreSQL and SQLite agree.
fn round8(value: Decimal) -> Decimal {
    divide(value, Decimal::ONE, 8, HALF_UP)
}

/// Converts a walk-currency value to EUR at the anchor's rate basis.
fn to_eur_pre(value: Decimal, rate: Option<Decimal>) -> Decimal {
    match rate {
        Some(r) => round8(value * r),
        None => round8(value),
    }
}

fn add_if_absent(
    created: &mut Vec<NewSnapshot>,
    account: &Account,
    date: NaiveDate,
    balance: Decimal,
    invested: Decimal,
    existing: &mut HashMap<NaiveDate, Decimal>,
) {
    if let std::collections::hash_map::Entry::Vacant(entry) = existing.entry(date) {
        entry.insert(balance);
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
        let synthetic = conversions(&[&out_old, &in_new], &[&buy_old], last_day, &HashMap::new());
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
        );
        assert_eq!(synthetic.len(), 2);
        assert_eq!(synthetic[0].tx_type, Some(TransactionType::Sell));
        assert_eq!(synthetic[0].ticker.as_deref(), Some("OLD"));
        assert_eq!(synthetic[1].tx_type, Some(TransactionType::Buy));
        assert_eq!(synthetic[1].ticker.as_deref(), Some("NEW"));
    }
}
