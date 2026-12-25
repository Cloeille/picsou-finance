//! Yomoni assurance-vie: /api/yomoni over HTTP, Cognito and portfolio API stubbed with wiremock
//! (YOMONI_COGNITO_URL, YOMONI_API_URL).

mod gate;

use crate::connectors::support::{assert_left_alone, keep_by_hand};
use gate::CognitoGate;
use std::time::Duration;

use picsou::ledger::sidecar::SyncStatus;
use picsou::mcp::sync_status;
use picsou::sync::yomoni;
use picsou::testing::{Client, Response, TestApp};
use reqwest::StatusCode;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::writer_free::{Slow, stays_writable_while};

const PASSWORD: &str = "password-1234";
const CONTRACT_ID: Uuid = Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
const COMPARTMENT_ID: Uuid = Uuid::from_u128(0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111);
const ISIN_A: &str = "FR0000120271";
const ISIN_B: &str = "LU1681043599";

struct Yomoni {
    app: TestApp,
    cognito: MockServer,
    api: MockServer,
}

impl Yomoni {
    async fn start() -> Self {
        let cognito = MockServer::start().await;
        let url = cognito.uri();
        Self::with_cognito(cognito, url).await
    }

    async fn gated() -> (Self, CognitoGate) {
        let cognito = MockServer::start().await;
        let gate = CognitoGate::start(cognito.uri()).await;
        (Self::with_cognito(cognito, gate.url.clone()).await, gate)
    }

    async fn with_cognito(cognito: MockServer, url: String) -> Self {
        let api = MockServer::start().await;
        let app = TestApp::builder()
            .env("YOMONI_COGNITO_URL", url)
            .env("YOMONI_API_URL", api.uri())
            .with_admin()
            .spawn()
            .await;
        Self { app, cognito, api }
    }

    async fn member(&self, name: &str) -> (i64, Client) {
        let (_, member_id) = self.app.create_member(name, PASSWORD).await;
        (member_id, self.app.login(name, PASSWORD).await)
    }

    async fn stub_login(&self, id_token: &str, refresh_token: &str) {
        Mock::given(method("POST"))
            .and(header("content-type", "application/x-amz-json-1.1"))
            .and(header(
                "x-amz-target",
                "AWSCognitoIdentityProviderService.InitiateAuth",
            ))
            .and(body_partial_json(
                json!({ "AuthFlow": "USER_PASSWORD_AUTH" }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "AuthenticationResult": {
                    "IdToken": id_token,
                    "RefreshToken": refresh_token
                }
            })))
            .mount(&self.cognito)
            .await;
    }

    async fn stub_refresh(&self, expected_refresh: &str, id_token: &str) {
        self.stub_grant(expected_refresh, json!({ "IdToken": id_token }))
            .await;
    }

    async fn stub_grant(&self, expected_refresh: &str, grant: Value) {
        Mock::given(method("POST"))
            .and(header("content-type", "application/x-amz-json-1.1"))
            .and(header(
                "x-amz-target",
                "AWSCognitoIdentityProviderService.InitiateAuth",
            ))
            .and(body_partial_json(json!({
                "AuthFlow": "REFRESH_TOKEN_AUTH",
                "AuthParameters": { "REFRESH_TOKEN": expected_refresh }
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "AuthenticationResult": grant
            })))
            .mount(&self.cognito)
            .await;
    }

    async fn stub_portfolio(&self, id_token: &str, total: f64, invested: f64, supports: Value) {
        self.stub_contract(id_token, total, None, total, invested, supports)
            .await;
    }

    async fn stub_contract(
        &self,
        id_token: &str,
        amount: f64,
        estimated: Option<f64>,
        outstanding: f64,
        invested: f64,
        supports: Value,
    ) {
        let auth = format!("Bearer {id_token}");
        Mock::given(method("GET"))
            .and(path("/v2/contracts"))
            .and(header("authorization", auth.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                "id": CONTRACT_ID,
                "fiscalEnvelope": "ASSURANCE_VIE",
                "partner": "SURAVENIR",
                "amountEuros": amount,
                "estimatedAmountEuros": estimated,
                "deposits": invested + 50.0,
                "openingDate": "2023-05-10",
                "scheduledPayment": { "montantEuros": 100.0, "periodicite": "MENSUEL" },
                "project": { "label": "Assurance-vie Projet" }
            }])))
            .mount(&self.api)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/v2/contracts/{CONTRACT_ID}/compartments")))
            .and(header("authorization", auth.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                "id": COMPARTMENT_ID,
                "type": "DISCRETIONARY",
                "status": "USED",
                "outstanding": outstanding,
                "contributionWithdrawal": invested
            }])))
            .mount(&self.api)
            .await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/contracts/{CONTRACT_ID}/compartments/{COMPARTMENT_ID}/supports"
            )))
            .and(header("authorization", auth.as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(supports))
            .mount(&self.api)
            .await;
    }

    async fn connection_row(&self, member_id: i64) -> Option<(String, String, String)> {
        picsou::db::query_as(
            "SELECT refresh_token, revision, status FROM yomoni_connection WHERE member_id = $1",
        )
        .bind(member_id)
        .fetch_optional(&self.app.state.db)
        .await
        .expect("yomoni_connection")
    }

    fn pass_rate_limit(&self) {
        self.app.clock.advance(Duration::from_secs(61));
    }
}

