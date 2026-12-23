//! CmesController and CmesSyncService over HTTP, the sidecar stubbed.

use chrono::{DateTime, NaiveDate, Utc};
use picsou::ledger::sidecar::SidecarBank;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, assert_left_alone, check_kept_by_hand, count, d, keep_by_hand,
    member, n, seed_relabelled, session_of, settle,
};

const URL: &str = "CMES_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Cmes;

fn plan(id: &str, legacy: &[&str], balance: &str) -> Value {
    named_plan(id, legacy, "PEE", balance)
}

fn named_plan(id: &str, legacy: &[&str], name: &str, balance: &str) -> Value {
    json!({
        "externalId": id, "legacyExternalIds": legacy, "name": name, "employer": "ACME",
        "balanceEur": n(balance), "snapshotComplete": true,
        "positions": [{ "fundCode": "F1", "label": "Fonds", "quantity": n("10"), "unitValue": n("10"),
                        "valueEur": n(balance), "pnlEur": n("0") }]
    })
}

async fn login(
    sidecar: &MockServer,
    app: &picsou::testing::TestApp,
    client: &picsou::testing::Client,
) {
    answer(
        sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "sms" }),
    )
    .await;
    answer(sidecar, "/complete", json!({ "sessionState": "state-1" })).await;
    let initiated = client
        .post("/api/cmes/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret" }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());
    let completed = client
        .post("/api/cmes/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "1234" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    settle(app).await;
}

#[tokio::test]
async fn a_completed_login_stores_the_credentials_encrypted_and_imports_the_plans() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/positions", json!([plan("pee-1", &[], "100")])).await;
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
    assert_eq!(parsed, json!({ "login": "jdoe", "password": "secret" }));
    assert_eq!(
        client.get("/api/cmes/status").send().await.json()["syncStatus"],
        "SUCCESS"
    );
    let ticker: String = picsou::db::query_scalar("SELECT ticker FROM account_holding")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(ticker, "CMES-F1");
}

#[tokio::test]
async fn completing_an_unknown_or_foreign_attempt_is_refused() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let (other, _) = member(&app, "bob").await;
    client
        .post("/api/cmes/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret" }))
        .send()
        .await;

    let foreign = other
        .post("/api/cmes/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "1234" }))
        .send()
        .await;
    let unknown = client
        .post("/api/cmes/auth/complete")
        .json(&json!({ "processId": "nope", "code": "1234" }))
        .send()
        .await;

    for response in [foreign, unknown] {
        assert_eq!(response.status, 422);
        assert_eq!(response.json()["code"], "AUTH_ATTEMPT_EXPIRED");
        assert_eq!(
            response.json()["detail"],
            "CMES authentication attempt expired"
        );
    }
}

#[tokio::test]
async fn a_disconnect_during_the_login_voids_the_pending_attempt() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true }),
    )
    .await;
    answer(&sidecar, "/complete", json!({ "sessionState": "s" })).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    client
        .post("/api/cmes/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret" }))
        .send()
        .await;

    client.delete("/api/cmes/session").send().await;
    let response = client
        .post("/api/cmes/auth/complete")
        .json(&json!({ "processId": "p-1", "code": "1234" }))
        .send()
        .await;

    assert_eq!(response.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn an_expired_session_is_renewed_unattended_with_the_stored_login() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .and(body_partial_json(json!({ "sessionState": "state-1" })))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .and(body_partial_json(json!({ "sessionState": "state-2" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([plan("pee-1", &[], "100")])))
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_partial_json(
            json!({ "unattended": true, "login": "jdoe", "sessionState": "state-1" }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "mfaRequired": false, "sessionState": "state-2" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    login(&sidecar, &app, &client).await;

    assert_eq!(
        client.get("/api/cmes/status").send().await.json()["syncStatus"],
        "SUCCESS"
    );
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "state-2"
    );
}

#[tokio::test]
async fn a_renewal_that_wants_a_new_second_factor_ends_the_session() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_partial_json(json!({ "unattended": true })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "mfaRequired": true, "processId": "p-2" })),
        )
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    login(&sidecar, &app, &client).await;

    let status = client.get("/api/cmes/status").send().await.json();
    assert_eq!(status["isActive"], false);
    assert_eq!(status["lastSyncError"], "SESSION_EXPIRED");
}

#[tokio::test]
async fn rejected_stored_credentials_are_forgotten() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "INVALID_CREDENTIALS" })),
        )
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    login(&sidecar, &app, &client).await;

    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert!(session.encrypted_credentials.is_none());
    assert!(!session.active);
}

