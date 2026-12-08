//! Deferred-debit cards published as one resource (Boursorama through Enable Banking, #668): every
//! operation is booked on the debit date of its statement, pending ones too, so the operations of a
//! past debit date, all booked, are a settled statement; once its debit is found on the current
//! account, it is the card's payment due. Synthetic data only; the TestApp clock is fixed at
//! 2026-01-15.

use picsou::ledger::sidecar::SyncStatus;
use picsou::sync::enable_banking::requisitions::RequisitionStatus;
use picsou::sync::enable_banking::resync_all_reporting;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use super::support::{Bank, bank, empty_catalog, requisition};

const SESSION: &str = "sess-deferred";
const CURRENT: &str = "uid-current";
const CARD: &str = "uid-card";

fn entry(reference: &str, amount: &str, status: &str, booking_date: Option<&str>) -> Value {
    json!({"entry_reference": reference, "transaction_amount": {"amount": amount, "currency": "EUR"},
           "credit_debit_indicator": "DBIT", "status": status, "booking_date": booking_date,
           "transaction_date": "2025-12-20", "remittance_information": [format!("CARTE {reference}")]})
}

/// `entry`, bought on `day`.
fn bought(mut entry: Value, day: &str) -> Value {
    entry["transaction_date"] = json!(day);
    entry
}

/// The statement debited on 2026-01-02 (775.20), the next one still open, and an authorisation.
fn card_entries() -> Vec<Value> {
    vec![
        entry("K1", "-700.00", "BOOK", Some("2026-01-02")),
        bought(
            entry("K2", "-75.20", "BOOK", Some("2026-01-02")),
            "2025-12-27",
        ),
        entry("K3", "-30.00", "OTHR", Some("2026-02-02")),
        entry("avis-1", "-12.00", "OTHR", None),
    ]
}

/// Syncs a session holding a current account, debited 775.20 on 2026-01-02, and a card of
/// `nature` listing `card`.
async fn sync(b: &Bank, nature: &str, card: Vec<Value>) {
    let current = (
        CURRENT,
        json!({"name": "Synthetic current account", "cash_account_type": "CACC", "currency": "EUR"}),
        vec![entry("C1", "-775.20", "BOOK", Some("2026-01-02"))],
    );
    let card = (
        CARD,
        json!({"name": "Carte Visa Synthetic", "details": nature, "cash_account_type": "CARD", "currency": "EUR"}),
        card,
    );
    let session =
        json!({"accounts": [CURRENT, CARD], "aspsp": {"name": "Synthetic Bank", "country": "FR"}});
    b.server.reset().await;
    let mut routes = vec![(format!("/sessions/{SESSION}"), session)];
    for (uid, details, transactions) in [current, card] {
        routes.push((format!("/accounts/{uid}/details"), details));
        routes.push((
            format!("/accounts/{uid}/balances"),
            json!({"balances": [{"name": "Balance temps réel", "balance_type": "XPCD",
                                 "balance_amount": {"currency": "EUR", "amount": "-30.00"}}]}),
        ));
        routes.push((
            format!("/accounts/{uid}/transactions"),
            json!({ "transactions": transactions }),
        ));
    }
    for (route, body) in routes {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&b.server)
            .await;
    }
    empty_catalog(&b.server).await;
    let result = resync_all_reporting(&b.app.state, b.member_id).await;
    assert_eq!(result.status, SyncStatus::Synced, "{result:?}");
}

async fn linked(b: &Bank) {
    requisition(
        &b.app,
        b.member_id,
        SESSION,
        "Synthetic Bank::FR::personal",
        RequisitionStatus::Linked,
        None,
    )
    .await;
}

/// The card's payment due amount and date.
async fn due(b: &Bank) -> (Option<Decimal>, Option<String>) {
    picsou::db::query_as(
        "SELECT payment_due_amount, payment_due_date::text FROM account \
         WHERE external_account_id = $1 AND deleted_at IS NULL",
    )
    .bind(CARD)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap()
}

/// The category of the current account's debit.
async fn settlement_category(b: &Bank) -> Option<String> {
    picsou::db::query_scalar(
        "SELECT c.slug FROM transaction t LEFT JOIN category c ON c.id = t.category_id \
         WHERE t.external_transaction_id = 'C1'",
    )
    .fetch_one(&b.app.state.db)
    .await
    .unwrap()
}

/// The query of each request for the card's transactions in the last sync.
async fn card_asked_from(b: &Bank) -> Vec<String> {
    b.server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.url.path() == format!("/accounts/{CARD}/transactions"))
        .filter_map(|r| r.url.query().map(str::to_owned))
        .collect()
}

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

#[tokio::test]
async fn the_last_settled_statement_is_the_payment_due_and_its_debit_a_transfer() {
    let b = bank().await;
    linked(&b).await;
    sync(&b, "delayed_debit", card_entries()).await;

    assert_eq!(
        due(&b).await,
        (Some(d("775.20")), Some("2026-01-02".to_owned()))
    );
    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
}

