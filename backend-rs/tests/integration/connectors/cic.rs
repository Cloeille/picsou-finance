//! CicController and CicSyncService over HTTP, the sidecar stubbed.

mod selection;

use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, assert_left_alone, balances, count, d, edit_account, fail,
    keep_by_hand, member, n, seed_account, session_of, settle,
};

const URL: &str = "CIC_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Cic;
const LOGIN: &str = "12345678";

fn account(id: &str, kind: &str, balance: &str) -> Value {
    json!({ "externalId": id, "name": format!("Compte {id}"), "type": kind,
            "balanceEur": n(balance), "snapshotComplete": true })
}

fn listing(accounts: Vec<Value>, categories: &[&str]) -> Value {
    json!({ "accounts": accounts, "categoriesRead": categories })
}

async fn status(client: &Client) -> Value {
    client.get("/api/cic/status").send().await.json()
}

/// A typed login answered by a mobile confirmation, then the first import.
async fn login(sidecar: &MockServer, app: &TestApp, client: &Client) {
    answer(
        sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
    )
    .await;
    answer(sidecar, "/complete", json!({ "sessionState": "state-1" })).await;
    let initiated = client
        .post("/api/cic/auth/initiate")
        .json(&json!({ "login": LOGIN, "password": "secret" }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());
    assert_eq!(
        initiated.json(),
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" })
    );
    let completed = client
        .post("/api/cic/auth/complete")
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    settle(app).await;
}

async fn insert_account(app: &TestApp, member_id: i64, id: &str, kind: &str, balance: &str) {
    picsou::db::query(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color) VALUES ($1, $2, $3::account_type, 'CIC', 'EUR', $4, $5, false, '#000')",
    )
    .bind(member_id)
    .bind(id)
    .bind(kind)
    .bind(d(balance))
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();
}

/// Stores a session with stored credentials, as a completed login leaves it.
async fn store_with_credentials(app: &TestApp, member_id: i64, plain_state: &str) {
    store_credentials(
        app,
        member_id,
        plain_state,
        json!({ "login": LOGIN, "password": "secret" }),
    )
    .await;
}

/// The same for a Crédit Mutuel login, or any other stored credentials.
async fn store_credentials(app: &TestApp, member_id: i64, plain_state: &str, credentials: Value) {
    let state = app.state.crypto.encrypt(plain_state).unwrap();
    let credentials = app.state.crypto.encrypt(&credentials.to_string()).unwrap();
    picsou::db::query(
        "INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials, last_validated_at, \
         is_active, sync_status) VALUES ('CIC', $1, $2, $3, now(), true, 'IDLE')",
    )
    .bind(member_id)
    .bind(state)
    .bind(credentials)
    .execute(&app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn status_without_a_session_is_inactive_and_cannot_reconnect() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    assert_eq!(
        status(&client).await,
        json!({ "isActive": false, "syncStatus": "IDLE", "canReconnect": false })
    );
}

#[tokio::test]
async fn a_confirmed_login_stores_the_credentials_and_imports_each_account_with_its_type() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts/listing",
        listing(
            vec![
                account("1001", "CHECKING", "1234.56"),
                account("cic_2002", "LIVRET_A", "5000.00"),
            ],
            &["CHECKING", "SAVINGS"],
        ),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    login(&sidecar, &app, &client).await;

    let session = session_of(&app, BANK, member_id).await.expect("session");
    let credentials = app
        .state
        .crypto
        .decrypt(session.encrypted_credentials.as_deref().unwrap())
        .unwrap();
    let parsed: Value = serde_json::from_str(&credentials).unwrap();
    assert_eq!(parsed, json!({ "login": LOGIN, "password": "secret" }));
    let current = status(&client).await;
    assert_eq!(current["syncStatus"], "SUCCESS");
    assert_eq!(current["canReconnect"], true);
    let rows: Vec<(String, String, String, Decimal, Option<Decimal>, bool)> = picsou::db::query_as(
        "SELECT external_account_id, type::text, color, current_balance, cash_balance, is_manual FROM account \
         ORDER BY external_account_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "cic_cic_1001".into(),
                "CHECKING".into(),
                "#ec4899".into(),
                d("1234.56"),
                None,
                false
            ),
            (
                "cic_cic_2002".into(),
                "LIVRET_A".into(),
                "#f59e0b".into(),
                d("5000.00"),
                None,
                false
            ),
        ]
    );
    assert_eq!(
        count(&app, "SELECT count(*) FROM balance_snapshot").await,
        2
    );
}

#[tokio::test]
async fn an_account_type_outside_current_and_savings_fails_the_import() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts/listing",
        listing(vec![account("1", "PEA", "10")], &["SAVINGS"]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    login(&sidecar, &app, &client).await;

    let current = status(&client).await;
    assert_eq!(current["syncStatus"], "FAILED");
    assert_eq!(current["lastSyncError"], "INVALID_DATA");
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 0);
}

#[tokio::test]
async fn every_invalid_listing_is_refused_whole() {
    let cases = [
        (
            json!({ "accounts": [], "categoriesRead": ["SAVINGS"] }),
            "PORTFOLIO_INCOMPLETE",
        ),
        (
            json!({ "categoriesRead": ["SAVINGS"] }),
            "PORTFOLIO_INCOMPLETE",
        ),
        (
            listing(
                vec![
                    json!({ "externalId": "1", "name": "A", "type": "CHECKING", "balanceEur": n("1"),
                             "snapshotComplete": false }),
                ],
                &["CHECKING"],
            ),
            "PORTFOLIO_INCOMPLETE",
        ),
        (
            listing(
                vec![
                    account("1", "CHECKING", "1"),
                    account("cic_1", "CHECKING", "2"),
                ],
                &["CHECKING"],
            ),
            "INVALID_DATA",
        ),
        (
            listing(
                vec![
                    json!({ "externalId": " ", "type": "CHECKING", "balanceEur": n("1"),
                                 "snapshotComplete": true }),
                ],
                &[],
            ),
            "INVALID_DATA",
        ),
        (
            listing(
                vec![json!({ "externalId": "1", "type": "CHECKING", "snapshotComplete": true })],
                &[],
            ),
            "INVALID_DATA",
        ),
        (
            listing(
                vec![
                    json!({ "externalId": "1", "type": "NOT_A_TYPE", "balanceEur": n("1"),
                                 "snapshotComplete": true }),
                ],
                &[],
            ),
            "INVALID_DATA",
        ),
        (json!({ "accounts": [null] }), "INTERNAL_ERROR"),
    ];
    for (body, code) in cases {
        let sidecar = MockServer::start().await;
        answer(&sidecar, "/accounts/listing", body.clone()).await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        insert_account(&app, member_id, "cic_old", "CHECKING", "42").await;

        login(&sidecar, &app, &client).await;

        let current = status(&client).await;
        assert_eq!(current["lastSyncError"], code, "{body}");
        assert_eq!(
            balances(&app).await,
            vec![("cic_old".into(), d("42"))],
            "{body}"
        );
    }
}

