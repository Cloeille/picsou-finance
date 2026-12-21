//! LbpController and LbpSyncService over HTTP, the sidecar stubbed: strict keypad login,
//! remembered identifier, all-or-nothing sync, regulated savings auto-config, closed accounts,
//! unsupported product tracking, and recovery.

use std::time::Duration;

use picsou::connectors::lbp;
use picsou::ledger::sidecar::SyncStatus;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, balances, count, d, fail, member, n, seed_relabelled, settle,
};

const URL: &str = "LBP_AUTH_URL";
const KEYS: [&str; 10] = ["5", "3", "9", "8", "6", "1", "0", "7", "2", "4"];

fn keypad_body(process_id: &str, keys: &[&str], columns: i32, expires: i32) -> Value {
    json!({
        "processId": process_id,
        "keypad": { "keys": keys, "columns": columns },
        "expiresInSeconds": expires,
    })
}

fn acct(id: &str, kind: &str, name: Option<&str>, balance: &str) -> Value {
    json!({
        "externalId": id, "kind": kind, "name": name, "balance": balance,
        "currency": "EUR", "transactions": [], "snapshotComplete": true
    })
}

fn tx(id: &str, date: &str, amount: &str, label: &str) -> Value {
    json!({ "externalId": id, "date": date, "amount": amount, "currency": "EUR", "label": label })
}

async fn store_lbp_session(app: &picsou::testing::TestApp, member_id: i64, plain: &str) -> i64 {
    let enc = app.state.crypto.encrypt(plain).unwrap();
    picsou::db::query_scalar(
        "INSERT INTO lbp_session (member_id, session_state, last_validated_at, is_active, sync_status) \
         VALUES ($1, $2, now(), true, 'IDLE') RETURNING id",
    )
    .bind(member_id)
    .bind(enc)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

async fn status(client: &picsou::testing::Client) -> Value {
    client.get("/api/lbp/status").send().await.json()
}

async fn sync(app: &picsou::testing::TestApp, client: &picsou::testing::Client) -> Value {
    let queued = client.post("/api/lbp/sync").send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(app).await;
    status(client).await
}

async fn conflicts(client: &picsou::testing::Client, account_id: i64) -> Vec<Value> {
    let response = client
        .get(&format!("/api/accounts/{account_id}/transaction-conflicts"))
        .send()
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    let body: Value = response.json();
    body.as_array().cloned().unwrap_or_default()
}

async fn resolve_conflict(
    client: &picsou::testing::Client,
    account_id: i64,
    conflict_id: i64,
    body: Value,
) -> Value {
    let response = client
        .post(&format!(
            "/api/accounts/{account_id}/transaction-conflicts/{conflict_id}/resolve"
        ))
        .json(&body)
        .send()
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    response.json()
}

#[tokio::test]
async fn renewed_cookies_survive_a_failed_read_and_the_next_scheduled_import() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let jar = |value: &str| {
        json!({"cookies": [{"name": "S", "value": value,
            "domain": "voscomptesenligne.labanquepostale.fr", "path": "/"}]})
        .to_string()
    };
    store_lbp_session(&app, member_id, &jar("initial")).await;
    let stored = || async {
        let encrypted: String =
            picsou::db::query_scalar("SELECT session_state FROM lbp_session WHERE member_id = $1")
                .bind(member_id)
                .fetch_one(&app.state.db)
                .await
                .unwrap();
        app.state.crypto.decrypt(&encrypted).unwrap()
    };

    for rejected in [
        json!({"sessionState": jar("anonymous"), "detail": "SESSION_EXPIRED"}),
        json!({"sessionState": jar("untrusted"), "collectionError": "SESSION_EXPIRED"}),
        json!({"sessionState": jar("mixed"), "collectionError": "UPSTREAM_FORMAT_CHANGED", "accounts":[]}),
        json!({"sessionState": jar("other").replace("labanquepostale.fr", "outside.invalid"), "accounts":[]}),
    ] {
        answer(&sidecar, "/accounts", rejected).await;
        lbp::resync_reporting(&app.state, member_id).await;
        settle(&app).await;
        assert_eq!(stored().await, jar("initial"));
        assert_eq!(
            status(&client).await["lastSyncError"],
            "UPSTREAM_UNAVAILABLE"
        );
        sidecar.reset().await;
    }

    answer(
        &sidecar,
        "/accounts",
        json!({
            "sessionState": jar("renewed"), "collectionError": "UPSTREAM_FORMAT_CHANGED"
        }),
    )
    .await;
    let failed = sync(&app, &client).await;
    assert_eq!(failed["syncStatus"], "FAILED");
    assert_eq!(failed["lastSyncError"], "UPSTREAM_FORMAT_CHANGED");
    assert_eq!(failed["isActive"], true);
    assert_eq!(stored().await, jar("renewed"));

    sidecar.reset().await;
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .and(wiremock::matchers::body_json(
            json!({"sessionState": jar("renewed")}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "accounts": [acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "10")],
            "sessionState": jar("latest")
        })))
        .expect(1)
        .mount(&sidecar)
        .await;
    app.clock.advance(Duration::from_secs(86_400));
    lbp::resync_reporting(&app.state, member_id).await;
    settle(&app).await;
    assert_eq!(stored().await, jar("latest"));
    assert_eq!(
        status(&app.login_admin().await).await["syncStatus"],
        "SUCCESS"
    );
}

