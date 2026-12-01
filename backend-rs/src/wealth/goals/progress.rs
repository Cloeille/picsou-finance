//! GoalService.toProgressResponse and the month figures it is built from.

use std::collections::HashMap;

use crate::db::DbHandle;
use chrono::{Datelike, Months, NaiveDate};
use chrono_tz::Tz;
use rust_decimal::Decimal;

use super::dto::{GoalAllocationResponse, GoalProgressResponse, GoalType};
use super::months::{YearMonth, months_between};
use super::repo::{self, Goal, MonthTable};
use crate::AppState;
use crate::error::{AppError, AppResult};
use crate::ledger::decimal::{HALF_UP, divide, set_scale};
use crate::ledger::model::AccountType;
use crate::ledger::prices::PriceRead;
use crate::ledger::{access, holdings, snapshots, valuation};

/// What every figure is relative to: the prices, today and the zone a creation instant is read in.
pub struct Ctx<'a> {
    pub prices: &'a dyn PriceRead,
    pub today: NaiveDate,
    pub zone: Tz,
}

impl<'a> Ctx<'a> {
    pub fn of(state: &'a AppState) -> Self {
        Self {
            prices: &*state.ledger.prices,
            today: state.clock.today(),
            zone: state.clock.zone(),
        }
    }

    fn current_month(&self) -> YearMonth {
        YearMonth::of(self.today)
    }

    pub fn created_month(&self, goal: &Goal) -> YearMonth {
        YearMonth::of(goal.created_at.with_timezone(&self.zone).date_naive())
    }
}

/// The savings-target figures of a goal.
pub struct Figures {
    pub current_total: Decimal,
    pub percent_complete: Decimal,
    pub months_left: i64,
    pub monthly_needed: Decimal,
    pub avg_monthly_contribution: Option<Decimal>,
    pub is_on_track: bool,
    pub surplus: Decimal,
}

/// Signed live balances (a LOAN counts against the goal), weighted by the goal owner's share.
async fn current_total(
    conn: &mut DbHandle<'_>,
    ctx: &Ctx<'_>,
    goal: &Goal,
) -> sqlx::Result<Decimal> {
    let shares = access::shares_for(&mut *conn, &goal.accounts, goal.member_id).await?;
    let mut total = Decimal::ZERO;
    for account in &goal.accounts {
        let live =
            valuation::signed_live_balance_eur(&mut *conn, ctx.prices, account, ctx.today).await?;
        let share = shares.get(&account.id).copied().unwrap_or_default();
        total += access::weigh(live, share);
    }
    Ok(total)
}

fn require_target(goal: &Goal) -> AppResult<(Decimal, NaiveDate)> {
    match (goal.goal_type, goal.target_amount, goal.deadline) {
        (GoalType::SavingsTarget, Some(target), Some(deadline)) => Ok((target, deadline)),
        _ => Err(not_a_savings_target()),
    }
}

/// requireSavingsTarget: the calendar, the backfills and the month amounts need a deadline.
pub fn not_a_savings_target() -> AppError {
    AppError::BadRequest(
        "This operation applies to savings goals, not to a recurring investment plan".to_owned(),
    )
}

pub async fn figures(conn: &mut DbHandle<'_>, ctx: &Ctx<'_>, goal: &Goal) -> AppResult<Figures> {
    let (target, deadline) = require_target(goal)?;
    let current_total = current_total(&mut *conn, ctx, goal).await?;
    let months_left = months_between(ctx.today, deadline).max(0);
    let needed = target - current_total;
    let monthly_needed = if months_left > 0 {
        divide(needed, Decimal::from(months_left), 2, HALF_UP)
    } else {
        needed
    };
    let percent_complete = if target > Decimal::ZERO {
        divide(current_total, target, 4, HALF_UP) * Decimal::ONE_HUNDRED
    } else {
        Decimal::ZERO
    };
    let avg_monthly_contribution = avg_monthly_contribution(&mut *conn, ctx, goal).await?;
    let is_on_track = is_on_track(&mut *conn, ctx, goal, monthly_needed).await?;
    let surplus = avg_monthly_contribution.map_or(Decimal::ZERO, |avg| avg - monthly_needed);
    Ok(Figures {
        current_total,
        percent_complete,
        months_left,
        monthly_needed,
        avg_monthly_contribution,
        is_on_track,
        surplus,
    })
}

/// The month's objective before any override: (target - current) / months left.
pub async fn monthly_needed(
    conn: &mut DbHandle<'_>,
    ctx: &Ctx<'_>,
    goal: &Goal,
) -> AppResult<Decimal> {
    Ok(figures(conn, ctx, goal).await?.monthly_needed)
}