#[tokio::test]
async fn an_older_sidecar_without_the_listing_route_is_read_from_its_bare_list() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/accounts/listing",
        404,
        json!({ "detail": "Not Found" }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .and(body_partial_json(json!({ "sessionState": "state-1" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!([account("1", "LIVRET_A", "10")])),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    // No tables reported: the categories of the returned accounts decide what may close.
    insert_account(&app, member_id, "cic_gone", "LDDS", "20").await;
    insert_account(&app, member_id, "cic_checking", "CHECKING", "30").await;

    login(&sidecar, &app, &client).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        balances(&app).await,
        vec![
            ("cic_checking".into(), d("30")),
            ("cic_cic_1".into(), d("10")),
            ("cic_gone".into(), d("0")),
        ]
    );
}

#[tokio::test]
async fn another_error_status_of_the_listing_does_not_fall_back() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/accounts/listing", 503, json!({})).await;
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(0)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    login(&sidecar, &app, &client).await;

    assert_eq!(
        status(&client).await["lastSyncError"],
        "UPSTREAM_UNAVAILABLE"
    );
}

#[tokio::test]
async fn an_unlisted_account_closes_at_zero_only_when_its_table_was_read() {
    let sidecar = MockServer::start().await;
    // The savings table was read and is empty; the current-account table is missing.
    answer(
        &sidecar,
        "/accounts/listing",
        listing(vec![account("1", "CHECKING", "10")], &["SAVINGS"]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(&app, member_id, "cic_livret", "LIVRET_A", "500").await;
    insert_account(&app, member_id, "cic_other_checking", "CHECKING", "70").await;
    insert_account(&app, member_id, "cic_zero", "LEP", "0").await;
    insert_account(&app, member_id, "foreign", "SAVINGS", "9").await;

    login(&sidecar, &app, &client).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        balances(&app).await,
        vec![
            ("cic_cic_1".into(), d("10")),
            ("cic_livret".into(), d("0")),
            ("cic_other_checking".into(), d("70")),
            ("cic_zero".into(), d("0")),
            ("foreign".into(), d("9")),
        ]
    );
    let closed_snapshot: Decimal = picsou::db::query_scalar(
        "SELECT s.balance FROM balance_snapshot s JOIN account a ON a.id = s.account_id \
         WHERE a.external_account_id = 'cic_livret'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(closed_snapshot, Decimal::ZERO);
    assert_eq!(
        count(&app, "SELECT count(*) FROM balance_snapshot").await,
        2,
        "the zero balance already closed is left alone"
    );
}

#[tokio::test]
async fn a_soft_deleted_account_is_not_resurrected() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts/listing",
        listing(vec![account("1", "CHECKING", "10")], &["CHECKING"]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(&app, member_id, "cic_1", "CHECKING", "5").await;
    picsou::db::query("UPDATE account SET deleted_at = now()")
        .execute(&app.state.db)
        .await
        .unwrap();

    login(&sidecar, &app, &client).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    assert_eq!(balances(&app).await, vec![("cic_1".into(), d("5"))]);
}

#[tokio::test]
async fn an_expired_session_logs_in_again_with_the_stored_credentials_and_the_previous_session() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/accounts/listing"))
        .and(body_partial_json(json!({ "sessionState": "state-1" })))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/accounts/listing"))
        .and(body_partial_json(json!({ "sessionState": "state-2" })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(listing(vec![account("1", "CHECKING", "10")], &["CHECKING"])),
        )
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_partial_json(json!({
            "unattended": true, "login": LOGIN, "password": "secret", "sessionState": "state-1"
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "mfaRequired": false, "sessionState": "state-2" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "state-1").await;

    let queued = client.post("/api/cic/sync").send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    assert_eq!(queued.json()["syncStatus"], "QUEUED");
    settle(&app).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "state-2"
    );
}

#[tokio::test]
async fn a_re_login_that_asks_for_a_new_confirmation_asks_the_saver_to_reconnect() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/accounts/listing",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_partial_json(json!({ "unattended": true })))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({ "mfaRequired": true, "processId": "p-2", "mfaType": "APP_PUSH" }),
        ))
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "state-1").await;

    client.post("/api/cic/sync").send().await;
    settle(&app).await;

    let current = status(&client).await;
    assert_eq!(current["isActive"], false);
    assert_eq!(current["lastSyncError"], "SESSION_EXPIRED");
    assert_eq!(
        current["canReconnect"], true,
        "the saver can reconnect from the stored login"
    );
}

#[tokio::test]
async fn an_expired_session_without_stored_credentials_does_not_try_to_log_in() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/accounts/listing",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    super::support::store_session(&app, BANK, member_id, "state-1").await;

    client.post("/api/cic/sync").send().await;
    settle(&app).await;

    assert_eq!(status(&client).await["lastSyncError"], "SESSION_EXPIRED");
}

#[tokio::test]
async fn a_rejected_stored_password_is_forgotten_so_it_is_not_replayed_daily() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/accounts/listing",
        401,
        json!({ "detail": "INVALID_CREDENTIALS" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "state-1").await;

    client.post("/api/cic/sync").send().await;
    settle(&app).await;

    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert!(session.encrypted_credentials.is_none());
    assert!(!session.active);
    assert_eq!(status(&client).await["canReconnect"], false);
}