#[tokio::test]
async fn an_unreadable_session_requires_login_on_the_first_and_later_runs() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let id = store_lbp_session(&app, member_id, "stored-session").await;
    picsou::db::query(
        "UPDATE lbp_session SET session_state = 'unreadable' WHERE id = $1 AND member_id = $2",
    )
    .bind(id)
    .bind(member_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    // The first pass fails while decrypting. Subsequent passes see an inactive row.
    for _ in 0..2 {
        let result = lbp::resync_reporting(&app.state, member_id).await;
        assert_eq!(result.status, SyncStatus::NeedsReauth);
        assert_eq!(result.message, "INVALID_SESSION_STATE");
    }
    let after = status(&client).await;
    assert_eq!(after["isActive"], false);
    assert_eq!(after["lastSyncError"], "INVALID_SESSION_STATE");
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn status_and_clear_without_a_session_and_strict_body_validation() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let st = status(&client).await;
    assert_eq!(st["isActive"], false);
    assert_eq!(st["syncStatus"], "IDLE");
    assert_eq!(st["unsupportedCount"], 0);

    // Unexpected field (password), invalid customerId, non-boolean rememberIdentifier -> 400.
    for body in [
        json!({ "customerId": "1234567890", "password": "secret" }),
        json!({ "customerId": "1234567890", "rememberIdentifier": "yes" }),
        json!({ "customerId": "abc" }),
        json!({ "customerId": "12345" }),
        json!({ "customerId": "1234567890123" }),
        json!({}),
    ] {
        let res = client
            .post("/api/lbp/auth/initiate")
            .json(&body)
            .send()
            .await;
        assert_eq!(res.status, 400, "initiate {body}: {}", res.text());
    }
    for body in [
        json!({ "processId": "p", "positions": [0, 1, 2] }),
        json!({ "processId": "p", "positions": [0, 1, 2, 3, 4, 10] }),
        json!({ "processId": "p", "positions": ["0", 1, 2, 3, 4, 5] }),
        json!({ "processId": "p", "positions": [0, 1, 2, 3, 4, 5], "password": "x" }),
    ] {
        let res = client.post("/api/lbp/auth/keypad").json(&body).send().await;
        assert_eq!(res.status, 400, "keypad {body}: {}", res.text());
    }
    for body in [json!({ "processId": "p", "code": "123456" }), json!({})] {
        let res = client
            .post("/api/lbp/auth/complete")
            .json(&body)
            .send()
            .await;
        assert_eq!(res.status, 400, "complete {body}: {}", res.text());
    }

    let del = client.delete("/api/lbp/session").send().await;
    assert_eq!(del.status, 200);
    assert_eq!(del.json()["removed"], false);
    assert_eq!(del.json()["bankSessionRevoked"], false);
}

