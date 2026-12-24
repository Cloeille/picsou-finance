//! NatixisController and NatixisSyncService over HTTP, the sidecar stubbed.

use picsou::ledger::sidecar::SidecarBank;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, balances, check_kept_by_hand, count, d, n, seed_relabelled,
    session_of, settle, store_session,
};

const URL: &str = "NATIXIS_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Natixis;

fn positions(operations: Value) -> Value {
    json!({
        "sessionState": "renewed-state",
        "plans": [{
            "externalId": "pee", "name": "PEE", "employer": "ACME", "balanceEur": n("100"), "snapshotComplete": true,
            "positions": [{ "label": "Fonds Monétaire", "quantity": n("10"), "unitValue": n("10"), "valueEur": n("100"),
                            "pnlEur": n("5") }]
        }],
        "operationsComplete": true, "operationsFrom": "2020-01-01", "operations": operations
    })
}

fn operation(id: &str, kind: &str, date: &str) -> Value {
    json!({
        "externalId": id, "planExternalId": "pee", "date": date, "type": kind, "label": null,
        "fundLabel": "Fonds Monétaire", "quantity": n("2"), "amountEur": n("20"), "feesEur": n("1")
    })
}

async fn login(app: &picsou::testing::TestApp, sidecar: &MockServer) -> picsou::testing::Client {
    answer(
        sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "email" }),
    )
    .await;
    answer(sidecar, "/complete", json!({ "sessionState": "state-1" })).await;
    let (client, _) = admin(app).await;
    let initiated = client
        .post("/api/natixis/auth/initiate")
        .json(&json!({ "email": "a@b.c", "password": "secret" }))
        .send()
        .await;
    assert_eq!(
        initiated.json(),
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "email" })
    );
    let completed = client
        .post("/api/natixis/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "123456" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    settle(app).await;
    client
}

#[tokio::test]
async fn a_login_imports_plans_and_operations_and_keeps_the_renewed_state() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        positions(json!([
            operation("op1", "SELL", "2024-02-01"),
            operation("op2", "BUY", "2024-01-01")
        ])),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let client = login(&app, &sidecar).await;
    let (_, member_id) = admin(&app).await;

    assert_eq!(
        client.get("/api/natixis/status").send().await.json()["syncStatus"],
        "SUCCESS"
    );
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "renewed-state"
    );
    let ticker: String = picsou::db::query_scalar("SELECT ticker FROM account_holding")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(
        ticker.starts_with("FONDS-MONETAIRE-") || ticker.starts_with("FONDS-MON"),
        "{ticker}"
    );
    assert_eq!(
        ticker.len(),
        "FONDS-MON-TAIRE".len() + 9,
        "label plus an 8-digit hash: {ticker}"
    );
    let rows: Vec<(String, String, Decimal, bool, String)> = picsou::db::query_as(
        "SELECT external_id, tx_type, amount, budget_neutral, description FROM \"transaction\" ORDER BY date",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "natixis_op2".into(),
                "BUY".into(),
                d("-21"),
                true,
                "Investissement".into()
            ),
            (
                "natixis_op1".into(),
                "SELL".into(),
                d("19"),
                true,
                "Désinvestissement".into()
            ),
        ]
    );
}

#[tokio::test]
async fn a_second_import_updates_operations_in_place_and_drops_settled_vanished_ones() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .and(body_json(json!({ "sessionState": "state-1" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(positions(json!([
            operation("old", "BUY", "2019-06-01"),
            operation("recent", "BUY", "2024-06-01"),
            operation("kept", "BUY", "2024-07-01"),
        ]))))
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .and(body_json(json!({ "sessionState": "renewed-state" })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(positions(json!([operation(
                "kept",
                "SELL",
                "2024-07-01"
            )]))),
        )
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let client = login(&app, &sidecar).await;

    assert_eq!(client.post("/api/natixis/sync").send().await.status, 202);
    settle(&app).await;

    let rows: Vec<(String, String)> =
        picsou::db::query_as("SELECT external_id, tx_type FROM \"transaction\" ORDER BY date")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        rows,
        vec![
            ("natixis_old".into(), "BUY".into()),
            ("natixis_kept".into(), "SELL".into())
        ],
        "inside the settlement margin a vanished row stays; past it, it goes"
    );
}

#[tokio::test]
async fn an_unreadable_history_keeps_the_stored_operations_but_imports_the_plans() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        positions(json!([{ "externalId": "x", "type": "SWAP" }])),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let client = login(&app, &sidecar).await;

    assert_eq!(
        client.get("/api/natixis/status").send().await.json()["syncStatus"],
        "SUCCESS"
    );
    assert_eq!(count(&app, "SELECT count(*) FROM \"transaction\"").await, 0);
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 1);
}