async fn connect(client: &Client, username: &str, password: &str) -> Response {
    client
        .post("/api/yomoni/connect")
        .json(&json!({ "username": username, "password": password }))
        .send()
        .await
}

fn two_supports(v1: f64, v2: f64) -> Value {
    json!([
        {
            "isin": ISIN_A,
            "label": "Synthetic Equity ETF",
            "date": "2026-01-02",
            "numberOfShares": 2.0,
            "sharePrice": v1 / 2.0,
            "outstanding": v1
        },
        {
            "isin": ISIN_B,
            "label": "Synthetic World ETF",
            "date": "2026-01-02",
            "numberOfShares": 1.0,
            "sharePrice": v2,
            "outstanding": v2
        }
    ])
}

#[tokio::test]
async fn connect_imports_contract_holdings_metadata_and_encrypts_refresh_token() {
    let y = Yomoni::start().await;
    let (member_id, client) = y.member("alice").await;

    let initial = client.get("/api/yomoni/status").send().await;
    assert_eq!(initial.status, StatusCode::OK);
    assert_eq!(
        initial.json(),
        json!({ "connected": false, "status": null, "lastSyncedAt": null })
    );

    y.stub_login("id-tok-1", "raw-refresh-secret").await;
    y.stub_portfolio("id-tok-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;

    let res = connect(&client, "alice@example.com", "secret-pass").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json(), json!({ "contracts": 1 }));

    let (stored_token, _, status) = y
        .connection_row(member_id)
        .await
        .expect("connection stored");
    assert_eq!(status, "CONNECTED");
    assert_ne!(stored_token, "raw-refresh-secret");
    assert_eq!(
        y.app.state.crypto.decrypt(&stored_token).unwrap(),
        "raw-refresh-secret"
    );

    let status_res = client.get("/api/yomoni/status").send().await.json();
    assert_eq!(status_res["connected"], true);
    assert_eq!(status_res["status"], "CONNECTED");
    assert!(status_res["lastSyncedAt"].is_string());

    let account = picsou::ledger::accounts::find_by_external_id_and_member(
        &y.app.state.db,
        &format!("yomoni_life_{CONTRACT_ID}"),
        member_id,
    )
    .await
    .unwrap()
    .expect("imported account");
    assert_eq!(account.name, "Assurance-vie Projet");
    assert_eq!(account.provider.as_deref(), Some("Yomoni"));
    assert_eq!(account.current_balance, Decimal::new(150, 0));
    assert_eq!(account.provider_invested_eur, Some(Decimal::new(120, 0)));
    assert_eq!(account.provider_paid_in_eur, Some(Decimal::new(170, 0)));
    assert_eq!(
        account.opened_at,
        chrono::NaiveDate::from_ymd_opt(2023, 5, 10)
    );
    assert_eq!(account.scheduled_payment_eur, Some(Decimal::new(100, 0)));
    assert_eq!(
        account.scheduled_payment_cadence,
        Some(picsou::ledger::model::RecurringCadence::Monthly)
    );

    let saved_holdings = picsou::ledger::holdings::find_by_account(&y.app.state.db, account.id)
        .await
        .unwrap();
    assert_eq!(saved_holdings.len(), 2);

    // Editing a holding's cost basis must keep Yomoni's provider valuation intact.
    let edited = client
        .put(&format!("/api/accounts/{}/holdings/{ISIN_A}", account.id))
        .json(&json!({ "quantity": 2.0, "averageBuyIn": 45.0 }))
        .send()
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text());
    let updated_holding =
        picsou::ledger::holdings::find_by_account_and_ticker(&y.app.state.db, account.id, ISIN_A)
            .await
            .unwrap()
            .expect("holding");
    assert_eq!(
        updated_holding.provider_value_eur,
        Some(Decimal::new(100, 0))
    );
}