#[tokio::test]
async fn full_keypad_login_flow_remembers_identifier_and_enforces_owner_and_single_use() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/initiate", keypad_body("proc-1", &KEYS, 5, 300)).await;
    answer(&sidecar, "/keypad", json!({ "status": "APPROVAL_PENDING" })).await;
    answer(
        &sidecar,
        "/complete",
        json!({ "sessionState": "cookie-jar-1" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let (other, _) = member(&app, "dominique").await;

    let init = client
        .post("/api/lbp/auth/initiate")
        .json(&json!({ "customerId": "1234567890", "rememberIdentifier": true }))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());
    assert_eq!(init.header("cache-control"), Some("no-store"));
    assert_eq!(init.json()["processId"], "proc-1");
    assert_eq!(init.json()["keypad"]["columns"], 5);

    // Another member cannot drive or burn the owner's attempt.
    let foreign = other
        .post("/api/lbp/auth/complete")
        .json(&json!({ "processId": "proc-1" }))
        .send()
        .await;
    assert_eq!(foreign.status, 422);
    assert_eq!(foreign.json()["code"], "AUTH_ATTEMPT_EXPIRED");

    // Keypad works once, then a duplicate keypad call fails without losing the approval entry.
    let kp = client
        .post("/api/lbp/auth/keypad")
        .json(&json!({ "processId": "proc-1", "positions": [7, 3, 0, 9, 4, 1] }))
        .send()
        .await;
    assert_eq!(kp.status, 200, "{}", kp.text());
    assert_eq!(kp.header("cache-control"), Some("no-store"));
    assert_eq!(kp.json()["status"], "APPROVAL_PENDING");
    let kp_dup = client
        .post("/api/lbp/auth/keypad")
        .json(&json!({ "processId": "proc-1", "positions": [7, 3, 0, 9, 4, 1] }))
        .send()
        .await;
    assert_eq!(kp_dup.status, 422);
    assert_eq!(kp_dup.json()["code"], "AUTH_ATTEMPT_EXPIRED");

    // Complete stores session + encrypted identifier (masked/returned per status contract).
    let completed = client
        .post("/api/lbp/auth/complete")
        .json(&json!({ "processId": "proc-1" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
    assert_eq!(completed.header("cache-control"), Some("no-store"));
    assert_eq!(completed.json()["isActive"], true);
    assert_eq!(completed.json()["savedIdentifier"], "1234567890");

    // Replay of complete is refused as expired.
    let replay = client
        .post("/api/lbp/auth/complete")
        .json(&json!({ "processId": "proc-1" }))
        .send()
        .await;
    assert_eq!(replay.status, 422);
    assert_eq!(replay.json()["code"], "AUTH_ATTEMPT_EXPIRED");

    // Delete removes only the caller's session.
    let other_del = other.delete("/api/lbp/session").send().await;
    assert_eq!(other_del.json()["removed"], false);
    assert_eq!(status(&client).await["isActive"], true);
    let own_del = client.delete("/api/lbp/session").send().await;
    assert_eq!(own_del.json()["removed"], true);
    assert_eq!(
        count(
            &app,
            &format!("SELECT count(*) FROM lbp_session WHERE member_id = {member_id}")
        )
        .await,
        0
    );
}

#[tokio::test]
async fn broken_keypad_and_expired_windows_are_refused() {
    let sidecar = MockServer::start().await;
    let bad_cases = [
        keypad_body(
            "p1",
            &["5", "5", "9", "8", "6", "1", "0", "7", "2", "4"],
            5,
            300,
        ),
        keypad_body(
            "p1",
            &["5", "3", "9", "8", "6", "1", "0", "7", "2", "x"],
            5,
            300,
        ),
        keypad_body("p1", &["5", "3", "9", "8", "6", "1", "0", "7", "2"], 5, 300),
        keypad_body("p1", &KEYS, 4, 300),
    ];
    for body in bad_cases {
        sidecar.reset().await;
        answer(&sidecar, "/initiate", body).await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, _) = admin(&app).await;
        let res = client
            .post("/api/lbp/auth/initiate")
            .json(&json!({ "customerId": "1234567890" }))
            .send()
            .await;
        assert_eq!(res.status, 422);
        assert_eq!(res.json()["code"], "KEYPAD_CHANGED");
    }

    // Approval window expires after 180 seconds; eviction sweeps stale attempts.
    sidecar.reset().await;
    answer(&sidecar, "/initiate", keypad_body("p-exp", &KEYS, 5, 300)).await;
    answer(&sidecar, "/keypad", json!({ "status": "APPROVAL_PENDING" })).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    assert_eq!(
        client
            .post("/api/lbp/auth/initiate")
            .json(&json!({ "customerId": "1234567890" }))
            .send()
            .await
            .status,
        200
    );
    assert_eq!(
        client
            .post("/api/lbp/auth/keypad")
            .json(&json!({ "processId": "p-exp", "positions": [0, 1, 2, 3, 4, 5] }))
            .send()
            .await
            .status,
        200
    );
    app.clock.advance(Duration::from_secs(181));
    lbp::evict_expired_pending_logins(&app.state);
    let expired = client
        .post("/api/lbp/auth/complete")
        .json(&json!({ "processId": "p-exp" }))
        .send()
        .await;
    assert_eq!(expired.status, 422);
    assert_eq!(expired.json()["code"], "AUTH_ATTEMPT_EXPIRED");
}

#[tokio::test]
async fn rate_limits_stop_fourth_initiate_with_retry_after() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/initiate", keypad_body("p", &KEYS, 5, 300)).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    for _ in 0..3 {
        let res = client
            .post("/api/lbp/auth/initiate")
            .json(&json!({ "customerId": "1234567890" }))
            .send()
            .await;
        assert_eq!(res.status, 200);
    }
    let fourth = client
        .post("/api/lbp/auth/initiate")
        .json(&json!({ "customerId": "1234567890" }))
        .send()
        .await;
    assert_eq!(fourth.status, 429);
    assert!(fourth.header("retry-after").is_some());
}

#[tokio::test]
async fn sync_maps_all_kinds_configures_livrets_updates_txns_and_closes_removed_accounts() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "1234.56");
    current["transactions"] = json!([
        tx("t1", "2026-11-01", "-12.30", "SUPERMARCHE"),
        tx("t1", "2026-11-01", "-15.00", "SUPERMARCHE CORRIGE"),
        tx("t2", "2026-11-02", "1500.00", "VIREMENT RECU"),
    ]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "-87.10",
        "currency": "EUR", "cardNature": "DEFERRED_DEBIT", "nextDueDate": "2026-11-30",
        "transactions": [], "snapshotComplete": true
    });
    let loan = acct("3001", "LOAN", Some("Pret"), "9000.00");
    answer(
        &sidecar,
        "/accounts",
        json!({
            "accounts": [
                current,
                acct("1002", "LIVRET_A", Some("Livret A"), "5000.00"),
                acct("1003", "LDDS", Some("LDDS"), "2000.00"),
                acct("1004", "LEP", None, "1000.00"),
                card,
                loan,
            ],
            "unsupported": [
                { "externalId": "9001", "familyCode": "ASSURANCE_VIE" }
            ]
        }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;

    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["unsupportedCount"], 1);
    assert_eq!(st["unsupported"][0]["familyCode"], "ASSURANCE_VIE");

    // Check types, balances, card fields, fallback LEP label, regulated savings auto-config.
    type Row = (String, String, String, Decimal, Option<Decimal>);
    let accounts: Vec<Row> = picsou::db::query_as(
        "SELECT external_account_id, type::text, name, current_balance, payment_due_amount \
         FROM account WHERE member_id = $1 ORDER BY external_account_id",
    )
    .bind(member_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(accounts.len(), 6);
    assert_eq!(
        accounts[0],
        (
            "lbp_1001".into(),
            "CHECKING".into(),
            "CCP".into(),
            d("1234.56"),
            None
        )
    );
    assert_eq!(
        accounts[3],
        (
            "lbp_1004".into(),
            "LEP".into(),
            "LEP".into(),
            d("1000.00"),
            None
        )
    );
    assert_eq!(
        accounts[4],
        (
            "lbp_2001".into(),
            "CREDIT_CARD".into(),
            "Carte Visa".into(),
            d("-87.10"),
            Some(d("87.10"))
        )
    );
    assert_eq!(
        accounts[5],
        (
            "lbp_3001".into(),
            "LOAN".into(),
            "Pret".into(),
            d("9000.00"),
            None
        )
    );

    // Regulated livrets got default savings_interest_config rows.
    assert_eq!(
        count(&app, "SELECT count(*) FROM savings_interest_config").await,
        3
    );

    // Duplicate t1 kept the last occurrence.
    let txns: Vec<(String, String, Decimal)> = picsou::db::query_as(
        "SELECT external_id, description, amount FROM \"transaction\" ORDER BY external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        txns,
        vec![
            ("lbp_t1".into(), "SUPERMARCHE CORRIGE".into(), d("-15.00")),
            ("lbp_t2".into(), "VIREMENT RECU".into(), d("1500.00")),
        ]
    );

    // Next sync drops the card and Livret A -> closed at 0, card due cleared.
    sidecar.reset().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "1100.00")], "unsupported": [] }),
    )
    .await;
    let st2 = sync(&app, &client).await;
    assert_eq!(st2["syncStatus"], "SUCCESS");
    let closed_card: (Decimal, Option<Decimal>, Option<chrono::NaiveDate>) = picsou::db::query_as(
        "SELECT current_balance, payment_due_amount, payment_due_date FROM account WHERE external_account_id = 'lbp_2001'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(closed_card, (d("0"), Some(d("0")), None));
}

