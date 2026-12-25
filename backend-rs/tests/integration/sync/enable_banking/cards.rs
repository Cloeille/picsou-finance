//! SyncServiceCardAccountTest: Enable Banking card accounts (#664). A new card is created as one,
//! and an account an earlier release imported as a current account is brought up to date without
//! overriding the member's choices. An immediate-debit card's rows leave the budget (#667).
//! Synthetic data only.

use chrono::NaiveDate;
use picsou::ledger::sidecar::SyncStatus;
use picsou::sync::enable_banking::requisitions::RequisitionStatus;
use picsou::sync::enable_banking::resync_all_reporting;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use super::support::{Bank, bank, empty_catalog, requisition};

const UID: &str = "uid-card";
const HOLDER_LABEL: &str = "Carte Visa Synthetic Holder";
/// A current account sharing the card's session.
const CURRENT: &str = "uid-current";

/// An account an earlier sync stored; by default the card as releases before #664 imported it.
struct Stored {
    external_id: &'static str,
    account_type: &'static str,
    name: &'static str,
    balance: &'static str,
    currency: &'static str,
    iban: Option<&'static str>,
    card_nature: Option<&'static str>,
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            external_id: UID,
            account_type: "CHECKING",
            name: "delayed_debit",
            balance: "-474.87",
            currency: "EUR",
            iban: None,
            card_nature: None,
        }
    }
}

async fn store(b: &Bank, account: Stored) {
    picsou::db::query(&format!(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, is_manual, color, \
         external_account_id, iban, card_nature, created_at, updated_at) \
         VALUES ($1, $2, '{}', 'Synthetic Bank', $3, $4, false, '#123456', $5, $6, $7, now(), now())",
        account.account_type
    ))
    .bind(b.member_id)
    .bind(account.name)
    .bind(account.currency)
    .bind(account.balance.parse::<Decimal>().unwrap())
    .bind(account.external_id)
    .bind(account.iban)
    .bind(account.card_nature)
    .execute(&b.app.state.db)
    .await
    .unwrap();
}

fn deferred_card() -> Value {
    json!({"name": HOLDER_LABEL, "details": "delayed_debit", "cash_account_type": "CARD"})
}

fn amount_owed() -> Value {
    json!([{"name": "Balance", "balance_type": "OTHR", "balance_amount": {"currency": "EUR", "amount": "-581.81"}}])
}

fn credit_left() -> Value {
    json!([{"name": "Balance", "balance_type": "CLAV", "balance_amount": {"currency": "EUR", "amount": "2000.00"}}])
}

/// Syncs a session holding the one account `details` and `balances` describe. A named ASPSP makes
/// its balances account-scoped; without one the list counts as shared. The sync must succeed and
/// read the account's transactions.
async fn sync(b: &Bank, aspsp: Option<&str>, details: Value, balances: Value) {
    sync_listing(b, aspsp, details, balances, json!([]), None).await;
}

/// The account sharing the card's session under `uid-current`.
struct Second {
    details: Value,
    balances: Value,
    transactions: ResponseTemplate,
}

/// A current account whose history starts on 2025-12-31, before January's budget.
fn current_account() -> Option<Second> {
    current_account_with(json!([]))
}

/// [`current_account`], also listing `rows`.
fn current_account_with(rows: Value) -> Option<Second> {
    let mut transactions = json!([{
        "entry_reference": "C1", "transaction_amount": {"amount": "30.00", "currency": "EUR"},
        "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2025-12-31",
        "remittance_information": ["PRLV SYNTHETIC"]
    }]);
    transactions
        .as_array_mut()
        .unwrap()
        .extend(rows.as_array().unwrap().iter().cloned());
    Some(Second {
        details: json!({"name": "Synthetic current account", "cash_account_type": "CACC"}),
        balances: json!([{"name": "Balance", "balance_type": "CLBD", "balance_amount": {"currency": "EUR", "amount": "100.00"}}]),
        transactions: ResponseTemplate::new(200)
            .set_body_json(json!({ "transactions": transactions })),
    })
}

