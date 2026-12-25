//! The snapshot hook (POST /mcp/hooks/snapshots, #1264): a pushed snapshot writes the accounts of
//! its source for the key's owner, all or nothing, and nothing else.

use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{Account, AccountType};
use picsou::testing::{Client, TestApp, epoch};
use reqwest::StatusCode;
use rust_decimal::Decimal;
use serde_json::{Value, json};

const PATH: &str = "/mcp/hooks/snapshots";
const SCOPES: &[&str] = &["accounts:write"];

struct Fixture {
    app: TestApp,
    alice: Client,
    member_id: i64,
    key: String,
}

async fn fixture() -> Fixture {
    let app = TestApp::with_admin().await;
    let (user_id, member_id) = app.create_member("alice", "password-1234").await;
    let alice = app.login("alice", "password-1234").await;
    let key = app.create_access_key(user_id, SCOPES).await;
    Fixture {
        app,
        alice,
        member_id,
        key,
    }
}

pub(super) fn d(value: &str) -> Decimal {
    value.parse().unwrap()
}

async fn post(app: &TestApp, bearer: Option<&str>, body: &Value) -> reqwest::Response {
    let mut request = reqwest::Client::new()
        .post(format!("{}{PATH}", app.base_url))
        .json(body);
    if let Some(bearer) = bearer {
        request = request.bearer_auth(bearer);
    }
    request.send().await.unwrap()
}

/// Posts and reads the answer: its status and its JSON body.
pub(super) async fn push(app: &TestApp, key: &str, body: &Value) -> (StatusCode, Value) {
    let response = post(app, Some(key), body).await;
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
}

pub(super) fn envelope(accounts: Value) -> Value {
    json!({
        "source": "my-club",
        "provider": "My Club",
        "snapshot": {"contractVersion": 1, "snapshotComplete": true, "accounts": accounts},
    })
}

/// A club portfolio of two unlisted deals and a wallet, all invented.
fn club() -> Value {
    envelope(json!([
        {
            "id": "portfolio",
            "name": "My Club portfolio",
            "type": "BROKERAGE",
            "currency": "EUR",
            "balance": "18450.00",
            "holdings": [
                {
                    "id": "deal-2041",
                    "name": "Acme Robotics (Series B)",
                    "quantity": "120",
                    "value": "12500.00",
                    "pnl": "2500.00",
                    "priceDate": "2025-09-30"
                },
                {"id": "deal-2188", "name": "Northwind Energy", "quantity": "50",
                 "averageBuyIn": "100", "value": "5950.00"}
            ]
        },
        {"id": "wallet", "name": "My Club wallet", "type": "CHECKING", "currency": "EUR", "balance": "320.50"}
    ]))
}

async fn accounts_of(app: &TestApp, member_id: i64) -> Vec<Account> {
    accounts::find_all_by_member(&app.state.db, member_id)
        .await
        .unwrap()
}

async fn account(app: &TestApp, member_id: i64, external_id: &str) -> Option<Account> {
    accounts::find_by_external_id_and_member(&app.state.db, external_id, member_id)
        .await
        .unwrap()
}