#[tokio::test]
async fn a_relabelled_transaction_keeps_one_row_and_recognises_every_identifier_it_had() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx(
        "old_hash",
        "2026-11-01",
        "-12.30",
        "ETIQUETTE TEMPORAIRE"
    )]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let (account_id, original_id): (i64, i64) = picsou::db::query_as(
        "SELECT account_id, id FROM \"transaction\" WHERE external_id = 'lbp_old_hash'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "UPDATE \"transaction\" SET merchant_label = 'ANCIEN MARCHAND' WHERE id = $1",
    )
    .bind(original_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    let mut previous_merchant = Some("ANCIEN MARCHAND".to_owned());

    for (hash, label) in [
        ("mid_hash", "ETIQUETTE FINALE"),
        ("new_hash", "ETIQUETTE CORRIGEE"),
    ] {
        sidecar.reset().await;
        let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
        current["transactions"] = json!([tx(hash, "2026-11-01", "-12.30", label)]);
        answer(
            &sidecar,
            "/accounts",
            json!({"accounts": [current], "unsupported": []}),
        )
        .await;
        let st = sync(&app, &client).await;
        // The unknown identifier is preserved for explicit review, not absorbed or dropped.
        assert_eq!(st["syncStatus"], "SUCCESS");
        assert_eq!(st["pendingConflicts"], 1);

        let rows: Vec<(i64, String, String, Decimal)> = picsou::db::query_as(
            "SELECT id, external_id, description, amount FROM \"transaction\" WHERE account_id = $1 ORDER BY id",
        )
        .bind(account_id)
        .fetch_all(&app.state.db)
        .await
        .unwrap();
        assert_eq!(rows.len(), 1, "one stored row before resolving hash {hash}");
        assert_eq!(rows[0].0, original_id);

        let pending = conflicts(&client, account_id).await;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["description"], label);
        assert_eq!(pending[0]["candidateTransactionIds"], json!([original_id]));
        let resolved = resolve_conflict(
            &client,
            account_id,
            pending[0]["id"].as_i64().unwrap(),
            json!({"resolution": "MERGE", "keepId": original_id}),
        )
        .await;
        assert_eq!(resolved["id"], original_id);
        let merchant_label = resolved["merchantLabel"].as_str().map(str::to_owned);
        assert_ne!(
            merchant_label.as_deref(),
            previous_merchant.as_deref(),
            "a MERGE changing the description refreshes the displayed merchant"
        );
        previous_merchant = merchant_label;

        let rows: Vec<(i64, String, String, Decimal)> = picsou::db::query_as(
            "SELECT id, external_id, description, amount FROM \"transaction\" WHERE account_id = $1 ORDER BY id",
        )
        .bind(account_id)
        .fetch_all(&app.state.db)
        .await
        .unwrap();
        assert_eq!(rows.len(), 1, "one row after resolving hash {hash}");
        assert_eq!(rows[0].0, original_id);
        assert_eq!(rows[0].1, "lbp_old_hash");
        assert_eq!(rows[0].2, label);
        assert_eq!(rows[0].3, d("-12.30"));
        assert_eq!(sync(&app, &client).await["pendingConflicts"], 0);
    }

    // A known identifier, including the original one after reverting the label, matches directly.
    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx(
        "old_hash",
        "2026-11-01",
        "-12.30",
        "ETIQUETTE TEMPORAIRE"
    )]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    assert_eq!(sync(&app, &client).await["pendingConflicts"], 0);
    let rows: Vec<(i64, String, String, Decimal)> = picsou::db::query_as(
        "SELECT id, external_id, description, amount FROM \"transaction\" WHERE account_id = $1 ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, original_id);
    assert_eq!(rows[0].2, "ETIQUETTE TEMPORAIRE");

    let aliases: Vec<(String, i64)> = picsou::db::query_as(
        "SELECT external_id, transaction_id FROM transaction_external_id_alias \
         WHERE account_id = $1 ORDER BY external_id",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        aliases,
        vec![
            ("lbp_mid_hash".into(), original_id),
            ("lbp_new_hash".into(), original_id),
            ("lbp_old_hash".into(), original_id),
        ]
    );
}

#[tokio::test]
async fn an_ambiguous_relabel_is_preserved_for_explicit_resolution() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([
        tx("a1", "2026-11-01", "-5.00", "CAFE"),
        tx("a2", "2026-11-01", "-5.00", "BUS"),
    ]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([
        tx("b1", "2026-11-01", "-5.00", "CAFE MODIFIE"),
        tx("b2", "2026-11-01", "-5.00", "BUS MODIFIE"),
    ]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["pendingConflicts"], 2);

    let rows: Vec<(String, String)> = picsou::db::query_as(
        "SELECT external_id, description FROM \"transaction\" ORDER BY external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            ("lbp_a1".into(), "CAFE".into()),
            ("lbp_a2".into(), "BUS".into()),
        ],
        "incoming relabels stay out of the ledger until resolved"
    );

    let account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_1001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pending = conflicts(&client, account_id).await;
    assert_eq!(pending.len(), 2);
    for conflict in &pending {
        let resolved = resolve_conflict(
            &client,
            account_id,
            conflict["id"].as_i64().unwrap(),
            json!({"resolution": "DISTINCT"}),
        )
        .await;
        assert!(resolved["id"].as_i64().is_some());
    }
    assert!(conflicts(&client, account_id).await.is_empty());

    let rows: Vec<(String, String)> = picsou::db::query_as(
        "SELECT external_id, description FROM \"transaction\" ORDER BY external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            ("lbp_a1".into(), "CAFE".into()),
            ("lbp_a2".into(), "BUS".into()),
            ("lbp_b1".into(), "CAFE MODIFIE".into()),
            ("lbp_b2".into(), "BUS MODIFIE".into()),
        ]
    );

    // Merge the two CAFE rows by hand, then sync with both the removed identifier and the kept
    // one in the payload: the explicitly merged alias must not recreate a duplicate or reopen a
    // conflict on the next unchanged statement.
    let ids: Vec<(String, i64)> = picsou::db::query_as(
        "SELECT external_id, id FROM \"transaction\" WHERE external_id IN ('lbp_a1', 'lbp_b1') \
         ORDER BY external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    let remove_id = ids[0].1;
    let keep_id = ids[1].1;
    let merged = client
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_id, "removeId": remove_id}))
        .send()
        .await;
    assert_eq!(merged.status, 200, "{}", merged.text());

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([
        tx("a1", "2026-11-01", "-5.00", "CAFE MODIFIE"),
        tx("b1", "2026-11-01", "-5.00", "CAFE MODIFIE"),
        tx("b2", "2026-11-01", "-5.00", "BUS MODIFIE"),
    ]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["pendingConflicts"], 0);

    let rows: Vec<(String, String)> = picsou::db::query_as(
        "SELECT external_id, description FROM \"transaction\" ORDER BY external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            ("lbp_a2".into(), "BUS".into()),
            ("lbp_b1".into(), "CAFE MODIFIE".into()),
            ("lbp_b2".into(), "BUS MODIFIE".into()),
        ]
    );
    let moved_alias: i64 = picsou::db::query_scalar(
        "SELECT transaction_id FROM transaction_external_id_alias WHERE external_id = 'lbp_a1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(moved_alias, keep_id);
}

