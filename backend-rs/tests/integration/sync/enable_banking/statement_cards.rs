//! Deferred-debit cards published statement by statement (La Banque Postale through Enable
//! Banking): one CARD resource per monthly statement, `details` ending with the debit date, the
//! same identification hash for every statement of one card. They fold into one card account.
//! Synthetic data only; the TestApp clock is fixed at 2026-01-15.

use picsou::ledger::sidecar::SyncStatus;
use picsou::sync::enable_banking::requisitions::RequisitionStatus;
use picsou::sync::enable_banking::resync_all_reporting;
use reqwest::StatusCode;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use super::support::{Bank, bank, empty_catalog, requisition};

const SESSION: &str = "sess-statements";
const CURRENT: &str = "uid-current";
/// Card A: December statement (already debited on 2025-12-31) and January one (still to come).
const A_DEC: &str = "uid-a-dec";
const A_JAN: &str = "uid-a-jan";
/// Card B: one December statement, settled.
const B_DEC: &str = "uid-b-dec";
const PRODUCT_A: &str = "CARTE VISA SYNTHETIC DEBIT DIFF";
const PRODUCT_B: &str = "CARTE VISA SYNTHETIC 1ER DEBIT DIFFERE";

fn statement(product: &str, hash: &str, debit_date: &str) -> Value {
    json!({
        "account_id": {"iban": null, "other": {"identification": "SYNTHETIC", "scheme_name": "CPAN"}},
        "name": "SYNTHETIC HOLDER", "details": format!("HOLDER/SYNTHETIC.MR-{debit_date}T00:00:00"),
        "usage": "PRIV", "cash_account_type": "CARD", "product": product, "currency": "EUR",
        "identification_hash": hash
    })
}

fn owed(amount: &str) -> Value {
    json!([{"name": "L'encours de votre carte", "balance_type": "OTHR",
            "balance_amount": {"currency": "EUR", "amount": amount}}])
}

fn debit(reference: &str, amount: &str, date: &str, label: &str) -> Value {
    json!({"entry_reference": reference, "transaction_amount": {"amount": amount, "currency": "EUR"},
           "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": date,
           "remittance_information": [label]})
}

/// Replaces every `currency` string in a resource tree.
fn in_currency(value: &mut Value, currency: &str) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(found)) = map.get_mut("currency") {
                *found = currency.to_owned();
            }
            for value in map.values_mut() {
                in_currency(value, currency);
            }
        }
        Value::Array(items) => {
            for item in items {
                in_currency(item, currency);
            }
        }
        _ => {}
    }
}

/// Mounts the session and syncs it once.
async fn sync(b: &Bank) {
    sync_with(b, |_| {}).await;
}

type Resource = (&'static str, Value, Value, Vec<Value>);

/// Mounts the session, after `change` adjusted its resources, and syncs it once.
async fn sync_with(b: &Bank, change: impl FnOnce(&mut Vec<Resource>)) {
    sync_failing(b, change, &[]).await;
}

/// As `sync_with`, the transactions of the `failing` uids answering an error.
async fn sync_failing(b: &Bank, change: impl FnOnce(&mut Vec<Resource>), failing: &[&str]) {
    mount(b, change, failing).await;
    let result = resync_all_reporting(&b.app.state, b.member_id).await;
    assert_eq!(result.status, SyncStatus::Synced, "{result:?}");
}

/// Mounts the session, after `change` adjusted its resources, the transactions of the `failing`
/// uids answering an error.
async fn mount(b: &Bank, change: impl FnOnce(&mut Vec<Resource>), failing: &[&str]) {
    let mut accounts: Vec<Resource> = vec![
        (
            CURRENT,
            json!({"account_id": {"iban": "FR00SYNTHETICCURRENT"}, "name": "SYNTHETIC HOLDER",
                   "details": "MR SYNTHETIC", "cash_account_type": "CACC", "currency": "EUR"}),
            json!([{"name": "Avoir disponible", "balance_type": "XPCD",
                    "balance_amount": {"currency": "EUR", "amount": "1000.00"}}]),
            vec![debit(
                "C1",
                "-120.00",
                "2025-12-31",
                "DEBIT CARTE BANCAIRE DIFFERE",
            )],
        ),
        (
            A_DEC,
            statement(PRODUCT_A, "hash-card-a", "2025-12-31"),
            owed("-120.00"),
            vec![
                debit("A1", "-70.00", "2025-12-31", "ACHAT CB SYNTHETIC SHOP"),
                debit("A2", "-50.00", "2025-12-31", "ACHAT CB SYNTHETIC CAFE"),
            ],
        ),
        (
            A_JAN,
            statement(PRODUCT_A, "hash-card-a", "2026-01-31"),
            owed("-80.00"),
            vec![debit(
                "A3",
                "-80.00",
                "2026-01-10",
                "ACHAT CB SYNTHETIC MARKET",
            )],
        ),
        (
            B_DEC,
            statement(PRODUCT_B, "hash-card-b", "2025-12-31"),
            owed("-50.00"),
            vec![debit(
                "B1",
                "-50.00",
                "2025-12-31",
                "ACHAT CB SYNTHETIC BOOKS",
            )],
        ),
    ];
    change(&mut accounts);
    let uids: Vec<&str> = accounts.iter().map(|(uid, ..)| *uid).collect();
    let session =
        json!({"accounts": uids, "aspsp": {"name": "Synthetic Postal Bank", "country": "FR"}});
    let mut routes = vec![(format!("/sessions/{SESSION}"), session)];
    for (uid, details, balances, transactions) in accounts {
        routes.push((format!("/accounts/{uid}/details"), details));
        routes.push((
            format!("/accounts/{uid}/balances"),
            json!({ "balances": balances }),
        ));
        routes.push((
            format!("/accounts/{uid}/transactions"),
            json!({ "transactions": transactions }),
        ));
    }
    b.server.reset().await;
    for uid in failing {
        Mock::given(method("GET"))
            .and(path(format!("/accounts/{uid}/transactions")))
            .respond_with(ResponseTemplate::new(500).set_body_string("{}"))
            .with_priority(1)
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
    empty_catalog(&b.server).await;
}

async fn linked(b: &Bank) -> i64 {
    requisition(
        &b.app,
        b.member_id,
        SESSION,
        "Synthetic Postal Bank::FR::personal",
        RequisitionStatus::Linked,
        None,
    )
    .await
}

/// An account an earlier release stored for one statement: a current account named "Account".
async fn stored_statement(b: &Bank, uid: &str, balance: &str, requisition_id: i64) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, is_manual, \
         color, external_account_id, requisition_id, created_at, updated_at) \
         VALUES ($1, 'Account', 'CHECKING', 'Synthetic Postal Bank', 'EUR', $2, false, '#123456', $3, $4, \
         now(), now()) RETURNING id",
    )
    .bind(b.member_id)
    .bind(balance.parse::<Decimal>().unwrap())
    .bind(uid)
    .bind(requisition_id)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap()
}