/// Snapshot deltas over the last three months, weighted by the goal owner's share and summed
/// over the accounts; else the mean of the manual contributions; None when neither has data.
async fn avg_monthly_contribution(
    conn: &mut DbHandle<'_>,
    ctx: &Ctx<'_>,
    goal: &Goal,
) -> sqlx::Result<Option<Decimal>> {
    let since = ctx
        .today
        .checked_sub_months(Months::new(3))
        .and_then(|d| d.with_day0(0))
        .expect("a representable date");
    let shares = access::shares_for(&mut *conn, &goal.accounts, goal.member_id).await?;
    let mut total = Decimal::ZERO;
    let mut with_data = 0;
    for account in &goal.accounts {
        let rows = snapshots::find_recent_by_account(&mut *conn, account.id, since).await?;
        if let (Some(first), Some(last)) = (rows.first(), rows.last())
            && rows.len() >= 2
        {
            let months = months_between(first.date, last.date).max(1);
            let mut delta = last.balance - first.balance;
            if account.account_type == AccountType::Loan {
                delta = -delta;
            }
            let share = shares.get(&account.id).copied().unwrap_or_default();
            total += divide(
                access::weigh(delta, share),
                Decimal::from(months),
                2,
                HALF_UP,
            );
            with_data += 1;
        }
    }
    if with_data > 0 {
        return Ok(Some(total));
    }
    let manuals = repo::month_amounts(&mut *conn, MonthTable::Manual, goal.id).await?;
    if manuals.is_empty() {
        return Ok(None);
    }
    let sum: Decimal = manuals.values().sum();
    Ok(Some(divide(sum, Decimal::from(manuals.len()), 2, HALF_UP)))
}

/// Σ effective >= Σ objective over the months from creation to the current one (excluded);
/// months without data are skipped, and no data at all is the benefit of the doubt.
async fn is_on_track(
    conn: &mut DbHandle<'_>,
    ctx: &Ctx<'_>,
    goal: &Goal,
    monthly_needed: Decimal,
) -> sqlx::Result<bool> {
    if monthly_needed <= Decimal::ZERO {
        return Ok(true);
    }
    let current = ctx.current_month();
    let mut cursor = ctx.created_month(goal);
    if cursor >= current {
        return Ok(true);
    }
    let overrides = repo::month_amounts(&mut *conn, MonthTable::Override, goal.id).await?;
    let manuals = repo::month_amounts(&mut *conn, MonthTable::Manual, goal.id).await?;
    let actuals = MonthActuals::load(&mut *conn, ctx, goal).await?;
    let mut objective = Decimal::ZERO;
    let mut effective = Decimal::ZERO;
    let mut any = false;
    while cursor < current {
        let ym = cursor.to_string();
        let actual = match manuals.get(&ym) {
            Some(manual) => Some(*manual),
            None => actuals.of(cursor),
        };
        if let Some(actual) = actual {
            objective += overrides.get(&ym).copied().unwrap_or(monthly_needed);
            effective += actual;
            any = true;
        }
        cursor = cursor.plus_months(1);
    }
    Ok(!any || effective >= objective)
}

/// End-of-month balance minus end-of-previous-month balance, weighted by the goal owner's share
/// and summed over the accounts that have both (a LOAN paid down counts as progress); None for a
/// future month or without data.
pub async fn actual_for_month(
    conn: &mut DbHandle<'_>,
    ctx: &Ctx<'_>,
    goal: &Goal,
    ym: YearMonth,
) -> sqlx::Result<Option<Decimal>> {
    Ok(MonthActuals::load(conn, ctx, goal).await?.of(ym))
}

/// [`actual_for_month`] for any month of one goal, from the shares and the balance history
/// read once: a goal's calendar or on-track check spans every month since its creation.
pub struct MonthActuals<'g> {
    goal: &'g Goal,
    current: YearMonth,
    shares: HashMap<i64, Decimal>,
    /// Each account's snapshot balances, oldest first, up to the end of the current month.
    balances: HashMap<i64, Vec<(NaiveDate, Decimal)>>,
}