#[tokio::test]
async fn two_same_amount_relabels_do_not_swap_the_stored_rows() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([
        tx("h1", "2026-11-01", "-5.00", "CAFE"),
        tx("h2", "2026-11-01", "-5.00", "BUS"),
    ]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    // The first operation becomes X, while the second takes the label CAFE that hashes to the
    // first operation's old id. Pairing by (date, amount) must not exchange the two stored rows.
    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([
        tx("h3", "2026-11-01", "-5.00", "X"),
        tx("h1", "2026-11-01", "-5.00", "CAFE"),
    ]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["pendingConflicts"], 1);

    let rows: Vec<(String, String)> = picsou::db::query_as(
        "SELECT external_id, description FROM \"transaction\" ORDER BY external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            ("lbp_h1".into(), "CAFE".into()),
            ("lbp_h2".into(), "BUS".into()),
        ],
        "the stored CAFE and BUS rows must keep their labels while X awaits review"
    );
    let account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_1001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pending = conflicts(&client, account_id).await;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["description"], "X");
    resolve_conflict(
        &client,
        account_id,
        pending[0]["id"].as_i64().unwrap(),
        json!({"resolution": "DISTINCT"}),
    )
    .await;
    let rows: Vec<(String, String)> = picsou::db::query_as(
        "SELECT external_id, description FROM \"transaction\" ORDER BY external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            ("lbp_h1".into(), "CAFE".into()),
            ("lbp_h2".into(), "BUS".into()),
            ("lbp_h3".into(), "X".into()),
        ]
    );
}

#[tokio::test]
async fn a_second_identical_purchase_on_the_same_day_is_imported_without_review() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("h1", "2026-11-01", "-1.20", "CB BOULANGERIE")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([
        tx("h1", "2026-11-01", "-1.20", "CB BOULANGERIE"),
        tx("h2", "2026-11-01", "-1.20", "CB BOULANGERIE"),
    ]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["pendingConflicts"], 0);

    let rows: Vec<(String, String, Decimal)> = picsou::db::query_as(
        "SELECT external_id, description, amount FROM \"transaction\" ORDER BY external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            ("lbp_h1".into(), "CB BOULANGERIE".into(), d("-1.20")),
            ("lbp_h2".into(), "CB BOULANGERIE".into(), d("-1.20")),
        ],
        "the unchanged matched row proves the new identical line is a second purchase"
    );
}

#[tokio::test]
async fn a_current_identifier_wins_over_an_alias_in_the_same_payload() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("h1", "2026-11-01", "-10.00", "ALPHA")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("h3", "2026-11-01", "-10.00", "BETA")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let second = sync(&app, &client).await;
    assert_eq!(second["syncStatus"], "SUCCESS");
    assert_eq!(second["pendingConflicts"], 1);

    let account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_1001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let row_id: i64 =
        picsou::db::query_scalar("SELECT id FROM \"transaction\" WHERE external_id = 'lbp_h1'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pending = conflicts(&client, account_id).await;
    assert_eq!(pending.len(), 1);
    resolve_conflict(
        &client,
        account_id,
        pending[0]["id"].as_i64().unwrap(),
        json!({"resolution": "MERGE", "keepId": row_id}),
    )
    .await;

    // Both the explicitly merged alias h3 and the current id h1 arrive; the payload puts the
    // alias first. The current id wins, the approved alias does not create a second row or a
    // new review conflict, and the unique index is preserved.
    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([
        tx("h3", "2026-11-01", "-10.00", "BETA"),
        tx("h1", "2026-11-01", "-10.00", "ALPHA"),
    ]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["pendingConflicts"], 0);
    assert!(conflicts(&client, account_id).await.is_empty());

    let rows: Vec<(String, String)> = picsou::db::query_as(
        "SELECT external_id, description FROM \"transaction\" ORDER BY external_id",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, vec![("lbp_h1".into(), "ALPHA".into())]);
    let alias_count: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM transaction_external_id_alias WHERE external_id IN ('lbp_h1', 'lbp_h3')",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(alias_count, 2);
}

#[tokio::test]
async fn conflict_resolution_refuses_an_unrelated_existing_row() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([
        tx("a1", "2026-11-01", "-5.00", "CAFE"),
        tx("a2", "2026-11-01", "-6.00", "BUS"),
    ]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("b1", "2026-11-01", "-5.00", "CAFE MODIFIE")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["pendingConflicts"], 1);
    let account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_1001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let unrelated_id: i64 =
        picsou::db::query_scalar("SELECT id FROM \"transaction\" WHERE external_id = 'lbp_a2'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pending = conflicts(&client, account_id).await;
    let response = client
        .post(&format!(
            "/api/accounts/{account_id}/transaction-conflicts/{}/resolve",
            pending[0]["id"].as_i64().unwrap()
        ))
        .json(&json!({"resolution": "MERGE", "keepId": unrelated_id}))
        .send()
        .await;
    assert_eq!(response.status, 400, "{}", response.text());
    assert_eq!(conflicts(&client, account_id).await.len(), 1);
    let desc: String =
        picsou::db::query_scalar("SELECT description FROM \"transaction\" WHERE id = $1")
            .bind(unrelated_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(desc, "BUS");

    // Disconnecting clears only the session; the pending review count stays visible.
    let cleared = client.delete("/api/lbp/session").send().await;
    assert_eq!(cleared.status, 200, "{}", cleared.text());
    let no_session = status(&client).await;
    assert_eq!(no_session["isActive"], false);
    assert_eq!(no_session["pendingConflicts"], 1);
}

#[tokio::test]
async fn distinct_card_conflict_applies_the_budget_exclusion_by_date() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-05", "-30.00", "CB PRLV")]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [
            tx("c1", "2026-11-05", "-12.34", "SHOP COPY"),
            tx("c0", "2026-11-01", "-5.00", "SHOP OLD"),
        ],
        "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current, card], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-05", "-30.00", "CB PRLV")]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [
            tx("c2", "2026-11-05", "-12.34", "SHOP COPY NEW"),
            tx("cx", "2026-11-01", "-5.00", "SHOP OLD NEW"),
        ],
        "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current, card], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["pendingConflicts"], 2);
    let card_account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_2001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pending = conflicts(&client, card_account_id).await;
    assert_eq!(pending.len(), 2);
    for conflict in &pending {
        resolve_conflict(
            &client,
            card_account_id,
            conflict["id"].as_i64().unwrap(),
            json!({"resolution": "DISTINCT"}),
        )
        .await;
    }
    let neutral: Vec<(String, bool)> = picsou::db::query_as(
        "SELECT external_id, budget_neutral FROM \"transaction\" \
         WHERE account_id = $1 AND external_id IN ('lbp_c2', 'lbp_cx') ORDER BY external_id",
    )
    .bind(card_account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        neutral,
        vec![("lbp_c2".into(), true), ("lbp_cx".into(), false)],
        "new purchases from the exclusion date stay out of budget; older ones keep counting"
    );
}

