use super::*;

const SELECTION: &str = "/api/cic/selection";

async fn choices(client: &Client) -> Value {
    let reply = client.get(SELECTION).send().await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    reply.json()
}

fn select(view: &Value, suffixes: &[&str]) -> Value {
    let accounts: Vec<_> = view["accounts"].as_array().unwrap().iter().map(|item| {
        json!({"id":item["id"], "selected":suffixes.contains(&item["lastFour"].as_str().unwrap())})
    }).collect();
    let mut payload = json!({"bank":view["bank"], "accounts":accounts});
    if let Some(revision) = view.get("revision") {
        payload["revision"] = revision.clone();
    }
    payload
}

async fn refresh(bank: &MockServer, app: &TestApp, client: &Client, accounts: Vec<Value>) {
    bank.reset().await;
    answer(
        bank,
        "/accounts/listing",
        listing(accounts, &["CHECKING", "SAVINGS"]),
    )
    .await;
    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(app).await;
    assert_eq!(status(client).await["syncStatus"], "SUCCESS");
}

fn current(id: &str, balance: &str) -> Value {
    let mut row = account(id, "CHECKING", balance);
    row["name"] = json!("Compte courant");
    row
}

async fn saved(app: &TestApp, member_id: i64) -> Vec<(i64, Decimal, bool)> {
    picsou::db::query_as("SELECT id, current_balance, hidden FROM account WHERE member_id = $1 AND deleted_at IS NULL ORDER BY id")
        .bind(member_id).fetch_all(&app.state.db).await.unwrap()
}

