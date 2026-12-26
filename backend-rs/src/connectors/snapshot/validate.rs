//! What a snapshot must hold before anything is written, checked on the document alone: the
//! same rules whoever sends it. The checks that need the stored accounts are the write's.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use chrono::Datelike;
use http::StatusCode;
use regex::Regex;
use rust_decimal::Decimal;

use super::CONTRACT_VERSION;
use super::logo::{self, Logo, MAX_LOGOS};
use super::model::{
    Amount, OperationType, Snapshot, SnapshotAccount, SnapshotHolding, SnapshotPoint,
    SnapshotTransaction, SnapshotWeight,
};
use crate::error::{AppError, FieldErrors};
use crate::ledger::model::{AccountType, WealthTier, normalize_isin};
use crate::ledger::providers::UNLISTED_LINE_PREFIX;
use crate::ledger::sidecar::SidecarErrorCode;
use crate::sync::simplefin::currency;

pub const MAX_ACCOUNTS: usize = 50;
pub const MAX_HOLDINGS: usize = 2_000;
/// `account.name` and `account_holding.name`.
const ACCOUNT_NAME_MAX: usize = 100;
const HOLDING_NAME_MAX: usize = 255;
/// The columns are NUMERIC(20, 8): twelve integer digits, eight decimals.
const MAX_AMOUNT_DIGITS: u32 = 12;
const MAX_AMOUNT_SCALE: u32 = 8;
/// The years a price or an operation can be dated in.
const PRICE_YEARS: std::ops::RangeInclusive<i32> = 1900..=2100;
/// Rounding a source may leave between an account's balance and its positions plus cash: a
/// cent a position, and never more than one unit of the currency over the account.
const POSITION_TOLERANCE: Decimal = Decimal::from_parts(1, 0, 0, false, 2);
const ACCOUNT_TOLERANCE: Decimal = Decimal::ONE;

pub const MAX_OPERATIONS: usize = 5_000;
/// Eleven years of days.
pub const MAX_POINTS: usize = 4_000;
/// `transaction.external_id` keeps the source's id as it is: a plain token, short enough for
/// the dedup key that prefixes it with its source.
static OPERATION_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("^[!-~]{1,96}$").expect("regex"));
/// `transaction.description` and `transaction.counterparty`.
const OPERATION_TEXT_MAX: usize = 255;
/// The account types whose cash operations version 1 reads: a current account, a savings
/// account and the regulated savings books, which are a balance and its operations like any
/// other. One that holds positions gives its trades.
const CASH_TYPES: [AccountType; 8] = [
    AccountType::Checking,
    AccountType::Savings,
    AccountType::LivretA,
    AccountType::Ldds,
    AccountType::Lep,
    AccountType::LivretJeune,
    AccountType::Pel,
    AccountType::Cel,
];

/// The account types version 1 writes.
pub const ACCOUNT_TYPES: [AccountType; 17] = [
    AccountType::Brokerage,
    AccountType::CompteTitres,
    AccountType::Pea,
    AccountType::AssuranceVie,
    AccountType::Per,
    AccountType::Crypto,
    AccountType::Crowdfunding,
    AccountType::EmployeeSavings,
    AccountType::Checking,
    AccountType::Savings,
    AccountType::LivretA,
    AccountType::Ldds,
    AccountType::Lep,
    AccountType::LivretJeune,
    AccountType::Pel,
    AccountType::Cel,
    AccountType::Other,
];

/// The sectors the analysis files a line under: the eleven of the market data it reads, and
/// the one the app offers for what sits outside the listed world (`HoldingClassificationModal`).
pub const SECTOR_KEYS: [&str; 12] = [
    "technology",
    "communication_services",
    "consumer_cyclical",
    "consumer_defensive",
    "healthcare",
    "industrials",
    "utilities",
    "basic_materials",
    "energy",
    "financial_services",
    "real_estate",
    "private_equity",
];
/// What a breakdown leaves unnamed, a share the analysis reads as classified.
const OTHER_KEY: &str = "other";
pub const MAX_SECTOR_SHARES: usize = 20;
pub const MAX_COUNTRY_SHARES: usize = 60;
/// `security_composition_slice.percent` is a NUMERIC(6, 3).
const MAX_WEIGHT_SCALE: u32 = 3;
/// What the weights of a breakdown may add up to: 100, and the rounding a source leaves.
const MAX_WEIGHTS: Decimal = Decimal::from_parts(101, 0, 0, false, 0);
/// ISO 3166-1 alpha-2, as `security_profile.country_key` keeps it.
static COUNTRY: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Z]{2}$").expect("regex"));

/// An id is part of a stored key and of the answers: a short, plain token.
static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Za-z0-9._-]{1,64}$").expect("regex"));
static TICKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9.=^-]{1,30}$").expect("regex"));
static CURRENCY: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Z]{3}$").expect("regex"));

/// Why a snapshot is not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The source says its read was partial, or an account's figures do not add up: writing it
    /// would replace a good state with a wrong one.
    Incomplete(String),
    /// Fields that break the contract, by their path in the document.
    Invalid(FieldErrors),
}

impl Refusal {
    pub fn field(path: String, message: &str) -> Self {
        Self::Invalid(FieldErrors::from([(path, message.to_owned())]))
    }
}

impl From<Refusal> for AppError {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Incomplete(detail) => AppError::coded(
                StatusCode::UNPROCESSABLE_ENTITY,
                SidecarErrorCode::PortfolioIncomplete.as_str(),
                detail,
            ),
            Refusal::Invalid(errors) => AppError::Validation(errors),
        }
    }
}

/// A snapshot that passed [`validate`], the only thing a write accepts: nothing else builds one.
#[derive(Debug)]
pub struct Checked<'a> {
    accounts: Vec<CheckedAccount<'a>>,
}

impl<'a> Checked<'a> {
    /// The accounts, in the document's order.
    pub fn accounts(&self) -> &[CheckedAccount<'a>] {
        &self.accounts
    }
}

/// A snapshot that passed [`validate`], kept whole: for a sender that reads it in one step and
/// writes it in another, whose transaction must not wait for the logos to be decoded again.
#[derive(Debug)]
pub struct CheckedSnapshot {
    snapshot: Snapshot,
    /// What the checks worked out, in the order of its accounts.
    worked: Vec<(AccountType, Decimal, String, HashMap<String, Logo>)>,
}