#[tokio::test]
async fn a_login_without_a_code_step_is_refused() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "mfaRequired": false, "sessionState": "s" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/natixis/auth/initiate")
        .json(&json!({ "email": "a@b.c", "password": "secret" }))
        .send()
        .await;

    assert_eq!(response.json()["code"], "INVALID_DATA");
    assert_eq!(
        response.json()["detail"],
        "Natixis did not return a login attempt"
    );
}

#[tokio::test]
async fn a_disconnect_cancels_the_pending_login_and_voids_it() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/cancel"))
        .and(body_json(json!({ "processId": "p-1" })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    client
        .post("/api/natixis/auth/initiate")
        .json(&json!({ "email": "a@b.c", "password": "secret" }))
        .send()
        .await;

    assert_eq!(
        client.delete("/api/natixis/session").send().await.status,
        204
    );
    let complete = client
        .post("/api/natixis/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "1234" }))
        .send()
        .await;

    assert_eq!(complete.json()["code"], "AUTH_ATTEMPT_EXPIRED");
}

#[tokio::test]
async fn the_code_is_required_and_numeric() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let missing = client
        .post("/api/natixis/auth/complete")
        .json(&json!({ "processId": "p" }))
        .send()
        .await;
    let letters = client
        .post("/api/natixis/auth/complete")
        .json(&json!({ "processId": "p", "code": "12ab" }))
        .send()
        .await;

    assert_eq!(missing.json()["errors"]["code"], "must not be null");
    assert_eq!(letters.json()["errors"]["code"], r#"must match "\d{4,12}""#);
}

#[tokio::test]
async fn the_stale_sweep_fails_only_rows_no_job_touched_for_ten_minutes() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let id = store_session(&app, BANK, member_id, "s").await;
    picsou::db::query(
        "UPDATE sidecar_session SET sync_status = 'RUNNING', updated_at = $2 WHERE id = $1",
    )
    .bind(id)
    .bind(app.state.clock.now() - chrono::Duration::minutes(5))
    .execute(&app.state.db)
    .await
    .unwrap();

    assert_eq!(
        picsou::connectors::natixis::recover_stale_syncs(&app.state)
            .await
            .unwrap(),
        0
    );
    app.clock.advance(std::time::Duration::from_secs(6 * 60));
    assert_eq!(
        picsou::connectors::natixis::recover_stale_syncs(&app.state)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        client.get("/api/natixis/status").send().await.json()["lastSyncError"],
        "INTERNAL_ERROR"
    );
}

#[tokio::test]
async fn a_fund_line_with_an_isin_stores_it_upper_cased() {
    let sidecar = MockServer::start().await;
    let mut body = positions(json!([]));
    body["plans"][0]["positions"][0]["isin"] = json!("fr0010135103");
    answer(&sidecar, "/positions", body).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    login(&app, &sidecar).await;

    let held: (String, Option<String>) =
        picsou::db::query_as("SELECT ticker, isin FROM account_holding")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(held, ("FR0010135103".into(), Some("FR0010135103".into())));
}

#[tokio::test]
async fn a_fund_line_without_an_isin_stores_none() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/positions", positions(json!([]))).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    login(&app, &sidecar).await;

    let isin: Option<String> = picsou::db::query_scalar("SELECT isin FROM account_holding")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(isin, None);
}