#[tokio::test]
async fn an_unlisted_zero_balance_account_clears_its_pending_conflicts_and_keeps_its_rows() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "0.00");
    current["transactions"] = json!([tx("a1", "2026-11-01", "-5.00", "CAFE")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "0.00");
    current["transactions"] = json!([tx("b1", "2026-11-01", "-5.00", "CAFE MODIFIE"),]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["pendingConflicts"], 1);

    sidecar.reset().await;
    let replacement = acct("1002", "LIVRET_A", Some("Livret A"), "10.00");
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [replacement], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["pendingConflicts"], 0);

    let account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_1001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(conflicts(&client, account_id).await.is_empty());
    let rows: Vec<String> = picsou::db::query_scalar(
        "SELECT external_id FROM \"transaction\" WHERE account_id = $1 ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, vec!["lbp_a1".to_owned()]);
}

#[tokio::test]
async fn an_aged_out_conflict_stays_reviewable_until_resolved() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-01", "-5.00", "CAFE")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("b1", "2026-11-01", "-5.00", "CAFE MODIFIE")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    assert_eq!(sync(&app, &client).await["pendingConflicts"], 1);

    // The next complete statement has aged the line out, but the account is still listed. The
    // unresolved movement must remain reviewable rather than disappearing with the feed.
    sidecar.reset().await;
    let current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["pendingConflicts"], 1);

    let account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_1001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let original_id: i64 =
        picsou::db::query_scalar("SELECT id FROM \"transaction\" WHERE external_id = 'lbp_a1'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pending = conflicts(&client, account_id).await;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["description"], "CAFE MODIFIE");
    assert_eq!(pending[0]["candidateTransactionIds"], json!([original_id]));
    let resolved = resolve_conflict(
        &client,
        account_id,
        pending[0]["id"].as_i64().unwrap(),
        json!({"resolution": "MERGE", "keepId": original_id}),
    )
    .await;
    assert_eq!(resolved["id"], original_id);
    assert_eq!(sync(&app, &client).await["pendingConflicts"], 0);
}

#[tokio::test]
async fn resolving_an_unlisted_nonzero_account_conflict_serializes_with_sync() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-01", "-5.00", "CAFE")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("b1", "2026-11-01", "-5.00", "CAFE MODIFIE")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    assert_eq!(sync(&app, &client).await["pendingConflicts"], 1);

    let account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_1001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let original_id: i64 =
        picsou::db::query_scalar("SELECT id FROM \"transaction\" WHERE external_id = 'lbp_a1'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pending = conflicts(&client, account_id).await;
    let conflict_id = pending[0]["id"].as_i64().unwrap();

    sidecar.reset().await;
    let replacement = acct("1002", "LIVRET_A", Some("Livret A"), "10.00");
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [replacement], "unsupported": []}),
    )
    .await;
    let (synced, resolved) = tokio::join!(
        async {
            let queued = client.post("/api/lbp/sync").send().await;
            assert_eq!(queued.status, 202, "{}", queued.text());
            settle(&app).await;
            status(&client).await
        },
        client
            .post(&format!(
                "/api/accounts/{account_id}/transaction-conflicts/{conflict_id}/resolve"
            ))
            .json(&json!({"resolution": "MERGE", "keepId": original_id}))
            .send(),
    );
    assert_eq!(synced["syncStatus"], "SUCCESS");
    assert_eq!(synced["pendingConflicts"], 0);
    assert!(
        resolved.status == 200 || resolved.status == 404,
        "{}",
        resolved.text()
    );
    assert!(conflicts(&client, account_id).await.is_empty());
    let balance: Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
            .bind(account_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(balance, d("0"));
}

#[tokio::test]
async fn distinct_card_conflict_uses_the_latest_snapshot_current_accounts() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-05", "-30.00", "CB PRLV")]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [tx("c1", "2026-11-05", "-12.34", "SHOP COPY")],
        "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current, card], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    // Next complete snapshot lists the card but no checking account: sync clears the cutoff
    // and closes the old checking account, so a later DISTINCT must clear the cutoff too.
    sidecar.reset().await;
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [
            tx("c2", "2026-11-05", "-12.34", "SHOP COPY NEW"),
        ],
        "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [card], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["pendingConflicts"], 1);
    let card_account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_2001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pending = conflicts(&client, card_account_id).await;
    assert_eq!(pending.len(), 1);
    resolve_conflict(
        &client,
        card_account_id,
        pending[0]["id"].as_i64().unwrap(),
        json!({"resolution": "DISTINCT"}),
    )
    .await;
    let neutral: Vec<(String, bool)> = picsou::db::query_as(
        "SELECT external_id, budget_neutral FROM \"transaction\" \
         WHERE account_id = $1 AND external_id IN ('lbp_c1', 'lbp_c2') ORDER BY external_id",
    )
    .bind(card_account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        neutral,
        vec![("lbp_c1".into(), false), ("lbp_c2".into(), false)],
        "without a listed current account the card purchases count normally, as in sync"
    );
}

#[tokio::test]
async fn distinct_card_conflict_ignores_a_soft_deleted_current_account() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-05", "-30.00", "CB PRLV")]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [tx("c1", "2026-11-05", "-12.34", "SHOP COPY")],
        "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current, card], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-05", "-30.00", "CB PRLV")]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [
            tx("c2", "2026-11-05", "-12.34", "SHOP COPY NEW"),
        ],
        "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current, card], "unsupported": []}),
    )
    .await;
    let st = sync(&app, &client).await;
    assert_eq!(st["pendingConflicts"], 1);
    let current_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_1001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    picsou::db::query("UPDATE account SET deleted_at = now() WHERE id = $1")
        .bind(current_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let card_account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_2001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let pending = conflicts(&client, card_account_id).await;
    assert_eq!(pending.len(), 1);
    resolve_conflict(
        &client,
        card_account_id,
        pending[0]["id"].as_i64().unwrap(),
        json!({"resolution": "DISTINCT"}),
    )
    .await;
    let neutral: Vec<(String, bool)> = picsou::db::query_as(
        "SELECT external_id, budget_neutral FROM \"transaction\" \
         WHERE account_id = $1 AND external_id IN ('lbp_c1', 'lbp_c2') ORDER BY external_id",
    )
    .bind(card_account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        neutral,
        vec![("lbp_c1".into(), false), ("lbp_c2".into(), false)],
        "a soft-deleted current account no longer feeds the card budget cutoff"
    );
}

