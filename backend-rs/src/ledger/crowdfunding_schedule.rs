//! The schedule of a loan a member records by hand in a `CROWDFUNDING` account, generated from its
//! terms: one instalment at maturity (bullet), a monthly annuity whose last instalment falls at
//! maturity, or monthly interest with the capital at maturity. The platform bonus is paid with the last instalment. Nothing here is stored: the
//! caller writes the rows through `ledger::crowdfunding_loans`.

use chrono::{Months, NaiveDate};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::ledger::crowdfunding_loans::InstalmentRecord;
use crate::ledger::decimal::{HALF_UP, divide, set_scale};

/// The status a generated instalment carries while it is still owed.
pub const SCHEDULED: &str = "SCHEDULED";
/// The status of an instalment the member marked as paid.
pub const PAID: &str = "PAID";

const MONEY_SCALE: u32 = 2;
const INTERNAL_SCALE: u32 = 10;
const DAYS_PER_YEAR: Decimal = Decimal::from_parts(365, 0, 0, false, 0);
const MONTHS_PER_YEAR: Decimal = Decimal::from_parts(12, 0, 0, false, 0);
/// Fifty years of monthly instalments: past that the dates are a typing error.
pub const MAX_MONTHS: u32 = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Repayment {
    /// Capital, interest and bonus in one instalment at maturity.
    Bullet,
    /// A constant monthly instalment (capital and interest), the last one at maturity.
    Monthly,
    /// The interest every month, the capital with the last instalment, at maturity.
    MonthlyInterest,
}

/// What the member says about the loan.
#[derive(Debug, Clone, PartialEq)]
pub struct Terms {
    pub invested_eur: Decimal,
    /// Annual, in percent (`10` for 10 %).
    pub rate_percent: Decimal,
    pub start_on: NaiveDate,
    pub maturity_on: NaiveDate,
    pub repayment: Repayment,
    pub bonus_eur: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScheduleError {
    MaturityNotAfterStart,
    TooManyMonths,
    /// The paid instalments already repaid more capital than the loan now says was invested.
    InvestedBelowRepaid,
    /// The new terms leave no instalment for the capital still owed after the paid ones.
    NoInstalmentLeft,
    /// A monthly loan of one month or less: one instalment, which reads back as a bullet loan.
    MonthlyTooShort,
    /// The new terms put an instalment still owed on or before one already paid.
    DueBeforePaid,
    /// The amount invested is not a whole number of cents.
    InvestedNotWholeCents,
    /// The paid instalments already carried more bonus than the loan now says.
    BonusBelowPaid,
    /// The capital is all repaid with a bonus still owed: no instalment is left to carry it.
    BonusAfterRepaid,
}

impl ScheduleError {
    pub fn message(&self) -> &'static str {
        match self {
            Self::MaturityNotAfterStart => "The maturity must be after the start date",
            Self::TooManyMonths => "The loan is too long",
            Self::InvestedBelowRepaid => "The amount invested is below the capital already repaid",
            Self::NoInstalmentLeft => {
                "The maturity leaves no instalment for the capital still owed"
            }
            Self::MonthlyTooShort => {
                "A monthly loan needs at least two instalments: choose a repayment at maturity"
            }
            Self::DueBeforePaid => {
                "The new dates put an instalment still owed before one already paid"
            }
            Self::InvestedNotWholeCents => "The amount invested must be a whole number of cents",
            Self::BonusBelowPaid => "The bonus is below the bonus already paid",
            Self::BonusAfterRepaid => {
                "The capital is all repaid: no instalment is left to pay the rest of the bonus"
            }
        }
    }
}

/// The due dates of the loan's instalments: the maturity for a bullet loan; otherwise one a month
/// after the start, the last one moved to the maturity when the term is not a whole number of
/// months.
pub fn due_dates(terms: &Terms) -> Result<Vec<NaiveDate>, ScheduleError> {
    if terms.maturity_on <= terms.start_on {
        return Err(ScheduleError::MaturityNotAfterStart);
    }
    if terms.repayment == Repayment::Bullet {
        return Ok(vec![terms.maturity_on]);
    }
    let mut dates = Vec::new();
    for month in 1..=MAX_MONTHS + 1 {
        let due = terms
            .start_on
            .checked_add_months(Months::new(month))
            .ok_or(ScheduleError::TooManyMonths)?;
        if due >= terms.maturity_on {
            dates.push(terms.maturity_on);
            break;
        }
        dates.push(due);
    }
    if dates.len() > MAX_MONTHS as usize {
        return Err(ScheduleError::TooManyMonths);
    }
    // The repayment is not stored: a single instalment is how a bullet loan reads back.
    if dates.len() < 2 {
        return Err(ScheduleError::MonthlyTooShort);
    }
    Ok(dates)
}