#[tokio::test]
async fn a_reconnection_refused_for_an_unknown_reason_leaves_the_session_as_it_was() {
    let sidecar = MockServer::start().await;
    let refused = json!({ "detail": "ACTION_REQUIRED" });
    fail(&sidecar, "/initiate", 401, refused).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "state-1").await;

    let response = client.post("/api/cic/auth/reconnect").send().await;

    assert_eq!(response.json()["code"], "ACTION_REQUIRED");
    let current = status(&client).await;
    assert_eq!(current["isActive"], true);
    assert_eq!(current["canReconnect"], true);
}

#[tokio::test]
async fn a_first_login_sends_no_previous_session_and_a_later_one_replays_it() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "SMS" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let body = json!({ "login": LOGIN, "password": "secret" });

    client
        .post("/api/cic/auth/initiate")
        .json(&body)
        .send()
        .await;
    store_with_credentials(&app, member_id, "{\"cookies\":[]}").await;
    client
        .post("/api/cic/auth/initiate")
        .json(&body)
        .send()
        .await;

    let requests = sidecar.received_requests().await.unwrap();
    let bodies: Vec<Value> = requests.iter().map(|r| r.body_json().unwrap()).collect();
    assert_eq!(bodies[0], json!({ "login": LOGIN, "password": "secret" }));
    assert_eq!(
        bodies[1],
        json!({ "login": LOGIN, "password": "secret", "sessionState": "{\"cookies\":[]}" })
    );
}

#[tokio::test]
async fn a_login_the_device_is_remembered_for_stores_the_session_at_once() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": null, "mfaRequired": false, "mfaType": null, "sessionState": "s" }),
    )
    .await;
    answer(
        &sidecar,
        "/accounts/listing",
        listing(vec![account("1", "CHECKING", "10")], &["CHECKING"]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/cic/auth/initiate")
        .json(&json!({ "login": LOGIN, "password": "secret" }))
        .send()
        .await;
    settle(&app).await;

    assert_eq!(response.json(), json!({ "mfaRequired": false }));
    let current = status(&client).await;
    assert_eq!(current["syncStatus"], "SUCCESS");
    assert_eq!(current["canReconnect"], true);
}

#[tokio::test]
async fn a_reconnection_uses_the_stored_credentials_and_the_previous_session() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_partial_json(
            json!({ "login": LOGIN, "password": "secret", "sessionState": "state-1" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({ "processId": "p1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
        ))
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "state-1").await;

    let response = client.post("/api/cic/auth/reconnect").send().await;

    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(
        response.json(),
        json!({ "processId": "p1", "mfaRequired": true, "mfaType": "APP_PUSH" })
    );
    let sent: Value = sidecar.received_requests().await.unwrap()[0]
        .body_json()
        .unwrap();
    assert!(
        sent.get("unattended").is_none(),
        "the saver is there to approve"
    );
}

#[tokio::test]
async fn a_reconnection_without_stored_credentials_asks_the_saver_to_type_them() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let none = client.post("/api/cic/auth/reconnect").send().await;
    super::support::store_session(&app, BANK, member_id, "state-1").await;
    let without = client.post("/api/cic/auth/reconnect").send().await;
    picsou::db::query("UPDATE sidecar_session SET encrypted_credentials = 'garbage'")
        .execute(&app.state.db)
        .await
        .unwrap();
    let unreadable = client.post("/api/cic/auth/reconnect").send().await;

    for (response, detail) in [
        (none, "No stored CIC credentials"),
        (without, "No stored CIC credentials"),
        (unreadable, "Stored CIC credentials are unreadable"),
    ] {
        assert_eq!(response.status, 422);
        assert_eq!(response.json()["code"], "SESSION_EXPIRED");
        assert_eq!(response.json()["detail"], detail);
    }
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_password_rejected_during_a_reconnection_requires_new_credentials() {
    for active in [true, false] {
        let sidecar = MockServer::start().await;
        fail(
            &sidecar,
            "/initiate",
            401,
            json!({ "detail": "INVALID_CREDENTIALS" }),
        )
        .await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        store_with_credentials(&app, member_id, "state-1").await;
        if !active {
            picsou::db::query(
                "UPDATE sidecar_session SET is_active = false, sync_status = 'FAILED', \
                 last_sync_error = 'SESSION_EXPIRED'",
            )
            .execute(&app.state.db)
            .await
            .unwrap();
        }

        let rejected = client.post("/api/cic/auth/reconnect").send().await;

        assert_eq!(rejected.json()["code"], "INVALID_CREDENTIALS");
        assert_eq!(
            rejected.json()["detail"],
            "CIC rejected the customer number or password, or locked the access"
        );
        let current = status(&client).await;
        assert_eq!(current["isActive"], false);
        assert_eq!(current["canReconnect"], false);
        assert_eq!(current["syncStatus"], "FAILED");
        assert_eq!(current["lastSyncError"], "INVALID_CREDENTIALS");
        let again = client.post("/api/cic/auth/reconnect").send().await;
        assert_eq!(again.json()["code"], "SESSION_EXPIRED");
        assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_transient_reconnection_failure_keeps_the_stored_credentials() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/initiate", 503, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "state-1").await;

    let response = client.post("/api/cic/auth/reconnect").send().await;

    assert_eq!(response.json()["code"], "UPSTREAM_UNAVAILABLE");
    let current = status(&client).await;
    assert_eq!(current["canReconnect"], true);
    assert_eq!(current["isActive"], true);
}

#[tokio::test]
async fn a_mistyped_sms_code_keeps_the_attempt_for_the_next_try() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p4", "mfaRequired": true, "mfaType": "SMS" }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_partial_json(
            json!({ "processId": "p4", "code": "000000" }),
        ))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({ "detail": "INVALID_OTP" })))
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_partial_json(
            json!({ "processId": "p4", "code": "123456" }),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "sessionState": "cookies" })),
        )
        .mount(&sidecar)
        .await;
    fail(&sidecar, "/accounts/listing", 503, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    client
        .post("/api/cic/auth/initiate")
        .json(&json!({ "login": LOGIN, "password": "secret" }))
        .send()
        .await;

    let wrong = client
        .post("/api/cic/auth/complete")
        .json(&json!({ "processId": "p4", "code": "000000" }))
        .send()
        .await;
    assert_eq!(wrong.json()["code"], "INVALID_OTP");
    assert_eq!(wrong.json()["detail"], "CIC rejected the SMS code");
    assert!(session_of(&app, BANK, member_id).await.is_none());
    let right = client
        .post("/api/cic/auth/complete")
        .json(&json!({ "processId": "p4", "code": "123456" }))
        .send()
        .await;
    settle(&app).await;

    assert_eq!(right.status, 200, "{}", right.text());
    assert_eq!(right.json()["canReconnect"], true);
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert!(session.encrypted_credentials.is_some());
    let replay = client
        .post("/api/cic/auth/complete")
        .json(&json!({ "processId": "p4", "code": "123456" }))
        .send()
        .await;
    assert_eq!(
        replay.json()["code"],
        "AUTH_ATTEMPT_EXPIRED",
        "an attempt completes only once"
    );
}