#[tokio::test]
async fn conflict_merge_refuses_a_different_date_or_amount_on_a_peer_loan_linked_row() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("h1", "2026-01-08", "-5.00", "CAFE")]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_1001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let row_id: i64 =
        picsou::db::query_scalar("SELECT id FROM \"transaction\" WHERE external_id = 'lbp_h1'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    picsou::db::query(
        "INSERT INTO transaction_external_id_alias (account_id, transaction_id, external_id) \
         VALUES ($1, $2, 'lbp_h1_alias')",
    )
    .bind(account_id)
    .bind(row_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    let linked = client
        .post("/api/peer-loans/from-transaction")
        .json(&json!({"transactionId": row_id, "beneficiary": "Alice"}))
        .send()
        .await;
    assert_eq!(linked.status, 201, "{}", linked.text());

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([
        tx("h1", "2026-01-08", "-5.00", "CAFE"),
        tx("h1_alias", "2026-01-09", "-6.00", "CAFE MODIFIE"),
    ]);
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current], "unsupported": []}),
    )
    .await;
    assert_eq!(sync(&app, &client).await["pendingConflicts"], 1);
    let pending = conflicts(&client, account_id).await;
    let response = client
        .post(&format!(
            "/api/accounts/{account_id}/transaction-conflicts/{}/resolve",
            pending[0]["id"].as_i64().unwrap()
        ))
        .json(&json!({"resolution": "MERGE", "keepId": row_id}))
        .send()
        .await;
    assert_eq!(response.status, 400, "{}", response.text());
    assert_eq!(
        response.json()["detail"],
        "A peer-loan-linked transaction cannot take a different date or amount"
    );
    let stored: (String, Decimal) =
        picsou::db::query_as("SELECT description, amount FROM \"transaction\" WHERE id = $1")
            .bind(row_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(stored, ("CAFE".into(), d("-5.00")));
    assert_eq!(conflicts(&client, account_id).await.len(), 1);
}

#[tokio::test]
async fn conflict_merge_recomputes_card_budget_after_a_date_change() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-05", "-30.00", "CB PRLV")]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [tx("c1", "2026-11-05", "-12.34", "SHOP COPY")],
        "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current, card], "unsupported": []}),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let card_account_id: i64 =
        picsou::db::query_scalar("SELECT id FROM account WHERE external_account_id = 'lbp_2001'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let row_id: i64 =
        picsou::db::query_scalar("SELECT id FROM \"transaction\" WHERE external_id = 'lbp_c1'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    picsou::db::query(
        "INSERT INTO transaction_external_id_alias (account_id, transaction_id, external_id) \
         VALUES ($1, $2, 'lbp_c1_alias')",
    )
    .bind(card_account_id)
    .bind(row_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    sidecar.reset().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-05", "-30.00", "CB PRLV")]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [
            tx("c1", "2026-11-05", "-12.34", "SHOP COPY"),
            tx("c1_alias", "2026-11-01", "-12.34", "SHOP OLDER"),
        ],
        "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({"accounts": [current, card], "unsupported": []}),
    )
    .await;
    assert_eq!(sync(&app, &client).await["pendingConflicts"], 1);
    let pending = conflicts(&client, card_account_id).await;
    let resolved = resolve_conflict(
        &client,
        card_account_id,
        pending[0]["id"].as_i64().unwrap(),
        json!({"resolution": "MERGE", "keepId": row_id}),
    )
    .await;
    assert_eq!(resolved["budgetNeutral"], false);
    let neutral: bool =
        picsou::db::query_scalar("SELECT budget_neutral FROM \"transaction\" WHERE id = $1")
            .bind(row_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(
        !neutral,
        "a card row moved before the cutoff counts in the budget again"
    );
}

#[tokio::test]
async fn an_immediate_debit_cards_lines_leave_the_budget_and_the_current_accounts_stay() {
    let sidecar = MockServer::start().await;
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-11-01", "-12.34", "CB SHOP")]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [tx("c1", "2026-11-01", "-12.34", "SHOP")], "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [current, card], "unsupported": [] }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let rows: Vec<(String, bool)> = picsou::db::query_as(
        "SELECT description, budget_neutral FROM \"transaction\" ORDER BY description",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, vec![("CB SHOP".into(), false), ("SHOP".into(), true)]);
}

#[tokio::test]
async fn an_immediate_debit_cards_lines_leave_the_budget_only_where_every_current_account_has_rows()
{
    let sidecar = MockServer::start().await;
    // The bank does not say which one the card draws on: it may be the one read from 2026-01-20.
    let mut current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    current["transactions"] = json!([tx("a1", "2026-01-20", "-30.00", "PRLV SYNTHETIC")]);
    let mut other = acct("1003", "CURRENT_ACCOUNT", Some("CCP joint"), "100.00");
    other["transactions"] = json!([tx("b1", "2026-01-01", "-5.00", "PRLV OTHER")]);
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [
            tx("c1", "2026-01-10", "-12.34", "SHOP EARLY"),
            tx("c2", "2026-01-25", "-8.00", "SHOP LATE")
        ],
        "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [current, other, card], "unsupported": [] }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let rows: Vec<(String, bool)> = picsou::db::query_as(
        "SELECT description, budget_neutral FROM \"transaction\" \
         WHERE description LIKE 'SHOP%' ORDER BY description",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![("SHOP EARLY".into(), false), ("SHOP LATE".into(), true)]
    );
}

#[tokio::test]
async fn an_immediate_debit_cards_lines_keep_counting_without_a_current_account_in_the_import() {
    let sidecar = MockServer::start().await;
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [tx("c1", "2026-11-01", "-12.34", "SHOP")], "snapshotComplete": true
    });
    let savings = acct("1002", "LIVRET_A", Some("Livret A"), "5000.00");
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [savings, card], "unsupported": [] }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let neutral: bool = picsou::db::query_scalar(
        "SELECT budget_neutral FROM \"transaction\" WHERE description = 'SHOP'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert!(!neutral);
}

