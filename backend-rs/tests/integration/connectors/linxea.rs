//! LinxeaController and the Linxea sync over HTTP, the sidecar stubbed (LINXEA_AUTH_URL): the
//! login with the e-mail code or the remembered device, the stored credentials and the unattended
//! re-login, the contracts, their past valuations and their operations. Synthetic data only.

use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, check_kept_by_hand, count, d, fail, member, n, session_of,
    settle,
};

const URL: &str = "LINXEA_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Linxea;

fn operation(id: &str, date: &str, amount: &str, category: &str) -> Value {
    json!({ "externalId": id, "date": date, "amountEur": n(amount), "category": category, "label": format!("Op {id}") })
}

/// One assurance-vie contract: 600 in the euro fund and 500 in one fund, invested 1000.
fn contract(operations: Value) -> Value {
    json!({
        "externalId": "C-1", "product": "LinxeaVie", "name": "Linxea Vie", "insurer": "Insurer",
        "kind": "ASSURANCE_VIE", "balanceEur": n("1100"), "valuationDate": "2026-01-14",
        "valuationLineCount": 2, "paidInEur": n("1000"), "withdrawnEur": n("0"), "gainEur": n("100"),
        "openedOn": "2024-03-01", "recurring": { "amountEur": n("50"), "frequency": "MONTHLY" },
        "holdings": [
            { "code": "FONDS_EURO1", "isin": null, "label": "Fonds euro", "assetClass": "FONDS_EURO",
              "quantity": n("600"), "unitPrice": n("1"), "valueEur": n("600"), "euroFund": true,
              "navDate": null, "averagePurchasePrice": null },
            { "code": "FR0000000001", "isin": "FR0000000001", "label": "Fund", "assetClass": "STOCK",
              "quantity": n("5"), "unitPrice": n("100"), "valueEur": n("500"), "euroFund": false,
              "navDate": "2026-01-13", "averagePurchasePrice": n("80") }
        ],
        "balanceHistory": [
            { "date": "2025-10-01", "balanceEur": n("700") },
            { "date": "2025-12-01", "balanceEur": n("1000") },
            { "date": "2026-01-15", "balanceEur": n("1100") }
        ],
        "operations": operations
    })
}

fn portfolio(state: &str, operations: Value) -> Value {
    json!({ "sessionState": state, "contracts": [contract(operations)] })
}

fn recent_operations() -> Value {
    json!([
        operation("op-old", "2025-11-01", "200", "PAYMENTS"),
        operation("op-new", "2025-12-15", "100", "SCHEDULED_PAYMENTS"),
        operation("op-fee", "2025-12-20", "-2", "FEES")
    ])
}

/// /portfolio answers `body` to any session state.
async fn portfolio_answers(sidecar: &MockServer, body: Value) {
    answer(sidecar, "/portfolio", body).await;
}

/// Logs in through the e-mail code; `remember` as the box.
async fn login_with_code(
    app: &TestApp,
    client: &Client,
    sidecar: &MockServer,
    remember: bool,
) -> Value {
    answer(
        sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "EMAIL" }),
    )
    .await;
    answer(sidecar, "/complete", json!({ "sessionState": "state-1" })).await;
    let initiated = client
        .post("/api/linxea/auth/initiate")
        .json(&json!({ "login": "member@example.org", "password": "secret", "remember": remember }))
        .send()
        .await;
    assert_eq!(
        initiated.json(),
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "EMAIL" })
    );
    let completed = client
        .post("/api/linxea/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "123456" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    let body = completed.json();
    settle(app).await;
    body
}

async fn status(client: &Client) -> Value {
    client.get("/api/linxea/status").send().await.json()
}

