//! What a synced external connector leaves around its accounts (#1264): the accounts say which
//! connector feeds them, deleting the last one removes the connection, a script cannot push
//! under a declared connector's id, and an assistant reads the connection's state. Every
//! connector here is a mock and every value is invented.

use std::time::Duration;

use picsou::connectors::external::connection::sign_out;
use picsou::testing::{Client, TestApp};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

use super::external::KEY;
use super::external_connection::{
    SESSION, answers, my_club, ok, received, refusal, sign_in, status, stored,
};
use super::external_sync::{accounts_of, club, connect, opens, sync, synced};
use super::support::{member, seed_account, settle};

/// A member with a key that may push snapshots: the client, the member id and the key.
async fn member_with_key(app: &TestApp, username: &str) -> (Client, i64, String) {
    let (user_id, member_id) = app.create_member(username, "password-1234").await;
    let client = app.login(username, "password-1234").await;
    let key = app.create_access_key(user_id, &["accounts:write"]).await;
    (client, member_id, key)
}

async fn push(app: &TestApp, key: &str, source: &str) -> (u16, Value) {
    let body = json!({
        "source": source,
        "provider": "My Script",
        "snapshot": {"contractVersion": 1, "snapshotComplete": true, "accounts": [
            {"id": "cash", "name": "Pushed cash", "type": "CHECKING", "currency": "EUR", "balance": "100.00"}
        ]},
    });
    let response = reqwest::Client::new()
        .post(format!("{}/mcp/hooks/snapshots", app.base_url))
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = response.status().as_u16();
    (status, response.json().await.unwrap_or(Value::Null))
}

/// The id of the member's account stored under `key`.
async fn account_id(app: &TestApp, member_id: i64, key: &str) -> i64 {
    let accounts = accounts_of(app, member_id).await;
    let found = accounts
        .iter()
        .find(|a| a.external_account_id.as_deref() == Some(key));
    found.unwrap_or_else(|| panic!("no account {key}")).id
}

async fn impact(client: &Client, id: i64) -> Value {
    let route = format!("/api/accounts/{id}/deletion-impact");
    let read = client.get(&route).send().await;
    assert_eq!(read.status, 200, "{}", read.text());
    read.json()
}

async fn delete(client: &Client, id: i64) {
    let deleted = client.delete(&format!("/api/accounts/{id}")).send().await;
    assert_eq!(deleted.status, 204, "{}", deleted.text());
}

/// Waits for a call the backend makes once its transaction is committed.
async fn eventually_received(server: &wiremock::MockServer, route: &str) -> Vec<Value> {
    for _ in 0..50 {
        let calls = received(server, route).await;
        if !calls.is_empty() {
            return calls;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    Vec::new()
}

#[tokio::test]
async fn an_account_says_which_connector_feeds_it_and_no_other_account_does() {
    let (server, app) = my_club().await;
    let (alice, alice_id, key) = member_with_key(&app, "alice").await;
    let _initiate = opens(&server, KEY).await;
    let _sync = answers(&server, KEY, "/sync", synced(SESSION, club())).await;
    connect(&app, &alice, "my-club").await;
    // A script's pushes say their source too; an account of a built-in bank and one kept by
    // hand say nothing, whatever their key looks like.
    assert_eq!(push(&app, &key, "my-script").await.0, 200);
    seed_account(
        &app,
        alice_id,
        "bourso_1",
        "Bank",
        "CHECKING",
        "BoursoBank",
        false,
    )
    .await;
    seed_account(
        &app,
        alice_id,
        "ext_my-club_old",
        "Kept by hand",
        "CHECKING",
        "My Club",
        true,
    )
    .await;

    let listed = alice.get("/api/accounts").send().await.json();
    let mut sources: Vec<(String, Value)> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["name"].as_str().unwrap().to_owned(),
                a["externalSource"].clone(),
            )
        })
        .collect();
    sources.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        sources,
        [
            ("Bank".to_owned(), Value::Null),
            ("Kept by hand".to_owned(), Value::Null),
            ("My Club portfolio".to_owned(), json!("my-club")),
            ("My Club wallet".to_owned(), json!("my-club")),
            ("Pushed cash".to_owned(), json!("my-script")),
        ]
    );
    let one = account_id(&app, alice_id, "ext_my-club_wallet").await;
    let read = alice
        .get(&format!("/api/accounts/{one}"))
        .send()
        .await
        .json();
    assert_eq!(read["externalSource"], "my-club", "{read}");
}