/// Fees accrue until Yomoni deducts them, so the two amounts of a contract differ most of the year
/// (#1417).
#[tokio::test]
async fn a_first_sign_in_imports_a_contract_whose_management_fees_accrue() {
    let y = Yomoni::start().await;
    let (_, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_contract(
        "id-1",
        1000.0,
        Some(994.0),
        994.0,
        900.0,
        two_supports(700.0, 300.0),
    )
    .await;

    let res = connect(&client, "alice@example.com", "pw").await;

    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let accounts = client.get("/api/accounts").send().await.json();
    assert_eq!(accounts[0]["currentBalance"].as_f64(), Some(1000.0));
}

#[tokio::test]
async fn repeat_sync_updates_without_duplicating_and_preserves_user_edits() {
    let y = Yomoni::start().await;
    let (member_id, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;

    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );

    // Member renames the account and overrides its opening date.
    let ext = format!("yomoni_life_{CONTRACT_ID}");
    let account =
        picsou::ledger::accounts::find_by_external_id_and_member(&y.app.state.db, &ext, member_id)
            .await
            .unwrap()
            .unwrap();
    picsou::db::query("UPDATE account SET name = $2, opened_at = $3 WHERE id = $1")
        .bind(account.id)
        .bind("Mon AV Yomoni")
        .bind(chrono::NaiveDate::from_ymd_opt(2022, 1, 15).unwrap())
        .execute(&y.app.state.db)
        .await
        .unwrap();

    y.cognito.reset().await;
    y.api.reset().await;
    y.stub_refresh("refresh-1", "id-2").await;
    y.stub_portfolio("id-2", 180.0, 140.0, two_supports(110.0, 70.0))
        .await;

    let res = client.post("/api/yomoni/sync").send().await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json(), json!({ "contracts": 1 }));

    let all = picsou::ledger::accounts::find_all_by_member(&y.app.state.db, member_id)
        .await
        .unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "Mon AV Yomoni");
    assert_eq!(
        all[0].opened_at,
        chrono::NaiveDate::from_ymd_opt(2022, 1, 15)
    );
    assert_eq!(all[0].current_balance, Decimal::new(180, 0));
    assert_eq!(all[0].provider_invested_eur, Some(Decimal::new(140, 0)));
}

