//! Several Caisse d'Epargne and Banque Populaire connections per member (V185): a new identifier
//! adds a connection, a known one replaces its own, a sync queues every active connection, the
//! status is their aggregate and a disconnect removes one connection or all of them. A forgotten
//! identifier still finds its connection, a partly refused sync is still accepted and a disconnect
//! that removes nothing leaves the pending logins alone.

use std::collections::HashSet;
use std::sync::Arc;

use picsou::connectors::sidecar::jobs::Pool;
use picsou::ledger::sidecar::{SidecarBank, SourceSyncResult, SyncStatus};
use picsou::sync::member_sync::resync_for_user;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use wiremock::MockServer;

use super::caisse_epargne::{account, keypad, mount_keypad_and_complete, positions};
use super::support::{admin, answer, app_with_sidecar, count, fail, member, settle, store_session};
use picsou::testing::{Client, TestApp};

const CE: SidecarBank = SidecarBank::CaisseEpargne;
const CE_BASE: &str = "/api/caisse-epargne";
const BP_BASE: &str = "/api/banque-populaire";
/// More than the window of the per-IP sign-in budget, so a test can sign in more than three times.
const SIGN_IN_WINDOW: std::time::Duration = std::time::Duration::from_secs(16 * 60);

/// Lets the sign-in budget refill and signs the admin in again, the old session having expired.
async fn past_the_sign_in_window(app: &TestApp) -> Client {
    app.clock.advance(SIGN_IN_WINDOW);
    app.login_admin().await
}

async fn ce_app(sidecar: &MockServer) -> (TestApp, Client, i64) {
    let app = app_with_sidecar("CAISSE_EPARGNE_AUTH_URL", sidecar).await;
    let (client, member_id) = admin(&app).await;
    (app, client, member_id)
}

async fn mount_login(sidecar: &MockServer) {
    answer(
        sidecar,
        "/initiate",
        json!({ "processId": "p-1", "keypad": keypad(10), "expiresInSeconds": 120 }),
    )
    .await;
    mount_keypad_and_complete(sidecar).await;
}

/// The three login steps with this initiate body; panics unless the login is stored.
async fn connect(client: &Client, base: &str, body: Value) {
    let started = client
        .post(&format!("{base}/auth/initiate"))
        .json(&body)
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());
    let clicked = client
        .post(&format!("{base}/auth/keypad"))
        .json(&positions())
        .send()
        .await;
    assert_eq!(clicked.status, 200, "{}", clicked.text());
    let completed = client
        .post(&format!("{base}/auth/complete"))
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await;
    assert_eq!(completed.status, 200, "{}", completed.text());
}

async fn sessions(client: &Client, base: &str) -> Vec<Value> {
    let response = client.get(&format!("{base}/sessions")).send().await;
    assert_eq!(response.status, 200, "{}", response.text());
    response.json().as_array().expect("a list").clone()
}

