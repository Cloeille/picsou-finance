//! Synthetic Groupama browser sessions and PEE snapshots, through the real routes.

mod first_import;
mod manual;
mod removal;
mod transport;

use std::time::Duration;

use picsou::ledger::{providers, sidecar::SidecarBank};
use picsou::testing::{Client, TestApp};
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
            "label": "Fonds A", "fundCode": "a1b2c3d4e5f6a1b2c3d4e5f6", "quantity": "0",
            "unitValue": null, "valueEur": "30", "pnlEur": "6"
        }]
    }])
}

fn two_plans() -> Value {
    let mut plans = portfolio();
    let mut second = plans[0].clone();
    second["externalId"] = json!("p2");
    second["name"] = json!("Another PEE");
    plans.as_array_mut().unwrap().push(second);
    plans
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

async fn cancellation_ids(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.url.path() == "/cancel")
        .map(|r| {
            assert_eq!(r.method, "POST");
            let body = r.body_json::<Value>().unwrap();
            assert_eq!(body.as_object().unwrap().len(), 1);
            body["processId"].as_str().unwrap().to_owned()
        })
        .collect()
}

async fn challenge(server: &MockServer, id: &str) {
    answer(
        server,
        "/initiate",
        json!({"processId":id,"mfaRequired":true,"mfaType":"SMS"}),
    )
    .await;
}

#[tokio::test]
async fn replacing_a_challenge_closes_only_its_own_browser_before_the_next_sign_in() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let (other, _) = member(&app, "another").await;
    challenge(&sidecar, "first").await;
    assert_eq!(initiate(&client).await["processId"], "first");
    sidecar.reset().await;
    challenge(&sidecar, "second").await;
    assert_eq!(initiate(&other).await["processId"], "second");
    sidecar.reset().await;
    challenge(&sidecar, "third").await;
    answer(&sidecar, "/cancel", json!({})).await;
    assert_eq!(initiate(&client).await["processId"], "third");
    let calls = sidecar.received_requests().await.unwrap();
    assert_eq!(calls[0].url.path(), "/cancel");
    assert_eq!(calls[1].url.path(), "/initiate");
    assert_eq!(cancellation_ids(&sidecar).await, ["first"]);
    assert_eq!(
        other.delete("/api/groupama-es/session").send().await.status,
        204
    );
    assert_eq!(cancellation_ids(&sidecar).await, ["first", "second"]);
}

#[tokio::test]
async fn disconnect_cancels_a_challenge_that_arrives_after_the_local_removal() {
    use wiremock::{
        Mock,
        matchers::{method, path},
    };
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    let reached = std::sync::Arc::new(tokio::sync::Notify::new());
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .respond_with(super::support::DelayedNotify {
            in_flight: reached.clone(),
            delay: Duration::from_secs(2),
            body: json!({"mfaRequired":true,"mfaType":"SMS","processId":"late"}),
        })
        .mount(&sidecar)
        .await;
    answer(&sidecar, "/cancel", json!({})).await;
    let disconnect = async {
        tokio::time::timeout(Duration::from_secs(5), reached.notified())
            .await
            .unwrap();
        assert_eq!(
            client
                .delete("/api/groupama-es/session")
                .send()
                .await
                .status,
            204
        );
    };
    let (result, ()) = tokio::join!(initiate(&client), disconnect);
    assert_eq!(result["code"], "AUTH_ATTEMPT_EXPIRED");
    assert_eq!(cancellation_ids(&sidecar).await, ["late"]);
    assert!(session_of(&app, BANK, owner).await.is_none());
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
    let stored = app.state.crypto.decrypt(&session.session_state).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&stored).unwrap()["browser"],
        "opaque"
    );
    assert!(!stored.contains("saver") && !stored.contains("synthetic"));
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
    assert_eq!(cancellation_ids(&sidecar).await, ["challenge", "challenge"]);
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 5);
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
    let (id, provider, kind, balance, external): (i64, String, String, Decimal, String) =
        picsou::db::query_as(
            "SELECT id, provider, type::text, current_balance, external_account_id FROM account \
         WHERE member_id = $1",
        )
        .bind(owner)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(external.starts_with(providers::GROUPAMA_ES_ID_PREFIX));
    assert!(external.ends_with("_p1"));
    assert_eq!(provider, providers::GROUPAMA_ES);
    assert_eq!(kind, "EMPLOYEE_SAVINGS");
    assert_eq!(balance, d("30"));
    let funds = client
        .get(&format!("/api/accounts/{id}/holdings"))
        .send()
        .await
        .json();
    let fund = &funds[0];
    assert_eq!(fund["ticker"], "GES-A1B2C3D4E5F6A1B2C3D4E5F6");
    assert_eq!(d(&fund["currentValueEur"].to_string()), d("30"));
    assert_eq!(d(&fund["costBasisEur"].to_string()), d("24"));
    assert!(fund["currentPrice"].is_null());
    sidecar.reset().await;
    challenge(&sidecar, "pending").await;
    answer(&sidecar, "/cancel", json!({})).await;
    assert_eq!(initiate(&client).await["processId"], "pending");
    assert!(fund["averageBuyIn"].is_null());
    assert_eq!(
        client
            .delete(&format!("/api/accounts/{id}"))
            .send()
            .await
            .status,
        204
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while cancellation_ids(&sidecar).await.is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(cancellation_ids(&sidecar).await, ["pending"]);
    assert!(session_of(&app, BANK, owner).await.is_none());
}