impl CheckedSnapshot {
    pub fn new(snapshot: Snapshot) -> Result<Self, Refusal> {
        let worked = validate(&snapshot)?
            .accounts
            .into_iter()
            .map(|a| (a.kind, a.invested, a.path, a.logos))
            .collect();
        Ok(Self { snapshot, worked })
    }

    pub fn checked(&self) -> Checked<'_> {
        let accounts = self.snapshot.accounts.iter().zip(&self.worked);
        Checked {
            accounts: accounts
                .map(|(account, (kind, invested, path, logos))| CheckedAccount {
                    account,
                    kind: *kind,
                    invested: *invested,
                    path: path.clone(),
                    logos: logos.clone(),
                })
                .collect(),
        }
    }
}

/// One account of a checked snapshot, with what the checks worked out of it.
#[derive(Debug)]
pub struct CheckedAccount<'a> {
    account: &'a SnapshotAccount,
    kind: AccountType,
    invested: Decimal,
    path: String,
    logos: HashMap<String, Logo>,
}

impl<'a> CheckedAccount<'a> {
    pub fn account(&self) -> &'a SnapshotAccount {
        self.account
    }

    /// The account's type, one of those this version writes.
    pub fn kind(&self) -> AccountType {
        self.kind
    }

    /// What the account's content cost, for the day's balance point: its cash plus the cost
    /// of each position, or its balance when a cost is missing (see `invested` below).
    pub fn invested(&self) -> Decimal {
        self.invested
    }

    /// The logos its positions came with, by position id, as they are to be stored.
    pub fn logos(&self) -> &HashMap<String, Logo> {
        &self.logos
    }

    /// Where the account is in the document (`snapshot.accounts[0]`), for a refusal that
    /// names one of its fields.
    pub fn path(&self) -> &str {
        &self.path
    }
}

/// Whether the type shows positions: the investment envelopes, a crowdfunding account, whose
/// lines are its loans, and an employee savings plan, whose lines are its funds. Positions are
/// required on the first, and read on the other two when the source gives them.
pub(super) fn holds_positions(kind: AccountType) -> bool {
    kind.is_investment()
        || matches!(
            kind,
            AccountType::Crowdfunding | AccountType::EmployeeSavings
        )
}

fn max_amount() -> Decimal {
    Decimal::from(10i64.pow(MAX_AMOUNT_DIGITS))
}

/// What the account's content cost, for the day's balance point: its cash plus the cost of each
/// position (its value less its gain, else its average price times its quantity). As soon as a
/// position gives neither, and for an account without positions, it is the balance itself: the
/// account then shows a gain of 0, never one it cannot prove. The valuation computes the same
/// figure from the stored positions, so the point agrees with the days no snapshot comes.
/// `None` when the positions cost more than an amount can be.
fn invested(account: &SnapshotAccount, kind: Option<AccountType>) -> Option<Decimal> {
    let balance = Some(account.balance.0);
    let Some(holdings) = &account.holdings else {
        return balance;
    };
    // Without a position the account is its balance, to the cent: the list may be empty on any type.
    if holdings.is_empty() || !kind.is_some_and(holds_positions) {
        return balance;
    }
    let mut total = account.cash.map_or(Decimal::ZERO, |cash| cash.0);
    for holding in holdings {
        // A position states its cost once (`check_holdings`): the order here settles nothing.
        // Amounts are read before their size is refused: none of this may overflow.
        let cost = match (holding.pnl, holding.average_buy_in) {
            (Some(pnl), _) => holding.value.0.checked_sub(pnl.0),
            (None, Some(average)) => average.0.checked_mul(holding.quantity.0),
            (None, None) => return balance,
        };
        total = total.checked_add(cost?)?;
    }
    Some(total).filter(|total| total.abs() < max_amount())
}

/// The broken fields found so far, by their path in the document.
#[derive(Default)]
pub(super) struct Found(pub(super) FieldErrors);

impl Found {
    /// The first error of a field wins.
    pub(super) fn add(&mut self, path: String, message: impl Into<String>) {
        self.0.entry(path).or_insert_with(|| message.into());
    }

    fn id(&mut self, path: String, value: &str) {
        if !ID.is_match(value) {
            self.add(
                path,
                "must be 1 to 64 letters, digits, dots, dashes or underscores",
            );
        }
    }

    fn name(&mut self, path: String, value: &str, max: usize) {
        let length = value.encode_utf16().count();
        if value.trim().is_empty() || length > max || value.chars().any(char::is_control) {
            self.add(path, format!("must be 1 to {max} printable characters"));
        }
    }

    fn ticker(&mut self, path: String, value: &str) {
        let ticker = value.trim();
        if !TICKER.is_match(ticker) {
            self.add(
                path,
                "must be 1 to 30 letters, digits, dots, dashes, = or ^",
            );
        } else if ticker
            .to_ascii_uppercase()
            .starts_with(UNLISTED_LINE_PREFIX)
        {
            // What is stored under such a code is its account's own: a source never names one.
            self.add(
                path,
                "must not start with UNLISTED-, which is Picsou's own: leave it out",
            );
        }
    }

    fn amount(&mut self, path: String, value: Option<Amount>, signed: bool) {
        let Some(Amount(value)) = value else {
            return;
        };
        if value.abs() >= max_amount() || value.normalize().scale() > MAX_AMOUNT_SCALE {
            self.add(path, "must be below 10^12 with at most 8 decimals");
        } else if !signed && value.is_sign_negative() && !value.is_zero() {
            self.add(path, "must be greater than or equal to 0");
        }
    }
}