/// The connections once none is queued or running. A refused submission records its failure in a
/// task the job pool does not track, so `settle` alone can return before that row is written.
async fn sessions_once_idle(client: &Client, base: &str) -> Vec<Value> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let listed = sessions(client, base).await;
        let pending = listed
            .iter()
            .any(|r| matches!(r["syncStatus"].as_str(), Some("QUEUED" | "RUNNING")));
        if !pending || std::time::Instant::now() >= deadline {
            return listed;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

async fn status(client: &Client, base: &str) -> Value {
    client.get(&format!("{base}/status")).send().await.json()
}

fn hints(rows: &[Value]) -> Vec<String> {
    let mut hints: Vec<String> = rows
        .iter()
        .map(|r| r["identifierHint"].as_str().expect("a hint").to_owned())
        .collect();
    hints.sort();
    hints
}

/// An active, idle Caisse d'Epargne row remembering `customer_id`; its id.
async fn store_connection(app: &TestApp, member_id: i64, customer_id: &str) -> i64 {
    let id = store_session(app, CE, member_id, "plain-state").await;
    let credentials = app
        .state
        .crypto
        .encrypt(&json!({ "customerId": customer_id }).to_string())
        .unwrap();
    picsou::db::query("UPDATE sidecar_session SET encrypted_credentials = $1 WHERE id = $2")
        .bind(&credentials)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    id
}

async fn set_state(app: &TestApp, id: i64, sync_status: &str, error: Option<&str>) {
    picsou::db::query(
        "UPDATE sidecar_session SET sync_status = $1, last_sync_error = $2 WHERE id = $3",
    )
    .bind(sync_status)
    .bind(error)
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();
}

async fn delete(client: &Client, query: &str) -> picsou::testing::Response {
    client
        .delete(&format!("{CE_BASE}/session{query}"))
        .send()
        .await
}

async fn rows(app: &TestApp, bank: SidecarBank, member_id: i64) -> i64 {
    picsou::db::query_scalar(
        "SELECT count(*) FROM sidecar_session WHERE bank = $1 AND member_id = $2",
    )
    .bind(bank.as_str())
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_new_identifier_adds_a_connection_and_a_known_one_replaces_its_own() {
    let sidecar = MockServer::start().await;
    mount_login(&sidecar).await;
    let (app, client, member_id) = ce_app(&sidecar).await;

    connect(&client, CE_BASE, json!({ "customerId": "11111111" })).await;
    let one = sessions(&client, CE_BASE).await;
    assert_eq!(one.len(), 1);
    let single = status(&client, CE_BASE).await;
    assert_eq!(
        single["id"], one[0]["id"],
        "one connection is its own status"
    );
    assert_eq!(single["identifierHint"], "111");
    assert_eq!(single["remembered"], true);

    connect(&client, CE_BASE, json!({ "customerId": "22222222" })).await;
    let two = sessions(&client, CE_BASE).await;
    assert_eq!(hints(&two), ["111", "222"]);
    assert!(
        two.iter().all(|r| r["isActive"] == true),
        "both stay connected"
    );

    connect(&client, CE_BASE, json!({ "customerId": "11111111" })).await;
    let again = sessions(&client, CE_BASE).await;
    assert_eq!(hints(&again), ["111", "222"], "no duplicate connection");
    let replaced = again.iter().find(|r| r["identifierHint"] == "111").unwrap();
    assert_ne!(replaced["id"], one[0]["id"], "the old row was replaced");
    assert_eq!(rows(&app, CE, member_id).await, 2);
    assert!(
        !client
            .get(&format!("{CE_BASE}/sessions"))
            .send()
            .await
            .text()
            .contains("11111111"),
        "the identifier itself is never returned"
    );
}

#[tokio::test]
async fn a_sync_queues_every_active_connection_and_the_status_is_their_aggregate() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [account("1", "CURRENT_ACCOUNT", "10", json!({}))] }),
    )
    .await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    store_connection(&app, member_id, "11111111").await;
    store_connection(&app, member_id, "22222222").await;

    let queued = client.post(&format!("{CE_BASE}/sync")).send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    let body = queued.json();
    assert_eq!(body["syncStatus"], "QUEUED");
    assert!(
        body.get("id").is_none(),
        "the aggregate names no connection"
    );
    settle(&app).await;

    let synced = sidecar
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/accounts")
        .count();
    assert_eq!(synced, 2, "one import per connection");
    let listed = sessions(&client, CE_BASE).await;
    assert!(listed.iter().all(|r| r["syncStatus"] == "SUCCESS"));
    let aggregate = status(&client, CE_BASE).await;
    assert_eq!(aggregate["isActive"], true);
    assert_eq!(aggregate["syncStatus"], "SUCCESS");
    assert_eq!(aggregate["remembered"], false);
    assert!(aggregate.get("id").is_none());
    assert!(aggregate.get("identifierHint").is_none());
    assert_eq!(
        count(&app, "SELECT count(*) FROM account").await,
        1,
        "the same contract seen twice is one account"
    );
}

#[tokio::test]
async fn the_aggregate_is_running_then_queued_then_failed_then_success() {
    let sidecar = MockServer::start().await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let first = store_connection(&app, member_id, "11111111").await;
    let second = store_connection(&app, member_id, "22222222").await;

    set_state(&app, first, "SUCCESS", None).await;
    set_state(&app, second, "FAILED", Some("SESSION_EXPIRED")).await;
    let failed = status(&client, CE_BASE).await;
    assert_eq!(
        (
            failed["syncStatus"].clone(),
            failed["lastSyncError"].clone()
        ),
        (json!("FAILED"), json!("SESSION_EXPIRED"))
    );

    set_state(&app, first, "QUEUED", None).await;
    assert_eq!(status(&client, CE_BASE).await["syncStatus"], "QUEUED");

    set_state(&app, second, "RUNNING", None).await;
    let running = status(&client, CE_BASE).await;
    assert_eq!(running["syncStatus"], "RUNNING");
    assert!(running.get("lastSyncError").is_none());
}