/// The whole schedule: the `paid` instalments as they are (the first ones, in order), then the
/// instalments still owed, regenerated from `terms` on the capital the paid ones left.
pub fn generate(
    terms: &Terms,
    paid: &[InstalmentRecord],
) -> Result<Vec<InstalmentRecord>, ScheduleError> {
    // The capital parts are rounded to the cent: a fraction of a cent would not add up.
    if terms.invested_eur != scale(terms.invested_eur) {
        return Err(ScheduleError::InvestedNotWholeCents);
    }
    let dates = due_dates(terms)?;
    let repaid: Decimal = paid.iter().filter_map(|line| line.capital_eur).sum();
    if repaid > terms.invested_eur {
        return Err(ScheduleError::InvestedBelowRepaid);
    }
    // The bonus is paid once: what a paid instalment already carried is not paid again.
    let bonus_paid: Decimal = paid.iter().filter_map(|line| line.bonus_eur).sum();
    let bonus = scale(terms.bonus_eur) - bonus_paid;
    if bonus < Decimal::ZERO {
        return Err(ScheduleError::BonusBelowPaid);
    }
    let mut schedule: Vec<InstalmentRecord> = paid.to_vec();
    let outstanding = terms.invested_eur - repaid;
    if outstanding.is_zero() && bonus.is_zero() {
        return Ok(schedule);
    }
    // A bonus still owed with every instalment paid has nowhere to go: refused, never dropped.
    // With instalments left (their capital rounded away, or the amount corrected down) they stay,
    // at no capital, and the last one carries it.
    if outstanding.is_zero() && paid.len() >= dates.len() {
        return Err(ScheduleError::BonusAfterRepaid);
    }
    let coming = dates.get(paid.len()..).unwrap_or_default();
    if coming.is_empty() {
        return Err(ScheduleError::NoInstalmentLeft);
    }
    // The paid instalments stay the first ones: what is still owed falls due after them.
    if let (Some(first), Some(last_paid)) = (coming.first(), paid.last().and_then(|l| l.due_on))
        && *first <= last_paid
    {
        return Err(ScheduleError::DueBeforePaid);
    }
    let first_number = i32::try_from(paid.len()).unwrap_or(i32::MAX) + 1;
    let lines = match terms.repayment {
        Repayment::Bullet => vec![bullet(terms, outstanding)],
        Repayment::Monthly => monthly(terms, outstanding, coming),
        Repayment::MonthlyInterest => monthly_interest(terms, outstanding, coming),
    };
    for (offset, mut line) in lines.into_iter().enumerate() {
        line.number = Some(first_number + i32::try_from(offset).unwrap_or(i32::MAX - 1));
        schedule.push(line);
    }
    if let Some(last) = schedule.last_mut()
        && bonus > Decimal::ZERO
        && !last.paid
    {
        last.bonus_eur = Some(bonus);
        last.amount_eur = last.amount_eur.map(|amount| amount + bonus);
    }
    Ok(schedule)
}

/// Simple interest from the start to the maturity, actual/365, paid with the capital.
fn bullet(terms: &Terms, capital: Decimal) -> InstalmentRecord {
    let days = Decimal::from((terms.maturity_on - terms.start_on).num_days());
    let interest = scale(divide(
        capital * terms.rate_percent * days,
        Decimal::ONE_HUNDRED * DAYS_PER_YEAR,
        INTERNAL_SCALE,
        HALF_UP,
    ));
    line(terms.maturity_on, capital, capital, interest)
}

/// The monthly rate: the annual rate ÷ 12, as platforms quote a monthly instalment.
fn monthly_rate(terms: &Terms) -> Decimal {
    divide(
        terms.rate_percent,
        Decimal::ONE_HUNDRED * MONTHS_PER_YEAR,
        INTERNAL_SCALE,
        HALF_UP,
    )
}