/// Checks the whole document: every broken field is reported at once, then a snapshot that says
/// it is incomplete, then one whose accounts do not add up.
pub fn validate(snapshot: &Snapshot) -> Result<Checked<'_>, Refusal> {
    let mut found = Found::default();
    if snapshot.contract_version != CONTRACT_VERSION {
        found.add(
            "snapshot.contractVersion".to_owned(),
            format!("must be {CONTRACT_VERSION}"),
        );
    }
    if snapshot.accounts.len() > MAX_ACCOUNTS {
        found.add(
            "snapshot.accounts".to_owned(),
            format!("must hold at most {MAX_ACCOUNTS} accounts"),
        );
    }
    let mut ids = HashSet::new();
    let mut images_left = MAX_LOGOS;
    let mut accounts = Vec::with_capacity(snapshot.accounts.len());
    for (index, account) in snapshot.accounts.iter().enumerate() {
        let path = format!("snapshot.accounts[{index}]");
        let kind = check_account(&mut found, &path, account);
        if !ids.insert(account.id.as_str()) {
            found.add(format!("{path}.id"), "must be unique in the snapshot");
        }
        let holdings = account.holdings.as_deref().unwrap_or_default();
        let logos = check_logos(&mut found, &path, holdings, &mut images_left);
        let invested = invested(account, kind);
        if invested.is_none() {
            found.add(
                format!("{path}.holdings"),
                "cost more than 10^12 together: check averageBuyIn, quantity and pnl",
            );
        }
        if let (Some(kind), Some(invested)) = (kind, invested) {
            accounts.push(CheckedAccount {
                account,
                kind,
                invested,
                path,
                logos,
            });
        }
    }
    if !found.0.is_empty() {
        return Err(Refusal::Invalid(found.0));
    }
    if !snapshot.snapshot_complete {
        return Err(Refusal::Incomplete(
            "The snapshot says it is incomplete: nothing was written".to_owned(),
        ));
    }
    if let Some(checked) = accounts.iter().find(|a| !adds_up(a)) {
        return Err(Refusal::Incomplete(format!(
            "The positions and cash of account '{}' do not add up to its balance: nothing was written",
            checked.account.id
        )));
    }
    Ok(Checked { accounts })
}

fn check_account(found: &mut Found, path: &str, account: &SnapshotAccount) -> Option<AccountType> {
    found.id(format!("{path}.id"), &account.id);
    found.name(format!("{path}.name"), &account.name, ACCOUNT_NAME_MAX);
    let kind = account
        .account_type
        .parse::<AccountType>()
        .ok()
        .filter(|kind| ACCOUNT_TYPES.contains(kind));
    if kind.is_none() {
        let accepted: Vec<&str> = ACCOUNT_TYPES.iter().map(|t| t.as_str()).collect();
        found.add(
            format!("{path}.type"),
            format!("must be one of {}", accepted.join(", ")),
        );
    }
    check_currency(found, path, account, kind);
    // Only a current account can be overdrawn.
    let overdraft = kind == Some(AccountType::Checking);
    found.amount(format!("{path}.balance"), Some(account.balance), overdraft);
    found.amount(format!("{path}.cash"), account.cash, false);
    // `account.opened_at` only keeps a day after 1900-01-01.
    if account
        .opened_at
        .is_some_and(|day| !(1901..=*PRICE_YEARS.end()).contains(&day.year()))
    {
        found.add(
            format!("{path}.openedAt"),
            format!("must be a date between 1901 and {}", PRICE_YEARS.end()),
        );
    }
    if account.loans.is_some() {
        found.add(
            format!("{path}.loans"),
            "is not read by this version of Picsou yet: nothing was written",
        );
    }
    if let Some(operations) = &account.transactions {
        // Operations are read where they are the account: the cash of a cash account; the
        // trades of an account that holds positions, what its positions paid or cost, and the
        // cash paid in or taken out.
        let positions = kind.map(holds_positions);
        if kind.is_some_and(|kind| !CASH_TYPES.contains(&kind) && !holds_positions(kind)) {
            found.add(
                format!("{path}.transactions"),
                "is only read on a CHECKING or SAVINGS account, or on one that holds positions",
            );
        }
        check_operations(found, path, account, operations, positions);
    }
    if let Some(points) = &account.history {
        check_history(found, path, points, overdraft);
    }
    match (&account.holdings, kind) {
        // An empty list is read on every type: it empties an account that held positions.
        (Some(holdings), Some(kind)) if !holdings.is_empty() && !holds_positions(kind) => found
            .add(
                format!("{path}.holdings"),
                "must be empty on this account type, which holds no positions",
            ),
        (None, Some(kind)) if kind.is_investment() => found.add(
            format!("{path}.holdings"),
            "is required on this account type ([] when it holds nothing)",
        ),
        _ => {}
    }
    // Cash is the uninvested part of an account that holds positions: beside a balance alone,
    // or the empty list of a type that holds none, nothing would check it against the balance.
    if account.cash.is_some()
        && (account.holdings.is_none() || kind.is_some_and(|kind| !holds_positions(kind)))
    {
        found.add(
            format!("{path}.cash"),
            "is only read with holdings, on an account type that holds positions",
        );
    }
    if let Some(holdings) = &account.holdings {
        let crypto = kind == Some(AccountType::Crypto);
        check_holdings(found, path, &account.id, holdings, crypto);
    }
    kind
}

/// Another currency than the euro is read on an account that is a balance alone: its amount is
/// kept as the source gives it and Picsou converts it, as it does for a bank account in dollars.
/// Positions, operations and past days are all stored in euros, and this version converts none.
fn check_currency(
    found: &mut Found,
    path: &str,
    account: &SnapshotAccount,
    kind: Option<AccountType>,
) {
    if account.currency == "EUR" {
        return;
    }
    if !currency::has_minor_unit(&account.currency) {
        found.add(
            format!("{path}.currency"),
            "must be the ISO 4217 code of a currency, in capitals (EUR, USD)",
        );
        return;
    }
    if kind.is_some_and(holds_positions) {
        found.add(
            format!("{path}.currency"),
            "must be EUR on an account type that holds positions: this version converts none",
        );
    }
    let in_euros = [
        ("transactions", account.transactions.is_some()),
        ("history", account.history.is_some()),
    ];
    for (field, _) in in_euros.iter().filter(|(_, sent)| *sent) {
        found.add(
            format!("{path}.{field}"),
            "is only read on an account in EUR: this version converts none",
        );
    }
}

