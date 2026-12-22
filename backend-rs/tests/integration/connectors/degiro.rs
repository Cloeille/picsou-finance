//! DegiroController and DegiroSyncService over HTTP, the sidecar stubbed.

use rust_decimal::Decimal;
use serde_json::json;
use wiremock::MockServer;

use super::support::{admin, answer, app_with_sidecar, count, d, fail, member, n};

const URL: &str = "DEGIRO_AUTH_URL";

fn portfolio() -> serde_json::Value {
    json!({
        "cashEur": n("100.50"),
        "positions": [
            { "isin": "", "symbol": "AAPL", "name": "Apple", "quantity": n("2"), "buyingPrice": n("100"), "currentPrice": n("150") },
            { "isin": "", "symbol": "AAPL", "name": "Apple", "quantity": n("2"), "buyingPrice": n("200"), "currentPrice": n("150") },
            { "isin": "", "symbol": "GONE", "name": "Gone", "quantity": n("0"), "buyingPrice": n("1"), "currentPrice": n("1") }
        ]
    })
}

#[tokio::test]
async fn a_login_without_totp_stores_the_session_and_imports_at_once() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p", "totpRequired": false, "sessionBlob": "blob" }),
    )
    .await;
    answer(&sidecar, "/portfolio", portfolio()).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({ "username": "u", "password": "p" }))
        .send()
        .await;

    assert_eq!(response.json(), json!({ "totpRequired": false }));
    let status = client.get("/api/degiro/status").send().await.json();
    assert_eq!(status["isActive"], true);
    assert_eq!(status["status"], "ACTIVE");
    let (balance, cash): (Decimal, Decimal) =
        picsou::db::query_as("SELECT current_balance, cash_balance FROM account WHERE external_account_id = 'degiro-portfolio'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((balance, cash), (d("700.50"), d("100.50")));
    let (ticker, quantity, average): (String, Decimal, Decimal) =
        picsou::db::query_as("SELECT ticker, quantity, average_buy_in FROM account_holding")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        (ticker.as_str(), quantity, average),
        ("AAPL", d("4"), d("150")),
        "VWAP merge, zero line dropped"
    );
    let isin: Option<String> = picsou::db::query_scalar("SELECT isin FROM account_holding")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(isin, None, "a line without an ISIN stores none");
}

#[tokio::test]
async fn a_line_with_an_isin_stores_it_upper_cased() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p", "totpRequired": false, "sessionBlob": "blob" }),
    )
    .await;
    answer(
        &sidecar,
        "/portfolio",
        json!({ "cashEur": n("0"), "positions": [
            { "isin": "us0378331005", "symbol": "AAPL", "name": "Apple", "quantity": n("2"), "buyingPrice": n("100"), "currentPrice": n("150") }
        ] }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({ "username": "u", "password": "p" }))
        .send()
        .await;

    assert_eq!(response.status, 200, "{}", response.text());
    let isin: Option<String> = picsou::db::query_scalar("SELECT isin FROM account_holding")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(isin.as_deref(), Some("US0378331005"));
}

#[tokio::test]
async fn sync_answers_the_account_and_an_expired_session_asks_to_reconnect() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p", "totpRequired": true }),
    )
    .await;
    answer(&sidecar, "/complete", json!({ "sessionBlob": "blob" })).await;
    answer(&sidecar, "/portfolio", portfolio()).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let initiated = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({ "username": "u", "password": "p" }))
        .send()
        .await;
    assert_eq!(
        initiated.json(),
        json!({ "processId": "p", "totpRequired": true })
    );
    client
        .post("/api/degiro/auth/complete")
        .json(&json!({ "processId": "p", "code": "123456" }))
        .send()
        .await;
    let synced = client.post("/api/degiro/sync").send().await;
    assert_eq!(synced.status, 200);
    assert_eq!(synced.json()["name"], "DEGIRO");
    assert_eq!(synced.json()["type"], "COMPTE_TITRES");

    sidecar.reset().await;
    fail(&sidecar, "/portfolio", 401, json!({})).await;
    let expired = client.post("/api/degiro/sync").send().await;
    assert_eq!(expired.status, 422);
    assert_eq!(
        expired.json()["detail"],
        "Your DEGIRO session has expired. Please reconnect from the DEGIRO page."
    );
    assert_eq!(
        client.get("/api/degiro/status").send().await.json()["status"],
        "REAUTH_REQUIRED"
    );
    let again = client.post("/api/degiro/sync").send().await;
    assert_eq!(again.status, 422, "refused before calling the sidecar");
}