#[tokio::test]
async fn completing_an_unknown_foreign_cleared_or_expired_attempt_never_reaches_the_sidecar() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "sessionState": "s" })))
        .expect(0)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let (other, _) = member(&app, "bob").await;
    let initiate = || async {
        client
            .post("/api/cic/auth/initiate")
            .json(&json!({ "login": LOGIN, "password": "secret" }))
            .send()
            .await;
    };
    let complete = |who: &Client, process_id: &str| {
        who.post("/api/cic/auth/complete")
            .json(&json!({ "processId": process_id }))
            .send()
    };

    initiate().await;
    let foreign = complete(&other, "p-1").await;
    let unknown = complete(&client, "nope").await;
    other.delete("/api/cic/session").send().await;
    client.delete("/api/cic/session").send().await;
    let cleared = complete(&client, "p-1").await;
    initiate().await;
    app.clock.advance(std::time::Duration::from_secs(600));
    let expired = complete(&client, "p-1").await;

    for response in [foreign, unknown, cleared, expired] {
        assert_eq!(response.status, 422);
        assert_eq!(response.json()["code"], "AUTH_ATTEMPT_EXPIRED");
        assert_eq!(
            response.json()["detail"],
            "CIC authentication attempt expired"
        );
    }
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn sync_without_a_session_or_with_an_expired_one_asks_to_reconnect() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let none = client.post("/api/cic/sync").send().await;
    store_with_credentials(&app, member_id, "s").await;
    picsou::db::query("UPDATE sidecar_session SET is_active = false")
        .execute(&app.state.db)
        .await
        .unwrap();
    let expired = client.post("/api/cic/sync").send().await;

    assert_eq!(none.status, 422);
    assert_eq!(none.json()["code"], "SESSION_EXPIRED");
    assert_eq!(
        none.json()["detail"],
        "No active CIC session. Please reconnect."
    );
    assert_eq!(
        expired.json()["detail"],
        "The CIC session expired. Please reconnect."
    );
}

#[tokio::test]
async fn status_reconnect_and_clear_use_only_the_current_member() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let (other, _) = member(&app, "bob").await;
    store_with_credentials(&app, member_id, "s").await;

    assert_eq!(status(&other).await["canReconnect"], false);
    assert_eq!(
        other.post("/api/cic/auth/reconnect").send().await.json()["code"],
        "SESSION_EXPIRED"
    );
    assert_eq!(other.delete("/api/cic/session").send().await.status, 204);
    assert_eq!(status(&client).await["canReconnect"], true);
    assert_eq!(client.delete("/api/cic/session").send().await.status, 204);
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn the_scheduled_resync_asks_for_reauthentication_once_the_session_is_gone() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (_, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "s").await;
    picsou::db::query(
        "UPDATE sidecar_session SET is_active = false, sync_status = 'FAILED', last_sync_error = 'SESSION_EXPIRED'",
    )
    .execute(&app.state.db)
    .await
    .unwrap();

    let result = picsou::connectors::cic::resync_reporting(&app.state, member_id).await;

    assert_eq!(
        result.status,
        picsou::ledger::sidecar::SyncStatus::NeedsReauth
    );
}

#[tokio::test]
async fn validation_and_the_three_budgets() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let bad_code = client
        .post("/api/cic/auth/complete")
        .json(&json!({ "processId": "p", "code": "12a4" }))
        .send()
        .await;
    assert_eq!(bad_code.status, 422);
    assert_eq!(bad_code.json()["errors"]["code"], r#"must match "\d{4,8}""#);
    let bad_login = client
        .post("/api/cic/auth/initiate")
        .json(&json!({ "login": "x".repeat(101), "password": " " }))
        .send()
        .await;
    assert_eq!(bad_login.status, 422);
    assert_eq!(
        bad_login.json()["errors"]["login"],
        "size must be between 0 and 100"
    );
    assert_eq!(bad_login.json()["errors"]["password"], "must not be blank");

    // Initiate and reconnect share the five-attempt budget; validation spends none of it.
    for attempt in 0..5 {
        let response = if attempt % 2 == 0 {
            client
                .post("/api/cic/auth/initiate")
                .json(&json!({ "login": LOGIN, "password": "secret" }))
                .send()
                .await
        } else {
            client.post("/api/cic/auth/reconnect").send().await
        };
        assert_eq!(response.status, 422, "attempt {attempt}");
    }
    let initiate = client
        .post("/api/cic/auth/initiate")
        .json(&json!({ "login": LOGIN, "password": "secret" }))
        .send()
        .await;
    let reconnect = client.post("/api/cic/auth/reconnect").send().await;
    for response in [initiate, reconnect] {
        assert_eq!(response.status, 429);
        assert_eq!(
            response.json()["detail"],
            "Too many CIC authentication attempts. Please wait before retrying."
        );
    }
    for _ in 0..10 {
        let response = client
            .post("/api/cic/auth/complete")
            .json(&json!({ "processId": "p" }))
            .send()
            .await;
        assert_eq!(response.status, 422);
    }
    let limited = client
        .post("/api/cic/auth/complete")
        .json(&json!({ "processId": "p" }))
        .send()
        .await;
    assert_eq!(limited.status, 429);
    assert_eq!(
        client.post("/api/cic/sync").send().await.status,
        422,
        "the sync budget is separate"
    );
}

