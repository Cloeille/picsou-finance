//! The document itself. Every type is a strict body (`http::json::strict_body!`): it denies
//! unknown fields and is read from a JSON object only, since a snapshot is a write and a field
//! read as nothing, or into another field, would be data lost without a word.

use std::sync::LazyLock;

use chrono::NaiveDate;
use regex::Regex;
use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer};
use sha2::{Digest, Sha256};

use crate::ledger::model::normalize_isin;
use crate::ledger::providers::UNLISTED_LINE_PREFIX;

/// An amount as the contract writes it: a decimal string (`"1234.56"`, `"-12"`), never a JSON
/// number, which a sender's floating point would have rounded already. Nothing else is read:
/// no sign `+`, no space, no exponent, no separator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Amount(pub Decimal);

static AMOUNT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^-?[0-9]+(\.[0-9]+)?$").expect("regex"));

impl<'de> Deserialize<'de> for Amount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(text) if AMOUNT.is_match(&text) => text,
            _ => {
                return Err(serde::de::Error::custom(
                    "must be a decimal string such as \"1234.56\"",
                ));
            }
        };
        // Well formed, with more digits than a `Decimal` holds: its size is what it breaks.
        Decimal::from_str_exact(&text)
            .map(Self)
            .map_err(|_| serde::de::Error::custom("must be below 10^12 with at most 8 decimals"))
    }
}

crate::strict_body! {
    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct Snapshot {
        pub contract_version: u32,
        /// False when the source could not read everything: nothing is written then.
        pub snapshot_complete: bool,
        pub accounts: Vec<SnapshotAccount>,
    }

    /// One account. Its amounts are in its own `currency`.
    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct SnapshotAccount {
        /// The source's own id for the account, stable from one snapshot to the next.
        pub id: String,
        pub name: String,
        #[serde(rename = "type")]
        pub account_type: String,
        pub currency: String,
        pub balance: Amount,
        pub cash: Option<Amount>,
        /// The day the account was opened. Kept only when Picsou has none: a date the member
        /// typed, or one an earlier snapshot gave, stays.
        pub opened_at: Option<NaiveDate>,
        /// Absent (or null) is not empty: `[]` says the account holds no position any more, absent
        /// that the snapshot does not carry positions for it.
        pub holdings: Option<Vec<SnapshotHolding>>,
        /// The operations of the account, each one posted. Absent is not empty either: a
        /// snapshot never removes an operation.
        pub transactions: Option<Vec<SnapshotTransaction>>,
        /// What the account was worth on past days. Absent says the snapshot carries none: no
        /// point is ever removed.
        pub history: Option<Vec<SnapshotPoint>>,
        /// A section the contract names and this version does not write yet: refused when sent,
        /// so a sender never believes it stored.
        pub loans: Option<serde::de::IgnoredAny>,
    }

    /// What an account was worth at the end of a past day.
    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct SnapshotPoint {
        pub date: NaiveDate,
        pub balance: Amount,
        /// What the account's content had cost by then, when the source knows it.
        pub invested: Option<Amount>,
    }

    /// One position of an account.
    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct SnapshotHolding {
        /// The source's own id for the position, stable and unique in its account.
        pub id: String,
        pub name: String,
        pub isin: Option<String>,
        pub ticker: Option<String>,
        pub quantity: Amount,
        /// Per unit, in the account's currency.
        pub average_buy_in: Option<Amount>,
        /// Per unit, in `quote_currency`.
        pub unit_price: Option<Amount>,
        pub quote_currency: Option<String>,
        /// The source's own valuation of the position, in the account's currency.
        pub value: Amount,
        pub pnl: Option<Amount>,
        pub price_date: Option<NaiveDate>,
        /// Where the line sits in the wealth pyramid, when the source knows better than the
        /// account's type. The member's own tier wins.
        pub wealth_tier: Option<String>,
        /// Where the position belongs, each axis stated once: one key, or a breakdown.
        pub sector: Option<String>,
        pub sectors: Option<Vec<SnapshotWeight>>,
        pub country: Option<String>,
        pub countries: Option<Vec<SnapshotWeight>>,
        /// The position's mark and the same mark drawn for a dark background: the bytes of a
        /// PNG in base64, never a URL (`snapshot::logo`).
        pub logo: Option<String>,
        pub logo_dark: Option<String>,
    }

    /// One share of a breakdown: a key of its axis, or `other`, and its weight in percent.
    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct SnapshotWeight {
        pub key: String,
        pub weight: Amount,
    }
}