async fn rows(app: &TestApp, sql: &str) -> Vec<(String, Decimal)> {
    picsou::db::query_as(sql)
        .fetch_all(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_login_imports_the_contract_its_supports_history_and_operations() {
    let sidecar = MockServer::start().await;
    portfolio_answers(&sidecar, portfolio("state-2", recent_operations())).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let completed = login_with_code(&app, &client, &sidecar, false).await;

    // The answer is the status read before the job could start.
    assert_eq!(completed["syncStatus"], "QUEUED", "{completed}");
    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "state-2"
    );
    assert!(session.encrypted_credentials.is_none());

    let account: (String, String, Decimal, Decimal, Decimal, String) = picsou::db::query_as(
        "SELECT CAST(type AS TEXT), provider, current_balance, provider_invested_eur, provider_paid_in_eur, CAST(scheduled_payment_cadence AS TEXT) \
         FROM account WHERE external_account_id = 'linxea_C-1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        account,
        (
            "ASSURANCE_VIE".into(),
            "Linxea".into(),
            d("1100"),
            d("1000"),
            d("1000"),
            "MONTHLY".into()
        )
    );
    let holdings: Vec<(String, Option<Decimal>)> =
        picsou::db::query_as("SELECT ticker, average_buy_in FROM account_holding ORDER BY ticker")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        holdings,
        vec![
            ("FR0000000001".into(), Some(d("80"))),
            ("LINXEA-FONDS_EURO1".into(), None)
        ]
    );
    // Past points carry today's invested amount minus the payments listed after them; today's
    // point is the sync's own, not the history's.
    let history = rows(
        &app,
        "SELECT CAST(date AS TEXT), invested_amount FROM balance_snapshot ORDER BY date",
    )
    .await;
    assert_eq!(
        history,
        vec![
            ("2025-10-01".into(), d("700")),
            ("2025-12-01".into(), d("900")),
            ("2026-01-15".into(), d("1000"))
        ]
    );
    let operations: Vec<(String, Decimal, bool, Option<String>)> = picsou::db::query_as(
        "SELECT external_id, amount, budget_neutral, CAST(tx_type AS TEXT) FROM \"transaction\" ORDER BY date",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        operations,
        vec![
            (
                "linxea:C-1:op-old".into(),
                d("200"),
                true,
                Some("DEPOSIT".into())
            ),
            (
                "linxea:C-1:op-new".into(),
                d("100"),
                true,
                Some("DEPOSIT".into())
            ),
            (
                "linxea:C-1:op-fee".into(),
                d("-2"),
                true,
                Some("FEE".into())
            ),
        ]
    );
}