#[tokio::test]
async fn a_renamed_plan_inherits_its_account_and_an_unlisted_one_closes_at_zero() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("pee-new", &["pee-old"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    for (id, name) in [("cmes_pee-old", "PEE — ACME"), ("cmes_gone", "PERCO")] {
        picsou::db::query(
            "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
             is_manual, color) VALUES ($1, $2, 'EMPLOYEE_SAVINGS', 'Crédit Mutuel Épargne Salariale', 'EUR', 50, $3, \
             false, '#000')",
        )
        .bind(member_id)
        .bind(name)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    login(&sidecar, &app, &client).await;

    let rows: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT external_account_id, current_balance FROM account ORDER BY id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            ("cmes_pee-new".into(), d("100")),
            ("cmes_gone".into(), d("0"))
        ]
    );
    assert_eq!(count(&app, "SELECT count(*) FROM account_holding").await, 1);
}

async fn insert_account(
    app: &picsou::testing::TestApp,
    member_id: i64,
    id: &str,
    name: &str,
    deleted: bool,
) {
    picsou::db::query(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         is_manual, color) VALUES ($1, $2, 'EMPLOYEE_SAVINGS', 'Crédit Mutuel Épargne Salariale', \
         'EUR', 50, $3, false, '#000')",
    )
    .bind(member_id)
    .bind(name)
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();
    if deleted {
        picsou::db::query(
            "UPDATE account SET deleted_at = CURRENT_TIMESTAMP WHERE external_account_id = $1",
        )
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn an_account_whose_id_carries_the_saver_number_moves_to_the_id_without_it() {
    // The site no longer shows the saver number earlier builds put in the id, and the
    // employer in the name now comes from another page: the id alone is enough.
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("cmes_pee-0123456789abcdef", &["cmes_PEE"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(
        &app,
        member_id,
        "cmes_12345_pee-0123456789abcdef",
        "PEE — ACME SA",
        false,
    )
    .await;
    let original_id: i64 = picsou::db::query_scalar(
        "SELECT id FROM account WHERE external_account_id = 'cmes_12345_pee-0123456789abcdef'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    login(&sidecar, &app, &client).await;

    // The same row, so its history stays with it.
    let rows: Vec<(i64, String, Decimal)> = picsou::db::query_as(
        "SELECT id, external_account_id, current_balance FROM account ORDER BY id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(original_id, "cmes_pee-0123456789abcdef".into(), d("100"))]
    );
}

#[tokio::test]
async fn a_plan_deleted_under_a_numbered_legacy_id_is_not_imported_again() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("cmes_pee-0123456789abcdef", &["cmes_PEE"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(&app, member_id, "cmes_12345_PEE", "PEE — ACME", true).await;

    login(&sidecar, &app, &client).await;

    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account WHERE deleted_at IS NULL"
        )
        .await,
        0
    );
}

#[tokio::test]
async fn a_plan_deleted_under_its_numbered_id_stays_deleted_whatever_its_name() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("cmes_pee-0123456789abcdef", &["cmes_PEE"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(
        &app,
        member_id,
        "cmes_12345_pee-0123456789abcdef",
        "PEE — ACME SA",
        true,
    )
    .await;

    login(&sidecar, &app, &client).await;

    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account WHERE deleted_at IS NULL"
        )
        .await,
        0
    );
}

#[tokio::test]
async fn a_legacy_id_under_another_label_is_not_inherited() {
    // `cmes_<n>_PEE` may have been another plan of the family: it needs the label.
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("cmes_pee-0123456789abcdef", &["cmes_PEE"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(&app, member_id, "cmes_12345_PEE", "PEI — ACME", false).await;

    login(&sidecar, &app, &client).await;

    let rows: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT external_account_id, current_balance FROM account ORDER BY id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            ("cmes_12345_PEE".into(), d("0")),
            ("cmes_pee-0123456789abcdef".into(), d("100"))
        ]
    );
}

async fn balances(app: &picsou::testing::TestApp) -> Vec<(String, Decimal)> {
    picsou::db::query_as(
        "SELECT external_account_id, current_balance FROM account WHERE deleted_at IS NULL \
         ORDER BY id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn sync_one_plan(legacy: &[&str], accounts: &[(&str, &str, bool)]) -> Vec<(String, Decimal)> {
    sync_plans(
        json!([plan("cmes_pee-0123456789abcdef", legacy, "100")]),
        accounts,
    )
    .await
}

async fn sync_plans(plans: Value, accounts: &[(&str, &str, bool)]) -> Vec<(String, Decimal)> {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/positions", plans).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    for (id, name, deleted) in accounts {
        insert_account(&app, member_id, id, name, *deleted).await;
    }
    login(&sidecar, &app, &client).await;
    balances(&app).await
}

#[tokio::test]
async fn a_legacy_id_under_another_employer_wording_is_inherited() {
    // The employer now comes from the dashboard title, worded otherwise than the old header.
    let rows = sync_one_plan(&["cmes_PEE"], &[("cmes_12345_PEE", "PEE — ACME SA", false)]).await;
    assert_eq!(rows, vec![("cmes_pee-0123456789abcdef".into(), d("100"))]);
}

#[tokio::test]
async fn a_legacy_id_cut_at_100_characters_is_inherited() {
    // Both sides cut at 100 characters, the stored id with the number in it.
    let legacy: String = format!("cmes_PEE-{}", "a".repeat(95))
        .chars()
        .take(100)
        .collect();
    let stored: String = format!("cmes_12345_PEE-{}", "a".repeat(95))
        .chars()
        .take(100)
        .collect();
    let rows = sync_one_plan(&[&legacy], &[(&stored, "PEE — ACME", false)]).await;
    assert_eq!(rows, vec![("cmes_pee-0123456789abcdef".into(), d("100"))]);
}

#[tokio::test]
async fn a_deletion_under_another_saver_number_does_not_freeze_a_live_plan() {
    let rows = sync_one_plan(
        &["cmes_PEE"],
        &[
            ("cmes_111_pee-0123456789abcdef", "PEE — ACME", true),
            ("cmes_222_pee-0123456789abcdef", "PEE — ACME", false),
        ],
    )
    .await;
    assert_eq!(rows, vec![("cmes_pee-0123456789abcdef".into(), d("100"))]);
}

#[tokio::test]
async fn a_deletion_under_the_numbered_id_wins_over_a_live_legacy_account() {
    let rows = sync_one_plan(
        &["cmes_PEE"],
        &[
            ("cmes_12345_pee-0123456789abcdef", "PEE — ACME", true),
            ("cmes_12345_PEE", "PEE — ACME", false),
        ],
    )
    .await;
    // Nothing is imported again, and the legacy account closes at zero.
    assert_eq!(rows, vec![("cmes_12345_PEE".into(), d("0"))]);
}

#[tokio::test]
async fn a_saver_number_holding_an_underscore_is_taken_out_whole() {
    let rows = sync_one_plan(
        &["cmes_PEE"],
        &[("cmes_12345_01_pee-0123456789abcdef", "PEE — ACME", false)],
    )
    .await;
    assert_eq!(rows, vec![("cmes_pee-0123456789abcdef".into(), d("100"))]);
}

async fn insert_account_with_state(
    app: &picsou::testing::TestApp,
    member_id: i64,
    id: &str,
    name: &str,
    balance: &str,
    last_synced_at: Option<DateTime<Utc>>,
    deleted: bool,
) -> i64 {
    let account_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, \
         last_synced_at, is_manual, color) VALUES ($1, $2, 'EMPLOYEE_SAVINGS', 'Crédit Mutuel Épargne Salariale', \
         'EUR', $3, $4, $5, false, '#000') RETURNING id",
    )
    .bind(member_id)
    .bind(name)
    .bind(d(balance))
    .bind(id)
    .bind(last_synced_at)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    if deleted {
        picsou::db::query("UPDATE account SET deleted_at = CURRENT_TIMESTAMP WHERE id = $1")
            .bind(account_id)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    account_id
}

#[tokio::test]
async fn a_numbered_active_account_beats_an_older_zeroed_legacy_account_with_the_same_sync_time() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("cmes_pee-0123456789abcdef", &["cmes_PEE"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let synced_at = DateTime::parse_from_rfc3339("2026-01-14T08:00:00Z")
        .unwrap()
        .to_utc();
    let legacy_id = insert_account_with_state(
        &app,
        member_id,
        "cmes_12345_PEE",
        "PEE — ACME",
        "0",
        Some(synced_at),
        false,
    )
    .await;
    let active_id = insert_account_with_state(
        &app,
        member_id,
        "cmes_12345_pee-0123456789abcdef",
        "PEE — ACME",
        "50",
        Some(synced_at),
        false,
    )
    .await;
    assert!(legacy_id < active_id);
    let history_date = NaiveDate::from_ymd_opt(2026, 1, 14).unwrap();
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ($1, $2, $3, $3, $4, 'DERIVED')",
    )
    .bind(active_id)
    .bind(history_date)
    .bind(d("50"))
    .bind(synced_at)
    .execute(&app.state.db)
    .await
    .unwrap();

    login(&sidecar, &app, &client).await;

    let rows: Vec<(i64, String, Decimal)> = picsou::db::query_as(
        "SELECT id, external_account_id, current_balance FROM account WHERE deleted_at IS NULL \
         ORDER BY id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (legacy_id, "cmes_12345_PEE".into(), d("0")),
            (active_id, "cmes_pee-0123456789abcdef".into(), d("100")),
        ]
    );
    let snapshots: Vec<(NaiveDate, Decimal)> = picsou::db::query_as(
        "SELECT date, balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(active_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![(history_date, d("50")), (app.state.clock.today(), d("100")),]
    );
}

