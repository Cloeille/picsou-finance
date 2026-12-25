//! BnpController and BnpSyncService over HTTP, the sidecar stubbed: strict keypad login for
//! BNP Paribas and Hello bank!, SMS code vs app approval, separate rate-limit buckets,
//! securities accounts, IBAN adoption, closing unlisted accounts, and session rotation.

use std::time::Duration;

use picsou::connectors::bnp;
use picsou::ledger::sidecar::{SidecarBank, SyncStatus};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::MockServer;

use super::support::{
    admin, answer, app_with_sidecar, balances, check_kept_by_hand, count, d, edit_account, fail,
    member, n, seed_account, seed_relabelled, session_of, settle, store_session,
};

const URL: &str = "BNP_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Bnp;
const KEYS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const IBAN: &str = "FR7630006000011234567890189";

fn keypad_body(process_id: &str, keys: &[&str], columns: i32, expires: i32) -> Value {
    json!({
        "processId": process_id,
        "keypad": { "keys": keys, "columns": columns },
        "expiresInSeconds": expires,
    })
}

fn acct(
    id: &str,
    kind: &str,
    name: &str,
    balance: &str,
    cash: Option<&str>,
    iban: Option<&str>,
    positions: Vec<Value>,
) -> Value {
    json!({
        "externalId": id, "kind": kind, "name": name, "balance": n(balance),
        "cashBalance": cash.map(n), "currency": "EUR", "iban": iban,
        "transactions": [], "positions": positions, "snapshotComplete": true
    })
}

fn pos(isin: &str, label: &str, qty: &str, value: &str, pnl: Option<&str>) -> Value {
    json!({
        "isin": isin, "label": label, "quantity": n(qty), "value": n(value),
        "pnl": pnl.map(n)
    })
}

async fn status(client: &picsou::testing::Client) -> Value {
    client.get("/api/bnp/status").send().await.json()
}

async fn sync(app: &picsou::testing::TestApp, client: &picsou::testing::Client) -> Value {
    let queued = client.post("/api/bnp/sync").send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(app).await;
    status(client).await
}

#[tokio::test]
async fn strict_validation_refuses_malformed_bodies_before_calling_sidecar() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    for body in [
        json!({ "customerId": "12ab" }),
        json!({ "customerId": "123456" }),
        json!({ "customerId": "12345678901" }),
        json!({ "customerId": "1234567890", "brand": "other" }),
        json!({ "customerId": "1234567890", "password": "secret" }),
        json!({ "customerId": 1234567890 }),
        json!([]),
    ] {
        assert_eq!(
            client
                .post("/api/bnp/auth/initiate")
                .json(&body)
                .send()
                .await
                .status,
            400,
            "initiate {body}"
        );
    }
    for body in [
        json!({ "processId": "p", "positions": [0, 1, 2, 3, 4] }),
        json!({ "processId": "p", "positions": [0, 1, 2, 3, 4, 10] }),
        json!({ "processId": "p", "positions": [0, 1, 2, 3, 4, -1] }),
        json!({ "processId": "p", "positions": [0, 1, 2, 3, 4, "5"] }),
        json!({ "processId": "p", "positions": [0, 1, 2, 3, 4, 5], "code": "123456" }),
        json!({ "positions": [0, 1, 2, 3, 4, 5] }),
    ] {
        assert_eq!(
            client
                .post("/api/bnp/auth/keypad")
                .json(&body)
                .send()
                .await
                .status,
            400,
            "keypad {body}"
        );
    }
    assert_eq!(
        client
            .post("/api/bnp/auth/complete")
            .json(&json!({ "processId": "p", "code": "12ab" }))
            .send()
            .await
            .status,
        400
    );
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_keypad_that_is_not_five_columns_wide_or_not_ten_distinct_digits_is_refused() {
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
            .post("/api/bnp/auth/initiate")
            .json(&json!({ "customerId": "1234567890" }))
            .send()
            .await;
        assert_eq!(res.status, 422);
        assert_eq!(res.json()["code"], "KEYPAD_CHANGED");
    }
}