/// A synced operation already stored on an account.
async fn stored_operation(b: &Bank, account_id: i64, external_id: &str, amount: &str) {
    picsou::db::query(
        "INSERT INTO transaction (account_id, date, description, amount, native_currency, is_manual, \
         external_transaction_id, created_at) VALUES ($1, '2025-12-31', 'ACHAT CB SYNTHETIC SHOP', $2, 'EUR', false, $3, now())",
    )
    .bind(account_id)
    .bind(amount.parse::<Decimal>().unwrap())
    .bind(external_id)
    .execute(&b.app.state.db)
    .await
    .unwrap();
}

/// id, type, card nature, name, balance, payment due amount and date of the live account holding
/// `uid`.
type Card = (
    i64,
    String,
    Option<String>,
    String,
    Decimal,
    Option<Decimal>,
    Option<String>,
);

async fn card(b: &Bank, uid: &str) -> Card {
    picsou::db::query_as(
        "SELECT id, type::text, card_nature, name, current_balance, payment_due_amount, \
         payment_due_date::text FROM account WHERE external_account_id = $1 AND deleted_at IS NULL",
    )
    .bind(uid)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap()
}

async fn live_accounts(b: &Bank) -> i64 {
    picsou::db::query_scalar("SELECT count(*) FROM account WHERE deleted_at IS NULL")
        .fetch_one(&b.app.state.db)
        .await
        .unwrap()
}

async fn operations(b: &Bank, account_id: i64) -> Vec<String> {
    picsou::db::query_scalar(
        "SELECT external_transaction_id FROM transaction WHERE account_id = $1 ORDER BY 1",
    )
    .bind(account_id)
    .fetch_all(&b.app.state.db)
    .await
    .unwrap()
}

async fn settlement_category(b: &Bank) -> Option<String> {
    let mut categories = categories(b, "C1").await;
    assert_eq!(categories.len(), 1);
    categories.remove(0)
}

/// The category of each current-account operation with the bank reference `reference`.
async fn categories(b: &Bank, reference: &str) -> Vec<Option<String>> {
    picsou::db::query_scalar(
        "SELECT c.slug FROM transaction t JOIN account a ON a.id = t.account_id \
         LEFT JOIN category c ON c.id = t.category_id \
         WHERE a.external_account_id = $1 AND t.external_transaction_id = $2 ORDER BY t.date",
    )
    .bind(CURRENT)
    .bind(reference)
    .fetch_all(&b.app.state.db)
    .await
    .unwrap()
}

/// A peer loan to a synthetic counterparty, lent through `lent_with` and its cash on `linked`.
async fn peer_loan(b: &Bank, linked: Option<i64>, lent_with: Option<i64>) -> i64 {
    let db = &b.app.state.db;
    let account: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         created_at, updated_at) VALUES ($1, 'Lent', 'PEER_LOAN', 'EUR', 70, true, '#000000', now(), now()) \
         RETURNING id",
    )
    .bind(b.member_id)
    .fetch_one(db)
    .await
    .unwrap();
    let counterparty: i64 = picsou::db::query_scalar(
        "INSERT INTO peer_counterparty (member_id, name) VALUES ($1, 'Synthetic friend') RETURNING id",
    )
    .bind(b.member_id)
    .fetch_one(db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO peer_loan_terms (account_id, counterparty_id, principal, lent_at, \
         linked_account_id, lending_transaction_id) VALUES ($1, $2, 70, '2025-12-01', $3, $4)",
    )
    .bind(account)
    .bind(counterparty)
    .bind(linked)
    .bind(lent_with)
    .execute(db)
    .await
    .unwrap();
    account
}