#[tokio::test]
async fn a_numbered_account_beats_a_more_recently_synced_legacy_account() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("cmes_pee-0123456789abcdef", &["cmes_PEE"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let earlier = DateTime::parse_from_rfc3339("2026-01-13T08:00:00Z")
        .unwrap()
        .to_utc();
    let later = DateTime::parse_from_rfc3339("2026-01-14T08:00:00Z")
        .unwrap()
        .to_utc();
    let legacy_id = insert_account_with_state(
        &app,
        member_id,
        "cmes_12345_PEE",
        "PEE — ACME",
        "50",
        Some(later),
        false,
    )
    .await;
    let numbered_id = insert_account_with_state(
        &app,
        member_id,
        "cmes_12345_pee-0123456789abcdef",
        "PEE — ACME",
        "50",
        Some(earlier),
        false,
    )
    .await;

    login(&sidecar, &app, &client).await;

    let rows: Vec<(i64, String, Decimal)> = picsou::db::query_as(
        "SELECT id, external_account_id, current_balance FROM account WHERE deleted_at IS NULL \
         ORDER BY id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (legacy_id, "cmes_12345_PEE".into(), d("0")),
            (numbered_id, "cmes_pee-0123456789abcdef".into(), d("100")),
        ]
    );
}

#[tokio::test]
async fn between_two_legacy_accounts_with_the_same_sync_time_the_open_one_wins() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("cmes_pee-0123456789abcdef", &["cmes_PEE"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let synced_at = DateTime::parse_from_rfc3339("2026-01-14T08:00:00Z")
        .unwrap()
        .to_utc();
    let closed_id = insert_account_with_state(
        &app,
        member_id,
        "cmes_111_PEE",
        "PEE — ACME",
        "0",
        Some(synced_at),
        false,
    )
    .await;
    let open_id = insert_account_with_state(
        &app,
        member_id,
        "cmes_222_PEE",
        "PEE — ACME",
        "50",
        Some(synced_at),
        false,
    )
    .await;

    login(&sidecar, &app, &client).await;

    let rows: Vec<(i64, String, Decimal)> = picsou::db::query_as(
        "SELECT id, external_account_id, current_balance FROM account WHERE deleted_at IS NULL \
         ORDER BY id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (closed_id, "cmes_111_PEE".into(), d("0")),
            (open_id, "cmes_pee-0123456789abcdef".into(), d("100")),
        ]
    );
}

