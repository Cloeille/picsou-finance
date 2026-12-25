//! AccountServiceTest and AccountOwnershipServiceTest over HTTP: listing, create/update rules,
//! visibility, display preferences, snapshots, ownership and member isolation.

use picsou::testing::TestApp;
use reqwest::StatusCode;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::writer_free::{Slow, stays_writable_while};

use super::support::{PASSWORD, account, admin_member, d, exec, ids, num, share};

#[tokio::test]
async fn only_accounts_whose_provider_identifies_the_synced_bank_lock_the_picker() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member = admin_member(&app).await;
    for (external_id, provider, manual, locked) in [
        ("bnp_one", "BNP Paribas", false, true),
        ("bnp_two", "Hello bank!", false, true),
        ("cic_one", "CIC", false, true),
        ("cic_two", "Crédit Mutuel", false, true),
        ("bnp_manual", "BNP Paribas", true, false),
        ("cic_old", "Custom", false, false),
        ("other", "CIC", false, false),
    ] {
        let id = account(&app, member, "Savings", "SAVINGS", "50").await;
        picsou::db::query(
            "UPDATE account SET external_account_id = $1, provider = $2, is_manual = $3 \
             WHERE id = $4 AND member_id = $5",
        )
        .bind(external_id)
        .bind(provider)
        .bind(manual)
        .bind(id)
        .bind(member)
        .execute(&app.state.db)
        .await
        .unwrap();

        let response = admin.get(&format!("/api/accounts/{id}")).send().await;
        assert_eq!(response.status, StatusCode::OK);
        let row = response.json();
        assert_eq!(
            row.get("providerLocked"),
            locked.then(|| json!(true)).as_ref(),
            "{external_id}"
        );
        assert!(row.get("externalAccountId").is_none());
    }
}

#[tokio::test]
async fn create_stores_a_manual_cards_amount_owed_as_a_negative_debt_with_its_first_snapshot() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let r = admin
        .post("/api/accounts")
        .json(&json!({"name": "Visa", "type": "CREDIT_CARD", "currency": "EUR", "isManual": true, "currentBalance": 800}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let body = r.json();
    assert_eq!(num(&body["currentBalance"]), "-800");
    assert!(
        body.get("isOwner").is_none(),
        "create answers without a viewer"
    );
    let id = body["id"].as_i64().unwrap();
    let history = admin
        .get(&format!("/api/accounts/{id}/history"))
        .send()
        .await
        .json();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(num(&history[0]["balance"]), "-800.00000000");
}

#[tokio::test]
async fn create_scpi_ignores_the_typed_balance_and_forces_manual_eur() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let body = admin
        .post("/api/accounts")
        .json(&json!({"name": "SCPI", "type": "SCPI", "currency": "USD", "currentBalance": 900}))
        .send()
        .await
        .json();
    assert_eq!(num(&body["currentBalance"]), "0");
    assert_eq!(body["currency"], "EUR");
    assert_eq!(body["isManual"], true);
}

#[tokio::test]
async fn a_crowdfunding_contract_keeps_the_value_typed_on_create_and_update() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let created = admin
        .post("/api/accounts")
        .json(&json!({"name": "Bricks", "type": "CROWDFUNDING", "currency": "EUR", "currentBalance": 2500, "isManual": true}))
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let body = created.json();
    assert_eq!(body["type"], "CROWDFUNDING");
    assert_eq!(num(&body["currentBalance"]), "2500");
    let id = body["id"].as_i64().unwrap();

    let updated = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({"name": "Bricks", "type": "CROWDFUNDING", "currency": "EUR", "currentBalance": 2600, "isManual": true}))
        .send()
        .await;
    assert_eq!(updated.status, 200, "{}", updated.text());
    assert_eq!(num(&updated.json()["currentBalance"]), "2600");
}