/// [`sync`], the bank listing `transactions` for the account and, with `second`, another account
/// (`uid-current`) in the same session.
async fn sync_listing(
    b: &Bank,
    aspsp: Option<&str>,
    details: Value,
    balances: Value,
    transactions: Value,
    second: Option<Second>,
) {
    requisition(
        &b.app,
        b.member_id,
        "sess-cards",
        "Synthetic Bank::FR::personal",
        RequisitionStatus::Linked,
        None,
    )
    .await;
    let mut session = json!({"accounts": [UID]});
    if second.is_some() {
        session = json!({"accounts": [UID, CURRENT]});
    }
    if let Some(name) = aspsp {
        session["aspsp"] = json!({"name": name, "country": "FR"});
    }
    let mut routes = vec![
        ("/sessions/sess-cards".to_owned(), session),
        (format!("/accounts/{UID}/details"), details),
        (
            format!("/accounts/{UID}/balances"),
            json!({ "balances": balances }),
        ),
    ];
    if let Some(second) = second {
        routes.extend([
            (format!("/accounts/{CURRENT}/details"), second.details),
            (
                format!("/accounts/{CURRENT}/balances"),
                json!({ "balances": second.balances }),
            ),
        ]);
        Mock::given(method("GET"))
            .and(path(format!("/accounts/{CURRENT}/transactions")))
            .respond_with(second.transactions)
            .mount(&b.server)
            .await;
    }
    for (route, body) in routes {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&b.server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path(format!("/accounts/{UID}/transactions")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "transactions": transactions })),
        )
        .expect(1..)
        .mount(&b.server)
        .await;
    empty_catalog(&b.server).await;
    let result = resync_all_reporting(&b.app.state, b.member_id).await;
    assert_eq!(result.status, SyncStatus::Synced, "{result:?}");
    b.server.verify().await;
}

async fn sync_card(b: &Bank, balances: Value) {
    sync(b, Some("Synthetic Bank"), deferred_card(), balances).await;
}

/// type, card nature, name, IBAN, balance and currency of the account stored under `external_id`.
type Row = (
    String,
    Option<String>,
    String,
    Option<String>,
    Decimal,
    String,
);

async fn row(b: &Bank, external_id: &str) -> Row {
    picsou::db::query_as(
        "SELECT type::text, card_nature, name, iban, current_balance, currency FROM account \
         WHERE external_account_id = $1",
    )
    .bind(external_id)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap()
}

async fn count(b: &Bank, table: &str) -> i64 {
    picsou::db::query_scalar(&format!("SELECT count(*) FROM {table}"))
        .fetch_one(&b.app.state.db)
        .await
        .unwrap()
}

fn amount(text: &str) -> Decimal {
    text.parse().unwrap()
}

#[tokio::test]
async fn a_new_card_is_created_as_a_card_with_its_nature() {
    let b = bank().await;
    sync_card(&b, amount_owed()).await;
    let (account_type, nature, name, iban, balance, currency) = row(&b, UID).await;
    assert_eq!(account_type, "CREDIT_CARD");
    assert_eq!(nature.as_deref(), Some("DEFERRED_DEBIT"));
    assert_eq!(name, HOLDER_LABEL);
    assert_eq!(iban, None);
    assert_eq!(balance, amount("-581.81"));
    assert_eq!(currency, "EUR");
    // Cards are liabilities, never swept: their point is written whatever the balance type (#1447).
    assert_eq!(count(&b, "balance_snapshot").await, 1);
}

#[tokio::test]
async fn a_card_imported_as_a_current_account_becomes_a_card_and_loses_its_technical_name_and_iban()
{
    let b = bank().await;
    store(
        &b,
        Stored {
            iban: Some("FR00SYNTHETICCURRENT"),
            ..Stored::default()
        },
    )
    .await;
    sync_card(&b, amount_owed()).await;
    let (account_type, nature, name, iban, balance, _) = row(&b, UID).await;
    assert_eq!(account_type, "CREDIT_CARD");
    assert_eq!(nature.as_deref(), Some("DEFERRED_DEBIT"));
    assert_eq!(name, HOLDER_LABEL);
    assert_eq!(iban, None);
    assert_eq!(balance, amount("-581.81"));
    assert_eq!(count(&b, "account").await, 1);
}

#[tokio::test]
async fn the_type_and_the_name_a_member_chose_are_kept() {
    let b = bank().await;
    store(
        &b,
        Stored {
            account_type: "OTHER",
            name: "My card",
            ..Stored::default()
        },
    )
    .await;
    sync_card(&b, amount_owed()).await;
    let (account_type, nature, name, ..) = row(&b, UID).await;
    assert_eq!(account_type, "OTHER");
    assert_eq!(nature, None);
    assert_eq!(name, "My card");
}