#[tokio::test]
async fn company_number_is_forwarded_as_integer_when_provided_and_omitted_otherwise() {
    let sidecar = MockServer::start().await;
    let single_req = json!({ "email": "a@b.c", "password": "secret" });
    let single_ok = json!({ "processId": "p-single", "mfaRequired": true, "mfaType": "SMS" });
    let multi_req = json!({ "email": "a@b.c", "password": "secret", "companyNumber": 420_001 });
    let multi_ok = json!({ "processId": "p-multi", "mfaRequired": true, "mfaType": "SMS" });
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_json(single_req.clone()))
        .respond_with(ResponseTemplate::new(200).set_body_json(single_ok))
        .expect(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_json(multi_req.clone()))
        .respond_with(ResponseTemplate::new(200).set_body_json(multi_ok))
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let single = client
        .post("/api/natixis/auth/initiate")
        .json(&single_req)
        .send()
        .await;
    assert_eq!(single.status, 200);
    assert_eq!(single.json()["processId"], "p-single");

    let multi = client
        .post("/api/natixis/auth/initiate")
        .json(&multi_req)
        .send()
        .await;
    assert_eq!(multi.status, 200);
    assert_eq!(multi.json()["processId"], "p-multi");

    let zero_req = json!({ "email": "a@b.c", "password": "secret", "companyNumber": 0 });
    let zero = client
        .post("/api/natixis/auth/initiate")
        .json(&zero_req)
        .send()
        .await;
    assert_eq!(zero.status, 422);
    assert_eq!(
        zero.json()["errors"]["companyNumber"],
        "must be between 1 and 999999999999999"
    );
}

#[tokio::test]
async fn natixis_renewal_only_keeps_the_last_snapshot_and_works_the_next_day() {
    use picsou::native_sidecars::natixis::serialize_session;
    use picsou::sync::member_sync::resync_scheduled;
    use std::time::Duration;

    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    let old = serialize_session("initial", "device", "employee-1");
    let new = serialize_session("replacement", "device", "employee-1");
    store_session(&app, BANK, owner, &old).await;
    let mut snapshot = positions(json!([operation("op1", "BUY", "2024-01-01")]));
    snapshot["sessionState"] = json!(old);
    answer(&sidecar, "/positions", snapshot).await;
    resync_scheduled(&app.state, owner).await;
    settle(&app).await;
    let endpoint = "/api/natixis/status";
    let initial = client.get(endpoint).send().await.json();
    assert!(initial["lastSuccessfulSyncAt"].is_string());

    sidecar.reset().await;
    app.clock.advance(Duration::from_secs(60));
    answer(
        &sidecar,
        "/positions",
        json!({
            "sessionState": new, "collectionError": "UPSTREAM_UNAVAILABLE"
        }),
    )
    .await;
    resync_scheduled(&app.state, owner).await;
    settle(&app).await;
    let failed = client.get(endpoint).send().await.json();
    assert_eq!(failed["syncStatus"], "FAILED");
    assert_eq!(failed["lastSyncError"], "UPSTREAM_UNAVAILABLE");
    assert_eq!(failed["isActive"], true);
    assert_eq!(
        failed["lastSuccessfulSyncAt"],
        initial["lastSuccessfulSyncAt"]
    );
    assert!(!failed.to_string().contains("replacement"));
    let saved = session_of(&app, BANK, owner).await.unwrap();
    assert!(!saved.session_state.contains("replacement"));
    assert_eq!(app.state.crypto.decrypt(&saved.session_state).unwrap(), new);
    assert_eq!(count(&app, "SELECT count(*) FROM account_holding").await, 1);
    assert_eq!(count(&app, "SELECT count(*) FROM \"transaction\"").await, 1);
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);

    // Only the replacement can produce a successful import tomorrow.
    sidecar.reset().await;
    app.clock.advance(Duration::from_secs(24 * 60 * 60));
    Mock::given(method("POST"))
        .and(path("/positions"))
        .and(body_json(json!({ "sessionState": new })))
        .respond_with(ResponseTemplate::new(200).set_body_json(positions(json!([]))))
        .expect(1)
        .mount(&sidecar)
        .await;
    resync_scheduled(&app.state, owner).await;
    settle(&app).await;
    let recovered = app.login_admin().await.get(endpoint).send().await.json();
    assert_eq!(recovered["syncStatus"], "SUCCESS");
    assert_ne!(
        recovered["lastSuccessfulSyncAt"],
        initial["lastSuccessfulSyncAt"]
    );
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn natixis_renewal_only_rejects_mixed_payloads_and_other_identities() {
    use picsou::native_sidecars::natixis::serialize_session;
    use picsou::sync::member_sync::resync_scheduled;

    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    let old = serialize_session("original", "device", "employee-1");
    let new = serialize_session("renewed", "device", "employee-1");
    let mut unexpected: serde_json::Value = serde_json::from_str(&new).unwrap();
    unexpected["accessToken"] = json!("unexpected");
    store_session(&app, BANK, owner, &old).await;
    let encrypted = session_of(&app, BANK, owner).await.unwrap().session_state;
    for body in [
        json!({"sessionState": new, "collectionError":"INVALID_DATA","plans":[]}),
        json!({"sessionState": new, "collectionError":"SESSION_EXPIRED"}),
        json!({"sessionState": new, "collectionError":"UNKNOWN"}),
        json!({"sessionState": new, "collectionError":null}),
        json!({"sessionState": old, "collectionError":"INVALID_DATA"}),
        json!({"sessionState": "malformed", "collectionError":"INVALID_DATA"}),
        json!({"sessionState": unexpected.to_string(), "collectionError":"INVALID_DATA"}),
        json!({"sessionState": serialize_session("  ","device","employee-1"), "collectionError":"INVALID_DATA"}),
        json!({"sessionState": serialize_session(&"x".repeat(10_000),"device","employee-1"), "collectionError":"INVALID_DATA"}),
        json!({"sessionState": serialize_session("renewed","device","employee-2"), "collectionError":"INVALID_DATA"}),
        json!({"sessionState": serialize_session("renewed","other","employee-1"), "collectionError":"INVALID_DATA"}),
    ] {
        sidecar.reset().await;
        answer(&sidecar, "/positions", body).await;
        resync_scheduled(&app.state, owner).await;
        settle(&app).await;
        assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
        let after = client.get("/api/natixis/status").send().await.json();
        assert_eq!(after["syncStatus"], "FAILED");
        assert_eq!(after["lastSyncError"], "UPSTREAM_UNAVAILABLE");
        assert_eq!(after["isActive"], true);
        assert_eq!(
            session_of(&app, BANK, owner).await.unwrap().session_state,
            encrypted
        );
    }
}

