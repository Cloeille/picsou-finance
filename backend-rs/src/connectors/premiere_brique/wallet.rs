//! The wallet's operations as transactions, gross, the CSG / CRDS and income tax LPB withholds on
//! each repayment written as lines of their own.
//!
//! Every successful operation is one transaction, so the transactions add up to the wallet. Its
//! key hashes the amount and execution time, numbered when several operations share both (see
//! `keys`), not the label: a label LPB rewords (a project renamed, an emoji added) does not make
//! the history new again.
//!
//! Most of a repayment is the member's own capital coming back from the loan. A repayment takes
//! the schedule's loan instalment of its project and rank for exactly its gross amount, or within
//! 5 cents when that line is the only one there. Its capital is then a transaction of its own, a
//! move from the loan like the subscription that lent it, and the rest (interest, bonus, penalty)
//! is gross capital income; a capital of 0 (an interest-only instalment) makes it all interest.
//! A repayment with no such line is one gross move from the loan: it is mostly capital. One
//! already stored whole is never split later, nor one stored split written whole.
//!
//! LPB debits the withholdings as operations that name no project: they are tied to their
//! repayment by time, only to say which repayment they were taken on. Taken in time order, each
//! goes to the latest repayment of the same Paris day that has none of its kind yet; one with no
//! such repayment keeps LPB's label alone. Only the withholdings in the export are written: a
//! non-resident has none, a member exempted from the income-tax advance has no income-tax line.
//! Only operations that went through are paired: when the latest repayment of the day still
//! waiting for a withholding is pending, or a pending one shares its instant, the withholding
//! names none rather than risk the wrong one (a late withholding behind a pending repayment of
//! another project then keeps LPB's label alone).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use chrono::{DateTime, FixedOffset, Utc};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::ledger::bank_import::sha256_hex;
use crate::ledger::sidecar::SidecarTransaction;
use unicode_normalization::UnicodeNormalization;

use super::names::display_name_or;
use super::sync::project_key;

/// Moves between the member's bank and the wallet: the bank's side can pair with them.
const BANK_TRANSFER_KINDS: [&str; 2] = ["TOP_UP", "WITHDRAWAL"];
/// Moves between the wallet and a loan, whose account holds no transactions: nothing pairs with
/// them, and nothing must (`LOAN` keeps them out of the budget and out of transfer pairing).
const LOAN_TRANSFER_KINDS: [&str; 2] = ["SUBSCRIPTION", "SUBSCRIPTION_CANCELLED"];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletOperation {
    pub operation_id: String,
    pub kind: String,
    pub label: String,
    pub amount_eur: Decimal,
    pub succeeded: bool,
    /// LPB's own word: "Réussi", "Échec", or one not seen yet.
    pub status: String,
    /// Paris time, offset included.
    pub executed_at: DateTime<FixedOffset>,
    /// A repayment's project and instalment rank, read from its label.
    pub project: Option<String>,
    pub instalment_number: Option<u32>,
}

/// A line of the schedule; only what splits a repayment is read.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Instalment {
    pub project: String,
    /// "OPERATION" or "RENTAL": only a loan's schedule splits a repayment (a rental one has not
    /// been seen on a live account).
    pub kind: String,
    pub number: Option<u32>,
    pub amount_eur: Option<Decimal>,
    pub capital_eur: Option<Decimal>,
}

/// What a split repayment's capital line adds to its label.
const CAPITAL_SUFFIX: &str = " (capital)";
/// Between a withholding's label and that of the repayment it was taken on.
const REPAYMENT_SEPARATOR: &str = " · ";
/// How far a repayment may be from its instalment's amount and still take it, when it is the only
/// line of its project and rank (a rounding: a live account had one, on an extended instalment).
/// A repayment paid in two parts is far more than this from its line.
const ROUNDING_GAP: Decimal = Decimal::from_parts(5, 0, 0, false, 2);

/// The capital part of each loan instalment, by project key and rank, with its gross amount,
/// and how many lines the schedule has at that project and rank.
struct Schedule {
    usable: HashMap<(String, u32), Vec<(Decimal, Decimal)>>,
    lines_at: HashMap<(String, u32), usize>,
}

impl Schedule {
    fn new(instalments: &[Instalment]) -> Self {
        let mut usable: HashMap<(String, u32), Vec<(Decimal, Decimal)>> = HashMap::new();
        let mut lines_at: HashMap<(String, u32), usize> = HashMap::new();
        // Paid or not yet marked so: the wallet may credit a repayment before the schedule says
        // it is paid, and the project, rank and amount already tie the two.
        for line in instalments.iter().filter(|i| i.kind == "OPERATION") {
            let Some(number) = line.number else {
                continue;
            };
            let key = (project_key(&line.project), number);
            *lines_at.entry(key.clone()).or_default() += 1;
            // A capital of 0 is an interest-only instalment (a loan repaid in fine).
            if let (Some(amount), Some(capital)) = (line.amount_eur, line.capital_eur)
                && capital >= Decimal::ZERO
                && capital <= amount
            {
                usable.entry(key).or_default().push((amount, capital));
            }
        }
        Self { usable, lines_at }
    }

    /// The capital of the repayment, taken from the schedule so no other repayment gets it: the
    /// line of its project and rank for exactly its amount, or, when that line is the only one
    /// there and `alone` (no other repayment of that project and rank, as for one paid in two
    /// parts), within a rounding gap of it.
    /// `reserved`: the repayment was stored split by an earlier read, so it keeps the line it took
    /// then, by rounding included, whatever the schedule or the other repayments look like now.
    fn take_capital(
        &mut self,
        repayment: &WalletOperation,
        alone: bool,
        reserved: bool,
    ) -> Option<Decimal> {
        let key = (
            project_key(repayment.project.as_deref()?),
            repayment.instalment_number?,
        );
        let only_line = reserved || (alone && self.lines_at.get(&key) == Some(&1));
        let lines = self.usable.get_mut(&key)?;
        let amount = repayment.amount_eur;
        let at = lines.iter().position(|(a, _)| *a == amount).or_else(|| {
            lines
                .iter()
                .position(|(a, c)| only_line && (*a - amount).abs() <= ROUNDING_GAP && *c <= amount)
        })?;
        Some(lines.swap_remove(at).1)
    }
}

fn is_withholding(kind: &str) -> bool {
    matches!(kind, "CSG_CRDS" | "INCOME_TAX")
}