#[tokio::test]
async fn a_login_approved_in_the_app_completes_without_a_code() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p", "totpRequired": false, "approvalRequired": true }),
    )
    .await;
    fail(&sidecar, "/complete", 401, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let initiated = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({ "username": "u", "password": "p" }))
        .send()
        .await;
    assert_eq!(
        initiated.json(),
        json!({ "processId": "p", "totpRequired": false, "approvalRequired": true })
    );
    let complete = || {
        client
            .post("/api/degiro/auth/complete")
            .json(&json!({ "processId": "p" }))
            .send()
    };
    let refused = complete().await;
    assert_eq!(refused.status, 422);
    assert_eq!(
        refused.json()["detail"],
        "The login was not approved in the DEGIRO app. Please try again."
    );

    sidecar.reset().await;
    fail(&sidecar, "/complete", 502, json!({})).await;
    assert_eq!(
        complete().await.json()["detail"],
        "DEGIRO verification did not complete. Please try again.",
        "a failure after the approval does not blame the member"
    );

    sidecar.reset().await;
    answer(&sidecar, "/complete", json!({ "sessionBlob": "blob" })).await;
    answer(&sidecar, "/portfolio", portfolio()).await;
    let approved = complete().await;
    assert_eq!(approved.status, 200, "{}", approved.text());
    assert_eq!(approved.json()["isActive"], true);
}

#[tokio::test]
async fn failures_carry_fixed_messages_and_no_code() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/initiate",
        400,
        json!({ "detail": "INVALID_CREDENTIALS" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let rejected = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({ "username": "u", "password": "p" }))
        .send()
        .await;
    let no_session = client.post("/api/degiro/sync").send().await;

    assert_eq!(rejected.status, 422);
    assert_eq!(
        rejected.json()["detail"],
        "DEGIRO authentication failed. Please check your credentials and try again."
    );
    assert!(rejected.json().get("code").is_none());
    assert_eq!(
        no_session.json()["detail"],
        "No DEGIRO session. Please connect from the DEGIRO page."
    );
}

#[tokio::test]
async fn status_and_clear_are_scoped_to_the_member() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p", "totpRequired": false, "sessionBlob": "blob" }),
    )
    .await;
    fail(&sidecar, "/portfolio", 503, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    client
        .post("/api/degiro/auth/initiate")
        .json(&json!({ "username": "u", "password": "p" }))
        .send()
        .await;
    let (other, _) = member(&app, "bob").await;

    assert_eq!(
        other.get("/api/degiro/status").send().await.json(),
        json!({ "isActive": false })
    );
    assert_eq!(other.delete("/api/degiro/session").send().await.status, 204);
    assert_eq!(count(&app, "SELECT count(*) FROM degiro_session").await, 1);
    assert_eq!(
        client.get("/api/degiro/status").send().await.json()["isActive"],
        true,
        "a failed first import keeps it"
    );
}