#[tokio::test]
async fn an_unreadable_connection_fails_alone_and_the_others_still_sync() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [account("1", "CURRENT_ACCOUNT", "10", json!({}))] }),
    )
    .await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let broken = store_connection(&app, member_id, "11111111").await;
    let good = store_connection(&app, member_id, "22222222").await;
    picsou::db::query("UPDATE sidecar_session SET session_state = 'garbage' WHERE id = $1")
        .bind(broken)
        .execute(&app.state.db)
        .await
        .unwrap();

    let queued = client.post(&format!("{CE_BASE}/sync")).send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(&app).await;

    let listed = sessions(&client, CE_BASE).await;
    let of = |id: i64| listed.iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(
        (
            of(broken)["syncStatus"].clone(),
            of(broken)["lastSyncError"].clone()
        ),
        (json!("FAILED"), json!("INVALID_SESSION_STATE"))
    );
    assert_eq!(of(good)["syncStatus"], "SUCCESS");
}

#[tokio::test]
async fn a_session_id_disconnects_only_that_connection_of_this_bank_and_none_disconnects_all() {
    let sidecar = MockServer::start().await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let first = store_connection(&app, member_id, "11111111").await;
    let second = store_connection(&app, member_id, "22222222").await;
    let bourso = store_session(&app, SidecarBank::Bourso, member_id, "plain-state").await;

    let other_bank = delete(&client, &format!("?sessionId={bourso}")).await;
    assert_eq!(other_bank.json()["removed"], false);
    assert_eq!(rows(&app, SidecarBank::Bourso, member_id).await, 1);

    assert_eq!(delete(&client, "?sessionId=abc").await.status, 400);
    assert_eq!(
        delete(&client, "?sessionId=").await.status,
        400,
        "a blank id never widens to every connection"
    );
    assert_eq!(rows(&app, CE, member_id).await, 2);

    let one = delete(&client, &format!("?sessionId={first}")).await;
    assert_eq!(one.json()["removed"], true);
    let left = sessions(&client, CE_BASE).await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["id"], second);

    let all = delete(&client, "").await;
    assert_eq!(all.json()["removed"], true);
    assert!(sessions(&client, CE_BASE).await.is_empty());
    assert_eq!(rows(&app, SidecarBank::Bourso, member_id).await, 1);
}

#[tokio::test]
async fn another_member_neither_sees_nor_disconnects_a_connection() {
    let sidecar = MockServer::start().await;
    let (app, _client, member_id) = ce_app(&sidecar).await;
    let id = store_connection(&app, member_id, "11111111").await;
    let (other, _) = member(&app, "camille").await;

    assert!(sessions(&other, CE_BASE).await.is_empty());
    let refused = delete(&other, &format!("?sessionId={id}")).await;
    assert_eq!(refused.json()["removed"], false);
    assert_eq!(rows(&app, CE, member_id).await, 1);
}

#[tokio::test]
async fn a_blank_identifier_with_two_connections_is_refused_without_calling_the_sidecar() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/initiate", 503, json!({})).await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    store_connection(&app, member_id, "11111111").await;
    store_connection(&app, member_id, "22222222").await;

    let response = client
        .post(&format!("{CE_BASE}/auth/initiate"))
        .json(&json!({ "customerId": "" }))
        .send()
        .await;
    assert_eq!(response.json()["code"], "INVALID_CREDENTIALS");
    assert!(
        sidecar.received_requests().await.unwrap().is_empty(),
        "no identifier, no bank call"
    );
    assert!(
        sessions(&client, CE_BASE)
            .await
            .iter()
            .all(|r| r["remembered"] == true),
        "nothing is forgotten"
    );
}