#[tokio::test]
async fn sms_login_allows_retrying_a_mistyped_code_and_app_approval_takes_no_code() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/initiate", keypad_body("sms-1", &KEYS, 5, 300)).await;
    answer(&sidecar, "/keypad", json!({ "status": "CODE_REQUIRED" })).await;
    fail(
        &sidecar,
        "/complete",
        401,
        json!({ "detail": "INVALID_OTP" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let (other, _) = member(&app, "dominique").await;

    let init = client
        .post("/api/bnp/auth/initiate")
        .json(&json!({ "customerId": "1234567890", "brand": "hellobank" }))
        .send()
        .await;
    assert_eq!(init.status, 200, "{}", init.text());
    assert_eq!(init.header("cache-control"), Some("no-store"));

    // Another member cannot use the attempt.
    assert_eq!(
        other
            .post("/api/bnp/auth/keypad")
            .json(&json!({ "processId": "sms-1", "positions": [0, 1, 2, 3, 4, 5] }))
            .send()
            .await
            .json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );

    let kp = client
        .post("/api/bnp/auth/keypad")
        .json(&json!({ "processId": "sms-1", "positions": [0, 1, 2, 3, 4, 5] }))
        .send()
        .await;
    assert_eq!(kp.status, 200);
    assert_eq!(kp.json()["status"], "CODE_REQUIRED");

    // Omitting the SMS code fails with INVALID_OTP without calling sidecar.
    let no_code = client
        .post("/api/bnp/auth/complete")
        .json(&json!({ "processId": "sms-1" }))
        .send()
        .await;
    assert_eq!(no_code.status, 422);
    assert_eq!(no_code.json()["code"], "INVALID_OTP");

    // A wrong SMS code returns INVALID_OTP and keeps the attempt alive for another try.
    let wrong = client
        .post("/api/bnp/auth/complete")
        .json(&json!({ "processId": "sms-1", "code": "000000" }))
        .send()
        .await;
    assert_eq!(wrong.status, 422);
    assert_eq!(wrong.json()["code"], "INVALID_OTP");

    // Succeeding on the second try stores the session and queues the first sync.
    sidecar.reset().await;
    answer(&sidecar, "/complete", json!({ "sessionState": "jar-1" })).await;
    answer(
        &sidecar,
        "/accounts",
        json!({
            "brand": "hellobank",
            "accounts": [acct("c1", "CURRENT_ACCOUNT", "Compte", "10.00", None, None, vec![])],
            "unsupported": []
        }),
    )
    .await;
    let ok = client
        .post("/api/bnp/auth/complete")
        .json(&json!({ "processId": "sms-1", "code": "123456" }))
        .send()
        .await;
    assert_eq!(ok.status, 200, "{}", ok.text());
    settle(&app).await;
    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    let provider: String = picsou::db::query_scalar("SELECT provider FROM account LIMIT 1")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(provider, "Hello bank!");
}

#[tokio::test]
async fn separate_rate_limit_buckets_isolate_initiate_keypad_and_code() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/initiate", keypad_body("p1", &KEYS, 5, 300)).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    // 3 initiates allowed, 4th is 429 with Retry-After.
    for _ in 0..3 {
        assert_eq!(
            client
                .post("/api/bnp/auth/initiate")
                .json(&json!({ "customerId": "1234567890" }))
                .send()
                .await
                .status,
            200
        );
    }
    let fourth = client
        .post("/api/bnp/auth/initiate")
        .json(&json!({ "customerId": "1234567890" }))
        .send()
        .await;
    assert_eq!(fourth.status, 429);
    assert!(fourth.header("retry-after").is_some());

    // Exhausted initiate bucket does not block keypad (5 allowed, 6th is 429).
    for _ in 0..5 {
        let res = client
            .post("/api/bnp/auth/keypad")
            .json(&json!({ "processId": "unknown", "positions": [0, 1, 2, 3, 4, 5] }))
            .send()
            .await;
        assert_eq!(res.status, 422);
    }
    assert_eq!(
        client
            .post("/api/bnp/auth/keypad")
            .json(&json!({ "processId": "unknown", "positions": [0, 1, 2, 3, 4, 5] }))
            .send()
            .await
            .status,
        429
    );

    // Exhausted keypad bucket does not block code attempts (10 allowed, 11th is 429).
    // App-approval completes (without code) do not spend the code bucket.
    for _ in 0..12 {
        assert_eq!(
            client
                .post("/api/bnp/auth/complete")
                .json(&json!({ "processId": "unknown" }))
                .send()
                .await
                .status,
            422
        );
    }
    for _ in 0..10 {
        assert_eq!(
            client
                .post("/api/bnp/auth/complete")
                .json(&json!({ "processId": "unknown", "code": "000000" }))
                .send()
                .await
                .status,
            422
        );
    }
    assert_eq!(
        client
            .post("/api/bnp/auth/complete")
            .json(&json!({ "processId": "unknown", "code": "000000" }))
            .send()
            .await
            .status,
        429
    );
}

#[tokio::test]
async fn a_bnp_ledger_is_not_back_propagated_because_the_feed_is_not_proven_complete() {
    let mut account = acct("c1", "CURRENT_ACCOUNT", "Compte", "100", None, None, vec![]);
    account["transactions"] = json!([
        { "externalId": "op-1", "date": "2026-01-13", "description": "CB BOULANGERIE", "amount": n("-10") }
    ]);
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "brand": "bnp", "accounts": [account], "unsupported": [] }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;

    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(
        count(&app, "SELECT count(*) FROM \"transaction\"").await,
        1,
        "the movement is imported for Budget"
    );
    let dates: Vec<String> =
        picsou::db::query_scalar("SELECT date::text FROM balance_snapshot ORDER BY date")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        dates,
        vec!["2026-01-15".to_owned()],
        "bnp_ is off the allow-list: only today's point is written"
    );
}

