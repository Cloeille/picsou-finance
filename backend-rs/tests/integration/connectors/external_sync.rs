//! Syncing an external connector (#1264): the snapshot its `/sync` answers is written as a
//! pushed one is, under the accounts of its connector and its member only, all or nothing.
//! Every connector here is a mock and every value is invented.

use std::time::Duration;

use picsou::ledger::accounts;
use picsou::ledger::model::Account;
use picsou::ledger::sidecar::SyncStatus;
use picsou::sync::member_sync::resync_scheduled;
use picsou::testing::{Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::{MockGuard, MockServer, ResponseTemplate};

use super::external::{KEY, app, connector, manifest};
use super::external_connection::{
    SESSION, answers, my_club, ok, received, refusal, sign_in, status, stored,
};
use super::support::{d, member, next_daily_sync, settle};

const OTHER_KEY: &str = "other-key-0123456789abcdef0123456789ab";
const RENEWED: &str = "opaque-session-of-ada-0002";

fn snapshot(accounts: Value) -> Value {
    json!({"contractVersion": 1, "snapshotComplete": true, "accounts": accounts})
}

/// A club portfolio of two unlisted deals and a wallet.
pub(super) fn club() -> Value {
    snapshot(json!([
        {
            "id": "portfolio",
            "name": "My Club portfolio",
            "type": "BROKERAGE",
            "currency": "EUR",
            "balance": "3000.00",
            "holdings": [
                {"id": "deal-1", "name": "Acme Robotics", "quantity": "10", "value": "2000.00", "pnl": "500.00"},
                {"id": "deal-2", "name": "Northwind Energy", "isin": "FR0019990001", "quantity": "5",
                 "averageBuyIn": "100", "value": "1000.00"}
            ]
        },
        {"id": "wallet", "name": "My Club wallet", "type": "CHECKING", "currency": "EUR", "balance": "250.00"}
    ]))
}

/// What `/sync` answers: the session to keep and the snapshot.
pub(super) fn synced(session: &str, snapshot: Value) -> ResponseTemplate {
    ok(json!({"sessionState": session, "snapshot": snapshot}))
}

/// The connector opens `SESSION` for any login, until the guard drops.
pub(super) async fn opens(server: &MockServer, key: &str) -> MockGuard {
    answers(
        server,
        key,
        "/initiate",
        ok(json!({"sessionState": SESSION})),
    )
    .await
}

/// Signs in and waits for the first sync the sign-in queued.
pub(super) async fn connect(app: &TestApp, client: &Client, id: &str) {
    let signed_in = sign_in(client, id, "ada@example.org").await;
    assert_eq!(signed_in.status, 200, "{}", signed_in.text());
    settle(app).await;
}

/// Asks for a sync and waits for it; the answer of the request itself.
pub(super) async fn sync(app: &TestApp, client: &Client, id: &str) -> picsou::testing::Response {
    let route = format!("/api/external-connectors/{id}/sync");
    let answer = client.post(&route).send().await;
    settle(app).await;
    answer
}

/// The scheduler's first look only sets the day it counts from: the daily sync runs after it.
async fn scheduler_started(app: &TestApp) {
    app.state.jobs.catch_up.tick(Some(&app.state)).await;
    settle(app).await;
}

/// The next daily sync, then the member back in the app: a day ends the sign-in of the morning.
async fn a_day_later(app: &TestApp, username: &str) -> Client {
    next_daily_sync(app).await;
    app.login(username, "password-1234").await
}

pub(super) async fn accounts_of(app: &TestApp, member_id: i64) -> Vec<Account> {
    accounts::find_all_by_member(&app.state.db, member_id)
        .await
        .unwrap()
}

/// Each account's stored key and balance, in key order.
async fn written(app: &TestApp, member_id: i64) -> Vec<(String, Decimal)> {
    let mut written: Vec<(String, Decimal)> = accounts_of(app, member_id)
        .await
        .into_iter()
        .map(|a| (a.external_account_id.unwrap_or_default(), a.current_balance))
        .collect();
    written.sort();
    written
}

/// The stored positions of every account of a member.
async fn positions(app: &TestApp, member_id: i64) -> Vec<(String, Decimal, Option<Decimal>)> {
    picsou::db::query_as(
        "SELECT h.ticker, h.quantity, h.provider_value_eur FROM account_holding h \
         JOIN account a ON a.id = h.account_id WHERE a.member_id = $1 ORDER BY h.ticker",
    )
    .bind(member_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn session_of(app: &TestApp, id: &str, member_id: i64) -> String {
    let row = stored(app, id, member_id).await.expect("a session");
    app.state.crypto.decrypt(&row.session_state).unwrap()
}

#[tokio::test]
async fn signing_in_queues_a_first_sync_that_writes_the_members_accounts() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let _initiate = opens(&server, KEY).await;
    let _sync = answers(&server, KEY, "/sync", synced(RENEWED, club())).await;

    let signed_in = sign_in(&alice, "my-club", "ada@example.org").await;
    assert_eq!(signed_in.status, 200, "{}", signed_in.text());
    // Queued with the session, before anything else is read.
    let queued = status(&alice, "my-club").await;
    assert!(
        ["QUEUED", "RUNNING", "SUCCESS"].contains(&queued["syncStatus"].as_str().unwrap()),
        "{queued}"
    );
    settle(&app).await;

    let read = status(&alice, "my-club").await;
    assert_eq!(
        (&read["connected"], &read["isActive"], &read["syncStatus"]),
        (&json!(true), &json!(true), &json!("SUCCESS")),
        "{read}"
    );
    assert!(read["lastSuccessfulSyncAt"].is_string(), "{read}");
    // The connector is sent the session and nothing else.
    assert_eq!(
        received(&server, "/sync").await,
        [json!({"sessionState": SESSION})]
    );
    let accounts = accounts_of(&app, alice_id).await;
    assert_eq!(
        written(&app, alice_id).await,
        [
            ("ext_my-club_portfolio".to_owned(), d("3000.00")),
            ("ext_my-club_wallet".to_owned(), d("250.00")),
        ]
    );
    assert!(
        accounts
            .iter()
            .all(|a| a.provider.as_deref() == Some("My Club") && !a.is_manual)
    );
    // In the colour of its manifest.
    assert!(accounts.iter().all(|a| a.color == "#0f766e"));
    // The session the sync answered replaces the one it was made with.
    assert_eq!(session_of(&app, "my-club", alice_id).await, RENEWED);

    // Asking again sends the session of today and changes nothing: the same accounts, the
    // same positions, no second point for the day.
    let held = positions(&app, alice_id).await;
    let points = async || -> i64 {
        picsou::db::query_scalar("SELECT COUNT(*) FROM balance_snapshot")
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    let drawn = points().await;
    assert!(drawn > 0);
    let asked = sync(&app, &alice, "my-club").await;
    assert_eq!(asked.status, 202, "{}", asked.text());
    assert_eq!(asked.header("cache-control"), Some("no-store"));
    let asked = asked.json();
    assert_eq!(
        (
            &asked["connected"],
            &asked["isActive"],
            &asked["syncStatus"]
        ),
        (&json!(true), &json!(true), &json!("QUEUED")),
        "{asked}"
    );
    assert_eq!(
        received(&server, "/sync").await[1],
        json!({"sessionState": RENEWED})
    );
    assert_eq!(status(&alice, "my-club").await["syncStatus"], "SUCCESS");
    assert_eq!(accounts_of(&app, alice_id).await, accounts);
    assert_eq!(positions(&app, alice_id).await, held);
    assert_eq!(points().await, drawn);
}

#[tokio::test]
async fn a_sync_writes_only_the_accounts_of_its_connector_and_its_member() {
    let club_server = connector(KEY, ok(manifest())).await;
    let mut other = manifest();
    other["name"] = json!("Other Club");
    let other_server = connector(OTHER_KEY, ok(other)).await;
    let app = app(&[
        ("my-club", &club_server.uri(), KEY),
        ("other", &other_server.uri(), OTHER_KEY),
    ])
    .await;
    let (alice, alice_id) = member(&app, "alice").await;
    let (bob, bob_id) = member(&app, "bob").await;
    let wallet = |balance: &str| {
        snapshot(json!([
            {"id": "wallet", "name": "Wallet", "type": "CHECKING", "currency": "EUR", "balance": balance}
        ]))
    };
    let _initiate = opens(&club_server, KEY).await;
    let _elsewhere = opens(&other_server, OTHER_KEY).await;
    let _other = answers(
        &other_server,
        OTHER_KEY,
        "/sync",
        synced(SESSION, wallet("40.00")),
    )
    .await;

    // The same account id at two connectors and for two members: three accounts.
    let first = answers(&club_server, KEY, "/sync", synced(SESSION, wallet("10.00"))).await;
    connect(&app, &alice, "my-club").await;
    connect(&app, &alice, "other").await;
    drop(first);
    let second = answers(&club_server, KEY, "/sync", synced(SESSION, wallet("20.00"))).await;
    connect(&app, &bob, "my-club").await;
    drop(second);
    let alices = [
        ("ext_my-club_wallet".to_owned(), d("10.00")),
        ("ext_other_wallet".to_owned(), d("40.00")),
    ];
    assert_eq!(written(&app, alice_id).await, alices);
    assert_eq!(
        written(&app, bob_id).await,
        [("ext_my-club_wallet".to_owned(), d("20.00"))]
    );

    // Bob's next sync moves his account, and nobody else's.
    let _third = answers(&club_server, KEY, "/sync", synced(SESSION, wallet("30.00"))).await;
    assert_eq!(sync(&app, &bob, "my-club").await.status, 202);
    assert_eq!(written(&app, alice_id).await, alices);
    assert_eq!(
        written(&app, bob_id).await,
        [("ext_my-club_wallet".to_owned(), d("30.00"))]
    );
    // A member without a connection has nothing to sync.
    let nothing = sync(&app, &bob, "other").await;
    assert_eq!(
        (nothing.status.as_u16(), nothing.json()["code"].clone()),
        (422, json!("SESSION_EXPIRED"))
    );
    assert_eq!(received(&other_server, "/sync").await.len(), 1);
}

#[tokio::test]
async fn a_snapshot_that_cannot_be_trusted_writes_nothing_and_keeps_the_renewed_session() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let _initiate = opens(&server, KEY).await;
    let good = answers(&server, KEY, "/sync", synced(SESSION, club())).await;
    connect(&app, &alice, "my-club").await;
    drop(good);
    let accounts = accounts_of(&app, alice_id).await;
    let held = positions(&app, alice_id).await;
    assert_eq!((accounts.len(), held.len()), (2, 2));

    // The connector says its read was partial, or its figures do not add up.
    let mut partial = club();
    partial["snapshotComplete"] = json!(false);
    partial["accounts"][1]["balance"] = json!("1.00");
    let mut short = club();
    short["accounts"][1]["balance"] = json!("1.00");
    short["accounts"][0]["holdings"]
        .as_array_mut()
        .unwrap()
        .pop();
    // A field the contract does not know, a type the manifest does not declare, positions left
    // out of an account that holds some, something beside the snapshot.
    let mut unknown = club();
    unknown["accounts"][1]["iban"] = json!("FR76");
    unknown["accounts"][1]["balance"] = json!("1.00");
    let mut undeclared = club();
    undeclared["accounts"][1]["type"] = json!("SAVINGS");
    undeclared["accounts"][1]["balance"] = json!("1.00");
    let mut without_positions = club();
    without_positions["accounts"][0]
        .as_object_mut()
        .unwrap()
        .remove("holdings");
    without_positions["accounts"][1]["balance"] = json!("1.00");
    let beside = json!({"sessionState": "session-7", "snapshot": club(), "extra": true});
    let cases = [
        (
            synced("session-1", partial),
            "PORTFOLIO_INCOMPLETE",
            "session-1",
        ),
        (
            synced("session-2", short),
            "PORTFOLIO_INCOMPLETE",
            "session-2",
        ),
        (synced("session-3", unknown), "INVALID_DATA", "session-3"),
        (synced("session-4", undeclared), "INVALID_DATA", "session-4"),
        (
            synced("session-5", without_positions),
            "INVALID_DATA",
            "session-5",
        ),
        (
            ok(json!({"sessionState": "session-6"})),
            "INVALID_DATA",
            "session-6",
        ),
        (ok(beside), "INVALID_DATA", "session-7"),
        // The connector's own refusal brings no session: the last one is kept.
        (
            refusal(502, "UPSTREAM_FORMAT_CHANGED"),
            "UPSTREAM_FORMAT_CHANGED",
            "session-7",
        ),
    ];
    for (answer, code, kept) in cases {
        let refused = answers(&server, KEY, "/sync", answer).await;
        assert_eq!(sync(&app, &alice, "my-club").await.status, 202, "{code}");
        drop(refused);
        let read = status(&alice, "my-club").await;
        assert_eq!(
            (
                &read["isActive"],
                &read["syncStatus"],
                &read["lastSyncError"]
            ),
            (&json!(true), &json!("FAILED"), &json!(code)),
            "{kept}: {read}"
        );
        assert_eq!(accounts_of(&app, alice_id).await, accounts, "{kept}");
        assert_eq!(positions(&app, alice_id).await, held, "{kept}");
        // A snapshot that is refused does not cost the member a sign-in.
        assert_eq!(session_of(&app, "my-club", alice_id).await, kept);
    }

    // The next good one is written, with the session kept all along.
    let _good = answers(&server, KEY, "/sync", synced(RENEWED, club())).await;
    assert_eq!(sync(&app, &alice, "my-club").await.status, 202);
    assert_eq!(status(&alice, "my-club").await["syncStatus"], "SUCCESS");
    assert_eq!(
        received(&server, "/sync").await.last(),
        Some(&json!({"sessionState": "session-7"}))
    );
}

#[tokio::test]
async fn a_renewed_session_too_large_is_refused_and_the_stored_one_stays() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let _initiate = opens(&server, KEY).await;
    let huge = "x".repeat(300 * 1024);
    let _sync = answers(&server, KEY, "/sync", synced(&huge, club())).await;
    connect(&app, &alice, "my-club").await;
    settle(&app).await;
    assert_eq!(status(&alice, "my-club").await["syncStatus"], "FAILED");
    assert_eq!(session_of(&app, "my-club", alice_id).await, SESSION);
    assert!(accounts_of(&app, alice_id).await.is_empty());
}

#[tokio::test]
async fn a_position_no_market_quotes_keeps_the_value_the_connector_gave() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let _initiate = opens(&server, KEY).await;
    let _sync = answers(&server, KEY, "/sync", synced(SESSION, club())).await;
    connect(&app, &alice, "my-club").await;

    let accounts = accounts_of(&app, alice_id).await;
    let portfolio = accounts
        .iter()
        .find(|a| a.external_account_id.as_deref() == Some("ext_my-club_portfolio"))
        .expect("the portfolio");
    let route = format!("/api/accounts/{}/holdings", portfolio.id);
    let holdings = alice.get(&route).send().await.json();
    let line = |isin: Option<&str>| {
        let lines = holdings.as_array().unwrap().iter();
        let mut found = lines.filter(|h| h["isin"].as_str() == isin);
        found.next().unwrap_or_else(|| panic!("{holdings}")).clone()
    };
    // No price source answers in a test: one position has no identifier, the other an ISIN
    // no market knows.
    let unlisted = line(None);
    assert!(
        unlisted["ticker"]
            .as_str()
            .unwrap()
            .starts_with("UNLISTED-"),
        "{unlisted}"
    );
    assert_eq!(unlisted["currentValueEur"].as_f64(), Some(2000.0));
    assert_eq!(unlisted["costBasisEur"].as_f64(), Some(1500.0));
    let unquoted = line(Some("FR0019990001"));
    assert_eq!(unquoted["currentValueEur"].as_f64(), Some(1000.0));
    assert_eq!(unquoted["costBasisEur"].as_f64(), Some(500.0));
    let list = alice.get("/api/accounts").send().await.json();
    let shown = list.as_array().unwrap().iter();
    let worth: Vec<Option<f64>> = shown
        .filter(|a| a["id"] == portfolio.id)
        .map(|a| a["currentBalanceEur"].as_f64())
        .collect();
    assert_eq!(worth, [Some(3000.0)]);
}

