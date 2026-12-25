//! An account of a pushed snapshot in another currency than the euro (#1264): a balance alone
//! is kept as the source gives it and Picsou converts it, and whatever is stored in euros
//! (positions, operations, past days) is refused by name.

use picsou::ledger::accounts;
use picsou::ledger::model::Account;
use picsou::testing::TestApp;
use reqwest::StatusCode;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::snapshot_hook::{d, envelope, points, push};

struct Fixture {
    app: TestApp,
    member_id: i64,
    key: String,
}

async fn fixture(app: TestApp) -> Fixture {
    let (user_id, member_id) = app.create_member("alice", "password-1234").await;
    let scopes = ["accounts:write", "transactions:write"];
    let key = app.create_access_key(user_id, &scopes).await;
    Fixture {
        app,
        member_id,
        key,
    }
}

const DOLLAR: &str = "/v8/finance/chart/USDEUR=X";

/// The provider's answer: 0.9 euro for a dollar.
fn ninety_cents() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "chart": {"result": [{
            "meta": {"currency": "EUR", "regularMarketPrice": 0.9},
            "timestamp": [1768471200],
            "indicators": {"quote": [{"close": [0.9]}]}
        }], "error": null}
    }))
}

/// A rate provider that gives 0.9 euro for a dollar.
async fn dollar_at_ninety_cents() -> MockServer {
    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(DOLLAR))
        .respond_with(ninety_cents())
        .mount(&yahoo)
        .await;
    yahoo
}

/// A club pocket of 1000 in the currency given.
fn pocket(currency: &str) -> Value {
    json!({
        "id": "pocket", "name": "My Club pocket", "type": "CHECKING", "currency": currency,
        "balance": "1000.00",
    })
}

async fn stored_pocket(f: &Fixture) -> Account {
    accounts::find_by_external_id_and_member(&f.app.state.db, "ext_my-club_pocket", f.member_id)
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn a_balance_in_dollars_is_kept_in_dollars_and_its_point_is_drawn_in_euros() {
    let yahoo = dollar_at_ninety_cents().await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let f = fixture(app).await;

    let (status, body) = push(&f.app, &f.key, &envelope(json!([pocket("USD")]))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["accounts"][0]["status"], "CREATED", "{body}");
    let stored = stored_pocket(&f).await;
    assert_eq!(
        (stored.currency.as_str(), stored.current_balance),
        ("USD", d("1000"))
    );
    assert!(!stored.is_manual);
    let drawn: Vec<_> = points(&f.app, stored.id).await;
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert_eq!(drawn[0].0, d("900"));

    // The source now gives the same pocket in euros: the account follows, and so does its point.
    let (status, body) = push(&f.app, &f.key, &envelope(json!([pocket("EUR")]))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["accounts"][0]["status"], "UPDATED", "{body}");
    let stored = stored_pocket(&f).await;
    assert_eq!(
        (stored.currency.as_str(), stored.current_balance),
        ("EUR", d("1000"))
    );
    let drawn: Vec<_> = points(&f.app, stored.id).await;
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert_eq!(drawn[0].0, d("1000"));
}

/// The rate is the only thing the write prices, and it is asked before the transaction opens:
/// a provider that takes its time keeps no other write waiting.
#[tokio::test]
async fn the_rate_of_a_balance_in_dollars_is_asked_before_the_writer_opens() {
    use crate::writer_free::{Slow, stays_writable_while};

    let yahoo = MockServer::start().await;
    let (slow, asked) = Slow::answering(ninety_cents());
    Mock::given(method("GET"))
        .and(path(DOLLAR))
        .respond_with(slow)
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let f = fixture(app).await;

    let dollars = envelope(json!([pocket("USD")]));
    let pushed = push(&f.app, &f.key, &dollars);
    let (status, body) = stays_writable_while(&f.app.state.db, &asked, pushed).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let drawn: Vec<_> = points(&f.app, stored_pocket(&f).await.id).await;
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert_eq!(drawn[0].0, d("900"));
}

/// The member may set a ticker on a synced account, and its point is then valued by that quote:
/// it is asked before the transaction opens, like the rate.
#[tokio::test]
async fn the_quote_of_a_ticker_its_member_set_is_asked_before_the_writer_opens() {
    use crate::writer_free::{Slow, stays_writable_while};

    let yahoo = dollar_at_ninety_cents().await;
    let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!({
        "chart": {"result": [{
            "meta": {"currency": "EUR", "regularMarketPrice": 2.0},
            "timestamp": [1768471200],
            "indicators": {"quote": [{"close": [2.0]}]}
        }], "error": null}
    })));
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ACME"))
        .respond_with(slow)
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let f = fixture(app).await;
    let dollars = envelope(json!([pocket("USD")]));
    let (status, body) = push(&f.app, &f.key, &dollars).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = stored_pocket(&f).await.id;
    picsou::db::query("UPDATE account SET ticker = 'ACME' WHERE id = $1")
        .bind(id)
        .execute(&f.app.state.db)
        .await
        .unwrap();

    let pushed = push(&f.app, &f.key, &dollars);
    let (status, body) = stays_writable_while(&f.app.state.db, &asked, pushed).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let drawn: Vec<_> = points(&f.app, id).await;
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert_eq!(drawn[0].0, d("2000"));
}

