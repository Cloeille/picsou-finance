//! Each loan's own figures and schedule, stored beside the loans account's lines
//! (`ledger::crowdfunding_loans`), finished loans included.
//!
//! Read from the same `/portfolio` answer as the lines, with types of their own: the lines only
//! need a loan's value, this keeps everything the sidecar reports. A loan is a product and a
//! project key, as its line is: the sidecar's loans of one project (one per collection date) add
//! up, and the schedule, which names a project and a product, goes to that loan.

use std::collections::HashMap;

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;

use super::names::display_name_or;
use super::portfolio::{LineKey, line_key};
use super::sync::PROVIDER;
use crate::ledger::crowdfunding_loans::{InstalmentRecord, LoanRecord, Product};

/// The loans and the schedule of a `/portfolio` answer.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoanData {
    #[serde(default)]
    loans: Vec<SidecarLoan>,
    #[serde(default)]
    instalments: Vec<SidecarInstalment>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SidecarLoan {
    #[serde(default)]
    kind: Option<String>,
    name: String,
    #[serde(default)]
    status: Option<String>,
    collected_on: Option<NaiveDate>,
    maturity_on: Option<NaiveDate>,
    rate_percent: Option<Decimal>,
    invested_eur: Decimal,
    capital_repaid_eur: Decimal,
    repaid: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SidecarInstalment {
    project: String,
    kind: String,
    number: Option<i32>,
    status: String,
    paid: bool,
    due_on: Option<NaiveDate>,
    paid_on: Option<NaiveDate>,
    amount_eur: Option<Decimal>,
    capital_owed_before_eur: Option<Decimal>,
    interest_eur: Option<Decimal>,
    capital_eur: Option<Decimal>,
    bonus_eur: Option<Decimal>,
    penalty_eur: Option<Decimal>,
    #[serde(default)]
    extended: bool,
}

/// The loans and schedule of `answer`, or None when they cannot be read, a loan's amount invested or
/// repaid capital is negative, or a product is not exactly
/// `OPERATION` or `RENTAL`: a detail the sidecar got wrong
/// never holds up the lines, the wallet or the session, and the loans already stored are then left
/// as they were. Instalment amounts may be negative (a correction line): they are kept as BienPrêter gives
/// them. Figures too large for their column are refused once added up ([`fits`]).
pub fn read(answer: &serde_json::Value) -> Option<LoanData> {
    let data = match LoanData::deserialize(answer) {
        Ok(data) => data,
        // The decoder's error stays out of the logs: it may quote the payload.
        Err(_) => {
            tracing::warn!("Could not read the BienPrêter loans' details: loans not stored");
            return None;
        }
    };
    if data
        .loans
        .iter()
        .any(|l| l.capital_repaid_eur < Decimal::ZERO || l.invested_eur < Decimal::ZERO)
    {
        tracing::warn!("BienPrêter returned a negative loan amount: loans not stored");
        return None;
    }
    let kinds = data
        .loans
        .iter()
        .map(|l| l.kind.as_deref().unwrap_or(Product::Operation.as_str()))
        .chain(data.instalments.iter().map(|i| i.kind.as_str()));
    for kind in kinds {
        // Exactly as the sidecar spells them: a variant spelling would group apart from its loan.
        if let Err(unknown) = kind.parse::<Product>() {
            tracing::warn!("BienPrêter returned an {unknown}: loans not stored");
            return None;
        }
    }
    Some(data)
}

/// The columns' lengths (`crowdfunding_loan`): a name the platform made longer is cut, never refused.
const PROJECT_KEY_MAX: usize = 200;
const NAME_MAX: usize = 255;
const STATUS_MAX: usize = 60;

/// The loan's status, absent when the platform gives none or a blank one.
fn status_of(loan: &SidecarLoan) -> Option<String> {
    loan.status
        .as_deref()
        .map(|status| cut(status, STATUS_MAX))
        .filter(|status| !status.is_empty())
}

fn cut(value: &str, max: usize) -> String {
    value.trim().chars().take(max).collect()
}

/// The largest rate and amount the columns hold: NUMERIC(9, 4) and NUMERIC(20, 8).
const RATE_LIMIT: Decimal = Decimal::from_parts(100_000, 0, 0, false, 0);
const AMOUNT_LIMIT: Decimal = Decimal::from_parts(3_567_587_328, 232, 0, false, 0);

/// Whether every rate and amount of the records, added up and rounded as the columns store them,
/// fits its column: one that does not would fail the whole import on PostgreSQL.
pub fn fits(records: &[LoanRecord]) -> bool {
    let amount = |v: &Decimal| v.round_dp(8).abs() < AMOUNT_LIMIT;
    records.iter().all(|r| {
        r.rate_percent
            .is_none_or(|rate| rate.round_dp(4).abs() < RATE_LIMIT)
            && amount(&r.invested_eur)
            && amount(&r.capital_repaid_eur)
            && r.instalments.iter().all(|i| {
                [
                    i.amount_eur,
                    i.capital_owed_before_eur,
                    i.interest_eur,
                    i.capital_eur,
                    i.bonus_eur,
                    i.penalty_eur,
                ]
                .iter()
                .flatten()
                .all(amount)
            })
    })
}

/// The loan's identity, its line's (`portfolio::line_key`), cut to the column.
fn key(kind: Option<&str>, project: &str) -> LineKey {
    let (product, key) = line_key(kind, project);
    (product, key.chars().take(PROJECT_KEY_MAX).collect())
}

/// One record per product and project. The sidecar's loans of one project are one loan bought
/// on several dates: their amounts add up, it is repaid once all of them are (or once its capital
/// is back with nothing left scheduled), and it keeps the first collection date and the last
/// maturity. Whether it is late is [`is_late`] on `today`. An instalment whose project has no loan
/// in this read is left out.
pub fn records(data: &LoanData, today: NaiveDate) -> Vec<LoanRecord> {
    let mut order: Vec<LineKey> = Vec::new();
    let mut loans: HashMap<LineKey, LoanRecord> = HashMap::new();
    for loan in &data.loans {
        let key = key(loan.kind.as_deref(), &loan.name);
        // `read` refuses an unknown product: none is left to skip here.
        let Ok(product) = Product::parse(&key.0) else {
            continue;
        };
        if key.1.is_empty() {
            continue;
        }
        match loans.get_mut(&key) {
            Some(record) => {
                record.invested_eur += loan.invested_eur;
                record.capital_repaid_eur += loan.capital_repaid_eur;
                record.repaid &= loan.repaid;
                if !loan.repaid {
                    // A part still running says what the loan is doing.
                    if let Some(status) = status_of(loan) {
                        record.status = Some(status);
                    }
                }
                record.rate_percent = record.rate_percent.or(loan.rate_percent);
                record.collected_on = min_date(record.collected_on, loan.collected_on);
                record.maturity_on = record.maturity_on.max(loan.maturity_on);
            }
            None => {
                order.push(key.clone());
                loans.insert(
                    key.clone(),
                    LoanRecord {
                        product,
                        project_key: key.1,
                        // Shown without BienPrêter's emoji, as the line is; the key keeps its identity.
                        name: cut(&display_name_or(&loan.name, PROVIDER), NAME_MAX),
                        status: status_of(loan),
                        rate_percent: loan.rate_percent,
                        collected_on: loan.collected_on,
                        maturity_on: loan.maturity_on,
                        invested_eur: loan.invested_eur,
                        capital_repaid_eur: loan.capital_repaid_eur,
                        repaid: loan.repaid,
                        late: false,
                        instalments: Vec::new(),
                    },
                );
            }
        }
    }
    for line in &data.instalments {
        if let Some(record) = loans.get_mut(&key(Some(&line.kind), &line.project)) {
            record.instalments.push(InstalmentRecord {
                number: line.number,
                status: cut(&line.status, STATUS_MAX),
                paid: line.paid,
                due_on: line.due_on,
                paid_on: line.paid_on,
                amount_eur: line.amount_eur,
                capital_owed_before_eur: line.capital_owed_before_eur,
                capital_eur: line.capital_eur,
                interest_eur: line.interest_eur,
                bonus_eur: line.bonus_eur,
                penalty_eur: line.penalty_eur,
                extended: line.extended,
            });
        }
    }
    order
        .into_iter()
        .filter_map(|key| loans.remove(&key))
        .map(|mut record| {
            record.instalments = merge_parts(std::mem::take(&mut record.instalments));
            // An uncovered schedule says nothing about what is left: only BienPrêter's own word then.
            record.repaid |= !record.instalments.is_empty() && is_settled(&record);
            record.late = !record.repaid && is_late(&record, today);
            record
        })
        .collect()
}

/// One instalment per rank: two subscriptions to one project are one loan, but BienPrêter schedules each
/// on its own, so every rank comes once per subscription. Parts of one rank with the same due
/// date, status, payment date and extension add up into one line; parts that differ (one paid, the
/// other not) stay apart, so a half-paid rank still counts what was paid. A line without a rank or
/// a due date is never merged.
fn merge_parts(parts: Vec<InstalmentRecord>) -> Vec<InstalmentRecord> {
    let mut merged: Vec<InstalmentRecord> = Vec::with_capacity(parts.len());
    for part in parts {
        let same = |line: &&mut InstalmentRecord| {
            part.number.is_some()
                && part.due_on.is_some()
                && line.number == part.number
                && line.due_on == part.due_on
                && line.status == part.status
                && line.paid == part.paid
                && line.paid_on == part.paid_on
                && line.extended == part.extended
                // Parts add up only when the same amounts are known: a part whose figures are
                // unknown is not known to be zero, and stays apart rather than turn a zero part
                // into a known zero instalment.
                && known(line) == known(&part)
        };
        match merged.iter_mut().find(same) {
            Some(line) => {
                line.amount_eur = add(line.amount_eur, part.amount_eur);
                line.capital_owed_before_eur =
                    add(line.capital_owed_before_eur, part.capital_owed_before_eur);
                line.capital_eur = add(line.capital_eur, part.capital_eur);
                line.interest_eur = add(line.interest_eur, part.interest_eur);
                line.bonus_eur = add(line.bonus_eur, part.bonus_eur);
                line.penalty_eur = add(line.penalty_eur, part.penalty_eur);
            }
            None => merged.push(part),
        }
    }
    merged
}

/// Which of an instalment's amounts are known.
fn known(line: &InstalmentRecord) -> [bool; 6] {
    [
        line.amount_eur,
        line.capital_owed_before_eur,
        line.capital_eur,
        line.interest_eur,
        line.bonus_eur,
        line.penalty_eur,
    ]
    .map(|v| v.is_some())
}

fn add(a: Option<Decimal>, b: Option<Decimal>) -> Option<Decimal> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        (a, b) => a.or(b),
    }
}