crate::strict_body! {
    /// One posted operation: of the cash of an account, or of an account that holds positions
    /// (a trade, what a position paid or cost, cash paid in or taken out).
    #[derive(Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub struct SnapshotTransaction {
        /// The source's own id for the operation, stable and unique in its account: sending it
        /// again with other figures corrects the operation, it never books a second one.
        pub external_id: String,
        pub date: NaiveDate,
        pub description: String,
        /// Signed: money leaving the account is negative, whatever the type.
        pub amount: Amount,
        #[serde(rename = "type")]
        pub operation_type: OperationType,
        pub counterparty: Option<String>,
        /// The position of a trade, or the one that paid a dividend or an interest, or was
        /// charged a tax or a fee: the id it has, or had, in `holdings`. A position sold out is
        /// no longer listed there, so the operation may say itself what the instrument is.
        pub holding_id: Option<String>,
        pub isin: Option<String>,
        pub ticker: Option<String>,
        pub name: Option<String>,
        /// A trade's units, always positive: the type says which way they went.
        pub quantity: Option<Amount>,
        /// Per unit, in the account's currency, fees left out.
        pub unit_price: Option<Amount>,
        /// What the trade cost on top, already counted in `amount`.
        pub fees: Option<Amount>,
    }
}

/// What an operation is, which settles how it counts. The list is closed and the field
/// required: an operation the source cannot name is `OTHER` by choice, not by omission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OperationType {
    /// Money moving between two accounts of the member: paired with its other leg, out of
    /// income and spending.
    Transfer,
    /// Cash going to, or coming back from, a position of the same source (a subscription, a
    /// loan's capital): out of the budget, and never paired, since no account has the other leg.
    Investment,
    Interest,
    Dividend,
    Tax,
    Fee,
    /// Anything else: the member's rules decide.
    Other,
    /// Units of a position bought or sold, on the account that holds it.
    Buy,
    Sell,
}

impl OperationType {
    pub const ALL: [Self; 9] = [
        Self::Transfer,
        Self::Investment,
        Self::Interest,
        Self::Dividend,
        Self::Tax,
        Self::Fee,
        Self::Other,
        Self::Buy,
        Self::Sell,
    ];

    /// A trade moves a position, and carries its quantity and price.
    pub fn is_trade(self) -> bool {
        matches!(self, Self::Buy | Self::Sell)
    }

    /// What a position paid or cost its account beside its trades: such an operation may say
    /// which position, and need not.
    pub fn may_name_a_position(self) -> bool {
        matches!(
            self,
            Self::Interest | Self::Dividend | Self::Tax | Self::Fee
        )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Transfer => "TRANSFER",
            Self::Investment => "INVESTMENT",
            Self::Interest => "INTEREST",
            Self::Dividend => "DIVIDEND",
            Self::Tax => "TAX",
            Self::Fee => "FEE",
            Self::Other => "OTHER",
            Self::Buy => "BUY",
            Self::Sell => "SELL",
        }
    }
}

impl<'de> Deserialize<'de> for OperationType {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::String(text) => text,
            _ => String::new(),
        };
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .ok_or_else(|| {
                let accepted: Vec<&str> = Self::ALL.iter().map(|k| k.as_str()).collect();
                serde::de::Error::custom(format!("must be one of {}", accepted.join(", ")))
            })
    }
}

impl SnapshotHolding {
    /// The ISIN as the ledger stores it, None when the position has none or a malformed one.
    pub fn stored_isin(&self) -> Option<String> {
        normalize_isin(self.isin.as_deref())
    }