async fn peer_loan_link(b: &Bank, loan: i64) -> Option<i64> {
    picsou::db::query_scalar("SELECT linked_account_id FROM peer_loan_terms WHERE account_id = $1")
        .bind(loan)
        .fetch_one(&b.app.state.db)
        .await
        .unwrap()
}

async fn operation_id(b: &Bank, account_id: i64, reference: &str) -> i64 {
    picsou::db::query_scalar(
        "SELECT id FROM transaction WHERE account_id = $1 AND external_transaction_id = $2",
    )
    .bind(account_id)
    .bind(reference)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap()
}

async fn all_operations(b: &Bank) -> i64 {
    picsou::db::query_scalar("SELECT count(*) FROM transaction")
        .fetch_one(&b.app.state.db)
        .await
        .unwrap()
}

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

#[tokio::test]
async fn the_statements_of_one_card_become_one_card_owing_only_what_is_still_to_be_debited() {
    let b = bank().await;
    linked(&b).await;
    sync(&b).await;

    // One current account and one account per card, not one per statement.
    assert_eq!(live_accounts(&b).await, 3);
    let (a, kind, nature, name, balance, due, due_date) = card(&b, A_JAN).await;
    assert_eq!(kind, "CREDIT_CARD");
    assert_eq!(nature.as_deref(), Some("DEFERRED_DEBIT"));
    assert_eq!(name, PRODUCT_A);
    // December was debited on the 31st; January is still to come.
    assert_eq!(balance, d("-80.00"));
    assert_eq!(due, Some(d("80.00")));
    assert_eq!(due_date.as_deref(), Some("2026-01-31"));
    assert_eq!(operations(&b, a).await, ["A1", "A2", "A3"]);

    let (b_id, _, _, name, balance, due, due_date) = card(&b, B_DEC).await;
    assert_eq!(name, PRODUCT_B);
    // A settled statement owes nothing; the last one stays readable as the payment due.
    assert_eq!(balance, Decimal::ZERO);
    assert_eq!(due, Some(d("50.00")));
    assert_eq!(due_date.as_deref(), Some("2025-12-31"));
    assert_eq!(operations(&b, b_id).await, ["B1"]);

    // The December debit of card A on the current account is the card being paid, not spending.
    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
}

#[tokio::test]
async fn a_statement_card_in_another_currency_tags_its_debit_in_that_currency() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        for (_, details, balances, transactions) in accounts.iter_mut() {
            in_currency(details, "PLN");
            in_currency(balances, "PLN");
            for transaction in transactions.iter_mut() {
                in_currency(transaction, "PLN");
            }
        }
    })
    .await;

    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
}

#[tokio::test]
async fn a_card_in_another_currency_does_not_settle_a_same_amount_debit_in_euros() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        for (uid, details, balances, transactions) in accounts.iter_mut() {
            if *uid == CURRENT {
                continue;
            }
            in_currency(details, "PLN");
            in_currency(balances, "PLN");
            for transaction in transactions.iter_mut() {
                in_currency(transaction, "PLN");
            }
        }
    })
    .await;

    // Card A's December statement is -120.00 PLN; the current account's -120.00 is EUR.
    assert_eq!(settlement_category(&b).await, None);
    // The card's rows are imported in their own currency; only the debit match is refused.
    let (card_id, ..) = card(&b, A_JAN).await;
    assert_eq!(operations(&b, card_id).await, ["A1", "A2", "A3"]);
}

#[tokio::test]
async fn a_folded_statement_account_keeps_the_currency_the_fold_saves() {
    let b = bank().await;
    linked(&b).await;
    // Card B, stored in PLN by the first sync.
    sync_with(&b, |accounts| {
        for (uid, details, balances, transactions) in accounts.iter_mut() {
            if *uid != B_DEC {
                continue;
            }
            in_currency(details, "PLN");
            in_currency(balances, "PLN");
            for transaction in transactions.iter_mut() {
                in_currency(transaction, "PLN");
            }
        }
    })
    .await;
    // The bank now sends no currency for card B and only credit left: the fold still debits
    // nothing, so it saves a zero balance in the EUR default. The operation the statement lists
    // without a currency must follow that, not stay PLN.
    sync_with(&b, |accounts| {
        for (uid, details, balances, transactions) in accounts.iter_mut() {
            if *uid != B_DEC {
                continue;
            }
            details.as_object_mut().unwrap().remove("currency");
            *balances = json!([{"name": "Credit disponible", "balance_type": "ITAV",
                                "balance_amount": {"currency": "EUR", "amount": "2000.00"}}]);
            transactions.clear();
            transactions.push(json!({
                "entry_reference": "B2",
                "transaction_amount": {"amount": "-20.00"},
                "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2025-12-31",
                "remittance_information": ["ACHAT CB SYNTHETIC"]
            }));
        }
    })
    .await;

    let (card_id, ..) = card(&b, B_DEC).await;
    let currency: String = picsou::db::query_scalar("SELECT currency FROM account WHERE id = $1")
        .bind(card_id)
        .fetch_one(&b.app.state.db)
        .await
        .unwrap();
    assert_eq!(currency, "EUR");
    let row_currency: Option<String> = picsou::db::query_scalar(
        "SELECT native_currency FROM transaction \
         WHERE account_id = $1 AND external_transaction_id = 'B2'",
    )
    .bind(card_id)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(row_currency.as_deref(), Some("EUR"));
}