/// Reads the logos of an account's positions, by position id: each is decoded and written again
/// here, once. `left` counts down the images the whole snapshot may still carry.
fn check_logos(
    found: &mut Found,
    account: &str,
    holdings: &[SnapshotHolding],
    left: &mut usize,
) -> HashMap<String, Logo> {
    let mut logos = HashMap::new();
    for (index, holding) in holdings.iter().enumerate() {
        let path = format!("{account}.holdings[{index}]");
        let mut image = |field: &str, sent: Option<&str>| {
            let sent = sent?;
            let read = match left.checked_sub(1) {
                Some(rest) => {
                    *left = rest;
                    logo::read(sent)
                }
                None => Err(format!(
                    "is one too many: a snapshot carries at most {MAX_LOGOS} images, send the \
                     others in the next ones"
                )),
            };
            read.map_err(|refusal| found.add(format!("{path}.{field}"), refusal))
                .ok()
        };
        let light = image("logo", holding.logo.as_deref());
        let dark = image("logoDark", holding.logo_dark.as_deref());
        if holding.logo_dark.is_some() && holding.logo.is_none() {
            found.add(format!("{path}.logoDark"), "is only read with logo");
        }
        if let Some(light) = light {
            logos.insert(holding.id.clone(), Logo { light, dark });
        }
    }
    logos
}

fn check_holdings(
    found: &mut Found,
    account: &str,
    account_id: &str,
    holdings: &[SnapshotHolding],
    crypto: bool,
) {
    if holdings.len() > MAX_HOLDINGS {
        found.add(
            format!("{account}.holdings"),
            format!("must hold at most {MAX_HOLDINGS} positions"),
        );
    }
    let mut ids = HashSet::new();
    let mut tickers = HashSet::new();
    let mut price_keys = HashSet::new();
    for (index, holding) in holdings.iter().enumerate() {
        let path = format!("{account}.holdings[{index}]");
        found.id(format!("{path}.id"), &holding.id);
        found.name(format!("{path}.name"), &holding.name, HOLDING_NAME_MAX);
        if holding.isin.is_some() && holding.stored_isin().is_none() {
            found.add(format!("{path}.isin"), "must be a 12-character ISIN");
        }
        if let Some(ticker) = &holding.ticker {
            found.ticker(format!("{path}.ticker"), ticker);
        }
        if holding
            .quote_currency
            .as_deref()
            .is_some_and(|currency| !CURRENCY.is_match(currency))
        {
            found.add(
                format!("{path}.quoteCurrency"),
                "must be a three-letter ISO 4217 code in capitals",
            );
        }
        // A crypto account is priced by ticker alone, and offers every ticker it holds to
        // the coin registry: a position without one has no place there.
        if crypto && holding.ticker.is_none() {
            found.add(format!("{path}.ticker"), "is required on a CRYPTO account");
        }
        found.amount(format!("{path}.quantity"), Some(holding.quantity), false);
        found.amount(
            format!("{path}.averageBuyIn"),
            holding.average_buy_in,
            false,
        );
        found.amount(format!("{path}.unitPrice"), holding.unit_price, false);
        found.amount(format!("{path}.value"), Some(holding.value), false);
        found.amount(format!("{path}.pnl"), holding.pnl, true);
        // Both say what the position cost, and nothing settles which one is right when they
        // disagree: a position gives one of them.
        if holding.pnl.is_some() && holding.average_buy_in.is_some() {
            found.add(
                format!("{path}.averageBuyIn"),
                "must be left out when pnl is given: a position states its cost once",
            );
        }
        // A position cannot have gained more than it is worth: its cost would be negative.
        if holding.pnl.is_some_and(|pnl| pnl.0 > holding.value.0) {
            found.add(format!("{path}.pnl"), "must not exceed value");
        }
        if holding
            .price_date
            .is_some_and(|date| !PRICE_YEARS.contains(&date.year()))
        {
            found.add(
                format!("{path}.priceDate"),
                format!(
                    "must be a date between {} and {}",
                    PRICE_YEARS.start(),
                    PRICE_YEARS.end()
                ),
            );
        }
        check_classification(found, &path, holding);
        if !ids.insert(holding.id.as_str()) {
            found.add(format!("{path}.id"), "must be unique in the account");
        }
        // One line per instrument: the account stores a position under its ticker, and prices it
        // by its ISIN when it has one (`valuation::price_key`), which another may give as its ticker.
        let ticker = holding.stored_ticker(account_id).to_uppercase();
        let price_key = holding.stored_isin().unwrap_or_else(|| ticker.clone());
        let ticker_taken = !tickers.insert(ticker);
        let price_key_taken = !price_keys.insert(price_key);
        if ticker_taken || price_key_taken {
            found.add(
                path,
                "names the same instrument as another position of the account",
            );
        }
    }
}

/// `positions` says whether the account's type holds some: it then reads trades, what a position
/// paid or cost and transfers; a cash account reads every type but trades. None when the type is
/// unknown, which leaves nothing to tell.
fn check_operations(
    found: &mut Found,
    account: &str,
    owner: &SnapshotAccount,
    operations: &[SnapshotTransaction],
    positions: Option<bool>,
) {
    if operations.len() > MAX_OPERATIONS {
        found.add(
            format!("{account}.transactions"),
            format!("must hold at most {MAX_OPERATIONS} operations"),
        );
    }
    let mut ids = HashSet::new();
    for (index, operation) in operations.iter().enumerate() {
        let path = format!("{account}.transactions[{index}]");
        let kind = operation.operation_type;
        let trade = kind.is_trade();
        // What a position paid or cost may say which one, where the account holds positions.
        let of_a_position = positions == Some(true) && kind.may_name_a_position();
        match positions {
            Some(true) if !trade && !of_a_position && kind != OperationType::Transfer => found.add(
                format!("{path}.type"),
                "must be TRANSFER, INTEREST, DIVIDEND, TAX, FEE, BUY or SELL on an account \
                     that holds positions",
            ),
            Some(false) if trade => found.add(
                format!("{path}.type"),
                "is only read on an account that holds positions",
            ),
            _ => {}
        }
        if trade {
            check_trade(found, &path, owner, operation);
        } else {
            if of_a_position && operation.holding_id.is_some() {
                check_position(found, &path, owner, operation);
            } else {
                let unread = if of_a_position {
                    "is only read with holdingId"
                } else if positions == Some(true) {
                    "is only read on what a position paid or cost, or on a BUY or SELL"
                } else {
                    "is only read on an account that holds positions"
                };
                for (field, given) in [
                    ("holdingId", operation.holding_id.is_some()),
                    ("isin", operation.isin.is_some()),
                    ("ticker", operation.ticker.is_some()),
                    ("name", operation.name.is_some()),
                ] {
                    if given {
                        found.add(format!("{path}.{field}"), unread);
                    }
                }
            }
            for (field, given) in [
                ("quantity", operation.quantity.is_some()),
                ("unitPrice", operation.unit_price.is_some()),
                ("fees", operation.fees.is_some()),
            ] {
                if given {
                    found.add(format!("{path}.{field}"), "is only read on a BUY or SELL");
                }
            }
        }
        if !OPERATION_ID.is_match(&operation.external_id) {
            found.add(
                format!("{path}.externalId"),
                "must be 1 to 96 printable ASCII characters without spaces",
            );
        } else if !ids.insert(operation.external_id.as_str()) {
            // One id, one operation: nothing says which of two is the right one.
            found.add(
                format!("{path}.externalId"),
                "must be unique in the account",
            );
        }
        found.name(
            format!("{path}.description"),
            &operation.description,
            OPERATION_TEXT_MAX,
        );
        if let Some(counterparty) = &operation.counterparty {
            found.name(
                format!("{path}.counterparty"),
                counterparty,
                OPERATION_TEXT_MAX,
            );
        }
        if !PRICE_YEARS.contains(&operation.date.year()) {
            found.add(
                format!("{path}.date"),
                format!(
                    "must be a date between {} and {}",
                    PRICE_YEARS.start(),
                    PRICE_YEARS.end()
                ),
            );
        }
        found.amount(format!("{path}.amount"), Some(operation.amount), true);
        if operation.amount.0.is_zero() {
            found.add(format!("{path}.amount"), "must not be zero");
        }
    }
}