    /// The ticker the position is stored under, its key in the account: its own, else its ISIN,
    /// else a code no market quotes (`providers::is_fund_code`). That code is the same for the
    /// same position of the same account of the same member (`account_key`) and for no other: a
    /// classification or a logo is stored once per ticker for every member.
    pub fn stored_ticker(&self, account_key: &str) -> String {
        stored_ticker(
            account_key,
            &self.id,
            self.ticker.as_deref(),
            self.isin.as_deref(),
        )
    }
}

/// The key of the position `id` of an account: see [`SnapshotHolding::stored_ticker`]. A trade
/// of a position the snapshot no longer lists is filed under the same key.
pub fn stored_ticker(
    account_key: &str,
    id: &str,
    ticker: Option<&str>,
    isin: Option<&str>,
) -> String {
    if let Some(ticker) = ticker.map(str::trim) {
        return ticker.to_owned();
    }
    normalize_isin(isin).unwrap_or_else(|| {
        let digest = hex::encode(Sha256::digest(format!("{account_key}/{id}")));
        format!("{UNLISTED_LINE_PREFIX}{}", digest[..16].to_uppercase())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::json::parse_strict;

    fn holding(extra: serde_json::Value) -> SnapshotHolding {
        let mut document =
            serde_json::json!({"id": "deal-1", "name": "Deal", "quantity": "1", "value": "1"});
        document
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        parse_strict(document.to_string().as_bytes()).expect("a position")
    }

    #[test]
    fn a_position_is_stored_under_its_ticker_else_its_isin() {
        let both = holding(serde_json::json!({"ticker": " CW8.PA ", "isin": "fr0019990001"}));
        assert_eq!(both.stored_ticker("ext_a_1"), "CW8.PA");
        assert_eq!(both.stored_isin().as_deref(), Some("FR0019990001"));
        let isin_only = holding(serde_json::json!({"isin": "FR0019990001"}));
        assert_eq!(isin_only.stored_ticker("ext_a_1"), "FR0019990001");
    }

    #[test]
    fn an_unlisted_position_gets_a_code_of_its_own_that_no_market_quotes() {
        let unlisted = holding(serde_json::json!({}));
        let code = unlisted.stored_ticker("ext_a_1");
        assert!(crate::ledger::providers::is_fund_code(&code));
        assert!(code.len() <= 30);
        // The same position of the same account keeps it; the same id elsewhere has another.
        assert_eq!(
            code,
            holding(serde_json::json!({})).stored_ticker("ext_a_1")
        );
        assert_ne!(code, unlisted.stored_ticker("ext_a_2"));
        assert_ne!(code, unlisted.stored_ticker("ext_b_1"));
    }

    fn amount(json: &str) -> Option<Decimal> {
        serde_json::from_str::<Amount>(json)
            .ok()
            .map(|amount| amount.0)
    }

    #[test]
    fn an_amount_is_a_plain_decimal_string_and_nothing_else() {
        assert_eq!(amount(r#""1234.56""#), Some(Decimal::new(123_456, 2)));
        assert_eq!(amount(r#""-12""#), Some(Decimal::from(-12)));
        assert_eq!(amount(r#""0.50""#), Some(Decimal::new(5, 1)));
        for refused in [
            "1234.56",
            "12",
            r#""+1""#,
            r#"" 1""#,
            r#""1 ""#,
            r#""1_000""#,
            r#"".5""#,
            r#""1.""#,
            r#""1e3""#,
            r#""1,5""#,
            r#""""#,
            "null",
            "true",
        ] {
            assert_eq!(amount(refused), None, "{refused}");
        }
        // A number too long to hold is refused for its size, not for its form.
        for long in [
            format!("\"1{}\"", "0".repeat(29)),
            format!("\"0.{}1\"", "0".repeat(28)),
        ] {
            let refusal = serde_json::from_str::<Amount>(&long).expect_err("too long");
            assert!(refusal.to_string().contains("below 10^12"), "{refusal}");
        }
    }
}