#[tokio::test]
async fn the_daily_sync_runs_only_the_connectors_whose_manifest_allows_it() {
    let club_server = connector(KEY, ok(manifest())).await;
    let mut attended = manifest();
    attended["name"] = json!("Other Club");
    attended["capabilities"]["unattendedSync"] = json!(false);
    let other_server = connector(OTHER_KEY, ok(attended)).await;
    let app = app(&[
        ("my-club", &club_server.uri(), KEY),
        ("other", &other_server.uri(), OTHER_KEY),
    ])
    .await;
    let (alice, alice_id) = member(&app, "alice").await;
    let (_bob, bob_id) = member(&app, "bob").await;
    let _initiate = opens(&club_server, KEY).await;
    let _elsewhere = opens(&other_server, OTHER_KEY).await;
    let _sync = answers(&club_server, KEY, "/sync", synced(RENEWED, club())).await;
    let _other = answers(&other_server, OTHER_KEY, "/sync", synced(RENEWED, club())).await;
    connect(&app, &alice, "my-club").await;
    connect(&app, &alice, "other").await;
    scheduler_started(&app).await;
    let calls = async || {
        (
            received(&club_server, "/sync").await.len(),
            received(&other_server, "/sync").await.len(),
        )
    };
    assert_eq!(calls().await, (1, 1));

    // Nobody is there: one connector may sync with the stored session, the other waits for
    // its member. A member without a connection is asked nothing.
    let alice = a_day_later(&app, "alice").await;
    assert_eq!(calls().await, (2, 1));
    assert_eq!(status(&alice, "my-club").await["syncStatus"], "SUCCESS");
    assert_eq!(accounts_of(&app, alice_id).await.len(), 4);
    assert!(accounts_of(&app, bob_id).await.is_empty());
    // The member asks: it syncs as any other.
    assert_eq!(sync(&app, &alice, "other").await.status, 202);
    assert_eq!(calls().await, (2, 2));
}

