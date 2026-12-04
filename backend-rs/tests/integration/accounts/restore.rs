//! GET /api/accounts/deleted and POST /api/accounts/{id}/restore.

use picsou::ledger::accounts;
use picsou::testing::{Client, Response, TestApp};
use reqwest::StatusCode;

use super::support::{PASSWORD, account, admin_member, exec, ids, num, share, snapshot};

async fn delete(client: &Client, id: i64) {
    let status = client
        .delete(&format!("/api/accounts/{id}"))
        .send()
        .await
        .status;
    assert_eq!(status, StatusCode::NO_CONTENT, "delete account {id}");
}

async fn restore(client: &Client, id: i64) -> Response {
    client
        .post(&format!("/api/accounts/{id}/restore"))
        .send()
        .await
}

async fn count(client: &Client, path: &str) -> usize {
    client
        .get(path)
        .send()
        .await
        .json()
        .as_array()
        .expect("a list")
        .len()
}

async fn set_external_id(app: &TestApp, id: i64, external_id: &str) {
    exec(
        app,
        &format!(
            "UPDATE account SET is_manual = false, provider = 'Wise', \
             external_account_id = '{external_id}' WHERE id = {id}"
        ),
    )
    .await;
}

#[tokio::test]
async fn restore_brings_back_history_transactions_holdings_and_shares() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let (_, bob) = app.create_member("bob", PASSWORD).await;
    let id = account(&app, me, "Livret Vacances", "SAVINGS", "1500").await;
    exec(
        &app,
        &format!(
            "UPDATE account SET provider = 'BoursoBank', institution_name = 'BoursoBank' WHERE id = {id}; \
             INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, created_at, is_manual, budget_neutral) \
             VALUES ({id}, '2026-01-10', 'Opening deposit', 1500, 'EUR', now(), true, false); \
             INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) \
             VALUES ({id}, 'CW8', 3, now(), now())"
        ),
    )
    .await;
    snapshot(&app, id, "2026-01-10", "1500", "1500").await;
    share(&app, id, me, "60").await;
    share(&app, id, bob, "40").await;
    let admin = app.login_admin().await;
    let bob_client = app.login("bob", PASSWORD).await;

    delete(&admin, id).await;
    assert!(ids(&admin.get("/api/accounts").send().await.json()).is_empty());
    let listed = admin.get("/api/accounts/deleted").send().await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text());
    let listed = listed.json();
    assert_eq!(listed.as_array().expect("a list").len(), 1);
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["name"], "Livret Vacances");
    assert_eq!(listed[0]["institutionName"], "BoursoBank");
    assert!(listed[0]["deletedAt"].is_string());

    // A co-owner neither sees nor restores the owner's deleted account.
    assert_eq!(count(&bob_client, "/api/accounts/deleted").await, 0);
    assert_eq!(restore(&bob_client, id).await.status, StatusCode::NOT_FOUND);

    let restored = restore(&admin, id).await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.text());
    let body = restored.json();
    assert_eq!(body["id"], id);
    assert_eq!(body["isOwner"], true);
    assert_eq!(count(&admin, "/api/accounts/deleted").await, 0);
    assert_eq!(
        ids(&admin.get("/api/accounts").send().await.json()),
        vec![id]
    );
    let history = format!("/api/accounts/{id}/history?from=2026-01-01&to=2026-01-31");
    assert_eq!(count(&admin, &history).await, 1);
    assert_eq!(
        count(&admin, &format!("/api/accounts/{id}/transactions")).await,
        1
    );
    assert_eq!(
        count(&admin, &format!("/api/accounts/{id}/holdings")).await,
        1
    );
    let bob_view = bob_client
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    assert_eq!(bob_view["isOwner"], false);
    assert_eq!(num(&bob_view["sharePercent"]), "40.000");
}

#[tokio::test]
async fn restore_returns_404_for_unknown_live_or_other_members_account() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let (_, bob) = app.create_member("bob", PASSWORD).await;
    let live = account(&app, me, "Live", "CHECKING", "100").await;
    let bobs = account(&app, bob, "Bob Checking", "CHECKING", "200").await;
    let admin = app.login_admin().await;
    delete(&app.login("bob", PASSWORD).await, bobs).await;

    assert_eq!(count(&admin, "/api/accounts/deleted").await, 0);
    for target in [999_999, live, bobs] {
        let status = restore(&admin, target).await.status;
        assert_eq!(status, StatusCode::NOT_FOUND, "account {target}");
    }
}