#[tokio::test]
async fn startup_recovery_fails_in_flight_syncs() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "s").await;
    picsou::db::query("UPDATE sidecar_session SET sync_status = 'RUNNING'")
        .execute(&app.state.db)
        .await
        .unwrap();

    let recovered = picsou::connectors::cic::recover_interrupted_syncs(&app.state)
        .await
        .unwrap();

    assert_eq!(recovered, 1);
    let current = status(&client).await;
    assert_eq!(current["syncStatus"], "FAILED");
    assert_eq!(current["lastSyncError"], "INTERNAL_ERROR");
}

const CREDIT_MUTUEL: &str = "CREDIT_MUTUEL";

/// A sidecar route that only answers a body naming Crédit Mutuel, and must be called once.
async fn answer_credit_mutuel(sidecar: &MockServer, route: &str, also: Value, body: Value) {
    Mock::given(method("POST"))
        .and(path(route))
        .and(body_partial_json(json!({ "bank": CREDIT_MUTUEL })))
        .and(body_partial_json(also))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .expect(1)
        .mount(sidecar)
        .await;
}

async fn providers(app: &TestApp) -> Vec<(String, String)> {
    picsou::db::query_as(
        "SELECT external_account_id, provider FROM account ORDER BY external_account_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn stored_credentials(app: &TestApp, member_id: i64) -> Value {
    let session = session_of(app, BANK, member_id).await.expect("session");
    let plain = app
        .state
        .crypto
        .decrypt(&session.encrypted_credentials.expect("credentials"))
        .unwrap();
    serde_json::from_str(&plain).unwrap()
}

#[tokio::test]
async fn a_credit_mutuel_login_names_its_site_to_the_sidecar_and_its_accounts_after_it() {
    let sidecar = MockServer::start().await;
    answer_credit_mutuel(
        &sidecar,
        "/initiate",
        json!({ "login": LOGIN, "password": "secret" }),
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
    )
    .await;
    answer_credit_mutuel(
        &sidecar,
        "/complete",
        json!({ "processId": "p-1" }),
        json!({ "sessionState": "state-1" }),
    )
    .await;
    answer_credit_mutuel(
        &sidecar,
        "/accounts/listing",
        json!({ "sessionState": "state-1" }),
        listing(
            vec![
                account("1001", "CHECKING", "1234.56"),
                account("2002", "LIVRET_A", "5000.00"),
            ],
            &["CHECKING", "SAVINGS"],
        ),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let initiated = client
        .post("/api/cic/auth/initiate")
        .json(&json!({ "login": LOGIN, "password": "secret", "bank": CREDIT_MUTUEL }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());
    let completed = client
        .post("/api/cic/auth/complete")
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    settle(&app).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        providers(&app).await,
        vec![
            ("cic_credit_mutuel_1001".into(), "Crédit Mutuel".into()),
            ("cic_credit_mutuel_2002".into(), "Crédit Mutuel".into()),
        ]
    );
    assert_eq!(
        stored_credentials(&app, member_id).await,
        json!({ "login": LOGIN, "password": "secret", "bank": CREDIT_MUTUEL })
    );
}

/// The Python sidecar refuses a field it does not know, and a session stored before Crédit
/// Mutuel has no site: a CIC login stays exactly what it was.
#[tokio::test]
async fn a_cic_login_neither_sends_nor_stores_a_site() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts/listing",
        listing(vec![account("1", "CHECKING", "5")], &["CHECKING"]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    login(&sidecar, &app, &client).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    for request in sidecar.received_requests().await.expect("recorded") {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert!(body.get("bank").is_none(), "{}", request.url.path());
    }
    assert_eq!(
        stored_credentials(&app, member_id).await,
        json!({ "login": LOGIN, "password": "secret" })
    );
}

#[tokio::test]
async fn an_expired_credit_mutuel_session_logs_in_again_at_credit_mutuel() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/accounts/listing"))
        .and(body_partial_json(
            json!({ "sessionState": "state-1", "bank": CREDIT_MUTUEL }),
        ))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    answer_credit_mutuel(
        &sidecar,
        "/initiate",
        json!({ "unattended": true, "login": LOGIN, "password": "secret", "sessionState": "state-1" }),
        json!({ "mfaRequired": false, "sessionState": "state-2" }),
    )
    .await;
    answer_credit_mutuel(
        &sidecar,
        "/accounts/listing",
        json!({ "sessionState": "state-2" }),
        listing(vec![account("1", "LIVRET_A", "10")], &["SAVINGS"]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_credentials(
        &app,
        member_id,
        "state-1",
        json!({ "login": LOGIN, "password": "secret", "bank": CREDIT_MUTUEL }),
    )
    .await;

    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
}

#[tokio::test]
async fn a_reconnection_goes_to_the_site_of_the_stored_credentials() {
    let sidecar = MockServer::start().await;
    answer_credit_mutuel(
        &sidecar,
        "/initiate",
        json!({ "login": LOGIN, "password": "secret", "sessionState": "state-1" }),
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_credentials(
        &app,
        member_id,
        "state-1",
        json!({ "login": LOGIN, "password": "secret", "bank": CREDIT_MUTUEL }),
    )
    .await;

    let reconnected = client.post("/api/cic/auth/reconnect").send().await;

    assert_eq!(reconnected.status, 200, "{}", reconnected.text());
}

/// Its cookies mean nothing at the other site, and they are not the other site's to see.
#[tokio::test]
async fn a_login_at_the_other_site_does_not_replay_the_stored_session() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "state-1").await;

    let initiated = client
        .post("/api/cic/auth/initiate")
        .json(&json!({ "login": LOGIN, "password": "secret", "bank": CREDIT_MUTUEL }))
        .send()
        .await;

    assert_eq!(initiated.status, 200, "{}", initiated.text());
    let requests = sidecar.received_requests().await.expect("recorded");
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(
        body,
        json!({ "login": LOGIN, "password": "secret", "bank": CREDIT_MUTUEL })
    );
}

#[tokio::test]
async fn a_rejected_credit_mutuel_session_is_not_replayed_on_the_next_cic_login() {
    for (endpoint, route) in [
        ("/api/cic/sync", "/accounts/listing"),
        ("/api/cic/auth/reconnect", "/initiate"),
    ] {
        let sidecar = MockServer::start().await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        store_credentials(
            &app,
            member_id,
            "previous-cm-session",
            json!({ "login": LOGIN, "password": "secret", "bank": CREDIT_MUTUEL }),
        )
        .await;
        fail(
            &sidecar,
            route,
            401,
            json!({ "detail": "INVALID_CREDENTIALS" }),
        )
        .await;
        client.post(endpoint).send().await;
        settle(&app).await;
        let current = status(&client).await;
        assert_eq!(
            current["lastSyncError"], "INVALID_CREDENTIALS",
            "{endpoint}"
        );
        assert_eq!(current["canReconnect"], false);

        sidecar.reset().await;
        answer(
            &sidecar,
            "/initiate",
            json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "SMS" }),
        )
        .await;
        let cic_login = json!({ "login": LOGIN, "password": "new-password" });
        let response = client
            .post("/api/cic/auth/initiate")
            .json(&cic_login)
            .send()
            .await;
        assert_eq!(response.status, 200);
        let requests = sidecar.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].body_json::<Value>().unwrap(),
            cic_login,
            "{endpoint}"
        );
    }
}

