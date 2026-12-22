//! Deferred-debit cards published as one resource (Boursorama through Enable Banking, #668): every
//! operation is booked on its statement's debit date, so a past debit date's operations are a
//! statement, the card's payment due once its debit is found. Synthetic data only; the TestApp
//! clock is fixed at 2026-01-15.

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
/// A card's nature and currency.
const DEFERRED: (&str, &str) = ("delayed_debit", "EUR");

fn entry(reference: &str, amount: &str, status: &str, booking_date: Option<&str>) -> Value {
    entry_in("EUR", reference, amount, status, booking_date)
}

fn entry_in(
    currency: &str,
    reference: &str,
    amount: &str,
    status: &str,
    booking_date: Option<&str>,
) -> Value {
    json!({"entry_reference": reference, "transaction_amount": {"amount": amount, "currency": currency},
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
    card_entries_in("EUR")
}

fn card_entries_in(currency: &str) -> Vec<Value> {
    vec![
        entry_in(currency, "K1", "-700.00", "BOOK", Some("2026-01-02")),
        bought(
            entry_in(currency, "K2", "-75.20", "BOOK", Some("2026-01-02")),
            "2025-12-27",
        ),
        entry_in(currency, "K3", "-30.00", "OTHR", Some("2026-02-02")),
        entry_in(currency, "avis-1", "-12.00", "OTHR", None),
    ]
}

/// The same operations without a currency: the bank leaves it to the card's own.
fn dollar_entries() -> Vec<Value> {
    let mut operations = card_entries();
    for operation in &mut operations {
        operation["transaction_amount"]["currency"] = Value::Null;
    }
    operations
}

/// Syncs a session holding a current account, debited 775.20 on 2026-01-02, and a card of
/// `nature` in `currency` listing `card`.
async fn sync(b: &Bank, card: (&str, &str), operations: Vec<Value>) {
    sync_in(b, card, operations, "EUR").await;
}

/// `sync`, the current account stored in `current_currency` too.
async fn sync_in(b: &Bank, card: (&str, &str), operations: Vec<Value>, current_currency: &str) {
    mount_in(b, card, operations, current_currency).await;
    run(b).await;
}

/// `sync`'s bank, not yet synced.
async fn mount(b: &Bank, card: (&str, &str), operations: Vec<Value>) {
    mount_in(b, card, operations, "EUR").await;
}

async fn mount_in(
    b: &Bank,
    (nature, currency): (&str, &str),
    card: Vec<Value>,
    current_currency: &str,
) {
    let current = (
        CURRENT,
        json!({"name": "Synthetic current account", "cash_account_type": "CACC", "currency": current_currency}),
        vec![entry_in(
            current_currency,
            "C1",
            "-775.20",
            "BOOK",
            Some("2026-01-02"),
        )],
    );
    let card = (
        CARD,
        json!({"name": "Carte Visa Synthetic", "details": nature, "cash_account_type": "CARD", "currency": currency}),
        card,
    );
    let session =
        json!({"accounts": [CURRENT, CARD], "aspsp": {"name": "Synthetic Bank", "country": "FR"}});
    b.server.reset().await;
    let mut routes = vec![(format!("/sessions/{SESSION}"), session)];
    for (uid, details, transactions) in [current, card] {
        routes.push((
            format!("/accounts/{uid}/balances"),
            json!({"balances": [{"name": "Balance temps réel", "balance_type": "XPCD",
                                 "balance_amount": {"currency": details["currency"], "amount": "-30.00"}}]}),
        ));
        routes.push((format!("/accounts/{uid}/details"), details));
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
}

async fn run(b: &Bank) {
    let result = resync_all_reporting(&b.app.state, b.member_id).await;
    assert_eq!(result.status, SyncStatus::Synced, "{result:?}");
}

async fn linked() -> Bank {
    let b = bank().await;
    requisition(
        &b.app,
        b.member_id,
        SESSION,
        "Synthetic Bank::FR::personal",
        RequisitionStatus::Linked,
        None,
    )
    .await;
    b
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

/// How many synced rows the card holds.
async fn card_rows(b: &Bank) -> i64 {
    picsou::db::query_scalar(
        "SELECT count(*) FROM transaction t JOIN account a ON a.id = t.account_id \
         WHERE a.external_account_id = $1 AND t.is_manual = false",
    )
    .bind(CARD)
    .fetch_one(&b.app.state.db)
    .await
    .unwrap()
}

/// How many of the card's synced rows are kept out of the budget.
async fn card_rows_out_of_budget(b: &Bank) -> i64 {
    picsou::db::query_scalar(
        "SELECT count(*) FROM transaction t JOIN account a ON a.id = t.account_id \
         WHERE a.external_account_id = $1 AND t.is_manual = false AND t.budget_neutral = true",
    )
    .bind(CARD)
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

/// The due of the statement debited on 2026-01-02.
fn settled() -> (Option<Decimal>, Option<String>) {
    (
        Some("775.20".parse().unwrap()),
        Some("2026-01-02".to_owned()),
    )
}

#[tokio::test]
async fn the_last_settled_statement_is_the_payment_due_and_its_debit_a_transfer() {
    let b = linked().await;
    sync(&b, DEFERRED, card_entries()).await;

    assert_eq!(due(&b).await, settled());
    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
}

#[tokio::test]
async fn a_statement_in_another_currency_tags_its_debit_in_that_currency() {
    let b = linked().await;
    sync_in(&b, ("delayed_debit", "PLN"), card_entries_in("PLN"), "PLN").await;

    assert_eq!(due(&b).await, settled());
    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
}

#[tokio::test]
async fn a_debit_in_another_currency_is_not_the_statement_settlement() {
    let b = linked().await;
    sync_in(&b, ("delayed_debit", "PLN"), card_entries_in("PLN"), "EUR").await;

    assert_eq!(card_rows(&b).await, 2);
    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn a_deferred_card_funded_in_another_currency_counts_its_rows_and_its_debit() {
    let b = linked().await;
    sync(&b, ("delayed_debit", "USD"), dollar_entries()).await;

    // Known gap, docs/features/bank-sync.md "Deferred-debit cards published as one resource": the
    // USD statement cannot match the EUR funding debit, so the purchases and the debit both stay
    // counted. This pins the imported rows and the missing tag, not a budget total.
    assert_eq!(card_rows(&b).await, 2);
    assert_eq!(card_rows_out_of_budget(&b).await, 0);
    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn a_statement_in_another_currency_than_the_card_is_not_its_payment_due() {
    let b = linked().await;
    // A EUR card whose operations are USD, paid by a USD debit: the debit settles, but the card
    // cannot show a USD amount as its EUR payment due.
    sync_in(&b, DEFERRED, card_entries_in("USD"), "USD").await;

    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
    assert_eq!(due(&b).await, (None, None));
}

#[tokio::test]
async fn a_card_keeps_the_currency_it_is_stored_in_when_the_bank_sends_none() {
    let b = linked().await;
    sync_in(&b, ("delayed_debit", "PLN"), card_entries_in("PLN"), "PLN").await;
    // The bank now sends only credit left and no currency for the card ("XXX" counts as absent):
    // the stored PLN is kept, and its currency-less operations follow it rather than an EUR
    // default, so the statement still matches the PLN debit.
    mount_in(&b, ("delayed_debit", "XXX"), dollar_entries(), "PLN").await;
    Mock::given(method("GET"))
        .and(path(format!("/accounts/{CARD}/balances")))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"balances": [
                {"name": "Credit disponible", "balance_type": "ITAV",
                 "balance_amount": {"currency": "EUR", "amount": "2000.00"}}
            ]})),
        )
        .with_priority(1)
        .mount(&b.server)
        .await;
    // The first sync tagged the debit: clear it to see this sync tag it again.
    picsou::db::query(
        "UPDATE transaction SET category_id = NULL WHERE external_transaction_id = 'C1'",
    )
    .execute(&b.app.state.db)
    .await
    .unwrap();
    run(&b).await;

    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
}

#[tokio::test]
async fn a_statement_not_all_imported_or_not_a_statement_is_neither_due_nor_tagged() {
    // An operation the bank booked on this statement, then moved to the next one.
    let mut moved = card_entries();
    moved.push(entry("K4", "-20.00", "BOOK", Some("2026-01-02")));
    let mut pending = card_entries();
    pending[1]["status"] = json!("OTHR");
    // Two days' purchases booked together add up to the debit's amount, one is pending ahead.
    let next_business_day = vec![
        bought(
            entry("K1", "-700.00", "BOOK", Some("2026-01-02")),
            "2025-12-31",
        ),
        bought(
            entry("K2", "-75.20", "BOOK", Some("2026-01-02")),
            "2026-01-01",
        ),
        entry("K3", "-30.00", "OTHR", Some("2026-02-02")),
    ];
    // Operations without a currency take the card's; the USD card's rows are imported, and the
    // EUR debit cannot settle them (known gap covered in its own test below).
    for (case, card, operations) in [
        ("moved", DEFERRED, moved),
        ("pending", DEFERRED, pending),
        ("next business day", DEFERRED, next_business_day),
        ("immediate debit", ("immediat_debit", "EUR"), card_entries()),
        ("dollar card", ("delayed_debit", "USD"), dollar_entries()),
    ] {
        let b = linked().await;
        sync(&b, card, operations).await;

        assert_eq!(due(&b).await, (None, None), "{case}");
        assert_eq!(settlement_category(&b).await, None, "{case}");
    }
}

#[tokio::test]
async fn an_answer_cut_at_the_page_cap_has_no_statement() {
    let b = linked().await;
    mount(&b, DEFERRED, Vec::new()).await;
    // The whole statement on the first page, then pages that never end.
    let card = format!("/accounts/{CARD}/transactions");
    for (priority, operations, times) in [(1, card_entries(), 1), (2, Vec::new(), 100)] {
        Mock::given(method("GET"))
            .and(path(card.as_str()))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"transactions": operations, "continuation_key": "more"})),
            )
            .with_priority(priority)
            .up_to_n_times(times)
            .mount(&b.server)
            .await;
    }
    run(&b).await;

    assert_eq!(due(&b).await, (None, None));
    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn a_later_sync_keeps_the_due_and_asks_a_statement_period_further_back() {
    let b = linked().await;
    sync(&b, DEFERRED, card_entries()).await;
    sync(
        &b,
        DEFERRED,
        vec![entry("K3", "-30.00", "OTHR", Some("2026-02-02"))],
    )
    .await;

    assert_eq!(due(&b).await, settled());
    // The latest row is 2026-01-02: a week of overlap, then forty days.
    assert_eq!(card_asked_from(&b).await, ["date_from=2025-11-16"]);
}

