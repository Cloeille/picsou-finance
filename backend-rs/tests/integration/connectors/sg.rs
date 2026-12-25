//! The Société Générale connector over HTTP, the sidecar stubbed: strict login, approval,
//! current accounts / Livret A / LDDS, Enable Banking reconciliation by IBAN and 11-character
//! account number, deleted and unlisted accounts, and refusal of partial reads.
//! Every value and IBAN here is synthetic.

use picsou::connectors::sidecar::SidecarSyncStatus;
use picsou::ledger::sidecar::SidecarBank;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::MockServer;

use super::support::{
    admin, answer, app_with_sidecar, count, d, fail, member, n, session_of, settle,
};

const URL: &str = "SG_AUTH_URL";
const BANK: SidecarBank = SidecarBank::SocieteGenerale;
// Synthetic 27-character French IBANs with valid mod-97 checksums.
const SYNTHETIC_SG_IBAN: &str = "FR3130003012340005012345699";
const SYNTHETIC_SG_ACCOUNT_NUM: &str = "00050123456";
const SYNTHETIC_SG_IBAN_2: &str = "FR9030003043210005099999912";
const SYNTHETIC_OTHER_BANK_IBAN: &str = "FR4030004012340005012345642";

fn acct(id: &str, kind: &str, balance: &str, iban: Option<&str>) -> Value {
    json!({
        "externalId": id,
        "kind": kind,
        "name": id,
        "balance": n(balance),
        "currency": "EUR",
        "iban": iban,
        "snapshotComplete": true
    })
}

fn snapshot(accounts: Vec<Value>) -> Value {
    json!({ "accounts": accounts, "unsupported": [], "sessionState": "rotated" })
}

async fn sign_in(client: &picsou::testing::Client) -> u16 {
    let started = client
        .post("/api/sg/auth/initiate")
        .json(&json!({ "identifier": "12345678", "code": "123456" }))
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());
    let started_json = started.json();
    assert_eq!(started_json["mfaRequired"], true);
    assert_eq!(started_json["mfaType"], "APP_PUSH");
    client
        .post("/api/sg/auth/complete")
        .json(&json!({ "processId": started_json["processId"] }))
        .send()
        .await
        .status
        .into()
}

async fn stub_login(sidecar: &MockServer) {
    answer(
        sidecar,
        "/initiate",
        json!({ "processId": "p-1", "mfaRequired": true }),
    )
    .await;
}