#[tokio::test]
async fn restore_refuses_a_live_duplicate_by_external_id_or_iban_and_currency() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let admin = app.login_admin().await;

    let old_jar = account(&app, me, "Wise Old", "SAVINGS", "100").await;
    set_external_id(&app, old_jar, "wise_jar_101").await;
    delete(&admin, old_jar).await;
    let new_jar = account(&app, me, "Wise New", "SAVINGS", "200").await;
    set_external_id(&app, new_jar, "wise_jar_101").await;
    let conflict = restore(&admin, old_jar).await;
    assert_eq!(conflict.status, StatusCode::CONFLICT);
    assert_eq!(conflict.json()["code"], "ACCOUNT_RESTORE_DUPLICATE");

    let old_eur = account(&app, me, "Courant Old", "CHECKING", "50").await;
    let old_usd = account(&app, me, "Courant USD", "CHECKING", "50").await;
    let new_eur = account(&app, me, "Courant New", "CHECKING", "80").await;
    exec(
        &app,
        &format!(
            "UPDATE account SET iban = 'FR7600000000000000000000000' WHERE id IN ({old_eur}, {old_usd}); \
             UPDATE account SET currency = 'USD' WHERE id = {old_usd}"
        ),
    )
    .await;
    delete(&admin, old_eur).await;
    delete(&admin, old_usd).await;
    exec(
        &app,
        &format!("UPDATE account SET iban = 'FR7600000000000000000000000' WHERE id = {new_eur}"),
    )
    .await;
    let conflict = restore(&admin, old_eur).await;
    assert_eq!(conflict.status, StatusCode::CONFLICT);
    assert_eq!(conflict.json()["code"], "ACCOUNT_RESTORE_DUPLICATE");
    // The same IBAN in another currency is another pocket of a multi-currency account.
    let other_currency = restore(&admin, old_usd).await;
    assert_eq!(
        other_currency.status,
        StatusCode::OK,
        "{}",
        other_currency.text()
    );
}

#[tokio::test]
async fn restored_account_is_matched_again_by_its_external_id() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let admin = app.login_admin().await;
    let jar = account(&app, me, "Wise Jar", "SAVINGS", "300").await;
    set_external_id(&app, jar, "wise_jar_1").await;
    delete(&admin, jar).await;
    // The guard behind the syncs' "skipping resurrection" log.
    let guarded = accounts::exists_soft_deleted_by_external_id(&app.state.db, "wise_jar_1", me);
    assert!(guarded.await.unwrap());

    assert_eq!(restore(&admin, jar).await.status, StatusCode::OK);
    let guarded = accounts::exists_soft_deleted_by_external_id(&app.state.db, "wise_jar_1", me);
    assert!(!guarded.await.unwrap());
    let matched = accounts::find_by_external_id_and_member(&app.state.db, "wise_jar_1", me)
        .await
        .unwrap()
        .expect("the restored jar matches on external_account_id");
    assert_eq!(matched.id, jar);
}

#[tokio::test]
async fn restore_refuses_a_wallet_account_whose_wallet_was_removed() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let admin = app.login_admin().await;

    let wallet = account(&app, me, "EVM wallet", "CRYPTO", "10").await;
    exec(
        &app,
        &format!(
            "UPDATE account SET is_manual = false, provider = 'Wallet', \
             external_account_id = 'wallet_evm_987654' WHERE id = {wallet}"
        ),
    )
    .await;
    delete(&admin, wallet).await;

    let refused = restore(&admin, wallet).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.json()["code"], "ACCOUNT_RESTORE_WALLET_REMOVED");
    assert_eq!(count(&admin, "/api/accounts/deleted").await, 1);
}

#[tokio::test]
async fn deleting_a_sidecar_account_never_deadlocks_against_connector_write_lock() {
    use std::time::Duration;

    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;

    let cmes_id = account(&app, me, "PEE CMES", "SAVINGS", "100").await;
    exec(
        &app,
        &format!(
            "UPDATE account SET is_manual = false, provider = 'CMES', \
             external_account_id = 'cmes_pee_1' WHERE id = {cmes_id}; \
             INSERT INTO sidecar_session (bank, member_id, session_state) \
             VALUES ('CMES', {me}, 'enc')"
        ),
    )
    .await;

    // Hold the connector write lock (as a CMES login/disconnect handler does), start deleting the
    // account, and then open a DB write transaction locking the account row while still holding
    // the connector lock. If account deletion acquired `db.begin()` before
    // `cmes_logins.write_lock()`, this deterministically AB-BA deadlocks on both SQLite
    // (`writer_gate`) and PostgreSQL (`account` row lock).
    let guard = app.state.connectors.cmes_logins.write_lock().await;
    let state = app.state.clone();
    let delete_task = tokio::spawn(async move {
        picsou::accounts::connection::delete_account_with_impact(&state, me, cmes_id).await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        !delete_task.is_finished(),
        "delete must wait for the connector write lock"
    );

    let mut tx = tokio::time::timeout(Duration::from_secs(3), app.state.db.begin())
        .await
        .expect("db.begin() must not deadlock while connector write lock is held")
        .expect("begin tx");
    let locked_id: i64 = tokio::time::timeout(
        Duration::from_secs(3),
        picsou::db::query_scalar("SELECT id FROM account WHERE id = $1 FOR UPDATE")
            .bind(cmes_id)
            .fetch_one(&mut tx),
    )
    .await
    .expect("locking the account row must not deadlock while connector write lock is held")
    .expect("lock account row");
    assert_eq!(locked_id, cmes_id);
    drop(tx);
    drop(guard);

    let impact = tokio::time::timeout(Duration::from_secs(3), delete_task)
        .await
        .expect("account delete must complete once connector write lock is released")
        .expect("delete task panicked")
        .expect("account delete succeeded");
    assert!(impact.removes_connection);

    let remaining_sessions: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM sidecar_session WHERE bank = 'CMES' AND member_id = $1",
    )
    .bind(me)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(remaining_sessions, 0);
}