#[tokio::test]
async fn a_mistyped_code_keeps_the_attempt_and_any_other_failure_ends_it() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "EMAIL" }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_partial_json(json!({ "code": "111111" })))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({ "detail": "INVALID_OTP" })))
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_partial_json(json!({ "code": "222222" })))
        .respond_with(
            ResponseTemplate::new(410).set_body_json(json!({ "detail": "AUTH_ATTEMPT_EXPIRED" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    client
        .post("/api/linxea/auth/initiate")
        .json(&json!({ "login": "member@example.org", "password": "secret", "remember": true }))
        .send()
        .await;
    let complete = |code: &'static str| {
        client
            .post("/api/linxea/auth/complete")
            .json(&json!({ "processId": "p-1", "code": code }))
            .send()
    };

    // A mistyped code keeps the attempt, so the panel asks for it again.
    assert_eq!(complete("111111").await.json()["code"], "INVALID_OTP");
    assert_eq!(
        complete("222222").await.json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    // The parked credentials went with the attempt: no second call reaches the sidecar.
    assert_eq!(
        complete("222222").await.json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
}

#[tokio::test]
async fn a_remembered_device_connects_without_a_code_and_remember_stores_the_credentials() {
    let sidecar = MockServer::start().await;
    portfolio_answers(&sidecar, portfolio("state-3", json!(null))).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    login_with_code(&app, &client, &sidecar, false).await;
    sidecar.reset().await;
    portfolio_answers(&sidecar, portfolio("state-3", json!(null))).await;
    // The second login sends the stored session (its device cookie) and needs no code.
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_partial_json(
            json!({ "sessionState": "state-3", "allowMfa": true }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "mfaRequired": false, "sessionState": "state-4" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;

    let initiated = client
        .post("/api/linxea/auth/initiate")
        .json(&json!({ "login": "member@example.org", "password": "secret", "remember": true }))
        .send()
        .await;
    assert_eq!(initiated.json(), json!({ "mfaRequired": false }));
    settle(&app).await;

    let after = status(&client).await;
    assert_eq!(after["credentialsRemembered"], true, "{after}");
    let stored = session_of(&app, BANK, member_id)
        .await
        .unwrap()
        .encrypted_credentials
        .unwrap();
    let plain = app.state.crypto.decrypt(&stored).unwrap();
    assert!(plain.contains("member@example.org"));
    assert!(!after.to_string().contains("secret"));
}

/// /portfolio refuses state-1 and answers state-2; /initiate answers the re-login with `relogin`.
async fn expiring_sidecar(relogin: ResponseTemplate) -> MockServer {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "EMAIL" }),
    )
    .await;
    answer(&sidecar, "/complete", json!({ "sessionState": "state-1" })).await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_partial_json(
            json!({ "sessionState": "state-1", "allowMfa": false }),
        ))
        .respond_with(relogin)
        .with_priority(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/portfolio"))
        .and(body_partial_json(json!({ "sessionState": "state-1" })))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/portfolio"))
        .and(body_partial_json(json!({ "sessionState": "state-2" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(portfolio("state-3", json!(null))))
        .mount(&sidecar)
        .await;
    sidecar
}

#[tokio::test]
async fn an_expired_session_logs_in_again_unattended_with_the_remembered_credentials() {
    let sidecar = expiring_sidecar(
        ResponseTemplate::new(200)
            .set_body_json(json!({ "mfaRequired": false, "sessionState": "state-2" })),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    login_with_code(&app, &client, &sidecar, true).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "state-3"
    );
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM account WHERE provider = 'Linxea'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn a_re_login_that_needs_a_code_waits_for_the_member_and_keeps_the_credentials() {
    // `allowMfa: false`: the sidecar sends no e-mail and answers without a process id.
    let sidecar = expiring_sidecar(
        ResponseTemplate::new(200)
            .set_body_json(json!({ "mfaRequired": true, "mfaType": "EMAIL" })),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/cancel"))
        .respond_with(ResponseTemplate::new(204))
        .expect(0)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    login_with_code(&app, &client, &sidecar, true).await;

    let after = status(&client).await;
    assert_eq!(after["lastSyncError"], "SESSION_EXPIRED", "{after}");
    assert_eq!(after["isActive"], false);
    assert_eq!(after["credentialsRemembered"], true);
}

#[tokio::test]
async fn rejected_remembered_credentials_are_cleared() {
    let sidecar = expiring_sidecar(
        ResponseTemplate::new(401).set_body_json(json!({ "detail": "INVALID_CREDENTIALS" })),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    login_with_code(&app, &client, &sidecar, true).await;

    let after = status(&client).await;
    assert_eq!(after["lastSyncError"], "INVALID_CREDENTIALS", "{after}");
    assert_eq!(after["credentialsRemembered"], false);
    assert!(
        session_of(&app, BANK, member_id)
            .await
            .unwrap()
            .encrypted_credentials
            .is_none()
    );
}

#[tokio::test]
async fn without_remembered_credentials_an_expired_session_waits_for_the_member() {
    let sidecar = expiring_sidecar(ResponseTemplate::new(500)).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    login_with_code(&app, &client, &sidecar, false).await;

    let after = status(&client).await;
    assert_eq!(after["lastSyncError"], "SESSION_EXPIRED", "{after}");
    assert_eq!(after["isActive"], false);
}

#[tokio::test]
async fn older_operations_linxea_no_longer_lists_are_kept_and_an_empty_list_deletes_nothing() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/portfolio"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(portfolio("state-1", recent_operations())),
        )
        .up_to_n_times(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    login_with_code(&app, &client, &sidecar, false).await;
    picsou::db::query("UPDATE \"transaction\" SET category = 'Mine', category_manual = true WHERE external_id = 'linxea:C-1:op-new'")
        .execute(&app.state.db)
        .await
        .unwrap();

    // The window moved: op-old fell out of it, op-fee inside it vanished, op-late is new.
    answer(
        &sidecar,
        "/portfolio",
        portfolio(
            "state-1",
            json!([
                operation("op-new", "2025-12-15", "100", "SCHEDULED_PAYMENTS"),
                operation("op-late", "2026-01-05", "100", "SCHEDULED_PAYMENTS")
            ]),
        ),
    )
    .await;
    client.post("/api/linxea/sync").send().await;
    settle(&app).await;
    let ids = |app: &TestApp| {
        let db = app.state.db.clone();
        async move {
            picsou::db::query_as::<(String, Option<String>)>(
                "SELECT external_id, category FROM \"transaction\" ORDER BY date",
            )
            .fetch_all(&db)
            .await
            .unwrap()
        }
    };
    assert_eq!(
        ids(&app).await,
        vec![
            ("linxea:C-1:op-old".into(), None),
            ("linxea:C-1:op-new".into(), Some("Mine".into())),
            ("linxea:C-1:op-late".into(), None),
        ]
    );

    sidecar.reset().await;
    answer(&sidecar, "/portfolio", portfolio("state-1", json!([]))).await;
    client.post("/api/linxea/sync").send().await;
    settle(&app).await;
    assert_eq!(ids(&app).await.len(), 3);
}

#[tokio::test]
async fn supports_that_miss_the_balance_write_nothing_but_keep_the_rotated_session() {
    let sidecar = MockServer::start().await;
    let mut body = portfolio("state-2", json!(null));
    body["contracts"][0]["balanceEur"] = n("5000");
    portfolio_answers(&sidecar, body).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    login_with_code(&app, &client, &sidecar, false).await;

    let after = status(&client).await;
    assert_eq!(after["lastSyncError"], "PORTFOLIO_INCOMPLETE", "{after}");
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM account WHERE provider = 'Linxea'"
        )
        .await,
        0
    );
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "state-2"
    );
}

#[tokio::test]
async fn another_member_cannot_complete_a_login_attempt() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "EMAIL" }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "sessionState": "x" })))
        .expect(0)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let (other, other_id) = member(&app, "other").await;
    client
        .post("/api/linxea/auth/initiate")
        .json(&json!({ "login": "member@example.org", "password": "secret" }))
        .send()
        .await;

    let stolen = other
        .post("/api/linxea/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "123456" }))
        .send()
        .await;

    assert_eq!(stolen.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    assert!(session_of(&app, BANK, other_id).await.is_none());
}

#[tokio::test]
async fn a_failed_sidecar_answer_is_reported_with_its_code() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/initiate",
        401,
        json!({ "detail": "INVALID_CREDENTIALS" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let refused = client
        .post("/api/linxea/auth/initiate")
        .json(&json!({ "login": "member@example.org", "password": "wrong" }))
        .send()
        .await;

    assert_eq!(refused.json()["code"], "INVALID_CREDENTIALS");
    assert_eq!(status(&client).await["isActive"], false);
}

#[tokio::test]
async fn disconnecting_cancels_a_parked_login_and_forgets_the_session_and_credentials() {
    let sidecar = MockServer::start().await;
    portfolio_answers(&sidecar, portfolio("state-2", json!(null))).await;
    Mock::given(method("POST"))
        .and(path("/cancel"))
        .and(body_partial_json(json!({ "processId": "p-1" })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    login_with_code(&app, &client, &sidecar, true).await;
    assert!(
        session_of(&app, BANK, member_id)
            .await
            .unwrap()
            .encrypted_credentials
            .is_some()
    );
    // A second login waits for its code when the member disconnects.
    client
        .post("/api/linxea/auth/initiate")
        .json(&json!({ "login": "member@example.org", "password": "secret", "remember": true }))
        .send()
        .await;

    let cleared = client.delete("/api/linxea/session").send().await;

    assert_eq!(cleared.status, 204, "{}", cleared.text());
    assert!(session_of(&app, BANK, member_id).await.is_none());
    let after = status(&client).await;
    assert_eq!(after["isActive"], false);
    assert_eq!(after["credentialsRemembered"], false);
    let late = client
        .post("/api/linxea/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "123456" }))
        .send()
        .await;
    assert_eq!(late.json()["code"], "AUTH_ATTEMPT_EXPIRED");
}

#[tokio::test]
async fn deleting_the_last_linxea_account_forgets_a_parked_login() {
    let sidecar = MockServer::start().await;
    portfolio_answers(&sidecar, portfolio("state-2", json!(null))).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    login_with_code(&app, &client, &sidecar, true).await;
    let account_id: i64 = picsou::db::query_scalar(
        "SELECT id FROM account WHERE member_id = $1 AND external_account_id = 'linxea_C-1'",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let before_gen = app.state.connectors.linxea_logins.generation(member_id);
    // A second login waits for its code when the member deletes their last synced Linxea account.
    let initiated = client
        .post("/api/linxea/auth/initiate")
        .json(&json!({ "login": "member@example.org", "password": "secret", "remember": true }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());

    let deleted = client
        .delete(&format!("/api/accounts/{account_id}"))
        .send()
        .await;

    assert_eq!(deleted.status, 204, "{}", deleted.text());
    assert!(session_of(&app, BANK, member_id).await.is_none());
    assert!(app.state.connectors.linxea_logins.generation(member_id) > before_gen);
    let late = client
        .post("/api/linxea/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "123456" }))
        .send()
        .await;
    assert_eq!(late.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let sidecar = MockServer::start().await;
    portfolio_answers(&sidecar, portfolio("state-2", recent_operations())).await;
    check_kept_by_hand(BANK, URL, "/api/linxea", &sidecar, "linxea_C-1").await;
}