impl<'g> MonthActuals<'g> {
    pub async fn load(
        conn: &mut DbHandle<'_>,
        ctx: &Ctx<'_>,
        goal: &'g Goal,
    ) -> sqlx::Result<Self> {
        let current = ctx.current_month();
        let shares = access::shares_for(&mut *conn, &goal.accounts, goal.member_id).await?;
        let ids: Vec<i64> = goal.accounts.iter().map(|a| a.id).collect();
        let mut balances: HashMap<i64, Vec<(NaiveDate, Decimal)>> = HashMap::new();
        if !ids.is_empty() {
            let rows: Vec<(i64, NaiveDate, Decimal)> = crate::db::query_as(
                "SELECT account_id, date, balance FROM balance_snapshot \
                 WHERE account_id = ANY($1) AND date <= $2 ORDER BY account_id, date",
            )
            .bind(&ids)
            .bind(current.at_end_of_month())
            .fetch_all(&mut *conn)
            .await?;
            for (account_id, date, balance) in rows {
                balances
                    .entry(account_id)
                    .or_default()
                    .push((date, balance));
            }
        }
        Ok(Self {
            goal,
            current,
            shares,
            balances,
        })
    }

    /// The balance of the latest snapshot dated on or before `date`, as
    /// `snapshots::find_latest_on_or_before` reads it (one row per account and day).
    fn on_or_before(&self, account_id: i64, date: NaiveDate) -> Option<Decimal> {
        let rows = self.balances.get(&account_id)?;
        let end = rows.partition_point(|(d, _)| *d <= date);
        end.checked_sub(1).map(|i| rows[i].1)
    }

    pub fn of(&self, ym: YearMonth) -> Option<Decimal> {
        if ym > self.current {
            return None;
        }
        let previous_end = ym.plus_months(-1).at_end_of_month();
        let this_end = ym.at_end_of_month();
        let mut total = Decimal::ZERO;
        let mut any = false;
        for account in &self.goal.accounts {
            if let (Some(previous), Some(current)) = (
                self.on_or_before(account.id, previous_end),
                self.on_or_before(account.id, this_end),
            ) {
                let mut delta = current - previous;
                if account.account_type == AccountType::Loan {
                    delta = -delta;
                }
                let share = self.shares.get(&account.id).copied().unwrap_or_default();
                total += access::weigh(delta, share);
                any = true;
            }
        }
        any.then(|| set_scale(total, 2, HALF_UP))
    }
}

async fn allocation_responses(
    conn: &mut DbHandle<'_>,
    goal: &Goal,
) -> sqlx::Result<Vec<GoalAllocationResponse>> {
    if goal.allocations.is_empty() {
        return Ok(Vec::new());
    }
    let mut names: HashMap<String, Option<String>> = HashMap::new();
    if let Some(account) = goal.accounts.first() {
        for holding in holdings::find_by_account(&mut *conn, account.id).await? {
            names.insert(holding.ticker, holding.name);
        }
    }
    Ok(goal
        .allocations
        .iter()
        .map(|a| GoalAllocationResponse {
            ticker: a.ticker.clone(),
            name: names.get(&a.ticker).cloned().flatten(),
            monthly_amount: a.monthly_amount,
        })
        .collect())
}

/// GoalService.toProgressResponse: branches on the type, since a recurring plan has no target.
pub async fn to_response(
    state: &AppState,
    conn: &mut DbHandle<'_>,
    goal: &Goal,
) -> AppResult<GoalProgressResponse> {
    let responder = state.wealth.savings.account_responses()?;
    let mut accounts = Vec::with_capacity(goal.accounts.len());
    for account in &goal.accounts {
        accounts.push(responder.to_response_on(state, &mut *conn, account).await?);
    }
    let ctx = Ctx::of(state);
    let mut response = GoalProgressResponse {
        id: goal.id,
        name: goal.name.clone(),
        goal_type: goal.goal_type,
        target_amount: None,
        deadline: None,
        created_at: goal.created_at,
        history_start_month: goal.history_start_month.clone(),
        accounts,
        current_total: Decimal::ZERO,
        percent_complete: None,
        months_left: 0,
        monthly_needed: None,
        avg_monthly_contribution: None,
        is_on_track: true,
        surplus: None,
        monthly_amount: goal.monthly_amount,
        expected_return: goal.expected_return,
        start_date: goal.start_date,
        end_date: goal.end_date,
        allocations: Vec::new(),
    };
    match goal.goal_type {
        GoalType::RecurringInvestment => {
            response.current_total = current_total(&mut *conn, &ctx, goal).await?;
            response.allocations = allocation_responses(&mut *conn, goal).await?;
        }
        GoalType::SavingsTarget => {
            let f = figures(&mut *conn, &ctx, goal).await?;
            response.target_amount = goal.target_amount;
            response.deadline = goal.deadline;
            response.current_total = f.current_total;
            response.percent_complete = Some(f.percent_complete);
            response.months_left = f.months_left;
            response.monthly_needed = Some(f.monthly_needed);
            response.avg_monthly_contribution = f.avg_monthly_contribution;
            response.is_on_track = f.is_on_track;
            response.surplus = Some(f.surplus);
        }
    }
    Ok(response)
}