#[tokio::test]
async fn a_technical_name_is_replaced_even_when_the_member_changed_the_type() {
    let b = bank().await;
    store(
        &b,
        Stored {
            account_type: "OTHER",
            ..Stored::default()
        },
    )
    .await;
    sync_card(&b, amount_owed()).await;
    let (account_type, _, name, ..) = row(&b, UID).await;
    assert_eq!(account_type, "OTHER");
    assert_eq!(name, HOLDER_LABEL);
}

#[tokio::test]
async fn a_card_without_a_readable_balance_keeps_its_stored_balance_and_writes_no_snapshot() {
    let b = bank().await;
    store(&b, Stored::default()).await;
    sync_card(&b, credit_left()).await;
    let (account_type, _, name, _, balance, _) = row(&b, UID).await;
    assert_eq!(account_type, "CREDIT_CARD");
    assert_eq!(name, HOLDER_LABEL);
    assert_eq!(balance, amount("-474.87"));
    assert_eq!(count(&b, "balance_snapshot").await, 0);
}

#[tokio::test]
async fn credit_left_stored_as_cash_waits_for_a_readable_balance_before_becoming_a_card() {
    let b = bank().await;
    store(
        &b,
        Stored {
            balance: "2000.00",
            currency: "USD",
            ..Stored::default()
        },
    )
    .await;
    sync_card(&b, credit_left()).await;
    let (account_type, nature, name, _, balance, currency) = row(&b, UID).await;
    assert_eq!(account_type, "CHECKING");
    assert_eq!(nature, None);
    assert_eq!(name, "delayed_debit");
    assert_eq!(balance, amount("2000.00"));
    assert_eq!(currency, "USD");
}

#[tokio::test]
async fn a_stored_card_never_takes_a_positive_balance() {
    let b = bank().await;
    store(
        &b,
        Stored {
            account_type: "CREDIT_CARD",
            name: HOLDER_LABEL,
            ..Stored::default()
        },
    )
    .await;
    // No named ASPSP: the list counts as shared, so the card arrives in its current-account shape.
    sync(
        &b,
        None,
        deferred_card(),
        json!([{"name": "Balance", "balance_type": "OTHR", "balance_amount": {"currency": "EUR", "amount": "1880.00"}}]),
    )
    .await;
    let (account_type, _, name, _, balance, _) = row(&b, UID).await;
    assert_eq!(account_type, "CREDIT_CARD");
    assert_eq!(name, HOLDER_LABEL);
    assert_eq!(balance, amount("-474.87"));
    assert_eq!(count(&b, "balance_snapshot").await, 0);
}

#[tokio::test]
async fn a_card_carrying_the_iban_of_its_current_account_is_neither_matched_to_it_nor_stores_it() {
    let b = bank().await;
    store(
        &b,
        Stored {
            external_id: "uid-current",
            name: "Synthetic current account",
            balance: "826.80",
            iban: Some("FR00SYNTHETIC"),
            ..Stored::default()
        },
    )
    .await;
    let mut details = deferred_card();
    details["account_id"] = json!({"iban": "FR00SYNTHETIC"});
    sync(&b, Some("Synthetic Bank"), details, amount_owed()).await;
    assert_eq!(count(&b, "account").await, 2);
    let (account_type, _, _, iban, ..) = row(&b, UID).await;
    assert_eq!(account_type, "CREDIT_CARD");
    // Two active accounts sharing (iban, currency) would break the current account's IBAN fallback.
    assert_eq!(iban, None);
    let (account_type, _, name, iban, balance, _) = row(&b, "uid-current").await;
    assert_eq!(account_type, "CHECKING");
    assert_eq!(name, "Synthetic current account");
    assert_eq!(iban.as_deref(), Some("FR00SYNTHETIC"));
    assert_eq!(balance, amount("826.80"));
}

#[tokio::test]
async fn a_new_card_without_a_readable_balance_starts_at_zero() {
    let b = bank().await;
    sync_card(&b, credit_left()).await;
    let (account_type, _, _, _, balance, _) = row(&b, UID).await;
    assert_eq!(account_type, "CREDIT_CARD");
    assert_eq!(balance, Decimal::ZERO);
    assert_eq!(count(&b, "balance_snapshot").await, 0);
}