/// Where a position says it belongs: its tier, and each axis as one key or as a breakdown.
fn check_classification(found: &mut Found, path: &str, holding: &SnapshotHolding) {
    if holding
        .wealth_tier
        .as_deref()
        .is_some_and(|tier| tier.parse::<WealthTier>().is_err())
    {
        found.add(
            format!("{path}.wealthTier"),
            "must be one of SAFETY_NET, REAL_ESTATE, EQUITY, CRYPTO, ALTERNATIVE",
        );
    }
    let sector = |key: &str| SECTOR_KEYS.contains(&key);
    let country = |key: &str| COUNTRY.is_match(key);
    if holding.sector.as_deref().is_some_and(|key| !sector(key)) {
        found.add(
            format!("{path}.sector"),
            format!("must be one of {}", SECTOR_KEYS.join(", ")),
        );
    }
    if holding.country.as_deref().is_some_and(|key| !country(key)) {
        found.add(
            format!("{path}.country"),
            "must be an ISO 3166-1 code in two capitals",
        );
    }
    // An axis is stated once: nothing settles which is right when a key and a breakdown differ.
    if holding.sector.is_some() && holding.sectors.is_some() {
        found.add(
            format!("{path}.sector"),
            "must be left out when sectors is given: an axis is stated once",
        );
    }
    if holding.country.is_some() && holding.countries.is_some() {
        found.add(
            format!("{path}.country"),
            "must be left out when countries is given: an axis is stated once",
        );
    }
    if let Some(shares) = &holding.sectors {
        check_breakdown(
            found,
            &format!("{path}.sectors"),
            shares,
            MAX_SECTOR_SHARES,
            sector,
        );
    }
    if let Some(shares) = &holding.countries {
        check_breakdown(
            found,
            &format!("{path}.countries"),
            shares,
            MAX_COUNTRY_SHARES,
            country,
        );
    }
}

fn check_breakdown(
    found: &mut Found,
    path: &str,
    shares: &[SnapshotWeight],
    max: usize,
    known: impl Fn(&str) -> bool,
) {
    if shares.is_empty() || shares.len() > max {
        found.add(
            path.to_owned(),
            format!("must hold 1 to {max} shares: leave it out to say nothing"),
        );
    }
    let mut keys = HashSet::new();
    let mut total = Decimal::ZERO;
    for (index, share) in shares.iter().enumerate() {
        if share.key != OTHER_KEY && !known(&share.key) {
            found.add(
                format!("{path}[{index}].key"),
                "is not a key this axis reads",
            );
        } else if !keys.insert(share.key.as_str()) {
            found.add(
                format!("{path}[{index}].key"),
                "must appear once in the list",
            );
        }
        let weight = share.weight.0;
        if weight <= Decimal::ZERO
            || weight > Decimal::ONE_HUNDRED
            || weight.normalize().scale() > MAX_WEIGHT_SCALE
        {
            found.add(
                format!("{path}[{index}].weight"),
                "must be a share in percent, above 0 and at most 100, with at most 3 decimals",
            );
        } else {
            total += weight;
        }
    }
    if total > MAX_WEIGHTS {
        found.add(path.to_owned(), "must add up to 101 at most");
    }
}

/// The past days of an account: one point a day, in the account's own rules for a balance.
/// That a day is past is the write's check, which knows what today is.
fn check_history(found: &mut Found, account: &str, points: &[SnapshotPoint], overdraft: bool) {
    if points.len() > MAX_POINTS {
        found.add(
            format!("{account}.history"),
            format!("must hold at most {MAX_POINTS} points"),
        );
    }
    let mut days = HashSet::new();
    for (index, point) in points.iter().enumerate() {
        let path = format!("{account}.history[{index}]");
        if !PRICE_YEARS.contains(&point.date.year()) {
            found.add(
                format!("{path}.date"),
                format!(
                    "must be a date between {} and {}",
                    PRICE_YEARS.start(),
                    PRICE_YEARS.end()
                ),
            );
        } else if !days.insert(point.date) {
            found.add(format!("{path}.date"), "must be unique in the account");
        }
        found.amount(format!("{path}.balance"), Some(point.balance), overdraft);
        let overdrawn = overdraft && point.balance.0.is_sign_negative();
        found.amount(format!("{path}.invested"), point.invested, overdrawn);
    }
}