#[tokio::test]
async fn every_other_bank_still_keeps_one_session_per_member() {
    let sidecar = MockServer::start().await;
    let (app, _client, member_id) = ce_app(&sidecar).await;
    store_session(&app, SidecarBank::Bourso, member_id, "plain-state").await;
    let second = picsou::db::query(
        "INSERT INTO sidecar_session (bank, member_id, session_state, last_validated_at, is_active, sync_status) \
         VALUES ('BOURSO', $1, 'state', now(), true, 'IDLE')",
    )
    .bind(member_id)
    .execute(&app.state.db)
    .await;
    let refused = second.expect_err("the partial unique index still covers BOURSO");
    assert!(picsou::db::is_unique_violation(&refused), "{refused}");
}

#[tokio::test]
async fn a_short_identifier_gets_no_hint() {
    let sidecar = MockServer::start().await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    store_connection(&app, member_id, "12345").await;
    store_connection(&app, member_id, "12345678").await;

    let listed = sessions(&client, CE_BASE).await;
    let hints: Vec<Value> = listed
        .iter()
        .map(|r| r.get("identifierHint").cloned().unwrap_or(Value::Null))
        .collect();
    assert_eq!(hints, [Value::Null, json!("678")]);
    assert!(listed.iter().all(|r| r["remembered"] == true));
}

#[tokio::test]
async fn expired_connections_are_still_listed_so_they_can_be_removed() {
    let sidecar = MockServer::start().await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let id = store_connection(&app, member_id, "11111111").await;
    store_connection(&app, member_id, "22222222").await;
    picsou::db::query("UPDATE sidecar_session SET is_active = false WHERE member_id = $1")
        .bind(member_id)
        .execute(&app.state.db)
        .await
        .unwrap();

    assert_eq!(status(&client, CE_BASE).await["isActive"], false);
    let sync = client.post(&format!("{CE_BASE}/sync")).send().await;
    assert_eq!(sync.json()["code"], "SESSION_EXPIRED");
    assert_eq!(sessions(&client, CE_BASE).await.len(), 2);
    assert_eq!(
        delete(&client, &format!("?sessionId={id}")).await.json()["removed"],
        true
    );
    assert_eq!(rows(&app, CE, member_id).await, 1);
}

#[tokio::test]
async fn the_same_banque_populaire_identifier_at_another_regional_bank_is_another_connection() {
    let sidecar = MockServer::start().await;
    mount_login(&sidecar).await;
    let app = app_with_sidecar("BANQUE_POPULAIRE_AUTH_URL", &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let at = |region: &str| json!({ "customerId": "A1234567", "region": region });
    connect(&client, BP_BASE, at("RIVES_DE_PARIS")).await;
    connect(&client, BP_BASE, at("SUD")).await;
    assert_eq!(sessions(&client, BP_BASE).await.len(), 2);

    connect(&client, BP_BASE, at("RIVES_DE_PARIS")).await;
    assert_eq!(
        rows(&app, SidecarBank::BanquePopulaire, member_id).await,
        2,
        "the same identifier at the same regional bank replaces its connection"
    );
    let regions: Vec<Option<String>> = picsou::db::query_scalar(
        "SELECT region FROM sidecar_session WHERE member_id = $1 ORDER BY region",
    )
    .bind(member_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        regions,
        [Some("RIVES_DE_PARIS".to_owned()), Some("SUD".to_owned())]
    );
}

/// The login steps up to, not including, the approval: the login is pending at the service.
async fn start_login(client: &Client, base: &str, body: Value) {
    let started = client
        .post(&format!("{base}/auth/initiate"))
        .json(&body)
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());
    let clicked = client
        .post(&format!("{base}/auth/keypad"))
        .json(&positions())
        .send()
        .await;
    assert_eq!(clicked.status, 200, "{}", clicked.text());
}

async fn approve_login(client: &Client, base: &str) -> picsou::testing::Response {
    client
        .post(&format!("{base}/auth/complete"))
        .json(&json!({ "processId": "p-1" }))
        .send()
        .await
}

/// Makes the bank reject the next identifier it is sent.
async fn reject_identifiers(sidecar: &MockServer) {
    sidecar.reset().await;
    fail(sidecar, "/initiate", 401, json!({})).await;
}

