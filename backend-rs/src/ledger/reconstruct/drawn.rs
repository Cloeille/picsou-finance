//! The one-time correction of the days drawn by 1.3.17 and before (#1651). Those versions valued
//! a closed holding at the stored prices, which the price source restates for later splits and
//! rights issues, and did not read a split under the line's own ticker. The replay no longer does,
//! but it only fills holes: without this, a curve drawn wrong would stay wrong.

use std::collections::HashMap;

use chrono::{Days, NaiveDate};
use rust_decimal::Decimal;

use super::{FrozenRates, Purpose, Replay, currency_needs, is_drawn, is_redrawable, securities};
use crate::AppState;
use crate::db::AsDbHandle;
use crate::error::AppResult;
use crate::ledger::model::{Account, BalanceSnapshot};
use crate::ledger::snapshots::{self, NewSnapshot};
use crate::ledger::{accounts, cash_history, members, transactions};
use crate::setup_auth::settings;

/// Set once every account was read without an error.
const DONE: &str = "history.closed_holdings_corrected";

/// Corrects, once per instance, the past days whose figure is the one the versions before #1651
/// drew, by what that version got wrong and nothing else. An account that fails (a missing FX
/// rate) keeps its days, does not stop the others, and has the whole pass run again at the next
/// start: a corrected day is no longer the figure of then, so running again changes nothing.
/// Returns how many days were corrected.
pub async fn correct_drawn_history(state: &AppState) -> AppResult<usize> {
    if settings::read(state, DONE).await?.is_some() {
        return Ok(0);
    }
    let (mut total, mut complete) = (0, true);
    for member in members::find_all(&state.db).await? {
        let redrawable: Vec<Account> = accounts::find_all_by_member(&state.db, member.id)
            .await?
            .into_iter()
            .filter(is_redrawable)
            .collect();
        if redrawable.is_empty() {
            continue;
        }
        let ids: Vec<i64> = redrawable.iter().map(|account| account.id).collect();
        let needs = currency_needs(&mut state.db.pool_handle(), member.id, Some(&ids)).await?;
        let prices = FrozenRates::resolve(state, &needs).await;
        for account in &redrawable {
            match correct_account(state, account, &prices).await {
                Ok(days) => total += days,
                Err(e) => {
                    complete = false;
                    tracing::warn!(
                        "The past days of account {} could not be checked against the prices of \
                         its orders; they are at the next start: {e}",
                        account.id
                    );
                }
            }
        }
    }
    if complete {
        settings::upsert(&state.db, DONE, "true", state.clock.now()).await?;
    }
    Ok(total)
}

/// One account, in its own transaction: replayed by the rules of then and by those of now, from
/// the same trades, prices and cash. A day both draw alike has nothing to correct.
async fn correct_account(
    state: &AppState,
    account: &Account,
    prices: &FrozenRates,
) -> AppResult<usize> {
    let zone = state.clock.zone();
    let mut tx = state.db.begin().await?;
    // A sync of the member writes the same rows: one waits for the other.
    members::lock_or_throw(&mut tx.as_handle(), account.member_id).await?;
    let ledger =
        transactions::find_synced_by_account(&mut tx.as_handle(), account.id, None).await?;
    // Anchored as the rebuild after a price alias is.
    let Some(anchor) = snapshots::find_latest_on_or_before(
        &mut tx.as_handle(),
        account.id,
        state.clock.today(),
        None,
    )
    .await?
    else {
        return Ok(0);
    };
    let cash = cash_history::of_account(&mut tx.as_handle(), account.id).await?;
    let then = securities(
        &mut tx.as_handle(),
        account,
        prices,
        &ledger,
        anchor.date,
        zone,
        &cash,
        Purpose::AsBefore1651,
    )
    .await?;
    let Some(from) = then.from else {
        return Ok(0);
    };
    let now = securities(
        &mut tx.as_handle(),
        account,
        prices,
        &ledger,
        anchor.date,
        zone,
        &cash,
        Purpose::Redraw,
    )
    .await?;
    let by_day = |replay: &Replay| -> HashMap<NaiveDate, NewSnapshot> {
        let days = replay.days.iter();
        days.map(|day| (day.date, day.clone())).collect()
    };
    let (then_days, now_days) = (by_day(&then), by_day(&now));
    let rows = snapshots::find_by_account_between(
        &mut tx.as_handle(),
        account.id,
        from,
        anchor.date - Days::new(1),
    )
    .await?;
    let mut corrected_days = Vec::new();
    for row in rows.iter().filter(|row| is_drawn(row, zone)) {
        // A day left out now (contradicting orders) keeps its figure, as through a rebuild.
        let (Some(then_day), Some(now_day)) = (then_days.get(&row.date), now_days.get(&row.date))
        else {
            continue;
        };
        let at_today = then.at_today.get(&row.date).copied().unwrap_or_default();
        if let Some((balance, invested)) = corrected(row, then_day, now_day, at_today) {
            // Only while the row is still DERIVED: a balance typed since it was read stays.
            snapshots::update_derived_amounts(
                &mut tx.as_handle(),
                account.id,
                row.date,
                balance,
                invested,
            )
            .await?;
            corrected_days.push(row.date);
        }
    }
    tx.commit().await?;
    if let (Some(first), Some(last)) = (corrected_days.first(), corrected_days.last()) {
        tracing::info!(
            "Corrected {} past day(s) of account {} from {first} to {last}: a holding sold since \
             was drawn at restated prices, or without its split",
            corrected_days.len(),
            account.id
        );
    }
    Ok(corrected_days.len())
}

/// The figures of `row` once corrected: moved by the difference between what the two replays draw
/// that day. None when they draw the same, or when the row is not the figure of `then`: a bank's
/// own balance, another import's total, a day corrected already.
///
/// The row may differ from `then` by `at_today` at most, what the lines without a price add at
/// today's figure: it counts their figure of the day it was drawn, or none before they counted. It
/// stays as it is in the row. The difference must also be under half the correction, or the row is
/// as close to the figure of now.
fn corrected(
    row: &BalanceSnapshot,
    then: &NewSnapshot,
    now: &NewSnapshot,
    at_today: Decimal,
) -> Option<(Decimal, Decimal)> {
    let value = now.balance - then.balance;
    let basis = now.invested_amount - then.invested_amount;
    // A split changes what the shares left were paid, sometimes without changing their value.
    let (apart, correction) = if value.is_zero() {
        (row.invested_amount - then.invested_amount, basis)
    } else {
        (row.balance - then.balance, value)
    };
    // Finary's totals carry their value for basis, and one may come close to `then` by chance.
    let unpriced = if row.balance == row.invested_amount {
        Decimal::ZERO
    } else {
        at_today
    };
    let allowed = unpriced + Decimal::new(1, 2);
    if apart.abs() > allowed || apart.abs() * Decimal::TWO >= correction.abs() {
        return None;
    }
    Some((row.balance + value, row.invested_amount + basis))
}