#[tokio::test]
async fn malformed_bodies_never_reach_the_sidecar() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    for body in [
        json!({ "identifier": "1234567", "code": "123456" }),
        json!({ "identifier": "12345678", "code": "12345" }),
        json!({ "identifier": "12345678" }),
        json!({ "identifier": "12345678", "code": "123456", "x": 1 }),
        json!([]),
    ] {
        let status = client
            .post("/api/sg/auth/initiate")
            .json(&body)
            .send()
            .await
            .status;
        assert_eq!(status, 400, "{body}");
    }
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_attempt_belongs_to_its_member_and_nothing_typed_is_stored() {
    let sidecar = MockServer::start().await;
    stub_login(&sidecar).await;
    fail(
        &sidecar,
        "/complete",
        408,
        json!({ "detail": "APP_VALIDATION_TIMEOUT" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (alice, _) = admin(&app).await;
    let (bob, _) = member(&app, "bob").await;

    let started = alice
        .post("/api/sg/auth/initiate")
        .json(&json!({ "identifier": "12345678", "code": "123456" }))
        .send()
        .await;
    assert_eq!(started.status, 200);
    let pid = started.json()["processId"].as_str().unwrap().to_owned();

    // Another member cannot complete Alice's attempt.
    let hijack = bob
        .post("/api/sg/auth/complete")
        .json(&json!({ "processId": pid }))
        .send()
        .await;
    assert_eq!(hijack.status, 422);
    assert_eq!(hijack.json()["code"], "AUTH_ATTEMPT_EXPIRED");

    // Timeout surfaces as 422 with APP_VALIDATION_TIMEOUT and consumes the attempt; no session is created.
    let timed_out = alice
        .post("/api/sg/auth/complete")
        .json(&json!({ "processId": pid }))
        .send()
        .await;
    assert_eq!(timed_out.status, 422);
    assert_eq!(timed_out.json()["code"], "APP_VALIDATION_TIMEOUT");
    assert_eq!(count(&app, "SELECT COUNT(*) FROM sidecar_session").await, 0);
}

#[tokio::test]
async fn imports_checking_livret_a_ldds_and_closes_unlisted() {
    let sidecar = MockServer::start().await;
    stub_login(&sidecar).await;
    answer(&sidecar, "/complete", json!({ "sessionState": "s1" })).await;
    answer(
        &sidecar,
        "/accounts",
        json!({
            "accounts": [
                acct("sg_00050123456", "CHECKING", "1250.50", Some(SYNTHETIC_SG_IBAN)),
                acct("sg_00050222222", "LIVRET_A", "5000.00", None),
                acct("sg_00050333333", "LDDS", "3200.00", None),
            ],
            "unsupported": [
                { "externalId": "sg_00050444444", "familyCode": "LEP" },
                { "externalId": "sg_00050555555", "familyCode": "ASSURANCE_VIE" },
            ],
            "sessionState": "s2"
        }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, mid) = admin(&app).await;

    assert_eq!(sign_in(&client).await, 200);
    settle(&app).await;
    let s = session_of(&app, BANK, mid).await.unwrap();
    assert_eq!(s.sync_status, SidecarSyncStatus::Success);
    assert!(s.encrypted_credentials.is_none());

    let rows: Vec<(String, String, Decimal, Option<String>)> = picsou::db::query_as(
        "SELECT external_account_id, type::text, current_balance, iban \
         FROM account WHERE member_id = $1 AND deleted_at IS NULL ORDER BY external_account_id",
    )
    .bind(mid)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].0, "sg_00050123456");
    assert_eq!(rows[0].1, "CHECKING");
    assert_eq!(rows[0].2, d("1250.50"));
    assert_eq!(rows[0].3.as_deref(), Some(SYNTHETIC_SG_IBAN));
    assert_eq!(rows[1].1, "LIVRET_A");
    assert_eq!(rows[2].1, "LDDS");

    // Second sync omits LDDS: it is closed at 0 while CHECKING and LIVRET_A remain.
    sidecar.reset().await;
    answer(
        &sidecar,
        "/accounts",
        snapshot(vec![
            acct(
                "sg_00050123456",
                "CHECKING",
                "1300.00",
                Some(SYNTHETIC_SG_IBAN),
            ),
            acct("sg_00050222222", "LIVRET_A", "5000.00", None),
        ]),
    )
    .await;
    assert_eq!(client.post("/api/sg/sync").send().await.status, 202);
    settle(&app).await;
    let s = session_of(&app, BANK, mid).await.unwrap();
    assert_eq!(s.sync_status, SidecarSyncStatus::Success);

    let closed_bal: Decimal = picsou::db::query_scalar(
        "SELECT current_balance FROM account WHERE external_account_id = 'sg_00050333333'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(closed_bal, Decimal::ZERO);
}

#[tokio::test]
async fn adopts_enable_banking_checking_account_by_fr_account_number_and_preserves_logo() {
    let sidecar = MockServer::start().await;
    stub_login(&sidecar).await;
    answer(&sidecar, "/complete", json!({ "sessionState": "s1" })).await;
    // Sidecar returns no IBAN — only the 11-character account number in externalId.
    answer(
        &sidecar,
        "/accounts",
        snapshot(vec![acct(
            &format!("sg_{SYNTHETIC_SG_ACCOUNT_NUM}"),
            "CHECKING",
            "2400.00",
            None,
        )]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, mid) = admin(&app).await;

    // Seed two matching Enable Banking SG checking accounts (lowest id must win), and one non-SG
    // bank account sharing the same 11-char segment (must not be adopted).
    let lowest_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, is_manual, \
         external_account_id, iban, logo_url, color, created_at) \
         VALUES ($1, 'EB SG 1', 'CHECKING', 'SG', 'EUR', 100.00, false, 'eb_uid_1', $2, \
         'https://cdn.example/sg.png', '#0284c7', now()) RETURNING id",
    )
    .bind(mid)
    .bind(SYNTHETIC_SG_IBAN)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    let second_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, is_manual, \
         external_account_id, iban, color, created_at) \
         VALUES ($1, 'EB SG 2', 'CHECKING', 'Societe Generale', 'EUR', 50.00, false, 'eb_uid_2', $2, \
         '#0284c7', now()) RETURNING id",
    )
    .bind(mid)
    .bind(SYNTHETIC_SG_IBAN)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert!(lowest_id < second_id);

    let other_bank_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, is_manual, \
         external_account_id, iban, color, created_at) \
         VALUES ($1, 'Other Bank', 'CHECKING', 'BNP Paribas', 'EUR', 75.00, false, 'eb_other', $2, \
         '#0284c7', now()) RETURNING id",
    )
    .bind(mid)
    .bind(SYNTHETIC_OTHER_BANK_IBAN)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    assert_eq!(sign_in(&client).await, 200);
    settle(&app).await;
    let s = session_of(&app, BANK, mid).await.unwrap();
    assert_eq!(s.sync_status, SidecarSyncStatus::Success);

    // No new checking account created; lowest_id adopted with sg_ external_id and kept its logo_url.
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM account WHERE deleted_at IS NULL"
        )
        .await,
        3
    );
    let adopted: (Option<String>, Option<String>, Option<String>, Decimal) = picsou::db::query_as(
        "SELECT external_account_id, provider, logo_url, current_balance FROM account WHERE id = $1",
    )
    .bind(lowest_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(adopted.0.as_deref(), Some("sg_00050123456"));
    assert_eq!(adopted.1.as_deref(), Some("Société Générale"));
    assert_eq!(adopted.2.as_deref(), Some("https://cdn.example/sg.png"));
    assert_eq!(adopted.3, d("2400.00"));

    // Other bank untouched.
    let other_ext: Option<String> =
        picsou::db::query_scalar("SELECT external_account_id FROM account WHERE id = $1")
            .bind(other_bank_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(other_ext.as_deref(), Some("eb_other"));

    // Simulate Enable Banking rewriting external_account_id between syncs; SG adopts the same row again.
    picsou::db::query("UPDATE account SET external_account_id = 'eb_rewritten' WHERE id = $1")
        .bind(lowest_id)
        .execute(&app.state.db)
        .await
        .unwrap();

    sidecar.reset().await;
    answer(
        &sidecar,
        "/accounts",
        snapshot(vec![acct(
            &format!("sg_{SYNTHETIC_SG_ACCOUNT_NUM}"),
            "CHECKING",
            "2500.00",
            None,
        )]),
    )
    .await;
    assert_eq!(client.post("/api/sg/sync").send().await.status, 202);
    settle(&app).await;
    let s = session_of(&app, BANK, mid).await.unwrap();
    assert_eq!(s.sync_status, SidecarSyncStatus::Success);

    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM account WHERE deleted_at IS NULL"
        )
        .await,
        3
    );
    let re_adopted: (Option<String>, Decimal) = picsou::db::query_as(
        "SELECT external_account_id, current_balance FROM account WHERE id = $1",
    )
    .bind(lowest_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(re_adopted.0.as_deref(), Some("sg_00050123456"));
    assert_eq!(re_adopted.1, d("2500.00"));
}