#[tokio::test]
async fn sync_fails_without_writing_when_fx_rate_is_missing() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({"processId": "p", "totpRequired": false, "sessionBlob": "blob"}),
    )
    .await;
    answer(&sidecar, "/portfolio", json!({
        "cashEur": n("100"),
        "cashBalances": [{"currency": "EUR", "amount": n("100")}],
        "positions": [
            {"isin": "", "symbol": "EURO", "name": "Euro Co", "currency": "EUR", "quantity": n("2"), "buyingPrice": n("50"), "currentPrice": n("75")},
            {"isin": "", "symbol": "ZERO", "name": "Closed", "currency": "ZZZ", "quantity": n("0"), "buyingPrice": n("1"), "currentPrice": n("1")}
        ]
    })).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    assert_eq!(
        client
            .post("/api/degiro/auth/initiate")
            .json(&json!({"username": "u", "password": "p"}))
            .send()
            .await
            .status,
        200
    );

    // Missing FX rate for a foreign position must fail and preserve the last known good state.
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", json!({
        "cashEur": n("100"),
        "cashBalances": [{"currency": "EUR", "amount": n("100")}],
        "positions": [{"isin": "", "symbol": "ACME", "name": "Acme", "currency": "USD", "quantity": n("5"), "buyingPrice": n("100"), "currentPrice": n("120")}]
    })).await;
    let failed_pos = client.post("/api/degiro/sync").send().await;
    assert_eq!(failed_pos.status, 422);
    assert!(
        failed_pos.json()["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("USD")
    );

    // Missing FX rate for a foreign cash pocket must fail the same way.
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", json!({
        "cashEur": n("100"),
        "cashBalances": [{"currency": "EUR", "amount": n("100")}, {"currency": "CHF", "amount": n("50")}],
        "positions": [
            {"isin": "", "symbol": "EURO", "name": "Euro Co", "currency": "EUR", "quantity": n("2"), "buyingPrice": n("50"), "currentPrice": n("75")},
            {"isin": "", "symbol": "ZERO", "name": "Closed", "currency": "ZZZ", "quantity": n("0"), "buyingPrice": n("1"), "currentPrice": n("1")}
        ]
    })).await;
    let failed_cash = client.post("/api/degiro/sync").send().await;
    assert_eq!(failed_cash.status, 422);
    assert!(
        failed_cash.json()["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("CHF")
    );

    let (balance, cash): (Decimal, Decimal) = picsou::db::query_as(
        "SELECT current_balance, cash_balance FROM account WHERE external_account_id = 'degiro-portfolio'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((balance, cash), (d("250"), d("100")));
    let tickers: Vec<String> =
        picsou::db::query_scalar("SELECT ticker FROM account_holding ORDER BY ticker")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(tickers, vec!["EURO"]);
}

#[tokio::test]
async fn a_first_import_without_an_fx_rate_answers_the_error_and_keeps_the_session() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({"processId": "p", "totpRequired": false, "sessionBlob": "blob"}),
    )
    .await;
    answer(&sidecar, "/portfolio", json!({
        "cashEur": n("100"),
        "cashBalances": [{"currency": "EUR", "amount": n("100")}],
        "positions": [{"isin": "", "symbol": "ACME", "name": "Acme", "currency": "USD", "quantity": n("5"), "buyingPrice": n("100"), "currentPrice": n("120")}]
    })).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({"username": "u", "password": "p"}))
        .send()
        .await;

    assert_eq!(response.status, 422, "{}", response.text());
    assert!(
        response.json()["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("USD")
    );
    let (status, last_error): (String, Option<String>) =
        picsou::db::query_as("SELECT status, last_error FROM degiro_session")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(status, "ACTIVE", "the login worked, so the session is kept");
    assert_eq!(last_error.as_deref(), Some("FIRST_IMPORT_FAILED"));
    let accounts: i64 = picsou::db::query_scalar("SELECT COUNT(*) FROM account")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(accounts, 0, "nothing is written without the rate");
}