#[tokio::test]
async fn incomplete_or_unsupported_portfolio_marks_error_keeps_token_and_preserves_prior_holdings()
{
    let y = Yomoni::start().await;
    let (member_id, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );

    // Incomplete holdings on re-sync -> 502 PORTFOLIO_INCOMPLETE, status=ERROR, prior data intact.
    y.cognito.reset().await;
    y.api.reset().await;
    y.stub_refresh("refresh-1", "id-2").await;
    y.stub_portfolio("id-2", 200.0, 120.0, json!([])).await;

    let failed = client.post("/api/yomoni/sync").send().await;
    assert_eq!(failed.status, StatusCode::BAD_GATEWAY);
    assert_eq!(failed.json()["code"], "PORTFOLIO_INCOMPLETE");
    assert_eq!(y.connection_row(member_id).await.unwrap().2, "ERROR");

    let account = picsou::ledger::accounts::find_by_external_id_and_member(
        &y.app.state.db,
        &format!("yomoni_life_{CONTRACT_ID}"),
        member_id,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(account.current_balance, Decimal::new(150, 0));
    assert_eq!(
        picsou::ledger::holdings::find_by_account(&y.app.state.db, account.id)
            .await
            .unwrap()
            .len(),
        2
    );

    // Refresh token was preserved, so a subsequent healthy sync recovers to CONNECTED.
    y.cognito.reset().await;
    y.api.reset().await;
    y.stub_refresh("refresh-1", "id-3").await;
    y.stub_portfolio("id-3", 200.0, 120.0, two_supports(120.0, 80.0))
        .await;
    let recovered = client.post("/api/yomoni/sync").send().await;
    assert_eq!(recovered.status, StatusCode::OK, "{}", recovered.text());
    assert_eq!(y.connection_row(member_id).await.unwrap().2, "CONNECTED");
}

#[tokio::test]
async fn revoked_or_unreadable_refresh_token_marks_reauth_required_and_skips_further_cognito_calls()
{
    let y = Yomoni::start().await;
    let (member_id, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );

    // Cognito revokes the refresh token -> 422 REAUTH_REQUIRED, status persisted.
    y.cognito.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "__type": "NotAuthorizedException"
        })))
        .mount(&y.cognito)
        .await;

    let res = client.post("/api/yomoni/sync").send().await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["code"], "REAUTH_REQUIRED");
    assert_eq!(
        y.connection_row(member_id).await.unwrap().2,
        "REAUTH_REQUIRED"
    );

    // Scheduled sync short-circuits when already REAUTH_REQUIRED without hitting Cognito again.
    let calls_before = y.cognito.received_requests().await.unwrap().len();
    let reported = yomoni::resync_reporting(&y.app.state, member_id).await;
    assert_eq!(reported.status, SyncStatus::NeedsReauth);
    assert_eq!(
        y.cognito.received_requests().await.unwrap().len(),
        calls_before
    );

    // Corrupted ciphertext in DB also transitions cleanly to REAUTH_REQUIRED (never 500).
    picsou::db::query(
        "UPDATE yomoni_connection SET status = 'CONNECTED', refresh_token = 'not-ciphertext' WHERE member_id = $1",
    )
    .bind(member_id)
    .execute(&y.app.state.db)
    .await
    .unwrap();
    let corrupt = client.post("/api/yomoni/sync").send().await;
    assert_eq!(corrupt.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(corrupt.json()["code"], "REAUTH_REQUIRED");
    assert_eq!(
        y.connection_row(member_id).await.unwrap().2,
        "REAUTH_REQUIRED"
    );
}