/// BienPrêter marks a loan "Remboursée" some time after its last repayment: one whose capital is all
/// back and that has nothing scheduled any more is already finished.
fn is_settled(record: &LoanRecord) -> bool {
    record.capital_repaid_eur >= record.invested_eur
        && !record
            .instalments
            .iter()
            .any(InstalmentRecord::is_scheduled)
}

/// Whether a running loan is late, as BienPrêter's list of late loans has it. The export carries no such
/// status ("Statut" is only "Finalisée" or "Remboursée"), so it is read from the schedule: an
/// instalment still scheduled is past due, and the loan has gone into extension (an instalment
/// marked "Prolongation : oui"). A past instalment alone is not late at BienPrêter (a loan whose interest
/// is capitalised lists zero instalments it does not ask for), nor is an extension with nothing yet
/// due. Checked loan by loan against BienPrêter's list on a live account (37 of 37); BienPrêter's own status
/// counter can differ from that list. Whether a given instalment is overdue is the read side's
/// `accounts::crowdfunding_loans::is_overdue`, which also leaves zero instalments out: a late loan
/// can have none overdue.
fn is_late(record: &LoanRecord, today: NaiveDate) -> bool {
    let past_due = record
        .instalments
        .iter()
        .any(|i| i.is_scheduled() && i.due_on.is_some_and(|due| due < today));
    past_due && record.instalments.iter().any(|i| i.extended)
}

