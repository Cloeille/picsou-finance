//! ProjectionService: the investable portfolio projected forward under four return assumptions,
//! fed by the member's recurring investment plans, and where the mix is heading.

use std::collections::HashMap;
use std::str::FromStr;

use crate::db::DbHandle;
use chrono::{Datelike, Months, NaiveDate};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use serde::Serialize;

use super::inflow;
use super::math::{jmax, scale2};
use super::pyramid::WealthPyramidResponse;
use crate::accounts::classification::overrides_of;
use crate::accounts::tracked_fund;
use crate::db;
use crate::ledger::access::{self, weigh};
use crate::ledger::decimal::{HALF_UP, round_significant, set_scale};
use crate::ledger::model::WealthTier;
use crate::ledger::prices::PriceRead;

const MIN_YEARS: i64 = 1;
const MAX_YEARS: i64 = 40;
/// MathContext(20, HALF_UP), the precision every monthly compounding step is rounded to.
const DIGITS: u32 = 20;

/// The headline curve compounds the cushion, equity and crypto; property does not grow at an
/// equity rate and would inflate every scenario.
const INVESTABLE: [WealthTier; 3] = [
    WealthTier::SafetyNet,
    WealthTier::Equity,
    WealthTier::Crypto,
];

/// The four curves, as spreads on risky assets: (key, points added to equity and crypto).
fn assumptions() -> [(&'static str, Decimal); 4] {
    [
        ("PESSIMISTIC", Decimal::new(-25, 1)),
        ("CAUTIOUS", Decimal::new(-10, 1)),
        ("REFERENCE", Decimal::ZERO),
        ("OPTIMISTIC", Decimal::new(25, 1)),
    ]
}

/// What each tier is assumed to earn; property and alternatives are not forecast.
fn tier_rate(tier: WealthTier) -> Decimal {
    match tier {
        WealthTier::SafetyNet => Decimal::new(20, 1),
        WealthTier::Equity | WealthTier::Crypto => Decimal::new(75, 1),
        WealthTier::RealEstate | WealthTier::Alternative => Decimal::ZERO,
    }
}

fn is_risky(tier: WealthTier) -> bool {
    matches!(tier, WealthTier::Equity | WealthTier::Crypto)
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionResponse {
    #[serde(with = "crate::accounts::jdecimal")]
    base_value_eur: Decimal,
    #[serde(with = "crate::accounts::jdecimal")]
    monthly_inflow_eur: Decimal,
    #[serde(with = "crate::accounts::jdecimal::option")]
    detected_monthly_inflow_eur: Option<Decimal>,
    #[serde(with = "crate::accounts::jdecimal::option")]
    detected_inflow_prefill_amount_eur: Option<Decimal>,
    detected_inflow_active_months: Option<usize>,
    detected_inflow_account_id: Option<i64>,
    years: i64,
    scenarios: Vec<Scenario>,
    allocation: Vec<AllocationPoint>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Scenario {
    key: &'static str,
    #[serde(with = "crate::accounts::jdecimal")]
    annual_percent: Decimal,
    #[serde(with = "crate::accounts::jdecimal")]
    risky_delta: Decimal,
    points: Vec<Point>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Point {
    date: NaiveDate,
    #[serde(with = "crate::accounts::jdecimal")]
    value_eur: Decimal,
    #[serde(with = "crate::accounts::jdecimal")]
    contributed_eur: Decimal,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AllocationPoint {
    date: NaiveDate,
    tiers: Vec<TierShare>,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TierShare {
    tier: WealthTier,
    #[serde(with = "crate::accounts::jdecimal")]
    value_eur: Decimal,
    #[serde(with = "crate::accounts::jdecimal")]
    percent: Decimal,
    #[serde(with = "crate::accounts::jdecimal::option")]
    target_percent: Option<Decimal>,
}

/// A month as a count of months since year 0, so ranges and offsets are plain integers.
type Month = i32;

fn month_of(date: NaiveDate) -> Month {
    date.year() * 12 + date.month0() as i32
}

fn end_of_month(month: Month) -> NaiveDate {
    let first = NaiveDate::from_ymd_opt(month.div_euclid(12), month.rem_euclid(12) as u32 + 1, 1)
        .expect("valid month");
    first + Months::new(1) - chrono::Days::new(1)
}

/// A recurring plan reduced to how much, where to, at what rate, and when.
#[derive(Debug, Clone, PartialEq)]
struct Plan {
    monthly: Decimal,
    tier: WealthTier,
    annual_percent: Decimal,
    start: Option<Month>,
    end: Option<Month>,
}

impl Plan {
    fn active_in(&self, month: Month) -> bool {
        self.start.is_none_or(|s| month >= s) && self.end.is_none_or(|e| month <= e)
    }
}

/// Money grouped by the rate it earns, one pot per source.
struct Pot {
    tier: WealthTier,
    annual_percent: Decimal,
    amount: Decimal,
}

pub async fn project(
    conn: &mut DbHandle<'_>,
    prices: &dyn PriceRead,
    pyramid: &WealthPyramidResponse,
    member_id: i64,
    requested_years: i64,
    today: NaiveDate,
) -> sqlx::Result<ProjectionResponse> {
    let years = requested_years.clamp(MIN_YEARS, MAX_YEARS);
    let mut mix = [Decimal::ZERO; 5];
    mix[index(WealthTier::SafetyNet)] = pyramid.safety_net.value_eur;
    let mut targets: [Option<Decimal>; 5] = [None; 5];
    for line in &pyramid.tiers {
        mix[index(line.tier)] = line.value_eur;
        targets[index(line.tier)] = Some(line.target_percent);
    }
    let plans = plans_for(conn, member_id).await?;
    let detected = inflow::detect(conn, prices, pyramid, member_id, today).await?;
    let start = month_of(today);
    let base = INVESTABLE
        .iter()
        .fold(Decimal::ZERO, |acc, t| sat_add(acc, mix[index(*t)]));
    let inflow = plans
        .iter()
        .filter(|p| p.active_in(start))
        .fold(Decimal::ZERO, |acc, p| sat_add(acc, p.monthly));
    let scenarios = assumptions()
        .into_iter()
        .map(|(key, delta)| scenario(key, delta, &mix, &plans, start, years))
        .collect();
    Ok(ProjectionResponse {
        base_value_eur: scale2(base),
        monthly_inflow_eur: scale2(inflow),
        detected_monthly_inflow_eur: detected.as_ref().map(|d| d.monthly_eur),
        detected_inflow_prefill_amount_eur: detected.as_ref().and_then(|d| d.prefill_amount_eur),
        detected_inflow_active_months: detected.as_ref().map(|d| d.active_months),
        detected_inflow_account_id: detected.and_then(|d| d.account_id),
        years,
        scenarios,
        allocation: allocation(&mix, &targets, &plans, start, years),
    })
}

fn index(tier: WealthTier) -> usize {
    WealthTier::ALL
        .iter()
        .position(|t| *t == tier)
        .unwrap_or_default()
}

/// The member's recurring plans, each resolved to the tier its account feeds and weighted by
/// the member's share of that account.
async fn plans_for(conn: &mut DbHandle<'_>, member_id: i64) -> sqlx::Result<Vec<Plan>> {
    type GoalRow = (
        i64,
        Decimal,
        Option<Decimal>,
        Option<NaiveDate>,
        Option<NaiveDate>,
    );
    let goals: Vec<GoalRow> = db::query_as(
        "SELECT id, monthly_amount, expected_return, start_date, end_date FROM goal \
         WHERE member_id = $1 AND type = 'RECURRING_INVESTMENT' AND monthly_amount IS NOT NULL \
         ORDER BY created_at, id",
    )
    .bind(member_id)
    .fetch_all(&mut *conn)
    .await?;
    if goals.is_empty() {
        return Ok(Vec::new());
    }
    let readable = access::readable_accounts(&mut *conn, member_id).await?;
    let shares = access::shares_for(&mut *conn, &readable, member_id).await?;
    let goal_ids: Vec<i64> = goals.iter().map(|(id, ..)| *id).collect();
    let goal_account_rows: Vec<(i64, i64)> = db::query_as(
        "SELECT ga.goal_id, a.id FROM goal_account ga JOIN account a ON a.id = ga.account_id \
         WHERE ga.goal_id = ANY($1) AND a.deleted_at IS NULL ORDER BY a.id",
    )
    .bind(&goal_ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut first_account: HashMap<i64, i64> = HashMap::new();
    for (goal_id, account_id) in goal_account_rows {
        first_account.entry(goal_id).or_insert(account_id);
    }
    let overrides = overrides_of(&mut *conn, member_id).await?;
    let by_id: HashMap<i64, &_> = readable.iter().map(|a| (a.id, a)).collect();
    // A tracked fund account grows at its fund's tier, like its value in the pyramid.
    let tracked = tracked_fund::keys(&mut *conn, &readable.iter().collect::<Vec<_>>()).await?;
    let mut plans = Vec::new();
    for (goal_id, monthly_amount, expected_return, start_date, end_date) in goals {
        let Some(&account_id) = first_account.get(&goal_id) else {
            continue;
        };
        let Some(account) = by_id.get(&account_id).copied() else {
            continue;
        };
        let tier = match tracked.get(&account_id) {
            Some(key) => tracked_fund::tier(key, &overrides),
            None => WealthTier::of(account.account_type),
        };
        let monthly = weigh(
            monthly_amount,
            shares.get(&account_id).copied().unwrap_or_default(),
        );
        if monthly <= Decimal::ZERO {
            continue;
        }
        plans.push(Plan {
            monthly,
            tier,
            annual_percent: expected_return.unwrap_or_else(|| tier_rate(tier)),
            start: start_date.map(month_of),
            end: end_date.map(month_of),
        });
    }
    Ok(plans)
}

fn pots_of(mix: &[Decimal; 5], tiers: &[WealthTier]) -> Vec<Pot> {
    tiers
        .iter()
        .map(|t| Pot {
            tier: *t,
            annual_percent: tier_rate(*t),
            amount: mix[index(*t)],
        })
        .collect()
}

/// Upper bound on projected EUR amounts (10^15 EUR): prevents `Decimal` overflow panics when
/// extreme balances or recurring contributions compound over decades at high rates.
const MAX_PROJECTED_EUR: Decimal = Decimal::from_parts(0xA4C6_8000, 0x0003_8D7E, 0, false, 0);

fn clamp_projected(v: Decimal) -> Decimal {
    v.clamp(-MAX_PROJECTED_EUR, MAX_PROJECTED_EUR)
}

fn sat_add(a: Decimal, b: Decimal) -> Decimal {
    match a.checked_add(b) {
        Some(sum) => clamp_projected(sum),
        None if a.is_sign_negative() && b.is_sign_negative() => -MAX_PROJECTED_EUR,
        None => MAX_PROJECTED_EUR,
    }
}

fn sat_mul(a: Decimal, b: Decimal) -> Decimal {
    match a.checked_mul(b) {
        Some(prod) => clamp_projected(prod),
        None if a.is_sign_negative() != b.is_sign_negative() => -MAX_PROJECTED_EUR,
        None => MAX_PROJECTED_EUR,
    }
}

fn total(pots: &[Pot]) -> Decimal {
    pots.iter()
        .fold(Decimal::ZERO, |acc, p| sat_add(acc, p.amount))
}

fn point(month: Month, value: Decimal, contributed: Decimal) -> Point {
    Point {
        date: end_of_month(month),
        value_eur: scale2(value),
        contributed_eur: scale2(contributed),
    }
}

fn scenario(
    key: &'static str,
    delta: Decimal,
    mix: &[Decimal; 5],
    plans: &[Plan],
    start: Month,
    years: i64,
) -> Scenario {
    let funding: Vec<&Plan> = plans
        .iter()
        .filter(|p| INVESTABLE.contains(&p.tier))
        .collect();
    let mut pots = pots_of(mix, &INVESTABLE);
    let first_plan_pot = pots.len();
    pots.extend(funding.iter().map(|p| Pot {
        tier: p.tier,
        annual_percent: p.annual_percent,
        amount: Decimal::ZERO,
    }));
    let mut contributed = total(&pots);
    // What each plan pays in over the horizon, in first-payment order, weighting its rate.
    let mut paid_in: Vec<(usize, Decimal)> = Vec::new();
    let mut points = vec![point(start, total(&pots), contributed)];
    for i in 1..=years * 12 {
        let month = start + i as Month;
        grow(&mut pots, delta);
        for (n, plan) in funding.iter().enumerate() {
            if !plan.active_in(month) {
                continue;
            }
            pots[first_plan_pot + n].amount =
                sat_add(pots[first_plan_pot + n].amount, plan.monthly);
            contributed = sat_add(contributed, plan.monthly);
            match paid_in.iter_mut().find(|(k, _)| *k == n) {
                Some((_, sum)) => *sum = sat_add(*sum, plan.monthly),
                None => paid_in.push((n, clamp_projected(plan.monthly))),
            }
        }
        if i % 12 == 0 {
            points.push(point(month, total(&pots), contributed));
        }
    }
    Scenario {
        key,
        annual_percent: effective_rate(mix, &funding, &paid_in, delta),
        risky_delta: delta,
        points,
    }
}

fn checked_divide(num: Decimal, den: Decimal, scale: u32) -> Decimal {
    num.checked_div(den)
        .map(|q| set_scale(q, scale, HALF_UP))
        .unwrap_or(Decimal::ZERO)
}

/// The blended rate the scenario works out to, weighted by capital in.
fn effective_rate(
    mix: &[Decimal; 5],
    funding: &[&Plan],
    paid_in: &[(usize, Decimal)],
    delta: Decimal,
) -> Decimal {
    let mut weighted = Decimal::ZERO;
    let mut total = Decimal::ZERO;
    for tier in INVESTABLE {
        let amount = clamp_projected(mix[index(tier)]);
        if amount <= Decimal::ZERO {
            continue;
        }
        let rate = adjust(tier_rate(tier), tier, delta);
        let Some(term) = amount.checked_mul(rate) else {
            continue;
        };
        if let (Some(next_w), Some(next_t)) =
            (weighted.checked_add(term), total.checked_add(amount))
        {
            weighted = next_w;
            total = next_t;
        }
    }
    for (n, amount) in paid_in {
        let plan = funding[*n];
        let amt = clamp_projected(*amount);
        if amt <= Decimal::ZERO {
            continue;
        }
        let rate = adjust(plan.annual_percent, plan.tier, delta);
        let Some(term) = amt.checked_mul(rate) else {
            continue;
        };
        if let (Some(next_w), Some(next_t)) = (weighted.checked_add(term), total.checked_add(amt)) {
            weighted = next_w;
            total = next_t;
        }
    }
    if total.is_zero() {
        Decimal::ZERO
    } else {
        checked_divide(weighted, total, 2)
    }
}

fn allocation(
    mix: &[Decimal; 5],
    targets: &[Option<Decimal>; 5],
    plans: &[Plan],
    start: Month,
    years: i64,
) -> Vec<AllocationPoint> {
    let mut pots = pots_of(mix, WealthTier::ALL);
    let first_plan_pot = pots.len();
    pots.extend(plans.iter().map(|p| Pot {
        tier: p.tier,
        annual_percent: p.annual_percent,
        amount: Decimal::ZERO,
    }));
    let mut points = vec![allocation_point(start, &pots, targets)];
    for i in 1..=years * 12 {
        let month = start + i as Month;
        grow(&mut pots, Decimal::ZERO);
        for (n, plan) in plans.iter().enumerate() {
            if plan.active_in(month) {
                pots[first_plan_pot + n].amount =
                    sat_add(pots[first_plan_pot + n].amount, plan.monthly);
            }
        }
        if i % 12 == 0 {
            points.push(allocation_point(month, &pots, targets));
        }
    }
    points
}

fn share_percent(amount: Decimal, total: Decimal) -> Decimal {
    if total.is_zero() {
        return Decimal::ZERO;
    }
    if let Some(q) = amount
        .checked_mul(Decimal::ONE_HUNDRED)
        .and_then(|num| num.checked_div(total))
    {
        return set_scale(q, 2, HALF_UP);
    }
    let (Some(a), Some(t)) = (amount.to_f64(), total.to_f64()) else {
        return Decimal::ZERO;
    };
    if !t.is_finite() || t == 0.0 {
        return Decimal::ZERO;
    }
    Decimal::from_f64_retain((a / t) * 100.0)
        .map(|q| set_scale(q, 2, HALF_UP))
        .unwrap_or(Decimal::ZERO)
}

fn allocation_point(month: Month, pots: &[Pot], targets: &[Option<Decimal>; 5]) -> AllocationPoint {
    // Accumulate unclamped tier sums so percentages stay proportional even when tiers or the
    // net total exceed MAX_PROJECTED_EUR (or cancel across signed balances); clamp value_eur
    // only at presentation time.
    let mut by_tier_raw = [Decimal::ZERO; 5];
    let mut exact_ok = true;
    for pot in pots {
        let i = index(pot.tier);
        match by_tier_raw[i].checked_add(pot.amount) {
            Some(sum) => by_tier_raw[i] = sum,
            None => exact_ok = false,
        }
    }
    let raw_total = if exact_ok {
        by_tier_raw
            .iter()
            .try_fold(Decimal::ZERO, |acc, v| acc.checked_add(*v))
    } else {
        None
    };

    let (by_tier_f64, total_f64) = if raw_total.is_none() {
        let mut by_f64 = [0.0_f64; 5];
        for pot in pots {
            by_f64[index(pot.tier)] += pot.amount.to_f64().unwrap_or(0.0);
        }
        let sum: f64 = by_f64.iter().sum();
        (by_f64, sum)
    } else {
        ([0.0_f64; 5], 0.0)
    };

    let tiers = WealthTier::ALL
        .iter()
        .map(|tier| {
            let i = index(*tier);
            let value_eur = if exact_ok {
                scale2(clamp_projected(by_tier_raw[i]))
            } else {
                let clamped = Decimal::from_f64_retain(by_tier_f64[i])
                    .map(clamp_projected)
                    .unwrap_or_else(|| {
                        if by_tier_f64[i].is_sign_negative() {
                            -MAX_PROJECTED_EUR
                        } else {
                            MAX_PROJECTED_EUR
                        }
                    });
                scale2(clamped)
            };
            let percent = match raw_total {
                Some(total) => share_percent(by_tier_raw[i], total),
                None if total_f64.is_finite() && total_f64 != 0.0 => {
                    Decimal::from_f64_retain((by_tier_f64[i] / total_f64) * 100.0)
                        .map(|q| set_scale(q, 2, HALF_UP))
                        .unwrap_or(Decimal::ZERO)
                }
                None => Decimal::ZERO,
            };
            TierShare {
                tier: *tier,
                value_eur,
                percent,
                target_percent: targets[i],
            }
        })
        .collect();
    AllocationPoint {
        date: end_of_month(month),
        tiers,
    }
}

/// One month of compounding, every pot at its own rate; the spread lands on risky tiers only.
fn grow(pots: &mut [Pot], delta: Decimal) {
    for pot in pots {
        if pot.amount.is_zero() {
            continue;
        }
        let rate = adjust(pot.annual_percent, pot.tier, delta);
        if rate.is_zero() {
            continue;
        }
        let grown = sat_mul(pot.amount, Decimal::ONE + monthly_rate(rate));
        pot.amount = round_significant(grown, DIGITS, HALF_UP);
    }
}

fn adjust(rate: Decimal, tier: WealthTier, delta: Decimal) -> Decimal {
    if is_risky(tier) {
        let shifted = match rate.checked_add(delta) {
            Some(v) => v,
            None if delta.is_sign_negative() => Decimal::ZERO,
            None => Decimal::MAX,
        };
        jmax(shifted, Decimal::ZERO)
    } else {
        rate
    }
}

/// The geometric monthly rate (1 + r)^(1/12) - 1. Java computes it in double and reads it back
/// through Double.toString; the same shortest decimal is reproduced here, as the rate is a
/// pure ratio and every amount it scales stays a Decimal.
fn monthly_rate(annual_percent: Decimal) -> Decimal {
    let annual: f64 = annual_percent.to_string().parse().unwrap_or_default();
    let rate = (1.0 + annual / 100.0).powf(1.0 / 12.0) - 1.0;
    Decimal::from_str(&format!("{rate}"))
        .or_else(|_| Decimal::from_scientific(&format!("{rate:e}")))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monthly_rate_is_javas_double_rendering() {
        // BigDecimal.valueOf(Math.pow(1 + r, 1.0 / 12.0) - 1) in Java 21.
        for (annual, java) in [
            ("7.5", "0.006044919024291717"),
            ("2.0", "0.0016515813019202241"),
            ("5", "0.0040741237836483535"),
            ("0.1", "0.00008329516327321151"),
        ] {
            assert_eq!(
                monthly_rate(annual.parse().unwrap()).to_string(),
                java,
                "{annual}"
            );
        }
    }

    #[test]
    fn extreme_compounding_saturates_without_overflow_panic() {
        assert_eq!(MAX_PROJECTED_EUR, Decimal::from(1_000_000_000_000_000_i64));
        let mix = [
            Decimal::from(100_000_000_000_i64),
            Decimal::ZERO,
            Decimal::from(100_000_000_000_i64),
            Decimal::ZERO,
            Decimal::ZERO,
        ];
        let plan = Plan {
            monthly: Decimal::from(1_000_000_000_000_i64),
            tier: WealthTier::Equity,
            annual_percent: Decimal::from(100),
            start: None,
            end: None,
        };
        let start = month_of(NaiveDate::from_ymd_opt(2026, 1, 15).unwrap());
        let sc = scenario(
            "optimistic",
            Decimal::from(2),
            &mix,
            std::slice::from_ref(&plan),
            start,
            50,
        );
        assert_eq!(sc.points.len(), 51);
        assert!(sc.points.last().unwrap().value_eur <= scale2(MAX_PROJECTED_EUR));

        let alloc = allocation(&mix, &[None; 5], &[plan], start, 50);
        assert_eq!(alloc.len(), 51);

        // Near-zero cancelling total must not panic on percentage division.
        let cancel_mix = [
            MAX_PROJECTED_EUR,
            -MAX_PROJECTED_EUR,
            Decimal::new(1, 8),
            Decimal::ZERO,
            Decimal::ZERO,
        ];
        let cancel_alloc = allocation(&cancel_mix, &[None; 5], &[], start, 1);
        assert_eq!(cancel_alloc.len(), 2);

        // Two tiers at MAX_PROJECTED_EUR must each report 50% (sum 100%, never 200%).
        let equal_caps = [
            MAX_PROJECTED_EUR,
            Decimal::ZERO,
            MAX_PROJECTED_EUR,
            Decimal::ZERO,
            Decimal::ZERO,
        ];
        let equal_alloc = allocation(&equal_caps, &[None; 5], &[], start, 1);
        let pcts: Vec<Decimal> = equal_alloc[0].tiers.iter().map(|t| t.percent).collect();
        assert_eq!(pcts[0], Decimal::new(5000, 2));
        assert_eq!(pcts[2], Decimal::new(5000, 2));
        assert_eq!(
            pcts.iter().copied().sum::<Decimal>(),
            Decimal::new(10000, 2)
        );

        // Signed balance 2*MAX_PROJECTED_EUR with a -MAX_PROJECTED_EUR loan keeps positive net
        // wealth (200% and -100%, summing to 100%, rather than collapsing to 0%).
        let signed_caps = [
            MAX_PROJECTED_EUR * Decimal::from(2),
            -MAX_PROJECTED_EUR,
            Decimal::ZERO,
            Decimal::ZERO,
            Decimal::ZERO,
        ];
        let signed_alloc = allocation(&signed_caps, &[None; 5], &[], start, 1);
        let signed_pcts: Vec<Decimal> = signed_alloc[0].tiers.iter().map(|t| t.percent).collect();
        assert_eq!(signed_pcts[0], Decimal::new(20000, 2));
        assert_eq!(signed_pcts[1], Decimal::new(-10000, 2));
        assert_eq!(
            signed_pcts.iter().copied().sum::<Decimal>(),
            Decimal::new(10000, 2)
        );

        // Two saturated tiers at the same rate must keep that blended rate (no doubling).
        let eq_plan = Plan {
            monthly: MAX_PROJECTED_EUR,
            tier: WealthTier::Equity,
            annual_percent: Decimal::new(75, 1),
            start: None,
            end: None,
        };
        let blended = effective_rate(
            &[
                Decimal::ZERO,
                Decimal::ZERO,
                MAX_PROJECTED_EUR,
                Decimal::ZERO,
                Decimal::ZERO,
            ],
            &[&eq_plan],
            &[(0, MAX_PROJECTED_EUR)],
            Decimal::ZERO,
        );
        assert_eq!(blended, Decimal::new(750, 2));
    }
}