#[tokio::test]
async fn sync_imports_products_securities_rotates_jar_adopts_verified_iban_and_closes_removed() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({
            "brand": "bnp",
            "accounts": [
                acct("c1", "CURRENT_ACCOUNT", "Compte", "1200.50", None, Some(IBAN), vec![]),
                acct("l1", "LOAN", "Pret", "-10000.00", None, None, vec![]),
                acct("av1", "ASSURANCE_VIE", "Contrat AV", "9000.00", None, None, vec![]),
                acct("pea1", "PEA", "PEA", "1500.00", Some("500.00"), None, vec![
                    pos("FR0000000001", "Action A", "10", "800.00", Some("100.00")),
                    pos("FR0000000002", "Action B", "5", "200.00", None),
                ]),
            ],
            "unsupported": [{ "externalId": "t1", "familyCode": "3" }],
            "sessionState": "rotated-jar"
        }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;
    // Seed an existing Enable Banking Hello bank account with the same valid IBAN (adopted, not duplicated).
    let eb_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, iban, external_account_id, is_manual, color, created_at) \
         VALUES ($1, 'Hello bank', 'CHECKING', 'Hello bank', 'EUR', 100, $2, 'eb-id', false, '#6366f1', now()) RETURNING id",
    )
    .bind(member_id)
    .bind(IBAN)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    // Seed a previously imported BNP savings account that is no longer listed -> closed at 0.
    let gone_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, is_manual, color, created_at) \
         VALUES ($1, 'Old Livret', 'SAVINGS', 'BNP Paribas', 'EUR', 800, 'bnp_gone', false, '#6366f1', now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    // Seed an account that turned unsupported -> must NOT be closed.
    let unsup_id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, currency, current_balance, external_account_id, is_manual, color, created_at) \
         VALUES ($1, 'Turned Unsup', 'SAVINGS', 'BNP Paribas', 'EUR', 700, 'bnp_t1', false, '#6366f1', now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS");
    assert_eq!(st["unsupportedCount"], 1);
    assert_eq!(st["unsupported"][0]["externalId"], "t1");

    // Cookie jar rotated.
    let row = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&row.session_state).unwrap(),
        "rotated-jar"
    );

    // Enable Banking account adopted in place.
    let adopted: (String, Decimal) = picsou::db::query_as(
        "SELECT external_account_id, current_balance FROM account WHERE id = $1",
    )
    .bind(eb_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(adopted, ("bnp_c1".into(), d("1200.50")));

    // Loan stored as positive liability.
    let loan_bal: Decimal = picsou::db::query_scalar(
        "SELECT current_balance FROM account WHERE external_account_id = 'bnp_l1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(loan_bal, d("10000.00"));

    // PEA has cashBalance + 2 holdings.
    let pea_cash: Option<Decimal> = picsou::db::query_scalar(
        "SELECT cash_balance FROM account WHERE external_account_id = 'bnp_pea1'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(pea_cash, Some(d("500.00")));
    assert_eq!(count(&app, "SELECT count(*) FROM account_holding").await, 2);
    let isins: Vec<(String, Option<String>)> =
        picsou::db::query_as("SELECT name, isin FROM account_holding ORDER BY name")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        isins,
        vec![
            ("Action A".into(), Some("FR0000000001".into())),
            ("Action B".into(), Some("FR0000000002".into())),
        ]
    );

    // Unlisted BNP account closed at 0; unsupported account kept intact.
    let gone_bal: Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
            .bind(gone_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(gone_bal, d("0"));
    let unsup_bal: Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
            .bind(unsup_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(unsup_bal, d("700"));
}

#[tokio::test]
async fn an_unreadable_securities_account_keeps_its_values_and_does_not_stop_the_others() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;
    let snapshot = |current: &str, pea: Value| {
        json!({ "brand": "bnp", "unsupported": [], "accounts": [
            acct("cc1", "CURRENT_ACCOUNT", "Current", current, None, None, vec![]),
            pea,
        ] })
    };
    let line = || vec![pos("FR0000000001", "Fund", "10", "1000.00", None)];
    let readable = acct(
        "pea1",
        "PEA",
        "PEA",
        "1500.00",
        Some("500.00"),
        None,
        line(),
    );
    answer(&sidecar, "/accounts", snapshot("100.00", readable)).await;
    let st = sync(&app, &client).await;
    assert_eq!(st["syncStatus"], "SUCCESS", "{st}");
    assert_eq!(st["unsupportedCount"], 0);

    let mut incomplete = acct("pea1", "PEA", "PEA", "0.00", None, None, vec![]);
    incomplete["snapshotComplete"] = json!(false);
    let unreconciled = acct(
        "pea1",
        "PEA",
        "PEA",
        "9000.00",
        Some("500.00"),
        None,
        line(),
    );
    // Read, but unusable: a securities account always states its cash.
    let without_cash = acct("pea1", "PEA", "PEA", "1500.00", None, None, line());
    for (current, pea) in [
        ("200.00", incomplete),
        ("300.00", unreconciled),
        ("400.00", without_cash),
    ] {
        sidecar.reset().await;
        answer(&sidecar, "/accounts", snapshot(current, pea)).await;

        let st = sync(&app, &client).await;

        assert_eq!(st["syncStatus"], "SUCCESS", "{st}");
        assert_eq!(st["unsupported"][0]["familyCode"], "PEA");
        assert_eq!(
            balances(&app).await,
            [
                ("bnp_cc1".to_owned(), d(current)),
                ("bnp_pea1".to_owned(), d("1500.00")),
            ]
        );
        assert_eq!(count(&app, "SELECT count(*) FROM account_holding").await, 1);
    }
}

#[tokio::test]
async fn invalid_snapshots_refuse_whole_and_expired_session_reports_needs_reauth() {
    let cases = [
        (
            json!({ "brand": "bnp", "accounts": [acct("pea1", "PEA", "PEA", "1500.00", Some("500.00"), None, vec![pos("FR0000000001", "A", "10", "100.00", None)])], "unsupported": [] }),
            "PORTFOLIO_INCOMPLETE",
        ),
        (
            json!({ "brand": "bnp", "accounts": [acct("av1", "ASSURANCE_VIE", "AV", "9000.00", None, None, vec![pos("FR0000000001", "S", "1", "9000.00", None)])], "unsupported": [] }),
            "INVALID_DATA",
        ),
        (
            json!({ "brand": "bnp", "accounts": [acct("x1", "SOMETHING_NEW", "N", "10.00", None, None, vec![])], "unsupported": [] }),
            "UPSTREAM_FORMAT_CHANGED",
        ),
        (
            json!({ "brand": "bnp", "accounts": [acct("s1", "LIVRET_A", "L", "-5.00", None, None, vec![])], "unsupported": [] }),
            "INVALID_DATA",
        ),
    ];
    for (body, expected_code) in cases {
        let sidecar = MockServer::start().await;
        answer(&sidecar, "/accounts", body).await;
        let app = app_with_sidecar(URL, &sidecar).await;
        let (client, member_id) = admin(&app).await;
        store_session(&app, BANK, member_id, "plain-state").await;

        let st = sync(&app, &client).await;
        assert_eq!(st["syncStatus"], "FAILED");
        assert_eq!(st["lastSyncError"], expected_code);
        assert_eq!(count(&app, "SELECT count(*) FROM account").await, 0);
    }

    // Expired session -> inactive + NeedsReauth on scheduled resync.
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/accounts",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;

    let st = sync(&app, &client).await;
    assert_eq!(st["isActive"], false);
    assert_eq!(st["lastSyncError"], "SESSION_EXPIRED");
    let sched = bnp::resync_reporting(&app.state, member_id).await;
    assert_eq!(sched.status, SyncStatus::NeedsReauth);

    // Pending login eviction sweeps expired attempts.
    sidecar.reset().await;
    answer(&sidecar, "/initiate", keypad_body("p-stale", &KEYS, 5, 30)).await;
    assert_eq!(
        client
            .post("/api/bnp/auth/initiate")
            .json(&json!({ "customerId": "1234567890" }))
            .send()
            .await
            .status,
        200
    );
    app.clock.advance(Duration::from_secs(31));
    bnp::evict_expired_pending_logins(&app.state);
    assert_eq!(
        client
            .post("/api/bnp/auth/keypad")
            .json(&json!({ "processId": "p-stale", "positions": [0, 1, 2, 3, 4, 5] }))
            .send()
            .await
            .json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
}

#[tokio::test]
async fn webview_endpoints_are_desktop_only_and_drive_full_sync_on_desktop() {
    // Web/Docker mode (PICSOU_DESKTOP unset): status omits webviewLoginSupported and routes 404.
    let sidecar = MockServer::start().await;
    let web_app = app_with_sidecar(URL, &sidecar).await;
    let (web_client, _) = admin(&web_app).await;
    let web_st = status(&web_client).await;
    assert!(web_st.get("webviewLoginSupported").is_none());
    assert_eq!(
        web_client
            .post("/api/bnp/webview/start")
            .json(&json!({ "brand": "bnp" }))
            .send()
            .await
            .status,
        404
    );

    // Desktop mode (PICSOU_DESKTOP=true): status advertises webviewLoginSupported = true.
    let desktop_app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("PICSOU_DESKTOP", "true")
        .spawn()
        .await;
    let (client, member_id) = admin(&desktop_app).await;
    let (other, _) = member(&desktop_app, "other-member").await;
    assert_eq!(status(&client).await["webviewLoginSupported"], true);

    // Invalid brand is rejected before calling the bridge.
    assert_eq!(
        client
            .post("/api/bnp/webview/start")
            .json(&json!({ "brand": "unknown" }))
            .send()
            .await
            .status,
        400
    );

    answer(
        &sidecar,
        "/webview/start",
        json!({ "processId": "wv-1", "status": "WAITING_LOGIN" }),
    )
    .await;
    let started = client
        .post("/api/bnp/webview/start")
        .json(&json!({ "brand": "bnp" }))
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());
    assert_eq!(started.header("cache-control"), Some("no-store"));
    assert_eq!(started.json()["processId"], "wv-1");

    // Another member cannot poll or cancel the attempt.
    assert_eq!(
        other
            .get("/api/bnp/webview/status/wv-1")
            .send()
            .await
            .json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    assert_eq!(
        other
            .post("/api/bnp/webview/cancel/wv-1")
            .send()
            .await
            .json()["cancelled"],
        false
    );

    // Bridge reports WAITING_LOGIN, then FETCHING, then DONE with sessionState.
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/webview/status/wv-1"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(json!({ "status": "WAITING_LOGIN" })),
        )
        .up_to_n_times(1)
        .mount(&sidecar)
        .await;
    assert_eq!(
        client
            .get("/api/bnp/webview/status/wv-1")
            .send()
            .await
            .json()["status"],
        "WAITING_LOGIN"
    );

    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/webview/status/wv-1"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({
            "status": "DONE",
            "sessionState": "desktop-jar-1"
        })))
        .mount(&sidecar)
        .await;
    answer(
        &sidecar,
        "/accounts",
        json!({
            "brand": "bnp",
            "accounts": [acct("w1", "CURRENT_ACCOUNT", "Compte WebView", "250.00", None, None, vec![])],
            "unsupported": [],
            "sessionState": "desktop-jar-1"
        }),
    )
    .await;

    let done = client.get("/api/bnp/webview/status/wv-1").send().await;
    assert_eq!(done.status, 200, "{}", done.text());
    let done_json = done.json();
    assert_eq!(done_json["status"], "SYNCING");
    // Session state is never echoed back to the browser.
    assert!(done_json.get("sessionState").is_none());

    settle(&desktop_app).await;
    let final_st = status(&client).await;
    assert_eq!(final_st["isActive"], true);
    assert_eq!(final_st["syncStatus"], "SUCCESS");
    assert_eq!(final_st["webviewLoginSupported"], true);

    let row = session_of(&desktop_app, BANK, member_id).await.unwrap();
    assert_eq!(
        desktop_app
            .state
            .crypto
            .decrypt(&row.session_state)
            .unwrap(),
        "desktop-jar-1"
    );

    // Cancel flow removes pending login and calls bridge cancel.
    sidecar.reset().await;
    answer(
        &sidecar,
        "/webview/start",
        json!({ "processId": "wv-2", "status": "WAITING_LOGIN" }),
    )
    .await;
    answer(
        &sidecar,
        "/webview/cancel/wv-2",
        json!({ "cancelled": true }),
    )
    .await;
    assert_eq!(
        client
            .post("/api/bnp/webview/start")
            .json(&json!({ "brand": "hellobank" }))
            .send()
            .await
            .status,
        200
    );
    let cancelled = client.post("/api/bnp/webview/cancel/wv-2").send().await;
    assert_eq!(cancelled.status, 200);
    assert_eq!(cancelled.json()["cancelled"], true);
    assert_eq!(
        client
            .get("/api/bnp/webview/status/wv-2")
            .send()
            .await
            .json()["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
}

#[tokio::test]
async fn complete_auth_rejects_a_webview_attempt_without_deleting_it() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/webview/start",
        json!({ "processId": "wv-live", "status": "WAITING_LOGIN" }),
    )
    .await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/webview/status/wv-live"))
        .respond_with(
            wiremock::ResponseTemplate::new(200)
                .set_body_json(json!({ "status": "WAITING_LOGIN" })),
        )
        .mount(&sidecar)
        .await;
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("PICSOU_DESKTOP", "true")
        .spawn()
        .await;
    let (client, _) = admin(&app).await;

    let started = client
        .post("/api/bnp/webview/start")
        .json(&json!({ "brand": "bnp" }))
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());

    let rejected = client
        .post("/api/bnp/auth/complete")
        .json(&json!({ "processId": "wv-live" }))
        .send()
        .await;
    assert_eq!(rejected.status, 422, "{}", rejected.text());
    assert_eq!(rejected.json()["code"], "AUTH_ATTEMPT_EXPIRED");

    let calls: Vec<String> = sidecar
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.url.path().to_owned())
        .collect();
    assert!(
        !calls.iter().any(|p| p == "/complete"),
        "complete_auth must not call /complete for a WebView processId, saw {calls:?}"
    );

    let polled = client.get("/api/bnp/webview/status/wv-live").send().await;
    assert_eq!(polled.status, 200, "{}", polled.text());
    assert_eq!(polled.json()["status"], "WAITING_LOGIN");
}