/// The stored positions of an account, without their row ids and audit stamps.
async fn positions(app: &TestApp, account_id: i64) -> Vec<(String, Decimal, Option<Decimal>)> {
    picsou::db::query_as(
        "SELECT ticker, quantity, provider_value_eur FROM account_holding WHERE account_id = $1 \
         ORDER BY ticker",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

pub(super) async fn points(app: &TestApp, account_id: i64) -> Vec<(Decimal, Decimal)> {
    picsou::db::query_as(
        "SELECT balance, invested_amount FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn live_value(client: &Client, account_id: i64) -> Option<f64> {
    let list = client.get("/api/accounts").send().await.json();
    list.as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == account_id)
        .and_then(|a| a["currentBalanceEur"].as_f64())
}

#[tokio::test]
async fn a_snapshot_creates_synced_accounts_with_their_positions_and_the_days_point() {
    let f = fixture().await;

    let (status, body) = push(&f.app, &f.key, &club()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["contractVersion"], 1);
    assert_eq!(body["revision"], picsou::connectors::snapshot::REVISION);
    // Version 1 may still change without a transition period: every answer says so.
    assert_eq!(body["experimental"], true);
    let statuses: Vec<_> = body["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["id"].as_str().unwrap(), a["status"].as_str().unwrap()))
        .collect();
    assert_eq!(statuses, [("portfolio", "CREATED"), ("wallet", "CREATED")]);

    let portfolio = account(&f.app, f.member_id, "ext_my-club_portfolio")
        .await
        .unwrap();
    assert_eq!(body["accounts"][0]["accountId"], portfolio.id);
    assert_eq!(portfolio.provider.as_deref(), Some("My Club"));
    assert_eq!(portfolio.account_type, AccountType::Brokerage);
    assert!(!portfolio.is_manual);
    assert_eq!(portfolio.current_balance, d("18450"));
    assert_eq!(positions(&f.app, portfolio.id).await.len(), 2);
    assert_eq!(
        points(&f.app, portfolio.id).await,
        [(d("18450"), d("15000"))]
    );
    let wallet = account(&f.app, f.member_id, "ext_my-club_wallet")
        .await
        .unwrap();
    assert_eq!(wallet.account_type, AccountType::Checking);
    assert_eq!(points(&f.app, wallet.id).await, [(d("320.5"), d("320.5"))]);
}

#[tokio::test]
async fn a_snapshot_never_touches_a_manual_account_another_connector_or_another_member() {
    let f = fixture().await;
    let manual = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Courant", AccountType::Checking),
        epoch(),
    )
    .await
    .unwrap();
    // An account another connector synced, whose id a source name tries to reach.
    let mut other = NewAccount::new(f.member_id, "PEA", AccountType::Pea);
    other.is_manual = false;
    other.provider = Some("Fortuneo".into());
    other.external_account_id = Some("ft_portfolio".into());
    other.current_balance = d("900");
    let other = accounts::insert(&f.app.state.db, &other, epoch())
        .await
        .unwrap();
    // Bob pushed the same source first: same ids, another member.
    let (bob_user, bob) = f.app.create_member("bob", "password-1234").await;
    let bob_key = f.app.create_access_key(bob_user, SCOPES).await;
    let (status, _) = push(&f.app, &bob_key, &club()).await;
    assert_eq!(status, StatusCode::OK);
    let bobs = accounts_of(&f.app, bob).await;
    let bobs_positions = positions(&f.app, bobs[0].id).await;
    let bobs_points = points(&f.app, bobs[0].id).await;

    let mut mine = club();
    mine["snapshot"]["accounts"][0]["balance"] = json!("5950.00");
    mine["snapshot"]["accounts"][0]["holdings"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    let (status, answer) = push(&f.app, &f.key, &mine).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["accounts"][0]["status"], "CREATED", "{answer}");
    let mut reaching = mine.clone();
    reaching["source"] = json!("ft");
    let (status, answer) = push(&f.app, &f.key, &reaching).await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    assert_eq!(accounts_of(&f.app, bob).await, bobs);
    assert_eq!(positions(&f.app, bobs[0].id).await, bobs_positions);
    assert_eq!(points(&f.app, bobs[0].id).await, bobs_points);
    let all = accounts_of(&f.app, f.member_id).await;
    assert_eq!(
        all.len(),
        6,
        "the two untouched accounts and two per source"
    );
    let reloaded = |id: i64| all.iter().find(|a| a.id == id).unwrap();
    assert_eq!(reloaded(manual.id), &manual);
    assert_eq!(reloaded(other.id), &other);
    for key in ["ext_my-club_portfolio", "ext_ft_portfolio"] {
        let account = account(&f.app, f.member_id, key).await.unwrap();
        assert_eq!(account.current_balance, d("5950"), "{key}");
        assert_ne!(account.id, bobs[0].id);
    }
}

#[tokio::test]
async fn an_account_its_member_made_manual_is_left_alone_and_the_others_are_written() {
    let f = fixture().await;
    let (_, first) = push(&f.app, &f.key, &club()).await;
    let portfolio = first["accounts"][0]["accountId"].as_i64().unwrap();
    let wallet = first["accounts"][1]["accountId"].as_i64().unwrap();
    // What converting the account to an SCPI or a peer loan in the app leaves: a manual
    // account that keeps its key.
    picsou::db::query("UPDATE account SET is_manual = true WHERE id = $1")
        .bind(portfolio)
        .execute(&f.app.state.db)
        .await
        .unwrap();
    let kept = accounts::find_by_id(&f.app.state.db, portfolio)
        .await
        .unwrap()
        .unwrap();
    let kept_positions = positions(&f.app, portfolio).await;
    let kept_points = points(&f.app, portfolio).await;

    f.app.clock.advance(std::time::Duration::from_secs(86_400));
    let mut later = club();
    later["snapshot"]["accounts"][0]["balance"] = json!("5950.00");
    later["snapshot"]["accounts"][0]["holdings"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    later["snapshot"]["accounts"][1]["balance"] = json!("99.00");
    let (status, answer) = push(&f.app, &f.key, &later).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["accounts"][0]["status"], "SKIPPED_MANUAL");
    assert_eq!(answer["accounts"][0]["accountId"], portfolio);
    assert_eq!(answer["accounts"][1]["status"], "UPDATED");

    // Its balance, type, positions and history are as the member left them.
    let reloaded = accounts::find_by_id(&f.app.state.db, portfolio)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reloaded, kept);
    assert_eq!(positions(&f.app, portfolio).await, kept_positions);
    assert_eq!(points(&f.app, portfolio).await, kept_points);
    assert_eq!(
        points(&f.app, wallet).await,
        [(d("320.5"), d("320.5")), (d("99"), d("99"))]
    );
}

#[tokio::test]
async fn a_snapshot_never_takes_the_name_of_a_built_in_connector() {
    let f = fixture().await;
    // The connector was there first: nothing joins its accounts under its name.
    let mut synced = NewAccount::new(f.member_id, "Cash", AccountType::Checking);
    synced.is_manual = false;
    synced.provider = Some("Trade Republic".into());
    synced.external_account_id = Some("tr_cash".into());
    let synced = accounts::insert(&f.app.state.db, &synced, epoch())
        .await
        .unwrap();
    let mut named = club();
    named["provider"] = json!(" trade republic ");
    let (status, body) = push(&f.app, &f.key, &named).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body["errors"].get("provider").is_some(), "{body}");
    assert_eq!(accounts_of(&f.app, f.member_id).await, [synced]);

    // The source was there first: its accounts cannot be renamed into the connector's later.
    let (status, _) = push(&f.app, &f.key, &club()).await;
    assert_eq!(status, StatusCode::OK);
    let before = accounts_of(&f.app, f.member_id).await;
    let (status, _) = push(&f.app, &f.key, &named).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(accounts_of(&f.app, f.member_id).await, before);
    assert!(
        before[1..]
            .iter()
            .all(|a| a.provider.as_deref() == Some("My Club"))
    );
}

