//! Several Caisse d'Epargne and Banque Populaire connections per member (V167): a new identifier
//! adds a connection, a known one replaces its own, a sync queues every active connection, the
//! status is their aggregate and a disconnect removes one connection or all of them.

use picsou::ledger::sidecar::SidecarBank;
use serde_json::{Value, json};
use wiremock::MockServer;

use super::caisse_epargne::{account, keypad, mount_keypad_and_complete, positions};
use super::support::{admin, answer, app_with_sidecar, count, fail, member, settle, store_session};
use picsou::testing::{Client, TestApp};

const CE: SidecarBank = SidecarBank::CaisseEpargne;
const CE_BASE: &str = "/api/caisse-epargne";
const BP_BASE: &str = "/api/banque-populaire";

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