#[tokio::test]
async fn webview_status_poll_racing_a_disconnect_returns_expired_not_syncing() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/webview/start",
        json!({ "processId": "wv-disconnect", "status": "WAITING_LOGIN" }),
    )
    .await;
    let in_flight = std::sync::Arc::new(tokio::sync::Notify::new());
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/webview/status/wv-disconnect"))
        .respond_with(super::support::DelayedNotify {
            in_flight: in_flight.clone(),
            delay: Duration::from_millis(300),
            body: json!({ "status": "DONE", "sessionState": "desktop-jar-race" }),
        })
        .mount(&sidecar)
        .await;
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("PICSOU_DESKTOP", "true")
        .spawn()
        .await;
    let (client, member_id) = admin(&app).await;

    assert_eq!(
        client
            .post("/api/bnp/webview/start")
            .json(&json!({ "brand": "bnp" }))
            .send()
            .await
            .status,
        200
    );

    let (polled, disconnected) = tokio::join!(
        client.get("/api/bnp/webview/status/wv-disconnect").send(),
        async {
            tokio::time::timeout(Duration::from_secs(5), in_flight.notified())
                .await
                .expect("status poll reached bridge");
            client.delete("/api/bnp/session").send().await
        }
    );

    assert_eq!(disconnected.status, 200, "{}", disconnected.text());
    assert_eq!(polled.status, 422, "{}", polled.text());
    assert_eq!(polled.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn start_webview_racing_a_disconnect_cancels_the_opened_bank_window() {
    let sidecar = MockServer::start().await;
    let in_flight = std::sync::Arc::new(tokio::sync::Notify::new());
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path("/webview/start"))
        .respond_with(super::support::DelayedNotify {
            in_flight: in_flight.clone(),
            delay: Duration::from_millis(300),
            body: json!({ "processId": "wv-race-cancel", "status": "WAITING_LOGIN" }),
        })
        .mount(&sidecar)
        .await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path("/webview/cancel/wv-race-cancel"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(json!({ "cancelled": true })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("PICSOU_DESKTOP", "true")
        .spawn()
        .await;
    let (client, _) = admin(&app).await;

    let (started, disconnected) = tokio::join!(
        client
            .post("/api/bnp/webview/start")
            .json(&json!({ "brand": "bnp" }))
            .send(),
        async {
            tokio::time::timeout(Duration::from_secs(5), in_flight.notified())
                .await
                .expect("start_webview reached bridge");
            client.delete("/api/bnp/session").send().await
        }
    );

    assert_eq!(disconnected.status, 200, "{}", disconnected.text());
    assert_eq!(started.status, 422, "{}", started.text());
    assert_eq!(started.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    sidecar.verify().await;

    // Disconnecting while a WebView login is already pending also cancels it on the bridge.
    sidecar.reset().await;
    answer(
        &sidecar,
        "/webview/start",
        json!({ "processId": "wv-open-cancel", "status": "WAITING_LOGIN" }),
    )
    .await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path("/webview/cancel/wv-open-cancel"))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_json(json!({ "cancelled": true })),
        )
        .expect(1)
        .mount(&sidecar)
        .await;
    assert_eq!(
        client
            .post("/api/bnp/webview/start")
            .json(&json!({ "brand": "bnp" }))
            .send()
            .await
            .status,
        200
    );
    assert_eq!(client.delete("/api/bnp/session").send().await.status, 200);
    sidecar.verify().await;
}

#[tokio::test]
async fn verified_cookie_renewal_survives_failed_collection_for_both_brands() {
    for (brand, domain) in [
        ("bnp", "mabanque.bnpparibas"),
        ("hellobank", "www.hellobank.fr"),
    ] {
        super::support::check_cookie_renewal(BANK, URL, "/accounts", Some(brand), domain).await;
    }
}

#[tokio::test]
async fn a_rejected_snapshot_keeps_the_renewal_for_the_next_daily_import() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    let (_, other) = member(&app, "another").await;
    store_session(&app, BANK, owner, "original").await;
    store_session(&app, BANK, other, "unrelated").await;
    let scheduler = &app.state.jobs.catch_up;
    scheduler.tick(Some(&app.state)).await;
    settle(&app).await;

    answer(
        &sidecar,
        "/accounts",
        json!({
            "brand":"hellobank", "accounts":[], "sessionState":"replacement"
        }),
    )
    .await;
    let failed = sync(&app, &client).await;
    assert_eq!(failed["lastSyncError"], "PORTFOLIO_INCOMPLETE");
    assert_eq!(failed["isActive"], true);
    assert_eq!(count(&app, "SELECT count(*) FROM account").await, 0);
    let unchanged = session_of(&app, BANK, other).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&unchanged.session_state).unwrap(),
        "unrelated"
    );
    let stored = session_of(&app, BANK, owner).await.unwrap();
    assert_ne!(stored.session_state, "replacement");

    // Only the replacement works on the following day. A fresh login, or a
    // request on behalf of the other member, must not satisfy this mock.
    sidecar.reset().await;
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path("/accounts"))
        .and(wiremock::matchers::body_json(json!({"sessionState":"replacement"})))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({
            "brand":"hellobank", "accounts":[acct("new1", "CURRENT_ACCOUNT", "Compte", "45", None, None, vec![])]
        })))
        .mount(&sidecar).await;
    app.clock.advance(Duration::from_secs(24 * 60 * 60));
    scheduler.tick(Some(&app.state)).await;
    settle(&app).await;
    assert_eq!(
        status(&app.login_admin().await).await["syncStatus"],
        "SUCCESS"
    );
    let calls = sidecar.received_requests().await.unwrap();
    assert_eq!(calls.len(), 2);
    assert!(calls.iter().all(|r| r.url.path() == "/accounts"));
    let imported: Vec<i64> = picsou::db::query_scalar("SELECT member_id FROM account")
        .fetch_all(&app.state.db)
        .await
        .unwrap();
    assert_eq!(imported, vec![owner]);
}