#[tokio::test]
async fn a_renewal_survives_an_unreadable_plan_and_is_reused_without_login() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "before").await;
    answer(
        &sidecar,
        "/positions",
        json!({
            "sessionState":"replacement", "plans":[{"balanceEur": {"invalid":true}}]
        }),
    )
    .await;
    assert_eq!(client.post("/api/natixis/sync").send().await.status, 202);
    settle(&app).await;
    let failed = client.get("/api/natixis/status").send().await.json();
    assert_eq!(failed["lastSyncError"], "UPSTREAM_UNAVAILABLE");
    assert_eq!(failed["isActive"], true);
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 0);
    let stored = session_of(&app, BANK, owner).await.unwrap();
    assert_ne!(stored.session_state, "replacement");

    sidecar.reset().await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .and(body_json(json!({"sessionState":"replacement"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(positions(json!([]))))
        .mount(&sidecar)
        .await;
    picsou::sync::member_sync::resync_scheduled(&app.state, owner).await;
    settle(&app).await;
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
    assert_eq!(
        client.get("/api/natixis/status").send().await.json()["syncStatus"],
        "SUCCESS"
    );
}

#[tokio::test]
async fn a_late_renewal_cannot_overwrite_a_session_replaced_during_the_read() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "before").await;
    start_delayed_read(&sidecar, &client).await;
    assert_eq!(
        client.delete("/api/natixis/session").send().await.status,
        204
    );
    store_session(&app, BANK, owner, "new-login").await;
    settle(&app).await;
    let current = session_of(&app, BANK, owner).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&current.session_state).unwrap(),
        "new-login"
    );
    assert_eq!(
        client.get("/api/natixis/status").send().await.json()["syncStatus"],
        "IDLE"
    );
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 0);
}