#[tokio::test]
async fn credentials_stored_for_an_unknown_site_are_never_sent_to_a_bank() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_credentials(
        &app,
        member_id,
        "state-1",
        json!({ "login": LOGIN, "password": "secret", "bank": "ELSEWHERE" }),
    )
    .await;

    let reconnected = client.post("/api/cic/auth/reconnect").send().await;

    assert_eq!(reconnected.status, 422, "{}", reconnected.text());
    assert_eq!(reconnected.json()["code"], "SESSION_EXPIRED");
    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;
    assert_eq!(status(&client).await["lastSyncError"], "SESSION_EXPIRED");
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn unreadable_credentials_cannot_assign_a_session_or_its_accounts_to_cic() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_with_credentials(&app, member_id, "unknown-site").await;
    picsou::db::query(
        "UPDATE sidecar_session SET encrypted_credentials = 'broken' WHERE member_id = $1",
    )
    .bind(member_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;
    assert_eq!(status(&client).await["lastSyncError"], "SESSION_EXPIRED");
    assert!(sidecar.received_requests().await.unwrap().is_empty());

    answer(
        &sidecar,
        "/initiate",
        json!({"processId": "p", "mfaRequired": true, "mfaType": "APP_PUSH"}),
    )
    .await;
    let body = json!({"login": LOGIN, "password": "secret"});
    assert_eq!(
        client
            .post("/api/cic/auth/initiate")
            .json(&body)
            .send()
            .await
            .status,
        200
    );
    assert_eq!(
        sidecar.received_requests().await.unwrap()[0]
            .body_json::<Value>()
            .unwrap(),
        body
    );
}

#[tokio::test]
async fn a_credit_mutuel_connection_is_named_after_its_bank() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(&app, member_id, "cic_1", "LIVRET_A", "50").await;
    picsou::db::query("UPDATE account SET provider = 'Crédit Mutuel'")
        .execute(&app.state.db)
        .await
        .unwrap();
    let id: i64 = picsou::db::query_scalar("SELECT id FROM account")
        .fetch_one(&app.state.db)
        .await
        .unwrap();

    let impact = client
        .get(&format!("/api/accounts/{id}/deletion-impact"))
        .send()
        .await;

    assert_eq!(
        impact.json(),
        json!({ "removesConnection": true, "connectionLabel": "Crédit Mutuel" })
    );
}

#[tokio::test]
async fn an_unknown_site_is_refused_before_the_login_budget_and_the_sidecar() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    for bank in ["credit_mutuel", "Crédit Mutuel", ""] {
        let refused = client
            .post("/api/cic/auth/initiate")
            .json(&json!({ "login": LOGIN, "password": "secret", "bank": bank }))
            .send()
            .await;
        assert_eq!(refused.status, 422, "{bank}");
        assert_eq!(
            refused.json()["errors"]["bank"],
            "must be CIC or CREDIT_MUTUEL",
            "{bank}"
        );
    }
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

/// The member's accounts at the other site are another connection's: a sync does not close them.
#[tokio::test]
async fn a_credit_mutuel_sync_leaves_the_accounts_imported_from_cic_alone() {
    let sidecar = MockServer::start().await;
    answer_credit_mutuel(
        &sidecar,
        "/accounts/listing",
        json!({ "sessionState": "state-1" }),
        listing(
            vec![account("2", "LIVRET_A", "10")],
            &["CHECKING", "SAVINGS"],
        ),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(&app, member_id, "cic_1", "LIVRET_A", "50").await;
    store_credentials(
        &app,
        member_id,
        "state-1",
        json!({ "login": LOGIN, "password": "secret", "bank": CREDIT_MUTUEL }),
    )
    .await;

    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        balances(&app).await,
        vec![
            ("cic_1".into(), d("50")),
            ("cic_credit_mutuel_2".into(), d("10"))
        ]
    );
}

