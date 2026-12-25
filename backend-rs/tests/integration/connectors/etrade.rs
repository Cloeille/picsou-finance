//! EtradeController and EtradeSyncService over HTTP, the sidecar and Yahoo stubbed.

use std::sync::Arc;
use std::time::Duration;

use chrono::NaiveDate;
use picsou::ledger::sidecar::SidecarBank;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tokio::sync::Notify;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use super::support::{
    DelayedNotify, admin, answer, d, member, n, session_of, settle, store_session,
};
use crate::writer_free::{Slow, stays_writable_while};

const URL: &str = "ETRADE_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Etrade;

struct YahooCharts;

impl Respond for YahooCharts {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let path = request.url.path();
        let price = if path.contains("USDEUR") { "0.9" } else { "10" };
        let price: f64 = price.parse().expect("price");
        ResponseTemplate::new(200).set_body_json(json!({
            "chart": {
                "result": [{
                    "meta": { "currency": "EUR", "regularMarketPrice": price },
                    "timestamp": [1_768_471_200i64],
                    "indicators": { "quote": [{ "close": [price] }] }
                }],
                "error": null
            }
        }))
    }
}

async fn etrade_app(sidecar: &MockServer, yahoo: &MockServer) -> picsou::testing::TestApp {
    picsou::testing::TestApp::builder()
        .env(URL, sidecar.uri())
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .with_admin()
        .spawn()
        .await
}

async fn yahoo() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex(
            r"^/v8/finance/chart/(EXMP|USDEUR)",
        ))
        .respond_with(YahooCharts)
        .mount(&server)
        .await;
    server
}

fn plan_account() -> Value {
    json!({
        "externalId": "401",
        "name": "Example Corp ESPP",
        "type": "BROKERAGE",
        "currency": "USD",
        "positions": [
            {
                "symbol": "EXMP",
                "label": "EXMP",
                "quantity": n("18"),
                "buyingPriceUsd": n("9.277777777777777777777777778"),
                "quoteCurrency": "USD"
            }
        ],
        "lots": [],
        "snapshotComplete": true
    })
}

async fn status(client: &picsou::testing::Client) -> Value {
    client.get("/api/etrade/status").send().await.json()
}

#[tokio::test]
async fn status_without_a_session_is_inactive_and_offers_the_remote_login() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, _) = admin(&app).await;

    assert_eq!(
        status(&client).await,
        json!({
            "isActive": false,
            "syncStatus": "IDLE",
            "webviewLoginSupported": true
        })
    );
}

#[tokio::test]
async fn desktop_does_not_offer_the_sidecar_login() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    let app = picsou::testing::TestApp::builder()
        .env(URL, sidecar.uri())
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("PICSOU_DESKTOP", "true")
        .with_admin()
        .spawn()
        .await;
    let (client, _) = admin(&app).await;

    assert_eq!(
        status(&client).await,
        json!({ "isActive": false, "syncStatus": "IDLE" })
    );
    let started = client
        .post("/api/etrade/webview/start")
        .json(&json!({}))
        .send()
        .await;
    assert_eq!(started.status, 404, "{}", started.text());
}