#[tokio::test]
async fn a_pending_statement_without_a_currency_follows_the_folded_account() {
    let b = bank().await;
    linked(&b).await;
    // Card B is stored in EUR with its settled December statement.
    sync(&b).await;
    // Two pending statements: the latest in PLN with a readable balance, an older one with none.
    // The fold cannot sum what is still owed, so it leaves the stored card and its currency as
    // they are: the currency-less operations must not be re-denominated in the latest one's PLN.
    sync_with(&b, |accounts| {
        let mut january = statement(PRODUCT_B, "hash-card-b", "2026-01-31");
        in_currency(&mut january, "PLN");
        let mut owed_pln = owed("-80.00");
        in_currency(&mut owed_pln, "PLN");
        accounts.push((
            "uid-b-jan",
            january,
            owed_pln,
            vec![json!({
                "entry_reference": "B3",
                "transaction_amount": {"amount": "-80.00"},
                "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-20",
                "remittance_information": ["ACHAT CB SYNTHETIC"]
            })],
        ));
        let mut earlier = statement(PRODUCT_B, "hash-card-b", "2026-01-20");
        earlier.as_object_mut().unwrap().remove("currency");
        accounts.push((
            "uid-b-earlier",
            earlier,
            json!([{"name": "Credit disponible", "balance_type": "ITAV",
                    "balance_amount": {"currency": "EUR", "amount": "2000.00"}}]),
            vec![json!({
                "entry_reference": "B4",
                "transaction_amount": {"amount": "-10.00"},
                "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-18",
                "remittance_information": ["ACHAT CB SYNTHETIC"]
            })],
        ));
    })
    .await;

    let (card_id, ..) = card(&b, "uid-b-jan").await;
    let currency: String = picsou::db::query_scalar("SELECT currency FROM account WHERE id = $1")
        .bind(card_id)
        .fetch_one(&b.app.state.db)
        .await
        .unwrap();
    assert_eq!(currency, "EUR");
    let rows: Vec<String> = picsou::db::query_scalar(
        "SELECT native_currency FROM transaction WHERE account_id = $1 \
         AND external_transaction_id IN ('B3', 'B4') ORDER BY external_transaction_id",
    )
    .bind(card_id)
    .fetch_all(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, ["EUR", "EUR"]);
    // The PLN statement is not shown as the EUR card's due.
    let due_amount: Option<Decimal> =
        picsou::db::query_scalar("SELECT payment_due_amount FROM account WHERE id = $1")
            .bind(card_id)
            .fetch_one(&b.app.state.db)
            .await
            .unwrap();
    assert_eq!(due_amount, Some(d("50.00")));
}

#[tokio::test]
async fn statement_accounts_an_earlier_release_stored_are_merged_into_the_oldest() {
    let b = bank().await;
    let req = linked(&b).await;
    let first = stored_statement(&b, A_DEC, "-120.00", req).await;
    stored_operation(&b, first, "A1", "-70.00").await;
    let second = stored_statement(&b, A_JAN, "-80.00", req).await;
    // The same operation stored on both: kept once.
    stored_operation(&b, second, "A1", "-70.00").await;
    stored_operation(&b, second, "A9", "-5.00").await;

    sync(&b).await;

    let (a, kind, _, name, balance, ..) = card(&b, A_JAN).await;
    assert_eq!(a, first, "the oldest account keeps the member's settings");
    assert_eq!(kind, "CREDIT_CARD");
    assert_eq!(name, PRODUCT_A);
    assert_eq!(balance, d("-80.00"));
    assert_eq!(operations(&b, a).await, ["A1", "A2", "A3", "A9"]);
    assert_eq!(live_accounts(&b).await, 3);
    // The merged account is gone without reading as a card the member deleted.
    let removed: (Option<String>, bool) = picsou::db::query_as(
        "SELECT external_account_id, deleted_at IS NOT NULL FROM account WHERE id = $1",
    )
    .bind(second)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(removed, (None, true));
}