#[tokio::test]
async fn the_card_is_never_asked_further_back_than_a_first_sync() {
    let b = linked().await;
    sync(&b, DEFERRED, card_entries()).await;
    // Its latest row is now 2025-11-01: forty days before the week of overlap is 2025-09-15.
    picsou::db::query(
        "UPDATE transaction SET date = '2025-11-01' WHERE account_id = \
         (SELECT id FROM account WHERE external_account_id = $1)",
    )
    .bind(CARD)
    .execute(&b.app.state.db)
    .await
    .unwrap();
    sync(&b, DEFERRED, card_entries()).await;

    // 90 days back from 2026-01-15.
    assert_eq!(card_asked_from(&b).await, ["date_from=2025-10-17"]);
}

#[tokio::test]
async fn operations_without_a_real_currency_settle_in_the_cards() {
    let b = linked().await;
    sync(&b, DEFERRED, card_entries_in("XXX")).await;

    assert_eq!(due(&b).await, settled());
    assert_eq!(
        settlement_category(&b).await.as_deref(),
        Some("virement-interne")
    );
}

#[tokio::test]
async fn the_payment_due_does_not_need_a_transfer_category() {
    let b = linked().await;
    // A member with categories, none of them the transfer one: nothing is seeded.
    picsou::db::query(
        "INSERT INTO category (member_id, slug, name, kind, color, is_default, sort_order) \
         VALUES ($1, 'courses', 'Courses', 'EXPENSE', '#64748b', false, 0)",
    )
    .bind(b.member_id)
    .execute(&b.app.state.db)
    .await
    .unwrap();
    sync(&b, DEFERRED, card_entries()).await;

    assert_eq!(due(&b).await, settled());
    assert_eq!(settlement_category(&b).await, None);
}

#[tokio::test]
async fn a_debit_the_member_put_in_another_category_is_no_settlement() {
    let b = linked().await;
    sync(&b, DEFERRED, card_entries()).await;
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
    sync(&b, DEFERRED, card_entries()).await;

    assert_eq!(due(&b).await, (None, None));
}