/// The interest on the whole capital every month; the last instalment adds the capital.
fn monthly_interest(terms: &Terms, capital: Decimal, dates: &[NaiveDate]) -> Vec<InstalmentRecord> {
    let interest = scale(capital * monthly_rate(terms));
    dates
        .iter()
        .enumerate()
        .map(|(index, due_on)| {
            let part = if index + 1 == dates.len() {
                capital
            } else {
                Decimal::ZERO
            };
            line(*due_on, capital, part, interest)
        })
        .collect()
}

/// A constant instalment over the coming dates at the monthly rate (annual ÷ 12); the last one
/// takes the capital left, so the capital always adds up to what was owed.
fn monthly(terms: &Terms, capital: Decimal, dates: &[NaiveDate]) -> Vec<InstalmentRecord> {
    let rate = monthly_rate(terms);
    let count = u32::try_from(dates.len()).unwrap_or(MAX_MONTHS);
    let payment = annuity(capital, rate, count);
    let mut owed = capital;
    let mut lines = Vec::with_capacity(dates.len());
    for (index, due_on) in dates.iter().enumerate() {
        let interest = scale(owed * rate);
        let part = if index + 1 == dates.len() {
            owed
        } else {
            (payment - interest).clamp(Decimal::ZERO, owed)
        };
        lines.push(line(*due_on, owed, part, interest));
        owed -= part;
    }
    lines
}

/// The constant instalment, rounded to the cent, that repays `capital` in `count` months.
fn annuity(capital: Decimal, rate: Decimal, count: u32) -> Decimal {
    let count_dec = Decimal::from(count);
    if rate.is_zero() {
        return scale(divide(capital, count_dec, INTERNAL_SCALE, HALF_UP));
    }
    // (1 + r)^-n, built by repeated division to stay within the decimal's precision.
    let base = Decimal::ONE + rate;
    let mut discount = Decimal::ONE;
    for _ in 0..count {
        discount = divide(discount, base, INTERNAL_SCALE + 8, HALF_UP);
    }
    scale(divide(
        capital * rate,
        Decimal::ONE - discount,
        INTERNAL_SCALE,
        HALF_UP,
    ))
}

fn line(due_on: NaiveDate, owed: Decimal, capital: Decimal, interest: Decimal) -> InstalmentRecord {
    let capital = scale(capital);
    InstalmentRecord {
        number: None,
        status: SCHEDULED.to_owned(),
        paid: false,
        due_on: Some(due_on),
        paid_on: None,
        amount_eur: Some(capital + interest),
        capital_owed_before_eur: Some(scale(owed)),
        capital_eur: Some(capital),
        interest_eur: Some(interest),
        bonus_eur: None,
        penalty_eur: None,
        extended: false,
    }
}