/// The position an operation names: its id, and what the operation says of the instrument,
/// which must be what the position says when the snapshot lists it.
fn check_position(
    found: &mut Found,
    path: &str,
    owner: &SnapshotAccount,
    operation: &SnapshotTransaction,
) {
    let held = operation.holding_id.as_ref().and_then(|id| {
        found.id(format!("{path}.holdingId"), id);
        owner.holdings.iter().flatten().find(|held| held.id == *id)
    });
    let isin = normalize_isin(operation.isin.as_deref());
    if operation.isin.is_some() && isin.is_none() {
        found.add(format!("{path}.isin"), "must be a 12-character ISIN");
    }
    let ticker = operation.ticker.as_deref().map(str::trim);
    if let Some(ticker) = ticker {
        found.ticker(format!("{path}.ticker"), ticker);
    }
    match held {
        // The position says what the instrument is: an operation that names another one would
        // be filed under a line the account does not hold.
        Some(held) => {
            if isin.is_some() && isin != held.stored_isin() {
                found.add(
                    format!("{path}.isin"),
                    "must be the one of the position holdingId names",
                );
            }
            if ticker.is_some() && ticker != held.ticker.as_deref().map(str::trim) {
                found.add(
                    format!("{path}.ticker"),
                    "must be the one of the position holdingId names",
                );
            }
        }
        None if owner.account_type == AccountType::Crypto.as_str() && ticker.is_none() => {
            found.add(format!("{path}.ticker"), "is required on a CRYPTO account");
        }
        None => {}
    }
    if let Some(name) = &operation.name {
        found.name(format!("{path}.name"), name, HOLDING_NAME_MAX);
    }
}

/// What a trade must say on top of an operation: its position, how many units and at what price.
fn check_trade(
    found: &mut Found,
    path: &str,
    owner: &SnapshotAccount,
    operation: &SnapshotTransaction,
) {
    if operation.holding_id.is_none() {
        found.add(format!("{path}.holdingId"), "is required on a BUY or SELL");
    }
    check_position(found, path, owner, operation);
    for (field, value) in [
        ("quantity", operation.quantity),
        ("unitPrice", operation.unit_price),
    ] {
        match value {
            None => found.add(format!("{path}.{field}"), "is required on a BUY or SELL"),
            Some(_) => found.amount(format!("{path}.{field}"), value, false),
        }
    }
    if operation
        .quantity
        .is_some_and(|quantity| quantity.0.is_zero())
    {
        found.add(format!("{path}.quantity"), "must not be zero");
    }
    found.amount(format!("{path}.fees"), operation.fees, false);
    // The amount is the cash that moved, whatever taxes and rounding made of it: only its
    // direction is checked against the type.
    let paid = operation.amount.0.is_sign_negative();
    match operation.operation_type {
        OperationType::Buy if !paid => found.add(
            format!("{path}.amount"),
            "must be negative on a BUY: the cash leaves the account",
        ),
        OperationType::Sell if paid => found.add(
            format!("{path}.amount"),
            "must be positive on a SELL: the cash comes to the account",
        ),
        _ => {}
    }
}