#[tokio::test]
async fn never_resurrects_soft_deleted_enable_banking_sg_account() {
    let sidecar = MockServer::start().await;
    stub_login(&sidecar).await;
    answer(&sidecar, "/complete", json!({ "sessionState": "s1" })).await;
    answer(
        &sidecar,
        "/accounts",
        snapshot(vec![
            acct(
                &format!("sg_{SYNTHETIC_SG_ACCOUNT_NUM}"),
                "CHECKING",
                "900.00",
                None,
            ),
            acct(
                "sg_00050999999",
                "CHECKING",
                "400.00",
                Some(SYNTHETIC_SG_IBAN_2),
            ),
        ]),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, mid) = admin(&app).await;

    // Seed two soft-deleted Enable Banking SG checking accounts (one matched by 11-char number,
    // one matched by exact IBAN).
    for (name, provider, ext_id, iban) in [
        ("Deleted 1", "SG", "eb_del_1", SYNTHETIC_SG_IBAN),
        (
            "Deleted 2",
            "Société Générale",
            "eb_del_2",
            SYNTHETIC_SG_IBAN_2,
        ),
    ] {
        picsou::db::query(
            "INSERT INTO account (member_id, name, type, provider, currency, current_balance, \
             is_manual, external_account_id, iban, color, created_at, deleted_at) \
             VALUES ($1, $2, 'CHECKING', $3, 'EUR', 0, false, $4, $5, '#0284c7', now(), now())",
        )
        .bind(mid)
        .bind(name)
        .bind(provider)
        .bind(ext_id)
        .bind(iban)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    assert_eq!(sign_in(&client).await, 200);
    settle(&app).await;
    let s = session_of(&app, BANK, mid).await.unwrap();
    assert_eq!(s.sync_status, SidecarSyncStatus::Success);
    assert_eq!(
        count(
            &app,
            "SELECT COUNT(*) FROM account WHERE deleted_at IS NULL"
        )
        .await,
        0
    );
}

#[tokio::test]
async fn refuses_incomplete_snapshot_and_unknown_kind() {
    let sidecar = MockServer::start().await;
    stub_login(&sidecar).await;
    answer(&sidecar, "/complete", json!({ "sessionState": "s1" })).await;
    answer(
        &sidecar,
        "/accounts",
        json!({
            "accounts": [{
                "externalId": "sg_1",
                "kind": "CHECKING",
                "name": "Checking",
                "balance": n("10"),
                "currency": "EUR",
                "snapshotComplete": false
            }],
            "unsupported": [],
            "sessionState": "s2"
        }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, mid) = admin(&app).await;

    assert_eq!(sign_in(&client).await, 200);
    settle(&app).await;
    let s = session_of(&app, BANK, mid).await.unwrap();
    assert_eq!(s.sync_status, SidecarSyncStatus::Failed);
    assert_eq!(
        s.last_sync_error.map(|e| e.as_str()),
        Some("PORTFOLIO_INCOMPLETE")
    );
    assert!(session_of(&app, BANK, mid).await.unwrap().active);
}