#[tokio::test]
async fn an_earlier_account_a_plan_does_not_use_closes_at_zero() {
    // The plan already has its account under the new id: the numbered one is stale.
    let rows = sync_one_plan(
        &["cmes_PEE"],
        &[
            ("cmes_pee-0123456789abcdef", "PEE — ACME", false),
            ("cmes_12345_pee-0123456789abcdef", "PEE — ACME", false),
        ],
    )
    .await;
    assert_eq!(
        rows,
        vec![
            ("cmes_pee-0123456789abcdef".into(), d("100")),
            ("cmes_12345_pee-0123456789abcdef".into(), d("0"))
        ]
    );
}

#[tokio::test]
async fn a_label_holding_the_separator_tells_its_plan_apart() {
    // Two plans of the family whose labels hold " — ": only "PEE — X" carries the old name.
    let rows = sync_plans(
        json!([
            named_plan(
                "cmes_pee-x-0000000000000001",
                &["cmes_PEE"],
                "PEE — X",
                "100"
            ),
            named_plan(
                "cmes_pee-y-0000000000000002",
                &["cmes_PEE"],
                "PEE — Y",
                "200"
            ),
        ]),
        &[("cmes_12345_PEE", "PEE — X — ACME", false)],
    )
    .await;
    assert_eq!(
        rows,
        vec![
            ("cmes_pee-x-0000000000000001".into(), d("100")),
            ("cmes_pee-y-0000000000000002".into(), d("200"))
        ]
    );
}