fn min_date(a: Option<NaiveDate>, b: Option<NaiveDate>) -> Option<NaiveDate> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPERATION: &str = "OPERATION";

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    fn today() -> NaiveDate {
        "2026-12-14".parse().unwrap()
    }

    fn day(value: &str) -> Option<NaiveDate> {
        Some(value.parse().unwrap())
    }

    fn loan(name: &str, status: &str, invested: &str, repaid_capital: &str) -> SidecarLoan {
        SidecarLoan {
            kind: Some(OPERATION.to_owned()),
            name: name.to_owned(),
            status: Some(status.to_owned()),
            collected_on: day("2024-03-01"),
            maturity_on: day("2026-03-01"),
            rate_percent: Some(d("10.5")),
            invested_eur: d(invested),
            capital_repaid_eur: d(repaid_capital),
            repaid: status == "Remboursé",
        }
    }

    fn instalment(project: &str, kind: &str, number: i32) -> SidecarInstalment {
        SidecarInstalment {
            project: project.to_owned(),
            kind: kind.to_owned(),
            number: Some(number),
            status: "Payée".to_owned(),
            paid: true,
            due_on: day("2024-04-01"),
            paid_on: day("2024-04-02"),
            amount_eur: Some(d("8.75")),
            capital_owed_before_eur: Some(d("1000")),
            interest_eur: Some(d("8.75")),
            capital_eur: Some(Decimal::ZERO),
            bonus_eur: None,
            penalty_eur: None,
            extended: false,
        }
    }

    #[test]
    fn one_project_bought_on_two_dates_is_one_loan_with_its_schedule() {
        let mut second = loan("LE SAPIN 🎄", "En cours", "500", "0");
        second.collected_on = day("2024-02-01");
        second.maturity_on = day("2026-06-01");
        second.rate_percent = Some(d("11"));
        let records = records(
            &LoanData {
                loans: vec![loan("Le Sapin", "Remboursé", "1000", "1000"), second],
                instalments: vec![
                    instalment("Le Sapin", OPERATION, 1),
                    instalment("Le Sapin", "RENTAL", 1),
                    instalment("Unknown project", OPERATION, 1),
                ],
            },
            today(),
        );
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.project_key, "le sapin");
        assert_eq!(record.name, "Le Sapin");
        let emoji = super::records(
            &LoanData {
                loans: vec![loan("Le Sapin 🎄", "Finalisée", "10", "0")],
                instalments: vec![],
            },
            today(),
        );
        assert_eq!(
            (emoji[0].name.as_str(), emoji[0].project_key.as_str()),
            ("Le Sapin", "le sapin")
        );
        assert_eq!(record.invested_eur, d("1500"));
        assert_eq!(record.capital_repaid_eur, d("1000"));
        assert!(!record.repaid, "repaid only once every part is");
        assert_eq!(record.status.as_deref(), Some("En cours"));
        assert_eq!(record.rate_percent, Some(d("10.5")));
        assert_eq!(record.collected_on, day("2024-02-01"));
        assert_eq!(record.maturity_on, day("2026-06-01"));
        // The rental schedule and the unknown project's are not this loan's.
        assert_eq!(record.instalments.len(), 1);
        assert_eq!(record.instalments[0].interest_eur, Some(d("8.75")));
    }

    #[test]
    fn a_rental_loan_and_an_operation_loan_of_one_project_stay_apart() {
        let mut rental = loan("Le Sapin", "En cours", "300", "0");
        rental.kind = Some("RENTAL".to_owned());
        let records = records(
            &LoanData {
                loans: vec![loan("Le Sapin", "En cours", "1000", "0"), rental],
                instalments: vec![instalment("Le Sapin", "RENTAL", 1)],
            },
            today(),
        );
        assert_eq!(records.len(), 2);
        assert!(records[0].instalments.is_empty());
        assert_eq!(records[1].product, Product::Rental);
        assert_eq!(records[1].instalments.len(), 1);
    }

    #[test]
    fn a_loan_whose_capital_is_back_with_nothing_scheduled_is_finished_and_never_late() {
        let mut scheduled = instalment("Projet Alpha", OPERATION, 2);
        scheduled.paid = false;
        scheduled.status = "Programmée".to_owned();
        scheduled.due_on = day("2026-01-01");
        scheduled.extended = true;
        let records = records(
            &LoanData {
                loans: vec![
                    loan("Projet Alpha", "Finalisée", "1000", "1000"),
                    loan("Projet Beta", "Finalisée", "1000", "1000"),
                    loan("Projet Gamma", "Finalisée", "1000", "400"),
                ],
                instalments: vec![
                    instalment("Projet Alpha", OPERATION, 1),
                    scheduled.clone(),
                    instalment("Projet Beta", OPERATION, 1),
                    SidecarInstalment {
                        project: "Projet Gamma".to_owned(),
                        ..scheduled
                    },
                ],
            },
            today(),
        );
        // Alpha still has an instalment scheduled: running, and late (past due, in extension).
        assert_eq!((records[0].repaid, records[0].late), (false, true));
        // Beta has its capital back and nothing scheduled: finished, whatever BienPrêter's status.
        assert_eq!((records[1].repaid, records[1].late), (true, false));
        assert_eq!((records[2].repaid, records[2].late), (false, true));
    }

    #[test]
    fn a_loan_is_late_only_past_due_and_in_extension() {
        let scheduled = |due: &str, extended: bool| SidecarInstalment {
            status: "Programmée".to_owned(),
            paid: false,
            paid_on: None,
            due_on: day(due),
            extended,
            ..instalment("Projet Alpha", OPERATION, 2)
        };
        let late = |instalments: Vec<SidecarInstalment>| {
            records(
                &LoanData {
                    loans: vec![loan("Projet Alpha", "Finalisée", "1000", "0")],
                    instalments,
                },
                today(),
            )[0]
            .late
        };
        let paid = instalment("Projet Alpha", OPERATION, 1);
        assert!(
            !late(vec![paid.clone(), scheduled("2026-01-01", false)]),
            "past due without extension"
        );
        assert!(
            !late(vec![paid.clone(), scheduled("2027-01-01", true)]),
            "in extension with nothing due yet"
        );
        assert!(
            late(vec![
                paid,
                scheduled("2026-01-01", false),
                SidecarInstalment {
                    number: Some(3),
                    ..scheduled("2027-01-01", true)
                },
            ]),
            "past due and in extension"
        );
    }

    #[test]
    fn two_subscriptions_make_one_line_per_rank_unless_their_parts_differ() {
        let part = |number, paid: bool, capital: &str, interest: &str| SidecarInstalment {
            status: if paid { "Payée" } else { "Programmée" }.to_owned(),
            paid,
            paid_on: if paid { day("2026-02-01") } else { None },
            due_on: day("2026-02-01"),
            amount_eur: Some(d(capital) + d(interest)),
            capital_owed_before_eur: Some(d("100")),
            capital_eur: Some(d(capital)),
            interest_eur: Some(d(interest)),
            ..instalment("Projet Delta", OPERATION, number)
        };
        let records = records(
            &LoanData {
                loans: vec![loan("Projet Delta", "Finalisée", "500", "0")],
                instalments: vec![
                    part(1, true, "40", "4"),
                    part(1, true, "4", "0.40"),
                    // Rank 2 is half paid: its parts stay apart.
                    part(2, true, "40", "4"),
                    part(2, false, "4", "0.40"),
                ],
            },
            today(),
        );
        // (rank, paid, capital, interest, capital owed before)
        type Line = (
            Option<i32>,
            bool,
            Option<Decimal>,
            Option<Decimal>,
            Option<Decimal>,
        );
        let lines: Vec<Line> = records[0]
            .instalments
            .iter()
            .map(|i| {
                (
                    i.number,
                    i.paid,
                    i.capital_eur,
                    i.interest_eur,
                    i.capital_owed_before_eur,
                )
            })
            .collect();
        assert_eq!(
            lines,
            [
                (
                    Some(1),
                    true,
                    Some(d("44")),
                    Some(d("4.40")),
                    Some(d("200"))
                ),
                (Some(2), true, Some(d("40")), Some(d("4")), Some(d("100"))),
                (
                    Some(2),
                    false,
                    Some(d("4")),
                    Some(d("0.40")),
                    Some(d("100"))
                ),
            ]
        );
        assert_eq!(records[0].instalments[0].amount_eur, Some(d("48.40")));
    }

    #[test]
    fn an_unpaid_line_that_is_not_scheduled_is_not_owed() {
        let cancelled = SidecarInstalment {
            status: "Annulée".to_owned(),
            paid: false,
            paid_on: None,
            due_on: day("2026-01-01"),
            extended: true,
            ..instalment("Projet Alpha", OPERATION, 2)
        };
        let records = records(
            &LoanData {
                loans: vec![loan("Projet Alpha", "Finalisée", "1000", "1000")],
                instalments: vec![instalment("Projet Alpha", OPERATION, 1), cancelled],
            },
            today(),
        );
        assert_eq!((records[0].repaid, records[0].late), (true, false));
    }

    #[test]
    fn a_product_reads_in_any_case_and_an_unknown_one_is_named() {
        use crate::ledger::crowdfunding_loans::Provider;
        assert_eq!(Product::parse("rental"), Ok(Product::Rental));
        assert_eq!(
            Product::parse("OPERATION").map(Product::as_str),
            Ok("OPERATION")
        );
        let unknown = Product::parse("COMMERCIAL").unwrap_err();
        assert_eq!(
            unknown.to_string(),
            "unknown LoanProduct value \"COMMERCIAL\""
        );
        assert_eq!(Provider::Bienpreter.as_str(), "BIENPRETER");
    }

    #[test]
    fn an_unknown_product_leaves_the_loans_unread() {
        let answer = serde_json::json!({
            "loans": [{
                "kind": "COMMERCIAL", "name": "Projet Alpha", "status": "Finalisée",
                "investedEur": "100", "capitalRepaidEur": "0", "repaid": false, "late": false
            }],
            "instalments": [{
                "project": "Projet Alpha", "kind": "RENTAL", "number": 1, "status": "Payée",
                "paid": true, "dueOn": "2026-01-01", "paidOn": "2026-01-01"
            }]
        });
        assert!(read(&answer).is_none());
        let mut known = answer.clone();
        known["loans"][0]["kind"] = serde_json::json!("RENTAL");
        assert!(read(&known).is_some());
    }

    #[test]
    fn figures_too_large_once_added_up_do_not_fit_their_column() {
        assert_eq!(AMOUNT_LIMIT, d("1000000000000"));
        let data = |rate: &str, invested: &str| LoanData {
            loans: vec![
                SidecarLoan {
                    rate_percent: Some(d(rate)),
                    ..loan("Projet Alpha", "Finalisée", invested, "0")
                },
                loan("Projet Alpha", "Finalisée", invested, "0"),
            ],
            instalments: vec![],
        };
        assert!(fits(&records(&data("10.5", "100"), today())));
        assert!(!fits(&records(&data("105000", "100"), today())));
        // Each part fits; their sum does not.
        assert!(!fits(&records(&data("10.5", "600000000000"), today())));
    }

    #[test]
    fn a_product_spelt_otherwise_or_a_blank_status_is_handled() {
        let answer = |kind: &str, status: serde_json::Value| {
            serde_json::json!({
                "loans": [{
                    "kind": kind, "name": "Projet Alpha", "status": status,
                    "investedEur": "100", "capitalRepaidEur": "0", "repaid": false, "late": false
                }],
                "instalments": [{
                    "project": "Projet Alpha", "kind": "RENTAL", "number": 1, "status": "Payée",
                    "paid": true, "dueOn": "2026-01-01", "paidOn": "2026-01-01"
                }]
            })
        };
        assert!(read(&answer("rental", serde_json::json!("Finalisée"))).is_none());
        let data = read(&answer("RENTAL", serde_json::json!("  "))).unwrap();
        assert_eq!(records(&data, today())[0].status, None);
        let data = read(&answer("RENTAL", serde_json::Value::Null)).unwrap();
        assert_eq!(records(&data, today())[0].status, None);
    }

    #[test]
    fn a_running_part_without_a_status_keeps_the_one_already_read() {
        let mut blank = loan("Projet Alpha", "Finalisée", "50", "0");
        blank.status = None;
        let records = super::records(
            &LoanData {
                loans: vec![loan("Projet Alpha", "Finalisée", "100", "0"), blank],
                instalments: vec![],
            },
            today(),
        );
        assert_eq!(records[0].status.as_deref(), Some("Finalisée"));
    }

    #[test]
    fn a_negative_amount_invested_is_not_read_but_an_empty_schedule_is() {
        let answer = |invested: &str, instalments: serde_json::Value| {
            serde_json::json!({
                "loans": [{
                    "kind": "OPERATION", "name": "Projet Alpha", "status": "Finalisée",
                    "investedEur": invested, "capitalRepaidEur": "0", "repaid": false, "late": false
                }],
                "instalments": instalments
            })
        };
        let one = serde_json::json!([{
            "project": "Projet Alpha", "kind": "OPERATION", "number": 1, "status": "Payée",
            "paid": true, "dueOn": "2026-01-01", "paidOn": "2026-01-01"
        }]);
        assert!(read(&answer("100", one.clone())).is_some());
        // An empty schedule sheet is read: each loan then keeps its stored schedule (see `write`).
        assert!(
            read(&answer("100", serde_json::json!([]))).is_some(),
            "empty schedule"
        );
        assert!(
            read(&answer("-5", one)).is_none(),
            "negative amount invested"
        );
    }

    #[test]
    fn an_uncovered_schedule_never_makes_a_loan_repaid() {
        let records = super::records(
            &LoanData {
                // Capital all back, but no schedule row for it in this read.
                loans: vec![
                    loan("Projet Alpha", "Finalisée", "1000", "1000"),
                    loan("Projet Beta", "Finalisée", "500", "0"),
                ],
                instalments: vec![instalment("Projet Beta", OPERATION, 1)],
            },
            today(),
        );
        assert!(!records[0].repaid, "nothing says what is left");
    }

    #[test]
    fn a_part_without_any_amount_is_not_merged_into_a_zero_one() {
        let scheduled = |amount: Option<&str>| SidecarInstalment {
            status: "Programmée".to_owned(),
            paid: false,
            paid_on: None,
            due_on: day("2027-01-01"),
            amount_eur: amount.map(d),
            capital_eur: amount.map(d),
            interest_eur: amount.map(d),
            ..instalment("Projet Alpha", OPERATION, 2)
        };
        let records = super::records(
            &LoanData {
                loans: vec![loan("Projet Alpha", "Finalisée", "100", "0")],
                instalments: vec![scheduled(Some("0")), scheduled(None)],
            },
            today(),
        );
        assert_eq!(
            records[0].instalments.len(),
            2,
            "the amount-less part stays due"
        );
    }

    #[test]
    fn a_part_with_other_amounts_unknown_is_not_merged_either() {
        let part = |capital: Option<&str>| SidecarInstalment {
            status: "Programmée".to_owned(),
            paid: false,
            paid_on: None,
            due_on: day("2027-01-01"),
            amount_eur: None,
            capital_owed_before_eur: None,
            capital_eur: capital.map(d),
            interest_eur: None,
            ..instalment("Projet Alpha", OPERATION, 2)
        };
        let records = super::records(
            &LoanData {
                loans: vec![loan("Projet Alpha", "Finalisée", "100", "0")],
                instalments: vec![part(Some("0")), part(None)],
            },
            today(),
        );
        assert_eq!(records[0].instalments.len(), 2);
    }

    #[test]
    fn only_a_programmee_line_is_scheduled() {
        let line = |status: &str| InstalmentRecord {
            status: status.to_owned(),
            ..InstalmentRecord::default()
        };
        assert!(line("Programmée").is_scheduled());
        assert!(line(" programmée ").is_scheduled());
        assert!(!line("Programmation annulée").is_scheduled());
    }
}