#[tokio::test]
async fn switching_banks_with_the_same_number_preserves_the_original_account_and_history() {
    for (original, other) in [("CIC", "Crédit Mutuel"), ("Crédit Mutuel", "CIC")] {
        let sidecar = MockServer::start().await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        seed_account(
            &app, member_id, "cic_1", "Livret", "LIVRET_A", original, false,
        )
        .await;
        let id: i64 = picsou::db::query_scalar("SELECT id FROM account WHERE member_id = $1")
            .bind(member_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
        let yesterday = app.state.clock.today() - chrono::Days::new(1);
        picsou::db::query(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at) \
             VALUES ($1, $2, 45, 0, 'DERIVED', now())",
        )
        .bind(id).bind(yesterday).execute(&app.state.db).await.unwrap();
        picsou::db::query(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, created_at) \
             VALUES ($1, $2, 'Manual entry', 5, 'EUR', true, now())",
        )
        .bind(id).bind(yesterday).execute(&app.state.db).await.unwrap();
        let (_, second) = member(&app, "another-member").await;
        seed_account(&app, second, "cic_1", "Other", "LIVRET_A", original, false).await;

        let (original_key, other_key) = match original {
            "CIC" => ("cic_cic_1", "cic_credit_mutuel_1"),
            _ => ("cic_credit_mutuel_1", "cic_cic_1"),
        };
        let mut other_id = None;
        // Only a listing from the original site may upgrade its legacy key.
        for (site, amount, expected_key, expected_balances) in [
            (other, "10", "cic_1", ("50", "10")),
            (original, "60", original_key, ("60", "10")),
            (other, "20", original_key, ("60", "20")),
            (original, "70", original_key, ("70", "20")),
        ] {
            sidecar.reset().await;
            answer(
                &sidecar,
                "/initiate",
                json!({"sessionState": "valid", "mfaRequired": false}),
            )
            .await;
            answer(
                &sidecar,
                "/accounts/listing",
                listing(vec![account("cic_1", "LIVRET_A", amount)], &["SAVINGS"]),
            )
            .await;
            let bank = if site == "CIC" { "CIC" } else { CREDIT_MUTUEL };
            let response = client
                .post("/api/cic/auth/initiate")
                .json(&json!({"login": LOGIN, "password": "secret", "bank": bank}))
                .send()
                .await;
            assert_eq!(response.status, 200, "{}", response.text());
            settle(&app).await;
            assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
            let rows: Vec<(i64, String, Decimal, String)> = picsou::db::query_as(
                "SELECT id, provider, current_balance, external_account_id FROM account WHERE member_id = $1 ORDER BY id",
            )
            .bind(member_id).fetch_all(&app.state.db).await.unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!((rows[0].0, rows[0].1.as_str()), (id, original));
            assert_eq!(rows[1].1, other);
            assert_eq!(rows[1].0, *other_id.get_or_insert(rows[1].0));
            assert_eq!(rows[0].3, expected_key);
            assert_eq!(rows[1].3, other_key);
            assert_eq!(
                (rows[0].2, rows[1].2),
                (d(expected_balances.0), d(expected_balances.1))
            );
        }
        let history: Vec<(i64, Decimal, Decimal)> = picsou::db::query_as(
            "SELECT a.id, s.balance, t.amount FROM account a \
             JOIN balance_snapshot s ON s.account_id = a.id JOIN \"transaction\" t ON t.account_id = a.id \
             WHERE a.member_id = $1 AND s.date = $2 AND t.date = $2",
        )
        .bind(member_id).bind(yesterday).fetch_all(&app.state.db).await.unwrap();
        assert_eq!(history, vec![(id, d("45"), d("5"))]);
        let untouched: (String, Decimal) = picsou::db::query_as(
            "SELECT external_account_id, current_balance FROM account WHERE member_id = $1",
        )
        .bind(second)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        assert_eq!(untouched, ("cic_1".into(), d("50")));
    }
}

#[tokio::test]
async fn a_deletion_blocks_only_its_bank_for_both_old_and_new_keys() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    for (key, bank) in [
        ("cic_1", "Crédit Mutuel"),
        ("cic_2", "CIC"),
        ("cic_cic_3", "CIC"),
    ] {
        seed_account(&app, member_id, key, "Livret", "LIVRET_A", bank, false).await;
    }
    picsou::db::query("UPDATE account SET deleted_at = now() WHERE member_id = $1")
        .bind(member_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    answer(
        &sidecar,
        "/accounts/listing",
        listing(
            vec![
                account("1", "LIVRET_A", "10"),
                account("2", "LIVRET_A", "20"),
                account("3", "LIVRET_A", "30"),
            ],
            &["SAVINGS"],
        ),
    )
    .await;
    login(&sidecar, &app, &client).await;
    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    let live: Vec<String> = picsou::db::query_scalar(
        "SELECT external_account_id FROM account WHERE deleted_at IS NULL AND member_id = $1",
    )
    .bind(member_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(live, ["cic_cic_1"]);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account WHERE deleted_at IS NOT NULL"
        )
        .await,
        3
    );
}

#[tokio::test]
async fn restoring_an_account_checks_the_bank_and_both_key_formats() {
    for (deleted_key, live_key, provider, expected) in [
        ("cic_1", "cic_cic_1", "CIC", 409),
        ("cic_cic_1", "cic_1", "CIC", 409),
        ("cic_cic_1", "cic_1", "Old custom label", 409),
        ("cic_1", "cic_credit_mutuel_1", "Crédit Mutuel", 200),
        ("cic_1", "cic_1", "Crédit Mutuel", 200),
    ] {
        let app = TestApp::with_admin().await;
        let (client, member_id) = admin(&app).await;
        insert_account(&app, member_id, deleted_key, "LIVRET_A", "23").await;
        let id: i64 = picsou::db::query_scalar(
            "UPDATE account SET deleted_at = now() WHERE member_id = $1 RETURNING id",
        )
        .bind(member_id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        seed_account(
            &app, member_id, live_key, "Livret", "LIVRET_A", provider, false,
        )
        .await;
        let restored = client
            .post(&format!("/api/accounts/{id}/restore"))
            .send()
            .await;
        assert_eq!(restored.status, expected, "{}", restored.text());
        if expected == 409 {
            assert_eq!(restored.json()["code"], "ACCOUNT_RESTORE_DUPLICATE");
        } else {
            assert_eq!(restored.json()["id"], id);
        }
    }
}

#[tokio::test]
async fn a_legacy_account_converted_to_a_peer_loan_excludes_only_its_number() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(&app, member_id, "cic_1", "CHECKING", "10").await;
    keep_by_hand(&app, &client, "cic_1").await;
    answer(
        &sidecar,
        "/accounts/listing",
        listing(
            vec![
                account("1", "CHECKING", "20"),
                account("2", "CHECKING", "30"),
            ],
            &["CHECKING"],
        ),
    )
    .await;
    login(&sidecar, &app, &client).await;
    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    assert_left_alone(&app, "cic_1").await;
    assert_eq!(
        balances(&app).await,
        vec![("cic_1".into(), d("7")), ("cic_cic_2".into(), d("30"))]
    );
}