#[tokio::test]
async fn rotation_survives_an_incomplete_read_and_is_used_by_the_next_scheduled_run() {
    let y = Yomoni::start().await;
    let (member_id, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );
    let initial = client.get("/api/yomoni/status").send().await.json();
    let original = y.connection_row(member_id).await.unwrap();

    y.cognito.reset().await;
    y.api.reset().await;
    y.app.clock.advance(Duration::from_secs(60));
    y.stub_grant(
        "refresh-1",
        json!({"IdToken":"id-2", "RefreshToken":"refresh-2"}),
    )
    .await;
    y.stub_portfolio("id-2", 240.0, 120.0, json!([])).await;
    let failed = client.post("/api/yomoni/sync").send().await;
    assert_eq!(failed.json()["code"], "PORTFOLIO_INCOMPLETE");
    let after = client.get("/api/yomoni/status").send().await.json();
    assert_eq!(after["status"], "ERROR");
    assert_eq!(after["lastSyncedAt"], initial["lastSyncedAt"]);
    assert!(!after.to_string().contains("refresh-2"));
    let (encrypted, revision, _) = y.connection_row(member_id).await.unwrap();
    assert_eq!(y.app.state.crypto.decrypt(&encrypted).unwrap(), "refresh-2");
    assert_ne!(revision, original.1);
    assert_eq!(y.cognito.received_requests().await.unwrap().len(), 1);

    y.cognito.reset().await;
    y.api.reset().await;
    y.app.clock.advance(Duration::from_secs(24 * 60 * 60));
    y.stub_grant("refresh-2", json!({"IdToken":"id-3", "RefreshToken":"  "}))
        .await;
    y.stub_portfolio("id-3", 240.0, 180.0, two_supports(150.0, 90.0))
        .await;
    assert_eq!(
        yomoni::resync_reporting(&y.app.state, member_id)
            .await
            .status,
        SyncStatus::Synced
    );
    assert_eq!(y.cognito.received_requests().await.unwrap().len(), 1);
    let (stored, _, status) = y.connection_row(member_id).await.unwrap();
    assert_eq!(status, "CONNECTED");
    assert_eq!(y.app.state.crypto.decrypt(&stored).unwrap(), "refresh-2");
}

#[tokio::test]
async fn snapshot_write_failure_rolls_back_the_import_and_can_be_retried() {
    check_failed_write(false).await;
}

#[tokio::test]
async fn rotation_survives_a_rolled_back_import() {
    check_failed_write(true).await;
}

async fn check_failed_write(rotate: bool) {
    let y = Yomoni::start().await;
    let (member_id, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );
    let initial = y.connection_row(member_id).await.unwrap();
    let db = &y.app.state.db;
    let account_id: i64 = picsou::db::query_scalar("SELECT id FROM account WHERE member_id = $1")
        .bind(member_id)
        .fetch_one(db)
        .await
        .unwrap();
    // Reject the final write after the account and holdings have been staged.
    let drop_trigger = if db.is_sqlite() {
        picsou::db::query("CREATE TRIGGER reject_snapshot BEFORE INSERT ON balance_snapshot BEGIN SELECT RAISE(ABORT, 'snapshot rejected'); END")
            .execute(db).await.unwrap();
        "DROP TRIGGER reject_snapshot"
    } else {
        picsou::db::query("CREATE FUNCTION fail_snapshot() RETURNS trigger AS $$ BEGIN RAISE EXCEPTION 'snapshot rejected'; END; $$ LANGUAGE plpgsql")
            .execute(db).await.unwrap();
        picsou::db::query("CREATE TRIGGER reject_snapshot BEFORE INSERT ON balance_snapshot FOR EACH ROW EXECUTE FUNCTION fail_snapshot()")
            .execute(db).await.unwrap();
        "DROP TRIGGER reject_snapshot ON balance_snapshot"
    };
    if rotate {
        y.stub_grant(
            "refresh-1",
            json!({"IdToken":"id-2", "RefreshToken":"refresh-2"}),
        )
        .await;
    } else {
        y.stub_refresh("refresh-1", "id-2").await;
    }
    y.stub_portfolio("id-2", 240.0, 180.0, two_supports(150.0, 90.0))
        .await;
    assert_eq!(
        client.post("/api/yomoni/sync").send().await.status,
        StatusCode::INTERNAL_SERVER_ERROR
    );
    let stored = y.connection_row(member_id).await.unwrap();
    if rotate {
        assert_eq!(stored.2, "ERROR");
        assert_ne!(stored.1, initial.1);
        assert_eq!(y.app.state.crypto.decrypt(&stored.0).unwrap(), "refresh-2");
        y.cognito.reset().await;
        y.stub_refresh("refresh-2", "id-2").await;
    } else {
        assert_eq!(stored, (initial.0, initial.1, "ERROR".to_owned()));
    }
    let account_balance: Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
            .bind(account_id)
            .fetch_one(db)
            .await
            .unwrap();
    let snapshot_balance: Decimal =
        picsou::db::query_scalar("SELECT balance FROM balance_snapshot WHERE account_id = $1")
            .bind(account_id)
            .fetch_one(db)
            .await
            .unwrap();
    let holding = picsou::ledger::holdings::find_by_account_and_ticker(db, account_id, ISIN_A)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(account_balance, Decimal::new(150, 0));
    assert_eq!(snapshot_balance, account_balance);
    assert_eq!(holding.provider_value_eur, Some(Decimal::new(100, 0)));
    picsou::db::query(drop_trigger).execute(db).await.unwrap();
    assert_eq!(
        client.post("/api/yomoni/sync").send().await.status,
        StatusCode::OK
    );
    assert_eq!(y.connection_row(member_id).await.unwrap().2, "CONNECTED");
    let new_balance: Decimal =
        picsou::db::query_scalar("SELECT balance FROM balance_snapshot WHERE account_id = $1")
            .bind(account_id)
            .fetch_one(db)
            .await
            .unwrap();
    assert_eq!(new_balance, Decimal::new(240, 0));
}