#[tokio::test]
async fn a_statement_that_does_not_add_up_to_its_debit_is_neither_due_nor_tagged() {
    let b = bank().await;
    linked(&b).await;
    // An operation the bank booked on this statement, then moved to the next one.
    let mut card = card_entries();
    card.push(entry("K4", "-20.00", "BOOK", Some("2026-01-02")));
    sync(&b, "delayed_debit", card).await;

    assert_eq!(due(&b).await, (None, None));
    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn a_statement_with_a_pending_operation_is_not_settled() {
    let b = bank().await;
    linked(&b).await;
    let mut card = card_entries();
    card[1] = bought(
        entry("K2", "-75.20", "OTHR", Some("2026-01-02")),
        "2025-12-27",
    );
    sync(&b, "delayed_debit", card).await;

    assert_eq!(due(&b).await, (None, None));
    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn an_answer_without_a_settled_statement_keeps_the_stored_due() {
    let b = bank().await;
    linked(&b).await;
    sync(&b, "delayed_debit", card_entries()).await;
    sync(
        &b,
        "delayed_debit",
        vec![entry("K3", "-30.00", "OTHR", Some("2026-02-02"))],
    )
    .await;

    assert_eq!(
        due(&b).await,
        (Some(d("775.20")), Some("2026-01-02".to_owned()))
    );
}

#[tokio::test]
async fn a_card_booking_purchases_on_the_next_business_day_has_no_statement() {
    let b = bank().await;
    linked(&b).await;
    // Two days' purchases booked together add up to the debit's amount, one is pending ahead.
    sync(
        &b,
        "delayed_debit",
        vec![
            bought(
                entry("K1", "-700.00", "BOOK", Some("2026-01-02")),
                "2025-12-31",
            ),
            bought(
                entry("K2", "-75.20", "BOOK", Some("2026-01-02")),
                "2026-01-01",
            ),
            entry("K3", "-30.00", "OTHR", Some("2026-02-02")),
        ],
    )
    .await;

    assert_eq!(due(&b).await, (None, None));
    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn an_immediate_debit_card_has_no_statement() {
    let b = bank().await;
    linked(&b).await;
    sync(&b, "immediat_debit", card_entries()).await;

    assert_eq!(due(&b).await, (None, None));
    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn the_payment_due_does_not_need_a_transfer_category() {
    let b = bank().await;
    linked(&b).await;
    // A member with categories, none of them the transfer one: nothing is seeded.
    picsou::db::query(
        "INSERT INTO category (member_id, slug, name, kind, color, is_default, sort_order) \
         VALUES ($1, 'courses', 'Courses', 'EXPENSE', '#64748b', false, 0)",
    )
    .bind(b.member_id)
    .execute(&b.app.state.db)
    .await
    .unwrap();
    sync(&b, "delayed_debit", card_entries()).await;

    assert_eq!(
        due(&b).await,
        (Some(d("775.20")), Some("2026-01-02".to_owned()))
    );
    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn a_debit_the_member_put_in_another_category_is_no_settlement() {
    let b = bank().await;
    linked(&b).await;
    sync(&b, "delayed_debit", card_entries()).await;
    let db = &b.app.state.db;
    picsou::db::query(
        "UPDATE transaction SET category_id = (SELECT min(id) FROM category \
         WHERE member_id = $1 AND kind = 'EXPENSE') WHERE external_transaction_id = 'C1'",
    )
    .bind(b.member_id)
    .execute(db)
    .await
    .unwrap();
    picsou::db::query("UPDATE account SET payment_due_amount = NULL, payment_due_date = NULL")
        .execute(db)
        .await
        .unwrap();
    sync(&b, "delayed_debit", card_entries()).await;

    assert_eq!(due(&b).await, (None, None));
}

#[tokio::test]
async fn the_card_is_asked_a_statement_period_further_back() {
    let b = bank().await;
    linked(&b).await;
    sync(&b, "delayed_debit", card_entries()).await;
    sync(&b, "delayed_debit", card_entries()).await;

    // The latest row is 2026-01-02: a week of overlap, then forty days (the first sync's reach,
    // 90 days back from 2026-01-15, is 2025-10-17).
    assert_eq!(card_asked_from(&b).await, ["date_from=2025-11-16"]);
}

#[tokio::test]
async fn a_card_without_a_found_statement_keeps_the_usual_window() {
    let b = bank().await;
    linked(&b).await;
    let mut card = card_entries();
    card.push(entry("K4", "-20.00", "BOOK", Some("2026-01-02")));
    sync(&b, "delayed_debit", card.clone()).await;
    sync(&b, "delayed_debit", card).await;

    assert_eq!(card_asked_from(&b).await, ["date_from=2025-12-26"]);
}

#[tokio::test]
async fn the_card_is_never_asked_further_back_than_a_first_sync() {
    let b = bank().await;
    linked(&b).await;
    sync(&b, "delayed_debit", card_entries()).await;
    // Its latest row is now 2025-11-01: forty days before the week of overlap is 2025-09-15.
    picsou::db::query(
        "UPDATE transaction SET date = '2025-11-01' WHERE account_id = \
         (SELECT id FROM account WHERE external_account_id = $1)",
    )
    .bind(CARD)
    .execute(&b.app.state.db)
    .await
    .unwrap();
    sync(&b, "delayed_debit", card_entries()).await;

    assert_eq!(card_asked_from(&b).await, ["date_from=2025-10-17"]);
}
