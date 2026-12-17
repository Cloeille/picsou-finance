//! Synthetic Groupama browser sessions and PEE snapshots, through the real routes.

use std::time::Duration;

use picsou::ledger::{providers, sidecar::SidecarBank};
use picsou::testing::Client;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::MockServer;

use super::support::{
    admin, answer, app_with_sidecar, count, d, fail, member, next_daily_sync, session_of, settle,
    store_session, sync_stored,
};

const URL: &str = "GROUPAMA_ES_AUTH_URL";
const BANK: SidecarBank = SidecarBank::GroupamaEs;
const BASE: &str = "/api/groupama-es";
const INIT: &str = "/api/groupama-es/auth/initiate";
const COMPLETE: &str = "/api/groupama-es/auth/complete";
const STATUS: &str = "/api/groupama-es/status";

fn portfolio() -> Value {
    json!([{
        "externalId": "p1", "name": "PEE", "balanceEur": "30",
        "snapshotComplete": true, "positions": [{
            "label": "Fonds A", "fundCode": "a1", "quantity": "0",
            "unitValue": null, "valueEur": "30", "pnlEur": "6"
        }]
    }])
}

async fn initiate(client: &Client) -> Value {
    client
        .post(INIT)
        .json(&json!({"login": "saver", "password": "synthetic"}))
        .send()
        .await
        .json()
}

async fn complete(client: &Client, code: &str) -> Value {
    client
        .post(COMPLETE)
        .json(&json!({"processId":"challenge", "code":code}))
        .send()
        .await
        .json()
}

#[tokio::test]
async fn only_the_owner_can_retry_and_complete_a_challenge_once() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    let (other, _) = member(&app, "another").await;
    let challenge = json!({"processId":"challenge","mfaRequired":true,"mfaType":"SMS"});
    answer(&sidecar, "/initiate", challenge.clone()).await;
    assert_eq!(initiate(&client).await, challenge);
    assert!(session_of(&app, BANK, owner).await.is_none());
    assert_eq!(
        complete(&other, "1234").await["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    for code in ["", "123", "123456789", "12AB"] {
        assert!(complete(&client, code).await["errors"]["code"].is_string());
    }
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
    fail(&sidecar, "/complete", 401, json!({"detail":"INVALID_OTP"})).await;
    assert_eq!(complete(&client, "1234").await["code"], "INVALID_OTP");

    sidecar.reset().await;
    answer(&sidecar, "/complete", json!({"sessionState":"opaque"})).await;
    answer(&sidecar, "/positions", portfolio()).await;
    assert_eq!(complete(&client, "01234567").await["syncStatus"], "QUEUED");
    settle(&app).await;
    assert_eq!(
        complete(&client, "01234567").await["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    assert_eq!(other.get(STATUS).send().await.json()["isActive"], false);
    let session = session_of(&app, BANK, owner).await.unwrap();
    assert!(session.encrypted_credentials.is_none());
    assert_ne!(session.session_state, "opaque");
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "opaque"
    );
    let calls = sidecar.received_requests().await.unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0].body_json::<Value>().unwrap(),
        json!({"processId":"challenge","code":"01234567"})
    );
    assert_eq!(
        calls[1].body_json::<Value>().unwrap(),
        json!({"sessionState":"opaque"})
    );
}

