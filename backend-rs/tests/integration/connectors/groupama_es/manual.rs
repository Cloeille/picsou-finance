//! A plan handed over to the member must not be rewritten by a later statement.
use super::super::support::edit_account;
use super::*;
use picsou::ledger::{accounts, model::AccountType};

async fn changed_statement(server: &MockServer) {
    server.reset().await;
    let mut plans = portfolio();
    plans[0]["balanceEur"] = json!("60");
    plans[0]["positions"][0]["valueEur"] = json!("60");
    plans[0]["positions"][0]["label"] = json!("Replacement fund");
    answer(server, "/positions", plans).await;
}

#[tokio::test]
async fn the_import_waiting_on_a_manual_conversion_rechecks_ownership() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, &server, "saver", "30").await;
    let id = account_rows(&app).await[0].0;
    let before = history(&app, id).await;
    changed_statement(&server).await;
    let mut tx = app.state.db.begin().await.unwrap();
    picsou::db::query("UPDATE account SET type = 'PEER_LOAN', is_manual = true, current_balance = 0, name = 'Private loan' WHERE id = $1")
        .bind(id).execute(&mut tx).await.unwrap();
    let release = async {
        app.wait_for_blocked(1).await;
        tx.commit().await.unwrap();
    };
    let (queued, ()) = tokio::join!(client.post("/api/groupama-es/sync").send(), release);
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(&app).await;
    assert_eq!(
        client.get(STATUS).send().await.json()["syncStatus"],
        "SUCCESS"
    );
    let saved = accounts::find_by_id(&app.state.db, id)
        .await
        .unwrap()
        .unwrap();
    assert!(saved.is_manual);
    assert_eq!(saved.name, "Private loan");
    assert_eq!(saved.current_balance, d("0"));
    assert_eq!(saved.account_type, AccountType::PeerLoan);
    assert_eq!(history(&app, id).await, before);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account_holding WHERE name = 'Fonds A'"
        )
        .await,
        1
    );
}

#[tokio::test]
async fn a_second_category_change_leaves_the_former_plan_under_manual_control() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, &server, "saver", "30").await;
    let (id, external, _) = account_rows(&app).await.remove(0);
    for kind in ["PEER_LOAN", "BROKERAGE"] {
        edit_account(&app, &client, &external, kind, Some("Private")).await;
    }
    let before = history(&app, id).await;
    let manual = accounts::find_by_id(&app.state.db, id)
        .await
        .unwrap()
        .unwrap();
    assert!(manual.is_manual);
    changed_statement(&server).await;
    assert_eq!(
        client.post("/api/groupama-es/sync").send().await.status,
        202
    );
    settle(&app).await;
    assert_eq!(
        client.get(STATUS).send().await.json()["syncStatus"],
        "SUCCESS"
    );
    let saved = accounts::find_by_id(&app.state.db, id)
        .await
        .unwrap()
        .unwrap();
    assert!(saved.is_manual);
    assert_eq!(saved.account_type, AccountType::Brokerage);
    assert_eq!(saved.current_balance, manual.current_balance);
    assert_eq!(history(&app, id).await, before);
    assert_eq!(
        count(
            &app,
            "SELECT count(*) FROM account_holding WHERE name = 'Replacement fund'"
        )
        .await,
        0
    );
}

async fn converted_fund(server: &MockServer) -> (TestApp, Client, i64) {
    let app = app_with_sidecar(URL, server).await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, server, "saver", "30").await;
    let (id, external, _) = account_rows(&app).await.remove(0);
    for kind in ["PEER_LOAN", "BROKERAGE"] {
        edit_account(&app, &client, &external, kind, Some("Private")).await;
    }
    (app, client, id)
}

async fn converted_fund_rejects_bad_units(via_tool: bool, keep_cost: bool) {
    let server = MockServer::start().await;
    let (app, client, id) = converted_fund(&server).await;
    let url = format!("/api/accounts/{id}/holdings");
    let ticker = "GES-A1B2C3D4E5F6A1B2C3D4E5F6";
    let line = format!("{url}/{ticker}");
    let mcp = crate::mcp::StreamableClient::admin(&app, &["accounts:read", "accounts:write"]).await;
    let mut request = unit_edit(id, ticker);
    request["averageBuyIn"] = json!(7);
    if keep_cost {
        let saved = client.put(&line).json(&request).send().await;
        assert_eq!(saved.status, 200, "{}", saved.text());
        request.as_object_mut().unwrap().remove("averageBuyIn");
    }
    let before = client.get(&url).send().await.json();
    let snapshots = history(&app, id).await;
    assert_eq!(
        d(&before[0]["pnlEur"].to_string()),
        if keep_cost { d("9") } else { d("6") }
    );
    for (index, bad) in [json!(0), json!(-1), json!("0.000000001")]
        .into_iter()
        .enumerate()
    {
        request["quantity"] = bad;
        if via_tool {
            let (error, message) = mcp
                .call_tool(2 + index as i64, "upsert_holding", request.clone())
                .await;
            assert!(error && message.contains("Groupama"), "{message}");
        } else {
            let response = client.put(&line).json(&request).send().await;
            assert_eq!(response.status, 400, "{}", response.text());
        }
        assert_eq!(client.get(&url).send().await.json(), before);
        assert_eq!(history(&app, id).await, snapshots);
    }
}