/// Whether the account's positions and cash make its balance, to the rounding a source leaves.
/// An account sent without positions, or of a type that holds none, has nothing to add up.
fn adds_up(checked: &CheckedAccount<'_>) -> bool {
    let account = checked.account;
    let Some(holdings) = &account.holdings else {
        return true;
    };
    if !holds_positions(checked.kind) {
        return true;
    }
    let total: Decimal = holdings.iter().map(|h| h.value.0).sum::<Decimal>()
        + account.cash.map_or(Decimal::ZERO, |cash| cash.0);
    let tolerance =
        (POSITION_TOLERANCE * Decimal::from(holdings.len().max(1))).min(ACCOUNT_TOLERANCE);
    (total - account.balance.0).abs() <= tolerance
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::http::json::parse_strict;

    fn snapshot(accounts: Value) -> Snapshot {
        let document =
            json!({"contractVersion": 1, "snapshotComplete": true, "accounts": accounts});
        parse_strict(document.to_string().as_bytes()).expect("a snapshot")
    }

    /// A crowdfunding account of `count` positions worth 10.00 each, with the balance given.
    fn loans(count: usize, balance: &str) -> Snapshot {
        let holdings: Vec<_> = (0..count)
            .map(|i| json!({"id": format!("loan-{i}"), "name": "Loan", "quantity": "1", "value": "10.00"}))
            .collect();
        snapshot(json!([{
            "id": "loans", "name": "Loans", "type": "CROWDFUNDING", "currency": "EUR",
            "balance": balance, "holdings": holdings,
        }]))
    }

    fn accepted(count: usize, balance: &str) -> bool {
        match validate(&loans(count, balance)) {
            Ok(_) => true,
            Err(Refusal::Incomplete(_)) => false,
            Err(Refusal::Invalid(errors)) => panic!("{errors:?}"),
        }
    }

    #[test]
    fn the_balance_may_be_off_by_a_cent_a_position() {
        assert!(accepted(3, "30.03"));
        assert!(accepted(3, "29.97"));
        assert!(!accepted(3, "30.04"));
        // An account emptied of its positions is worth its cash, to the cent.
        assert!(accepted(0, "0.01"));
        assert!(!accepted(0, "0.02"));
    }

    #[test]
    fn and_never_by_more_than_one_unit_over_the_account() {
        assert!(accepted(500, "5001.00"));
        assert!(!accepted(500, "5001.01"));
        assert!(!accepted(2_000, "20005.00"));
    }

    /// One brokerage account worth 100.00 in one position, with the account's and the
    /// position's fields replaced by `account` and `holding`.
    fn portfolio(account: Value, holding: Value) -> Value {
        let mut position = json!({"id": "a", "name": "A", "quantity": "1", "value": "100.00"});
        position
            .as_object_mut()
            .unwrap()
            .extend(holding.as_object().unwrap().clone());
        let mut document = json!({
            "id": "portfolio", "name": "Portfolio", "type": "BROKERAGE", "currency": "EUR",
            "balance": "100.00", "holdings": [position],
        });
        document
            .as_object_mut()
            .unwrap()
            .extend(account.as_object().unwrap().clone());
        document
    }

    /// The fields the snapshot is refused for, none when it is accepted.
    fn refused_fields(accounts: Value) -> Vec<String> {
        match validate(&snapshot(accounts)) {
            Ok(_) => Vec::new(),
            Err(Refusal::Invalid(errors)) => errors.into_keys().collect(),
            Err(Refusal::Incomplete(_)) => panic!("refused as incomplete"),
        }
    }

    #[test]
    fn each_rule_of_an_account_names_the_field_that_breaks_it() {
        let cash_account = |kind: &str, extra: Value| {
            let mut account = json!({
                "id": "cash", "name": "Cash", "type": kind, "currency": "EUR", "balance": "-5.00",
            });
            account
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            json!([account])
        };
        let none = json!({});
        for (accounts, field) in [
            (
                json!([portfolio(json!({"name": " "}), none.clone())]),
                "name",
            ),
            (
                json!([portfolio(json!({"name": "x".repeat(101)}), none.clone())]),
                "name",
            ),
            // Only a current account can be overdrawn.
            (cash_account("SAVINGS", none.clone()), "balance"),
            (cash_account("CHECKING", json!({"cash": "1.00"})), "cash"),
            // Nor beside the empty list of a type that holds no positions.
            (
                cash_account("CHECKING", json!({"cash": "1.00", "holdings": []})),
                "cash",
            ),
            // Too large a balance is refused by its own name, not as a cost.
            (
                cash_account("SAVINGS", json!({"balance": "1000000000000"})),
                "balance",
            ),
            // Positions only where an account holds some; an empty list is read everywhere.
            (
                cash_account(
                    "CHECKING",
                    json!({"holdings": [
                        {"id": "a", "name": "A", "quantity": "1", "value": "0"}
                    ]}),
                ),
                "holdings",
            ),
        ] {
            let expected = vec![format!("snapshot.accounts[0].{field}")];
            assert_eq!(refused_fields(accounts), expected, "{field}");
        }
        assert!(refused_fields(cash_account("CHECKING", none.clone())).is_empty());
        let emptied = json!({"holdings": []});
        assert!(refused_fields(cash_account("CHECKING", emptied)).is_empty());
    }

    #[test]
    fn each_rule_of_a_position_names_the_field_that_breaks_it() {
        for (holding, field) in [
            (json!({"name": ""}), "name"),
            (json!({"ticker": "A B"}), "ticker"),
            // Picsou's own code for a line no market quotes, maybe another member's.
            (json!({"ticker": "unlisted-0A1B2C3D4E5F6071"}), "ticker"),
            (json!({"quoteCurrency": "eur"}), "quoteCurrency"),
            (json!({"pnl": "100.01"}), "pnl"),
            // A position states its cost once.
            (
                json!({"pnl": "10.00", "averageBuyIn": "90"}),
                "averageBuyIn",
            ),
            (json!({"priceDate": "1800-01-01"}), "priceDate"),
            (json!({"unitPrice": "1000000000000"}), "unitPrice"),
            (json!({"unitPrice": "0.000000001"}), "unitPrice"),
        ] {
            let expected = vec![format!("snapshot.accounts[0].holdings[0].{field}")];
            let accounts = json!([portfolio(json!({}), holding)]);
            assert_eq!(refused_fields(accounts), expected, "{field}");
        }
        for fits in ["999999999999.99999999", "10.000000000"] {
            let accounts = json!([portfolio(json!({}), json!({"unitPrice": fits}))]);
            assert!(refused_fields(accounts).is_empty(), "{fits}");
        }
        // On a crypto account, which is priced by ticker alone, a position gives its ticker.
        let crypto = json!([portfolio(json!({"type": "CRYPTO"}), json!({}))]);
        assert_eq!(
            refused_fields(crypto),
            ["snapshot.accounts[0].holdings[0].ticker"]
        );
    }

    #[test]
    fn an_instrument_appears_once_in_an_account_and_the_lists_are_capped() {
        let two = |first: Value, second: Value| {
            let mut account = portfolio(json!({}), first);
            let mut other = json!({"id": "b", "name": "B", "quantity": "1", "value": "0"});
            other
                .as_object_mut()
                .unwrap()
                .extend(second.as_object().unwrap().clone());
            account["holdings"].as_array_mut().unwrap().push(other);
            json!([account])
        };
        let second = ["snapshot.accounts[0].holdings[1]"];
        let isin = json!({"isin": "FR0019990001"});
        assert_eq!(refused_fields(two(isin.clone(), isin.clone())), second);
        let listed = json!({"isin": "FR0019990001", "ticker": "ACME"});
        assert_eq!(refused_fields(two(isin, listed.clone())), second);
        // The same ISIN, given as the other position's ticker.
        let as_ticker = json!({"ticker": "fr0019990001"});
        assert_eq!(refused_fields(two(listed, as_ticker)), second);
        assert_eq!(
            refused_fields(two(json!({"ticker": "acme"}), json!({"ticker": "ACME"}))),
            second
        );
        assert!(refused_fields(two(json!({}), json!({}))).is_empty());

        let many: Vec<Value> = (0..=MAX_ACCOUNTS)
            .map(|i| json!({
                "id": format!("a{i}"), "name": "A", "type": "SAVINGS", "currency": "EUR", "balance": "1",
            }))
            .collect();
        assert_eq!(refused_fields(json!(many)), ["snapshot.accounts"]);
        let Err(Refusal::Invalid(errors)) = validate(&loans(MAX_HOLDINGS + 1, "20010.00")) else {
            panic!("accepted");
        };
        assert!(
            errors.contains_key("snapshot.accounts[0].holdings"),
            "{errors:?}"
        );
        let first = chrono::NaiveDate::from_ymd_opt(2001, 1, 1).unwrap();
        let days = |count: usize| {
            let days: Vec<Value> = first
                .iter_days()
                .take(count)
                .map(|day| json!({"date": day.to_string(), "balance": "1000"}))
                .collect();
            balance_alone("SAVINGS", json!({"history": days}))
        };
        assert!(refused_fields(days(MAX_POINTS)).is_empty());
        let too_many = refused_fields(days(MAX_POINTS + 1));
        assert_eq!(too_many, ["snapshot.accounts[0].history"]);
    }

    /// Only a current account can be overdrawn, on a past day as today, and its cost with it.
    #[test]
    fn a_past_day_follows_the_rule_of_the_balance() {
        let day = json!([{"date": "2018-01-01", "balance": "-50.00", "invested": "-50.00"}]);
        let account = |kind: &str| balance_alone(kind, json!({"history": day.clone()}));
        assert!(refused_fields(account("CHECKING")).is_empty());
        let unlikely = json!([{"date": "2018-01-01", "balance": "50.00", "invested": "-50.00"}]);
        assert_eq!(
            refused_fields(balance_alone("CHECKING", json!({"history": unlikely}))),
            ["snapshot.accounts[0].history[0].invested"]
        );
        assert_eq!(
            refused_fields(account("SAVINGS")),
            [
                "snapshot.accounts[0].history[0].balance",
                "snapshot.accounts[0].history[0].invested"
            ]
        );
    }

    fn cost(account: Value) -> Decimal {
        let snapshot = snapshot(json!([account]));
        validate(&snapshot).expect("a valid snapshot").accounts[0].invested
    }

    #[test]
    fn the_cost_of_an_account_is_its_cash_plus_what_each_position_cost() {
        let account = json!({
            "id": "portfolio", "name": "Portfolio", "type": "BROKERAGE", "currency": "EUR",
            "balance": "900.00", "cash": "100.00",
            "holdings": [
                {"id": "a", "name": "A", "quantity": "10", "value": "500.00", "pnl": "-20.00"},
                {"id": "b", "name": "B", "quantity": "3", "value": "300.00", "averageBuyIn": "90"}
            ],
        });
        // Cash, the first position's value less its gain, the second's price times its quantity.
        assert_eq!(cost(account), Decimal::from(890));
    }

    #[test]
    fn a_cost_nobody_gave_is_the_balance_so_the_account_shows_no_gain() {
        let one_unknown = json!({
            "id": "portfolio", "name": "Portfolio", "type": "BROKERAGE", "currency": "EUR",
            "balance": "900.00",
            "holdings": [
                {"id": "a", "name": "A", "quantity": "10", "value": "500.00", "pnl": "50.00"},
                {"id": "b", "name": "B", "quantity": "3", "value": "400.00"}
            ],
        });
        assert_eq!(cost(one_unknown), Decimal::from(900));
        let no_positions = json!({
            "id": "wallet", "name": "Wallet", "type": "CHECKING", "currency": "EUR", "balance": "320.50",
        });
        assert_eq!(cost(no_positions), Decimal::new(32050, 2));
        // The empty list of a type that holds no positions is still a balance alone.
        let emptied = json!({
            "id": "wallet", "name": "Wallet", "type": "CHECKING", "currency": "EUR", "balance": "320.50",
            "holdings": [],
        });
        assert_eq!(cost(emptied), Decimal::new(32050, 2));
        // A portfolio without positions, off by the cent a source may leave.
        let rounded = json!({
            "id": "portfolio", "name": "Portfolio", "type": "BROKERAGE", "currency": "EUR",
            "balance": "100.01", "cash": "100.00", "holdings": [],
        });
        assert_eq!(cost(rounded), Decimal::new(10001, 2));
    }

    #[test]
    fn positions_that_cost_more_than_a_column_holds_are_refused() {
        let accounts = json!([portfolio(
            json!({}),
            json!({"quantity": "1000000", "averageBuyIn": "1000000"}),
        )]);
        assert_eq!(refused_fields(accounts), ["snapshot.accounts[0].holdings"]);
        // Amounts too large to multiply or subtract are refused by name: the cost never panics.
        for (position, field) in [
            (
                json!({"quantity": "1000000000000000", "averageBuyIn": "1000000000000000"}),
                "quantity",
            ),
            (
                json!({"value": "79228162514264337593543950335", "pnl": "-1"}),
                "value",
            ),
        ] {
            let refused = refused_fields(json!([portfolio(json!({}), position)]));
            let expected = format!("snapshot.accounts[0].holdings[0].{field}");
            assert!(refused.contains(&expected), "{refused:?}");
        }
    }

    /// An account with no position: a savings book, a pocket of cash.
    fn balance_alone(kind: &str, extra: Value) -> Value {
        let mut account = json!({
            "id": "book", "name": "Book", "type": kind, "currency": "EUR", "balance": "1000.00",
        });
        account
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        json!([account])
    }

    #[test]
    fn a_savings_book_is_a_balance_alone_and_an_opening_day_has_its_years() {
        let position = json!({"holdings": [
            {"id": "a", "name": "A", "quantity": "1", "value": "1000.00"}
        ]});
        for kind in [
            "SAVINGS",
            "LIVRET_A",
            "LDDS",
            "LEP",
            "LIVRET_JEUNE",
            "PEL",
            "CEL",
        ] {
            assert!(
                refused_fields(balance_alone(kind, json!({}))).is_empty(),
                "{kind}"
            );
            assert_eq!(
                refused_fields(balance_alone(kind, position.clone())),
                ["snapshot.accounts[0].holdings"],
                "{kind}"
            );
        }
        // An employee savings plan may hold positions, and does not have to.
        assert!(refused_fields(balance_alone("EMPLOYEE_SAVINGS", json!({}))).is_empty());
        assert!(refused_fields(balance_alone("EMPLOYEE_SAVINGS", position)).is_empty());

        let opened = |day: &str| balance_alone("LIVRET_A", json!({"openedAt": day}));
        assert!(refused_fields(opened("2018-01-01")).is_empty());
        assert_eq!(
            refused_fields(opened("1900-01-01")),
            ["snapshot.accounts[0].openedAt"]
        );
    }

    #[test]
    fn another_currency_is_read_on_an_account_that_is_a_balance_alone() {
        let pocket = |extra: Value| balance_alone("CHECKING", extra);
        assert!(refused_fields(pocket(json!({"currency": "USD"}))).is_empty());
        let none = json!({});
        for (accounts, field) in [
            // A code, in capitals, of a currency that exists.
            (pocket(json!({"currency": "usd"})), "currency"),
            (pocket(json!({"currency": "ZZZ"})), "currency"),
            // What is stored in euros is refused by name.
            (
                json!([portfolio(json!({"currency": "USD"}), none.clone())]),
                "currency",
            ),
            (
                pocket(json!({"currency": "USD", "transactions": []})),
                "transactions",
            ),
            (pocket(json!({"currency": "USD", "history": []})), "history"),
        ] {
            let expected = vec![format!("snapshot.accounts[0].{field}")];
            assert_eq!(refused_fields(accounts), expected, "{field}");
        }
    }
}