#[tokio::test]
async fn a_session_that_cannot_be_read_asks_its_member_to_sign_in_again() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let _initiate = opens(&server, KEY).await;
    let _sync = answers(&server, KEY, "/sync", synced(RENEWED, club())).await;
    connect(&app, &alice, "my-club").await;
    picsou::db::query("UPDATE sidecar_session SET session_state = 'unreadable'")
        .execute(&app.state.db)
        .await
        .unwrap();

    let results = resync_scheduled(&app.state, alice_id).await;

    let found = results.iter().find(|result| result.source == "ext-my-club");
    let result = found.expect("the connector's result");
    assert_eq!(result.status, SyncStatus::NeedsReauth);
    assert_eq!(result.message, "INVALID_SESSION_STATE");
}

#[tokio::test]
async fn a_session_is_only_ever_sent_to_the_connector_it_was_opened_with() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let (bob, _) = member(&app, "bob").await;
    let _initiate = opens(&server, KEY).await;
    let syncing = answers(&server, KEY, "/sync", synced(SESSION, club())).await;
    connect(&app, &alice, "my-club").await;
    connect(&app, &bob, "my-club").await;
    scheduler_started(&app).await;
    assert_eq!(received(&server, "/sync").await.len(), 2);

    // The id now points at another address: the session opened at the first one stays here.
    picsou::db::query("UPDATE sidecar_session SET connector_url = $1 WHERE member_id = $2")
        .bind("https://elsewhere.example")
        .bind(alice_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let alice = a_day_later(&app, "alice").await;
    let bob = app.login("bob", "password-1234").await;
    let refused = sync(&app, &alice, "my-club").await;
    assert_eq!(
        (refused.status.as_u16(), refused.json()["code"].clone()),
        (422, json!("SESSION_EXPIRED"))
    );
    let read = status(&alice, "my-club").await;
    assert_eq!(
        (
            &read["connected"],
            &read["isActive"],
            &read["lastSyncError"]
        ),
        (&json!(true), &json!(false), &json!("SESSION_EXPIRED"))
    );
    // Bob's was synced by the daily run, twice at most were it doubled: Alice's never left.
    let sent = received(&server, "/sync").await;
    assert_eq!(sent.len(), 3, "{sent:?}");

    // A session the provider ended waits for its member too.
    drop(syncing);
    let _ended = answers(&server, KEY, "/sync", refusal(401, "SESSION_EXPIRED")).await;
    assert_eq!(sync(&app, &bob, "my-club").await.status, 202);
    let read = status(&bob, "my-club").await;
    assert_eq!(
        (
            &read["connected"],
            &read["isActive"],
            &read["lastSyncError"]
        ),
        (&json!(true), &json!(false), &json!("SESSION_EXPIRED"))
    );
    let again = sync(&app, &bob, "my-club").await;
    assert_eq!(
        (again.status.as_u16(), again.json()["code"].clone()),
        (422, json!("SESSION_EXPIRED"))
    );
    assert_eq!(received(&server, "/sync").await.len(), 4);
}

