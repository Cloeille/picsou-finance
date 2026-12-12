//! The mapping of Enable Banking transaction entries to BankConnectorPort.TransactionData.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::Deserialize;

use super::wire::{lenient_string, parse_big_decimal, truncate_utf16};
use crate::ledger::bank_import::TransactionData;
use crate::ledger::sync_values::{java_is_blank, java_trim};

/// transaction.description is VARCHAR(255) and category VARCHAR(100).
const MAX_DESCRIPTION_LENGTH: usize = 255;
const MAX_CATEGORY_LENGTH: usize = 100;
/// PSD2 entry statuses: only a booked entry is final enough to store.
const STATUS_BOOKED: &str = "BOOK";
const INDICATOR_DEBIT: &str = "DBIT";

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TransactionsResponse {
    pub transactions: Option<Vec<Option<TransactionItem>>>,
    pub continuation_key: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TransactionItem {
    pub entry_reference: Option<String>,
    pub transaction_id: Option<String>,
    pub transaction_amount: Option<TransactionAmount>,
    pub credit_debit_indicator: Option<String>,
    pub status: Option<String>,
    pub booking_date: Option<String>,
    pub value_date: Option<String>,
    pub transaction_date: Option<String>,
    pub remittance_information: Option<Vec<Option<String>>>,
    pub creditor: Option<Party>,
    pub debtor: Option<Party>,
    pub bank_transaction_code: Option<BankTransactionCode>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TransactionAmount {
    #[serde(default, deserialize_with = "lenient_string")]
    pub amount: Option<String>,
    pub currency: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Party {
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BankTransactionCode {
    pub description: Option<String>,
}

/// An account's entries as one fetch answered them.
pub struct Fetched {
    pub rows: Vec<TransactionData>,
    pub statements: Vec<Statement>,
}

/// The entries booked on one day. A deferred-debit card published as one resource (Boursorama)
/// books every operation, pending ones too, on the debit date of the statement it falls in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub debit_date: NaiveDate,
    /// Negative is money out, in `currency`. Zero when the statement has no single currency to
    /// sum in: an entry is not imported, or the entries disagree.
    pub amount: Decimal,
    /// The currency every entry of the statement is imported in, or `None` when an entry is not
    /// imported or the entries disagree. Only a statement with a currency can settle a debit.
    pub currency: Option<String>,
    /// Its first and last purchase days (`transaction_date`); none once an entry has none.
    pub purchased: Option<(NaiveDate, NaiveDate)>,
}

pub fn fetched(items: Vec<Option<TransactionItem>>, account_currency: Option<&str>) -> Fetched {
    let fallback = fallback_currency(account_currency);
    Fetched {
        statements: statements(&items, &fallback),
        rows: to_transactions(Some(items), &fallback),
    }
}

/// The currency an entry or row the bank sends without one is stored in: its account's, or EUR.
fn fallback_currency(account_currency: Option<&str>) -> String {
    account_currency
        .map(java_trim)
        .filter(|c| !java_is_blank(c))
        .unwrap_or("EUR")
        .to_owned()
}

/// Entries without a booking date (Boursorama's `avis-` authorisations) are in no statement.
fn statements(items: &[Option<TransactionItem>], fallback: &str) -> Vec<Statement> {
    let mut result: Vec<Statement> = Vec::new();
    for item in items.iter().flatten() {
        let Some(day) = parse_date(&item.booking_date) else {
            continue;
        };
        // An entry without a usable amount or a booking is not imported, and an entry in another
        // currency keeps its amount out of a sum it cannot belong to.
        let amount = signed_amount(item);
        let currency = match amount {
            Some(_) if is_booked(item) => Some(entry_currency(item, fallback)),
            _ => None,
        };
        let amount = amount.unwrap_or_default();
        let bought = parse_date(&item.transaction_date);
        match result.iter_mut().find(|s| s.debit_date == day) {
            Some(statement) => {
                let same_currency = statement
                    .currency
                    .as_deref()
                    .zip(currency.as_deref())
                    .is_some_and(|(stored, incoming)| stored.eq_ignore_ascii_case(incoming));
                if same_currency {
                    statement.amount += amount;
                } else {
                    statement.currency = None;
                    statement.amount = Decimal::ZERO;
                }
                statement.purchased = statement
                    .purchased
                    .zip(bought)
                    .map(|((first, last), day)| (first.min(day), last.max(day)));
            }
            None => result.push(Statement {
                debit_date: day,
                // A statement is only summed in one currency; an unbooked or currency-less
                // entry has no total to offer.
                amount: if currency.is_some() {
                    amount
                } else {
                    Decimal::ZERO
                },
                currency,
                purchased: bought.map(|day| (day, day)),
            }),
        }
    }
    result
}

/// The currency the ledger stores for the entry: the bank's, or the account's when it has none.
fn entry_currency(item: &TransactionItem, fallback: &str) -> String {
    item.transaction_amount
        .as_ref()
        .and_then(|a| a.currency.as_deref())
        .map(java_trim)
        .filter(|c| !java_is_blank(c))
        .unwrap_or(fallback)
        .to_uppercase()
}

fn is_booked(item: &TransactionItem) -> bool {
    item.status
        .as_deref()
        .is_none_or(|s| s.eq_ignore_ascii_case(STATUS_BOOKED))
}

/// The currency the ledger stores for the row: the bank's as sent, or `fallback` when it omits one.
fn row_currency(item: &TransactionItem, fallback: &str) -> String {
    item.transaction_amount
        .as_ref()
        .and_then(|a| a.currency.as_deref())
        .map(java_trim)
        .filter(|c| !java_is_blank(c))
        .unwrap_or(fallback)
        .to_owned()
}

/// Booked entries with a usable date and amount; pending ones are skipped (they carry no stable
/// reference and come back booked once settled). A row keeps the currency the bank reported, or
/// takes `fallback` when it omits it, so a statement's rows keep its currency even once folded into
/// a card's account.
pub fn to_transactions(
    items: Option<Vec<Option<TransactionItem>>>,
    fallback: &str,
) -> Vec<TransactionData> {
    let mut result = Vec::new();
    for item in items.unwrap_or_default().into_iter().flatten() {
        if !is_booked(&item) {
            continue;
        }
        let (Some(date), Some(amount)) = (transaction_date(&item), signed_amount(&item)) else {
            tracing::debug!("Skipping an Enable Banking entry without a usable date or amount");
            continue;
        };
        result.push(TransactionData {
            external_id: external_id(&item),
            date: Some(date),
            description: Some(truncate_utf16(&describe(&item), MAX_DESCRIPTION_LENGTH)),
            amount: Some(amount),
            currency: Some(row_currency(&item, fallback)),
            category: category(&item).map(|c| truncate_utf16(&c, MAX_CATEGORY_LENGTH)),
        });
    }
    result
}

/// booking_date matches the balance the account shows; the other two are fallbacks.
fn transaction_date(item: &TransactionItem) -> Option<NaiveDate> {
    [&item.booking_date, &item.value_date, &item.transaction_date]
        .into_iter()
        .find_map(parse_date)
}

fn parse_date(raw: &Option<String>) -> Option<NaiveDate> {
    raw.as_deref()
        .filter(|raw| !java_is_blank(raw))
        .and_then(|raw| NaiveDate::parse_from_str(java_trim(raw), "%Y-%m-%d").ok())
}

/// Negative is money out. The magnitude is taken before the indicator applies: some ASPSPs sign
/// the amount string as well as the indicator.
fn signed_amount(item: &TransactionItem) -> Option<Decimal> {
    let raw = item.transaction_amount.as_ref()?.amount.as_deref()?;
    let magnitude = parse_big_decimal(java_trim(raw))?.abs();
    Some(if is_debit(item) {
        -magnitude
    } else {
        magnitude
    })
}

fn is_debit(item: &TransactionItem) -> bool {
    item.credit_debit_indicator
        .as_deref()
        .is_some_and(|i| i.eq_ignore_ascii_case(INDICATOR_DEBIT))
}

/// entry_reference first: it is the ASPSP's ledger reference, usually stable; some ASPSPs send a
/// positional one, which the import does not take as an id (`bank_import::is_positional_reference`).
fn external_id(item: &TransactionItem) -> Option<String> {
    [&item.entry_reference, &item.transaction_id]
        .into_iter()
        .flatten()
        .find(|v| !java_is_blank(v))
        .map(|v| java_trim(v).to_owned())
}

/// What the holder wrote, then the counterparty, then the bank's own category: never blank.
fn describe(item: &TransactionItem) -> String {
    if let Some(lines) = &item.remittance_information {
        let joined = lines
            .iter()
            .flatten()
            .filter(|l| !java_is_blank(l))
            .map(|l| java_trim(l))
            .collect::<Vec<_>>()
            .join(" ");
        if !java_is_blank(&joined) {
            return joined;
        }
    }
    let counterparty = if is_debit(item) {
        &item.creditor
    } else {
        &item.debtor
    };
    if let Some(name) = counterparty.as_ref().and_then(|p| p.name.as_deref())
        && !java_is_blank(name)
    {
        return java_trim(name).to_owned();
    }
    category(item).unwrap_or_else(|| "Transaction".to_owned())
}

fn category(item: &TransactionItem) -> Option<String> {
    item.bank_transaction_code
        .as_ref()
        .and_then(|c| c.description.as_deref())
        .filter(|d| !java_is_blank(d))
        .map(|d| java_trim(d).to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(items: serde_json::Value) -> Vec<TransactionData> {
        to_transactions(serde_json::from_value(items).unwrap(), "EUR")
    }

    #[test]
    fn a_row_keeps_the_banks_currency_or_takes_the_accounts() {
        let rows = to_transactions(
            serde_json::from_value(json!([
                {"transaction_amount": {"amount": "-5.00"}, "credit_debit_indicator": "DBIT", "booking_date": "2026-01-02"},
                {"transaction_amount": {"amount": "-6.00", "currency": " USD "}, "credit_debit_indicator": "DBIT", "booking_date": "2026-01-03"}
            ]))
            .unwrap(),
            "PLN",
        );
        assert_eq!(rows[0].currency.as_deref(), Some("PLN"));
        assert_eq!(rows[1].currency.as_deref(), Some("USD"));
    }

    #[test]
    fn the_indicator_signs_the_magnitude_whatever_the_amount_string_says() {
        let rows = map(json!([
            {"transaction_amount": {"amount": "-12.34", "currency": "EUR"}, "credit_debit_indicator": "DBIT", "booking_date": "2026-01-02"},
            {"transaction_amount": {"amount": "-5.00"}, "credit_debit_indicator": "CRDT", "booking_date": "2026-01-02"}
        ]));
        assert_eq!(rows[0].amount, Some("-12.34".parse().unwrap()));
        assert_eq!(rows[1].amount, Some("5.00".parse().unwrap()));
        assert_eq!(rows[0].description.as_deref(), Some("Transaction"));
    }

    #[test]
    fn entries_fall_into_one_statement_per_booking_date() {
        let fetched = fetched(
            serde_json::from_value(json!([
                {"status": "BOOK", "booking_date": "2026-12-01", "transaction_date": "2026-11-24", "transaction_amount": {"amount": "30.00"}, "credit_debit_indicator": "DBIT"},
                {"status": "BOOK", "booking_date": "2026-12-01", "transaction_date": "2026-11-20", "transaction_amount": {"amount": "5.20"}, "credit_debit_indicator": "CRDT"},
                {"status": "OTHR", "booking_date": "2027-01-04", "transaction_amount": {"amount": "11.56"}, "credit_debit_indicator": "DBIT"},
                {"status": "BOOK", "booking_date": "2027-01-04", "transaction_amount": {"amount": "8.00"}, "credit_debit_indicator": "DBIT"},
                {"status": "BOOK", "booking_date": "2026-12-15", "transaction_amount": {"amount": "3.00", "currency": "USD"}, "credit_debit_indicator": "DBIT"},
                {"status": "BOOK", "booking_date": "2026-12-10", "transaction_amount": {"amount": "1.00", "currency": "EUR"}, "credit_debit_indicator": "DBIT"},
                {"status": "BOOK", "booking_date": "2026-12-10", "transaction_amount": {"amount": "2.00", "currency": "USD"}, "credit_debit_indicator": "DBIT"},
                {"status": "BOOK", "booking_date": "2026-12-20", "transaction_amount": {}},
                {"status": "OTHR", "entry_reference": "avis-1", "transaction_date": "2026-12-08", "transaction_amount": {"amount": "12.00"}, "credit_debit_indicator": "DBIT"}
            ]))
            .unwrap(),
            Some("EUR"),
        );
        let read: Vec<_> = fetched
            .statements
            .iter()
            .map(|s| {
                let days = s.purchased.map(|(first, last)| format!("{first}..{last}"));
                (
                    s.debit_date.to_string(),
                    s.amount.to_string(),
                    s.currency.as_deref(),
                    days,
                )
            })
            .collect();
        let statement = |day: &str, amount: &str, currency, days: Option<&str>| {
            (
                day.to_owned(),
                amount.to_owned(),
                currency,
                days.map(str::to_owned),
            )
        };
        assert_eq!(
            read,
            [
                statement(
                    "2026-12-01",
                    "-24.80",
                    Some("EUR"),
                    Some("2026-11-20..2026-11-24")
                ),
                statement("2027-01-04", "0", None, None),
                statement("2026-12-15", "-3.00", Some("USD"), None),
                statement("2026-12-10", "0", None, None),
                statement("2026-12-20", "0", None, None),
            ]
        );
        assert_eq!(fetched.rows.len(), 6);
    }

    #[test]
    fn unusable_entries_are_dropped_and_ids_prefer_the_entry_reference() {
        let rows = map(json!([
            {"transaction_amount": {"amount": "x"}, "booking_date": "2026-01-02"},
            {"transaction_amount": {"amount": "1"}, "booking_date": "02/01/2026"},
            {"transaction_amount": {"amount": "1"}, "status": "PDNG", "booking_date": "2026-01-02"},
            null,
            {"entry_reference": " ", "transaction_id": " T9 ", "transaction_amount": {"amount": "1"},
             "booking_date": "bad", "value_date": "2026-01-03",
             "bank_transaction_code": {"description": " Virement "}}
        ]));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].external_id.as_deref(), Some("T9"));
        assert_eq!(rows[0].date, NaiveDate::from_ymd_opt(2026, 1, 3));
        assert_eq!(rows[0].description.as_deref(), Some("Virement"));
        assert_eq!(rows[0].category.as_deref(), Some("Virement"));
    }

    #[test]
    fn the_counterparty_is_the_side_that_is_not_the_holder() {
        let rows = map(json!([
            {"transaction_amount": {"amount": "1"}, "credit_debit_indicator": "DBIT", "booking_date": "2026-01-02",
             "creditor": {"name": "Shop"}, "debtor": {"name": "Me"}, "remittance_information": [" ", null]}
        ]));
        assert_eq!(rows[0].description.as_deref(), Some("Shop"));
    }
}