#[tokio::test]
async fn http_rejects_cost_with_unknown_units_on_a_converted_fund() {
    converted_fund_rejects_bad_units(false, false).await;
}

#[tokio::test]
async fn mcp_rejects_cost_with_unknown_units_on_a_converted_fund() {
    converted_fund_rejects_bad_units(true, false).await;
}

#[tokio::test]
async fn neither_edit_can_reset_units_to_unknown_and_reuse_a_stored_cost() {
    converted_fund_rejects_bad_units(false, true).await;
    converted_fund_rejects_bad_units(true, true).await;
}

async fn check_fund_spelling(input: &str, units: i64) {
    let server = MockServer::start().await;
    let (app, client, id) = converted_fund(&server).await;
    let url = format!("/api/accounts/{id}/holdings");
    let before = client.get(&url).send().await.json();
    let snapshots = history(&app, id).await;
    let mcp = crate::mcp::StreamableClient::admin(&app, &["accounts:read", "accounts:write"]).await;
    let mut request = unit_edit(id, input);
    request["quantity"] = json!(units);
    request["averageBuyIn"] = json!(7);
    let (error, message) = mcp.call_tool(2, "upsert_holding", request).await;
    let after = client.get(&url).send().await.json();
    if units == 0 {
        assert!(error && message.contains("Groupama"), "{message}");
        assert_eq!(after, before);
    } else {
        assert!(!error, "{message}");
        assert_eq!(after.as_array().unwrap().len(), 1);
        assert_eq!(after[0]["ticker"], before[0]["ticker"]);
        assert_eq!(d(&after[0]["quantity"].to_string()), d("3"));
        assert_eq!(d(&after[0]["currentValueEur"].to_string()), d("30"));
        assert_eq!(d(&after[0]["pnlEur"].to_string()), d("9"));
    }
    assert_eq!(history(&app, id).await, snapshots);
}

#[tokio::test]
async fn mcp_rejects_unknown_units_with_a_lowercase_private_key() {
    check_fund_spelling("ges-a1b2c3d4e5f6a1b2c3d4e5f6", 0).await;
}

#[tokio::test]
async fn mcp_rejects_unknown_units_with_a_padded_private_key() {
    check_fund_spelling(" GES-A1B2C3D4E5F6A1B2C3D4E5F6 ", 0).await;
}

#[tokio::test]
async fn mcp_reuses_the_original_fund_when_the_private_key_differs_in_case_or_spacing() {
    check_fund_spelling(" ges-a1b2c3d4e5f6a1b2c3d4e5f6 ", 3).await;
}

#[tokio::test]
async fn mcp_preserves_the_exact_key_of_a_previously_entered_private_fund() {
    check_legacy_key("ges-a1b2c3d4e5f6a1b2c3d4e5f6").await;
}

#[tokio::test]
async fn mcp_reuses_a_legacy_key_for_an_uppercase_request() {
    check_legacy_key("GES-A1B2C3D4E5F6A1B2C3D4E5F6").await;
}

#[tokio::test]
async fn mcp_refuses_ambiguous_fund_keys_without_changing_either_line() {
    let server = MockServer::start().await;
    let (app, client, id) = converted_fund(&server).await;
    let key = "GES-A1B2C3D4E5F6A1B2C3D4E5F6";
    // A previous manual entry coexists with the imported line.
    picsou::db::query("INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) VALUES ($1, $2, 1, $3, $3)")
        .bind(id).bind(key.to_ascii_lowercase()).bind(app.state.clock.now())
        .execute(&app.state.db).await.unwrap();
    let mcp = crate::mcp::StreamableClient::admin(&app, &["accounts:read", "accounts:write"]).await;
    let url = format!("/api/accounts/{id}/holdings");
    let before = client.get(&url).send().await.json();
    let snapshots = history(&app, id).await;
    let (error, message) = mcp
        .call_tool(2, "upsert_holding", unit_edit(id, &format!(" {key} ")))
        .await;
    assert!(error && message.contains("Groupama"), "{message}");
    assert_eq!(client.get(&url).send().await.json(), before);
    assert_eq!(history(&app, id).await, snapshots);
    let (error, message) = mcp.call_tool(3, "upsert_holding", unit_edit(id, key)).await;
    assert!(!error, "{message}");
    let after = client.get(&url).send().await.json();
    let lines = after.as_array().unwrap();
    assert_eq!(lines.len(), 2);
    for line in lines {
        let expected = if line["ticker"] == key { "3" } else { "1" };
        assert_eq!(d(&line["quantity"].to_string()), d(expected));
    }
}