#[tokio::test]
async fn ambiguous_legacy_owners_and_duplicate_histories_stop_the_entire_import() {
    for duplicate in [false, true] {
        let sidecar = MockServer::start().await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        let label = if duplicate { "CIC" } else { "Old custom label" };
        seed_account(&app, member_id, "cic_1", "Livret", "LIVRET_A", label, false).await;
        if duplicate {
            insert_account(&app, member_id, "cic_cic_1", "LIVRET_A", "75").await;
        }
        let before = balances(&app).await;
        answer(
            &sidecar,
            "/accounts/listing",
            listing(
                vec![
                    account("2", "LIVRET_A", "20"),
                    account("1", "LIVRET_A", "10"),
                ],
                &["SAVINGS"],
            ),
        )
        .await;
        login(&sidecar, &app, &client).await;
        assert_eq!(status(&client).await["lastSyncError"], "INVALID_DATA");
        assert_eq!(balances(&app).await, before);
        assert_eq!(
            count(&app, "SELECT count(*) FROM balance_snapshot").await,
            0
        );
    }
}

#[tokio::test]
async fn editing_the_provider_does_not_hide_an_account_from_its_sites_sync() {
    let sidecar = MockServer::start().await;
    let both = &["CHECKING", "SAVINGS"];
    answer(
        &sidecar,
        "/accounts/listing",
        listing(
            vec![
                account("1", "CHECKING", "10"),
                account("gone", "LIVRET_A", "80"),
                account("kept_by_hand", "SAVINGS", "999"),
            ],
            both,
        ),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    seed_account(
        &app,
        member_id,
        "cic_kept_by_hand",
        "Livret",
        "SAVINGS",
        "CIC",
        true,
    )
    .await;
    login(&sidecar, &app, &client).await;
    let manual: (bool, Decimal) = picsou::db::query_as(
        "SELECT is_manual, current_balance FROM account WHERE member_id = $1 AND external_account_id = 'cic_kept_by_hand'",
    ).bind(member_id).fetch_one(&app.state.db).await.unwrap();
    assert_eq!(manual, (true, d("50")));
    let provider = edit_account(&app, &client, "cic_cic_gone", "LIVRET_A", Some("My label")).await;
    assert_eq!(provider, "CIC");

    sidecar.reset().await;
    answer(
        &sidecar,
        "/accounts/listing",
        listing(vec![account("1", "CHECKING", "10")], both),
    )
    .await;
    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        balances(&app).await,
        vec![
            ("cic_cic_1".into(), d("10")),
            ("cic_cic_gone".into(), d("0")),
            ("cic_kept_by_hand".into(), d("50")),
        ]
    );

    // Converted to a type kept by hand, the account leaves its sync and takes any provider.
    let lender = edit_account(&app, &client, "cic_cic_gone", "PEER_LOAN", Some("Paul")).await;
    assert_eq!(lender, "Paul");
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts/listing",
        listing(
            vec![account("1", "CHECKING", "10")],
            &["CHECKING", "SAVINGS"],
        ),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    login(&sidecar, &app, &client).await;
    let key = "cic_cic_1";
    let id: i64 = picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = $1")
        .bind(key)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    keep_by_hand(&app, &client, key).await;

    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    assert_left_alone(&app, key).await;

    // Turned back to a type the bank feeds, it is synced again.
    edit_account(&app, &client, key, "CHECKING", None).await;
    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;
    assert_eq!(balances(&app).await, vec![(key.into(), d("10"))]);
    let resumed: (i64, bool) =
        picsou::db::query_as("SELECT id, is_manual FROM account WHERE external_account_id = $1")
            .bind(key)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(resumed, (id, false));
}

#[tokio::test]
async fn resuming_and_closing_a_cash_account_updates_both_amounts_on_todays_statement() {
    use picsou::ledger::snapshots::find_by_account_and_date;

    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    answer(
        &sidecar,
        "/accounts/listing",
        listing(vec![account("1", "CHECKING", "10")], &["CHECKING"]),
    )
    .await;
    login(&sidecar, &app, &client).await;
    let db = &app.state.db;
    let id: i64 = picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = $1")
        .bind("cic_cic_1")
        .fetch_one(db)
        .await
        .unwrap();
    keep_by_hand(&app, &client, "cic_cic_1").await;
    let today = app.state.clock.today();
    let yesterday = today.pred_opt().unwrap();
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source) \
         VALUES ($1, $2, 6, 0, 'MANUAL')",
    )
    .bind(id)
    .bind(yesterday)
    .execute(db)
    .await
    .unwrap();

    // A ticker kept from the manual account must not reprice a bank balance in EUR.
    picsou::db::query("INSERT INTO price_snapshot (ticker, date, price_eur) VALUES ($1, $2, $3)")
        .bind("FIXTURE")
        .bind(today)
        .bind(d("2"))
        .execute(db)
        .await
        .unwrap();

    // The form sends the balance even when the member changes only the type.
    let edited = client
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({
            "name": "Cash", "type": "CHECKING", "currency": "EUR",
            "currentBalance": n("7"), "isManual": true, "ticker": "FIXTURE"
        }))
        .send()
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    let point = async |date| {
        find_by_account_and_date(db, id, date)
            .await
            .unwrap()
            .unwrap()
    };
    let statement = point(today).await;
    assert_eq!(statement.native_balance, Some(d("7")));

    for (number, expected) in [("1", "10"), ("2", "0")] {
        sidecar.reset().await;
        answer(
            &sidecar,
            "/accounts/listing",
            listing(vec![account(number, "CHECKING", "10")], &["CHECKING"]),
        )
        .await;
        assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
        settle(&app).await;
        assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
        let synced = point(today).await;
        assert_eq!(synced.id, statement.id);
        assert_eq!(synced.balance, d(expected));
        assert_eq!(synced.native_balance, Some(d(expected)));
        assert_eq!(synced.invested_amount, d(expected));
    }
    let ticker: Option<String> =
        picsou::db::query_scalar("SELECT ticker FROM account WHERE id = $1")
            .bind(id)
            .fetch_one(db)
            .await
            .unwrap();
    assert_eq!(ticker, None);
    let previous = point(yesterday).await;
    assert_eq!(previous.balance, d("6"));
}