#[tokio::test]
async fn a_second_sync_changes_nothing() {
    let b = bank().await;
    linked(&b).await;
    sync(&b).await;
    let before = (
        card(&b, A_JAN).await,
        card(&b, B_DEC).await,
        live_accounts(&b).await,
    );
    let operations_before = all_operations(&b).await;

    sync(&b).await;

    assert_eq!(
        (
            card(&b, A_JAN).await,
            card(&b, B_DEC).await,
            live_accounts(&b).await
        ),
        before
    );
    assert_eq!(all_operations(&b).await, operations_before);
}

#[tokio::test]
async fn a_card_the_member_deleted_is_not_brought_back_by_its_next_statement() {
    let b = bank().await;
    let req = linked(&b).await;
    let deleted = stored_statement(&b, A_DEC, "-120.00", req).await;
    // Deleted after this fold made it a card (it set the deferred-debit nature).
    picsou::db::query(
        "UPDATE account SET deleted_at = now(), type = 'CREDIT_CARD', card_nature = 'DEFERRED_DEBIT' \
         WHERE id = $1",
    )
        .bind(deleted)
        .execute(&b.app.state.db)
        .await
        .unwrap();

    sync(&b).await;

    let card_a: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM account WHERE deleted_at IS NULL AND name = $1",
    )
    .bind(PRODUCT_A)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(card_a, 0);
    // The other card and the current account still sync.
    assert_eq!(live_accounts(&b).await, 2);
}

#[tokio::test]
async fn a_name_the_member_typed_is_kept() {
    let b = bank().await;
    let req = linked(&b).await;
    let id = stored_statement(&b, A_DEC, "-120.00", req).await;
    picsou::db::query("UPDATE account SET name = 'Ma Visa' WHERE id = $1")
        .bind(id)
        .execute(&b.app.state.db)
        .await
        .unwrap();

    sync(&b).await;

    let (_, _, _, name, ..) = card(&b, A_JAN).await;
    assert_eq!(name, "Ma Visa");
}

#[tokio::test]
async fn a_statement_account_an_earlier_release_made_and_the_member_deleted_does_not_hide_the_card()
{
    let b = bank().await;
    let req = linked(&b).await;
    // One account per statement before this fold; the member deleted the December one.
    let old = stored_statement(&b, A_DEC, "-120.00", req).await;
    picsou::db::query("UPDATE account SET deleted_at = now() WHERE id = $1")
        .bind(old)
        .execute(&b.app.state.db)
        .await
        .unwrap();

    sync(&b).await;

    let (_, _, _, name, balance, ..) = card(&b, A_JAN).await;
    assert_eq!(name, PRODUCT_A);
    assert_eq!(balance, d("-80.00"));
}

#[tokio::test]
async fn a_card_taken_over_by_hand_is_left_alone() {
    let b = bank().await;
    let req = linked(&b).await;
    let manual = stored_statement(&b, A_DEC, "-120.00", req).await;
    picsou::db::query("UPDATE account SET is_manual = true WHERE id = $1")
        .bind(manual)
        .execute(&b.app.state.db)
        .await
        .unwrap();

    sync(&b).await;

    let kept: (Option<String>, String, Decimal, Option<Decimal>) = picsou::db::query_as(
        "SELECT external_account_id, name, current_balance, payment_due_amount FROM account WHERE id = $1",
    )
    .bind(manual)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        kept,
        (
            Some(A_DEC.to_owned()),
            "Account".to_owned(),
            d("-120.00"),
            None
        )
    );
    // No second account for the same card next to the one the member manages.
    let card_a: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM account WHERE deleted_at IS NULL AND external_account_id = $1",
    )
    .bind(A_JAN)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(card_a, 0);
}

#[tokio::test]
async fn a_settlement_booked_a_day_after_the_debit_date_is_tagged() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        accounts[0].3 = vec![debit(
            "C1",
            "-120.00",
            "2026-01-02",
            "DEBIT CARTE BANCAIRE DIFFERE",
        )];
    })
    .await;

    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
}

#[tokio::test]
async fn an_operation_two_statements_list_is_kept_once() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        // The January statement also lists December's A2.
        accounts[2].3.push(debit(
            "A2",
            "-50.00",
            "2025-12-31",
            "ACHAT CB SYNTHETIC CAFE",
        ));
    })
    .await;

    let (a, ..) = card(&b, A_JAN).await;
    assert_eq!(operations(&b, a).await, ["A1", "A2", "A3"]);
}

#[tokio::test]
async fn merging_keeps_distinct_operations_that_share_a_reused_reference() {
    let b = bank().await;
    let req = linked(&b).await;
    let first = stored_statement(&b, A_DEC, "-120.00", req).await;
    stored_operation(&b, first, "R", "-10.00").await;
    let second = stored_statement(&b, A_JAN, "-80.00", req).await;
    // Same reference, another operation (another day and label).
    picsou::db::query(
        "INSERT INTO transaction (account_id, date, description, amount, native_currency, is_manual, \
         external_transaction_id, created_at) VALUES ($1, '2026-01-07', 'ACHAT CB OTHER', -55, 'EUR', false, 'R', now())",
    )
    .bind(second)
    .execute(&b.app.state.db)
    .await
    .unwrap();

    sync(&b).await;

    let (a, ..) = card(&b, A_JAN).await;
    assert_eq!(operations(&b, a).await, ["A1", "A2", "A3", "R", "R"]);
}

