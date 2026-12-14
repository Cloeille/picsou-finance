//! The wallet's operations as transactions, gross, the CSG / CRDS and income tax LPB withholds on
//! each repayment written as lines of their own.
//!
//! Every successful operation is one transaction, so the transactions add up to the wallet. Its
//! key hashes the kind, amount and execution time (numbered when several operations share all
//! three), not the label: a label LPB rewords (a project renamed, an emoji added) does not make
//! the history new again. Most of a repayment is the member's own capital coming back from the
//! loan: when the schedule has an instalment of the repayment's project and rank for exactly its
//! gross amount, the repayment is two transactions, the capital (an internal transfer, like the
//! subscription that lent it) and the rest (interest, bonus, penalty), gross, as income. A
//! repayment the schedule does not match (an early repayment names no rank) is mostly capital:
//! one gross transaction, an internal transfer. One already stored whole is never split later.
//!
//! LPB debits the withholdings as operations that name no project: they are tied to their
//! repayment by time, only to say which repayment they were taken on. Taken in time order, each
//! goes to the latest repayment of the same Paris day that has none of its kind yet; one with no
//! such repayment keeps LPB's label alone. Only the withholdings in the export are written: a
//! non-resident has none, a member exempted from the income-tax advance has no income-tax line.
//! Pairing counts every operation that has not failed, so one LPB settles later changes no label.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use chrono::{DateTime, FixedOffset};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::ledger::bank_import::sha256_hex;
use crate::ledger::sidecar::SidecarTransaction;
use unicode_normalization::UnicodeNormalization;

use super::sync::project_key;

/// Moves between the member's own accounts: the bank, the wallet and the loans.
const TRANSFER_KINDS: [&str; 4] = [
    "SUBSCRIPTION",
    "SUBSCRIPTION_CANCELLED",
    "TOP_UP",
    "WITHDRAWAL",
];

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

/// The capital part of each loan instalment, by project key and rank, with its gross amount.
struct Schedule(HashMap<(String, u32), Vec<(Decimal, Decimal)>>);

impl Schedule {
    fn new(instalments: &[Instalment]) -> Self {
        let mut by_rank: HashMap<(String, u32), Vec<(Decimal, Decimal)>> = HashMap::new();
        // Paid or not yet marked so: the wallet may credit a repayment before the schedule says
        // it is paid, and the project, rank and exact amount already tie the two.
        for line in instalments.iter().filter(|i| i.kind == "OPERATION") {
            if let (Some(number), Some(amount), Some(capital)) =
                (line.number, line.amount_eur, line.capital_eur)
                && capital > Decimal::ZERO
                && capital <= amount
            {
                by_rank
                    .entry((project_key(&line.project), number))
                    .or_default()
                    .push((amount, capital));
            }
        }
        Self(by_rank)
    }