fn unit_edit(account: i64, code: &str) -> Value {
    json!({
        "accountId": account, "ticker": code, "name": "Example",
        "quantity": 3, "currentPriceEur": 2, "averageBuyIn": 1
    })
}

#[tokio::test]
async fn unit_edits_cannot_replace_the_gain_of_a_synced_groupama_fund() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, &sidecar, "saver", "30").await;
    let id = account_rows(&app).await[0].0;
    let url = format!("/api/accounts/{id}/holdings");
    let ticker = "GES-A1B2C3D4E5F6A1B2C3D4E5F6";
    let mcp = crate::mcp::StreamableClient::admin(&app, &["accounts:read", "accounts:write"]).await;
    let put = client
        .put(&format!("{url}/{ticker}"))
        .json(&json!({"quantity": 0, "averageBuyIn": 1}))
        .send()
        .await;
    let (error, text) = mcp
        .call_tool(2, "upsert_holding", unit_edit(id, ticker))
        .await;
    assert_eq!((put.status.as_u16(), error), (400, true), "{text}");
    assert!(text.contains("Groupama"), "{text}");
    assert!(
        mcp.call_tool(3, "upsert_holding", unit_edit(id, "NEW"))
            .await
            .0
    );
    let (error, text) = mcp
        .call_tool(
            4,
            "delete_holding",
            json!({"accountId": id, "ticker": ticker}),
        )
        .await;
    assert!(error && text.contains("Groupama"), "{text}");
    let removed = client.delete(&format!("{url}/{ticker}")).send().await;
    assert_eq!(removed.status, 400, "{}", removed.text());
    let account = client
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    assert_eq!(account["holdingDeletionLocked"], true);
    let lines = client.get(&url).send().await.json();
    assert_eq!(lines.as_array().unwrap().len(), 1);
    let fund = &lines[0];
    assert_eq!(d(&fund["currentValueEur"].to_string()), d("30"));
    assert_eq!(d(&fund["costBasisEur"].to_string()), d("24"));
    assert_eq!(d(&fund["pnlEur"].to_string()), d("6"));
    assert!(fund["currentPrice"].is_null() && fund["averageBuyIn"].is_null());
    app.clock.advance(Duration::from_secs(86_400));
    picsou::jobs::scheduler::daily_snapshots(&app.state)
        .await
        .unwrap();
    assert_eq!(history(&app, id).await, [d("30"), d("30")]);
    let latest: (Decimal, Decimal) = picsou::db::query_as(
        "SELECT balance, invested_amount FROM balance_snapshot WHERE account_id = $1 ORDER BY date DESC LIMIT 1",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(latest, (d("30"), d("24")));
}