#[tokio::test]
async fn a_deleted_latest_statement_wins_over_an_older_one_still_live() {
    let b = bank().await;
    let req = linked(&b).await;
    stored_statement(&b, A_DEC, "-120.00", req).await;
    let latest = stored_statement(&b, A_JAN, "-80.00", req).await;
    picsou::db::query("UPDATE account SET deleted_at = now() WHERE id = $1")
        .bind(latest)
        .execute(&b.app.state.db)
        .await
        .unwrap();

    sync(&b).await;

    // The December account is not given January's uid, which would undo the deletion.
    let resurrected: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM account WHERE deleted_at IS NULL AND external_account_id = $1",
    )
    .bind(A_JAN)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(resurrected, 0);
}

#[tokio::test]
async fn merging_keeps_operations_with_the_same_reference_date_and_label_but_another_amount() {
    let b = bank().await;
    let req = linked(&b).await;
    let first = stored_statement(&b, A_DEC, "-120.00", req).await;
    stored_operation(&b, first, "R", "-10.00").await;
    let second = stored_statement(&b, A_JAN, "-80.00", req).await;
    stored_operation(&b, second, "R", "-55.00").await;

    sync(&b).await;

    let (a, ..) = card(&b, A_JAN).await;
    assert_eq!(operations(&b, a).await, ["A1", "A2", "A3", "R", "R"]);
}

#[tokio::test]
async fn merging_keeps_a_category_the_member_set_on_the_copy_that_goes() {
    let b = bank().await;
    let req = linked(&b).await;
    let first = stored_statement(&b, A_DEC, "-120.00", req).await;
    stored_operation(&b, first, "R", "-10.00").await;
    let second = stored_statement(&b, A_JAN, "-80.00", req).await;
    stored_operation(&b, second, "R", "-10.00").await;
    let category: i64 = picsou::db::query_scalar(
        "INSERT INTO category (member_id, name, kind) VALUES ($1, 'Synthetic leisure', 'EXPENSE') \
         RETURNING id",
    )
    .bind(b.member_id)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "UPDATE transaction SET category_id = $2, category_manual = true WHERE account_id = $1",
    )
    .bind(second)
    .bind(category)
    .execute(&b.app.state.db)
    .await
    .unwrap();

    sync(&b).await;

    let kept: Vec<(Option<i64>, bool)> = picsou::db::query_as(
        "SELECT category_id, category_manual FROM transaction \
         WHERE account_id = $1 AND external_transaction_id = 'R'",
    )
    .bind(first)
    .fetch_all(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(kept, [(Some(category), true)]);
}

#[tokio::test]
async fn merging_moves_a_debt_link_to_the_card() {
    let b = bank().await;
    let req = linked(&b).await;
    let first = stored_statement(&b, A_DEC, "-120.00", req).await;
    let second = stored_statement(&b, A_JAN, "-80.00", req).await;
    let loan: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         created_at, updated_at) VALUES ($1, 'Loan', 'LOAN', 'EUR', -1000, true, '#000000', now(), now()) \
         RETURNING id",
    )
    .bind(b.member_id)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO debt (account_id, borrowed_amount, member_id, linked_account_id) \
         VALUES ($1, 1000, $2, $3)",
    )
    .bind(loan)
    .bind(b.member_id)
    .bind(second)
    .execute(&b.app.state.db)
    .await
    .unwrap();

    sync(&b).await;

    let linked: Option<i64> =
        picsou::db::query_scalar("SELECT linked_account_id FROM debt WHERE account_id = $1")
            .bind(loan)
            .fetch_one(&b.app.state.db)
            .await
            .unwrap();
    assert_eq!(linked, Some(first));
}

#[tokio::test]
async fn a_settlement_overrides_an_automatic_rule_but_keeps_a_members_choice() {
    let b = bank().await;
    linked(&b).await;
    let category = super::super::rule(&b.app, b.member_id, "KEYWORD", "carte").await;
    // The statement is missing on the first pass, so the member rule applies for now.
    sync_failing(&b, |_| {}, &[A_DEC]).await;
    assert_eq!(settlement_category(&b).await.as_deref(), Some("courses"));
    sync(&b).await;
    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );

    picsou::db::query(
        "UPDATE transaction SET category_id = $1, category_manual = true WHERE external_transaction_id = 'C1'",
    )
    .bind(category)
    .execute(&b.app.state.db)
    .await
    .unwrap();
    sync(&b).await;
    assert_eq!(settlement_category(&b).await.as_deref(), Some("courses"));
}

#[tokio::test]
async fn a_settlement_waits_until_the_statements_purchases_are_imported() {
    let b = bank().await;
    linked(&b).await;
    // December's purchases cannot be fetched this sync: its debit stays an expense for now.
    sync_failing(&b, |_| {}, &[A_DEC]).await;
    assert_eq!(settlement_category(&b).await, None);

    // Once they are, the debit is the card being paid.
    sync(&b).await;
    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
}