/// Time order; at one instant a repayment comes before its withholdings, then the id decides,
/// so two reads of one history pair it the same way.
fn chronological(a: &&WalletOperation, b: &&WalletOperation) -> Ordering {
    a.executed_at
        .cmp(&b.executed_at)
        .then_with(|| (a.kind != "REPAYMENT").cmp(&(b.kind != "REPAYMENT")))
        .then_with(|| a.operation_id.cmp(&b.operation_id))
}

/// "Échec", however LPB writes it: composed or not, with or without its accent.
fn failed(op: &WalletOperation) -> bool {
    let status: String = op
        .status
        .trim()
        .nfc()
        .flat_map(char::to_lowercase)
        .collect();
    status.starts_with("échec") || status.starts_with("echec")
}

/// Each operation's key, in `operations`' order: the amount and the execution instant (in UTC,
/// so the offset the sidecar writes it with does not matter), numbered when several operations
/// share both, in an order that does not depend on the export's: the successful ones first, then
/// the kind, the project, the instalment rank and the sidecar's id. Successful operations hold
/// the numbers 1..k, so a pending or failed one, appearing or changing, never moves a stored
/// key. A number written under any of its forms (`#n`, `#n:capital`, `#n:interest`) is never
/// written again, whatever operation holds it now, so the gross amounts are always right.
///
/// `stored` holds the description of each transaction already written, by key: an operation takes
/// back the number its label is stored under, so one that was pending beside it and succeeds later
/// gets a number of its own, whatever that order says. The label is not hashed: a reworded one
/// changes no key (at most, it leaves operations sharing an amount and a second in that order).
pub(super) fn keys(
    operations: &[WalletOperation],
    stored: &HashMap<String, String>,
) -> Vec<String> {
    let content = |op: &WalletOperation| {
        format!(
            "{}|{}",
            op.amount_eur.normalize(),
            op.executed_at.with_timezone(&Utc).to_rfc3339()
        )
    };
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, op) in operations.iter().enumerate() {
        groups.entry(content(op)).or_default().push(index);
    }
    let mut keys = vec![String::new(); operations.len()];
    for (content, mut members) in groups {
        // The successful ones first, whatever their kind: they hold 1..k whatever the export's
        // order or the operations still pending or failed, and one more success only adds a
        // number. The sidecar's id, which numbers twins in the export's order, only breaks the
        // last ties.
        members.sort_by_cached_key(|&i| {
            let op = &operations[i];
            (
                if op.succeeded {
                    0
                } else if failed(op) {
                    2
                } else {
                    1
                },
                op.kind.clone(),
                project_key(op.project.as_deref().unwrap_or_default()),
                op.instalment_number,
                op.operation_id.clone(),
            )
        });
        let mut numbers: Vec<String> = (1..=members.len())
            .map(|number| sha256_hex(&format!("{content}|{number}"))[..24].to_owned())
            .collect();
        numbers.retain(|key| {
            let Some(label) = stored_label(stored, key) else {
                return true;
            };
            let own = members.iter().position(|&i| {
                let op = &operations[i];
                op.succeeded && is_label_of(op, label)
            });
            if let Some(at) = own {
                keys[members.remove(at)].clone_from(key);
            }
            own.is_none()
        });
        for (key, index) in numbers.into_iter().zip(members) {
            keys[index] = key;
        }
    }
    keys
}

/// The description a number is stored under, in any of its forms, without what a split adds.
fn stored_label<'a>(stored: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    stored
        .get(key)
        .or_else(|| stored.get(&format!("{key}:interest")))
        .map(String::as_str)
        .or_else(|| {
            let capital = stored.get(&format!("{key}:capital"))?;
            Some(capital.strip_suffix(CAPITAL_SUFFIX).unwrap_or(capital))
        })
}

/// Whether `stored` is the description this operation was written with: its label, followed for a
/// withholding by the repayment it was taken on.
fn is_label_of(op: &WalletOperation, stored: &str) -> bool {
    let label = display_name_or(&op.label, super::sync::PROVIDER);
    stored
        .strip_prefix(&label)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(REPAYMENT_SEPARATOR))
}

/// The sidecar import's category hint: a move to or from the bank (`TRANSFER`) or a loan
/// (`LOAN`), a tax, capital income, or none (left to the rules). A repayment's own hint is set
/// where it is split.
fn hint(op: &WalletOperation) -> Option<&'static str> {
    let kind = op.kind.as_str();
    if BANK_TRANSFER_KINDS.contains(&kind) {
        Some("TRANSFER")
    } else if LOAN_TRANSFER_KINDS.contains(&kind) {
        Some("LOAN")
    } else if is_withholding(kind) {
        Some("TAX")
    } else if kind == "WALLET_INTEREST" {
        Some("INCOME")
    } else {
        None
    }
}

fn row(
    id: String,
    op: &WalletOperation,
    description: String,
    amount: Decimal,
    kind: Option<&str>,
) -> SidecarTransaction {
    SidecarTransaction {
        external_id: Some(id),
        date: Some(op.executed_at.date_naive()),
        description: Some(description),
        amount: Some(amount),
        counterparty: None,
        kind: kind.map(str::to_owned),
        currency: Some("EUR".to_owned()),
    }
}

/// For each withholding (its index in `live`), the repayment it was taken on, if any.
fn pair_withholdings(live: &[&WalletOperation]) -> HashMap<usize, usize> {
    let mut repayment_of: HashMap<usize, usize> = HashMap::new();
    // (repayment, withholding kind) already paired: each repayment takes one of each kind.
    let mut taken: HashSet<(usize, &str)> = HashSet::new();
    let mut same_instant: HashMap<(&str, DateTime<FixedOffset>), usize> = HashMap::new();
    for w in live
        .iter()
        .filter(|w| w.succeeded && is_withholding(&w.kind))
    {
        *same_instant
            .entry((w.kind.as_str(), w.executed_at))
            .or_default() += 1;
    }
    for (index, op) in live.iter().enumerate() {
        if !is_withholding(&op.kind) || !op.succeeded {
            continue;
        }
        let day = op.executed_at.date_naive();
        // The latest repayment of the day still waiting for this kind. If it has not gone through
        // yet, the withholding names none: that repayment may yet fail, a label once written is
        // not rewritten, and an earlier repayment would be the wrong one.
        let waiting =
            |i: usize| live[i].kind == "REPAYMENT" && !taken.contains(&(i, op.kind.as_str()));
        let open = |i: usize| waiting(i) && live[i].succeeded;
        let same_day = || {
            (0..index)
                .rev()
                .take_while(|&i| live[i].executed_at.date_naive() == day)
        };
        let Some(repayment) = same_day().find(|&i| waiting(i)).filter(|&i| open(i)) else {
            continue;
        };
        // Two repayments at the same instant, both waiting for this kind, or two withholdings of
        // this kind at this instant: which belongs to which is not known, so it names none.
        // A pending one at that instant counts too, whatever the ids say.
        let tied = same_day()
            .filter(|&i| waiting(i) && live[i].executed_at == live[repayment].executed_at)
            .count()
            > 1
            || same_instant.get(&(op.kind.as_str(), op.executed_at)) > Some(&1);
        if !tied {
            repayment_of.insert(index, repayment);
            taken.insert((repayment, op.kind.as_str()));
        }
    }
    repayment_of
}