/// Occupies `jobs` slots of the bank's sync executor until `gate` is given permits.
fn fill_executor(app: &TestApp, jobs: usize, gate: &Arc<Semaphore>) {
    for _ in 0..jobs {
        let gate = gate.clone();
        app.state
            .connectors
            .jobs
            .submit(CE.as_str(), Pool::SINGLE_WORKER, async move {
                let _ = gate.acquire().await;
            })
            .expect("the executor has room for the filler");
    }
}

#[tokio::test]
async fn a_forgotten_identifier_is_still_replaced_when_it_is_used_to_sign_in_again() {
    let sidecar = MockServer::start().await;
    mount_login(&sidecar).await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    connect(&client, CE_BASE, json!({ "customerId": "11111111" })).await;
    connect(&client, CE_BASE, json!({ "customerId": "22222222" })).await;
    let before = sessions(&client, CE_BASE).await;
    assert_eq!(before.len(), 2);

    // The bank rejects 11111111 when it is reused from memory: it is forgotten. With two
    // connections a blank login is refused, so remove the other one first.
    let other = before
        .iter()
        .find(|r| r["identifierHint"] == "222")
        .unwrap();
    assert_eq!(
        delete(&client, &format!("?sessionId={}", other["id"]))
            .await
            .status,
        200
    );
    reject_identifiers(&sidecar).await;
    let rejected = client
        .post(&format!("{CE_BASE}/auth/initiate"))
        .json(&json!({ "customerId": "" }))
        .send()
        .await;
    assert_eq!(rejected.json()["code"], "INVALID_CREDENTIALS");
    let forgotten = sessions(&client, CE_BASE).await;
    assert_eq!(forgotten.len(), 1);
    assert_eq!(forgotten[0]["remembered"], false);

    // The sign-in budget is three per quarter of an hour.
    let client = past_the_sign_in_window(&app).await;
    let calls = sidecar.received_requests().await.unwrap().len();
    let blank = client
        .post(&format!("{CE_BASE}/auth/initiate"))
        .json(&json!({ "customerId": "" }))
        .send()
        .await;
    assert_eq!(blank.json()["code"], "INVALID_CREDENTIALS");
    assert_eq!(
        sidecar.received_requests().await.unwrap().len(),
        calls,
        "a forgotten identifier never logs in again"
    );

    sidecar.reset().await;
    mount_login(&sidecar).await;
    connect(&client, CE_BASE, json!({ "customerId": "22222222" })).await;
    assert_eq!(
        rows(&app, CE, member_id).await,
        2,
        "another identifier adds one"
    );

    connect(&client, CE_BASE, json!({ "customerId": "11111111" })).await;
    let after = sessions(&client, CE_BASE).await;
    assert_eq!(after.len(), 2, "the dead connection is replaced, not kept");
    assert_eq!(hints(&after), ["111", "222"]);
    assert!(after.iter().all(|r| r["remembered"] == true));
    assert!(
        after.iter().all(|r| r["id"] != forgotten[0]["id"]),
        "the forgotten row is gone"
    );
}

#[tokio::test]
async fn a_forgotten_identifier_of_a_row_stored_before_fingerprints_is_matched_too() {
    let sidecar = MockServer::start().await;
    mount_login(&sidecar).await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let old = store_connection(&app, member_id, "11111111").await;
    let stored: Option<String> = picsou::db::query_scalar(
        "SELECT identifier_fingerprint FROM sidecar_session WHERE id = $1",
    )
    .bind(old)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert!(stored.is_none(), "the row predates fingerprints");

    reject_identifiers(&sidecar).await;
    let rejected = client
        .post(&format!("{CE_BASE}/auth/initiate"))
        .json(&json!({ "customerId": "" }))
        .send()
        .await;
    assert_eq!(rejected.json()["code"], "INVALID_CREDENTIALS");
    let kept: Option<String> = picsou::db::query_scalar(
        "SELECT identifier_fingerprint FROM sidecar_session WHERE id = $1",
    )
    .bind(old)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert!(kept.is_some(), "forgetting keeps the fingerprint");
    assert!(
        !kept.unwrap().contains("11111111"),
        "the fingerprint is not the identifier"
    );

    sidecar.reset().await;
    mount_login(&sidecar).await;
    connect(&client, CE_BASE, json!({ "customerId": "11111111" })).await;
    assert_eq!(rows(&app, CE, member_id).await, 1);
    assert!(
        sessions(&client, CE_BASE)
            .await
            .iter()
            .all(|r| r["id"] != old)
    );
}

