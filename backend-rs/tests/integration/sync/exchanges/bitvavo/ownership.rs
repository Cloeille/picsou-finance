//! A Bitvavo sync owns the imported positions even after the member changes the account label.

use super::*;
use crate::connectors::support::edit_account;
use picsou::ledger::{
    accounts, holdings as stored_holdings, model::AccountType, prices::PriceNeeds,
};

#[tokio::test]
async fn a_bitvavo_refresh_waiting_for_a_manual_conversion_rechecks_ownership() {
    let (app, client, server, account) = connected().await;
    let id = account["id"].as_i64().unwrap();
    let sessions = get(&client, &format!("{EXCHANGE}/status")).await;
    let path = format!("{EXCHANGE}/{}/sync", sessions[0]["id"]);
    let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    let before = holdings(&app, id).await;
    let positions = imported_products(&app, id).await;
    assert_eq!(positions.len(), 3);
    replies(
        &server,
        ok(r#"[{"symbol":"EUR","available":"5","inOrder":"0"}]"#),
        ok("[]"),
    )
    .await;
    // Keep the conversion uncommitted. PostgreSQL still exposes the old wallet
    // to an unlocked SELECT, while an UPDATE must wait. SQLite serializes writers.
    let mut conversion = app.state.db.begin().await.unwrap();
    picsou::db::query(
        "UPDATE account SET type = 'PEER_LOAN', is_manual = true, current_balance = 0, \
         name = 'Personal loan', provider = 'Private' WHERE id = $1",
    )
    .bind(id)
    .execute(&mut conversion)
    .await
    .unwrap();
    let release = async {
        app.wait_for_blocked(1).await;
        conversion.commit().await.unwrap();
    };
    let (reply, ()) = tokio::join!(client.post(&path).send(), release);
    assert_eq!(reply.status, 200, "{}", reply.text());
    let saved = accounts::find_by_id(&app.state.db, id)
        .await
        .unwrap()
        .unwrap();
    assert!(saved.is_manual);
    assert_eq!(saved.account_type, AccountType::PeerLoan);
    assert_eq!(saved.name, "Personal loan");
    assert_eq!(saved.provider.as_deref(), Some("Private"));
    assert_eq!(saved.current_balance, d("0"));
    assert_eq!(holdings(&app, id).await, before);
    assert_eq!(imported_products(&app, id).await, positions);
    assert_eq!(
        get(&client, &format!("/api/accounts/{id}/positions")).await,
        json!([])
    );
    assert_eq!(
        snapshots::find_by_account(&app.state.db, id).await.unwrap(),
        history
    );
}

#[tokio::test]
async fn disconnecting_bitvavo_leaves_a_converted_manual_account_and_history_visible() {
    let (app, client, _server, account) = connected().await;
    let id = account["id"].as_i64().unwrap();
    let sessions = get(&client, &format!("{EXCHANGE}/status")).await;
    edit_account(
        &app,
        &client,
        "crypto_exchange_bitvavo",
        "PEER_LOAN",
        Some("Private"),
    )
    .await;
    let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    let removed = client
        .delete(&format!("{EXCHANGE}/{}", sessions[0]["id"]))
        .send()
        .await;
    assert_eq!(removed.status, 204, "{}", removed.text());
    assert_eq!(session_count(&app).await, 0);
    let account = accounts::find_by_id(&app.state.db, id)
        .await
        .unwrap()
        .expect("manual account retained");
    assert!(account.is_manual);
    assert_eq!(account.account_type, AccountType::PeerLoan);
    assert_eq!(
        snapshots::find_by_account(&app.state.db, id).await.unwrap(),
        history
    );
}

#[tokio::test]
async fn a_second_category_change_keeps_the_manual_wallet_out_of_sync_and_disconnect() {
    let (app, client, server, account) = connected().await;
    let id = account["id"].as_i64().unwrap();
    let sessions = get(&client, &format!("{EXCHANGE}/status")).await;
    let path = format!("{EXCHANGE}/{}", sessions[0]["id"]);
    for kind in ["PEER_LOAN", "BROKERAGE"] {
        edit_account(
            &app,
            &client,
            "crypto_exchange_bitvavo",
            kind,
            Some("Private"),
        )
        .await;
    }
    let db = &app.state.db;
    let manual = accounts::find_by_id(db, id).await.unwrap().unwrap();
    assert!(manual.is_manual);
    assert_eq!(manual.account_type, AccountType::Brokerage);
    let history = snapshots::find_by_account(db, id).await.unwrap();
    let before = holdings(&app, id).await;
    assert!(!before.is_empty());
    replies(
        &server,
        ok(r#"[{"symbol":"EUR","available":"5","inOrder":"0"}]"#),
        ok("[]"),
    )
    .await;
    let reply = client.post(&format!("{path}/sync")).send().await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(holdings(&app, id).await, before);
    assert_eq!(client.delete(&path).send().await.status, 204);
    assert_eq!(session_count(&app).await, 0);
    let kept = accounts::find_by_id(db, id)
        .await
        .unwrap()
        .expect("manual wallet retained");
    assert!(kept.is_manual);
    assert_eq!(kept.account_type, AccountType::Brokerage);
    assert_eq!(kept.current_balance, manual.current_balance);
    assert_eq!(snapshots::find_by_account(db, id).await.unwrap(), history);
}

#[tokio::test]
async fn reclassifying_a_bitvavo_wallet_preserves_its_quote_and_cost_only_edits() {
    let server = MockServer::start().await;
    let spot = r#"[{"symbol":"BVTEST","available":"3","inOrder":"0"}]"#;
    replies(&server, ok(spot), ok("[]")).await;
    public_prices(&server, ok(BVTEST_EUR)).await;
    let app = app_with(&server).await;
    let client = app.login_admin().await;
    let added = add(&client, credentials()).await;
    assert_eq!(added.status, 200, "{}", added.text());
    let id = added.json()["id"].as_i64().unwrap();
    let first = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    edit_account(
        &app,
        &client,
        "crypto_exchange_bitvavo",
        "BROKERAGE",
        Some("Savings"),
    )
    .await;

    let db = &app.state.db;
    let wallet = accounts::find_by_id(db, id).await.unwrap().unwrap();
    let lines = stored_holdings::find_by_account(db, id).await.unwrap();
    let mut crypto = PriceNeeds::default();
    crypto.crypto_ticker("BVTEST");
    assert_eq!(PriceNeeds::of(&wallet, &lines), crypto);

    // Price backfill and hourly refresh share this query. The same coin must
    // stay out of the securities candidates after a change of category.
    let tickers =
        |excluded| stored_holdings::distinct_tickers(db, Some((AccountType::Crypto, excluded)));
    assert_eq!(tickers(false).await.unwrap(), ["BVTEST"]);
    assert!(tickers(true).await.unwrap().is_empty());

    let detail = get(&client, &format!("/api/accounts/{id}")).await;
    assert_eq!(detail["cryptoPricesOnly"], true);
    let status = get(&client, &format!("{EXCHANGE}/status")).await;
    let sync = format!("{EXCHANGE}/{}/sync", status[0]["id"]);
    app.clock.advance(std::time::Duration::from_secs(86_400));
    let client = app.login_admin().await;
    replies(&server, ok(spot), ok("[]")).await;
    public_prices(&server, ResponseTemplate::new(503)).await;
    let refreshed = client.post(&sync).send().await;
    assert_eq!(refreshed.status, 200, "{}", refreshed.text());
    assert_eq!(refreshed.json()["id"], id);
    assert_eq!(refreshed.json()["cryptoPricesOnly"], true);
    let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    assert!(history.contains(&first[0]));
    assert_eq!(history.len(), 2);
    assert!(history.iter().all(|point| point.balance == d("6")));

    let mcp = crate::mcp::StreamableClient::admin(&app, &["accounts:read", "accounts:write"]).await;
    let mut args = json!({
        "accountId": id, "ticker": "BVTEST", "name": "Test", "quantity": 99,
        "currentPriceEur": 99, "averageBuyIn": 1
    });
    let (error, text) = mcp.call_tool(2, "upsert_holding", args.clone()).await;
    assert!(!error, "{text}");
    let lines: Value = serde_json::from_str(&text).unwrap();
    assert_line(&lines, "BVTEST", None, 3, Some(d("2")));
    assert_eq!(d(&lines[0]["averageBuyIn"].to_string()), d("1"));
    args["ticker"] = json!("NEW");
    let (error, text) = mcp.call_tool(3, "upsert_holding", args).await;
    assert!(error && text.contains("ticker"), "{text}");
}

#[tokio::test]
async fn neither_holding_delete_route_can_erase_a_bitvavo_price_or_edited_cost() {
    let (app, client, _server, account) = connected().await;
    let id = account["id"].as_i64().unwrap();
    let base = format!("/api/accounts/{id}/holdings");
    let saved = client
        .put(&format!("{base}/ETH"))
        .json(&json!({"quantity": 2, "averageBuyIn": 7}))
        .send()
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let before = get(&client, &base).await;
    let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    let deleted = client.delete(&format!("{base}/ETH")).send().await;
    assert_eq!(deleted.status, 400, "{}", deleted.text());
    let mcp = crate::mcp::StreamableClient::admin(&app, &["accounts:read", "accounts:write"]).await;
    let (error, text) = mcp
        .call_tool(
            2,
            "delete_holding",
            json!({
                "accountId": id, "ticker": "EUR"
            }),
        )
        .await;
    assert!(error && text.contains("synced"), "{text}");
    assert_eq!(account["holdingDeletionLocked"], true);
    let detail = get(&client, &format!("/api/accounts/{id}")).await;
    assert_eq!(detail["holdingDeletionLocked"], true);
    assert_eq!(get(&client, &base).await, before);
    assert_eq!(
        snapshots::find_by_account(&app.state.db, id).await.unwrap(),
        history
    );
}

async fn reject_wallet_liability(kind: &str) {
    let (app, client, _server, account) = connected().await;
    let id = account["id"].as_i64().unwrap();
    let db = &app.state.db;
    let original = accounts::find_by_id(db, id).await.unwrap();
    let history = snapshots::find_by_account(db, id).await.unwrap();
    let before = holdings(&app, id).await;
    let response = client
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({
            "name":"New label", "type":kind, "currency":"EUR", "isManual":false
        }))
        .send()
        .await;
    assert_eq!(response.status, 400, "{}", response.text());
    assert!(response.text().contains("Bitvavo"), "{}", response.text());
    assert_eq!(accounts::find_by_id(db, id).await.unwrap(), original);
    assert_eq!(holdings(&app, id).await, before);
    assert_eq!(snapshots::find_by_account(db, id).await.unwrap(), history);
}

#[tokio::test]
async fn a_synced_bitvavo_wallet_cannot_become_a_loan() {
    reject_wallet_liability("LOAN").await;
}

#[tokio::test]
async fn a_synced_bitvavo_wallet_cannot_become_credit_card_debt() {
    reject_wallet_liability("CREDIT_CARD").await;
}

async fn imported_products(app: &TestApp, id: i64) -> Vec<(String, String, Decimal)> {
    picsou::db::query_as(
        "SELECT product, ticker, quantity FROM crypto_exchange_position WHERE account_id = $1 ORDER BY product, ticker",
    ).bind(id).fetch_all(&app.state.db).await.unwrap()
}

#[tokio::test]
async fn manual_bitvavo_edits_do_not_show_archived_staking_as_live_positions() {
    let (app, client, _server, account) = connected().await;
    let id = account["id"].as_i64().unwrap();
    let path = format!("/api/accounts/{id}/positions");
    let stored = imported_products(&app, id).await;
    assert_eq!(get(&client, &path).await.as_array().unwrap().len(), 3);
    for kind in ["PEER_LOAN", "BROKERAGE"] {
        edit_account(
            &app,
            &client,
            "crypto_exchange_bitvavo",
            kind,
            Some("Private"),
        )
        .await;
    }
    let history = snapshots::find_by_account(&app.state.db, id).await.unwrap();
    let removed = client
        .delete(&format!("/api/accounts/{id}/holdings/ETH"))
        .send()
        .await;
    assert_eq!(removed.status, 204, "{}", removed.text());
    assert_eq!(get(&client, &path).await, json!([]));
    assert!(
        exchanges::get_positions(&app.state, id, admin_member(&app).await)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(imported_products(&app, id).await, stored);
    assert_eq!(
        snapshots::find_by_account(&app.state.db, id).await.unwrap(),
        history
    );
}