#[tokio::test]
async fn a_manual_portfolio_with_the_groupama_label_still_accepts_unit_edits() {
    let app = TestApp::builder().with_admin().spawn().await;
    let (client, owner) = admin(&app).await;
    super::support::seed_account(
        &app,
        owner,
        "groupama_es_manual",
        "Manual",
        "COMPTE_TITRES",
        providers::GROUPAMA_ES,
        true,
    )
    .await;
    let mcp = crate::mcp::StreamableClient::admin(&app, &["accounts:read", "accounts:write"]).await;
    let manual = account_rows(&app).await[0].0;
    let (error, text) = mcp
        .call_tool(2, "upsert_holding", unit_edit(manual, "GES-ETF"))
        .await;
    assert!(!error, "{text}");
    let edited = client
        .put(&format!("/api/accounts/{manual}/holdings/GES-ETF"))
        .json(&json!({"quantity": 4, "averageBuyIn": 2}))
        .send()
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    assert_eq!(d(&edited.json()["quantity"].to_string()), d("4"));
    let (error, text) = mcp
        .call_tool(
            3,
            "delete_holding",
            json!({"accountId": manual, "ticker": "GES-ETF"}),
        )
        .await;
    assert!(!error, "{text}");
    assert!(
        !mcp.call_tool(4, "upsert_holding", unit_edit(manual, "GES-ETF"))
            .await
            .0
    );
    let response = client
        .delete(&format!("/api/accounts/{manual}/holdings/GES-ETF"))
        .send()
        .await;
    assert_eq!(response.status, 204, "{}", response.text());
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

async fn account_rows(app: &TestApp) -> Vec<(i64, String, Decimal)> {
    picsou::db::query_as(
        "SELECT id, external_account_id, current_balance FROM account WHERE deleted_at IS NULL ORDER BY id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn history(app: &TestApp, account_id: i64) -> Vec<Decimal> {
    picsou::db::query_scalar(
        "SELECT balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn direct_login(
    app: &TestApp,
    client: &Client,
    server: &MockServer,
    login: &str,
    value: &str,
) {
    server.reset().await;
    answer(
        server,
        "/initiate",
        json!({"mfaRequired":false,"sessionState":"browser"}),
    )
    .await;
    let mut plans = portfolio();
    plans[0]["balanceEur"] = json!(value);
    plans[0]["positions"][0]["valueEur"] = json!(value);
    answer(server, "/positions", plans).await;
    let response = client
        .post(INIT)
        .json(&json!({"login":login,"password":"example"}))
        .send()
        .await;
    assert_eq!(response.status, 200);
    settle(app).await;
    assert_eq!(
        client.get(STATUS).send().await.json()["syncStatus"],
        "SUCCESS"
    );
}

async fn delete_with_impact(client: &Client, id: i64, disconnects: bool) {
    let path = format!("/api/accounts/{id}");
    let impact = client
        .get(&format!("{path}/deletion-impact"))
        .send()
        .await
        .json();
    assert_eq!(impact["removesConnection"], disconnects);
    assert_eq!(client.delete(&path).send().await.status, 204);
}

#[tokio::test]
async fn identical_plan_labels_do_not_mix_logins_or_their_balance_history() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    direct_login(&app, &client, &server, "holder-one", "30").await;
    let original = account_rows(&app).await.remove(0);
    assert!(!original.1.contains("holder-one"));
    app.clock.advance(Duration::from_secs(86_400));
    let client = app.login_admin().await;
    direct_login(&app, &client, &server, "holder-two", "50").await;
    let rows = account_rows(&app).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], original);
    assert_ne!(rows[1].1, original.1);
    // Removing the last account of the current login must stop its daily sync.
    delete_with_impact(&client, rows[1].0, true).await;
    assert!(session_of(&app, BANK, owner).await.is_none());
    direct_login(&app, &client, &server, "  holder-one  ", "40").await;
    assert_eq!(
        account_rows(&app).await,
        [(original.0, original.1, d("40"))]
    );
    assert_eq!(history(&app, original.0).await, [d("30"), d("40")]);
}

#[tokio::test]
async fn a_deleted_plan_only_suppresses_that_same_login() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, &server, "first", "30").await;
    let deleted = account_rows(&app).await[0].0;
    delete_with_impact(&client, deleted, true).await;
    direct_login(&app, &client, &server, "second", "50").await;
    let active = account_rows(&app).await;
    assert_eq!(active.len(), 1);
    assert_ne!(active[0].0, deleted);
    assert_eq!(active[0].2, d("50"));
    direct_login(&app, &client, &server, "first", "70").await;
    assert_eq!(account_rows(&app).await, active);
    assert_eq!(history(&app, deleted).await, [d("30")]);
}