#[tokio::test]
async fn a_forgotten_banque_populaire_identifier_is_matched_within_its_regional_bank_only() {
    let sidecar = MockServer::start().await;
    mount_login(&sidecar).await;
    let app = app_with_sidecar("BANQUE_POPULAIRE_AUTH_URL", &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let at = |region: &str| json!({ "customerId": "A1234567", "region": region });
    connect(&client, BP_BASE, at("RIVES_DE_PARIS")).await;

    reject_identifiers(&sidecar).await;
    let rejected = client
        .post(&format!("{BP_BASE}/auth/initiate"))
        .json(&json!({ "customerId": "", "region": "" }))
        .send()
        .await;
    assert_eq!(rejected.json()["code"], "INVALID_CREDENTIALS");
    assert_eq!(
        sessions(&client, BP_BASE).await[0]["remembered"],
        false,
        "the identifier is forgotten"
    );

    let client = past_the_sign_in_window(&app).await;
    sidecar.reset().await;
    mount_login(&sidecar).await;
    connect(&client, BP_BASE, at("SUD")).await;
    assert_eq!(
        rows(&app, SidecarBank::BanquePopulaire, member_id).await,
        2,
        "the same identifier at another regional bank is another connection"
    );
    connect(&client, BP_BASE, at("RIVES_DE_PARIS")).await;
    assert_eq!(
        rows(&app, SidecarBank::BanquePopulaire, member_id).await,
        2,
        "back at its own regional bank it replaces the forgotten connection"
    );
}

#[tokio::test]
async fn a_sync_the_executor_only_partly_accepts_is_accepted_with_the_counts() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [account("1", "CURRENT_ACCOUNT", "10", json!({}))] }),
    )
    .await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    store_connection(&app, member_id, "11111111").await;
    store_connection(&app, member_id, "22222222").await;
    let gate = Arc::new(Semaphore::new(0));
    // Capacity is 101 (one worker, a hundred queued): one slot is left for two jobs.
    fill_executor(&app, 100, &gate);

    let queued = client.post(&format!("{CE_BASE}/sync")).send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    let body = queued.json();
    assert_eq!(body["scheduledCount"], 1);
    assert_eq!(body["refusedCount"], 1);

    gate.add_permits(1000);
    settle(&app).await;
    let listed = sessions_once_idle(&client, CE_BASE).await;
    let mut states: Vec<&str> = listed
        .iter()
        .map(|r| r["syncStatus"].as_str().unwrap())
        .collect();
    states.sort_unstable();
    assert_eq!(
        states,
        ["FAILED", "SUCCESS"],
        "the accepted one ran, the refused one is recorded as failed"
    );
}

#[tokio::test]
async fn a_sync_nothing_accepts_is_an_error_unless_a_connection_is_already_running() {
    let sidecar = MockServer::start().await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let only = store_connection(&app, member_id, "11111111").await;
    let gate = Arc::new(Semaphore::new(0));
    fill_executor(&app, 101, &gate);

    let refused = client.post(&format!("{CE_BASE}/sync")).send().await;
    assert_ne!(refused.status, 202, "{}", refused.text());
    assert_eq!(refused.json()["code"], "INTERNAL_ERROR");
    gate.add_permits(1000);
    settle(&app).await;

    let running = store_connection(&app, member_id, "22222222").await;
    set_state(&app, running, "RUNNING", None).await;
    set_state(&app, only, "IDLE", None).await;
    let gate = Arc::new(Semaphore::new(0));
    fill_executor(&app, 101, &gate);
    let tolerated = client.post(&format!("{CE_BASE}/sync")).send().await;
    assert_eq!(tolerated.status, 202, "{}", tolerated.text());
    assert_eq!(tolerated.json()["scheduledCount"], 0);
    assert_eq!(tolerated.json()["refusedCount"], 1);
    gate.add_permits(1000);
    settle(&app).await;
}