#[tokio::test]
async fn a_currency_the_older_statement_reports_survives_the_collapse() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        // January lists a purchase the bank sends without a currency; December lists the same one
        // in USD. The operation is one, and keeps the denomination the bank gave it.
        accounts[2].3.push(json!({
            "entry_reference": "A9",
            "transaction_amount": {"amount": "-40.00"},
            "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-05",
            "remittance_information": ["ACHAT CB SYNTHETIC TRAVEL"]
        }));
        let mut usd = debit("A9", "-40.00", "2026-01-05", "ACHAT CB SYNTHETIC TRAVEL");
        usd["transaction_amount"]["currency"] = json!("USD");
        accounts[1].3.push(usd);
    })
    .await;

    let (a, ..) = card(&b, A_JAN).await;
    let rows: Vec<String> = picsou::db::query_scalar(
        "SELECT native_currency FROM transaction WHERE account_id = $1 \
         AND external_transaction_id = 'A9'",
    )
    .bind(a)
    .fetch_all(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, ["USD"]);
}

#[tokio::test]
async fn a_reported_currency_matches_a_currency_less_copy_in_an_older_statement() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        // January reports USD for a purchase; December lists the same one without a currency.
        // The older copy matches the reported currency instead of adding a second EUR row.
        let mut usd = debit("A9", "-40.00", "2026-01-05", "ACHAT CB SYNTHETIC TRAVEL");
        usd["transaction_amount"]["currency"] = json!("USD");
        accounts[2].3.push(usd);
        accounts[1].3.push(json!({
            "entry_reference": "A9",
            "transaction_amount": {"amount": "-40.00"},
            "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-05",
            "remittance_information": ["ACHAT CB SYNTHETIC TRAVEL"]
        }));
    })
    .await;

    let (a, ..) = card(&b, A_JAN).await;
    let rows: Vec<String> = picsou::db::query_scalar(
        "SELECT native_currency FROM transaction WHERE account_id = $1 \
         AND external_transaction_id = 'A9'",
    )
    .bind(a)
    .fetch_all(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, ["USD"]);
}

#[tokio::test]
async fn the_same_currency_in_another_case_collapses_to_one_row() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        // January reports the currency in lower case and December in upper case: the bank means
        // the same currency, so the copy is collapsed and keeps the latest statement's spelling.
        accounts[2].3.push(json!({
            "entry_reference": "A9",
            "transaction_amount": {"amount": "-40.00", "currency": "usd"},
            "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-05",
            "remittance_information": ["ACHAT CB SYNTHETIC TRAVEL"]
        }));
        let mut usd = debit("A9", "-40.00", "2026-01-05", "ACHAT CB SYNTHETIC TRAVEL");
        usd["transaction_amount"]["currency"] = json!("USD");
        accounts[1].3.push(usd);
    })
    .await;

    let (a, ..) = card(&b, A_JAN).await;
    let rows: Vec<String> = picsou::db::query_scalar(
        "SELECT native_currency FROM transaction WHERE account_id = $1 \
         AND external_transaction_id = 'A9'",
    )
    .bind(a)
    .fetch_all(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, ["USD"]);
}

#[tokio::test]
async fn two_currency_less_copies_take_the_folded_account_currency() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        // January is a PLN statement, December a EUR one: both list the same purchase without a
        // currency. The latest copy stays currency-less and takes the folded PLN account's
        // currency, not December's inferred EUR.
        in_currency(&mut accounts[2].1, "PLN");
        in_currency(&mut accounts[2].2, "PLN");
        accounts[2].3 = vec![json!({
            "entry_reference": "A9",
            "transaction_amount": {"amount": "-40.00"},
            "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-05",
            "remittance_information": ["ACHAT CB SYNTHETIC TRAVEL"]
        })];
        accounts[1].3.push(json!({
            "entry_reference": "A9",
            "transaction_amount": {"amount": "-40.00"},
            "credit_debit_indicator": "DBIT", "status": "BOOK", "booking_date": "2026-01-05",
            "remittance_information": ["ACHAT CB SYNTHETIC TRAVEL"]
        }));
    })
    .await;

    let (a, ..) = card(&b, A_JAN).await;
    let account_currency: String =
        picsou::db::query_scalar("SELECT currency FROM account WHERE id = $1")
            .bind(a)
            .fetch_one(&b.app.state.db)
            .await
            .unwrap();
    assert_eq!(account_currency, "PLN");
    let rows: Vec<String> = picsou::db::query_scalar(
        "SELECT native_currency FROM transaction WHERE account_id = $1 \
         AND external_transaction_id = 'A9'",
    )
    .bind(a)
    .fetch_all(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, ["PLN"]);
}

#[tokio::test]
async fn two_identical_purchases_within_one_statement_are_both_kept() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        // Two coffees the same day in January, same reference, amount and label.
        accounts[2].3.push(debit(
            "A3",
            "-80.00",
            "2026-01-10",
            "ACHAT CB SYNTHETIC MARKET",
        ));
    })
    .await;

    let (a, ..) = card(&b, A_JAN).await;
    assert_eq!(operations(&b, a).await, ["A1", "A2", "A3", "A3"]);
}