#[tokio::test]
async fn deleting_an_old_plan_during_the_next_logins_first_import_keeps_the_new_session() {
    use wiremock::{
        Mock,
        matchers::{method, path},
    };
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    direct_login(&app, &client, &server, "previous", "10").await;
    let old = account_rows(&app).await[0].0;
    server.reset().await;
    answer(
        &server,
        "/initiate",
        json!({"mfaRequired":false,"sessionState":"new"}),
    )
    .await;
    let reached = std::sync::Arc::new(tokio::sync::Notify::new());
    Mock::given(method("POST"))
        .and(path("/positions"))
        .respond_with(super::support::DelayedNotify {
            in_flight: reached.clone(),
            delay: Duration::from_secs(2),
            body: portfolio(),
        })
        .mount(&server)
        .await;
    assert_eq!(initiate(&client).await["mfaRequired"], false);
    tokio::time::timeout(Duration::from_secs(5), reached.notified())
        .await
        .unwrap();
    delete_with_impact(&client, old, false).await;
    settle(&app).await;
    assert!(session_of(&app, BANK, owner).await.unwrap().active);
    let active = account_rows(&app).await;
    assert_eq!(active.len(), 1);
    assert_ne!(active[0].0, old);
    assert_eq!(active[0].2, d("30"));
}

#[tokio::test]
async fn only_an_explicit_member_choice_can_link_an_older_plan_through_sms() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    let (other, _) = member(&app, "another").await;
    answer(&server, "/positions", portfolio()).await;
    let first = sync_stored(&app, &client, BANK, owner, BASE).await;
    assert_eq!(first["syncStatus"], "SUCCESS");
    let (id, legacy, _) = account_rows(&app).await.remove(0);
    assert_eq!(legacy, "groupama_es_p1");
    // Changing the account type and display label never changes its origin.
    picsou::db::query("UPDATE account SET type = 'PER', provider = 'Renamed' WHERE id = $1")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        client
            .delete("/api/groupama-es/session")
            .send()
            .await
            .status,
        204
    );
    assert!(
        other
            .get(STATUS)
            .send()
            .await
            .json()
            .get("legacyAccounts")
            .is_none()
    );
    let older = client.get(STATUS).send().await.json();
    assert_eq!(older["legacyAccounts"][0]["id"], id);
    assert_eq!(older["legacyAccounts"][0]["deleted"], false);
    app.clock.advance(Duration::from_secs(86_400));
    let client = app.login_admin().await;
    let other = app.login("another", "password-1234").await;
    server.reset().await;
    challenge(&server, "challenge").await;
    assert_eq!(initiate(&client).await["code"], "ACTION_REQUIRED");
    let request = json!({"login":"saver","password":"synthetic","legacyAccounts":[{"id":id,"sameLogin":true}]});
    assert_eq!(
        other.post(INIT).json(&request).send().await.json()["code"],
        "ACTION_REQUIRED"
    );
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(
        client.post(INIT).json(&request).send().await.json()["mfaRequired"],
        true
    );
    assert_eq!(
        server.received_requests().await.unwrap()[0]
            .body_json::<Value>()
            .unwrap(),
        json!({"login":"saver","password":"synthetic"})
    );
    answer(&server, "/complete", json!({"sessionState":"browser"})).await;
    answer(&server, "/positions", portfolio()).await;
    assert_eq!(complete(&client, "012345").await["syncStatus"], "QUEUED");
    settle(&app).await;
    let rows = account_rows(&app).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, id);
    assert_ne!(rows[0].1, legacy);
    assert_eq!(history(&app, id).await, [d("30"), d("30")]);
    assert!(
        client
            .get(STATUS)
            .send()
            .await
            .json()
            .get("legacyAccounts")
            .is_none()
    );
    app.clock.advance(Duration::from_secs(86_400));
    let client = app.login_admin().await;
    direct_login(&app, &client, &server, "saver", "60").await;
    assert_eq!(history(&app, id).await, [d("30"), d("30"), d("60")]);
}