#[tokio::test]
async fn a_known_card_nature_is_not_overwritten() {
    let b = bank().await;
    store(
        &b,
        Stored {
            account_type: "CREDIT_CARD",
            name: HOLDER_LABEL,
            card_nature: Some("CREDIT"),
            ..Stored::default()
        },
    )
    .await;
    sync_card(&b, amount_owed()).await;
    let (account_type, nature, ..) = row(&b, UID).await;
    assert_eq!(account_type, "CREDIT_CARD");
    assert_eq!(nature.as_deref(), Some("CREDIT"));
}

fn immediate_card() -> Value {
    json!({"name": HOLDER_LABEL, "details": "immediat_debit", "cash_account_type": "CARD"})
}

fn nothing_owed() -> Value {
    json!([{"name": "Balance", "balance_type": "OTHR", "balance_amount": {"currency": "EUR", "amount": "0.00"}}])
}

fn one_purchase() -> Value {
    json!([{
        "entry_reference": "E1", "transaction_amount": {"amount": "12.34", "currency": "EUR"},
        "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-10",
        "remittance_information": ["CARTE SYNTHETIC SHOP"]
    }])
}

/// (description, manual, budget neutral) of every row of the card, oldest id first.
async fn rows(b: &Bank) -> Vec<(String, bool, bool)> {
    picsou::db::query_as(
        "SELECT t.description, t.is_manual, t.budget_neutral FROM \"transaction\" t \
         JOIN account a ON a.id = t.account_id WHERE a.external_account_id = $1 ORDER BY t.id",
    )
    .bind(UID)
    .fetch_all(&b.app.state.db)
    .await
    .unwrap()
}

/// The amounts of the rows every budget, cashflow and spending query reads for the member in
/// January 2026, oldest first.
async fn budget_rows(b: &Bank) -> Vec<Decimal> {
    let day = |d| NaiveDate::from_ymd_opt(2026, 1, d).unwrap();
    picsou::budget::repo::member_between(&b.app.state.db, b.member_id, day(1), day(31))
        .await
        .unwrap()
        .into_iter()
        .map(|row| row.amount)
        .collect()
}

/// Marks every row stored so far as left out of the budget, as an earlier sync left the card's.
async fn leave_stored_rows_out(b: &Bank) {
    picsou::db::query("UPDATE \"transaction\" SET budget_neutral = true")
        .execute(&b.app.state.db)
        .await
        .unwrap();
}

/// A row of the card, dated `date`, that an earlier sync (or the member) stored.
async fn store_row(b: &Bank, date: &str, description: &str, manual: bool) {
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, \
         created_at, is_manual, budget_neutral) \
         SELECT id, $1, $2, -8.00, 'EUR', now(), $3, false FROM account WHERE external_account_id = $4",
    )
    .bind(date.parse::<NaiveDate>().unwrap())
    .bind(description)
    .bind(manual)
    .bind(UID)
    .execute(&b.app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn an_immediate_debit_cards_purchases_stay_on_the_card_but_leave_the_budget() {
    let b = bank().await;
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        one_purchase(),
        current_account_with(json!([{
            "entry_reference": "C2", "transaction_amount": {"amount": "12.34", "currency": "EUR"},
            "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-10",
            "remittance_information": ["PAIEMENT CB SYNTHETIC SHOP"]
        }])),
    )
    .await;
    let (account_type, nature, ..) = row(&b, UID).await;
    assert_eq!(account_type, "CREDIT_CARD");
    assert_eq!(nature.as_deref(), Some("IMMEDIATE_DEBIT"));
    // The current account carries the same purchase: that line is the one counted.
    assert_eq!(
        rows(&b).await,
        vec![("CARTE SYNTHETIC SHOP".to_owned(), false, true)]
    );
    assert_eq!(budget_rows(&b).await, vec![Decimal::new(-1234, 2)]);
}

#[tokio::test]
async fn rows_stored_before_the_card_was_recognised_leave_the_budget_but_manual_ones_stay() {
    let b = bank().await;
    store(
        &b,
        Stored {
            name: "immediat_debit",
            balance: "0.00",
            ..Stored::default()
        },
    )
    .await;
    store_row(&b, "2026-01-05", "CARTE SYNTHETIC STORED", false).await;
    store_row(&b, "2026-01-05", "Typed by the member", true).await;
    // No new row: the rows already stored catch up all the same.
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        json!([]),
        current_account(),
    )
    .await;
    assert_eq!(
        rows(&b).await,
        vec![
            ("CARTE SYNTHETIC STORED".to_owned(), false, true),
            ("Typed by the member".to_owned(), true, false),
        ]
    );
    assert_eq!(budget_rows(&b).await, vec![Decimal::new(-800, 2)]);
}