#[tokio::test]
async fn the_remote_login_imports_the_stock_plan_in_euros() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "p-1", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/p-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "DONE",
            "sessionState": "{\"cookies\":[{\"name\":\"SMSESSION\",\"value\":\"sid\",\"domain\":\".etrade.com\",\"path\":\"/\"}]}"
        })))
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .and(body_json(json!({ "sessionState": "{\"cookies\":[{\"name\":\"SMSESSION\",\"value\":\"sid\",\"domain\":\".etrade.com\",\"path\":\"/\"}]}" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([plan_account()])))
        .mount(&sidecar)
        .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, member_id) = admin(&app).await;

    let started = client
        .post("/api/etrade/webview/start")
        .json(&json!({ "viewport": { "width": 412, "height": 860 } }))
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());
    assert_eq!(
        started.json(),
        json!({ "processId": "p-1", "status": "WAITING_LOGIN", "remoteView": true })
    );
    let polled = client.get("/api/etrade/webview/status/p-1").send().await;
    assert_eq!(polled.status, 200, "{}", polled.text());
    assert_eq!(polled.json()["status"], "SYNCING");
    settle(&app).await;

    let after = status(&client).await;
    assert_eq!(after["isActive"], true);
    assert_eq!(after["syncStatus"], "SUCCESS");
    let session = session_of(&app, BANK, member_id).await.expect("session");
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        r#"{"cookies":[{"name":"SMSESSION","value":"sid","domain":".etrade.com","path":"/"}]}"#
    );

    let (name, kind, provider, manual, currency, balance): (
        String,
        String,
        String,
        bool,
        String,
        Decimal,
    ) = picsou::db::query_as(
        "SELECT name, type::text, provider, is_manual, currency, current_balance FROM account \
         WHERE member_id = $1 AND external_account_id = 'etrade_401'",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        (
            name.as_str(),
            kind.as_str(),
            provider.as_str(),
            manual,
            currency.as_str()
        ),
        ("Example Corp ESPP", "BROKERAGE", "E*TRADE", false, "USD")
    );
    assert_eq!(balance, d("200"), "180 EUR / 0.9 = 200 USD");

    let (ticker, quantity, average): (String, Decimal, Option<Decimal>) = picsou::db::query_as(
        "SELECT h.ticker, h.quantity, h.average_buy_in FROM account_holding h \
         JOIN account a ON a.id = h.account_id WHERE a.external_account_id = 'etrade_401'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(ticker, "EXMP");
    assert_eq!(quantity, d("18"));
    assert_eq!(average, Some(d("8.35")), "USD cost converted at 0.9");

    let snapshot: Option<Decimal> = picsou::db::query_scalar(
        "SELECT s.balance FROM balance_snapshot s JOIN account a ON a.id = s.account_id \
         WHERE a.external_account_id = 'etrade_401'",
    )
    .fetch_optional(&app.state.db)
    .await
    .unwrap();
    assert_eq!(snapshot, Some(d("180")));
}

fn plan_lots(
    lots: Vec<(&str, NaiveDate, &str, &str, &str)>,
    quantity: &str,
    average: &str,
) -> Value {
    json!({
        "externalId": "401",
        "name": "Example Corp ESPP",
        "type": "BROKERAGE",
        "currency": "USD",
        "positions": [{
            "symbol": "EXMP",
            "label": "EXMP",
            "quantity": n(quantity),
            "buyingPriceUsd": n(average),
            "quoteCurrency": "USD"
        }],
        "lots": lots.into_iter().map(|(id, date, quantity, price, source)| json!({
            "externalId": id,
            "symbol": "EXMP",
            "acquiredDate": date.to_string(),
            "quantity": n(quantity),
            "buyingPriceUsd": n(price),
            "source": source,
        })).collect::<Vec<_>>(),
        "snapshotComplete": true
    })
}

async fn mount_accounts(sidecar: &MockServer, body: Value) {
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .up_to_n_times(1)
        .mount(sidecar)
        .await;
}

#[tokio::test]
async fn active_lots_reconstruct_the_balance_history_from_their_purchase_dates() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    mount_accounts(
        &sidecar,
        json!([plan_lots(
            vec![
                (
                    "p-1",
                    NaiveDate::from_ymd_opt(2026, 1, 12).unwrap(),
                    "10",
                    "8",
                    "Employee Contribution"
                ),
                (
                    "p-2",
                    NaiveDate::from_ymd_opt(2026, 1, 14).unwrap(),
                    "10",
                    "10",
                    "Company Match"
                ),
            ],
            "20",
            "9",
        )]),
    )
    .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "plain-state").await;
    for (day, price) in [
        ("2026-01-12", "100"),
        ("2026-01-13", "110"),
        ("2026-01-14", "120"),
    ] {
        picsou::db::query(
            "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) \
             VALUES ('EXMP', $1, $2, now())",
        )
        .bind(NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap())
        .bind(d(price))
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;

    let snapshots: Vec<(String, Decimal, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance, invested_amount FROM balance_snapshot ORDER BY date",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![
            ("2026-01-12".to_owned(), d("1000"), d("72")),
            ("2026-01-13".to_owned(), d("1100"), d("72")),
            ("2026-01-14".to_owned(), d("2400"), d("162")),
            ("2026-01-15".to_owned(), d("200"), d("162")),
        ]
    );
    type LotRow = (
        String,
        String,
        Decimal,
        Option<Decimal>,
        String,
        bool,
        Option<String>,
    );
    let ledger: Vec<LotRow> = picsou::db::query_as(
        "SELECT date::text, tx_type::text, quantity, price_per_unit, native_currency, \
                budget_neutral, external_id FROM \"transaction\" ORDER BY date, id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        ledger,
        vec![
            (
                "2026-01-12".to_owned(),
                "BUY".to_owned(),
                d("10"),
                Some(d("8")),
                "USD".to_owned(),
                true,
                Some("etrade_lot_p-1".to_owned()),
            ),
            (
                "2026-01-14".to_owned(),
                "BUY".to_owned(),
                d("10"),
                Some(d("10")),
                "USD".to_owned(),
                true,
                Some("etrade_lot_p-2".to_owned()),
            ),
        ]
    );

    // A lot no longer reported leaves its purchase history in place behind a sale dated the sync.
    mount_accounts(
        &sidecar,
        json!([plan_lots(
            vec![(
                "p-1",
                NaiveDate::from_ymd_opt(2026, 1, 12).unwrap(),
                "10",
                "8",
                "Employee Contribution"
            )],
            "10",
            "8",
        )]),
    )
    .await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;
    let sales: Vec<(String, String, Decimal, Option<Decimal>, String)> = picsou::db::query_as(
        "SELECT date::text, tx_type::text, quantity, price_per_unit, external_id \
         FROM \"transaction\" WHERE external_id LIKE 'etrade_sale_%'",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        sales,
        vec![(
            "2026-01-15".to_owned(),
            "SELL".to_owned(),
            d("10"),
            None,
            "etrade_sale_p-2".to_owned(),
        )]
    );
    let account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'etrade_401'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pnl = client
        .get(&format!("/api/accounts/{account_id}/realized-pnl"))
        .send()
        .await;
    assert_eq!(pnl.status, 200, "{}", pnl.text());
    let pnl = pnl.json();
    assert_eq!(
        pnl["lots"].as_array().unwrap().len(),
        0,
        "unknown proceeds are not a loss"
    );
    assert_eq!(pnl["currency"], "USD");
}