#[tokio::test]
async fn a_stale_choice_rolls_back_all_links_and_offers_a_new_login() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    answer(&server, "/positions", two_plans()).await;
    sync_stored(&app, &client, BANK, owner, BASE).await;
    let before = account_rows(&app).await;
    assert_eq!(before.len(), 2);
    server.reset().await;
    answer(
        &server,
        "/initiate",
        json!({"mfaRequired":false,"sessionState":"browser"}),
    )
    .await;
    // The second confirmed plan is missing from this reading.
    answer(&server, "/positions", portfolio()).await;
    let choices: Vec<_> = before
        .iter()
        .map(|(id, _, _)| json!({"id":id,"sameLogin":true}))
        .collect();
    let request = json!({"login":"saver","password":"example","legacyAccounts":choices});
    assert_eq!(client.post(INIT).json(&request).send().await.status, 200);
    settle(&app).await;
    assert_eq!(account_rows(&app).await, before);
    assert_eq!(
        count(&app, "SELECT count(*) FROM balance_snapshot").await,
        2
    );
    let status = client.get(STATUS).send().await.json();
    assert_eq!(status["lastSyncError"], "ACTION_REQUIRED");
    assert_eq!(status["isActive"], false);
    assert_eq!(status["legacyAccounts"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_deleted_legacy_plan_can_only_exclude_its_confirmed_owner() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    answer(&server, "/positions", portfolio()).await;
    sync_stored(&app, &client, BANK, owner, BASE).await;
    let old = account_rows(&app).await[0].0;
    picsou::db::query("UPDATE account SET type = 'PER' WHERE id = $1")
        .bind(old)
        .execute(&app.state.db)
        .await
        .unwrap();
    delete_with_impact(&client, old, true).await;
    assert_eq!(
        client.get(STATUS).send().await.json()["legacyAccounts"][0]["deleted"],
        true
    );
    answer(
        &server,
        "/initiate",
        json!({"mfaRequired":false,"sessionState":"browser"}),
    )
    .await;
    for (login, same) in [("other", false), ("original", true)] {
        let request = json!({"login":login,"password":"example","legacyAccounts":[{"id":old,"sameLogin":same}]});
        assert_eq!(client.post(INIT).json(&request).send().await.status, 200);
        settle(&app).await;
        assert_eq!(
            client.get(STATUS).send().await.json()["syncStatus"],
            "SUCCESS"
        );
        let active = account_rows(&app).await;
        assert_eq!(active.len(), 1);
        assert_ne!(active[0].0, old);
        assert_eq!(history(&app, old).await, [d("30")]);
    }
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 2);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account WHERE external_account_id = 'groupama_es_p1'"
        )
        .await,
        0
    );
    direct_login(&app, &client, &server, "original", "90").await;
    assert_eq!(account_rows(&app).await[0].2, d("30"));
}

#[tokio::test]
async fn one_customer_number_on_two_members_has_two_independent_namespaces() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, _) = admin(&app).await;
    let (other, second) = member(&app, "another").await;
    direct_login(&app, &client, &server, "saver", "30").await;
    direct_login(&app, &other, &server, "saver", "50").await;
    let rows = account_rows(&app).await;
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].1, rows[1].1);
    delete_with_impact(&client, rows[0].0, true).await;
    assert!(session_of(&app, BANK, second).await.unwrap().active);
    assert_eq!(history(&app, rows[1].0).await, [d("50")]);
}

#[tokio::test]
async fn an_invalid_code_returning_after_disconnect_cannot_park_the_browser_again() {
    use wiremock::{
        Mock, Request, ResponseTemplate,
        matchers::{method, path},
    };
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, _) = admin(&app).await;
    challenge(&server, "challenge").await;
    assert_eq!(initiate(&client).await["processId"], "challenge");
    let reached = std::sync::Arc::new(tokio::sync::Notify::new());
    let signal = reached.clone();
    Mock::given(method("POST"))
        .and(path("/complete"))
        .respond_with(move |_: &Request| {
            signal.notify_one();
            ResponseTemplate::new(401)
                .set_body_json(json!({"detail":"INVALID_OTP"}))
                .set_delay(Duration::from_secs(2))
        })
        .mount(&server)
        .await;
    answer(&server, "/cancel", json!({})).await;
    let disconnect = async {
        tokio::time::timeout(Duration::from_secs(5), reached.notified())
            .await
            .unwrap();
        assert_eq!(
            client
                .delete("/api/groupama-es/session")
                .send()
                .await
                .status,
            204
        );
    };
    let (result, ()) = tokio::join!(complete(&client, "0000"), disconnect);
    assert_eq!(result["code"], "AUTH_ATTEMPT_EXPIRED");
    assert_eq!(cancellation_ids(&server).await, ["challenge"]);
    assert_eq!(
        complete(&client, "1234").await["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
}

/// PostgreSQL can hold up the initial account read while a disconnect completes.
/// SQLite serializes the writer and has no exclusive table lock with this behaviour.
#[tokio::test]
async fn disconnect_during_the_legacy_lookup_stops_the_login_before_the_browser() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    if app.state.db.is_sqlite() {
        return;
    }
    let (client, _) = admin(&app).await;
    challenge(&server, "late").await;
    let mut lookup = app.state.db.begin().await.unwrap();
    picsou::db::query("LOCK TABLE account IN ACCESS EXCLUSIVE MODE")
        .execute(&mut lookup)
        .await
        .unwrap();
    let disconnect = async {
        app.wait_for_blocked(1).await;
        assert_eq!(
            client
                .delete("/api/groupama-es/session")
                .send()
                .await
                .status,
            204
        );
        lookup.commit().await.unwrap();
    };
    let (response, ()) = tokio::join!(initiate(&client), disconnect);
    assert_eq!(response["code"], "AUTH_ATTEMPT_EXPIRED");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn deletion_waiting_on_the_first_import_rechecks_the_plan_owner() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    answer(&server, "/positions", portfolio()).await;
    sync_stored(&app, &client, BANK, owner, BASE).await;
    let id = account_rows(&app).await[0].0;
    answer(
        &server,
        "/initiate",
        json!({"mfaRequired":false,"sessionState":"browser"}),
    )
    .await;
    // The import holds the session lock, then waits for our account row. Deletion sees the
    // old id and queues behind the import. SQLite already serializes both writers.
    let blocker = if app.state.db.is_sqlite() {
        None
    } else {
        let mut tx = app.state.db.begin().await.unwrap();
        picsou::db::query("SELECT id FROM account WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_one(&mut tx)
            .await
            .unwrap();
        Some(tx)
    };
    let request =
        json!({"login":"saver","password":"example","legacyAccounts":[{"id":id,"sameLogin":true}]});
    assert_eq!(client.post(INIT).json(&request).send().await.status, 200);
    if blocker.is_some() {
        app.wait_for_blocked(1).await;
    } else {
        settle(&app).await;
    }
    let release = async {
        if let Some(tx) = blocker {
            app.wait_for_blocked(2).await;
            tx.commit().await.unwrap();
        }
    };
    let path = format!("/api/accounts/{id}");
    let (removed, ()) = tokio::join!(client.delete(&path).send(), release);
    assert_eq!(removed.status, 204);
    settle(&app).await;
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account WHERE external_account_id = 'groupama_es_p1'"
        )
        .await,
        0
    );
    assert!(session_of(&app, BANK, owner).await.is_none());
    assert_eq!(history(&app, id).await, [d("30")]);
}