#[tokio::test]
async fn a_deferred_debit_cards_purchases_keep_counting() {
    let b = bank().await;
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        deferred_card(),
        amount_owed(),
        one_purchase(),
        current_account(),
    )
    .await;
    // Its current account sees one settlement a month, not each purchase.
    assert_eq!(
        rows(&b).await,
        vec![("CARTE SYNTHETIC SHOP".to_owned(), false, false)]
    );
    assert_eq!(budget_rows(&b).await, vec![Decimal::new(-1234, 2)]);
}

#[tokio::test]
async fn an_immediate_debit_cards_purchases_keep_counting_without_a_current_account_in_the_session()
{
    let b = bank().await;
    // Consent given for the card alone: its rows are the purchases' only trace.
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        one_purchase(),
        None,
    )
    .await;
    assert_eq!(
        rows(&b).await,
        vec![("CARTE SYNTHETIC SHOP".to_owned(), false, false)]
    );
    assert_eq!(budget_rows(&b).await, vec![Decimal::new(-1234, 2)]);
}

#[tokio::test]
async fn an_immediate_debit_cards_purchases_keep_counting_beside_a_current_account_deleted_here() {
    let b = bank().await;
    store(
        &b,
        Stored {
            external_id: CURRENT,
            name: "Synthetic current account",
            balance: "100.00",
            ..Stored::default()
        },
    )
    .await;
    picsou::db::query("UPDATE account SET deleted_at = now()")
        .execute(&b.app.state.db)
        .await
        .unwrap();
    // The bank still lists it, but the sync skips it: its rows count nowhere.
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        one_purchase(),
        current_account(),
    )
    .await;
    assert_eq!(
        rows(&b).await,
        vec![("CARTE SYNTHETIC SHOP".to_owned(), false, false)]
    );
}

/// A euro card is not drawn on a dollar account: standing for it, that account would take the
/// card's purchases out of the budget although it holds no copy of them.
#[tokio::test]
async fn a_current_account_in_another_currency_does_not_stand_for_a_euro_card() {
    let b = bank().await;
    let dollars = Second {
        details: json!({"name": "Synthetic dollar account", "cash_account_type": "CACC", "currency": "USD"}),
        balances: json!([{"name": "Balance", "balance_type": "CLBD", "balance_amount": {"currency": "USD", "amount": "100.00"}}]),
        transactions: ResponseTemplate::new(200).set_body_json(json!({"transactions": [{
            "entry_reference": "D1", "transaction_amount": {"amount": "30.00", "currency": "USD"},
            "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2025-12-31",
            "remittance_information": ["SYNTHETIC USD"]
        }]})),
    };
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        one_purchase(),
        Some(dollars),
    )
    .await;
    // The dollar row is stored, so only its currency keeps the account from standing for the card.
    assert_eq!(count(&b, "\"transaction\"").await, 2);
    assert_eq!(
        rows(&b).await,
        vec![("CARTE SYNTHETIC SHOP".to_owned(), false, false)]
    );
}

#[tokio::test]
async fn a_current_account_without_a_currency_still_stands_for_the_card() {
    let b = bank().await;
    let mut unknown = current_account().unwrap();
    unknown.details["currency"] = json!("XXX");
    unknown.balances[0]["balance_amount"]["currency"] = json!("XXX");
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        one_purchase(),
        Some(unknown),
    )
    .await;
    assert_eq!(
        rows(&b).await,
        vec![("CARTE SYNTHETIC SHOP".to_owned(), false, true)]
    );
}

#[tokio::test]
async fn an_immediate_debit_cards_purchases_keep_counting_when_the_bank_refuses_the_current_accounts_rows()
 {
    let b = bank().await;
    let mut refused = current_account().unwrap();
    refused.transactions = ResponseTemplate::new(500);
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        one_purchase(),
        Some(refused),
    )
    .await;
    assert_eq!(
        rows(&b).await,
        vec![("CARTE SYNTHETIC SHOP".to_owned(), false, false)]
    );
}