#[tokio::test]
async fn a_connector_that_is_not_ready_syncs_nothing_and_syncs_are_limited() {
    let server = MockServer::start().await;
    let serves = wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/manifest"))
        .respond_with(ok(manifest()))
        .mount_as_scoped(&server)
        .await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    let (alice, _) = member(&app, "alice").await;
    let _initiate = opens(&server, KEY).await;
    let _sync = answers(&server, KEY, "/sync", synced(SESSION, club())).await;
    connect(&app, &alice, "my-club").await;
    scheduler_started(&app).await;

    // Ten syncs a minute for an address and a connector; the eleventh says how long to wait.
    for _ in 0..10 {
        assert_eq!(sync(&app, &alice, "my-club").await.status, 202);
    }
    let limited = sync(&app, &alice, "my-club").await;
    assert_eq!(limited.status, 429);
    assert_eq!(limited.header("retry-after"), Some("60"));
    assert_eq!(received(&server, "/sync").await.len(), 11);

    // The connector stops serving its manifest: nothing is asked of it, and the daily run
    // leaves the connection as it is.
    drop(serves);
    app.clock.advance(Duration::from_secs(11 * 60));
    let unavailable = sync(&app, &alice, "my-club").await;
    assert_eq!(
        (
            unavailable.status.as_u16(),
            unavailable.json()["code"].clone()
        ),
        (422, json!("CONNECTOR_UNAVAILABLE"))
    );
    let alice = a_day_later(&app, "alice").await;
    assert_eq!(received(&server, "/sync").await.len(), 11);
    let read = status(&alice, "my-club").await;
    assert_eq!(
        (&read["isActive"], &read["syncStatus"]),
        (&json!(true), &json!("SUCCESS"))
    );
}