#[tokio::test]
async fn a_scoped_disconnect_that_removes_nothing_leaves_the_pending_logins_alone() {
    let sidecar = MockServer::start().await;
    mount_login(&sidecar).await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let kept = store_connection(&app, member_id, "11111111").await;

    start_login(&client, CE_BASE, json!({ "customerId": "22222222" })).await;
    let nothing = delete(&client, &format!("?sessionId={}", kept + 1000)).await;
    assert_eq!(nothing.status, 200);
    assert_eq!(nothing.json()["removed"], false);
    let approved = approve_login(&client, CE_BASE).await;
    assert_eq!(
        approved.status,
        200,
        "the login survived: {}",
        approved.text()
    );
    assert_eq!(rows(&app, CE, member_id).await, 2);

    start_login(&client, CE_BASE, json!({ "customerId": "33333333" })).await;
    let removed = delete(&client, &format!("?sessionId={kept}")).await;
    assert_eq!(removed.json()["removed"], true);
    let cancelled = approve_login(&client, CE_BASE).await;
    assert_eq!(cancelled.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    assert_eq!(rows(&app, CE, member_id).await, 1);

    start_login(&client, CE_BASE, json!({ "customerId": "44444444" })).await;
    let all = delete(&client, "").await;
    assert_eq!(all.json()["removed"], true);
    assert_eq!(
        approve_login(&client, CE_BASE).await.json()["code"],
        "AUTH_ATTEMPT_EXPIRED",
        "disconnecting everything cancels the logins"
    );
    let client = past_the_sign_in_window(&app).await;
    start_login(&client, CE_BASE, json!({ "customerId": "55555555" })).await;
    let empty = delete(&client, "").await;
    assert_eq!(empty.json()["removed"], false);
    assert_eq!(
        approve_login(&client, CE_BASE).await.json()["code"],
        "AUTH_ATTEMPT_EXPIRED",
        "a delete-all still cancels a first login, nothing is stored to remove"
    );
}

#[tokio::test]
async fn a_disconnect_that_removes_nothing_does_not_claim_a_session_was_deleted() {
    let sidecar = MockServer::start().await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let id = store_connection(&app, member_id, "11111111").await;

    let nothing = delete(&client, &format!("?sessionId={}", id + 1000)).await;
    assert_eq!(
        nothing.json(),
        json!({ "removed": false, "bankSessionRevoked": false, "message":
            "No stored Caisse d'Epargne session was found, nothing was deleted from Picsou." })
    );
    let removed = delete(&client, &format!("?sessionId={id}")).await;
    assert_eq!(
        removed.json(),
        json!({ "removed": true, "bankSessionRevoked": false, "message":
            "The stored session was deleted from Picsou. The Caisse d'Epargne session itself is not revoked and may remain active until it expires." })
    );
}

#[tokio::test]
async fn a_repeated_session_id_is_refused_and_deletes_nothing() {
    let sidecar = MockServer::start().await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let first = store_connection(&app, member_id, "11111111").await;
    let second = store_connection(&app, member_id, "22222222").await;

    for query in [
        format!("?sessionId=&sessionId={second}"),
        format!("?sessionId={first}&sessionId="),
        format!("?sessionId={first}&sessionId={second}"),
        format!("?sessionId={first}&sessionId={first}"),
    ] {
        let response = delete(&client, &query).await;
        assert_eq!(response.status, 400, "{query}: {}", response.text());
    }
    assert_eq!(rows(&app, CE, member_id).await, 2);

    let bp = app_with_sidecar("BANQUE_POPULAIRE_AUTH_URL", &sidecar).await;
    let (bp_client, _) = admin(&bp).await;
    let refused = bp_client
        .delete(&format!("{BP_BASE}/session?sessionId=&sessionId=7"))
        .send()
        .await;
    assert_eq!(refused.status, 400, "{}", refused.text());
}

/// The scheduled member sync of Caisse d'Epargne only: what it reports for the member.
async fn scheduled_sync(app: &TestApp, member_id: i64) -> SourceSyncResult {
    let only = HashSet::from([CE.source().to_owned()]);
    let mut reported = resync_for_user(&app.state, member_id, Some(&only)).await;
    assert_eq!(reported.len(), 1);
    reported.remove(0)
}

#[tokio::test]
async fn the_scheduled_sync_queues_every_active_connection_not_just_one() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [account("1", "CURRENT_ACCOUNT", "10", json!({}))] }),
    )
    .await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    store_connection(&app, member_id, "11111111").await;
    store_connection(&app, member_id, "22222222").await;

    let reported = scheduled_sync(&app, member_id).await;
    assert_eq!(reported.status, SyncStatus::Queued, "{}", reported.message);
    settle(&app).await;

    let imports = sidecar
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/accounts")
        .count();
    assert_eq!(imports, 2, "one import per connection");
    let listed = sessions(&client, CE_BASE).await;
    assert!(listed.iter().all(|r| r["syncStatus"] == "SUCCESS"));
}