#[tokio::test]
async fn an_immediate_debit_cards_purchases_count_again_once_its_current_account_is_deleted_here() {
    let b = bank().await;
    store(
        &b,
        Stored {
            name: "immediat_debit",
            balance: "0.00",
            ..Stored::default()
        },
    )
    .await;
    store_row(&b, "2026-01-05", "CARTE SYNTHETIC STORED", false).await;
    store(
        &b,
        Stored {
            external_id: CURRENT,
            name: "Synthetic current account",
            balance: "100.00",
            ..Stored::default()
        },
    )
    .await;
    // An earlier sync left the card's row out, then the member deleted the current account:
    // its copy left the budget with it.
    leave_stored_rows_out(&b).await;
    picsou::db::query("UPDATE account SET deleted_at = now() WHERE external_account_id = $1")
        .bind(CURRENT)
        .execute(&b.app.state.db)
        .await
        .unwrap();
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        json!([]),
        current_account(),
    )
    .await;
    assert_eq!(
        rows(&b).await,
        vec![("CARTE SYNTHETIC STORED".to_owned(), false, false)]
    );
    assert_eq!(budget_rows(&b).await, vec![Decimal::new(-800, 2)]);
}

#[tokio::test]
async fn a_current_account_whose_rows_the_bank_refuses_still_stands_for_the_card_by_its_stored_rows()
 {
    let b = bank().await;
    store(
        &b,
        Stored {
            name: "immediat_debit",
            balance: "0.00",
            ..Stored::default()
        },
    )
    .await;
    store_row(&b, "2026-01-05", "CARTE SYNTHETIC STORED", false).await;
    leave_stored_rows_out(&b).await;
    store(
        &b,
        Stored {
            external_id: CURRENT,
            name: "Synthetic current account",
            balance: "100.00",
            ..Stored::default()
        },
    )
    .await;
    // An earlier sync read its history from 2025-12-31.
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, \
         created_at, is_manual, budget_neutral) \
         SELECT id, $1, 'PRLV SYNTHETIC', -30.00, 'EUR', now(), false, false \
         FROM account WHERE external_account_id = $2",
    )
    .bind(NaiveDate::from_ymd_opt(2025, 12, 31).unwrap())
    .bind(CURRENT)
    .execute(&b.app.state.db)
    .await
    .unwrap();
    let mut refused = current_account().unwrap();
    refused.transactions = ResponseTemplate::new(500);
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        one_purchase(),
        Some(refused),
    )
    .await;
    // The stored row stays out, and the new one leaves too: its copy comes with the next read.
    assert_eq!(
        rows(&b).await,
        vec![
            ("CARTE SYNTHETIC STORED".to_owned(), false, true),
            ("CARTE SYNTHETIC SHOP".to_owned(), false, true),
        ]
    );
}

#[tokio::test]
async fn another_card_still_stored_as_a_current_account_does_not_stand_for_one() {
    let b = bank().await;
    // Credit left stored as cash: it stays Checking until a readable balance comes.
    store(
        &b,
        Stored {
            external_id: CURRENT,
            balance: "2000.00",
            ..Stored::default()
        },
    )
    .await;
    let other_card = Second {
        details: deferred_card(),
        balances: credit_left(),
        transactions: ResponseTemplate::new(200).set_body_json(json!({"transactions": []})),
    };
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        one_purchase(),
        Some(other_card),
    )
    .await;
    assert_eq!(row(&b, CURRENT).await.0, "CHECKING");
    assert_eq!(
        rows(&b).await,
        vec![("CARTE SYNTHETIC SHOP".to_owned(), false, false)]
    );
}

#[tokio::test]
async fn card_rows_older_than_the_current_accounts_history_keep_counting() {
    let b = bank().await;
    store(
        &b,
        Stored {
            name: "immediat_debit",
            balance: "0.00",
            ..Stored::default()
        },
    )
    .await;
    // The card was synced alone before; its current account's history starts on 2025-12-31.
    store_row(&b, "2025-06-01", "CARTE SYNTHETIC OLD", false).await;
    store_row(&b, "2026-01-05", "CARTE SYNTHETIC RECENT", false).await;
    sync_listing(
        &b,
        Some("Synthetic Bank"),
        immediate_card(),
        nothing_owed(),
        json!([]),
        current_account(),
    )
    .await;
    assert_eq!(
        rows(&b).await,
        vec![
            ("CARTE SYNTHETIC OLD".to_owned(), false, false),
            ("CARTE SYNTHETIC RECENT".to_owned(), false, true),
        ]
    );
}