#[tokio::test]
async fn deleting_the_last_account_of_a_connector_removes_its_connection() {
    let (server, app) = my_club().await;
    let (alice, alice_id, _) = member_with_key(&app, "alice").await;
    let (bob, bob_id, _) = member_with_key(&app, "bob").await;
    let _initiate = opens(&server, KEY).await;
    let _sync = answers(&server, KEY, "/sync", synced(SESSION, club())).await;
    let _logout = answers(&server, KEY, "/logout", ok(json!({}))).await;
    connect(&app, &alice, "my-club").await;
    connect(&app, &bob, "my-club").await;
    let portfolio = account_id(&app, alice_id, "ext_my-club_portfolio").await;
    let wallet = account_id(&app, alice_id, "ext_my-club_wallet").await;

    // Another account is left: the connection stays, and the deletion says so beforehand.
    assert_eq!(
        impact(&alice, portfolio).await,
        json!({"removesConnection": false})
    );
    delete(&alice, portfolio).await;
    assert!(stored(&app, "my-club", alice_id).await.is_some());
    assert!(received(&server, "/logout").await.is_empty());

    // One kept by hand now is not fed by the connector, and the name is the connector's own,
    // whatever the member calls their account.
    seed_account(
        &app,
        alice_id,
        "ext_my-club_old",
        "Old",
        "CHECKING",
        "My Club",
        true,
    )
    .await;
    picsou::db::query("UPDATE account SET provider = 'Savings' WHERE id = $1")
        .bind(wallet)
        .execute(&app.state.db)
        .await
        .unwrap();
    let old = account_id(&app, alice_id, "ext_my-club_old").await;
    assert_eq!(
        impact(&alice, old).await,
        json!({"removesConnection": false})
    );

    // The last one takes the connection with it.
    assert_eq!(
        impact(&alice, wallet).await,
        json!({"removesConnection": true, "connectionLabel": "My Club"})
    );
    delete(&alice, wallet).await;
    assert!(stored(&app, "my-club", alice_id).await.is_none());
    assert_eq!(status(&alice, "my-club").await["connected"], false);
    // The connector is asked to sign out of that session, once the deletion is committed.
    assert_eq!(
        eventually_received(&server, "/logout").await,
        [json!({"sessionState": SESSION})]
    );
    // Nothing syncs the deleted accounts back, and the other member keeps everything.
    let asked = sync(&app, &alice, "my-club").await;
    assert_ne!(asked.status, 202, "{}", asked.text());
    let left = accounts_of(&app, alice_id).await;
    assert_eq!(left.iter().map(|a| a.id).collect::<Vec<_>>(), [old]);
    assert!(stored(&app, "my-club", bob_id).await.is_some());
    assert_eq!(accounts_of(&app, bob_id).await.len(), 2);
    assert_eq!(status(&bob, "my-club").await["isActive"], true);
}

#[tokio::test]
async fn a_late_sign_out_spares_the_connection_in_use() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let opened = ok(json!({"sessionState": SESSION}));
    let initiate = answers(&server, KEY, "/initiate", opened).await;
    let _logout = answers(&server, KEY, "/logout", ResponseTemplate::new(204)).await;
    assert_eq!(
        sign_in(&alice, "my-club", "ada@example.org").await.status,
        200
    );
    let session = stored(&app, "my-club", alice_id).await.expect("a session");

    // Asked for a session that is stored again, or whose removal was rolled back.
    sign_out(&app.state, "my-club", &session, alice_id).await;

    assert!(received(&server, "/logout").await.is_empty());

    // Nor once the member signs in again, before anything is stored.
    let route = "/api/external-connectors/my-club/session";
    assert_eq!(alice.delete(route).send().await.status, 204);
    assert_eq!(received(&server, "/logout").await.len(), 1);
    drop(initiate);
    let challenge = json!({"mfaRequired": true, "processId": "their-process-1", "mfaType": "OTP"});
    let _initiate = answers(&server, KEY, "/initiate", ok(challenge)).await;
    assert_eq!(
        sign_in(&alice, "my-club", "ada@example.org").await.status,
        200
    );
    sign_out(&app.state, "my-club", &session, alice_id).await;
    assert_eq!(received(&server, "/logout").await.len(), 1);
}