#[tokio::test]
async fn an_incomplete_snapshot_writes_nothing() {
    let f = fixture().await;
    let (status, _) = push(&f.app, &f.key, &club()).await;
    assert_eq!(status, StatusCode::OK);
    let before = accounts_of(&f.app, f.member_id).await;
    let portfolio = before[0].id;
    let stored = positions(&f.app, portfolio).await;

    // The source says so itself.
    let mut partial = club();
    partial["snapshot"]["snapshotComplete"] = json!(false);
    partial["snapshot"]["accounts"][1]["balance"] = json!("1.00");
    // Or a position is missing: the others no longer make the balance.
    let mut short = club();
    short["snapshot"]["accounts"][1]["balance"] = json!("1.00");
    short["snapshot"]["accounts"][0]["holdings"]
        .as_array_mut()
        .unwrap()
        .pop();
    for body in [partial, short] {
        let (status, answer) = push(&f.app, &f.key, &body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
        assert_eq!(answer["code"], "PORTFOLIO_INCOMPLETE", "{answer}");
        assert_eq!(accounts_of(&f.app, f.member_id).await, before);
        assert_eq!(positions(&f.app, portfolio).await, stored);
    }
}

#[tokio::test]
async fn sending_the_same_snapshot_twice_changes_nothing() {
    let f = fixture().await;
    let (_, first) = push(&f.app, &f.key, &club()).await;
    let before = accounts_of(&f.app, f.member_id).await;
    let portfolio = before[0].id;
    let stored = positions(&f.app, portfolio).await;

    let (status, again) = push(&f.app, &f.key, &club()).await;
    assert_eq!(status, StatusCode::OK);
    for index in 0..2 {
        assert_eq!(again["accounts"][index]["status"], "UPDATED");
        assert_eq!(
            again["accounts"][index]["accountId"],
            first["accounts"][index]["accountId"]
        );
    }
    assert_eq!(accounts_of(&f.app, f.member_id).await, before);
    assert_eq!(positions(&f.app, portfolio).await, stored);
    assert_eq!(points(&f.app, portfolio).await.len(), 1);
}

#[tokio::test]
async fn simultaneous_sends_of_one_snapshot_create_each_account_once() {
    let f = fixture().await;
    let body = club();
    let calls = (0..4).map(|_| push(&f.app, &f.key, &body));
    let answers = futures::future::join_all(calls).await;
    assert!(
        answers.iter().all(|(status, _)| *status == StatusCode::OK),
        "{answers:?}"
    );
    let created = answers
        .iter()
        .filter(|(_, body)| body["accounts"][0]["status"] == "CREATED")
        .count();
    assert_eq!(created, 1, "{answers:?}");
    let stored = accounts_of(&f.app, f.member_id).await;
    assert_eq!(stored.len(), 2);
    assert_eq!(positions(&f.app, stored[0].id).await.len(), 2);
}

#[tokio::test]
async fn a_position_no_market_quotes_keeps_the_value_it_was_given() {
    let f = fixture().await;
    // One position with no identifier at all, one with an ISIN no market knows: no price
    // source answers in a test.
    let body = envelope(json!([{
        "id": "portfolio",
        "name": "My Club portfolio",
        "type": "BROKERAGE",
        "currency": "EUR",
        "balance": "1750.00",
        "holdings": [
            {"id": "deal-1", "name": "Acme Robotics", "quantity": "10", "value": "1250.00", "pnl": "250.00"},
            {"id": "deal-2", "name": "Northwind Energy", "isin": "FR0019990001", "quantity": "5",
             "averageBuyIn": "90", "value": "500.00"}
        ]
    }]));
    let (status, answer) = push(&f.app, &f.key, &body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    // Renaming the account or a position moves no stored code.
    let stored = positions(&f.app, id).await;
    let mut renamed = body.clone();
    renamed["snapshot"]["accounts"][0]["name"] = json!("Club deals");
    renamed["snapshot"]["accounts"][0]["holdings"][0]["name"] = json!("Acme Robotics SAS");
    let (status, _) = push(&f.app, &f.key, &renamed).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(positions(&f.app, id).await, stored);

    let holdings = f
        .alice
        .get(&format!("/api/accounts/{id}/holdings"))
        .send()
        .await
        .json();
    let line = |isin: Option<&str>| {
        holdings
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["isin"].as_str() == isin)
            .unwrap_or_else(|| panic!("{holdings}"))
            .clone()
    };
    let unlisted = line(None);
    assert!(
        unlisted["ticker"]
            .as_str()
            .unwrap()
            .starts_with("UNLISTED-"),
        "{unlisted}"
    );
    assert_eq!(unlisted["currentValueEur"].as_f64(), Some(1250.0));
    assert_eq!(unlisted["costBasisEur"].as_f64(), Some(1000.0));
    let unquoted = line(Some("FR0019990001"));
    assert_eq!(unquoted["ticker"], "FR0019990001");
    assert_eq!(unquoted["currentValueEur"].as_f64(), Some(500.0));
    assert_eq!(unquoted["costBasisEur"].as_f64(), Some(450.0));
    // The account is worth what its positions were given, and the day's point says the same.
    assert_eq!(live_value(&f.alice, id).await, Some(1750.0));
    assert_eq!(points(&f.app, id).await, [(d("1750"), d("1450"))]);
}

/// The amounts a snapshot accepts can make a gain of more than a percentage can say.
#[tokio::test]
async fn a_gain_too_large_for_a_percentage_is_read_without_one() {
    let f = fixture().await;
    let body = envelope(json!([{
        "id": "portfolio", "name": "Portfolio", "type": "BROKERAGE", "currency": "EUR",
        "balance": "100000000000",
        "holdings": [{"id": "deal-1", "name": "Acme Robotics", "quantity": "0.00000001",
            "averageBuyIn": "0.00000001", "value": "100000000000"}],
    }]));
    let (status, answer) = push(&f.app, &f.key, &body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    let lines = f
        .alice
        .get(&format!("/api/accounts/{id}/holdings"))
        .send()
        .await;
    assert_eq!(lines.status, 200, "{}", lines.text());
    let line = &lines.json()[0];
    assert_eq!(line["currentValueEur"].as_f64(), Some(1e11), "{line}");
    assert!(line["pnlPercent"].is_null(), "{line}");
    let pnl = f
        .alice
        .get(&format!("/api/history/pnl?accountIds={id}"))
        .send()
        .await;
    assert_eq!(pnl.status, 200, "{}", pnl.text());
    let pnl = pnl.json();
    assert_eq!(pnl["pnl"].as_f64(), Some(1e11), "{pnl}");
    assert!(pnl["pnlPercent"].is_null(), "{pnl}");
}

#[tokio::test]
async fn the_cost_written_with_a_snapshot_is_the_one_the_next_days_point_keeps() {
    let f = fixture().await;
    let account = |id: &str, second: Value| {
        json!({
            "id": id, "name": id, "type": "BROKERAGE", "currency": "EUR",
            "balance": "800.00", "cash": "100.00",
            "holdings": [
                {"id": "deal-1", "name": "Acme Robotics", "quantity": "10", "value": "500.00", "pnl": "50.00"},
                second
            ]
        })
    };
    let body = envelope(json!([
        // Every position gives its cost: cash, 500 less 50, and 2 at 80.
        account("costed", json!({"id": "deal-2", "name": "Northwind Energy", "quantity": "2",
                                 "averageBuyIn": "80", "value": "200.00"})),
        // One does not: the account costs its balance, not 0 and not a partial sum.
        account("partly", json!({"id": "deal-2", "name": "Northwind Energy", "quantity": "2",
                                 "value": "200.00"})),
        {"id": "wallet", "name": "wallet", "type": "CHECKING", "currency": "EUR", "balance": "320.50"}
    ]));
    let (status, answer) = push(&f.app, &f.key, &body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = |index: usize| answer["accounts"][index]["accountId"].as_i64().unwrap();
    let expected = [
        (id(0), (d("800"), d("710"))),
        (id(1), (d("800"), d("800"))),
        (id(2), (d("320.5"), d("320.5"))),
    ];
    for (account, point) in expected {
        assert_eq!(points(&f.app, account).await, [point]);
    }

    // The next day no snapshot comes: the daily job values the accounts from what is stored,
    // and finds the same cost.
    f.app.clock.advance(std::time::Duration::from_secs(86_400));
    picsou::jobs::scheduler::daily_snapshots(&f.app.state)
        .await
        .unwrap();
    for (account, point) in expected {
        assert_eq!(
            points(&f.app, account).await,
            [point, point],
            "account {account}"
        );
    }
}

#[tokio::test]
async fn an_account_the_member_deleted_is_skipped_and_stays_deleted() {
    let f = fixture().await;
    let (_, first) = push(&f.app, &f.key, &club()).await;
    let wallet = first["accounts"][1]["accountId"].as_i64().unwrap();
    let deleted = f
        .alice
        .delete(&format!("/api/accounts/{wallet}"))
        .send()
        .await;
    assert!(deleted.status.is_success(), "{}", deleted.text());

    let (status, again) = push(&f.app, &f.key, &club()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["accounts"][0]["status"], "UPDATED");
    assert_eq!(again["accounts"][1]["status"], "SKIPPED_DELETED");
    assert!(again["accounts"][1].get("accountId").is_none(), "{again}");
    assert!(
        account(&f.app, f.member_id, "ext_my-club_wallet")
            .await
            .is_none()
    );
}

/// What is stored under a line's code (a sector, a logo) is one row for every member: two members
/// who run the same script, with the same ids, never share a code.
#[tokio::test]
async fn two_members_of_one_source_never_share_the_code_of_a_line() {
    let f = fixture().await;
    let (user_id, bob) = f.app.create_member("bob", "password-1234").await;
    let bobs_key = f.app.create_access_key(user_id, SCOPES).await;
    let mut codes = Vec::new();
    for (key, member) in [(&f.key, f.member_id), (&bobs_key, bob)] {
        let (status, answer) = push(&f.app, key, &club()).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let portfolio = account(&f.app, member, "ext_my-club_portfolio").await;
        let lines = positions(&f.app, portfolio.unwrap().id).await;
        codes.extend(lines.into_iter().map(|(ticker, ..)| ticker));
    }
    assert_eq!(codes.len(), 4);
    let distinct: std::collections::HashSet<_> = codes.iter().collect();
    assert_eq!(distinct.len(), 4, "{codes:?}");
}

/// The deletion is under way when the snapshot arrives: it is waited for, and never undone.
#[tokio::test]
async fn an_account_being_deleted_while_a_snapshot_arrives_stays_deleted() {
    let f = fixture().await;
    let (_, first) = push(&f.app, &f.key, &club()).await;
    let wallet = first["accounts"][1]["accountId"].as_i64().unwrap();

    let mut deletion = f.app.state.db.begin().await.unwrap();
    picsou::db::query("UPDATE account SET deleted_at = updated_at WHERE id = $1")
        .bind(wallet)
        .execute(&mut deletion)
        .await
        .unwrap();
    let again = club();
    let ((status, answer), ()) = tokio::join!(push(&f.app, &f.key, &again), async {
        f.app.wait_for_blocked(1).await;
        deletion.commit().await.unwrap();
    });
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        answer["accounts"][1]["status"], "SKIPPED_DELETED",
        "{answer}"
    );
    let stored = account(&f.app, f.member_id, "ext_my-club_wallet").await;
    assert!(stored.is_none(), "{stored:?}");
}

#[tokio::test]
async fn stored_positions_are_replaced_or_emptied_never_left_beside_a_new_balance() {
    let f = fixture().await;
    let loans = |balance: &str, holdings: Option<Value>| {
        let mut account = json!({
            "id": "loans", "name": "My Club loans", "type": "CROWDFUNDING", "currency": "EUR",
            "balance": balance,
        });
        if let Some(holdings) = holdings {
            account["holdings"] = holdings;
        }
        envelope(json!([account]))
    };
    let line =
        json!([{"id": "loan-7", "name": "Villa des Pins", "quantity": "1", "value": "1000.00"}]);
    let (status, first) = push(&f.app, &f.key, &loans("1000.00", Some(line))).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let id = first["accounts"][0]["accountId"].as_i64().unwrap();

    // Without `holdings`, the stored position would stay beside the new balance: refused.
    let (status, body) = push(&f.app, &f.key, &loans("400.00", None)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        body["errors"]
            .get("snapshot.accounts[0].holdings")
            .is_some(),
        "{body}"
    );
    assert_eq!(positions(&f.app, id).await.len(), 1);
    assert_eq!(points(&f.app, id).await, [(d("1000"), d("1000"))]);

    // An empty list says the account holds nothing any more.
    let (status, _) = push(&f.app, &f.key, &loans("0.00", Some(json!([])))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(positions(&f.app, id).await.is_empty());
    // And an account without positions takes a balance alone.
    let (status, _) = push(&f.app, &f.key, &loans("250.00", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(points(&f.app, id).await, [(d("250"), d("250"))]);

    // An account that held positions can become one of a type that holds none: the empty
    // list is read on every type.
    let line =
        json!([{"id": "loan-8", "name": "Les Tilleuls", "quantity": "1", "value": "250.00"}]);
    let (status, _) = push(&f.app, &f.key, &loans("250.00", Some(line))).await;
    assert_eq!(status, StatusCode::OK);
    let mut as_savings = loans("250.00", Some(json!([])));
    as_savings["snapshot"]["accounts"][0]["type"] = json!("SAVINGS");
    let (status, answer) = push(&f.app, &f.key, &as_savings).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(positions(&f.app, id).await.is_empty());
}

#[tokio::test]
async fn the_hook_needs_an_accounts_write_key_and_follows_mcp_enabled() {
    let app = TestApp::with_admin().await;
    let (user_id, member_id) = app.create_member("alice", "password-1234").await;
    let alice = app.login("alice", "password-1234").await;
    let body = club();

    assert_eq!(
        post(&app, None, &body).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let other_scope = app
        .create_access_key(user_id, &["accounts:read", "transactions:write"])
        .await;
    assert_eq!(
        post(&app, Some(&other_scope), &body).await.status(),
        StatusCode::FORBIDDEN
    );
    // A browser session is not a credential for /mcp/**.
    assert_eq!(alice.post(PATH).json(&body).send().await.status, 401);
    assert!(accounts_of(&app, member_id).await.is_empty());

    let disabled = TestApp::builder()
        .with_admin()
        .env("MCP_ENABLED", "false")
        .spawn()
        .await;
    let (carol, _) = disabled.create_member("carol", "password-1234").await;
    let key = disabled.create_access_key(carol, SCOPES).await;
    assert_eq!(
        post(&disabled, Some(&key), &body).await.status(),
        StatusCode::NOT_FOUND
    );
}

/// `club()` with one value replaced, by JSON pointer.
fn club_with(pointer: &str, value: Value) -> Value {
    let mut body = club();
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    let parent = body.pointer_mut(parent).unwrap();
    match parent {
        Value::Object(map) => {
            map.insert(key.to_owned(), value);
        }
        Value::Array(items) => items[key.parse::<usize>().unwrap()] = value,
        other => panic!("not a container: {other}"),
    }
    body
}

#[tokio::test]
async fn a_field_the_contract_does_not_know_is_refused_by_name() {
    let f = fixture().await;
    let portfolio = "/snapshot/accounts/0";
    let cases = [
        // (what is sent, the field the answer names, a word of its message)
        (
            club_with("/colour", json!("#fff")),
            "colour",
            "unknown field",
        ),
        (
            club_with(&format!("{portfolio}/iban"), json!("FR76")),
            "snapshot.accounts[0].iban",
            "unknown field",
        ),
        (
            club_with(&format!("{portfolio}/holdings/0/rating"), json!("x")),
            "snapshot.accounts[0].holdings[0].rating",
            "unknown field",
        ),
        // A field left out is named with the object it is missing from.
        (
            {
                let mut body = club();
                body["snapshot"]["accounts"][1]
                    .as_object_mut()
                    .unwrap()
                    .remove("currency");
                body
            },
            "snapshot.accounts[1]",
            "missing field `currency`",
        ),
        // An object is never read from an array, field by field.
        (
            club_with(
                "/snapshot/accounts/1",
                json!(["wallet", "My Club wallet", "CHECKING", "EUR", "320.50"]),
            ),
            "snapshot.accounts[1]",
            "invalid type: sequence",
        ),
        // A cost stated for the whole account is not read in this version.
        (
            club_with(&format!("{portfolio}/invested"), json!("15000.00")),
            "snapshot.accounts[0].invested",
            "unknown field",
        ),
        // An amount is a decimal string, never a JSON number.
        (
            club_with(&format!("{portfolio}/balance"), json!(18450.0)),
            "snapshot.accounts[0].balance",
            "decimal string",
        ),
        // A section of the contract this version does not write is not swallowed.
        (
            club_with(&format!("{portfolio}/loans"), json!([])),
            "snapshot.accounts[0].loans",
            "not read",
        ),
    ];
    for (body, field, word) in cases {
        let (status, answer) = push(&f.app, &f.key, &body).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}: {answer}"
        );
        let message = answer["errors"][field].as_str().unwrap_or_default();
        assert!(message.contains(word), "{field}: {answer}");
    }
    assert!(accounts_of(&f.app, f.member_id).await.is_empty());
}

#[tokio::test]
async fn an_existing_bitvavo_sender_can_change_only_its_label_and_keep_the_same_history() {
    let f = fixture().await;
    let mut request = envelope(json!([{
        "id":"wallet","name":"Exchange balance","type":"CHECKING","currency":"EUR","balance":"31"
    }]));
    request["source"] = json!("bitvavo-export");
    request["provider"] = json!("Wallet export");
    let (status, first) = push(&f.app, &f.key, &request).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let id = first["accounts"][0]["accountId"].as_i64().unwrap();
    // Model a row written before the built-in name was reserved.
    picsou::db::query("UPDATE account SET provider = 'Bitvavo' WHERE id = $1")
        .bind(id)
        .execute(&f.app.state.db)
        .await
        .unwrap();
    f.app.clock.advance(std::time::Duration::from_secs(86_400));
    request["snapshot"]["accounts"][0]["balance"] = json!("42");
    request["provider"] = json!("Bitvavo");
    assert_eq!(
        push(&f.app, &f.key, &request).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(points(&f.app, id).await, [(d("31"), d("31"))]);
    request["provider"] = json!("Wallet export");
    let (status, next) = push(&f.app, &f.key, &request).await;
    assert_eq!(status, StatusCode::OK, "{next}");
    assert_eq!(next["accounts"][0]["status"], "UPDATED");
    assert_eq!(next["accounts"][0]["accountId"], id);
    assert_eq!(accounts_of(&f.app, f.member_id).await.len(), 1);
    assert_eq!(
        points(&f.app, id).await,
        [(d("31"), d("31")), (d("42"), d("42"))]
    );
}

#[tokio::test]
async fn a_snapshot_outside_the_contract_names_every_broken_field() {
    let f = fixture().await;
    let portfolio = "/snapshot/accounts/0";
    let cases = [
        (club_with("/source", json!("My_Club")), "source"),
        // A built-in connector finds its accounts by this name.
        (club_with("/provider", json!(" BitVaVo ")), "provider"),
        (club_with("/provider", json!("fortuneo")), "provider"),
        (
            club_with("/snapshot/contractVersion", json!(2)),
            "snapshot.contractVersion",
        ),
        (
            club_with(&format!("{portfolio}/currency"), json!("USD")),
            "snapshot.accounts[0].currency",
        ),
        (
            club_with(&format!("{portfolio}/type"), json!("LOAN")),
            "snapshot.accounts[0].type",
        ),
        (
            club_with(&format!("{portfolio}/id"), json!("a/b")),
            "snapshot.accounts[0].id",
        ),
        (
            club_with(&format!("{portfolio}/holdings"), Value::Null),
            "snapshot.accounts[0].holdings",
        ),
        (
            club_with(&format!("{portfolio}/holdings/1/id"), json!("deal-2041")),
            "snapshot.accounts[0].holdings[1].id",
        ),
        (
            club_with(&format!("{portfolio}/holdings/0/isin"), json!("FR00")),
            "snapshot.accounts[0].holdings[0].isin",
        ),
        (
            club_with(&format!("{portfolio}/holdings/0/value"), json!("-1")),
            "snapshot.accounts[0].holdings[0].value",
        ),
        (
            club_with(
                "/snapshot/accounts/1/holdings",
                json!([{"id": "x", "name": "X", "quantity": "1", "value": "0"}]),
            ),
            "snapshot.accounts[1].holdings",
        ),
        // A position states its cost once.
        (
            club_with(&format!("{portfolio}/holdings/0/averageBuyIn"), json!("83")),
            "snapshot.accounts[0].holdings[0].averageBuyIn",
        ),
        // A crypto account is priced by ticker alone: a position there must give one.
        (
            club_with(&format!("{portfolio}/type"), json!("CRYPTO")),
            "snapshot.accounts[0].holdings[0].ticker",
        ),
        (
            club_with("/snapshot/accounts/1/id", json!("portfolio")),
            "snapshot.accounts[1].id",
        ),
    ];
    for (body, field) in cases {
        let (status, answer) = push(&f.app, &f.key, &body).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}: {answer}"
        );
        assert!(answer["errors"].get(field).is_some(), "{field}: {answer}");
    }
    assert!(accounts_of(&f.app, f.member_id).await.is_empty());
}

#[tokio::test]
async fn a_body_over_the_limit_or_not_json_is_refused_before_anything_is_read() {
    let f = fixture().await;
    let mut huge = club();
    huge["snapshot"]["accounts"][0]["name"] = json!("x".repeat(2 * 1024 * 1024));
    assert_eq!(
        post(&f.app, Some(&f.key), &huge).await.status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let not_json = reqwest::Client::new()
        .post(format!("{}{PATH}", f.app.base_url))
        .bearer_auth(&f.key)
        .header("Content-Type", "text/plain")
        .body(club().to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(not_json.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    // Bytes that are not UTF-8, in a section the hook reads without keeping.
    let mut bytes = club_with("/snapshot/accounts/1/transactions", json!(["x"]))
        .to_string()
        .into_bytes();
    let at = bytes.windows(3).position(|w| w == b"\"x\"").unwrap() + 1;
    bytes[at] = 0xff;
    let not_utf8 = reqwest::Client::new()
        .post(format!("{}{PATH}", f.app.base_url))
        .bearer_auth(&f.key)
        .header("Content-Type", "application/json")
        .body(bytes)
        .send()
        .await
        .unwrap();
    assert_eq!(not_utf8.status(), StatusCode::BAD_REQUEST);
    let truncated = reqwest::Client::new()
        .post(format!("{}{PATH}", f.app.base_url))
        .bearer_auth(&f.key)
        .header("Content-Type", "application/json")
        .body(r#"{"source": "my-club", "#)
        .send()
        .await
        .unwrap();
    assert_eq!(truncated.status(), StatusCode::BAD_REQUEST);
    assert!(accounts_of(&f.app, f.member_id).await.is_empty());
}

#[tokio::test]
async fn a_savings_book_and_an_employee_plan_are_read_and_an_opening_day_is_kept_once() {
    let f = fixture().await;
    let snapshot = |opened: Value| {
        let mut book = json!({
            "id": "book", "name": "My Club book", "type": "LIVRET_A", "currency": "EUR",
            "balance": "1000.00",
        });
        if !opened.is_null() {
            book["openedAt"] = opened;
        }
        envelope(json!([
            book,
            {"id": "plan", "name": "My Club plan", "type": "EMPLOYEE_SAVINGS", "currency": "EUR",
             "balance": "500.00",
             "holdings": [{"id": "fund-1", "name": "Harbor Balanced Fund", "quantity": "5",
                 "value": "500.00"}]},
            // Positions are read on a plan, never required: a balance alone is an account too.
            {"id": "bare", "name": "My Club bare plan", "type": "EMPLOYEE_SAVINGS",
             "currency": "EUR", "balance": "50.00"},
        ]))
    };
    let day = |year: i32| chrono::NaiveDate::from_ymd_opt(year, 1, 1).unwrap();

    let (status, body) = push(&f.app, &f.key, &snapshot(json!("2018-01-01"))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let book = account(&f.app, f.member_id, "ext_my-club_book")
        .await
        .unwrap();
    let plan = account(&f.app, f.member_id, "ext_my-club_plan")
        .await
        .unwrap();
    let bare = account(&f.app, f.member_id, "ext_my-club_bare")
        .await
        .unwrap();
    assert_eq!(book.account_type, AccountType::LivretA);
    assert_eq!(plan.account_type, AccountType::EmployeeSavings);
    assert_eq!(positions(&f.app, plan.id).await.len(), 1);
    for (id, worth) in [(book.id, 1000.0), (plan.id, 500.0), (bare.id, 50.0)] {
        assert_eq!(live_value(&f.alice, id).await, Some(worth));
    }
    assert_eq!((book.opened_at, plan.opened_at), (Some(day(2018)), None));

    // Another day, then none: the day the account has stays, since absent never erases and a
    // day already known is not the source's to change.
    for opened in [json!("2019-01-01"), Value::Null] {
        let (status, body) = push(&f.app, &f.key, &snapshot(opened)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let book = account(&f.app, f.member_id, "ext_my-club_book")
            .await
            .unwrap();
        assert_eq!(book.opened_at, Some(day(2018)));
    }

    // The test clock is on 2026-01-15.
    for (opened, word) in [("1900-06-01", "between 1901"), ("2026-01-16", "future")] {
        let (status, body) = push(&f.app, &f.key, &snapshot(json!(opened))).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        let message = body["errors"]["snapshot.accounts[0].openedAt"]
            .as_str()
            .unwrap_or_default();
        assert!(message.contains(word), "{body}");
    }
    // A savings book holds no positions, whichever book it is.
    let with_positions = envelope(json!([{
        "id": "book", "name": "My Club book", "type": "PEL", "currency": "EUR", "balance": "10.00",
        "holdings": [{"id": "fund-1", "name": "Harbor Balanced Fund", "quantity": "1",
            "value": "10.00"}],
    }]));
    let (status, body) = push(&f.app, &f.key, &with_positions).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body["errors"]["snapshot.accounts[0].holdings"].is_string());
}