#[tokio::test]
async fn a_malformed_support_code_never_becomes_a_public_ticker() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, &server, "saver", "30").await;
    let old = account_rows(&app).await;
    server.reset().await;
    let mut invalid = portfolio();
    invalid[0]["positions"][0]["fundCode"] = json!("ABC");
    answer(&server, "/positions", invalid).await;
    assert_eq!(
        client.post("/api/groupama-es/sync").send().await.status,
        202
    );
    settle(&app).await;
    assert_eq!(
        client.get(STATUS).send().await.json()["lastSyncError"],
        "INVALID_DATA"
    );
    assert_eq!(account_rows(&app).await, old);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account_holding WHERE ticker = 'GES-A1B2C3D4E5F6A1B2C3D4E5F6'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn crypto_discovery_keeps_groupama_support_ids_out_of_both_market_requests() {
    use crate::connectors::support::edit_account;
    use picsou::ledger::{holdings, model::AccountType};
    use std::collections::BTreeSet;

    let server = MockServer::start().await;
    let yahoo = MockServer::start().await;
    let market = MockServer::start().await;
    let app = TestApp::builder()
        .with_admin()
        .env(URL, server.uri())
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("COINGECKO_BASE_URL", market.uri())
        .spawn()
        .await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, &server, "saver", "30").await;
    let (_, external, _) = account_rows(&app).await.remove(0);
    edit_account(&app, &client, &external, "CRYPTO", Some("Private")).await;
    let held = holdings::distinct_tickers(&app.state.db, Some((AccountType::Crypto, false)))
        .await
        .unwrap();
    let code = "GES-A1B2C3D4E5F6A1B2C3D4E5F6";
    assert_eq!(held, [code]);
    // The doubles return 404 by default. A public ticker still reaches the
    // Yahoo probe and the fallback lookup, even with the same prefix.
    let mut tickers: BTreeSet<_> = held.into_iter().collect();
    tickers.insert("GES-ETF".to_owned());
    app.state
        .market
        .prices()
        .refresh_crypto_prices(&tickers)
        .await;
    for service in [&yahoo, &market] {
        let requests = service.received_requests().await.unwrap();
        let urls: Vec<_> = requests
            .iter()
            .map(|request| request.url.as_str().to_ascii_uppercase())
            .collect();
        assert!(urls.iter().any(|url| url.contains("GES-ETF")), "{urls:?}");
        assert!(urls.iter().all(|url| !url.contains(code)), "{urls:?}");
    }
}