#[tokio::test]
async fn the_accounts_a_script_pushes_have_no_connection_to_remove() {
    let (_server, app) = my_club().await;
    let (alice, alice_id, key) = member_with_key(&app, "alice").await;
    assert_eq!(push(&app, &key, "my-script").await.0, 200);
    let pushed = account_id(&app, alice_id, "ext_my-script_cash").await;

    assert_eq!(
        impact(&alice, pushed).await,
        json!({"removesConnection": false})
    );
    delete(&alice, pushed).await;
    assert!(accounts_of(&app, alice_id).await.is_empty());
}

#[tokio::test]
async fn the_hook_refuses_the_id_of_a_declared_connector() {
    let (server, app) = my_club().await;
    let (alice, alice_id, key) = member_with_key(&app, "alice").await;
    let _initiate = opens(&server, KEY).await;
    let _sync = answers(&server, KEY, "/sync", synced(SESSION, club())).await;
    connect(&app, &alice, "my-club").await;
    let before = accounts_of(&app, alice_id).await;

    // A script pushing under the connector's id would write into the accounts it syncs.
    let (refused, body) = push(&app, &key, "my-club").await;
    assert_eq!(refused, 422, "{body}");
    assert_eq!(
        body["errors"]["source"], "is the id of a declared external connector",
        "{body}"
    );
    assert_eq!(accounts_of(&app, alice_id).await, before);
    // Any other id is the script's own.
    assert_eq!(push(&app, &key, "my-script").await.0, 200);
}

#[tokio::test]
async fn an_assistant_reads_the_state_of_the_connectors_the_member_uses() {
    let (server, app) = my_club().await;
    let (alice, alice_id, _) = member_with_key(&app, "alice").await;
    let (_bob, bob_id, _) = member_with_key(&app, "bob").await;
    let _initiate = opens(&server, KEY).await;
    let syncing = answers(&server, KEY, "/sync", synced(SESSION, club())).await;
    connect(&app, &alice, "my-club").await;
    let line = async |member_id: i64| -> Option<String> {
        let described = picsou::mcp::sync_status::describe(&app.state, member_id).await;
        let mut lines = described.lines().filter(|l| l.starts_with("ext-my-club: "));
        lines.next().map(str::to_owned)
    };

    // Under the source a sync names it by; a member who never connected reads nothing of it.
    let connected = line(alice_id).await.expect("a line");
    assert!(
        connected.starts_with("ext-my-club: CONNECTED lastSync=2"),
        "{connected}"
    );
    assert!(connected.ends_with("reauth=false"), "{connected}");
    assert_eq!(line(bob_id).await, None);

    // A sync that fails keeps its code; a session the provider ended asks for the member.
    drop(syncing);
    let failing = answers(
        &server,
        KEY,
        "/sync",
        refusal(502, "UPSTREAM_FORMAT_CHANGED"),
    )
    .await;
    assert_eq!(sync(&app, &alice, "my-club").await.status, 202);
    settle(&app).await;
    let failed = line(alice_id).await.expect("a line");
    assert!(failed.starts_with("ext-my-club: FAILED "), "{failed}");
    assert!(
        failed.ends_with("reauth=false — UPSTREAM_FORMAT_CHANGED"),
        "{failed}"
    );
    drop(failing);
    let _ended = answers(&server, KEY, "/sync", refusal(401, "SESSION_EXPIRED")).await;
    assert_eq!(sync(&app, &alice, "my-club").await.status, 202);
    settle(&app).await;
    let ended = line(alice_id).await.expect("a line");
    assert!(ended.starts_with("ext-my-club: NEEDS_REAUTH "), "{ended}");
    assert!(ended.contains("reauth=true"), "{ended}");
}