#[tokio::test]
async fn create_validation_reports_every_field_and_a_future_opening_date() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let r = admin
        .post("/api/accounts")
        .json(&json!({"name": " ", "currency": "EURO", "currentBalance": -1, "color": "red", "openedAt": "2026-02-01"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let errors = &r.json()["errors"];
    assert_eq!(errors["name"], "must not be blank");
    assert_eq!(errors["type"], "must not be null");
    assert_eq!(errors["color"], "Color must be a valid hex color");
    assert_eq!(
        errors["currentBalance"],
        "must be greater than or equal to 0"
    );
    assert_eq!(
        errors["openedAt"],
        "must be a date in the past or in the present"
    );
    assert!(errors["currency"].is_string());
}

#[tokio::test]
async fn update_converting_to_scpi_is_rejected_while_holdings_remain() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let id = account(&app, me, "PEA", "PEA", "100").await;
    exec(&app, &format!("INSERT INTO account_holding (account_id, ticker, quantity, created_at, updated_at) VALUES ({id}, 'CW8.PA', 1, now(), now())")).await;
    let admin = app.login_admin().await;
    let r = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({"name": "PEA", "type": "SCPI", "currency": "EUR"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        r.json()["detail"],
        "Cannot convert an account that still has holdings to SCPI"
    );
}

#[tokio::test]
async fn update_same_balance_on_a_manual_ledger_adds_no_statement_and_a_new_one_is_manual() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = admin
        .post("/api/accounts")
        .json(&json!({"name": "Courant", "type": "CHECKING", "currency": "EUR", "isManual": true, "currentBalance": 100}))
        .send()
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    app.clock.advance(std::time::Duration::from_secs(60));
    let body = json!({"name": "Courant 2", "type": "CHECKING", "currency": "EUR", "isManual": true, "currentBalance": 100});
    admin
        .put(&format!("/api/accounts/{id}"))
        .json(&body)
        .send()
        .await;
    let kept: bool = picsou::db::query_scalar(
        "SELECT s.statement_entered_at = a.created_at FROM balance_snapshot s \
         JOIN account a ON a.id = s.account_id WHERE s.account_id = $1",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert!(kept, "the only statement is the one typed with the account");
    let body = json!({"name": "Courant 2", "type": "CHECKING", "currency": "EUR", "isManual": true, "currentBalance": 150});
    let updated = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&body)
        .send()
        .await
        .json();
    assert_eq!(num(&updated["currentBalance"]), "150");
    let (source, native): (String, Option<rust_decimal::Decimal>) = picsou::db::query_as(
        "SELECT source, native_balance FROM balance_snapshot WHERE account_id = $1",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(source, "MANUAL");
    assert_eq!(native, Some(super::support::d("150")));
}

#[tokio::test]
async fn find_all_excludes_hidden_accounts_unless_requested() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let shown = account(&app, me, "Shown", "CHECKING", "1").await;
    let hidden = account(&app, me, "Hidden", "CHECKING", "1").await;
    let admin = app.login_admin().await;
    let r = admin
        .put(&format!("/api/accounts/{hidden}/visibility"))
        .json(&json!({"hidden": true}))
        .send()
        .await;
    assert_eq!(r.json()["hidden"], true);
    assert_eq!(
        ids(&admin.get("/api/accounts").send().await.json()),
        vec![shown]
    );
    assert_eq!(
        ids(&admin
            .get("/api/accounts?includeHidden=true")
            .send()
            .await
            .json()),
        vec![shown, hidden]
    );
}

#[tokio::test]
async fn another_members_account_is_not_found_on_every_route() {
    let app = TestApp::with_admin().await;
    let (_, bob) = app.create_member("bob", PASSWORD).await;
    let theirs = account(&app, bob, "Bob", "CHECKING", "10").await;
    let admin = app.login_admin().await;
    for (method, path) in [
        ("GET", format!("/api/accounts/{theirs}")),
        ("GET", format!("/api/accounts/{theirs}/history")),
        ("GET", format!("/api/accounts/{theirs}/transactions")),
        ("GET", format!("/api/accounts/{theirs}/ownership")),
        ("GET", format!("/api/accounts/{theirs}/deletion-impact")),
        ("DELETE", format!("/api/accounts/{theirs}")),
        ("GET", format!("/api/history?accountIds={theirs}")),
        ("GET", format!("/api/history/pnl?accountIds={theirs}")),
    ] {
        let request = if method == "GET" {
            admin.get(&path)
        } else {
            admin.delete(&path)
        };
        assert_eq!(
            request.send().await.status,
            StatusCode::NOT_FOUND,
            "{method} {path}"
        );
    }
    let r = admin
        .put(&format!("/api/accounts/{theirs}/visibility"))
        .json(&json!({"hidden": true}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn display_order_writes_positions_keeps_collapse_and_rejects_bad_lists() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let a = account(&app, me, "A", "CHECKING", "1").await;
    let b = account(&app, me, "B", "CHECKING", "1").await;
    let admin = app.login_admin().await;
    let collapsed = admin
        .put(&format!("/api/accounts/{a}/display"))
        .json(&json!({"collapsed": true}))
        .send()
        .await
        .json();
    assert_eq!(collapsed["listCollapsed"], true);
    assert!(collapsed.get("listPosition").is_none());
    let ordered = admin
        .put("/api/accounts/display-order")
        .json(&json!({"accountIds": [b, a]}))
        .send()
        .await
        .json();
    assert_eq!(ids(&ordered), vec![b, a]);
    assert_eq!(ordered[1]["listPosition"], 1);
    assert_eq!(ordered[1]["listCollapsed"], true);
    let dup = admin
        .put("/api/accounts/display-order")
        .json(&json!({"accountIds": [a, a]}))
        .send()
        .await;
    assert_eq!(dup.status, StatusCode::BAD_REQUEST);
    let null = admin
        .put("/api/accounts/display-order")
        .json(&json!({"accountIds": null}))
        .send()
        .await;
    assert_eq!(null.status, StatusCode::UNPROCESSABLE_ENTITY);
    let unknown = admin
        .put("/api/accounts/display-order")
        .json(&json!({"accountIds": [a, 999_999]}))
        .send()
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    let after = admin.get(&format!("/api/accounts/{a}")).send().await.json();
    assert_eq!(after["listPosition"], 1, "a failed update saves nothing");
    admin
        .put("/api/accounts/display-order")
        .json(&json!({"accountIds": []}))
        .send()
        .await;
    assert!(
        admin
            .get(&format!("/api/accounts/{a}"))
            .send()
            .await
            .json()
            .get("listPosition")
            .is_none()
    );
}

#[tokio::test]
async fn pinning_an_account_is_a_per_viewer_display_pref_that_keeps_collapse() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let (_, bob) = app.create_member("bob", PASSWORD).await;
    let a = account(&app, me, "A", "REAL_ESTATE", "1").await;
    let b = account(&app, me, "B", "CHECKING", "1").await;
    let admin = app.login_admin().await;
    let split = admin
        .put(&format!("/api/accounts/{a}/ownership"))
        .json(&json!({"shares": [{"memberId": me, "sharePercent": 50}, {"memberId": bob, "sharePercent": 50}]}))
        .send()
        .await;
    assert_eq!(split.status, StatusCode::OK, "{}", split.text());
    let bob_client = app.login("bob", PASSWORD).await;
    admin
        .put(&format!("/api/accounts/{a}/display"))
        .json(&json!({"collapsed": true}))
        .send()
        .await;

    let pinned = admin
        .put(&format!("/api/accounts/{a}/pinned"))
        .json(&json!({"pinned": true}))
        .send()
        .await
        .json();
    assert_eq!(pinned["dashboardPinned"], true);
    assert_eq!(pinned["listCollapsed"], true);
    assert!(pinned.get("listPosition").is_none());

    let list = admin.get("/api/accounts").send().await.json();
    let row = |id: i64| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(row(a)["dashboardPinned"], true);
    assert_eq!(row(a)["listCollapsed"], true);
    assert!(row(b).get("dashboardPinned").is_none());

    let bobs = bob_client.get("/api/accounts").send().await.json();
    let bobs_a = bobs
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == a)
        .unwrap();
    assert!(
        bobs_a.get("dashboardPinned").is_none(),
        "pinning is per viewer"
    );

    let ordered = admin
        .put("/api/accounts/display-order")
        .json(&json!({"accountIds": [b, a]}))
        .send()
        .await
        .json();
    assert_eq!(ordered[1]["dashboardPinned"], true);

    let unpinned = admin
        .put(&format!("/api/accounts/{a}/pinned"))
        .json(&json!({"pinned": false}))
        .send()
        .await
        .json();
    assert!(unpinned.get("dashboardPinned").is_none());
    assert_eq!(unpinned["listCollapsed"], true);

    let unknown = admin
        .put("/api/accounts/999999/pinned")
        .json(&json!({"pinned": true}))
        .send()
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    // Member isolation: Bob cannot pin an unshared account owned by admin (404, no existence leak).
    let forbidden = bob_client
        .put(&format!("/api/accounts/{b}/pinned"))
        .json(&json!({"pinned": true}))
        .send()
        .await;
    assert_eq!(forbidden.status, StatusCode::NOT_FOUND);

    // Co-owner can pin a shared account for themself without affecting the owner.
    let bob_pinned = bob_client
        .put(&format!("/api/accounts/{a}/pinned"))
        .json(&json!({"pinned": true}))
        .send()
        .await;
    assert_eq!(bob_pinned.status, StatusCode::OK, "{}", bob_pinned.text());
    assert_eq!(bob_pinned.json()["dashboardPinned"], true);
    let admin_view_a = admin.get(&format!("/api/accounts/{a}")).send().await.json();
    assert!(
        admin_view_a.get("dashboardPinned").is_none(),
        "co-owner's pin must not appear on the owner's view"
    );

    // Revoking Bob's share removes access to the pinned account and refuses further pin edits.
    let revoke = admin
        .put(&format!("/api/accounts/{a}/ownership"))
        .json(&json!({"shares": [{"memberId": me, "sharePercent": 100}]}))
        .send()
        .await;
    assert_eq!(revoke.status, StatusCode::OK, "{}", revoke.text());
    let bob_after_revoke = bob_client.get("/api/accounts").send().await.json();
    assert!(
        bob_after_revoke
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != a),
        "revoked co-owner must no longer see the pinned account"
    );
    let bob_pin_after_revoke = bob_client
        .put(&format!("/api/accounts/{a}/pinned"))
        .json(&json!({"pinned": false}))
        .send()
        .await;
    assert_eq!(bob_pin_after_revoke.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn hidden_and_deleted_pinned_accounts_leave_the_dashboard_and_keep_their_pin_when_restored() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let a = account(&app, me, "Pinned A", "CHECKING", "100").await;
    let admin = app.login_admin().await;

    let pinned = admin
        .put(&format!("/api/accounts/{a}/pinned"))
        .json(&json!({"pinned": true}))
        .send()
        .await;
    assert_eq!(pinned.status, StatusCode::OK);
    assert_eq!(pinned.json()["dashboardPinned"], true);

    // Hiding removes the account from the default list (and dashboard), while preserving the pin.
    let hide = admin
        .put(&format!("/api/accounts/{a}/visibility"))
        .json(&json!({"hidden": true}))
        .send()
        .await;
    assert_eq!(hide.status, StatusCode::OK);
    let visible = admin.get("/api/accounts").send().await.json();
    assert!(visible.as_array().unwrap().is_empty());
    let all = admin
        .get("/api/accounts?includeHidden=true")
        .send()
        .await
        .json();
    assert_eq!(all.as_array().unwrap()[0]["dashboardPinned"], true);

    // Unhiding brings it back with its pin intact.
    let unhide = admin
        .put(&format!("/api/accounts/{a}/visibility"))
        .json(&json!({"hidden": false}))
        .send()
        .await;
    assert_eq!(unhide.status, StatusCode::OK);
    let visible = admin.get("/api/accounts").send().await.json();
    assert_eq!(visible.as_array().unwrap()[0]["dashboardPinned"], true);

    // Soft-deleting removes it from the list and rejects pin writes with 404; restoring keeps the pin.
    let del = admin.delete(&format!("/api/accounts/{a}")).send().await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    let after_del = admin.get("/api/accounts").send().await.json();
    assert!(after_del.as_array().unwrap().is_empty());
    let pin_deleted = admin
        .put(&format!("/api/accounts/{a}/pinned"))
        .json(&json!({"pinned": false}))
        .send()
        .await;
    assert_eq!(pin_deleted.status, StatusCode::NOT_FOUND);

    let restored = admin
        .post(&format!("/api/accounts/{a}/restore"))
        .send()
        .await;
    assert_eq!(restored.status, StatusCode::OK, "{}", restored.text());
    assert_eq!(restored.json()["dashboardPinned"], true);
}

#[tokio::test]
async fn snapshot_on_a_peer_loan_is_refused_and_a_card_statement_is_stored_negative() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let loan = account(&app, me, "Prêt à Léa", "PEER_LOAN", "0").await;
    let card = account(&app, me, "Visa", "CREDIT_CARD", "0").await;
    let admin = app.login_admin().await;
    let r = admin
        .post(&format!("/api/accounts/{loan}/history"))
        .json(&json!({"balance": 10, "date": "2026-01-10"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = admin
        .post(&format!("/api/accounts/{card}/history"))
        .json(&json!({"balance": 300, "date": "2026-01-10"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let body = r.json();
    assert_eq!(num(&body["balance"]), "-300");
    assert_eq!(body["source"], "MANUAL");
}

#[tokio::test]
async fn ownership_split_rules_and_the_co_owner_view() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let (_, bob) = app.create_member("bob", PASSWORD).await;
    let flat = account(&app, me, "Flat", "REAL_ESTATE", "200000").await;
    let checking = account(&app, me, "Courant", "CHECKING", "10").await;
    let admin = app.login_admin().await;
    let put = |id: i64, shares: serde_json::Value| {
        admin
            .put(&format!("/api/accounts/{id}/ownership"))
            .json(&json!({"shares": shares}))
    };
    assert_eq!(
        put(checking, json!([])).send().await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let over = put(
        flat,
        json!([{"memberId": me, "sharePercent": 70}, {"memberId": bob, "sharePercent": 40}]),
    )
    .send()
    .await;
    assert_eq!(
        over.json()["detail"],
        "Ownership shares add up to more than 100%"
    );
    let no_owner = put(flat, json!([{"memberId": bob, "sharePercent": 40}]))
        .send()
        .await;
    assert_eq!(
        no_owner.json()["detail"],
        "The account owner must keep a share"
    );
    let twice = put(
        flat,
        json!([{"memberId": me, "sharePercent": 10}, {"memberId": me, "sharePercent": 10}]),
    )
    .send()
    .await;
    assert_eq!(
        twice.json()["detail"],
        "A member appears twice in the ownership split"
    );
    let under = put(
        flat,
        json!([{"memberId": me, "sharePercent": 50}, {"memberId": bob, "sharePercent": 30}]),
    )
    .send()
    .await
    .json();
    assert_eq!(num(&under["totalAssigned"]), "80");
    assert_eq!(num(&under["unassigned"]), "20");

    let bob_client = app.login("bob", PASSWORD).await;
    let seen = bob_client
        .get(&format!("/api/accounts/{flat}"))
        .send()
        .await
        .json();
    assert_eq!(num(&seen["sharePercent"]), "30.000");
    assert_eq!(seen["isOwner"], false);
    assert_eq!(
        num(&seen["currentBalance"]),
        "200000.00000000",
        "the listing keeps the full value"
    );
    let edit = bob_client
        .put(&format!("/api/accounts/{flat}/ownership"))
        .json(&json!({"shares": []}))
        .send()
        .await;
    assert_eq!(edit.status, StatusCode::FORBIDDEN);

    let cleared = put(flat, json!([])).send().await.json();
    assert_eq!(cleared["shares"][0]["isOwner"], true);
    assert_eq!(num(&cleared["shares"][0]["sharePercent"]), "100");
}

#[tokio::test]
async fn non_admin_owner_cannot_add_new_member_to_ownership_split() {
    let app = TestApp::with_admin().await;
    let (_, alice) = app.create_member("alice", PASSWORD).await;
    let (_, bob) = app.create_member("bob", PASSWORD).await;
    let (_, charlie) = app.create_member("charlie", PASSWORD).await;
    let flat = account(&app, alice, "Alice Flat", "REAL_ESTATE", "250000").await;
    let loan = account(&app, alice, "Alice Loan", "LOAN", "-180000").await;
    let alice_client = app.login("alice", PASSWORD).await;
    let bob_client = app.login("bob", PASSWORD).await;

    let put = |id: i64, shares: serde_json::Value| {
        alice_client
            .put(&format!("/api/accounts/{id}/ownership"))
            .json(&json!({"shares": shares}))
    };

    // Adding an existing member not in the split returns 403 and reveals no member details.
    let add_bob = put(
        flat,
        json!([{"memberId": alice, "sharePercent": 50}, {"memberId": bob, "sharePercent": 50}]),
    )
    .send()
    .await;
    assert_eq!(add_bob.status, StatusCode::FORBIDDEN);
    assert!(!add_bob.text().contains("bob"));
    assert_eq!(
        bob_client
            .get(&format!("/api/accounts/{flat}"))
            .send()
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Probing a non-existent member id returns the exact same 403 (no existence oracle).
    let probe_missing = put(
        flat,
        json!([{"memberId": alice, "sharePercent": 50}, {"memberId": 999_999, "sharePercent": 50}]),
    )
    .send()
    .await;
    assert_eq!(probe_missing.status, StatusCode::FORBIDDEN);
    assert_eq!(probe_missing.json()["detail"], add_bob.json()["detail"]);

    // Even an invalid split omitting the owner rejects a new member with 403 first.
    let no_owner_new_member = put(flat, json!([{"memberId": bob, "sharePercent": 50}]))
        .send()
        .await;
    assert_eq!(no_owner_new_member.status, StatusCode::FORBIDDEN);

    // Same rule applies to loans (cannot unilaterally attach debt to another member).
    let add_bob_loan = put(
        loan,
        json!([{"memberId": alice, "sharePercent": 50}, {"memberId": bob, "sharePercent": 50}]),
    )
    .send()
    .await;
    assert_eq!(add_bob_loan.status, StatusCode::FORBIDDEN);
    assert_eq!(
        bob_client
            .get(&format!("/api/accounts/{loan}"))
            .send()
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Non-admin owner may still adjust their own share (e.g. indivision with a non-member).
    let owner_partial = put(flat, json!([{"memberId": alice, "sharePercent": 60}]))
        .send()
        .await;
    assert_eq!(owner_partial.status, StatusCode::OK);
    let partial_body = owner_partial.json();
    assert_eq!(num(&partial_body["totalAssigned"]), "60");
    assert_eq!(num(&partial_body["unassigned"]), "40");

    // Once an existing split contains (alice, bob), alice may re-weight them.
    exec(
        &app,
        &format!("DELETE FROM account_ownership WHERE account_id = {flat}"),
    )
    .await;
    share(&app, flat, alice, "60").await;
    share(&app, flat, bob, "40").await;

    let reweighted = put(
        flat,
        json!([{"memberId": alice, "sharePercent": 70}, {"memberId": bob, "sharePercent": 30}]),
    )
    .send()
    .await;
    assert_eq!(reweighted.status, StatusCode::OK);
    assert_eq!(num(&reweighted.json()["totalAssigned"]), "100");

    // Adding a third member to an existing split is still 403 and leaves the 70/30 split intact.
    let add_charlie = put(
        flat,
        json!([
            {"memberId": alice, "sharePercent": 50},
            {"memberId": bob, "sharePercent": 30},
            {"memberId": charlie, "sharePercent": 20}
        ]),
    )
    .send()
    .await;
    assert_eq!(add_charlie.status, StatusCode::FORBIDDEN);
    let unchanged = alice_client
        .get(&format!("/api/accounts/{flat}/ownership"))
        .send()
        .await
        .json();
    assert_eq!(unchanged["shares"].as_array().unwrap().len(), 2);
    assert_eq!(num(&unchanged["shares"][0]["sharePercent"]), "70.000");
    assert_eq!(num(&unchanged["shares"][1]["sharePercent"]), "30.000");

    // Removing bob is allowed, and once removed bob cannot be added back by a non-admin.
    let drop_bob = put(flat, json!([{"memberId": alice, "sharePercent": 100}]))
        .send()
        .await;
    assert_eq!(drop_bob.status, StatusCode::OK);
    let readd_bob = put(
        flat,
        json!([{"memberId": alice, "sharePercent": 50}, {"memberId": bob, "sharePercent": 50}]),
    )
    .send()
    .await;
    assert_eq!(readd_bob.status, StatusCode::FORBIDDEN);

    // Clearing the split with an empty list is still allowed for a non-admin owner.
    let clear = put(flat, json!([])).send().await;
    assert_eq!(clear.status, StatusCode::OK);
    assert_eq!(num(&clear.json()["shares"][0]["sharePercent"]), "100");
}

#[tokio::test]
async fn admin_can_add_new_members_on_own_and_managed_accounts() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let (_, bob) = app.create_member("bob", PASSWORD).await;
    let managed = app.create_managed_member("Managed Child").await;
    let admin_flat = account(&app, me, "Admin Flat", "REAL_ESTATE", "300000").await;
    let managed_flat = account(&app, managed, "Managed Flat", "REAL_ESTATE", "150000").await;
    let admin = app.login_admin().await;

    // Admin adding a non-existent member keeps returning 404.
    let missing = admin
        .put(&format!("/api/accounts/{admin_flat}/ownership"))
        .json(&json!({"shares": [
            {"memberId": me, "sharePercent": 50},
            {"memberId": 999_999, "sharePercent": 50}
        ]}))
        .send()
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    // Admin acting on a managed member's account via ?memberId= can add a new co-owner.
    let managed_split = admin
        .put(&format!(
            "/api/accounts/{managed_flat}/ownership?memberId={managed}"
        ))
        .json(&json!({"shares": [
            {"memberId": managed, "sharePercent": 50},
            {"memberId": bob, "sharePercent": 50}
        ]}))
        .send()
        .await;
    assert_eq!(managed_split.status, StatusCode::OK);
    assert_eq!(managed_split.json()["shares"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn the_database_stays_writable_while_a_typed_balance_is_converted() {
    let yahoo = MockServer::start().await;
    let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!({
        "chart": {"result": [{
            "meta": {"currency": "EUR", "regularMarketPrice": 0.9},
            "timestamp": [1768471200],
            "indicators": {"quote": [{"close": [0.9]}]}
        }], "error": null}
    })));
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(slow)
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let admin = app.login_admin().await;

    let created = stays_writable_while(
        &app.state.db,
        &asked,
        admin
            .post("/api/accounts")
            .json(&json!({"name": "Dollars", "type": "SAVINGS", "currency": "USD", "isManual": true, "currentBalance": 100}))
            .send(),
    )
    .await;

    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    // The rate asked before the transaction opened is the one the first snapshot was written at.
    let id = created.json()["id"].as_i64().unwrap();
    let history = admin
        .get(&format!("/api/accounts/{id}/history"))
        .send()
        .await
        .json();
    assert_eq!(num(&history[0]["balance"]), "90.00000000");
}

#[tokio::test]
async fn create_foreign_currency_loan_persists_converted_initial_snapshot_without_blocking_writes()
{
    let yahoo = MockServer::start().await;
    let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!({
        "chart": {"result": [{
            "meta": {"currency": "EUR", "regularMarketPrice": 0.9},
            "timestamp": [1768471200],
            "indicators": {"quote": [{"close": [0.9]}]}
        }], "error": null}
    })));
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(slow)
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let admin = app.login_admin().await;

    let created = stays_writable_while(
        &app.state.db,
        &asked,
        admin
            .post("/api/accounts")
            .json(&json!({
                "name": "US Mortgage",
                "type": "LOAN",
                "currency": "USD",
                "isManual": true,
                "currentBalance": 300000
            }))
            .send(),
    )
    .await;

    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let body = created.json();
    assert_eq!(body["currency"], "USD");
    assert_eq!(d(&num(&body["currentBalance"])), d("300000"));
    assert_eq!(d(&num(&body["currentBalanceEur"])), d("270000"));

    let id = body["id"].as_i64().unwrap();
    let history = admin
        .get(&format!("/api/accounts/{id}/history"))
        .send()
        .await
        .json();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(d(&num(&history[0]["balance"])), d("270000"));
    assert_eq!(d(&num(&history[0]["investedAmount"])), d("270000"));
}

#[tokio::test]
async fn real_estate_cost_basis_and_scpi_withdrawal_value_overflows_return_validation_error() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let house = account(&app, me, "House", "REAL_ESTATE", "0").await;
    let scpi = account(&app, me, "SCPI", "SCPI", "0").await;
    let admin = app.login_admin().await;

    let re_body: serde_json::Value = serde_json::from_str(
        r#"{"purchasePrice": 79228162514264337593543950335, "agencyFees": 1}"#,
    )
    .unwrap();
    let re_resp = admin
        .put(&format!("/api/accounts/{house}/real-estate"))
        .json(&re_body)
        .send()
        .await;
    assert_eq!(
        re_resp.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        re_resp.text()
    );
    assert!(re_resp.json()["errors"]["purchasePrice"].is_string());

    let scpi_body: serde_json::Value = serde_json::from_str(
        r#"{"shareCount": 79228162514264337593543950335, "withdrawalPriceEur": 2}"#,
    )
    .unwrap();
    let scpi_resp = admin
        .put(&format!("/api/accounts/{scpi}/scpi"))
        .json(&scpi_body)
        .send()
        .await;
    assert_eq!(
        scpi_resp.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        scpi_resp.text()
    );
    assert!(scpi_resp.json()["errors"]["withdrawalPriceEur"].is_string());
}

#[tokio::test]
async fn renaming_provider_on_ce_insurer_contracts_preserves_provenance_and_history_classification()
{
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let admin = app.login_admin().await;

    let ce_av = account(&app, me, "Millevie", "ASSURANCE_VIE", "1300").await;
    let ce_per = account(&app, me, "PER CE", "PER", "800").await;
    let manual_av = account(&app, me, "Manual AV", "ASSURANCE_VIE", "500").await;
    let foreign_av = account(&app, me, "CORUM Life", "ASSURANCE_VIE", "900").await;
    exec(
        &app,
        &format!(
            "UPDATE account SET is_manual = false, provider = 'Caisse d''Epargne', \
             external_account_id = 'ce_av_1', cash_balance = 300 WHERE id = {ce_av}; \
             UPDATE account SET is_manual = false, provider = 'Caisse d''Epargne', \
             external_account_id = 'ce_per_1', cash_balance = 200 WHERE id = {ce_per}; \
             UPDATE account SET is_manual = true, provider = 'Caisse d''Epargne', \
             cash_balance = 100 WHERE id = {manual_av}; \
             UPDATE account SET is_manual = false, provider = 'Caisse d''Epargne', \
             external_account_id = 'corum_life_1', cash_balance = 0 WHERE id = {foreign_av}"
        ),
    )
    .await;

    // Rename provider on both synced ce_ insurer contracts via PUT /api/accounts/{id}.
    for (id, name, kind) in [
        (ce_av, "Millevie", "ASSURANCE_VIE"),
        (ce_per, "PER CE", "PER"),
    ] {
        let updated = admin
            .put(&format!("/api/accounts/{id}"))
            .json(&json!({
                "name": name,
                "type": kind,
                "provider": "Mon Assureur",
                "currency": "EUR",
                "isManual": false
            }))
            .send()
            .await;
        assert_eq!(updated.status, StatusCode::OK, "{}", updated.text());
        let body = updated.json();
        assert_eq!(body["provider"], "Mon Assureur");
        assert_eq!(body["isInsurerContract"], true);

        // GET /api/accounts/{id} and /api/history/pnl still classify the renamed account as insurer.
        let fetched = admin
            .get(&format!("/api/accounts/{id}"))
            .send()
            .await
            .json();
        assert_eq!(fetched["isInsurerContract"], true);
        let pnl = admin
            .get(&format!("/api/history/pnl?accountIds={id}"))
            .send()
            .await
            .json();
        assert!(pnl.get("invested").is_none());
        assert!(pnl.get("pnl").is_none());
    }

    // Manual and foreign-synced accounts are not classified as BPCE insurer contracts.
    for id in [manual_av, foreign_av] {
        let fetched = admin
            .get(&format!("/api/accounts/{id}"))
            .send()
            .await
            .json();
        assert!(fetched.get("isInsurerContract").is_none());
        let pnl = admin
            .get(&format!("/api/history/pnl?accountIds={id}"))
            .send()
            .await
            .json();
        assert!(pnl.get("invested").is_some());
    }
}

/// A manual current account typed at `opening`, and the client that owns it.
async fn typed_account(app: &TestApp, body: serde_json::Value) -> (picsou::testing::Client, i64) {
    let admin = app.login_admin().await;
    let r = admin.post("/api/accounts").json(&body).send().await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    // What is entered next is entered later.
    app.clock.advance(std::time::Duration::from_secs(60));
    (admin, r.json()["id"].as_i64().unwrap())
}

/// Adds a row `days_ago` and answers the account's balance.
async fn balance_after(
    app: &TestApp,
    admin: &picsou::testing::Client,
    id: i64,
    days_ago: i64,
    amount: i64,
) -> String {
    let date = app.state.clock.today() - chrono::Duration::days(days_ago);
    let r = admin
        .post(&format!("/api/accounts/{id}/transactions"))
        .json(&json!({"date": date.to_string(), "description": "Entry", "amount": amount}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    let account = admin.get(&format!("/api/accounts/{id}")).send().await;
    super::support::d(&num(&account.json()["currentBalance"]))
        .normalize()
        .to_string()
}

#[tokio::test]
async fn a_transaction_moves_the_balance_typed_with_the_account_instead_of_replacing_it() {
    let app = TestApp::with_admin().await;
    // A card's balance is typed as what is owed.
    for (kind, opening, after) in [("CHECKING", 1000, "950"), ("CREDIT_CARD", 200, "-250")] {
        let (admin, id) = typed_account(
            &app,
            json!({"name": "Courant", "type": kind, "currency": "EUR", "isManual": true,
                   "currentBalance": opening}),
        )
        .await;
        assert_eq!(balance_after(&app, &admin, id, 0, -50).await, after);
    }
}

#[tokio::test]
async fn rows_older_than_the_account_lead_up_to_the_balance_typed_with_it() {
    let app = TestApp::with_admin().await;
    let (admin, id) = typed_account(
        &app,
        json!({"name": "Courant", "type": "CHECKING", "currency": "EUR", "isManual": true,
               "currentBalance": 1000}),
    )
    .await;
    assert_eq!(balance_after(&app, &admin, id, 10, 400).await, "1000");
    assert_eq!(balance_after(&app, &admin, id, 20, 100).await, "1000");
    let points: Vec<(chrono::NaiveDate, rust_decimal::Decimal)> = picsou::db::query_as(
        "SELECT date, balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    let today = app.state.clock.today();
    let d = super::support::d;
    assert_eq!(
        points,
        [
            (today - chrono::Duration::days(20), d("600")),
            (today - chrono::Duration::days(10), d("1000")),
            (today, d("1000")),
        ]
    );
}

/// No provider answers in these tests, so the yen has no rate.
async fn points_in_euros(app: &TestApp) -> i64 {
    picsou::db::query_scalar("SELECT COUNT(*) FROM balance_snapshot")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_cash_balance_typed_without_a_rate_is_refused_rather_than_kept_as_euros() {
    let app = TestApp::with_admin().await;
    let yen = |balance: i64| {
        json!({"name": "Yen", "type": "SAVINGS", "currency": "JPY", "isManual": true,
               "currentBalance": balance})
    };
    let (admin, id) = typed_account(&app, yen(0)).await;

    let created = admin.post("/api/accounts").json(&yen(1000000)).send().await;
    let typed = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&yen(1000000))
        .send()
        .await;

    for answer in [created, typed] {
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(answer.text().contains("No EUR rate for JPY"));
    }
    assert_eq!(points_in_euros(&app).await, 0);
    let list = admin.get("/api/accounts").send().await.json();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(
        super::support::d(&num(&list[0]["currentBalance"])),
        0.into()
    );
}

#[tokio::test]
async fn a_property_typed_without_a_rate_waits_for_one_to_have_its_first_point() {
    let app = TestApp::with_admin().await;
    let chalet = |value: i64| {
        json!({"name": "Chalet", "type": "REAL_ESTATE", "currency": "CHF", "isManual": true,
               "currentBalance": value})
    };
    let (admin, id) = typed_account(&app, chalet(300000)).await;
    assert_eq!(points_in_euros(&app).await, 0);

    let edited = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&chalet(310000))
        .send()
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text());
    let past = (app.state.clock.today() - chrono::Duration::days(40)).to_string();
    let statement = admin
        .post(&format!("/api/accounts/{id}/history"))
        .json(&json!({"date": past, "balance": 280000}))
        .send()
        .await;
    assert_eq!(statement.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(points_in_euros(&app).await, 0);
}

/// Added at 1,000 on 2 January, typed again at 1,500 on the 15th. A row of 20 December is in both
/// figures: that day the account held 1,000, or nothing is drawn, as on `main`.
#[tokio::test]
async fn a_row_older_than_the_account_is_not_drawn_at_a_balance_typed_later() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let account = |balance: i64| {
        json!({"name": "Courant", "type": "CHECKING", "currency": "EUR", "isManual": true,
               "currentBalance": balance})
    };
    let created = admin
        .post("/api/accounts")
        .json(&account(1000))
        .send()
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let id = created.json()["id"].as_i64().unwrap();
    // Bound, as the app stores it: SQLite compares instants as text.
    let added = "2026-01-02T08:00:00Z"
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap();
    picsou::db::query("UPDATE account SET created_at = $1 WHERE id = $2")
        .bind(added)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    picsou::db::query(
        "UPDATE balance_snapshot SET date = '2026-01-02', created_at = $1, \
         statement_entered_at = $2 WHERE account_id = $3",
    )
    .bind(added)
    .bind(added)
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();

    app.clock.advance(std::time::Duration::from_secs(60));
    let typed = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&account(1500))
        .send()
        .await;
    assert_eq!(typed.status, StatusCode::OK, "{}", typed.text());
    app.clock.advance(std::time::Duration::from_secs(60));
    let row = admin
        .post(&format!("/api/accounts/{id}/transactions"))
        .json(&json!({"date": "2025-12-20", "description": "Entry", "amount": -50}))
        .send()
        .await;
    assert_eq!(row.status, StatusCode::CREATED, "{}", row.text());

    let drawn: Option<rust_decimal::Decimal> = picsou::db::query_scalar(
        "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = '2025-12-20'",
    )
    .bind(id)
    .fetch_optional(&app.state.db)
    .await
    .unwrap();
    assert!(
        drawn.is_none_or(|balance| balance == d("1000")),
        "20 December is drawn at {drawn:?}"
    );
}

/// What the account held `days_ago`, in EUR.
async fn drawn(app: &TestApp, id: i64, days_ago: i64) -> Option<rust_decimal::Decimal> {
    picsou::db::query_scalar(
        "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = $2",
    )
    .bind(id)
    .bind(app.state.clock.today() - chrono::Duration::days(days_ago))
    .fetch_optional(&app.state.db)
    .await
    .unwrap()
}

/// Typed again the same day, the balance counts what was spent in between: 1,010 before that day.
#[tokio::test]
async fn a_balance_corrected_the_day_the_account_is_added_counts_the_rows_of_that_day() {
    let app = TestApp::with_admin().await;
    let account = |balance: i64| {
        json!({"name": "Courant", "type": "CHECKING", "currency": "EUR", "isManual": true,
               "currentBalance": balance})
    };
    let (admin, id) = typed_account(&app, account(1000)).await;
    assert_eq!(balance_after(&app, &admin, id, 0, -20).await, "980");
    app.clock.advance(std::time::Duration::from_secs(60));
    let typed = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&account(990))
        .send()
        .await;
    assert_eq!(typed.status, StatusCode::OK, "{}", typed.text());
    app.clock.advance(std::time::Duration::from_secs(60));

    assert_eq!(balance_after(&app, &admin, id, 10, 100).await, "990");

    assert_eq!(drawn(&app, id, 10).await, Some(d("1010")));
    assert_eq!(drawn(&app, id, 0).await, Some(d("990")));
}

/// Added as a securities account by mistake: the balance typed then is that of the cash account.
#[tokio::test]
async fn an_account_turned_into_a_cash_account_keeps_its_balance() {
    let app = TestApp::with_admin().await;
    let account = |kind: &str| {
        json!({"name": "Compte", "type": kind, "currency": "EUR", "isManual": true,
               "currentBalance": 1000})
    };
    let (admin, id) = typed_account(&app, account("COMPTE_TITRES")).await;
    let path = format!("/api/accounts/{id}");

    let turned = admin.put(&path).json(&account("CHECKING")).send().await;
    assert_eq!(turned.status, StatusCode::OK, "{}", turned.text());
    app.clock.advance(std::time::Duration::from_secs(60));

    assert_eq!(balance_after(&app, &admin, id, 0, -50).await, "950");
}

/// The other way round: the value of a securities account is no statement.
#[tokio::test]
async fn a_cash_account_turned_into_a_securities_account_has_no_statement_left() {
    let app = TestApp::with_admin().await;
    let account = |kind: &str| {
        json!({"name": "Compte", "type": kind, "currency": "EUR", "isManual": true,
               "currentBalance": 1000})
    };
    let (admin, id) = typed_account(&app, account("CHECKING")).await;
    let turned = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&account("COMPTE_TITRES"))
        .send()
        .await;
    assert_eq!(turned.status, StatusCode::OK, "{}", turned.text());

    let statements: i64 = picsou::db::query_scalar(
        "SELECT COUNT(*) FROM balance_snapshot WHERE source = 'MANUAL' OR opening IS NOT NULL",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(statements, 0);
}

/// Added on 2 January as a card owing 200, corrected on the 15th to a current account holding 200:
/// it never owed anything. The other way round, the sign of the opening does follow the type.
#[tokio::test]
async fn a_card_corrected_to_a_current_account_does_not_keep_its_debt_as_a_statement() {
    let app = TestApp::with_admin().await;
    let account = |kind: &str| {
        json!({"name": "Courant", "type": kind, "currency": "EUR", "isManual": true,
               "currentBalance": 200})
    };
    let (admin, id) = typed_account(&app, account("CREDIT_CARD")).await;
    // Bound, as the app stores it: SQLite compares instants as text.
    let added = "2026-01-02T08:00:00Z"
        .parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap();
    picsou::db::query("UPDATE account SET created_at = $1 WHERE id = $2")
        .bind(added)
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    picsou::db::query(
        "UPDATE balance_snapshot SET date = '2026-01-02', created_at = $1, \
         statement_entered_at = $2 WHERE account_id = $3",
    )
    .bind(added)
    .bind(added)
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();
    assert_eq!(drawn(&app, id, 13).await, Some(d("-200")));

    let corrected = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&account("CHECKING"))
        .send()
        .await;
    assert_eq!(corrected.status, StatusCode::OK, "{}", corrected.text());
    app.clock.advance(std::time::Duration::from_secs(60));
    // Any row rebuilds the history around the statements.
    assert_eq!(balance_after(&app, &admin, id, 0, -10).await, "190");

    let held = drawn(&app, id, 13).await;
    assert!(
        held.is_none_or(|balance| balance == d("200")),
        "2 January is drawn at {held:?}"
    );
}