/// What the instance status reports to an administrator.
async fn issues(administrator: &Client) -> Value {
    let read = administrator.get("/api/admin/instance-status").send().await;
    assert_eq!(read.status, 200, "{}", read.text());
    read.json()["issues"].clone()
}

#[tokio::test]
async fn a_connector_in_use_that_is_not_ready_is_an_issue_of_the_instance() {
    let server = MockServer::start().await;
    let serves = wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/manifest"))
        .respond_with(ok(manifest()))
        .mount_as_scoped(&server)
        .await;
    // A second connector is down from the start, and nobody is connected to it.
    let app = app(&[
        ("my-club", &server.uri(), KEY),
        ("unused", "http://127.0.0.1:9", OTHER_KEY),
    ])
    .await;
    let (alice, _) = member(&app, "alice").await;
    let administrator = app.login_admin().await;
    let _initiate = opens(&server, KEY).await;
    let _sync = answers(&server, KEY, "/sync", synced(SESSION, club())).await;
    connect(&app, &alice, "my-club").await;
    assert_eq!(issues(&administrator).await, json!([]));

    // One that is only slow is not said to be down.
    drop(serves);
    let slow = wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/manifest"))
        .respond_with(ok(manifest()).set_delay(Duration::from_millis(2500)))
        .mount_as_scoped(&server)
        .await;
    app.clock.advance(Duration::from_secs(11 * 60));
    let administrator = app.login_admin().await;
    assert_eq!(issues(&administrator).await, json!([]));
    // Its read ends beside the answer, before the next check.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    drop(slow);

    // The connector a member is connected to refuses the key, then stops answering.
    let refuses = wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/manifest"))
        .respond_with(
            ResponseTemplate::new(401)
                .insert_header("WWW-Authenticate", "Picsou-Sidecar-Key")
                .set_body_json(json!({"detail": "UNAUTHORIZED"})),
        )
        .mount_as_scoped(&server)
        .await;
    app.clock.advance(Duration::from_secs(11 * 60));
    let administrator = app.login_admin().await;
    assert_eq!(
        issues(&administrator).await,
        json!([{"code": "CONNECTOR_UNAUTHORIZED", "sidecar": "my-club", "expectedBase": null, "name": "My Club"}])
    );
    drop(refuses);
    app.clock.advance(Duration::from_secs(60));
    assert_eq!(
        issues(&administrator).await,
        json!([{"code": "CONNECTOR_UNREACHABLE", "sidecar": "my-club", "expectedBase": null, "name": "My Club"}])
    );
    // One that takes the call and never answers is reported too, in the time the alert has.
    let hangs = wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/manifest"))
        .respond_with(ok(manifest()).set_delay(Duration::from_secs(30)))
        .mount_as_scoped(&server)
        .await;
    app.clock.advance(Duration::from_secs(60));
    assert_eq!(
        issues(&administrator).await[0]["code"],
        "CONNECTOR_UNREACHABLE"
    );
    drop(hangs);
    // Named as its members know it, here and in the administrator's list: the name their
    // connections kept. A connector nobody ever connected to has its id alone.
    let listed = administrator.get("/api/admin/external-connectors");
    assert_eq!(
        listed.send().await.json(),
        json!([
            {"id": "my-club", "status": "UNREACHABLE", "name": "My Club", "connections": 1},
            {"id": "unused", "status": "UNREACHABLE", "connections": 0}
        ])
    );
}