/// No provider answers in this test, so the dollar has no rate: the balance is saved, and 1,000
/// USD is never drawn as 1,000 EUR.
#[tokio::test]
async fn a_balance_in_dollars_without_a_rate_is_saved_without_a_point() {
    let f = fixture(TestApp::with_admin().await).await;

    let (status, body) = push(&f.app, &f.key, &envelope(json!([pocket("USD")]))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let stored = stored_pocket(&f).await;
    assert_eq!(
        (stored.currency.as_str(), stored.current_balance),
        ("USD", d("1000"))
    );
    assert!(points(&f.app, stored.id).await.is_empty());
}

#[tokio::test]
async fn what_is_stored_in_euros_is_refused_by_name_in_another_currency() {
    let f = fixture(TestApp::with_admin().await).await;
    let with = |field: &str, value: Value| {
        let mut account = pocket("USD");
        account[field] = value;
        account
    };
    let operation = json!({"externalId": "op-1", "date": "2026-01-10",
        "description": "Card payment", "amount": "-10.00", "type": "OTHER"});
    let cases = [
        // Positions are valued in euros, and this version converts none.
        (
            json!({"id": "portfolio", "name": "My Club portfolio", "type": "BROKERAGE",
                "currency": "USD", "balance": "100.00",
                "holdings": [{"id": "deal-1", "name": "Acme Robotics", "quantity": "1",
                    "value": "100.00"}]}),
            "currency",
            "holds positions",
        ),
        (
            with("type", json!("EMPLOYEE_SAVINGS")),
            "currency",
            "holds positions",
        ),
        (
            with("transactions", json!([operation])),
            "transactions",
            "account in EUR",
        ),
        (
            with(
                "history",
                json!([{"date": "2026-01-01", "balance": "900.00"}]),
            ),
            "history",
            "account in EUR",
        ),
        // Three capitals are not a currency yet, and neither is an ounce of gold.
        (pocket("ZZZ"), "currency", "ISO 4217"),
        (pocket("XAU"), "currency", "ISO 4217"),
        (pocket("usd"), "currency", "ISO 4217"),
    ];
    for (account, field, word) in cases {
        let (status, body) = push(&f.app, &f.key, &envelope(json!([account]))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        let message = body["errors"][format!("snapshot.accounts[0].{field}")]
            .as_str()
            .unwrap_or_default();
        assert!(message.contains(word), "{field}: {body}");
    }
    let stored = accounts::find_all_by_member(&f.app.state.db, f.member_id)
        .await
        .unwrap();
    assert!(stored.is_empty());
}