#[tokio::test]
async fn an_earlier_account_goes_to_the_plan_named_like_it_over_a_shorter_label() {
    // "PEE — X — ACME" carries both "PEE" and "PEE — X": it is the latter's.
    let rows = sync_plans(
        json!([
            named_plan("cmes_pee-0000000000000001", &["cmes_PEE"], "PEE", "100"),
            named_plan(
                "cmes_pee-x-0000000000000002",
                &["cmes_PEE"],
                "PEE — X",
                "200"
            ),
        ]),
        &[("cmes_12345_PEE", "PEE — X — ACME", false)],
    )
    .await;
    assert_eq!(
        rows,
        vec![
            ("cmes_pee-x-0000000000000002".into(), d("200")),
            ("cmes_pee-0000000000000001".into(), d("100"))
        ]
    );
}

#[tokio::test]
async fn a_deletion_belongs_to_the_plan_named_like_it_over_a_shorter_label() {
    let rows = sync_plans(
        json!([
            named_plan("cmes_pee-0000000000000001", &["cmes_PEE"], "PEE", "100"),
            named_plan(
                "cmes_pee-x-0000000000000002",
                &["cmes_PEE"],
                "PEE — X",
                "200"
            ),
        ]),
        &[("cmes_12345_PEE", "PEE — X — ACME", true)],
    )
    .await;
    assert_eq!(rows, vec![("cmes_pee-0000000000000001".into(), d("100"))]);
}

#[tokio::test]
async fn a_name_cut_at_100_characters_still_carries_its_label() {
    let label = "P".repeat(98);
    // "<label> — ACME" cut at 100 UTF-16 units keeps "<label> —".
    let stored_name = format!("{label} —");
    let rows = sync_plans(
        json!([named_plan(
            "cmes_p-0123456789abcdef",
            &["cmes_PEE"],
            &label,
            "100"
        )]),
        &[("cmes_12345_PEE", &stored_name, false)],
    )
    .await;
    assert_eq!(rows, vec![("cmes_p-0123456789abcdef".into(), d("100"))]);
}

