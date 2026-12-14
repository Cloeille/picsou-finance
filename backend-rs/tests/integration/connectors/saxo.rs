//! SaxoController and SaxoSyncService over HTTP, the `saxo-auth` sidecar stubbed. Synthetic keys,
//! codes and figures only.

use picsou::ledger::sidecar::SidecarBank;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::MockServer;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, count, d, fail, member, n, session_of, settle, store_session,
    sync_stored,
};

const URL: &str = "SAXO_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Saxo;
const BASE: &str = "/api/saxo";

fn line(
    symbol: &str,
    quantity: &str,
    value: &str,
    buying: Option<&str>,
    pnl: Option<&str>,
) -> Value {
    json!({
        "isin": null, "symbol": symbol, "label": format!("{symbol} synthetic"), "quantity": n(quantity),
        "buyingPriceEur": buying.map(n), "currentPrice": n("1"), "quoteCurrency": "EUR",
        "currentValueEur": n(value), "pnlEur": pnl.map(n)
    })
}

/// One account as the sidecar sends it; Saxo's own total of the lines is the balance less the cash.
fn account(id: &str, kind: &str, balance: &str, cash: &str, positions: Vec<Value>) -> Value {
    let provider_positions = (d(balance) - d(cash)).to_string();
    json!({
        "externalId": id, "name": format!("Saxo {id}"), "type": kind, "balanceEur": n(balance),
        "cashBalance": n(cash), "providerPositionsValueEur": n(&provider_positions),
        "positions": positions, "snapshotComplete": true
    })
}

async fn synced(body: Value) -> (picsou::testing::TestApp, Value) {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/accounts", body).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;
    (app, status)
}

#[tokio::test]
async fn each_account_is_written_with_its_cash_and_saxo_valued_lines() {
    let (app, status) = synced(json!([
        account(
            "ak-1",
            "COMPTE_TITRES",
            "2090.75",
            "250.50",
            vec![
                line("AAPL", "6", "1104.15", Some("138"), Some("276.15")),
                line("AAPL", "4", "736.10", Some("138"), Some("184.10")),
            ]
        ),
        account("ak-2", "PEA", "500", "500", vec![]),
    ]))
    .await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let (name, kind, provider, balance, cash): (String, String, String, Decimal, Option<Decimal>) =
        picsou::db::query_as(
            "SELECT name, type::text, provider, current_balance, cash_balance FROM account \
             WHERE external_account_id = 'saxo_ak-1'",
        )
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        (name.as_str(), kind.as_str(), provider.as_str()),
        ("Saxo ak-1", "COMPTE_TITRES", "Saxo")
    );
    assert_eq!((balance, cash), (d("2090.75"), Some(d("250.50"))));
    let holding: (
        String,
        Decimal,
        Option<Decimal>,
        Option<Decimal>,
        Option<Decimal>,
    ) = picsou::db::query_as(
        "SELECT ticker, quantity, average_buy_in, provider_value_eur, provider_pnl_eur \
             FROM account_holding",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        holding,
        (
            "AAPL".to_owned(),
            d("10"),
            Some(d("138")),
            Some(d("1840.25")),
            Some(d("460.25"))
        ),
        "two lots of one instrument are one holding"
    );
    let pea: String = picsou::db::query_scalar(
        "SELECT type::text FROM account WHERE external_account_id = 'saxo_ak-2'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(pea, "PEA");
}

#[tokio::test]
async fn a_cost_known_only_by_the_pnl_of_a_lot_is_written_as_the_holdings_average() {
    let (app, status) = synced(json!([account(
        "ak-1",
        "COMPTE_TITRES",
        "220",
        "0",
        vec![
            line("AAPL", "1", "110", Some("100"), None),
            line("AAPL", "1", "110", None, Some("20")),
        ]
    )]))
    .await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let average: Option<Decimal> =
        picsou::db::query_scalar("SELECT average_buy_in FROM account_holding")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    // (100 + (110 − 20)) / 2
    assert_eq!(average, Some(d("95")));
}