#[tokio::test]
async fn a_partial_lot_sale_keeps_the_purchase_and_records_only_the_missing_shares() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    mount_accounts(
        &sidecar,
        json!([plan_lots(
            vec![(
                "p-1",
                NaiveDate::from_ymd_opt(2026, 1, 12).unwrap(),
                "10",
                "8",
                "Employee Contribution"
            )],
            "10",
            "8",
        )]),
    )
    .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "plain-state").await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;

    mount_accounts(
        &sidecar,
        json!([plan_lots(
            vec![(
                "p-1",
                NaiveDate::from_ymd_opt(2026, 1, 12).unwrap(),
                "4",
                "8",
                "Employee Contribution"
            )],
            "4",
            "8",
        )]),
    )
    .await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;

    let (date, quantity, price): (String, Decimal, Option<Decimal>) = picsou::db::query_as(
        "SELECT date::text, quantity, price_per_unit FROM \"transaction\" \
         WHERE external_id = 'etrade_lot_p-1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        (date.as_str(), quantity, price),
        ("2026-01-12", d("10"), Some(d("8")))
    );
    let (sale_quantity, sale_price): (Decimal, Option<Decimal>) = picsou::db::query_as(
        "SELECT quantity, price_per_unit FROM \"transaction\" \
         WHERE external_id = 'etrade_sale_p-1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((sale_quantity, sale_price), (d("6"), None));
    let held: Decimal = picsou::db::query_scalar(
        "SELECT h.quantity FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE a.external_account_id = 'etrade_401'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(held, d("4"));

    mount_accounts(
        &sidecar,
        json!([plan_lots(
            vec![(
                "p-1",
                NaiveDate::from_ymd_opt(2026, 1, 12).unwrap(),
                "2",
                "8",
                "Employee Contribution"
            )],
            "2",
            "8",
        )]),
    )
    .await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;
    let (sale_quantity, description): (Decimal, String) = picsou::db::query_as(
        "SELECT quantity, description FROM \"transaction\" \
         WHERE external_id = 'etrade_sale_p-1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(sale_quantity, d("8"));
    assert!(description.contains("Sell 8 EXMP"), "{description}");
}

#[tokio::test]
async fn a_response_without_lots_fails_and_keeps_the_purchase_history() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    mount_accounts(
        &sidecar,
        json!([plan_lots(
            vec![(
                "p-1",
                NaiveDate::from_ymd_opt(2026, 1, 12).unwrap(),
                "10",
                "8",
                "Employee Contribution"
            )],
            "10",
            "8",
        )]),
    )
    .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "plain-state").await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;

    let mut missing = plan_lots(
        vec![(
            "p-1",
            NaiveDate::from_ymd_opt(2026, 1, 12).unwrap(),
            "10",
            "8",
            "Employee Contribution",
        )],
        "10",
        "8",
    );
    missing.as_object_mut().unwrap().remove("lots");
    mount_accounts(&sidecar, json!([missing])).await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;

    let after = status(&client).await;
    assert_eq!(after["syncStatus"], "FAILED");
    assert_eq!(after["lastSyncError"], "INVALID_DATA");
    let count: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM \"transaction\" WHERE external_id = 'etrade_lot_p-1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn an_empty_account_list_closes_the_previous_plan_at_zero() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    mount_accounts(
        &sidecar,
        json!([plan_lots(
            vec![(
                "p-1",
                NaiveDate::from_ymd_opt(2026, 1, 12).unwrap(),
                "10",
                "8",
                "Employee Contribution"
            )],
            "10",
            "8",
        )]),
    )
    .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "plain-state").await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;

    mount_accounts(&sidecar, json!([])).await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;

    let (balance, currency): (Decimal, String) = picsou::db::query_as(
        "SELECT current_balance, currency FROM account WHERE external_account_id = 'etrade_401'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((balance, currency.as_str()), (Decimal::ZERO, "USD"));
    let holdings: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE a.external_account_id = 'etrade_401'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(holdings, 0);
    let sale: Decimal = picsou::db::query_scalar(
        "SELECT quantity FROM \"transaction\" WHERE external_id = 'etrade_sale_p-1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(sale, d("10"));
    let snapshot: Decimal = picsou::db::query_scalar(
        "SELECT s.balance FROM balance_snapshot s JOIN account a ON a.id = s.account_id \
         WHERE a.external_account_id = 'etrade_401' ORDER BY s.date DESC LIMIT 1",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(snapshot, Decimal::ZERO);
}

#[tokio::test]
async fn an_expired_session_asks_to_reconnect_and_deactivates_the_session() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .mount(&sidecar)
        .await;
    store_session(&app, BANK, owner, "plain-state").await;
    let queued = client.post("/api/etrade/sync").send().await;
    assert_eq!(queued.status, 202);
    settle(&app).await;
    let after = status(&client).await;
    assert_eq!(after["syncStatus"], "FAILED");
    assert_eq!(after["lastSyncError"], "SESSION_EXPIRED");
    assert_eq!(after["isActive"], false);
}

#[tokio::test]
async fn the_remote_login_is_private_to_its_member() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    Mock::given(method("POST"))
        .and(path("/remote/start"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "processId": "p-1", "status": "WAITING_LOGIN"
        })))
        .mount(&sidecar)
        .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (owner, _) = admin(&app).await;
    let (other, _) = member(&app, "other").await;
    let started = owner
        .post("/api/etrade/webview/start")
        .json(&json!({}))
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());
    let refused = other.get("/api/etrade/webview/status/p-1").send().await;
    assert_ne!(refused.status, 200);
}