#[tokio::test]
async fn the_first_selection_omits_absent_fields_and_accepts_unchanged_accounts() {
    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    store_with_credentials(&app, id, "s").await;
    seed_account(&app, id, "cic_0001", "Livret", "CHECKING", "CIC", false).await;
    let before = saved(&app, id).await;
    let view = choices(&client).await;
    assert!(view.get("revision").is_none());
    assert!(view.get("previewExpiresInMs").is_none());
    let item = &view["accounts"][0];
    assert!(item.get("lastFour").is_none());
    assert_eq!(item["selected"], true);
    conflict(&client, &json!({"bank":"CIC","accounts":[]})).await;
    let payload = json!({"bank":"CIC","accounts":[{"id":item["id"],"selected":true}]});
    assert_eq!(
        client.put(SELECTION).json(&payload).send().await.status,
        204
    );
    assert!(choices(&client).await["revision"].is_string());
    conflict(&client, &payload).await;
    assert_eq!(saved(&app, id).await, before);
    assert!(bank.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_existing_connection_can_opt_in_after_a_failed_first_listing() {
    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    store_with_credentials(&app, id, "s").await;
    answer(&bank, "/accounts/listing", listing(vec![], &["CHECKING"])).await;
    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;
    assert_eq!(status(&client).await["syncStatus"], "FAILED");

    let view = choices(&client).await;
    assert!(view.get("revision").is_none());
    assert_eq!(view["accounts"], json!([]));
    let payload = select(&view, &[]);
    let requests = bank.received_requests().await.unwrap().len();
    assert_eq!(
        client.put(SELECTION).json(&payload).send().await.status,
        204
    );
    conflict(&client, &payload).await;
    assert_eq!(bank.received_requests().await.unwrap().len(), requests);

    refresh(&bank, &app, &client, vec![current("12340001", "10")]).await;
    let preview = choices(&client).await;
    assert!(preview["revision"].is_string());
    assert_eq!(preview["accounts"][0]["isNew"], true);
    assert_eq!(preview["accounts"][0]["selected"], false);
    assert!(saved(&app, id).await.is_empty());
}

#[tokio::test]
async fn a_mobile_login_previews_new_accounts_and_never_imports_an_unchecked_one() {
    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    answer(
        &bank,
        "/initiate",
        json!({"processId":"choice", "mfaRequired":true, "mfaType":"APP_PUSH"}),
    )
    .await;
    answer(&bank, "/complete", json!({"sessionState":"cm-state"})).await;
    answer(
        &bank,
        "/accounts/listing",
        listing(
            vec![current("1234567801", "10"), current("1234567802", "20")],
            &["CHECKING"],
        ),
    )
    .await;
    let login = client.post("/api/cic/auth/initiate")
        .json(&json!({"bank":CREDIT_MUTUEL, "login":LOGIN, "password":"secret", "selectAccounts":true})).send().await;
    assert_eq!(login.status, 200);
    assert_eq!(
        client
            .post("/api/cic/auth/complete")
            .json(&json!({"processId":"choice"}))
            .send()
            .await
            .status,
        200
    );
    settle(&app).await;
    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
    assert!(saved(&app, id).await.is_empty());
    assert_eq!(
        count(&app, "SELECT count(*) FROM balance_snapshot").await,
        0
    );
    let view = choices(&client).await;
    assert_eq!(view["bank"], CREDIT_MUTUEL);
    assert!(!view.to_string().contains("12345678"));
    assert_eq!(view["accounts"].as_array().unwrap().len(), 2);
    assert!(
        view["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["selected"] == false && r["isNew"] == true)
    );
    let payload = select(&view, &["7801"]);
    let calls = bank.received_requests().await.unwrap().len();
    let result = client.put(SELECTION).json(&payload).send().await;
    assert_eq!(result.status, 204, "{}", result.text());
    assert_eq!(bank.received_requests().await.unwrap().len(), calls);
    let rows = saved(&app, id).await;
    assert_eq!(rows.len(), 1);
    let first = rows[0].0;
    assert_eq!(rows[0], (first, d("10"), false));
    assert_eq!(
        count(&app, "SELECT count(*) FROM balance_snapshot").await,
        1
    );
    assert_eq!(
        client.put(SELECTION).json(&payload).send().await.status,
        409
    );
    refresh(
        &bank,
        &app,
        &client,
        vec![
            current("1234567801", "11"),
            current("1234567802", "22"),
            current("1234567803", "33"),
        ],
    )
    .await;
    assert_eq!(saved(&app, id).await, [(first, d("11"), false)]);
    let view = choices(&client).await;
    assert_eq!(view["accounts"].as_array().unwrap().len(), 3);
    assert_eq!(
        client
            .put(SELECTION)
            .json(&select(&view, &["7801", "7803"]))
            .send()
            .await
            .status,
        204
    );
    let rows = saved(&app, id).await;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].1, d("33"));
}

#[tokio::test]
async fn a_paused_legacy_account_keeps_its_id_balance_and_history_even_when_absent() {
    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    store_credentials(
        &app,
        id,
        "cm",
        json!({"login":LOGIN,"password":"secret","bank":CREDIT_MUTUEL}),
    )
    .await;
    seed_account(
        &app,
        id,
        "cic_55550001",
        "Joint",
        "CHECKING",
        "Crédit Mutuel",
        false,
    )
    .await;
    seed_account(
        &app,
        id,
        "cic_55550002",
        "Other",
        "CHECKING",
        "Crédit Mutuel",
        false,
    )
    .await;
    seed_account(
        &app,
        id,
        "cic_cic_55550002",
        "CIC",
        "CHECKING",
        "CIC",
        false,
    )
    .await;
    let rows = saved(&app, id).await;
    let (first, paused, other) = (rows[0].0, rows[1].0, rows[2].0);
    let yesterday = app.state.clock.today().pred_opt().unwrap();
    picsou::db::query("INSERT INTO balance_snapshot (account_id,date,balance,invested_amount,source) VALUES ($1,$2,42,0,'MANUAL')")
        .bind(paused).bind(yesterday).execute(&app.state.db).await.unwrap();
    let view = choices(&client).await;
    assert_eq!(view["accounts"].as_array().unwrap().len(), 2);
    assert!(
        view["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["selected"] == true)
    );
    assert_eq!(
        client
            .put(SELECTION)
            .json(&select(&view, &["0001"]))
            .send()
            .await
            .status,
        204
    );
    for accounts in [
        vec![current("55550001", "13"), current("55550002", "99")],
        vec![current("55550001", "13")],
    ] {
        refresh(&bank, &app, &client, accounts).await;
        assert_eq!(
            saved(&app, id).await,
            [
                (first, d("13"), false),
                (paused, d("50"), true),
                (other, d("50"), false)
            ]
        );
    }
    // The nightly job must not turn a frozen balance into made-up daily history.
    picsou::jobs::scheduler::daily_snapshots(&app.state)
        .await
        .unwrap();
    let history: Vec<Decimal> =
        picsou::db::query_scalar("SELECT balance FROM balance_snapshot WHERE account_id=$1")
            .bind(paused)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(history, [d("42")]);
    let again = choices(&client).await;
    assert_eq!(
        client
            .put(SELECTION)
            .json(&select(&again, &["0001", "0002"]))
            .send()
            .await
            .status,
        204
    );
    refresh(
        &bank,
        &app,
        &client,
        vec![current("55550001", "14"), current("55550002", "80")],
    )
    .await;
    assert_eq!(
        saved(&app, id).await,
        [
            (first, d("14"), false),
            (paused, d("80"), false),
            (other, d("50"), false)
        ]
    );
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM balance_snapshot WHERE balance=42"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn a_valuation_started_by_hand_cannot_write_after_a_paused_account_changes_back() {
    use picsou::ledger::accounts;
    use picsou::ledger::snapshots::{NewSnapshot, insert_daily_if_tracked};

    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    store_with_credentials(&app, id, "s").await;
    refresh(&bank, &app, &client, vec![current("12340001", "10")]).await;
    let pause = select(&choices(&client).await, &[]);
    assert_eq!(client.put(SELECTION).json(&pause).send().await.status, 204);
    let account_id = saved(&app, id).await[0].0;
    let key = "cic_cic_12340001";
    keep_by_hand(&app, &client, key).await;
    let db = &app.state.db;
    let manual = accounts::get_or_throw(db, account_id, id).await.unwrap();
    assert!(manual.is_kept_by_hand());
    let now = app.state.clock.now();
    let today = app.state.clock.today();
    let snapshot = NewSnapshot::derived(account_id, today, d("7"), Decimal::ZERO);

    // A valuation is valid while the account is kept by hand, even with a pause.
    let mut previous = snapshot.clone();
    previous.date = today.pred_opt().unwrap();
    assert_eq!(
        insert_daily_if_tracked(db, &manual, &previous, now)
            .await
            .unwrap(),
        1
    );

    // Simulate the account form changing the type between valuation and insert.
    edit_account(&app, &client, key, "CHECKING", None).await;
    let current = accounts::get_or_throw(db, account_id, id).await.unwrap();
    assert!(!current.is_kept_by_hand());
    assert_eq!(
        insert_daily_if_tracked(db, &manual, &snapshot, now)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        insert_daily_if_tracked(db, &current, &snapshot, now)
            .await
            .unwrap(),
        0
    );
    let day = picsou::ledger::snapshots::find_by_account_and_date(db, account_id, today)
        .await
        .unwrap();
    assert!(day.is_none());
}

async fn preview_without_mfa(bank: &MockServer, app: &TestApp, client: &Client) {
    answer(
        bank,
        "/initiate",
        json!({"sessionState":"s", "mfaRequired":false}),
    )
    .await;
    answer(
        bank,
        "/accounts/listing",
        listing(
            vec![current("12340001", "10.51"), current("12340002", "20")],
            &["CHECKING"],
        ),
    )
    .await;
    let result = client
        .post("/api/cic/auth/initiate")
        .json(&json!({"login":LOGIN,"password":"secret","selectAccounts":true}))
        .send()
        .await;
    assert_eq!(result.status, 200);
    settle(app).await;
    assert_eq!(status(client).await["syncStatus"], "SUCCESS");
}

async fn conflict(client: &Client, payload: &Value) {
    let reply = client.put(SELECTION).json(payload).send().await;
    assert_eq!(reply.status, 409, "{}", reply.text());
    assert_eq!(reply.json()["code"], "CIC_SELECTION_CHANGED");
}

#[tokio::test]
async fn proposals_are_bound_to_this_member_bank_and_listing_and_expire_in_ten_minutes() {
    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    let (other, other_id) = member(&app, "bob").await;
    preview_without_mfa(&bank, &app, &client).await;
    let view = choices(&client).await;
    assert_eq!(view["bank"], "CIC");
    assert_eq!(view["previewExpiresInMs"], 600_000);
    assert_eq!(view["accounts"][0]["balanceEur"], n("10.51"));
    let payload = select(&view, &["0001"]);
    assert!(choices(&other).await.is_null());
    conflict(&other, &payload).await;
    store_with_credentials(&app, other_id, "other").await;
    assert_eq!(choices(&other).await["accounts"], json!([]));
    conflict(&other, &payload).await;
    let mut wrong = payload.clone();
    wrong["bank"] = json!(CREDIT_MUTUEL);
    conflict(&client, &wrong).await;
    let mut duplicate = payload.clone();
    duplicate["accounts"][1]["id"] = duplicate["accounts"][0]["id"].clone();
    conflict(&client, &duplicate).await;
    let mut unknown = payload.clone();
    unknown["accounts"][1]["id"] = json!("new-99");
    conflict(&client, &unknown).await;
    assert_eq!(choices(&client).await, view);
    app.clock.advance(std::time::Duration::from_secs(600));
    conflict(&client, &payload).await;
    let expired = choices(&client).await;
    assert_eq!(expired["accounts"], json!([]));
    assert!(expired.get("previewExpiresInMs").is_none());
    assert!(saved(&app, id).await.is_empty());
    assert!(saved(&app, other_id).await.is_empty());
}

#[tokio::test]
async fn a_failed_commit_keeps_the_same_proposals_for_retry_without_extending_expiry() {
    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    preview_without_mfa(&bank, &app, &client).await;
    let view = choices(&client).await;
    let payload = select(&view, &["0001"]);

    // Defer the failure until COMMIT, after the account and revision writes.
    for sql in [
        "CREATE UNIQUE INDEX test_revision ON cic_account_selection (revision)",
        "CREATE TABLE held_revision (revision VARCHAR(36) REFERENCES cic_account_selection(revision) \
         DEFERRABLE INITIALLY DEFERRED)",
        "INSERT INTO held_revision SELECT revision FROM cic_account_selection",
    ] {
        picsou::db::query(sql).execute(&app.state.db).await.unwrap();
    }
    let failed = client.put(SELECTION).json(&payload).send().await;
    assert!(!failed.status.is_success());
    assert!(saved(&app, id).await.is_empty());
    app.clock.advance(std::time::Duration::from_secs(60));
    let retry = choices(&client).await;
    assert_eq!(retry["revision"], view["revision"]);
    assert_eq!(retry["accounts"], view["accounts"]);
    assert_eq!(retry["previewExpiresInMs"], 540_000);

    picsou::db::query("DELETE FROM held_revision")
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        client.put(SELECTION).json(&payload).send().await.status,
        204
    );
    let remaining = choices(&client).await;
    assert_eq!(remaining["previewExpiresInMs"], 540_000);
    assert_eq!(remaining["accounts"].as_array().unwrap().len(), 2);
    assert_eq!(saved(&app, id).await.len(), 1);
}

#[tokio::test]
async fn a_failed_refresh_or_disconnect_invalidates_unaccepted_balances() {
    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    preview_without_mfa(&bank, &app, &client).await;
    let payload = select(&choices(&client).await, &["0001"]);
    bank.reset().await;
    answer(&bank, "/accounts/listing", listing(vec![], &["CHECKING"])).await;
    assert_eq!(client.post("/api/cic/sync").send().await.status, 202);
    settle(&app).await;
    assert_eq!(status(&client).await["syncStatus"], "FAILED");
    conflict(&client, &payload).await;
    assert_eq!(choices(&client).await["accounts"], json!([]));
    refresh(&bank, &app, &client, vec![current("12340001", "11")]).await;
    let recent = select(&choices(&client).await, &["0001"]);
    assert_eq!(client.delete("/api/cic/session").send().await.status, 204);
    assert!(choices(&client).await.is_null());
    conflict(&client, &recent).await;
    assert!(saved(&app, id).await.is_empty());
}

#[tokio::test]
async fn pausing_keeps_recurring_payments_from_another_visible_copy_in_the_budget() {
    use picsou::ledger::{model::NewTransaction, transactions};
    use picsou::testing::epoch;

    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    store_with_credentials(&app, id, "s").await;
    insert_account(&app, id, "cic_12340001", "CHECKING", "10").await;
    seed_account(&app, id, "other", "Other", "CHECKING", "Other", true).await;
    let accounts = saved(&app, id).await;
    let (original, copy) = (accounts[0].0, accounts[1].0);
    let payment = async |account, date: &str, label: &str| {
        let mut row = NewTransaction::new(account, date.parse().unwrap(), label, d("-30"));
        row.counterparty = Some(label.to_owned());
        transactions::insert(&app.state.db, &row, epoch())
            .await
            .unwrap();
    };

    // The single copy of the quarterly payment must be linked before the pause.
    for date in ["2025-04-20", "2025-07-20", "2025-10-20"] {
        payment(original, date, "WATER").await;
    }
    let detected = client.post("/api/recurring/detect").send().await;
    assert_eq!(detected.json(), json!({"detected": 1}));
    payment(copy, "2025-10-22", "WATER").await;
    // The monthly series becomes regular only after one of its copies is hidden.
    for date in ["2025-10-05", "2025-11-05", "2025-12-05", "2026-01-05"] {
        for account in [original, copy] {
            payment(account, date, "GYM").await;
        }
    }
    let pause = select(&choices(&client).await, &[]);
    let mut stale = pause.clone();
    stale["revision"] = json!("stale");
    conflict(&client, &stale).await;
    let linked: i64 = picsou::db::query_scalar(
        "SELECT COUNT(*) FROM \"transaction\" WHERE account_id = $1 AND recurring_series_id IS NOT NULL",
    )
    .bind(copy)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(linked, 0, "a stale form cannot trigger detection");
    assert_eq!(client.put(SELECTION).json(&pause).send().await.status, 204);
    let series = client.get("/api/recurring").send().await.json();
    let mut labels: Vec<_> = series
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["label"].as_str().unwrap())
        .collect();
    labels.sort_unstable();
    assert_eq!(labels, ["GYM", "WATER"]);
    assert!(bank.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn pausing_everything_survives_disconnect_and_respects_manual_visibility() {
    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    store_with_credentials(&app, id, "s").await;
    seed_account(&app, id, "cic_12340001", "Livret", "CHECKING", "CIC", false).await;
    seed_account(&app, id, "cic_12340002", "Manual", "CHECKING", "CIC", true).await;
    picsou::db::query("UPDATE account SET hidden=TRUE WHERE member_id=$1 AND is_manual=FALSE")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let before = saved(&app, id).await;
    let view = choices(&client).await;
    assert_eq!(view["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(
        client
            .put(SELECTION)
            .json(&select(&view, &[]))
            .send()
            .await
            .status,
        204
    );
    assert_eq!(client.delete("/api/cic/session").send().await.status, 204);
    store_with_credentials(&app, id, "replacement").await;
    refresh(
        &bank,
        &app,
        &client,
        vec![
            current("12340001", "15"),
            current("12340002", "20"),
            current("12340003", "32"),
        ],
    )
    .await;
    assert_eq!(saved(&app, id).await, before);
    let list = choices(&client).await;
    assert_eq!(list["accounts"].as_array().unwrap().len(), 2);
    assert_eq!(list["accounts"][0]["selected"], false);
    // Showing a paused account does not resume imports. Resuming restores
    // its original hidden state even after this separate visibility edit.
    let visibility = format!("/api/accounts/{}/visibility", before[0].0);
    let shown = client
        .put(&visibility)
        .json(&json!({"hidden":false}))
        .send()
        .await;
    assert_eq!(shown.status, 200);
    assert!(!saved(&app, id).await[0].2);
    assert_eq!(choices(&client).await["accounts"][0]["selected"], false);
    assert_eq!(
        client
            .put(SELECTION)
            .json(&select(&list, &["0001"]))
            .send()
            .await
            .status,
        204
    );
    refresh(&bank, &app, &client, vec![current("12340001", "16")]).await;
    assert_eq!(
        saved(&app, id).await,
        [(before[0].0, d("16"), true), before[1]]
    );
}

#[tokio::test]
async fn competing_saves_and_last_account_removal_never_replay_the_same_approval() {
    let bank = MockServer::start().await;
    let app = app_with_sidecar(URL, &bank).await;
    let (client, id) = admin(&app).await;
    preview_without_mfa(&bank, &app, &client).await;
    let view = choices(&client).await;
    let (a, b) = tokio::join!(
        client.put(SELECTION).json(&select(&view, &["0001"])).send(),
        client.put(SELECTION).json(&select(&view, &["0002"])).send(),
    );
    let mut statuses = [a.status.as_u16(), b.status.as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, [204, 409]);
    let rows = saved(&app, id).await;
    assert_eq!(rows.len(), 1);
    let path = format!("/api/accounts/{}", rows[0].0);
    let pause = select(&choices(&client).await, &[]);
    let (save, delete) = tokio::join!(
        client.put(SELECTION).json(&pause).send(),
        client.delete(&path).send(),
    );
    assert!(matches!(save.status.as_u16(), 204 | 409), "{}", save.text());
    assert_eq!(delete.status, 204, "{}", delete.text());
    assert!(saved(&app, id).await.is_empty());
    assert!(choices(&client).await.is_null());
    conflict(&client, &pause).await;
}