#[tokio::test]
async fn editing_the_provider_does_not_hide_an_account_from_its_banks_sync() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;
    let livret = |id: &str| acct(id, "LIVRET_A", "Livret", "80.00", None, None, vec![]);
    let snapshots = [
        ("hellobank", vec![livret("hello")]),
        ("bnp", vec![livret("kept"), livret("gone")]),
        ("bnp", vec![livret("kept")]),
    ];
    for (brand, accounts) in snapshots {
        sidecar.reset().await;
        answer(
            &sidecar,
            "/accounts",
            json!({ "brand": brand, "accounts": accounts, "unsupported": [] }),
        )
        .await;
        assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
        // The other bank's name would hand the account to its sync, and a blank hides it from both.
        if brand == "hellobank" {
            let provider =
                edit_account(&app, &client, "bnp_hello", "LIVRET_A", Some("BNP Paribas")).await;
            assert_eq!(provider, "Hello bank!");
        } else {
            let provider = edit_account(&app, &client, "bnp_gone", "LIVRET_A", None).await;
            assert_eq!(provider, "BNP Paribas");
        }
    }

    assert_eq!(
        balances(&app).await,
        vec![
            ("bnp_gone".into(), d("0")),
            ("bnp_hello".into(), d("80")),
            ("bnp_kept".into(), d("80")),
        ]
    );
}