#[tokio::test]
async fn an_immediate_debit_cards_lines_keep_counting_beside_a_current_account_deleted_here() {
    let sidecar = MockServer::start().await;
    let current = acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "100.00");
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [current.clone()], "unsupported": [] }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    picsou::db::query("UPDATE account SET deleted_at = now()")
        .execute(&app.state.db)
        .await
        .unwrap();
    sidecar.reset().await;
    let card = json!({
        "externalId": "2001", "kind": "CARD", "name": "Carte Visa", "balance": "0",
        "currency": "EUR", "cardNature": "IMMEDIATE_DEBIT",
        "transactions": [tx("c1", "2026-11-01", "-12.34", "SHOP")], "snapshotComplete": true
    });
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [current, card], "unsupported": [] }),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let neutral: bool = picsou::db::query_scalar(
        "SELECT budget_neutral FROM \"transaction\" WHERE description = 'SHOP'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert!(!neutral);
}

#[tokio::test]
async fn invalid_snapshots_fail_whole_and_recovery_marks_in_flight_failed() {
    let bad_snapshots = [
        json!({ "accounts": [], "unsupported": [] }),
        json!({ "accounts": [acct("1", "UNKNOWN_KIND", Some("X"), "10")], "unsupported": [] }),
        json!({ "accounts": [acct("1", "CURRENT_ACCOUNT", Some("A"), "10"), acct("1", "LIVRET_A", Some("B"), "10")], "unsupported": [] }),
        json!({ "accounts": [{ "externalId": "1", "kind": "CURRENT_ACCOUNT", "name": "A", "balance": "10", "currency": "USD", "transactions": [], "snapshotComplete": true }], "unsupported": [] }),
        json!({ "accounts": [{ "externalId": "1", "kind": "CARD", "name": "C", "balance": "12.00", "currency": "EUR", "cardNature": "DEFERRED_DEBIT", "transactions": [], "snapshotComplete": true }], "unsupported": [] }),
        json!({ "accounts": [{ "externalId": "1", "kind": "CURRENT_ACCOUNT", "name": "A", "balance": "10", "currency": "EUR", "transactions": [], "snapshotComplete": false }], "unsupported": [] }),
    ];
    for snap in bad_snapshots {
        let sidecar = MockServer::start().await;
        answer(&sidecar, "/accounts", snap).await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        store_lbp_session(&app, member_id, "plain-state").await;

        let st = sync(&app, &client).await;
        assert_eq!(st["syncStatus"], "FAILED");
        assert_eq!(st["lastSyncError"], "UPSTREAM_FORMAT_CHANGED");
        assert_eq!(count(&app, "SELECT count(*) FROM account").await, 0);
    }

    // Recovery runner marks QUEUED/RUNNING sessions FAILED with INTERNAL_ERROR.
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let id = store_lbp_session(&app, member_id, "plain-state").await;
    picsou::db::query("UPDATE lbp_session SET sync_status = 'RUNNING' WHERE id = $1")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let recovered = lbp::recover_interrupted_syncs(&app.state).await.unwrap();
    assert_eq!(recovered, 1);
    let st = status(&client).await;
    assert_eq!(st["syncStatus"], "FAILED");
    assert_eq!(st["lastSyncError"], "INTERNAL_ERROR");

    // On-demand resync_reporting returns SkippedNotConnected when inactive/missing, or NeedsReauth on expired session.
    fail(
        &sidecar,
        "/accounts",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    let after_expired = sync(&app, &client).await;
    assert_eq!(after_expired["isActive"], false);
    assert_eq!(after_expired["lastSyncError"], "SESSION_EXPIRED");
    let sched = lbp::resync_reporting(&app.state, member_id).await;
    assert_eq!(sched.status, SyncStatus::NeedsReauth);
    let _ = Mock::given(method("GET"))
        .and(path("/unused"))
        .respond_with(ResponseTemplate::new(200));
    let _ = n("0");
}

#[tokio::test]
async fn last_successful_sync_survives_expiry_without_leaking_to_another_member() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    let (other, second) = member(&app, "another").await;
    store_lbp_session(&app, owner, "saved").await;
    store_lbp_session(&app, second, "second").await;
    answer(
        &sidecar,
        "/accounts",
        json!({
            "accounts":[acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "10")], "unsupported":[]
        }),
    )
    .await;
    let first = sync(&app, &client).await;
    assert_eq!(first["syncStatus"], "SUCCESS");
    assert!(first["lastSuccessfulSyncAt"].is_string());
    assert_eq!(first["lastSuccessfulSyncAt"], first["lastSyncCompletedAt"]);

    app.clock.advance(Duration::from_secs(120));
    sidecar.reset().await;
    fail(
        &sidecar,
        "/accounts",
        401,
        json!({"detail":"SESSION_EXPIRED"}),
    )
    .await;
    let expired = sync(&app, &client).await;
    assert_eq!(expired["isActive"], false);
    assert_eq!(
        expired["lastSuccessfulSyncAt"],
        first["lastSuccessfulSyncAt"]
    );
    assert_ne!(expired["lastSyncCompletedAt"], first["lastSyncCompletedAt"]);
    let failed_first_import = sync(&app, &other).await;
    assert_eq!(failed_first_import["syncStatus"], "FAILED");
    assert!(failed_first_import.get("lastSuccessfulSyncAt").is_none());
}

#[tokio::test]
async fn an_unlisted_account_closes_at_zero_whatever_its_provider_label() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [acct("1001", "CURRENT_ACCOUNT", Some("CCP"), "10.00")], "unsupported": [] }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_lbp_session(&app, member_id, "plain-state").await;
    seed_relabelled(&app, member_id, "lbp_gone", "Livret", "SAVINGS", false).await;
    seed_relabelled(
        &app,
        member_id,
        "lbp_kept_by_hand",
        "Prêt",
        "PEER_LOAN",
        true,
    )
    .await;

    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(
        balances(&app).await,
        vec![
            ("lbp_1001".into(), d("10")),
            ("lbp_gone".into(), d("0")),
            ("lbp_kept_by_hand".into(), d("50")),
        ]
    );
}