#[tokio::test]
async fn an_error_or_unusable_renewal_never_replaces_the_stored_session() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "original").await;
    let original = session_of(&app, BANK, owner).await.unwrap().session_state;
    for (http, body) in [
        (
            502,
            json!({"detail":"UPSTREAM_UNAVAILABLE","sessionState":"untrusted"}),
        ),
        (
            200,
            json!({"detail":"UPSTREAM_UNAVAILABLE","sessionState":"untrusted"}),
        ),
        (200, json!({"plans":null,"sessionState":"  "})),
        (200, json!({"plans":null,"sessionState":null})),
        (200, json!({"plans":null,"sessionState":{"unknown":true}})),
        (200, json!({"plans":null})),
    ] {
        sidecar.reset().await;
        Mock::given(method("POST"))
            .and(path("/positions"))
            .respond_with(ResponseTemplate::new(http).set_body_json(body))
            .mount(&sidecar)
            .await;
        assert_eq!(client.post("/api/natixis/sync").send().await.status, 202);
        settle(&app).await;
        let after = client.get("/api/natixis/status").send().await.json();
        assert_eq!(after["syncStatus"], "FAILED");
        assert_eq!(after["isActive"], true);
        assert!(session_of(&app, BANK, owner).await.unwrap().session_state == original);
    }
}

async fn start_delayed_read(sidecar: &MockServer, client: &picsou::testing::Client) {
    use std::time::Duration;
    let reached = std::sync::Arc::new(tokio::sync::Notify::new());
    let signal = reached.clone();
    Mock::given(method("POST"))
        .and(path("/positions"))
        .respond_with(move |_: &wiremock::Request| {
            signal.notify_one();
            ResponseTemplate::new(200)
                .set_body_json(positions(json!([])))
                .set_delay(Duration::from_secs(2))
        })
        .up_to_n_times(1)
        .mount(sidecar)
        .await;
    assert_eq!(client.post("/api/natixis/sync").send().await.status, 202);
    tokio::time::timeout(Duration::from_secs(5), reached.notified())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_late_renewal_after_stale_recovery_is_discarded() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "before").await;
    let original = session_of(&app, BANK, owner).await.unwrap().session_state;
    start_delayed_read(&sidecar, &client).await;
    app.clock.advance(std::time::Duration::from_secs(11 * 60));
    assert_eq!(
        picsou::connectors::natixis::recover_stale_syncs(&app.state)
            .await
            .unwrap(),
        1
    );
    settle(&app).await;
    assert!(session_of(&app, BANK, owner).await.unwrap().session_state == original);
    assert_eq!(
        client.get("/api/natixis/status").send().await.json()["lastSyncError"],
        "INTERNAL_ERROR"
    );
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 0);
}