#[tokio::test]
async fn an_unlisted_manual_account_keeps_its_balance() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "brand": "bnp", "accounts": [
            acct("c1", "CURRENT_ACCOUNT", "Compte", "10.00", None, None, vec![])
        ], "unsupported": [] }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;
    seed_account(
        &app,
        member_id,
        "bnp_kept_by_hand",
        "Prêt",
        "PEER_LOAN",
        "BNP Paribas",
        true,
    )
    .await;

    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(
        balances(&app).await,
        vec![
            ("bnp_c1".into(), d("10")),
            ("bnp_kept_by_hand".into(), d("50")),
        ]
    );
}

#[tokio::test]
async fn an_account_already_relabelled_takes_its_banks_name_back() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    seed_relabelled(&app, member_id, "bnp_old", "Livret", "LIVRET_A", false).await;

    let provider = edit_account(&app, &client, "bnp_old", "LIVRET_A", Some("BNP Paribas")).await;

    assert_eq!(provider, "BNP Paribas");
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let mut account = acct("c1", "CURRENT_ACCOUNT", "Compte", "100", None, None, vec![]);
    account["transactions"] = json!([
        { "externalId": "op-1", "date": "2026-01-13", "description": "CB BOULANGERIE", "amount": n("-10") }
    ]);
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "brand": "bnp", "accounts": [account], "unsupported": [] }),
    )
    .await;
    check_kept_by_hand(BANK, URL, "/api/bnp", &sidecar, "bnp_c1").await;
}