#[tokio::test]
async fn an_empty_answer_does_not_count_as_imported_purchases() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        // December's statement answers no operation this time.
        accounts[1].3 = Vec::new();
    })
    .await;

    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn a_card_taken_over_by_hand_does_not_tag_its_settlement() {
    let b = bank().await;
    let req = linked(&b).await;
    let manual = stored_statement(&b, A_DEC, "-120.00", req).await;
    picsou::db::query("UPDATE account SET is_manual = true WHERE id = $1")
        .bind(manual)
        .execute(&b.app.state.db)
        .await
        .unwrap();

    sync(&b).await;

    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn a_settlement_is_only_looked_for_on_a_current_account() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        // The matching debit sits on a savings account, not the current one.
        accounts[0].1 = json!({"account_id": {"iban": "FR00SYNTHETICCURRENT"}, "name": "SYNTHETIC HOLDER",
            "details": "LIVRET SYNTHETIC", "cash_account_type": "SVGS", "currency": "EUR"});
    })
    .await;

    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn two_debits_that_only_share_amount_day_and_label_are_left_alone() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        accounts[0].3.push(debit(
            "C2",
            "-120.00",
            "2025-12-31",
            "DEBIT CARTE BANCAIRE DIFFERE",
        ));
    })
    .await;

    assert_eq!(categories(&b, "C1").await, vec![None]);
    assert_eq!(categories(&b, "C2").await, vec![None]);
}

#[tokio::test]
async fn two_debits_with_one_reference_either_side_of_the_debit_date_are_left_alone() {
    let b = bank().await;
    linked(&b).await;
    sync_with(&b, |accounts| {
        accounts[0].3 = vec![
            debit(
                "C1",
                "-120.00",
                "2025-12-30",
                "DEBIT CARTE BANCAIRE DIFFERE",
            ),
            debit(
                "C1",
                "-120.00",
                "2026-01-01",
                "DEBIT CARTE BANCAIRE DIFFERE",
            ),
        ];
    })
    .await;

    assert_eq!(categories(&b, "C1").await, vec![None, None]);
}

#[tokio::test]
async fn the_sync_answer_shows_the_statement_just_written() {
    let b = bank().await;
    let req = linked(&b).await;
    mount(&b, |_| {}, &[]).await;

    let synced = b.admin.post(&format!("/api/sync/{req}/retry")).send().await;

    assert_eq!(synced.status, StatusCode::OK);
    let body = synced.json();
    let card = body
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == PRODUCT_A)
        .expect("card A in the answer");
    assert_eq!(card["paymentDueDate"], "2026-01-31");
    assert_eq!(d(&card["paymentDueAmount"].to_string()), d("80"));
}

#[tokio::test]
async fn merging_keeps_a_repayment_on_the_operation_that_stays() {
    let b = bank().await;
    let req = linked(&b).await;
    let first = stored_statement(&b, A_DEC, "-120.00", req).await;
    let second = stored_statement(&b, A_JAN, "-80.00", req).await;
    stored_operation(&b, first, "A1", "-70.00").await;
    stored_operation(&b, second, "A1", "-70.00").await;
    let copy = operation_id(&b, second, "A1").await;
    let loan = peer_loan(&b, None, None).await;
    picsou::db::query(
        "INSERT INTO peer_loan_repayment (account_id, paid_on, amount, cash_transaction_id, \
         cash_leg_owned) VALUES ($1, '2025-12-31', 70, $2, false)",
    )
    .bind(loan)
    .bind(copy)
    .execute(&b.app.state.db)
    .await
    .unwrap();

    sync(&b).await;

    let repaid_with: Option<i64> = picsou::db::query_scalar(
        "SELECT cash_transaction_id FROM peer_loan_repayment WHERE account_id = $1",
    )
    .bind(loan)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap();
    assert_eq!(repaid_with, Some(operation_id(&b, first, "A1").await));
}

#[tokio::test]
async fn a_peer_loan_link_goes_once_its_account_becomes_the_card() {
    let b = bank().await;
    let req = linked(&b).await;
    let statement = stored_statement(&b, A_JAN, "-80.00", req).await;
    let loan = peer_loan(&b, Some(statement), None).await;

    sync(&b).await;

    assert_eq!(card(&b, A_JAN).await.1, "CREDIT_CARD");
    assert_eq!(peer_loan_link(&b, loan).await, None);
}

#[tokio::test]
async fn a_peer_loan_link_stays_on_an_account_left_a_current_account() {
    let b = bank().await;
    let req = linked(&b).await;
    let statement = stored_statement(&b, A_JAN, "10.00", req).await;
    let loan = peer_loan(&b, Some(statement), None).await;

    sync_with(&b, |accounts| {
        // January's balance cannot be read: the account waits as a current account.
        accounts[2].2 = json!([]);
    })
    .await;

    assert_eq!(card(&b, A_JAN).await.1, "CHECKING");
    assert_eq!(peer_loan_link(&b, loan).await, Some(statement));
}