/// The transactions the successful operations make. `stored` holds the keys and descriptions of the
/// transactions already written: a repayment stored whole is not split later, one stored split is
/// not written whole.
pub fn transactions(
    operations: &[WalletOperation],
    instalments: &[Instalment],
    stored: &HashMap<String, String>,
) -> Vec<SidecarTransaction> {
    let mut schedule = Schedule::new(instalments);
    let mut keyed: Vec<(&WalletOperation, String)> = operations
        .iter()
        .zip(keys(operations, stored))
        .filter(|(op, _)| !failed(op))
        .collect();
    keyed.sort_by(|a, b| chronological(&a.0, &b.0));
    let live: Vec<&WalletOperation> = keyed.iter().map(|(op, _)| *op).collect();
    let repayment_of = pair_withholdings(&live);
    let mut repayments_at: HashMap<(String, Option<u32>), usize> = HashMap::new();
    // Pending ones count too: a second part still pending is a second part.
    for op in live.iter().filter(|o| o.kind == "REPAYMENT") {
        let rank = (
            project_key(op.project.as_deref().unwrap_or_default()),
            op.instalment_number,
        );
        *repayments_at.entry(rank).or_default() += 1;
    }
    let rank_of = |op: &WalletOperation| {
        (
            project_key(op.project.as_deref().unwrap_or_default()),
            op.instalment_number,
        )
    };
    // First, every repayment already stored that took a line (split: `<key>:capital`; interest
    // only: `<key>:interest`) takes it back, rounding included, before a new repayment of the same
    // rank can claim it. One stored whole (`<key>` alone) matched no line: it reserves none.
    let mut settled: HashSet<usize> = HashSet::new();
    for (index, (op, key)) in keyed.iter().enumerate() {
        if !op.succeeded || op.kind != "REPAYMENT" {
            continue;
        }
        let allocated = stored.contains_key(&format!("{key}:capital"))
            || stored.contains_key(&format!("{key}:interest"));
        if allocated {
            // Reserved: the line it took then, rounding included, whatever `alone` says now.
            schedule.take_capital(op, false, true);
        }
        if allocated || stored.contains_key(key) {
            settled.insert(index);
        }
    }
    // A withholding's label names the repayment it was taken on.
    let description_of = |index: usize, label: &str| match repayment_of.get(&index) {
        Some(&r) => format!(
            "{label}{REPAYMENT_SEPARATOR}{}",
            display_name_or(&live[r].label, super::sync::PROVIDER)
        ),
        None => label.to_owned(),
    };
    let mut rows = Vec::new();
    for (index, (op, key)) in keyed.iter().enumerate() {
        if !op.succeeded {
            continue;
        }
        // A number already written, under any of its forms, stays as written, whatever operation
        // holds it now: what is stored under one number always adds up to one amount (the
        // operations sharing a number share an amount), so nothing is ever counted twice.
        let capital_key = format!("{key}:capital");
        let interest_key = format!("{key}:interest");
        if stored.contains_key(&capital_key) || stored.contains_key(&interest_key) {
            continue;
        }
        let label = display_name_or(&op.label, super::sync::PROVIDER);
        let mut amount = op.amount_eur;
        let mut kind = hint(op);
        if op.kind == "REPAYMENT" {
            // A repayment already stored whole stays so (and is skipped as stored).
            let capital = if settled.contains(&index) {
                None
            } else {
                let alone = repayments_at.get(&rank_of(op)) == Some(&1);
                schedule.take_capital(op, alone, false)
            };
            match capital {
                Some(capital) if capital.is_zero() => {
                    // An interest-only instalment: all interest, under its own key, which tells
                    // it from a repayment stored whole and reserves its line on later reads.
                    rows.push(row(
                        interest_key,
                        op,
                        description_of(index, &label),
                        amount,
                        Some("INCOME"),
                    ));
                    continue;
                }
                Some(capital) => {
                    rows.push(row(
                        capital_key,
                        op,
                        format!("{label}{CAPITAL_SUFFIX}"),
                        capital,
                        Some("LOAN"),
                    ));
                    amount -= capital;
                    if amount.is_zero() {
                        continue;
                    }
                    kind = Some("INCOME");
                }
                None => kind = Some("LOAN"),
            }
        }
        rows.push(row(
            key.clone(),
            op,
            description_of(index, &label),
            amount,
            kind,
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    /// The keys on a first import.
    fn keys(ops: &[WalletOperation]) -> Vec<String> {
        super::keys(ops, &HashMap::new())
    }

    /// The rows as the next import finds them stored.
    fn written(rows: &[SidecarTransaction]) -> HashMap<String, String> {
        rows.iter()
            .map(|r| {
                (
                    r.external_id.clone().unwrap(),
                    r.description.clone().unwrap(),
                )
            })
            .collect()
    }

    fn op(id: &str, kind: &str, amount: &str, at: &str) -> WalletOperation {
        WalletOperation {
            operation_id: id.to_owned(),
            kind: kind.to_owned(),
            label: format!("{kind} {id}"),
            amount_eur: Decimal::from_str(amount).unwrap(),
            succeeded: true,
            status: "Réussi".to_owned(),
            executed_at: DateTime::parse_from_rfc3339(at).unwrap(),
            project: None,
            instalment_number: None,
        }
    }

    /// Each row's key, named after its operation's test id (`rep`, `rep:capital`).
    fn name(row: &SidecarTransaction, ops: &[WalletOperation]) -> String {
        let key = row.external_id.clone().unwrap();
        let (base, suffix) = if let Some(base) = key.strip_suffix(":capital") {
            (base.to_owned(), ":capital")
        } else if let Some(base) = key.strip_suffix(":interest") {
            (base.to_owned(), ":interest")
        } else {
            (key, "")
        };
        let at = keys(ops).iter().position(|k| *k == base).unwrap();
        format!("{}{suffix}", ops[at].operation_id)
    }

    /// (name, amount, description, hint) of each row.
    fn lines(
        rows: &[SidecarTransaction],
        ops: &[WalletOperation],
    ) -> Vec<(String, String, String, Option<String>)> {
        rows.iter()
            .map(|r| {
                (
                    name(r, ops),
                    r.amount.unwrap().to_string(),
                    r.description.clone().unwrap(),
                    r.kind.clone(),
                )
            })
            .collect()
    }

    fn ids_and_amounts(
        rows: &[SidecarTransaction],
        ops: &[WalletOperation],
    ) -> Vec<(String, String)> {
        lines(rows, ops)
            .into_iter()
            .map(|(id, a, ..)| (id, a))
            .collect()
    }

    fn none() -> HashMap<String, String> {
        HashMap::new()
    }

    #[test]
    fn a_repayment_is_written_gross_and_its_withholdings_as_taxes_naming_it() {
        let ops = [
            op("ir", "INCOME_TAX", "-0.38", "2026-12-06T05:47:01+01:00"),
            op("csg", "CSG_CRDS", "-0.55", "2026-12-06T05:47:01+01:00"),
            op("rep", "REPAYMENT", "2.97", "2026-12-06T05:47:00+01:00"),
            op(
                "sub",
                "SUBSCRIPTION",
                "-200.00",
                "2026-12-05T08:45:20+01:00",
            ),
        ];
        let tax = Some("TAX".to_owned());
        assert_eq!(
            lines(&transactions(&ops, &[], &none()), &ops),
            [
                (
                    "sub".into(),
                    "-200.00".into(),
                    "SUBSCRIPTION sub".into(),
                    Some("LOAN".into())
                ),
                // No schedule to split it: mostly capital, an internal transfer.
                (
                    "rep".into(),
                    "2.97".into(),
                    "REPAYMENT rep".into(),
                    Some("LOAN".into())
                ),
                (
                    "csg".into(),
                    "-0.55".into(),
                    "CSG_CRDS csg · REPAYMENT rep".into(),
                    tax.clone()
                ),
                (
                    "ir".into(),
                    "-0.38".into(),
                    "INCOME_TAX ir · REPAYMENT rep".into(),
                    tax
                ),
            ]
        );
    }

    #[test]
    fn a_repayment_with_no_withholding_or_only_one_writes_only_what_the_export_has() {
        // A non-resident: no withholding at all. An exempted member: CSG / CRDS only.
        let ops = [
            op("rep1", "REPAYMENT", "10.00", "2026-09-17T10:00:00+02:00"),
            op("rep2", "REPAYMENT", "10.00", "2026-10-17T10:00:00+02:00"),
            op("csg2", "CSG_CRDS", "-0.30", "2026-10-17T10:00:01+02:00"),
        ];
        assert_eq!(
            ids_and_amounts(&transactions(&ops, &[], &none()), &ops),
            [
                ("rep1".into(), "10.00".into()),
                ("rep2".into(), "10.00".into()),
                ("csg2".into(), "-0.30".into()),
            ]
        );
    }

    #[test]
    fn two_repayments_of_one_day_each_name_their_own_withholdings() {
        let ops = [
            op("rep1", "REPAYMENT", "2.26", "2026-09-18T15:40:59+02:00"),
            op("csg1", "CSG_CRDS", "-0.01", "2026-09-18T15:41:01+02:00"),
            op("rep2", "REPAYMENT", "9.31", "2026-09-18T15:41:34+02:00"),
            // Hours later, still that day: the latest repayment that has none of its kind.
            op("csg2", "CSG_CRDS", "-0.06", "2026-09-18T21:41:35+02:00"),
            // Another the same day: both repayments have theirs, so it names none.
            op("csg3", "CSG_CRDS", "-0.02", "2026-09-18T22:00:00+02:00"),
            // Past midnight: no repayment that day.
            op("csg4", "CSG_CRDS", "-1.00", "2026-09-19T00:00:01+02:00"),
        ];
        let described: Vec<String> = lines(&transactions(&ops, &[], &none()), &ops)
            .into_iter()
            .filter(|(id, ..)| id.starts_with("csg"))
            .map(|(_, _, d, _)| d)
            .collect();
        assert_eq!(
            described,
            [
                "CSG_CRDS csg1 · REPAYMENT rep1",
                "CSG_CRDS csg2 · REPAYMENT rep2",
                "CSG_CRDS csg3",
                "CSG_CRDS csg4",
            ]
        );
    }

    #[test]
    fn a_failed_operation_is_skipped_and_a_pending_repayment_names_no_withholding() {
        let pending = |o: WalletOperation| WalletOperation {
            succeeded: false,
            status: "En cours".to_owned(),
            ..o
        };
        let failed = WalletOperation {
            succeeded: false,
            status: "Échec".to_owned(),
            ..op("failed", "REPAYMENT", "100", "2026-09-17T09:00:00+02:00")
        };
        let rep = op("rep", "REPAYMENT", "10.00", "2026-09-17T10:00:00+02:00");
        let csg = op("csg", "CSG_CRDS", "-1.00", "2026-09-17T10:00:01+02:00");
        // The repayment not through yet (it may still fail): its withholding is written, naming
        // no repayment.
        let early = [failed.clone(), pending(rep.clone()), csg.clone()];
        assert_eq!(
            lines(&transactions(&early, &[], &none()), &early),
            [(
                "csg".into(),
                "-1.00".into(),
                "CSG_CRDS csg".into(),
                Some("TAX".into())
            )]
        );
        let settled = [failed, rep, csg];
        assert_eq!(
            ids_and_amounts(&transactions(&settled, &[], &none()), &settled),
            [
                ("rep".into(), "10.00".into()),
                ("csg".into(), "-1.00".into())
            ]
        );
    }

    #[test]
    fn a_repayment_the_schedule_knows_is_split_into_capital_and_gross_interest() {
        let repayment = |id: &str, number: u32, amount: &str, at: &str| WalletOperation {
            project: Some("Le Sapin 🎄".to_owned()),
            instalment_number: Some(number),
            ..op(id, "REPAYMENT", amount, at)
        };
        let instalment = |number: u32, amount: &str, capital: &str| Instalment {
            project: "LE SAPIN".to_owned(),
            number: Some(number),
            kind: "OPERATION".to_owned(),
            amount_eur: Some(Decimal::from_str(amount).unwrap()),
            capital_eur: Some(Decimal::from_str(capital).unwrap()),
        };
        let ops = [
            repayment("rep3", 3, "22.43", "2026-11-24T08:35:26+01:00"),
            op("csg", "CSG_CRDS", "-0.12", "2026-11-24T08:35:26+01:00"),
            op("ir", "INCOME_TAX", "-0.08", "2026-11-24T08:35:26+01:00"),
            // The schedule's amount differs: kept as one line rather than guessed.
            repayment("rep4", 4, "22.50", "2026-12-24T08:35:26+01:00"),
        ];
        let schedule = [
            instalment(3, "22.43", "21.73"),
            instalment(4, "22.43", "21.80"),
        ];
        let rows = transactions(&ops, &schedule, &none());
        assert_eq!(
            ids_and_amounts(&rows, &ops),
            [
                ("rep3:capital".into(), "21.73".into()),
                ("rep3".into(), "0.70".into()),
                ("csg".into(), "-0.12".into()),
                ("ir".into(), "-0.08".into()),
                ("rep4".into(), "22.50".into()),
            ]
        );
        assert_eq!(rows[0].kind.as_deref(), Some("LOAN"));
        assert_eq!(rows[1].kind.as_deref(), Some("INCOME"));
        let total: Decimal = rows.iter().filter_map(|r| r.amount).sum();
        assert_eq!(total, ops.iter().map(|o| o.amount_eur).sum::<Decimal>());
    }

    #[test]
    fn a_reworded_label_keeps_every_key() {
        let ops = [
            op("rep", "REPAYMENT", "2.97", "2026-12-06T05:47:00+01:00"),
            op("csg", "CSG_CRDS", "-0.55", "2026-12-06T05:47:01+01:00"),
            op("twin", "CSG_CRDS", "-0.55", "2026-12-06T05:47:01+01:00"),
        ];
        let reworded: Vec<WalletOperation> = ops
            .iter()
            .map(|o| WalletOperation {
                label: format!("{} 🎄", o.label),
                ..o.clone()
            })
            .collect();
        assert_eq!(keys(&ops), keys(&reworded));
        // Two identical lines still get two keys.
        assert_ne!(keys(&ops)[1], keys(&ops)[2]);
    }

    #[test]
    fn a_repayment_stored_whole_is_not_split_later_and_no_empty_interest_is_written() {
        let repayment = |id: &str, amount: &str, at: &str| WalletOperation {
            project: Some("Le Sapin".to_owned()),
            instalment_number: Some(7),
            ..op(id, "REPAYMENT", amount, at)
        };
        let instalment = |amount: &str, capital: &str| Instalment {
            project: "Le Sapin".to_owned(),
            number: Some(7),
            kind: "OPERATION".to_owned(),
            amount_eur: Some(Decimal::from_str(amount).unwrap()),
            capital_eur: Some(Decimal::from_str(capital).unwrap()),
        };
        let ops = [repayment("rep", "10.00", "2026-11-24T08:35:26+01:00")];
        // Stored whole by an earlier read, before the schedule had it: it stays whole.
        let stored = keys(&ops).into_iter().map(|k| (k, String::new())).collect();
        assert_eq!(
            ids_and_amounts(
                &transactions(&ops, &[instalment("10.00", "8.00")], &stored),
                &ops
            ),
            [("rep".into(), "10.00".into())]
        );
        // All capital: no 0.00 interest line.
        assert_eq!(
            ids_and_amounts(
                &transactions(&ops, &[instalment("10.00", "10.00")], &none()),
                &ops
            ),
            [("rep:capital".into(), "10.00".into())]
        );
    }

    #[test]
    fn withholdings_after_two_repayments_of_one_instant_name_neither() {
        let ops = [
            op("repA", "REPAYMENT", "5.00", "2026-10-05T10:17:23+02:00"),
            op("repB", "REPAYMENT", "7.00", "2026-10-05T10:17:23+02:00"),
            op("csgA", "CSG_CRDS", "-0.20", "2026-10-05T10:17:24+02:00"),
            op("csgB", "CSG_CRDS", "-0.30", "2026-10-05T10:17:24+02:00"),
        ];
        let described: Vec<String> = lines(&transactions(&ops, &[], &none()), &ops)
            .into_iter()
            .filter(|(id, ..)| id.starts_with("csg"))
            .map(|(_, _, d, _)| d)
            .collect();
        assert_eq!(described, ["CSG_CRDS csgA", "CSG_CRDS csgB"]);
    }

    #[test]
    fn a_repayment_stored_split_is_not_written_whole_when_the_schedule_changes() {
        let ops = [WalletOperation {
            project: Some("Le Sapin".to_owned()),
            instalment_number: Some(7),
            ..op("rep", "REPAYMENT", "10.00", "2026-11-24T08:35:26+01:00")
        }];
        let stored = [(format!("{}:capital", keys(&ops)[0]), String::new())].into();
        assert!(transactions(&ops, &[], &stored).is_empty());
        // Nor when the schedule now says interest only: no interest line on top of the capital.
        assert!(transactions(&ops, &[line(7, "10.00", "0")], &stored).is_empty());
    }

    fn ranked(id: &str, number: u32, amount: &str) -> WalletOperation {
        WalletOperation {
            project: Some("Le Sapin".to_owned()),
            instalment_number: Some(number),
            ..op(id, "REPAYMENT", amount, "2026-11-24T08:35:26+01:00")
        }
    }

    fn line(number: u32, amount: &str, capital: &str) -> Instalment {
        Instalment {
            project: "Le Sapin".to_owned(),
            kind: "OPERATION".to_owned(),
            number: Some(number),
            amount_eur: Some(Decimal::from_str(amount).unwrap()),
            capital_eur: Some(Decimal::from_str(capital).unwrap()),
        }
    }

    #[test]
    fn an_interest_only_instalment_makes_the_whole_repayment_interest() {
        let ops = [ranked("rep", 5, "9.99")];
        let rows = transactions(&ops, &[line(5, "9.99", "0")], &none());
        assert_eq!(
            lines(&rows, &ops),
            [(
                "rep:interest".into(),
                "9.99".into(),
                "REPAYMENT rep".into(),
                Some("INCOME".into())
            )]
        );
    }

    #[test]
    fn a_rounding_gap_is_split_only_on_the_one_line_of_its_rank() {
        let ops = [ranked("rep", 9, "25.72")];
        // 3 cents from the only line of rank 9: its capital, the rest as interest.
        assert_eq!(
            ids_and_amounts(
                &transactions(&ops, &[line(9, "25.75", "24.00")], &none()),
                &ops
            ),
            [
                ("rep:capital".into(), "24.00".into()),
                ("rep".into(), "1.72".into())
            ]
        );
        // Two lines at rank 9: which one is not known, so an internal transfer, whole.
        let two = [line(9, "25.75", "24.00"), line(9, "30.00", "28.00")];
        let rows = transactions(&ops, &two, &none());
        assert_eq!(
            ids_and_amounts(&rows, &ops),
            [("rep".into(), "25.72".into())]
        );
        assert_eq!(rows[0].kind.as_deref(), Some("LOAN"));
        // Paid in two parts at that rank: the part within 5 cents does not take the line alone.
        let parts = [ranked("rep", 9, "25.72"), ranked("rest", 9, "0.03")];
        let rows = transactions(&parts, &[line(9, "25.75", "24.00")], &none());
        assert!(rows.iter().all(|r| r.kind.as_deref() == Some("LOAN")));
        // A euro away is no rounding: an internal transfer, whole.
        let far = [ranked("rep", 9, "24.75")];
        let rows = transactions(&far, &[line(9, "25.75", "24.00")], &none());
        assert_eq!(
            ids_and_amounts(&rows, &far),
            [("rep".into(), "24.75".into())]
        );
        assert_eq!(rows[0].kind.as_deref(), Some("LOAN"));
    }

    #[test]
    fn labels_are_written_without_emoji_and_keys_do_not_depend_on_them() {
        let decorated = [WalletOperation {
            label: "Souscription au projet Le Cabas🎄".to_owned(),
            ..op(
                "sub",
                "SUBSCRIPTION",
                "-100.00",
                "2026-12-05T08:45:20+01:00",
            )
        }];
        let rows = transactions(&decorated, &[], &none());
        assert_eq!(
            rows[0].description.as_deref(),
            Some("Souscription au projet Le Cabas")
        );
        let plain = [WalletOperation {
            label: "Souscription au projet Le Cabas".to_owned(),
            ..decorated[0].clone()
        }];
        assert_eq!(keys(&decorated), keys(&plain));
    }

    #[test]
    fn two_withholdings_of_one_kind_at_one_instant_name_no_repayment() {
        let ops = [
            op("repA", "REPAYMENT", "5.00", "2026-10-05T05:46:00+02:00"),
            op("repB", "REPAYMENT", "9.00", "2026-10-05T05:47:00+02:00"),
            op("csgA", "CSG_CRDS", "-0.55", "2026-10-05T05:47:01+02:00"),
            op("csgB", "CSG_CRDS", "-0.90", "2026-10-05T05:47:01+02:00"),
            op("irB", "INCOME_TAX", "-0.60", "2026-10-05T05:47:01+02:00"),
        ];
        let described: Vec<String> = lines(&transactions(&ops, &[], &none()), &ops)
            .into_iter()
            .filter(|(id, ..)| !id.starts_with("rep"))
            .map(|(_, _, d, _)| d)
            .collect();
        assert_eq!(
            described,
            [
                "CSG_CRDS csgA",
                "CSG_CRDS csgB",
                "INCOME_TAX irB · REPAYMENT repB"
            ]
        );
    }

    /// The keys of the successful operations among `ops`.
    fn successful_keys(ops: &[WalletOperation]) -> HashSet<String> {
        ops.iter()
            .zip(keys(ops))
            .filter(|(o, _)| o.succeeded)
            .map(|(_, k)| k)
            .collect()
    }

    #[test]
    fn a_pending_twin_that_fails_or_succeeds_shifts_no_stored_key() {
        let twin = |status: &str, succeeded: bool| WalletOperation {
            succeeded,
            status: status.to_owned(),
            ..op("first", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00")
        };
        let ok = op("second", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00");
        for pending_first in [true, false] {
            let order = |a: WalletOperation, b: WalletOperation| {
                if pending_first {
                    vec![a, b]
                } else {
                    vec![b, a]
                }
            };
            let before = successful_keys(&order(twin("En cours", false), ok.clone()));
            assert_eq!(before.len(), 1);
            // It fails: the stored key stays, nothing new.
            let failed = successful_keys(&order(twin("Échec", false), ok.clone()));
            assert_eq!(failed, before);
            // It succeeds, listed either way: the stored key stays, exactly one is new.
            for succeeded_first in [true, false] {
                let ops = if succeeded_first {
                    vec![twin("Réussi", true), ok.clone()]
                } else {
                    vec![ok.clone(), twin("Réussi", true)]
                };
                let after = successful_keys(&ops);
                assert!(after.is_superset(&before));
                assert_eq!(after.len(), 2);
            }
        }
    }

    #[test]
    fn a_pending_twin_of_another_project_moves_no_stored_key() {
        let of = |id: &str, project: &str, succeeded: bool| WalletOperation {
            project: Some(project.to_owned()),
            instalment_number: Some(3),
            succeeded,
            status: if succeeded { "Réussi" } else { "En cours" }.to_owned(),
            ..op(id, "REPAYMENT", "10.00", "2026-11-24T08:35:26+01:00")
        };
        // B is stored; A, of a project that sorts first, appears pending: B keeps its key.
        let stored = successful_keys(&[of("b", "Projet B", true)]);
        let with_pending =
            successful_keys(&[of("a", "Projet A", false), of("b", "Projet B", true)]);
        assert_eq!(with_pending, stored);
        // A succeeds: B's key is still held (A and B may trade it, same amount), one is new.
        let both = successful_keys(&[of("b", "Projet B", true), of("a", "Projet A", true)]);
        assert!(both.is_superset(&stored));
        assert_eq!(both.len(), 2);
    }

    #[test]
    fn a_twin_that_succeeds_later_leaves_the_stored_one_its_number() {
        let of = |id: &str, kind: &str, project: &str, succeeded: bool| WalletOperation {
            project: Some(project.to_owned()),
            instalment_number: Some(3),
            succeeded,
            status: if succeeded { "Réussi" } else { "En cours" }.to_owned(),
            ..op(id, kind, "10.00", "2026-11-24T08:35:26+01:00")
        };
        let split = |project: &str, capital: &str| Instalment {
            project: project.to_owned(),
            ..line(3, "10.00", capital)
        };
        // Each sorts before the stored one: another project, then another kind.
        for late in ["REPAYMENT", "GIFT_CODE"] {
            for stored_capital in ["0", "6", "10"] {
                let schedule = [split("Projet A", "8"), split("Projet B", stored_capital)];
                let read = |succeeded| {
                    [
                        of("a", late, "Projet A", succeeded),
                        of("b", "REPAYMENT", "Projet B", true),
                    ]
                };
                let stored = written(&transactions(&read(false), &schedule, &none()));
                let new: Vec<String> = transactions(&read(true), &schedule, &stored)
                    .into_iter()
                    .filter(|r| !stored.contains_key(r.external_id.as_ref().unwrap()))
                    .map(|r| r.description.unwrap())
                    .collect();
                let expected = if late == "REPAYMENT" {
                    vec!["REPAYMENT a (capital)", "REPAYMENT a"]
                } else {
                    vec!["GIFT_CODE a"]
                };
                assert_eq!(new, expected, "{late} beside a capital of {stored_capital}");
            }
        }
    }

    #[test]
    fn a_stored_split_keeps_its_line_from_an_earlier_repayment_that_succeeds_later() {
        let r2 = |succeeded: bool| WalletOperation {
            succeeded,
            status: if succeeded { "Réussi" } else { "En cours" }.to_owned(),
            ..WalletOperation {
                executed_at: DateTime::parse_from_rfc3339("2026-11-23T08:00:00+01:00").unwrap(),
                ..ranked("r2", 7, "22.43")
            }
        };
        let r1 = ranked("r1", 7, "22.43");
        let schedule = [line(7, "22.43", "21.73")];
        // First read: r2 pending, r1 takes the only line and is stored split.
        let first = [r2(false), r1.clone()];
        let rows = transactions(&first, &schedule, &none());
        assert_eq!(
            ids_and_amounts(&rows, &first),
            [
                ("r1:capital".into(), "21.73".into()),
                ("r1".into(), "0.70".into())
            ]
        );
        let stored = written(&rows);
        // r2 succeeds and comes first in time: r1 keeps its line, r2 is written whole.
        let second = [r2(true), r1];
        let rows = transactions(&second, &schedule, &stored);
        let new: Vec<_> = ids_and_amounts(&rows, &second)
            .into_iter()
            .filter(|(id, _)| id.starts_with("r2"))
            .collect();
        assert_eq!(new, [("r2".into(), "22.43".into())]);
    }

    #[test]
    fn a_repayment_stored_split_still_uses_up_its_line() {
        let ops = [
            ranked("rep1", 7, "22.43"),
            WalletOperation {
                executed_at: DateTime::parse_from_rfc3339("2026-12-24T08:35:26+01:00").unwrap(),
                ..ranked("rep2", 7, "22.43")
            },
        ];
        let stored = [(format!("{}:capital", keys(&ops)[0]), String::new())].into();
        let rows = transactions(&ops, &[line(7, "22.43", "21.73")], &stored);
        // The line went to rep1: rep2 is written whole, a move from the loan.
        assert_eq!(
            ids_and_amounts(&rows, &ops),
            [("rep2".into(), "22.43".into())]
        );
        assert_eq!(rows[0].kind.as_deref(), Some("LOAN"));
    }

    #[test]
    fn a_stored_rounded_split_keeps_its_line_when_a_second_repayment_appears() {
        let first = ranked("rep1", 9, "25.72");
        let second = WalletOperation {
            executed_at: DateTime::parse_from_rfc3339("2026-12-24T08:35:26+01:00").unwrap(),
            ..ranked("rep2", 9, "25.75")
        };
        let ops = [first, second];
        // rep1 took the only line of rank 9 by rounding, when it was alone there.
        let stored = [(format!("{}:capital", keys(&ops)[0]), String::new())].into();
        let rows = transactions(&ops, &[line(9, "25.75", "24.00")], &stored);
        // rep2, for the line's exact amount, finds it taken: written whole, not split again.
        assert_eq!(
            ids_and_amounts(&rows, &ops),
            [("rep2".into(), "25.75".into())]
        );
        assert_eq!(rows[0].kind.as_deref(), Some("LOAN"));
        // Even once the schedule lists a second line at that rank.
        let two = [line(9, "25.75", "24.00"), line(9, "30.00", "28.00")];
        let rows = transactions(&ops, &two, &stored);
        assert_eq!(
            ids_and_amounts(&rows, &ops),
            [("rep2".into(), "25.75".into())]
        );
    }

    #[test]
    fn a_pending_second_part_keeps_the_first_from_rounding() {
        let parts = [
            ranked("rep", 9, "25.72"),
            WalletOperation {
                succeeded: false,
                status: "En cours".to_owned(),
                ..ranked("rest", 9, "0.03")
            },
        ];
        let rows = transactions(&parts, &[line(9, "25.75", "24.00")], &none());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind.as_deref(), Some("LOAN"));
    }

    #[test]
    fn a_stored_interest_only_rounding_keeps_its_line() {
        let first = WalletOperation {
            executed_at: DateTime::parse_from_rfc3339("2026-11-24T08:35:26+01:00").unwrap(),
            ..ranked("rep1", 4, "9.98")
        };
        let second = WalletOperation {
            executed_at: DateTime::parse_from_rfc3339("2026-12-24T08:35:26+01:00").unwrap(),
            ..ranked("rep2", 4, "9.99")
        };
        let schedule = [line(4, "9.99", "0")];
        // rep1 alone, 1 cent off an interest-only line: all interest, stored under its key only.
        let alone = [first.clone()];
        let rows = transactions(&alone, &schedule, &none());
        assert_eq!(rows[0].kind.as_deref(), Some("INCOME"));
        let stored = written(&rows);
        // rep2 for the line's exact amount: the line is rep1's, so rep2 is written whole.
        let ops = [first, second];
        let rows = transactions(&ops, &schedule, &stored);
        let new: Vec<_> = lines(&rows, &ops)
            .into_iter()
            .filter(|(id, ..)| id == "rep2")
            .map(|(id, amount, _, kind)| (id, amount, kind))
            .collect();
        assert_eq!(new, [("rep2".into(), "9.99".into(), Some("LOAN".into()))]);
    }

    #[test]
    fn a_repayment_stored_whole_reserves_no_line_for_the_next_one() {
        let whole = ranked("w", 4, "9.98");
        let exact = WalletOperation {
            executed_at: DateTime::parse_from_rfc3339("2026-12-24T08:35:26+01:00").unwrap(),
            ..ranked("n", 4, "9.99")
        };
        // Two lines at rank 4: no rounding, so w matches nothing and is stored whole.
        let schedule = [line(4, "9.99", "0"), line(4, "20.00", "18.00")];
        let first = [whole.clone()];
        let rows = transactions(&first, &schedule, &none());
        assert_eq!(
            lines(&rows, &first)
                .into_iter()
                .map(|(id, _, _, kind)| (id, kind))
                .collect::<Vec<_>>(),
            [("w".into(), Some("LOAN".into()))]
        );
        let stored = written(&rows);
        // n, for the interest-only line's exact amount, takes it: w held none.
        let ops = [whole, exact];
        let rows = transactions(&ops, &schedule, &stored);
        let new: Vec<_> = lines(&rows, &ops)
            .into_iter()
            .filter(|(id, ..)| id.starts_with('n'))
            .map(|(id, amount, _, kind)| (id, amount, kind))
            .collect();
        assert_eq!(
            new,
            [("n:interest".into(), "9.99".into(), Some("INCOME".into()))]
        );
    }

    #[test]
    fn a_key_does_not_depend_on_the_offset_the_time_is_written_with() {
        let paris = [op("a", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00")];
        let utc = [op("a", "TOP_UP", "100.00", "2026-12-01T09:00:00Z")];
        assert_eq!(keys(&paris), keys(&utc));
    }

    #[test]
    fn a_pending_operation_of_an_earlier_kind_moves_no_stored_key() {
        let tax = op("ir", "INCOME_TAX", "-0.01", "2026-12-01T12:00:00+01:00");
        let csg = |succeeded: bool| WalletOperation {
            succeeded,
            status: if succeeded { "Réussi" } else { "En cours" }.to_owned(),
            ..op("csg", "CSG_CRDS", "-0.01", "2026-12-01T12:00:00+01:00")
        };
        let stored = successful_keys(std::slice::from_ref(&tax));
        assert_eq!(successful_keys(&[csg(false), tax.clone()]), stored);
        let both = successful_keys(&[csg(true), tax]);
        assert!(both.is_superset(&stored));
        assert_eq!(both.len(), 2);
    }

    #[test]
    fn a_withholding_of_a_pending_repayment_names_no_earlier_one() {
        let earlier = op("a", "REPAYMENT", "10.00", "2026-10-05T09:00:00+02:00");
        let pending = WalletOperation {
            succeeded: false,
            status: "En cours".to_owned(),
            ..op("b", "REPAYMENT", "12.00", "2026-10-05T15:00:00+02:00")
        };
        let ir = op("ir", "INCOME_TAX", "-0.60", "2026-10-05T15:00:01+02:00");
        let ops = [earlier, pending, ir];
        let described: Vec<String> = lines(&transactions(&ops, &[], &none()), &ops)
            .into_iter()
            .filter(|(id, ..)| id == "ir")
            .map(|(_, _, d, _)| d)
            .collect();
        assert_eq!(described, ["INCOME_TAX ir"]);
    }

    #[test]
    fn a_pending_repayment_at_the_same_instant_makes_it_a_tie_whatever_the_ids() {
        let ok = |id: &str| op(id, "REPAYMENT", "10.00", "2026-10-05T15:00:00+02:00");
        let pending = |id: &str| WalletOperation {
            succeeded: false,
            status: "En cours".to_owned(),
            ..op(id, "REPAYMENT", "12.00", "2026-10-05T15:00:00+02:00")
        };
        let ir = op("ir", "INCOME_TAX", "-0.60", "2026-10-05T15:00:01+02:00");
        for (s_id, p_id) in [("a", "b"), ("b", "a")] {
            let ops = [ok(s_id), pending(p_id), ir.clone()];
            let described: Vec<String> = lines(&transactions(&ops, &[], &none()), &ops)
                .into_iter()
                .filter(|(id, ..)| id == "ir")
                .map(|(_, _, d, _)| d)
                .collect();
            assert_eq!(described, ["INCOME_TAX ir"], "ids {s_id}/{p_id}");
        }
    }

    #[test]
    fn a_pending_twin_of_another_kind_taking_an_interest_only_number_adds_no_amount() {
        let repayment = ranked("rep", 5, "9.99");
        let gift = |succeeded: bool| WalletOperation {
            succeeded,
            status: if succeeded { "Réussi" } else { "En cours" }.to_owned(),
            ..op("gift", "GIFT_CODE", "9.99", "2026-11-24T08:35:26+01:00")
        };
        let schedule = [line(5, "9.99", "0")];
        // The repayment is stored as interest only while the gift code is pending.
        let first = [gift(false), repayment.clone()];
        let rows = transactions(&first, &schedule, &none());
        let stored = written(&rows);
        let written: Decimal = rows.iter().filter_map(|r| r.amount).sum();
        assert_eq!(written, Decimal::from_str("9.99").unwrap());
        // The gift code goes through: only its own 9.99 may be new.
        let second = [gift(true), repayment];
        let new: Decimal = transactions(&second, &schedule, &stored)
            .iter()
            .filter(|r| !stored.contains_key(r.external_id.as_ref().unwrap()))
            .filter_map(|r| r.amount)
            .sum();
        assert_eq!(new, Decimal::from_str("9.99").unwrap());
    }

    #[test]
    fn a_pending_twin_of_another_kind_taking_a_capital_only_number_adds_no_amount() {
        let repayment = ranked("rep", 6, "50.00");
        let other = |succeeded: bool| WalletOperation {
            succeeded,
            status: if succeeded { "Réussi" } else { "En cours" }.to_owned(),
            ..op("other", "OTHER", "50.00", "2026-11-24T08:35:26+01:00")
        };
        // All capital: the repayment is stored as `:capital` only.
        let schedule = [line(6, "50.00", "50.00")];
        let first = [other(false), repayment.clone()];
        let rows = transactions(&first, &schedule, &none());
        assert_eq!(rows.len(), 1);
        let stored = written(&rows);
        let second = [other(true), repayment];
        let new: Decimal = transactions(&second, &schedule, &stored)
            .iter()
            .filter(|r| !stored.contains_key(r.external_id.as_ref().unwrap()))
            .filter_map(|r| r.amount)
            .sum();
        assert_eq!(new, Decimal::from_str("50.00").unwrap());
    }
}