#[tokio::test]
async fn a_deletion_counts_whatever_the_provider_of_the_deleted_account() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("cmes_pee-0123456789abcdef", &["cmes_PEE"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(
        &app,
        member_id,
        "cmes_12345_pee-0123456789abcdef",
        "PEE — ACME",
        true,
    )
    .await;
    picsou::db::query("UPDATE account SET provider = 'Crédit Mutuel' WHERE member_id = $1")
        .bind(member_id)
        .execute(&app.state.db)
        .await
        .unwrap();

    login(&sidecar, &app, &client).await;

    assert!(balances(&app).await.is_empty());
}

#[tokio::test]
async fn validation_and_separate_budgets() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let bad = client
        .post("/api/cmes/auth/complete")
        .json(&json!({ "processId": "p", "code": "12" }))
        .send()
        .await;
    assert_eq!(bad.json()["errors"]["code"], r#"must match "\d{4,8}""#);
    for _ in 0..10 {
        client
            .post("/api/cmes/auth/complete")
            .json(&json!({ "processId": "p" }))
            .send()
            .await;
    }
    let limited = client
        .post("/api/cmes/auth/complete")
        .json(&json!({ "processId": "p" }))
        .send()
        .await;
    assert_eq!(limited.status, 429);
    let initiate = client
        .post("/api/cmes/auth/initiate")
        .json(&json!({ "login": "a", "password": "b" }))
        .send()
        .await;
    assert_eq!(initiate.status, 422, "the login budget is separate");
}

#[tokio::test]
async fn a_fund_line_with_an_isin_stores_it_upper_cased() {
    let sidecar = MockServer::start().await;
    let mut body = plan("pee-1", &[], "100");
    body["positions"][0]["isin"] = json!("fr0010135103");
    answer(&sidecar, "/positions", json!([body])).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    login(&sidecar, &app, &client).await;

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
    answer(&sidecar, "/positions", json!([plan("pee-1", &[], "100")])).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    login(&sidecar, &app, &client).await;

    let held: (String, Option<String>) =
        picsou::db::query_as("SELECT ticker, isin FROM account_holding")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(held, ("CMES-F1".into(), None));
}

#[tokio::test]
async fn a_relabelled_account_is_inherited_or_closed_like_any_other() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("pee-new", &["pee-old"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    for (id, name, kind, manual) in [
        ("cmes_gone", "PERCO", "EMPLOYEE_SAVINGS", false),
        ("cmes_kept_by_hand", "Prêt", "PEER_LOAN", true),
        ("cmes_pee-old", "PEE — ACME", "EMPLOYEE_SAVINGS", false),
    ] {
        seed_relabelled(&app, member_id, id, name, kind, manual).await;
    }

    login(&sidecar, &app, &client).await;

    assert_eq!(
        balances(&app).await,
        vec![
            ("cmes_gone".into(), d("0")),
            ("cmes_kept_by_hand".into(), d("50")),
            ("cmes_pee-new".into(), d("100")),
        ]
    );
}

const CIC: &str = "CIC";

/// A sidecar route that only answers a body naming CIC Épargne Salariale, and must be called once.
async fn answer_cic(sidecar: &MockServer, route: &str, also: Value, body: Value) {
    Mock::given(method("POST"))
        .and(path(route))
        .and(body_partial_json(json!({ "bank": CIC })))
        .and(body_partial_json(also))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .expect(1)
        .mount(sidecar)
        .await;
}

async fn stored_credentials(app: &picsou::testing::TestApp, member_id: i64) -> Value {
    let session = session_of(app, BANK, member_id).await.expect("session");
    let plain = app
        .state
        .crypto
        .decrypt(&session.encrypted_credentials.expect("credentials"))
        .unwrap();
    serde_json::from_str(&plain).unwrap()
}

/// An active, idle session with stored credentials, as a completed login leaves it.
async fn store_credentials(
    app: &picsou::testing::TestApp,
    member_id: i64,
    plain_state: &str,
    credentials: Value,
) {
    let state = app.state.crypto.encrypt(plain_state).unwrap();
    let credentials = app.state.crypto.encrypt(&credentials.to_string()).unwrap();
    picsou::db::query(
        "INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials, last_validated_at, \
         is_active, sync_status) VALUES ('CMES', $1, $2, $3, now(), true, 'IDLE')",
    )
    .bind(member_id)
    .bind(state)
    .bind(credentials)
    .execute(&app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_cic_saver_login_names_its_site_to_the_sidecar_and_stores_it() {
    let sidecar = MockServer::start().await;
    answer_cic(
        &sidecar,
        "/initiate",
        json!({ "login": "jdoe", "password": "secret" }),
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
    )
    .await;
    answer_cic(
        &sidecar,
        "/complete",
        json!({ "processId": "p-1" }),
        json!({ "sessionState": "state-1" }),
    )
    .await;
    answer_cic(
        &sidecar,
        "/positions",
        json!({ "sessionState": "state-1" }),
        json!([plan("pee-1", &[], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let initiated = client
        .post("/api/cmes/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret", "bank": CIC }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());
    let completed = client
        .post("/api/cmes/auth/complete")
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    settle(&app).await;

    assert_eq!(
        client.get("/api/cmes/status").send().await.json()["syncStatus"],
        "SUCCESS"
    );
    assert_eq!(
        stored_credentials(&app, member_id).await,
        json!({ "cic": { "login": "jdoe", "password": "secret" } })
    );
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 1);
}

/// The Python sidecar refuses a field it does not know before this version, and a session stored
/// before CIC has no site: a Crédit Mutuel login stays exactly what it was.
#[tokio::test]
async fn a_credit_mutuel_login_neither_sends_nor_stores_a_site() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/positions", json!([plan("pee-1", &[], "100")])).await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
    )
    .await;
    answer(&sidecar, "/complete", json!({ "sessionState": "state-1" })).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let initiated = client
        .post("/api/cmes/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret", "bank": "CREDIT_MUTUEL" }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());
    client
        .post("/api/cmes/auth/complete")
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    settle(&app).await;

    assert_eq!(
        client.get("/api/cmes/status").send().await.json()["syncStatus"],
        "SUCCESS"
    );
    for request in sidecar.received_requests().await.expect("recorded") {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        assert!(body.get("bank").is_none(), "{}", request.url.path());
    }
    let stored = stored_credentials(&app, member_id).await;
    assert_eq!(stored, json!({ "login": "jdoe", "password": "secret" }));
    assert!(parse_before_cic(&stored.to_string()).is_some());
}

#[tokio::test]
async fn an_expired_cic_session_logs_in_again_at_cic() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .and(body_partial_json(
            json!({ "sessionState": "state-1", "bank": CIC }),
        ))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    answer_cic(
        &sidecar,
        "/initiate",
        json!({ "unattended": true, "login": "jdoe", "password": "secret", "sessionState": "state-1" }),
        json!({ "mfaRequired": false, "sessionState": "state-2" }),
    )
    .await;
    answer_cic(
        &sidecar,
        "/positions",
        json!({ "sessionState": "state-2" }),
        json!([plan("pee-1", &[], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_credentials(
        &app,
        member_id,
        "state-1",
        json!({ "cic": { "login": "jdoe", "password": "secret" } }),
    )
    .await;

    assert_eq!(client.post("/api/cmes/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(
        client.get("/api/cmes/status").send().await.json()["syncStatus"],
        "SUCCESS"
    );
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
    store_credentials(
        &app,
        member_id,
        "state-1",
        json!({ "login": "jdoe", "password": "secret" }),
    )
    .await;

    for (bank, replayed) in [(CIC, false), ("CREDIT_MUTUEL", true)] {
        let initiated = client
            .post("/api/cmes/auth/initiate")
            .json(&json!({ "login": "jdoe", "password": "secret", "bank": bank }))
            .send()
            .await;
        assert_eq!(initiated.status, 200, "{}", initiated.text());
        let requests = sidecar.received_requests().await.expect("recorded");
        let body: Value = serde_json::from_slice(&requests.last().unwrap().body).unwrap();
        assert_eq!(body.get("sessionState").is_some(), replayed, "{bank}");
    }
}

/// Including `bank: "CIC"` beside the pair, which no release wrote: only builds of this change
/// before CIC credentials moved under `cic`.
#[tokio::test]
async fn credentials_stored_for_an_unknown_site_are_never_sent_to_a_bank() {
    for bank in ["ELSEWHERE", CIC] {
        let sidecar = MockServer::start().await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        store_credentials(
            &app,
            member_id,
            "state-1",
            json!({ "login": "jdoe", "password": "secret", "bank": bank }),
        )
        .await;

        assert_eq!(client.post("/api/cmes/sync").send().await.status, 202);
        settle(&app).await;

        assert_eq!(
            client.get("/api/cmes/status").send().await.json()["lastSyncError"],
            "SESSION_EXPIRED",
            "{bank}"
        );
        assert!(
            sidecar.received_requests().await.unwrap().is_empty(),
            "{bank}"
        );
    }
}

#[tokio::test]
async fn an_unknown_site_is_refused_before_the_login_budget_and_the_sidecar() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    // Six refusals: one more than the login budget (5 per 15 minutes) would allow.
    for bank in ["cic", "Crédit Mutuel", "", "credit_mutuel", "CIC ", "BNP"] {
        let refused = client
            .post("/api/cmes/auth/initiate")
            .json(&json!({ "login": "jdoe", "password": "secret", "bank": bank }))
            .send()
            .await;
        assert_eq!(refused.status, 422, "{bank}");
        assert_eq!(
            refused.json()["errors"]["bank"],
            "must be CREDIT_MUTUEL or CIC",
            "{bank}"
        );
    }
    assert!(sidecar.received_requests().await.unwrap().is_empty());
    let valid = client
        .post("/api/cmes/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret", "bank": CIC }))
        .send()
        .await;
    assert_ne!(valid.status, 429, "{}", valid.text());
    assert_eq!(sidecar.received_requests().await.unwrap().len(), 1);
}

/// What a Crédit Mutuel login sends as `sessionState` after the unattended renewal of a session
/// stored with `credentials` was refused for a wrong password.
async fn replayed_after_rejected_renewal(credentials: Value) -> Option<Value> {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_partial_json(json!({ "unattended": true })))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "INVALID_CREDENTIALS" })),
        )
        .with_priority(1)
        .expect(1)
        .mount(&sidecar)
        .await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_credentials(&app, member_id, "state-1", credentials).await;

    assert_eq!(client.post("/api/cmes/sync").send().await.status, 202);
    settle(&app).await;
    let status = client.get("/api/cmes/status").send().await.json();
    assert_eq!(status["lastSyncError"], "INVALID_CREDENTIALS");

    let initiated = client
        .post("/api/cmes/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret", "bank": "CREDIT_MUTUEL" }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());
    let requests = sidecar.received_requests().await.expect("recorded");
    let body: Value = serde_json::from_slice(&requests.last().unwrap().body).unwrap();
    assert!(body.get("unattended").is_none());
    body.get("sessionState").cloned()
}