#[tokio::test]
async fn last_account_deletion_removes_connection_and_soft_deleted_contract_is_not_resurrected() {
    let y = Yomoni::start().await;
    let (member_id, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );

    let account = picsou::ledger::accounts::find_by_external_id_and_member(
        &y.app.state.db,
        &format!("yomoni_life_{CONTRACT_ID}"),
        member_id,
    )
    .await
    .unwrap()
    .unwrap();

    let impact = client
        .get(&format!("/api/accounts/{}/deletion-impact", account.id))
        .send()
        .await;
    assert_eq!(impact.status, StatusCode::OK);
    assert_eq!(
        impact.json(),
        json!({ "removesConnection": true, "connectionLabel": "Yomoni" })
    );

    let deleted = client
        .delete(&format!("/api/accounts/{}", account.id))
        .send()
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    assert!(y.connection_row(member_id).await.is_none());

    // Reconnecting must not resurrect the soft-deleted account.
    let reconnect = connect(&client, "alice@example.com", "pw").await;
    assert_eq!(reconnect.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reconnect.json()["code"], "NO_IMPORTABLE_CONTRACT");
    assert!(y.connection_row(member_id).await.is_none());
    assert!(
        picsou::ledger::accounts::find_all_by_member(&y.app.state.db, member_id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn disconnect_member_isolation_rate_limit_and_mcp_sync_status() {
    let y = Yomoni::start().await;
    let (alice_id, alice) = y.member("alice").await;
    let (_bob_id, bob) = y.member("bob").await;

    y.stub_login("id-1", "refresh-secret-value").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&alice, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );

    // Member isolation: Bob sees disconnected and cannot delete Alice's connection.
    assert_eq!(
        bob.get("/api/yomoni/status").send().await.json()["connected"],
        false
    );
    assert_eq!(
        bob.delete("/api/yomoni/connection").send().await.status,
        StatusCode::NO_CONTENT
    );
    assert!(y.connection_row(alice_id).await.is_some());

    // MCP sync status includes Yomoni and never leaks the refresh token.
    let mcp_summary = sync_status::describe(&y.app.state, alice_id).await;
    assert!(mcp_summary.contains("yomoni: CONNECTED"), "{mcp_summary}");
    assert!(!mcp_summary.contains("refresh-secret-value"));

    // Rate limit (6/min) blocks the 7th connect/sync call while allowing status/disconnect.
    y.pass_rate_limit();
    y.stub_refresh("refresh-secret-value", "id-1").await;
    for _ in 0..6 {
        assert_eq!(
            alice.post("/api/yomoni/sync").send().await.status,
            StatusCode::OK
        );
    }
    assert_eq!(
        alice.post("/api/yomoni/sync").send().await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        alice.get("/api/yomoni/status").send().await.status,
        StatusCode::OK
    );

    // Disconnect deletes connection and keeps imported account.
    assert_eq!(
        alice.delete("/api/yomoni/connection").send().await.status,
        StatusCode::NO_CONTENT
    );
    assert!(y.connection_row(alice_id).await.is_none());
    assert_eq!(
        picsou::ledger::accounts::find_all_by_member(&y.app.state.db, alice_id)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn database_stays_writable_while_yomoni_http_calls_are_in_flight() {
    let cognito = MockServer::start().await;
    let api = MockServer::start().await;
    let (slow_cognito, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!({
        "AuthenticationResult": { "IdToken": "id-slow", "RefreshToken": "refresh-slow" }
    })));
    Mock::given(method("POST"))
        .respond_with(slow_cognito)
        .mount(&cognito)
        .await;
    let app = TestApp::builder()
        .env("YOMONI_COGNITO_URL", cognito.uri())
        .env("YOMONI_API_URL", api.uri())
        .with_admin()
        .spawn()
        .await;
    let y = Yomoni { app, cognito, api };
    let (_, client) = y.member("alice").await;
    y.stub_portfolio("id-slow", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;

    let res = stays_writable_while(
        &y.app.state.db,
        &asked,
        connect(&client, "alice@example.com", "pw"),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
}

#[tokio::test]
async fn resync_overtaken_by_disconnect_does_not_resurrect_connection_or_write_accounts() {
    let (y, gate) = Yomoni::gated().await;
    let (member_id, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );

    // Pause the refresh call in flight so disconnect finishes before resync tries to commit.
    y.cognito.reset().await;
    y.api.reset().await;
    let slow_refresh = ResponseTemplate::new(200).set_body_json(json!({
        "AuthenticationResult": { "IdToken": "id-2" }
    }));
    Mock::given(method("POST"))
        .respond_with(slow_refresh)
        .mount(&y.cognito)
        .await;
    y.stub_portfolio("id-2", 999.0, 120.0, two_supports(500.0, 499.0))
        .await;

    let sync_fut = client.post("/api/yomoni/sync").send();
    let disconnect_meanwhile = async {
        assert_eq!(
            client.delete("/api/yomoni/connection").send().await.status,
            StatusCode::NO_CONTENT
        );
    };
    let (sync_res, ()) = gate.during(sync_fut, disconnect_meanwhile).await;
    assert_eq!(sync_res.status, StatusCode::CONFLICT, "{}", sync_res.text());
    assert!(y.connection_row(member_id).await.is_none());

    let account = picsou::ledger::accounts::find_by_external_id_and_member(
        &y.app.state.db,
        &format!("yomoni_life_{CONTRACT_ID}"),
        member_id,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(account.current_balance, Decimal::new(150, 0));
}

#[tokio::test]
async fn overlapping_resync_cannot_clobber_newer_resync_status_or_token() {
    let (y, gate) = Yomoni::gated().await;
    let (member_id, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );

    // Sync B starts first and hits a slow Cognito failure (NotAuthorizedException); while it is
    // still in flight, Sync A runs and succeeds (rotating revision and balance). Sync B must NOT
    // clobber Sync A's CONNECTED status back to REAUTH_REQUIRED.
    y.cognito.reset().await;
    y.api.reset().await;
    let slow_fail = ResponseTemplate::new(400).set_body_json(json!({
        "__type": "NotAuthorizedException"
    }));
    Mock::given(method("POST"))
        .and(body_partial_json(
            json!({ "AuthFlow": "REFRESH_TOKEN_AUTH" }),
        ))
        .respond_with(slow_fail)
        .up_to_n_times(1)
        .mount(&y.cognito)
        .await;
    Mock::given(method("POST"))
        .and(body_partial_json(
            json!({ "AuthFlow": "REFRESH_TOKEN_AUTH" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "AuthenticationResult": { "IdToken": "id-2", "RefreshToken": "refresh-2" }
        })))
        .mount(&y.cognito)
        .await;
    y.stub_portfolio("id-2", 210.0, 120.0, two_supports(110.0, 100.0))
        .await;

    let slow_sync_fut = client.post("/api/yomoni/sync").send();
    let fast_sync_meanwhile = async {
        let fast = client.post("/api/yomoni/sync").send().await;
        assert_eq!(fast.status, StatusCode::OK, "{}", fast.text());
    };
    let (slow_res, ()) = gate.during(slow_sync_fut, fast_sync_meanwhile).await;
    assert_eq!(slow_res.status, StatusCode::CONFLICT);

    let (stored_token, _, status) = y.connection_row(member_id).await.expect("connection");
    assert_eq!(status, "CONNECTED");
    assert_eq!(
        y.app.state.crypto.decrypt(&stored_token).unwrap(),
        "refresh-2"
    );
}

#[tokio::test]
async fn disconnect_cancels_the_first_sign_in() {
    let (y, gate) = Yomoni::gated().await;
    let (member_id, client) = y.member("alice").await;
    let slow = ResponseTemplate::new(200).set_body_json(json!({
        "AuthenticationResult": {"IdToken": "id-1", "RefreshToken": "refresh-1"}
    }));
    Mock::given(method("POST"))
        .respond_with(slow)
        .mount(&y.cognito)
        .await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    let cancel = async {
        assert_eq!(
            client.delete("/api/yomoni/connection").send().await.status,
            StatusCode::NO_CONTENT
        );
    };
    let (response, ()) = gate
        .during(connect(&client, "alice@example.com", "pw"), cancel)
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    assert!(y.connection_row(member_id).await.is_none());
    let count: i64 = picsou::db::query_scalar("SELECT COUNT(*) FROM account WHERE member_id = $1")
        .bind(member_id)
        .fetch_one(&y.app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn terminal_refresh_failure_invalidates_an_inflight_success() {
    let (y, gate) = Yomoni::gated().await;
    let (member_id, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );
    y.cognito.reset().await;
    let slow = ResponseTemplate::new(200).set_body_json(json!({
        "AuthenticationResult": {"IdToken": "id-2"}
    }));
    Mock::given(method("POST"))
        .respond_with(slow)
        .up_to_n_times(1)
        .mount(&y.cognito)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "__type": "NotAuthorizedException"
        })))
        .mount(&y.cognito)
        .await;
    y.stub_portfolio("id-2", 220.0, 120.0, two_supports(120.0, 100.0))
        .await;
    let revoked = async {
        assert_eq!(
            client.post("/api/yomoni/sync").send().await.status,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    };
    let (response, ()) = gate
        .during(client.post("/api/yomoni/sync").send(), revoked)
        .await;
    assert_eq!(response.status, StatusCode::CONFLICT);
    assert_eq!(
        y.connection_row(member_id).await.unwrap().2,
        "REAUTH_REQUIRED"
    );
}

#[tokio::test]
async fn a_contract_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let y = Yomoni::start().await;
    let (_, client) = y.member("alice").await;
    y.stub_login("id-1", "refresh-1").await;
    y.stub_portfolio("id-1", 150.0, 120.0, two_supports(100.0, 50.0))
        .await;
    assert_eq!(
        connect(&client, "alice@example.com", "pw").await.status,
        StatusCode::OK
    );
    let external_id = format!("yomoni_life_{CONTRACT_ID}");
    keep_by_hand(&y.app, &client, &external_id).await;
    y.stub_refresh("refresh-1", "id-1").await;

    let synced = client.post("/api/yomoni/sync").send().await;

    assert_eq!(synced.status, StatusCode::OK, "{}", synced.text());
    assert_left_alone(&y.app, &external_id).await;

    // The only contract is one kept by hand: signing in again still connects.
    let again = connect(&client, "alice@example.com", "pw").await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.text());
    assert_left_alone(&y.app, &external_id).await;
}