#[tokio::test]
async fn an_isin_line_without_an_isin_quote_keeps_its_degiro_value() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p", "totpRequired": false, "sessionBlob": "blob" }),
    )
    .await;
    answer(
        &sidecar,
        "/portfolio",
        json!({
            "cashEur": n("50.00"),
            "positions": [
                {
                    "isin": "LU1829219390",
                    "symbol": "MULYF",
                    "name": "Amundi Euro Stoxx Banks",
                    "currency": "EUR",
                    "quantity": n("80"),
                    "buyingPrice": n("3.81"),
                    "currentPrice": n("4.41")
                }
            ]
        }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    // With no ISIN quote recorded, the DEGIRO provider value (80 * 4.41 = 352.80) stands.
    let init = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({ "username": "u", "password": "p" }))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());

    let account_id: i64 = picsou::db::query_scalar(
        "SELECT id FROM account WHERE external_account_id = 'degiro-portfolio'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let provider_value: Option<Decimal> = picsou::db::query_scalar(
        "SELECT provider_value_eur FROM account_holding WHERE account_id = $1",
    )
    .bind(account_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(provider_value, Some(d("352.80")));

    // Both single and batch holdings endpoints return the DEGIRO value.
    let single = client
        .get(&format!("/api/accounts/{account_id}/holdings"))
        .send()
        .await
        .json();
    let batch = client
        .get(&format!("/api/accounts/holdings?accountIds={account_id}"))
        .send()
        .await
        .json();
    assert_eq!(single, batch[account_id.to_string()]);
    assert_eq!(d(&single[0]["currentValueEur"].to_string()), d("352.80"));
    assert_eq!(d(&single[0]["costBasisEur"].to_string()), d("304.80"));

    // Live account valuation includes the provider-valued holding alongside cash (50 + 352.80).
    let accounts = client.get("/api/accounts").send().await.json();
    let degiro = accounts
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"].as_i64() == Some(account_id))
        .expect("DEGIRO account");
    assert_eq!(d(&degiro["currentBalanceEur"].to_string()), d("402.80"));
}

#[tokio::test]
async fn merged_legs_sum_their_own_provider_values_and_unpriced_legs_stay_none() {
    for (first, second) in [("100", "200"), ("200", "100")] {
        let sidecar = MockServer::start().await;
        answer(
            &sidecar,
            "/initiate",
            json!({ "processId": "p", "totpRequired": false, "sessionBlob": "blob" }),
        )
        .await;
        answer(
            &sidecar,
            "/portfolio",
            json!({
                "cashEur": n("0"),
                "positions": [
                    { "isin": "US0378331005", "symbol": "AAPL", "name": "Apple", "currency": "EUR", "quantity": n("5"), "buyingPrice": n("90"), "currentPrice": n(first) },
                    { "isin": "US0378331005", "symbol": "AAPL", "name": "Apple", "currency": "EUR", "quantity": n("5"), "buyingPrice": n("90"), "currentPrice": n(second) },
                    { "isin": "FR0000120271", "symbol": "TTE", "name": "TotalEnergies", "currency": "EUR", "quantity": n("3"), "buyingPrice": n("50"), "currentPrice": n("0") }
                ]
            }),
        )
        .await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, _) = admin(&app).await;

        let init = client
            .post("/api/degiro/auth/initiate")
            .json(&json!({ "username": "u", "password": "p" }))
            .send()
            .await;
        assert_eq!(init.status, 200, "{}", init.text());

        let balance: Decimal = picsou::db::query_scalar(
            "SELECT current_balance FROM account WHERE external_account_id = 'degiro-portfolio'",
        )
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        assert_eq!(balance, d("1500"), "prices {first} then {second}");

        let rows: Vec<(String, Decimal, Option<Decimal>)> = picsou::db::query_as(
            "SELECT ticker, quantity, provider_value_eur FROM account_holding ORDER BY ticker",
        )
        .fetch_all(&app.state.db)
        .await
        .unwrap();
        assert_eq!(
            rows,
            vec![
                ("FR0000120271".to_owned(), d("3"), None),
                ("US0378331005".to_owned(), d("10"), Some(d("1500"))),
            ],
            "prices {first} then {second}"
        );
    }
}

async fn connected(sidecar: &MockServer) -> (picsou::testing::TestApp, i64) {
    answer(
        sidecar,
        "/initiate",
        json!({"processId": "p", "totpRequired": false, "sessionBlob": "blob"}),
    )
    .await;
    answer(sidecar, "/portfolio", portfolio()).await;
    let app = app_with_sidecar(URL, sidecar).await;
    let (client, owner) = admin(&app).await;
    let response = client
        .post("/api/degiro/auth/initiate")
        .json(&json!({"username":"u","password":"p"}))
        .send()
        .await;
    assert_eq!(response.status, 200);
    sidecar.reset().await;
    (app, owner)
}