#[tokio::test]
async fn a_wrong_code_does_not_extend_the_challenge_and_disconnect_revokes_it() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    answer(
        &sidecar,
        "/initiate",
        json!({"processId":"challenge","mfaRequired":true,"mfaType":"SMS"}),
    )
    .await;
    assert_eq!(initiate(&client).await["mfaRequired"], true);
    assert_eq!(
        client
            .delete("/api/groupama-es/session")
            .send()
            .await
            .status,
        204
    );
    assert_eq!(
        complete(&client, "1234").await["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    assert_eq!(initiate(&client).await["mfaRequired"], true);
    app.clock.advance(Duration::from_secs(590));
    fail(&sidecar, "/complete", 401, json!({"detail":"INVALID_OTP"})).await;
    assert_eq!(complete(&client, "1234").await["code"], "INVALID_OTP");
    app.clock.advance(Duration::from_secs(10));
    assert_eq!(
        complete(&client, "1234").await["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn a_login_without_a_challenge_imports_the_pee_and_removing_it_disconnects() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    answer(
        &sidecar,
        "/initiate",
        json!({"mfaRequired":false,"sessionState":"opaque"}),
    )
    .await;
    answer(&sidecar, "/positions", portfolio()).await;
    assert_eq!(initiate(&client).await, json!({"mfaRequired":false}));
    settle(&app).await;
    assert_eq!(
        client.get(STATUS).send().await.json()["syncStatus"],
        "SUCCESS"
    );
    let (id, provider, kind, balance): (i64, String, String, Decimal) = picsou::db::query_as(
        "SELECT id, provider, type::text, current_balance FROM account \
         WHERE external_account_id = 'groupama_es_p1' AND member_id = $1",
    )
    .bind(owner)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(provider, providers::GROUPAMA_ES);
    assert_eq!(kind, "EMPLOYEE_SAVINGS");
    assert_eq!(balance, d("30"));
    let funds = client
        .get(&format!("/api/accounts/{id}/holdings"))
        .send()
        .await
        .json();
    let fund = &funds[0];
    assert_eq!(fund["ticker"], "GES-A1");
    assert_eq!(d(&fund["currentValueEur"].to_string()), d("30"));
    assert_eq!(d(&fund["costBasisEur"].to_string()), d("24"));
    assert!(fund["currentPrice"].is_null());
    assert!(fund["averageBuyIn"].is_null());
    assert_eq!(
        client
            .delete(&format!("/api/accounts/{id}"))
            .send()
            .await
            .status,
        204
    );
    assert!(session_of(&app, BANK, owner).await.is_none());
}

#[tokio::test]
async fn an_incomplete_second_plan_keeps_the_entire_previous_snapshot() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    answer(&sidecar, "/positions", portfolio()).await;
    let first = sync_stored(&app, &client, BANK, owner, BASE).await;
    assert_eq!(first["syncStatus"], "SUCCESS");
    sidecar.reset().await;
    let mut broken = portfolio();
    broken[0]["positions"][0]["label"] = json!("Replacement");
    broken
        .as_array_mut()
        .unwrap()
        .push(json!({"externalId":"p2","snapshotComplete":true,"positions":[],"balanceEur":"20"}));
    answer(&sidecar, "/positions", broken).await;
    app.clock.advance(Duration::from_secs(60));
    assert_eq!(
        client.post("/api/groupama-es/sync").send().await.status,
        202
    );
    settle(&app).await;
    let status = client.get(STATUS).send().await.json();
    assert_eq!(status["lastSyncError"], "PORTFOLIO_INCOMPLETE");
    assert_eq!(
        status["lastSuccessfulSyncAt"],
        first["lastSuccessfulSyncAt"]
    );
    assert_eq!(status["isActive"], true);
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 1);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account_holding WHERE name = 'Fonds A'"
        )
        .await,
        1
    );
    assert_eq!(
        count(&app, "SELECT count(*) FROM balance_snapshot").await,
        1
    );
}

#[tokio::test]
async fn the_daily_run_reuses_the_session_and_expiry_never_triggers_a_login() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (_, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "opaque").await;
    app.state.jobs.catch_up.tick(Some(&app.state)).await;
    answer(&sidecar, "/positions", portfolio()).await;
    next_daily_sync(&app).await;
    next_daily_sync(&app).await;
    let calls = sidecar.received_requests().await.unwrap();
    assert_eq!(calls.len(), 2);
    for call in calls {
        assert_eq!(call.url.path(), "/positions");
        assert_eq!(
            call.body_json::<Value>().unwrap(),
            json!({"sessionState":"opaque"})
        );
    }
    let status = app.login_admin().await.get(STATUS).send().await.json();
    assert_eq!(status["syncStatus"], "SUCCESS");
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 1);
    assert_eq!(count(&app, "SELECT count(*) FROM account_holding").await, 1);
    sidecar.reset().await;
    fail(
        &sidecar,
        "/positions",
        401,
        json!({"detail":"SESSION_EXPIRED"}),
    )
    .await;
    next_daily_sync(&app).await;
    next_daily_sync(&app).await;
    let expired = app.login_admin().await.get(STATUS).send().await.json();
    assert_eq!(expired["isActive"], false);
    assert_eq!(expired["lastSyncError"], "SESSION_EXPIRED");
    assert_eq!(
        expired["lastSuccessfulSyncAt"],
        status["lastSuccessfulSyncAt"]
    );
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_captcha_or_unsupported_challenge_never_replaces_a_good_session() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    let previous = store_session(&app, BANK, owner, "active").await;
    answer(
        &sidecar,
        "/initiate",
        json!({"processId":"challenge","mfaRequired":true,"mfaType":"PUSH"}),
    )
    .await;
    assert_eq!(initiate(&client).await["code"], "MFA_TYPE_UNSUPPORTED");
    assert_eq!(
        complete(&client, "1234").await["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    sidecar.reset().await;
    fail(
        &sidecar,
        "/initiate",
        409,
        json!({"detail":"CAPTCHA_BLOCKED"}),
    )
    .await;
    for _ in 0..4 {
        assert_eq!(initiate(&client).await["code"], "CAPTCHA_BLOCKED");
    }
    assert_eq!(initiate(&client).await["status"], 429);
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 4);
    let session = session_of(&app, BANK, owner).await.unwrap();
    assert_eq!(session.id, previous);
    assert!(session.active);
}