#[tokio::test]
async fn an_unreadable_connection_does_not_stop_the_scheduled_sync_of_the_others() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [account("1", "CURRENT_ACCOUNT", "10", json!({}))] }),
    )
    .await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let broken = store_connection(&app, member_id, "11111111").await;
    let good = store_connection(&app, member_id, "22222222").await;
    picsou::db::query("UPDATE sidecar_session SET session_state = 'garbage' WHERE id = $1")
        .bind(broken)
        .execute(&app.state.db)
        .await
        .unwrap();

    let reported = scheduled_sync(&app, member_id).await;
    assert_eq!(reported.status, SyncStatus::Queued, "{}", reported.message);
    settle(&app).await;

    let listed = sessions(&client, CE_BASE).await;
    let of = |id: i64| listed.iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(of(broken)["syncStatus"], "FAILED");
    assert_eq!(of(broken)["lastSyncError"], "INVALID_SESSION_STATE");
    assert_eq!(of(good)["syncStatus"], "SUCCESS");
}

#[tokio::test]
async fn the_scheduled_sync_skips_a_connection_already_in_flight_and_still_queues_the_other() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [account("1", "CURRENT_ACCOUNT", "10", json!({}))] }),
    )
    .await;
    let (app, client, member_id) = ce_app(&sidecar).await;
    let running = store_connection(&app, member_id, "11111111").await;
    let idle = store_connection(&app, member_id, "22222222").await;
    set_state(&app, running, "RUNNING", None).await;

    let reported = scheduled_sync(&app, member_id).await;
    assert_eq!(reported.status, SyncStatus::Queued, "{}", reported.message);
    settle(&app).await;

    let listed = sessions(&client, CE_BASE).await;
    let of = |id: i64| listed.iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!(
        of(running)["syncStatus"],
        "RUNNING",
        "the running one was left alone"
    );
    assert_eq!(of(idle)["syncStatus"], "SUCCESS");
}

#[tokio::test]
async fn the_scheduled_sync_asks_for_a_new_login_only_when_no_connection_is_active() {
    let sidecar = MockServer::start().await;
    let (app, _client, member_id) = ce_app(&sidecar).await;
    let expired = store_connection(&app, member_id, "11111111").await;
    set_state(&app, expired, "FAILED", Some("SESSION_EXPIRED")).await;
    picsou::db::query("UPDATE sidecar_session SET is_active = false WHERE id = $1")
        .bind(expired)
        .execute(&app.state.db)
        .await
        .unwrap();

    let reported = scheduled_sync(&app, member_id).await;
    assert_eq!(
        reported.status,
        SyncStatus::NeedsReauth,
        "{}",
        reported.message
    );

    // A second, active connection is synced even though the first one expired.
    store_connection(&app, member_id, "22222222").await;
    answer(
        &sidecar,
        "/accounts",
        json!({ "accounts": [account("1", "CURRENT_ACCOUNT", "10", json!({}))] }),
    )
    .await;
    let reported = scheduled_sync(&app, member_id).await;
    assert_eq!(reported.status, SyncStatus::Queued, "{}", reported.message);
    settle(&app).await;
}

#[tokio::test]
async fn the_scheduled_sync_skips_a_member_with_no_connection() {
    let sidecar = MockServer::start().await;
    let (app, _client, member_id) = ce_app(&sidecar).await;

    let reported = scheduled_sync(&app, member_id).await;
    assert_eq!(reported.status, SyncStatus::SkippedNotConnected);
}