#[tokio::test]
async fn a_late_renewal_cannot_expire_the_next_queued_import() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "before").await;
    start_delayed_read(&sidecar, &client).await;
    app.clock.advance(std::time::Duration::from_secs(11 * 60));
    assert_eq!(
        picsou::connectors::natixis::recover_stale_syncs(&app.state)
            .await
            .unwrap(),
        1
    );
    // The same row can already be QUEUED for a different attempt when the old
    // worker receives its response. Only the new worker may finish that attempt.
    let mut next = positions(json!([]));
    next["sessionState"] = json!("next");
    Mock::given(method("POST"))
        .and(path("/positions"))
        .and(body_json(json!({"sessionState":"before"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(next))
        .mount(&sidecar)
        .await;
    let queued = client.post("/api/natixis/sync").send().await;
    assert_eq!(queued.status, 202);
    assert_eq!(queued.json()["syncStatus"], "QUEUED");
    settle(&app).await;
    let status = client.get("/api/natixis/status").send().await.json();
    assert_eq!(status["syncStatus"], "SUCCESS");
    assert_eq!(status["isActive"], true);
    let current = session_of(&app, BANK, owner).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&current.session_state).unwrap(),
        "next"
    );
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn last_successful_sync_is_independent_of_attempts_and_token_renewals() {
    use std::time::Duration;
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "new").await;
    let endpoint = "/api/natixis/status";
    let initial = client.get(endpoint).send().await.json();
    assert!(initial.get("lastSuccessfulSyncAt").is_none());

    answer(&sidecar, "/positions", positions(json!([]))).await;
    assert_eq!(client.post("/api/natixis/sync").send().await.status, 202);
    settle(&app).await;
    let success = client.get(endpoint).send().await.json();
    assert_eq!(success["syncStatus"], "SUCCESS");
    let first = &success["lastSyncCompletedAt"];
    assert!(first.is_string());
    assert_eq!(&success["lastSuccessfulSyncAt"], first);

    // Replacing a token validates the session, even when the new data is incomplete.
    app.clock.advance(Duration::from_secs(60));
    sidecar.reset().await;
    answer(
        &sidecar,
        "/positions",
        json!({"sessionState":"next","plans":null}),
    )
    .await;
    let queued = client.post("/api/natixis/sync").send().await.json();
    assert_eq!(queued["syncStatus"], "QUEUED");
    assert_eq!(&queued["lastSuccessfulSyncAt"], first);
    assert!(queued.get("lastSyncCompletedAt").is_none());
    settle(&app).await;
    let failed = client.get(endpoint).send().await.json();
    assert_eq!(failed["syncStatus"], "FAILED");
    assert!(failed["lastSyncCompletedAt"].is_string());
    assert_ne!(&failed["lastSyncCompletedAt"], first);
    assert_eq!(&failed["lastSuccessfulSyncAt"], first);

    app.clock.advance(Duration::from_secs(60));
    sidecar.reset().await;
    answer(&sidecar, "/positions", positions(json!([]))).await;
    assert_eq!(client.post("/api/natixis/sync").send().await.status, 202);
    settle(&app).await;
    let recovered = client.get(endpoint).send().await.json();
    assert_eq!(recovered["syncStatus"], "SUCCESS");
    assert_ne!(&recovered["lastSuccessfulSyncAt"], first);
    assert_eq!(
        recovered["lastSuccessfulSyncAt"],
        recovered["lastSyncCompletedAt"]
    );
    assert_eq!(
        client.delete("/api/natixis/session").send().await.status,
        204
    );
    assert!(
        client
            .get(endpoint)
            .send()
            .await
            .json()
            .get("lastSuccessfulSyncAt")
            .is_none()
    );
}

#[tokio::test]
async fn an_unlisted_plan_closes_at_zero_whatever_its_provider_label() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/positions", positions(json!([]))).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (_, member_id) = admin(&app).await;
    seed_relabelled(
        &app,
        member_id,
        "natixis_gone",
        "PERCO",
        "EMPLOYEE_SAVINGS",
        false,
    )
    .await;
    seed_relabelled(
        &app,
        member_id,
        "natixis_kept_by_hand",
        "Prêt",
        "PEER_LOAN",
        true,
    )
    .await;

    login(&app, &sidecar).await;

    assert_eq!(
        balances(&app).await,
        vec![
            ("natixis_gone".into(), d("0")),
            ("natixis_kept_by_hand".into(), d("50")),
            ("natixis_pee".into(), d("100")),
        ]
    );
}

#[tokio::test]
async fn a_relabelled_plan_keeps_its_operations() {
    let sidecar = MockServer::start().await;
    let mut gone = operation("op-gone", "BUY", "2024-06-01");
    gone["planExternalId"] = json!("gone");
    answer(&sidecar, "/positions", positions(json!([gone]))).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (_, member_id) = admin(&app).await;
    seed_relabelled(
        &app,
        member_id,
        "natixis_gone",
        "PERCO",
        "EMPLOYEE_SAVINGS",
        false,
    )
    .await;

    login(&app, &sidecar).await;

    let rows: Vec<(String, String)> = picsou::db::query_as(
        "SELECT t.external_id, a.external_account_id FROM \"transaction\" t \
         JOIN account a ON a.id = t.account_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![("natixis_op-gone".into(), "natixis_gone".into())],
        "an operation of a plan the member relabelled still lands on its account"
    );
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        positions(json!([operation("op-1", "BUY", "2024-07-01")])),
    )
    .await;
    check_kept_by_hand(BANK, URL, "/api/natixis", &sidecar, "natixis_pee").await;
}