/// A rejected password takes the stored site with it, so the session left behind belongs to no
/// site any more and is never replayed, neither at Crédit Mutuel nor after a CIC login.
#[tokio::test]
async fn a_session_whose_stored_password_was_rejected_is_not_replayed() {
    let cic = json!({ "cic": { "login": "jdoe", "password": "secret" } });
    assert_eq!(replayed_after_rejected_renewal(cic).await, None, "CIC");
    let credit_mutuel = json!({ "login": "jdoe", "password": "secret" });
    assert_eq!(
        replayed_after_rejected_renewal(credit_mutuel).await,
        None,
        "Crédit Mutuel"
    );
}

/// `parse_credentials` of the CMES connector before CIC, as released: the top-level pair, any
/// other key ignored. What an earlier version still running on the same database would read.
fn parse_before_cic(plain: &str) -> Option<(String, String)> {
    let node: Value = serde_json::from_str(plain).ok()?;
    let text = |key: &str| {
        node.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let (login, password) = (text("login"), text("password"));
    (!login.trim().is_empty() && !password.trim().is_empty()).then_some((login, password))
}

/// An earlier version renewing the session would send what it reads to Crédit Mutuel: it reads
/// nothing, and this version still logs in again at CIC with them.
#[tokio::test]
async fn cic_credentials_are_out_of_reach_of_earlier_versions_and_renewed_at_cic() {
    let sidecar = MockServer::start().await;
    answer_cic(
        &sidecar,
        "/initiate",
        json!({ "login": "jdoe", "password": "secret" }),
        json!({ "processId": "p-1", "mfaRequired": true, "mfaType": "APP_PUSH" }),
    )
    .await;
    answer_cic(
        &sidecar,
        "/complete",
        json!({ "processId": "p-1" }),
        json!({ "sessionState": "state-1" }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/positions"))
        .and(body_partial_json(
            json!({ "sessionState": "state-1", "bank": CIC }),
        ))
        .respond_with(
            ResponseTemplate::new(401).set_body_json(json!({ "detail": "SESSION_EXPIRED" })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_partial_json(json!({
            "unattended": true, "login": "jdoe", "password": "secret",
            "sessionState": "state-1", "bank": CIC
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "mfaRequired": false, "sessionState": "state-2" })),
        )
        .with_priority(1)
        .expect(1)
        .mount(&sidecar)
        .await;
    answer_cic(
        &sidecar,
        "/positions",
        json!({ "sessionState": "state-2" }),
        json!([plan("pee-1", &[], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let initiated = client
        .post("/api/cmes/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret", "bank": CIC }))
        .send()
        .await;
    assert_eq!(initiated.status, 200, "{}", initiated.text());
    let completed = client
        .post("/api/cmes/auth/complete")
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    settle(&app).await;

    assert_eq!(
        client.get("/api/cmes/status").send().await.json()["syncStatus"],
        "SUCCESS"
    );
    let stored = stored_credentials(&app, member_id).await;
    assert_eq!(parse_before_cic(&stored.to_string()), None);
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 1);
}

/// A session without credentials is one whose stored password was rejected: its site went with
/// them, so it is read from no site at all, not taken for Crédit Mutuel's.
#[tokio::test]
async fn a_session_without_credentials_is_read_from_no_site() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let state = app.state.crypto.encrypt("state-1").unwrap();
    picsou::db::query(
        "INSERT INTO sidecar_session (bank, member_id, session_state, last_validated_at, is_active, \
         sync_status) VALUES ('CMES', $1, $2, now(), true, 'IDLE')",
    )
    .bind(member_id)
    .bind(state)
    .execute(&app.state.db)
    .await
    .unwrap();

    assert_eq!(client.post("/api/cmes/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(
        client.get("/api/cmes/status").send().await.json()["lastSyncError"],
        "SESSION_EXPIRED"
    );
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

/// Credentials that do not decrypt to JSON tell neither CIC nor Crédit Mutuel: the session's
/// state is sent to no site.
#[tokio::test]
async fn unreadable_credentials_are_read_from_no_site() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let state = app.state.crypto.encrypt("state-1").unwrap();
    let credentials = app.state.crypto.encrypt("not json").unwrap();
    picsou::db::query(
        "INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials, \
         last_validated_at, is_active, sync_status) VALUES ('CMES', $1, $2, $3, now(), true, 'IDLE')",
    )
    .bind(member_id)
    .bind(state)
    .bind(credentials)
    .execute(&app.state.db)
    .await
    .unwrap();

    assert_eq!(client.post("/api/cmes/sync").send().await.status, 202);
    settle(&app).await;

    assert_eq!(
        client.get("/api/cmes/status").send().await.json()["lastSyncError"],
        "SESSION_EXPIRED"
    );
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/positions", json!([plan("pee", &[], "100")])).await;
    check_kept_by_hand(BANK, URL, "/api/cmes", &sidecar, "cmes_pee").await;
}

#[tokio::test]
async fn a_plan_does_not_inherit_the_account_the_member_keeps_by_hand() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/positions",
        json!([plan("pee-new", &["pee-old"], "100")]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    insert_account(&app, member_id, "cmes_pee-old", "PEE — ACME", false).await;
    keep_by_hand(&app, &client, "cmes_pee-old").await;

    login(&sidecar, &app, &client).await;

    assert_left_alone(&app, "cmes_pee-old").await;
    assert_eq!(
        balances(&app).await,
        vec![
            ("cmes_pee-old".into(), d("7")),
            ("cmes_pee-new".into(), d("100")),
        ]
    );
}