fn scale(value: Decimal) -> Decimal {
    set_scale(value, MONEY_SCALE, HALF_UP)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    fn day(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    fn terms(repayment: Repayment, invested: &str, rate: &str, start: &str, end: &str) -> Terms {
        Terms {
            invested_eur: d(invested),
            rate_percent: d(rate),
            start_on: day(start),
            maturity_on: day(end),
            repayment,
            bonus_eur: Decimal::ZERO,
        }
    }

    fn capital(schedule: &[InstalmentRecord]) -> Decimal {
        schedule.iter().filter_map(|line| line.capital_eur).sum()
    }

    fn paid(mut line: InstalmentRecord, on: &str) -> InstalmentRecord {
        line.paid = true;
        line.status = PAID.to_owned();
        line.paid_on = Some(day(on));
        line
    }

    #[test]
    fn a_bullet_loan_pays_everything_once_at_maturity() {
        let mut terms = terms(Repayment::Bullet, "1000", "10", "2026-01-01", "2027-01-01");
        terms.bonus_eur = d("20");
        let schedule = generate(&terms, &[]).unwrap();

        assert_eq!(schedule.len(), 1);
        let line = &schedule[0];
        assert_eq!(line.number, Some(1));
        assert_eq!(line.due_on, Some(day("2027-01-01")));
        assert_eq!(line.capital_eur, Some(d("1000.00")));
        // 365 days at 10 %, actual/365.
        assert_eq!(line.interest_eur, Some(d("100.00")));
        assert_eq!(line.bonus_eur, Some(d("20.00")));
        assert_eq!(line.amount_eur, Some(d("1120.00")));
        assert_eq!(line.status, SCHEDULED);
        assert!(!line.paid);
    }

    #[test]
    fn a_bullet_loan_counts_the_actual_days() {
        let terms = terms(Repayment::Bullet, "100", "23.1", "2026-12-21", "2027-07-21");
        let schedule = generate(&terms, &[]).unwrap();

        // 212 days: 100 × 23.1 % × 212 / 365 = 13.417…
        assert_eq!(schedule[0].interest_eur, Some(d("13.42")));
    }

    #[test]
    fn a_monthly_loan_repays_its_capital_exactly_at_maturity() {
        let terms = terms(Repayment::Monthly, "1200", "6", "2026-01-15", "2027-01-15");
        let schedule = generate(&terms, &[]).unwrap();

        assert_eq!(schedule.len(), 12);
        assert_eq!(schedule[0].due_on, Some(day("2026-02-15")));
        assert_eq!(schedule[11].due_on, Some(day("2027-01-15")));
        assert_eq!(capital(&schedule), d("1200.00"));
        // The standard annuity: 1200 at 0.5 % a month over 12 months.
        assert_eq!(schedule[0].amount_eur, Some(d("103.28")));
        assert_eq!(schedule[0].interest_eur, Some(d("6.00")));
        assert_eq!(schedule[0].capital_owed_before_eur, Some(d("1200.00")));
        let numbers: Vec<Option<i32>> = schedule.iter().map(|line| line.number).collect();
        assert_eq!(numbers, (1..=12).map(Some).collect::<Vec<_>>());
        // Interest falls as the capital is repaid.
        assert!(schedule[11].interest_eur < schedule[0].interest_eur);
    }

    #[test]
    fn a_term_that_is_not_whole_months_ends_on_the_maturity() {
        let terms = terms(Repayment::Monthly, "300", "0", "2026-01-31", "2026-04-10");
        let dates: Vec<NaiveDate> = generate(&terms, &[])
            .unwrap()
            .iter()
            .filter_map(|line| line.due_on)
            .collect();

        assert_eq!(
            dates,
            vec![day("2026-02-28"), day("2026-03-31"), day("2026-04-10")]
        );
    }

    #[test]
    fn a_zero_rate_splits_the_capital_evenly() {
        let terms = terms(Repayment::Monthly, "100", "0", "2026-01-01", "2026-04-01");
        let schedule = generate(&terms, &[]).unwrap();

        let parts: Vec<Option<Decimal>> = schedule.iter().map(|line| line.capital_eur).collect();
        assert_eq!(
            parts,
            vec![Some(d("33.33")), Some(d("33.33")), Some(d("33.34"))]
        );
        assert!(
            schedule
                .iter()
                .all(|line| line.interest_eur == Some(d("0.00")))
        );
    }

    #[test]
    fn the_bonus_goes_on_the_last_instalment_only() {
        let mut terms = terms(Repayment::Monthly, "600", "5", "2026-01-01", "2026-07-01");
        terms.bonus_eur = d("12.5");
        let schedule = generate(&terms, &[]).unwrap();

        let bonuses: Vec<Option<Decimal>> = schedule.iter().map(|line| line.bonus_eur).collect();
        assert_eq!(bonuses[..5], [None, None, None, None, None]);
        assert_eq!(bonuses[5], Some(d("12.50")));
        let last = &schedule[5];
        assert_eq!(
            last.amount_eur,
            Some(last.capital_eur.unwrap() + last.interest_eur.unwrap() + d("12.50"))
        );
    }

    #[test]
    fn editing_keeps_the_paid_instalments_and_regenerates_the_rest() {
        let before = terms(Repayment::Monthly, "1200", "6", "2026-01-15", "2027-01-15");
        let first = generate(&before, &[]).unwrap();
        let kept = vec![
            paid(first[0].clone(), "2026-02-15"),
            paid(first[1].clone(), "2026-03-16"),
        ];
        // The member corrects the rate after two payments.
        let after = terms(Repayment::Monthly, "1200", "9", "2026-01-15", "2027-01-15");
        let schedule = generate(&after, &kept).unwrap();

        assert_eq!(schedule.len(), 12);
        assert_eq!(schedule[..2], kept[..]);
        assert_eq!(schedule[2].number, Some(3));
        assert_eq!(schedule[2].due_on, Some(day("2026-04-15")));
        let owed = d("1200") - capital(&kept);
        assert_eq!(schedule[2].capital_owed_before_eur, Some(owed));
        // 0.75 % a month on what the two payments left.
        assert_eq!(schedule[2].interest_eur, Some(scale(owed * d("0.0075"))));
        assert_eq!(capital(&schedule), d("1200.00"));
    }

    #[test]
    fn editing_a_shorter_term_spreads_what_is_owed_on_fewer_instalments() {
        let before = terms(Repayment::Monthly, "1200", "0", "2026-01-01", "2027-01-01");
        let first = generate(&before, &[]).unwrap();
        let kept = vec![paid(first[0].clone(), "2026-02-01")];
        let after = terms(Repayment::Monthly, "1200", "0", "2026-01-01", "2026-04-01");
        let schedule = generate(&after, &kept).unwrap();

        assert_eq!(schedule.len(), 3);
        assert_eq!(schedule[1].capital_eur, Some(d("550.00")));
        assert_eq!(schedule[2].capital_eur, Some(d("550.00")));
    }

    #[test]
    fn editing_refuses_terms_the_payments_already_passed() {
        let before = terms(Repayment::Monthly, "1200", "0", "2026-01-01", "2027-01-01");
        let first = generate(&before, &[]).unwrap();
        let kept = vec![
            paid(first[0].clone(), "2026-02-01"),
            paid(first[1].clone(), "2026-03-01"),
        ];

        let shorter = terms(Repayment::Monthly, "1200", "0", "2026-01-01", "2026-02-15");
        assert_eq!(
            generate(&shorter, &kept),
            Err(ScheduleError::NoInstalmentLeft)
        );
        let smaller = terms(Repayment::Monthly, "150", "0", "2026-01-01", "2027-01-01");
        assert_eq!(
            generate(&smaller, &kept),
            Err(ScheduleError::InvestedBelowRepaid)
        );
    }

    #[test]
    fn a_loan_fully_repaid_by_its_paid_instalments_keeps_only_them() {
        let terms = terms(Repayment::Bullet, "500", "8", "2026-01-01", "2026-07-01");
        let first = generate(&terms, &[]).unwrap();
        let kept = vec![paid(first[0].clone(), "2026-07-01")];

        assert_eq!(generate(&terms, &kept).unwrap(), kept);
    }

    #[test]
    fn dates_out_of_order_or_too_far_are_refused() {
        let reversed = terms(Repayment::Bullet, "100", "5", "2026-06-01", "2026-06-01");
        assert_eq!(
            generate(&reversed, &[]),
            Err(ScheduleError::MaturityNotAfterStart)
        );
        let endless = terms(Repayment::Monthly, "100", "5", "2026-01-01", "2090-01-01");
        assert_eq!(generate(&endless, &[]), Err(ScheduleError::TooManyMonths));
        let one_month = terms(Repayment::Monthly, "100", "5", "2026-01-01", "2026-01-31");
        assert_eq!(
            generate(&one_month, &[]),
            Err(ScheduleError::MonthlyTooShort)
        );
    }

    #[test]
    fn monthly_interest_pays_the_interest_every_month_and_the_capital_at_maturity() {
        let mut terms = terms(
            Repayment::MonthlyInterest,
            "100",
            "23.1",
            "2026-12-23",
            "2027-08-18",
        );
        terms.bonus_eur = d("20");
        let schedule = generate(&terms, &[]).unwrap();

        // Seven months from the 23rd, the eighth moved to the maturity.
        assert_eq!(schedule.len(), 8);
        // 100 × 23.1 % ÷ 12.
        assert!(
            schedule
                .iter()
                .all(|line| line.interest_eur == Some(d("1.93")))
        );
        assert!(
            schedule[..7]
                .iter()
                .all(|line| line.capital_eur == Some(Decimal::ZERO))
        );
        let last = &schedule[7];
        assert_eq!(last.due_on, Some(day("2027-08-18")));
        assert_eq!(last.capital_eur, Some(d("100.00")));
        assert_eq!(last.bonus_eur, Some(d("20.00")));
        assert_eq!(last.amount_eur, Some(d("121.93")));
        assert_eq!(capital(&schedule), d("100"));

        // An edit after an interest payment keeps it, and still owes the whole capital.
        let kept = vec![paid(schedule[0].clone(), "2027-01-23")];
        let edited = generate(&terms, &kept).unwrap();
        assert_eq!(edited[0], kept[0]);
        assert_eq!(edited[1].capital_owed_before_eur, Some(d("100.00")));
        assert_eq!(capital(&edited), d("100"));
    }

    #[test]
    fn a_bonus_already_paid_is_not_paid_again_when_the_loan_grows() {
        let mut before = terms(Repayment::Monthly, "100", "0", "2026-01-01", "2026-04-01");
        before.bonus_eur = d("10");
        let kept: Vec<_> = generate(&before, &[])
            .unwrap()
            .into_iter()
            .map(|line| {
                let on = line.due_on.unwrap().to_string();
                paid(line, &on)
            })
            .collect();

        let mut bigger = terms(Repayment::Monthly, "200", "0", "2026-01-01", "2026-05-01");
        bigger.bonus_eur = d("10");
        let schedule = generate(&bigger, &kept).unwrap();
        let bonus: Decimal = schedule.iter().filter_map(|line| line.bonus_eur).sum();
        assert_eq!(bonus, d("10"));
        assert_eq!(schedule.last().unwrap().bonus_eur, None);

        // A bonus revised below what was paid is refused, even with nothing left owed.
        let mut lower = before.clone();
        lower.bonus_eur = d("5");
        assert_eq!(generate(&lower, &kept), Err(ScheduleError::BonusBelowPaid));
    }

    #[test]
    fn a_bonus_still_owed_is_never_dropped_by_an_edit() {
        let mut before = terms(Repayment::Monthly, "1200", "0", "2026-01-01", "2027-01-01");
        before.bonus_eur = d("20");
        let first = generate(&before, &[]).unwrap().remove(0);
        let kept = vec![paid(first, "2026-02-01")];

        // The amount invested corrected down to what the paid instalment repaid: the instalments
        // left stay, at no capital, the last one with the bonus.
        let mut corrected = before.clone();
        corrected.invested_eur = d("100");
        let schedule = generate(&corrected, &kept).unwrap();
        assert_eq!(schedule.len(), 12);
        assert!(
            schedule[1..]
                .iter()
                .all(|l| l.capital_eur == Some(d("0.00")))
        );
        let last = schedule.last().unwrap();
        assert_eq!(last.bonus_eur, Some(d("20.00")));
        assert_eq!(last.amount_eur, Some(d("20.00")));
        // Without a bonus left, the loan is simply finished.
        corrected.bonus_eur = Decimal::ZERO;
        assert_eq!(generate(&corrected, &kept).unwrap().len(), 1);

        // Every instalment paid: a bonus raised has nowhere to go and is refused.
        let all: Vec<_> = generate(&before, &[])
            .unwrap()
            .into_iter()
            .map(|line| {
                let on = line.due_on.unwrap().to_string();
                paid(line, &on)
            })
            .collect();
        let mut raised = before.clone();
        raised.bonus_eur = d("25");
        assert_eq!(
            generate(&raised, &all),
            Err(ScheduleError::BonusAfterRepaid)
        );
    }

    #[test]
    fn an_amount_with_a_fraction_of_a_cent_is_refused() {
        for repayment in [
            Repayment::Bullet,
            Repayment::Monthly,
            Repayment::MonthlyInterest,
        ] {
            let odd = terms(repayment, "100.005", "5", "2026-01-01", "2027-01-01");
            assert_eq!(
                generate(&odd, &[]),
                Err(ScheduleError::InvestedNotWholeCents)
            );
        }
    }

    #[test]
    fn editing_refuses_a_start_that_puts_what_is_owed_before_what_was_paid() {
        let before = terms(Repayment::Monthly, "1200", "6", "2026-01-15", "2027-01-15");
        let first = generate(&before, &[]).unwrap();
        let kept = vec![
            paid(first[0].clone(), "2026-02-15"),
            paid(first[1].clone(), "2026-03-15"),
        ];

        let earlier = terms(Repayment::Monthly, "1200", "6", "2025-10-15", "2026-10-15");
        assert_eq!(generate(&earlier, &kept), Err(ScheduleError::DueBeforePaid));
    }
}