#[tokio::test]
async fn the_database_stays_writable_while_an_empty_sync_asks_the_usd_rate() {
    let sidecar = MockServer::start().await;
    mount_accounts(&sidecar, json!([])).await;
    let yahoo = MockServer::start().await;
    let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!({
        "chart": {
            "result": [{
                "meta": { "currency": "EUR", "regularMarketPrice": 0.9 },
                "timestamp": [1_768_471_200i64],
                "indicators": { "quote": [{ "close": [0.9] }] }
            }],
            "error": null
        }
    })));
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex(r"^/v8/finance/chart/USDEUR"))
        .respond_with(slow)
        .mount(&yahoo)
        .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "plain-state").await;

    let queued = stays_writable_while(&app.state.db, &asked, async {
        let queued = client.post("/api/etrade/sync").send().await;
        assert_eq!(queued.status, 202, "{}", queued.text());
        settle(&app).await;
        queued
    })
    .await;

    assert_eq!(queued.status, 202);
}

#[tokio::test]
async fn a_failed_remote_login_reports_an_expired_attempt() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "p-1", "status": "WAITING_LOGIN" }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/remote/status/p-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "FAILED",
            "errorCode": "AUTH_ATTEMPT_EXPIRED"
        })))
        .mount(&sidecar)
        .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, _) = admin(&app).await;
    assert_eq!(
        client
            .post("/api/etrade/webview/start")
            .json(&json!({}))
            .send()
            .await
            .status,
        200
    );

    let polled = client.get("/api/etrade/webview/status/p-1").send().await;
    assert_eq!(polled.status, 200, "{}", polled.text());
    let body = polled.json();
    assert_eq!(body["status"], "FAILED");
    assert_eq!(body["errorCode"], "AUTH_ATTEMPT_EXPIRED");
    assert!(body.get("session").is_none(), "{body}");
}