async fn check_legacy_key(input: &str) {
    let server = MockServer::start().await;
    let (app, client, id) = converted_fund(&server).await;
    let ticker = "ges-a1b2c3d4e5f6a1b2c3d4e5f6";
    // Reproduce a line entered under its own spelling before key normalization.
    picsou::db::query("UPDATE account_holding SET ticker = $1 WHERE account_id = $2")
        .bind(ticker)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let before = history(&app, id).await;
    let mcp = crate::mcp::StreamableClient::admin(&app, &["accounts:read", "accounts:write"]).await;
    let (error, message) = mcp
        .call_tool(2, "upsert_holding", unit_edit(id, input))
        .await;
    assert!(!error, "{message}");
    let lines = client
        .get(&format!("/api/accounts/{id}/holdings"))
        .send()
        .await
        .json();
    assert_eq!(lines.as_array().unwrap().len(), 1);
    assert_eq!(lines[0]["ticker"], ticker);
    assert_eq!(d(&lines[0]["currentValueEur"].to_string()), d("30"));
    assert_eq!(d(&lines[0]["pnlEur"].to_string()), d("27"));
    assert_eq!(history(&app, id).await, before);
}

async fn check_manual_fund_edit(request: Value, cost: &str, gain: &str) {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, _) = admin(&app).await;
    direct_login(&app, &client, &server, "saver", "30").await;
    let (id, external, _) = account_rows(&app).await.remove(0);
    app.clock.advance(Duration::from_secs(86_400));
    let client = app.login_admin().await;
    for kind in ["PEER_LOAN", "BROKERAGE"] {
        edit_account(&app, &client, &external, kind, Some("Private")).await;
    }
    let before = history(&app, id).await;
    let account = client
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    assert_eq!(account["isManual"], true);
    assert_ne!(account["holdingDeletionLocked"], true);
    let url = format!("/api/accounts/{id}/holdings");
    let fund = &client.get(&url).send().await.json()[0];
    assert_eq!(fund["ticker"], "GES-A1B2C3D4E5F6A1B2C3D4E5F6");
    assert_eq!(d(&fund["currentValueEur"].to_string()), d("30"));
    let edited = client
        .put(&format!("{url}/GES-A1B2C3D4E5F6A1B2C3D4E5F6"))
        .json(&request)
        .send()
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    let saved = client.get(&url).send().await.json();
    for line in [&edited.json(), &saved[0]] {
        assert_eq!(line["ticker"], fund["ticker"]);
        assert_eq!(d(&line["quantity"].to_string()), d("3"));
        assert_eq!(line["currentValueEur"], fund["currentValueEur"]);
        if request["averageBuyIn"].is_null() {
            assert!(line["averageBuyIn"].is_null());
        } else {
            assert_eq!(d(&line["averageBuyIn"].to_string()), d("7"));
        }
        assert_eq!(d(&line["costBasisEur"].to_string()), d(cost));
        assert_eq!(d(&line["pnlEur"].to_string()), d(gain));
    }
    assert_eq!(history(&app, id).await, before);
    let initial: (Decimal, Decimal) = picsou::db::query_as(
        "SELECT balance, invested_amount FROM balance_snapshot WHERE account_id = $1 ORDER BY date LIMIT 1",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(initial, (d("30"), d("24")));
}

#[tokio::test]
async fn entering_units_for_a_converted_fund_retains_its_reported_value_and_gain() {
    check_manual_fund_edit(json!({"quantity": 3}), "24", "6").await;
}

#[tokio::test]
async fn editing_the_cost_of_a_converted_fund_keeps_its_value_and_past_investment() {
    check_manual_fund_edit(json!({"quantity": 3, "averageBuyIn": 7}), "21", "9").await;
}

#[tokio::test]
async fn a_manual_plan_cannot_keep_a_session_or_sms_alive_after_the_last_synced_plan_is_deleted() {
    let server = MockServer::start().await;
    let app = app_with_sidecar(URL, &server).await;
    let (client, owner) = admin(&app).await;
    answer(
        &server,
        "/initiate",
        json!({"mfaRequired":false,"sessionState":"browser"}),
    )
    .await;
    answer(&server, "/positions", two_plans()).await;
    assert_eq!(initiate(&client).await["mfaRequired"], false);
    settle(&app).await;
    let rows = account_rows(&app).await;
    assert_eq!(rows.len(), 2);
    let manual = rows[0].0;
    for kind in ["PEER_LOAN", "BROKERAGE"] {
        edit_account(&app, &client, &rows[0].1, kind, Some("Private")).await;
    }
    let before = history(&app, manual).await;
    server.reset().await;
    challenge(&server, "challenge").await;
    answer(&server, "/cancel", json!({})).await;
    assert_eq!(initiate(&client).await["processId"], "challenge");
    delete_with_impact(&client, rows[1].0, true).await;
    assert!(session_of(&app, BANK, owner).await.is_none());
    assert_eq!(
        complete(&client, "012345").await["code"],
        "AUTH_ATTEMPT_EXPIRED"
    );
    let remaining = accounts::find_by_id(&app.state.db, manual)
        .await
        .unwrap()
        .unwrap();
    assert!(remaining.is_manual);
    assert_eq!(remaining.account_type, AccountType::Brokerage);
    assert_eq!(history(&app, manual).await, before);
    assert_eq!(history(&app, rows[1].0).await, [d("30")]);
}