#[tokio::test]
async fn lines_short_of_saxos_own_total_fail_and_write_nothing() {
    let (app, status) = synced(json!([account(
        "ak-1",
        "COMPTE_TITRES",
        "5000",
        "250",
        vec![line("AAPL", "10", "1840", None, None)]
    )]))
    .await;

    assert_eq!(status["syncStatus"], "FAILED", "{status}");
    assert_eq!(status["lastSyncError"], "PORTFOLIO_INCOMPLETE");
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 0);
}

#[tokio::test]
async fn a_login_without_second_factor_stores_the_session_and_queues_the_import() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": null, "mfaRequired": false, "mfaType": null, "sessionState": "s" }),
    )
    .await;
    answer(
        &sidecar,
        "/accounts",
        json!([account("ak-1", "PEA", "0", "0", vec![])]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let response = client
        .post("/api/saxo/auth/initiate")
        .json(&json!({ "login": "synthetic-user", "password": "synthetic-password" }))
        .send()
        .await;
    settle(&app).await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json()["mfaRequired"], false);
    assert!(session_of(&app, BANK, member_id).await.is_some());
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account WHERE external_account_id = 'saxo_ak-1'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn an_app_approval_completes_without_a_code_and_a_code_is_sent_as_typed() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_json(json!({ "processId": "p-1", "code": null })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "sessionState": "s" })))
        .expect(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_json(json!({ "processId": "p-2", "code": "123456" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "sessionState": "s2" })))
        .expect(1)
        .mount(&sidecar)
        .await;
    answer(
        &sidecar,
        "/accounts",
        json!([account("ak-1", "PEA", "0", "0", vec![])]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let push = client
        .post("/api/saxo/auth/complete")
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    settle(&app).await;
    let code = client
        .post("/api/saxo/auth/complete")
        .json(&json!({ "processId": "p-2", "code": "123456" }))
        .send()
        .await;
    settle(&app).await;

    assert_eq!(push.status, 200, "{}", push.text());
    assert_eq!(code.status, 200, "{}", code.text());
    assert!(session_of(&app, BANK, member_id).await.is_some());
}

#[tokio::test]
async fn sidecar_refusals_reach_the_client_with_their_own_codes() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/initiate",
        401,
        json!({ "detail": "INVALID_CREDENTIALS" }),
    )
    .await;
    fail(
        &sidecar,
        "/complete",
        408,
        json!({ "detail": "APP_VALIDATION_TIMEOUT" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let login = client
        .post("/api/saxo/auth/initiate")
        .json(&json!({ "login": "a", "password": "b" }))
        .send()
        .await;
    let approval = client
        .post("/api/saxo/auth/complete")
        .json(&json!({ "processId": "p" }))
        .send()
        .await;

    assert_eq!(
        (login.status.as_u16(), login.json()["code"].clone()),
        (422, json!("INVALID_CREDENTIALS"))
    );
    assert_eq!(approval.json()["code"], "APP_VALIDATION_TIMEOUT");
}

#[tokio::test]
async fn an_expired_session_asks_for_a_new_login() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/accounts",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;

    assert_eq!(status["lastSyncError"], "SESSION_EXPIRED", "{status}");
    assert_eq!(status["isActive"], false);
}

#[tokio::test]
async fn validation_rate_limits_and_member_isolation() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/initiate", 401, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let bad = client
        .post("/api/saxo/auth/complete")
        .json(&json!({ "processId": "", "code": "12" }))
        .send()
        .await;
    assert_eq!(bad.status, 422);
    assert_eq!(bad.json()["errors"]["code"], r#"must match "\d{6}""#);
    for _ in 0..5 {
        client
            .post("/api/saxo/auth/initiate")
            .json(&json!({ "login": "a", "password": "b" }))
            .send()
            .await;
    }
    let limited = client
        .post("/api/saxo/auth/initiate")
        .json(&json!({ "login": "a", "password": "b" }))
        .send()
        .await;
    assert_eq!(limited.status, 429);

    store_session(&app, BANK, member_id, "s").await;
    let (other, _) = member(&app, "bob").await;
    assert_eq!(
        other.get("/api/saxo/status").send().await.json()["isActive"],
        false
    );
    assert_eq!(other.delete("/api/saxo/session").send().await.status, 204);
    assert!(session_of(&app, BANK, member_id).await.is_some());
}
