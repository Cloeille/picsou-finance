//! The Bricks.co connector over HTTP, the sidecar stubbed. Synthetic data only.

use picsou::ledger::sidecar::SidecarBank;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, check_kept_by_hand, count, d, fail, session_of, settle,
    sync_stored,
};

const URL: &str = "BRICKS_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Bricks;
const BASE: &str = "/api/bricks";

fn contract(id: &str, refunded: bool, value: &str) -> Value {
    json!({ "propertyId": id, "name": format!("Projet {id}"), "refunded": refunded, "valueEur": value })
}

fn portfolio(contracts: Vec<Value>, total: &str, wallet: &str, state: &str) -> Value {
    json!({
        "currency": "EUR", "contracts": contracts, "contractsTotalEur": total, "walletEur": wallet,
        "snapshotComplete": true, "sessionState": state
    })
}

async fn balances(app: &picsou::testing::TestApp) -> Vec<(String, String, Decimal)> {
    picsou::db::query_as(
        "SELECT external_account_id, type::text, current_balance FROM account ORDER BY external_account_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn contracts_and_the_wallet_are_written_and_the_session_refreshed() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/portfolio",
        portfolio(
            vec![
                contract("p-1", false, "450.00"),
                contract("p-2", true, "0.00"),
            ],
            "450.00",
            "20.05",
            "refreshed-state",
        ),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;

    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    assert_eq!(
        balances(&app).await,
        vec![
            (
                "bricks_property_p-1".into(),
                "CROWDFUNDING".into(),
                d("450.00")
            ),
            ("bricks_wallet".into(), "CHECKING".into(), d("20.05")),
        ],
        "a contract refunded before the first sync adds no empty account"
    );
    let (name, provider): (String, String) = picsou::db::query_as(
        "SELECT name, provider FROM account WHERE external_account_id = 'bricks_property_p-1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((name.as_str(), provider.as_str()), ("Projet p-1", "Bricks"));
    assert_eq!(
        count(&app, "SELECT count(*) FROM balance_snapshot").await,
        2
    );
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "refreshed-state"
    );
}

#[tokio::test]
async fn a_contract_refunded_after_a_sync_drops_to_zero() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/portfolio"))
        .respond_with(ResponseTemplate::new(200).set_body_json(portfolio(
            vec![contract("p-1", false, "100.00")],
            "100.00",
            "0",
            "s1",
        )))
        .up_to_n_times(1)
        .mount(&sidecar)
        .await;
    answer(
        &sidecar,
        "/portfolio",
        portfolio(vec![contract("p-1", true, "0.00")], "0.00", "100.00", "s2"),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    sync_stored(&app, &client, BANK, member_id, BASE).await;

    assert_eq!(client.post("/api/bricks/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(
        balances(&app).await,
        vec![
            (
                "bricks_property_p-1".into(),
                "CROWDFUNDING".into(),
                d("0.00")
            ),
            ("bricks_wallet".into(), "CHECKING".into(), d("100.00")),
        ]
    );
}

#[tokio::test]
async fn a_contract_bricks_no_longer_lists_drops_to_zero() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/portfolio"))
        .respond_with(ResponseTemplate::new(200).set_body_json(portfolio(
            vec![
                contract("p-1", false, "100.00"),
                contract("p-2", false, "50.00"),
            ],
            "150.00",
            "0",
            "s1",
        )))
        .up_to_n_times(1)
        .mount(&sidecar)
        .await;
    answer(
        &sidecar,
        "/portfolio",
        portfolio(vec![contract("p-1", false, "100.00")], "100.00", "0", "s2"),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    sync_stored(&app, &client, BANK, member_id, BASE).await;

    assert_eq!(client.post("/api/bricks/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(
        balances(&app).await,
        vec![
            (
                "bricks_property_p-1".into(),
                "CROWDFUNDING".into(),
                d("100.00")
            ),
            ("bricks_property_p-2".into(), "CROWDFUNDING".into(), d("0")),
            ("bricks_wallet".into(), "CHECKING".into(), d("0")),
        ]
    );
}

#[tokio::test]
async fn a_relabelled_contract_bricks_no_longer_lists_drops_to_zero() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/portfolio"))
        .respond_with(ResponseTemplate::new(200).set_body_json(portfolio(
            vec![contract("p-1", false, "100.00")],
            "100.00",
            "0",
            "s1",
        )))
        .up_to_n_times(1)
        .mount(&sidecar)
        .await;
    answer(&sidecar, "/portfolio", portfolio(vec![], "0.00", "0", "s2")).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    sync_stored(&app, &client, BANK, member_id, BASE).await;
    let id: i64 = picsou::db::query_scalar(
        "SELECT id FROM account WHERE external_account_id = 'bricks_property_p-1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let renamed = client
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({
            "name": "Projet p-1", "type": "CROWDFUNDING", "provider": "Custom",
            "currency": "EUR", "isManual": false
        }))
        .send()
        .await;
    assert_eq!(renamed.status, 200);
    assert_eq!(renamed.json()["provider"], "Custom");

    assert_eq!(client.post("/api/bricks/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(
        balances(&app).await,
        vec![
            ("bricks_property_p-1".into(), "CROWDFUNDING".into(), d("0")),
            ("bricks_wallet".into(), "CHECKING".into(), d("0")),
        ]
    );
}

#[tokio::test]
async fn closing_missing_contracts_spares_manual_accounts_and_other_members() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/portfolio", portfolio(vec![], "0.00", "0", "s1")).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let other_id = app.create_managed_member("Other").await;
    for (member, external_id, manual) in [
        (member_id, "bricks_property_converted", true),
        (other_id, "bricks_property_other", false),
    ] {
        picsou::db::query(
            "INSERT INTO account (member_id, name, type, provider, currency, current_balance, \
             is_manual, color, external_account_id) \
             VALUES ($1, 'Projet', 'CROWDFUNDING', 'Bricks', 'EUR', 70, $2, '#000000', $3)",
        )
        .bind(member)
        .bind(manual)
        .bind(external_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    sync_stored(&app, &client, BANK, member_id, BASE).await;

    assert_eq!(
        balances(&app).await,
        vec![
            (
                "bricks_property_converted".into(),
                "CROWDFUNDING".into(),
                d("70")
            ),
            (
                "bricks_property_other".into(),
                "CROWDFUNDING".into(),
                d("70")
            ),
            ("bricks_wallet".into(), "CHECKING".into(), d("0")),
        ]
    );
}

#[tokio::test]
async fn contracts_that_miss_the_total_write_nothing() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/portfolio",
        portfolio(vec![contract("p-1", false, "450.00")], "450.01", "0", "s"),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;

    assert_eq!(status["lastSyncError"], "PORTFOLIO_INCOMPLETE");
    assert_eq!(status["isActive"], true);
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 0);
}

#[tokio::test]
async fn an_expired_session_waits_for_the_member_to_reconnect() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/portfolio",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let status = sync_stored(&app, &client, BANK, member_id, BASE).await;

    assert_eq!(status["lastSyncError"], "SESSION_EXPIRED");
    assert_eq!(status["isActive"], false);
}

#[tokio::test]
async fn the_login_sends_the_email_then_the_code_and_maps_a_wrong_code() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_json(
            json!({ "email": "member@example.test", "password": "secret" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "processId": "p-1", "mfaRequired": true, "mfaType": "OTP", "sessionState": null
        })))
        .expect(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_json(json!({ "processId": "p-1", "code": "000000" })))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({ "detail": "INVALID_OTP" })))
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let initiated = client
        .post("/api/bricks/auth/initiate")
        .json(&json!({ "email": "member@example.test", "password": "secret" }))
        .send()
        .await;
    let wrong = client
        .post("/api/bricks/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "000000" }))
        .send()
        .await;
    let malformed = client
        .post("/api/bricks/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "12a" }))
        .send()
        .await;

    assert_eq!(initiated.status, 200, "{}", initiated.text());
    assert_eq!(initiated.json()["mfaType"], "OTP");
    assert_eq!(wrong.json()["code"], "INVALID_OTP");
    assert_eq!(malformed.status, 422);
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn codes_have_their_own_rate_limit_apart_from_sign_ins() {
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
        400,
        json!({ "detail": "INVALID_OTP" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let sign_in = json!({ "email": "member@example.test", "password": "secret" });
    for _ in 0..5 {
        client
            .post("/api/bricks/auth/initiate")
            .json(&sign_in)
            .send()
            .await;
    }
    let code = json!({ "processId": "p-1", "code": "000000" });

    let limited = client
        .post("/api/bricks/auth/initiate")
        .json(&sign_in)
        .send()
        .await;
    let wrong = client
        .post("/api/bricks/auth/complete")
        .json(&code)
        .send()
        .await;

    assert_eq!(limited.status, 429);
    assert_eq!(
        wrong.json()["code"],
        "INVALID_OTP",
        "a code is still checked after five sign-ins"
    );
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/portfolio",
        portfolio(
            vec![contract("p-1", false, "450.00")],
            "450.00",
            "20.05",
            "refreshed-state",
        ),
    )
    .await;
    check_kept_by_hand(BANK, URL, BASE, &sidecar, "bricks_property_p-1").await;
}