#[tokio::test]
async fn daily_sync_reuses_only_the_portfolio_session_and_stops_after_expiry() {
    use super::support::next_daily_sync;

    let sidecar = MockServer::start().await;
    let (app, owner) = connected(&sidecar).await;
    app.state.jobs.catch_up.tick(Some(&app.state)).await;
    assert!(sidecar.received_requests().await.unwrap().is_empty());
    let status_path = "/api/degiro/status";
    let initial = app.login_admin().await.get(status_path).send().await.json();
    fail(&sidecar, "/portfolio", 503, json!({})).await;
    next_daily_sync(&app).await;
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
    assert_eq!(
        app.login_admin().await.get(status_path).send().await.json(),
        initial
    );

    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        json!({"cashEur": 42,"positions":[]}),
    )
    .await;
    next_daily_sync(&app).await;
    let calls = sidecar.received_requests().await.unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].url.path(), "/portfolio");
    assert_eq!(
        calls[0].body_json::<serde_json::Value>().unwrap(),
        json!({"sessionBlob":"blob"})
    );
    let success = app.login_admin().await.get(status_path).send().await.json();
    assert_ne!(success["lastSyncedAt"], initial["lastSyncedAt"]);

    sidecar.reset().await;
    fail(&sidecar, "/portfolio", 401, json!({})).await;
    next_daily_sync(&app).await;
    next_daily_sync(&app).await;
    let expired = app.login_admin().await.get(status_path).send().await.json();
    assert_eq!(expired["status"], "REAUTH_REQUIRED");
    assert_eq!(expired["lastSyncedAt"], success["lastSyncedAt"]);
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
    let balances: Vec<(i64, Decimal)> =
        picsou::db::query_as("SELECT member_id, current_balance FROM account")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(balances, vec![(owner, d("42"))]);
}

#[tokio::test]
async fn an_old_portfolio_response_cannot_expire_or_overwrite_a_new_login() {
    use picsou::ledger::sidecar::SyncStatus;
    use std::time::Duration;
    use wiremock::matchers::{body_json, path};
    use wiremock::{Mock, ResponseTemplate};

    for code in [401, 200] {
        let sidecar = MockServer::start().await;
        let (app, owner) = connected(&sidecar).await;
        let client = app.login_admin().await;
        let in_flight = std::sync::Arc::new(tokio::sync::Notify::new());
        let signal = in_flight.clone();
        Mock::given(path("/portfolio"))
            .and(body_json(json!({"sessionBlob":"blob"})))
            .respond_with(move |_: &wiremock::Request| {
                signal.notify_one();
                ResponseTemplate::new(code)
                    .set_body_json(portfolio())
                    .set_delay(Duration::from_millis(500))
            })
            .mount(&sidecar)
            .await;
        answer(
            &sidecar,
            "/initiate",
            json!({"processId": "p", "totpRequired": false, "sessionBlob": "replacement"}),
        )
        .await;
        Mock::given(path("/portfolio"))
            .and(body_json(json!({"sessionBlob":"replacement"})))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"cashEur": 25,"positions":[]})),
            )
            .mount(&sidecar)
            .await;
        let (results, ()) = tokio::join!(
            picsou::sync::member_sync::resync_scheduled(&app.state, owner),
            async {
                tokio::time::timeout(Duration::from_secs(5), in_flight.notified())
                    .await
                    .unwrap();
                let response = client
                    .post("/api/degiro/auth/initiate")
                    .json(&json!({"username":"u","password":"p"}))
                    .send()
                    .await;
                assert_eq!(response.status, 200);
            }
        );
        let status = client.get("/api/degiro/status").send().await.json();
        assert_eq!(status["status"], "ACTIVE", "stale {code}");
        let balance: Decimal =
            picsou::db::query_scalar("SELECT current_balance FROM account WHERE member_id = $1")
                .bind(owner)
                .fetch_one(&app.state.db)
                .await
                .unwrap();
        assert_eq!(balance, d("25"), "stale {code}");
        let report = results.iter().find(|r| r.source == "degiro").unwrap();
        assert_eq!(report.status, SyncStatus::Skipped, "stale {code}");
    }
}