#[tokio::test]
async fn polling_a_finished_login_racing_a_clear_does_not_store_its_session() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    answer(
        &sidecar,
        "/remote/start",
        json!({ "processId": "p-1", "status": "WAITING_LOGIN" }),
    )
    .await;
    let in_flight = Arc::new(Notify::new());
    Mock::given(method("GET"))
        .and(path("/remote/status/p-1"))
        .respond_with(DelayedNotify {
            in_flight: Arc::clone(&in_flight),
            delay: Duration::from_millis(300),
            body: json!({
                "status": "DONE",
                "sessionState": "{\"cookies\":[{\"name\":\"SMSESSION\",\"value\":\"sid\",\"domain\":\".etrade.com\",\"path\":\"/\"}]}"
            }),
        })
        .mount(&sidecar)
        .await;
    answer(&sidecar, "/remote/forget", json!({})).await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;
    assert_eq!(
        client
            .post("/api/etrade/webview/start")
            .json(&json!({}))
            .send()
            .await
            .status,
        200
    );

    let (polled, cleared) =
        tokio::join!(client.get("/api/etrade/webview/status/p-1").send(), async {
            tokio::time::timeout(Duration::from_secs(5), in_flight.notified())
                .await
                .expect("status poll reached the sidecar");
            client.delete("/api/etrade/session").send().await
        });

    assert_eq!(cleared.status, 204, "{}", cleared.text());
    assert_eq!(polled.status, 422, "{}", polled.text());
    assert_eq!(polled.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    settle(&app).await;
    assert!(session_of(&app, BANK, owner).await.is_none());
}

#[tokio::test]
async fn clearing_the_session_while_a_login_starts_cancels_the_attempt() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    let in_flight = Arc::new(Notify::new());
    Mock::given(method("POST"))
        .and(path("/remote/start"))
        .respond_with(DelayedNotify {
            in_flight: Arc::clone(&in_flight),
            delay: Duration::from_millis(300),
            body: json!({ "processId": "p-1", "status": "WAITING_LOGIN" }),
        })
        .mount(&sidecar)
        .await;
    answer(&sidecar, "/remote/cancel/p-1", json!({ "cancelled": true })).await;
    answer(&sidecar, "/remote/forget", json!({})).await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;

    let (started, cleared) = tokio::join!(
        client
            .post("/api/etrade/webview/start")
            .json(&json!({}))
            .send(),
        async {
            tokio::time::timeout(Duration::from_secs(5), in_flight.notified())
                .await
                .expect("the start reached the sidecar");
            client.delete("/api/etrade/session").send().await
        }
    );

    assert_eq!(started.status, 200, "{}", started.text());
    assert_eq!(cleared.status, 204, "{}", cleared.text());
    let paths: Vec<String> = sidecar
        .received_requests()
        .await
        .expect("requests")
        .into_iter()
        .map(|r| r.url.path().to_owned())
        .collect();
    assert!(
        paths.iter().any(|p| p == "/remote/cancel/p-1"),
        "the late login was not cancelled: {paths:?}"
    );
    assert!(session_of(&app, BANK, owner).await.is_none());
}

#[tokio::test]
async fn clearing_the_session_forgets_the_sidecar_profile() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    Mock::given(method("POST"))
        .and(path("/remote/forget"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "plain-state").await;
    let cleared = client.delete("/api/etrade/session").send().await;
    assert_eq!(cleared.status, 204);
    assert!(session_of(&app, BANK, owner).await.is_none());
}

#[tokio::test]
async fn a_purchase_lot_whose_date_or_price_changes_fails_the_sync() {
    let sidecar = MockServer::start().await;
    let yahoo = yahoo().await;
    mount_accounts(
        &sidecar,
        json!([plan_lots(
            vec![(
                "p-1",
                NaiveDate::from_ymd_opt(2026, 1, 12).unwrap(),
                "10",
                "8",
                "Employee Contribution"
            )],
            "10",
            "8",
        )]),
    )
    .await;
    let app = etrade_app(&sidecar, &yahoo).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "plain-state").await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;

    mount_accounts(
        &sidecar,
        json!([plan_lots(
            vec![(
                "p-1",
                NaiveDate::from_ymd_opt(2026, 1, 13).unwrap(),
                "10",
                "8",
                "Employee Contribution"
            )],
            "10",
            "8",
        )]),
    )
    .await;
    assert_eq!(client.post("/api/etrade/sync").send().await.status, 202);
    settle(&app).await;

    let after = status(&client).await;
    assert_eq!(after["syncStatus"], "FAILED");
    assert_eq!(after["lastSyncError"], "INVALID_DATA");
    let (date, price): (String, Option<Decimal>) = picsou::db::query_as(
        "SELECT date::text, price_per_unit FROM \"transaction\" WHERE external_id = 'etrade_lot_p-1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((date.as_str(), price), ("2026-01-12", Some(d("8"))));
}