    /// The capital of the repayment, taken from the schedule so no other repayment gets it.
    fn take_capital(&mut self, repayment: &WalletOperation) -> Option<Decimal> {
        let key = (
            project_key(repayment.project.as_deref()?),
            repayment.instalment_number?,
        );
        let lines = self.0.get_mut(&key)?;
        let at = lines
            .iter()
            .position(|(amount, _)| *amount == repayment.amount_eur)?;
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

/// Each operation's key, in `operations`' order: the kind, amount and execution time, numbered
/// when several operations share all three (only identical lines could swap numbers).
pub(super) fn keys(operations: &[WalletOperation]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    operations
        .iter()
        .map(|op| {
            let content = format!(
                "{}|{}|{}",
                op.kind,
                op.amount_eur.normalize(),
                op.executed_at.to_rfc3339()
            );
            let occurrence = seen.entry(content.clone()).or_default();
            *occurrence += 1;
            sha256_hex(&format!("{content}|{occurrence}"))[..24].to_owned()
        })
        .collect()
}

/// The sidecar import's category hint: an internal transfer, a tax, or none (left to the rules).
fn hint(op: &WalletOperation) -> Option<&'static str> {
    if TRANSFER_KINDS.contains(&op.kind.as_str()) {
        Some("TRANSFER")
    } else if is_withholding(&op.kind) {
        Some("TAX")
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
    for (index, op) in live.iter().enumerate() {
        if !is_withholding(&op.kind) {
            continue;
        }
        let day = op.executed_at.date_naive();
        let open = |i: usize| {
            live[i].kind == "REPAYMENT"
                && !repayment_of
                    .iter()
                    .any(|(&w, &r)| r == i && live[w].kind == op.kind)
        };
        let same_day = || {
            (0..index)
                .rev()
                .take_while(|&i| live[i].executed_at.date_naive() == day)
        };
        let Some(repayment) = same_day().find(|&i| open(i)) else {
            continue;
        };
        // Two repayments at the same instant, both waiting for this kind: which one it belongs
        // to is not known, so it names neither.
        let tied = same_day()
            .filter(|&i| open(i) && live[i].executed_at == live[repayment].executed_at)
            .count()
            > 1;
        if !tied {
            repayment_of.insert(index, repayment);
        }
    }
    repayment_of
}

/// The transactions the successful operations make. `stored` holds the keys of the transactions
/// already written: a repayment stored whole is not split later, one stored split is not written
/// whole.
pub fn transactions(
    operations: &[WalletOperation],
    instalments: &[Instalment],
    stored: &HashSet<String>,
) -> Vec<SidecarTransaction> {
    let mut schedule = Schedule::new(instalments);
    let mut keyed: Vec<(&WalletOperation, String)> = operations
        .iter()
        .zip(keys(operations))
        .filter(|(op, _)| !failed(op))
        .collect();
    keyed.sort_by(|a, b| chronological(&a.0, &b.0));
    let live: Vec<&WalletOperation> = keyed.iter().map(|(op, _)| *op).collect();
    let repayment_of = pair_withholdings(&live);
    let mut rows = Vec::new();
    for (index, (op, key)) in keyed.iter().enumerate() {
        if !op.succeeded {
            continue;
        }
        let label = op.label.trim();
        let mut amount = op.amount_eur;
        let mut kind = hint(op);
        if op.kind == "REPAYMENT" {
            let capital_key = format!("{key}:capital");
            let stored_whole = stored.contains(key) && !stored.contains(&capital_key);
            let capital = schedule.take_capital(op).filter(|_| !stored_whole);
            if capital.is_none() && stored.contains(&capital_key) {
                // Split by an earlier read, the schedule no longer matching it: what was
                // written stands, and nothing whole is added on top of it.
                continue;
            }
            match capital {
                Some(capital) => {
                    rows.push(row(
                        capital_key,
                        op,
                        format!("{label} (capital)"),
                        capital,
                        Some("TRANSFER"),
                    ));
                    amount -= capital;
                    if amount.is_zero() {
                        continue;
                    }
                }
                None => kind = Some("TRANSFER"),
            }
        }
        let description = match repayment_of.get(&index) {
            Some(&r) => format!("{label} · {}", live[r].label.trim()),
            None => label.to_owned(),
        };
        rows.push(row(key.clone(), op, description, amount, kind));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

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
        let (base, suffix) = match key.strip_suffix(":capital") {
            Some(base) => (base.to_owned(), ":capital"),
            None => (key, ""),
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

    fn none() -> HashSet<String> {
        HashSet::new()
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
                    Some("TRANSFER".into())
                ),
                // No schedule to split it: mostly capital, an internal transfer.
                (
                    "rep".into(),
                    "2.97".into(),
                    "REPAYMENT rep".into(),
                    Some("TRANSFER".into())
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
    fn a_failed_operation_is_skipped_and_an_unsettled_one_waits_without_moving_a_label() {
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
        // The repayment not settled yet: its withholding is written and already names it.
        let early = [failed.clone(), pending(rep.clone()), csg.clone()];
        assert_eq!(
            lines(&transactions(&early, &[], &none()), &early),
            [(
                "csg".into(),
                "-1.00".into(),
                "CSG_CRDS csg · REPAYMENT rep".into(),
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
        assert_eq!(rows[0].kind.as_deref(), Some("TRANSFER"));
        assert_eq!(rows[1].kind, None);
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
        let stored: HashSet<String> = keys(&ops).into_iter().collect();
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
        let stored: HashSet<String> = [format!("{}:capital", keys(&ops)[0])].into();
        assert!(transactions(&ops, &[], &stored).is_empty());
    }
}
