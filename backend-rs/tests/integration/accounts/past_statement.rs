//! A balance entered for a past day is stored with an invested amount of that day, not today's.

use picsou::testing::TestApp;
use reqwest::StatusCode;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{account, admin_member, d, exec, num};

/// Posts a statement and answers its stored balance and invested amount.
async fn enter(
    client: &picsou::testing::Client,
    id: i64,
    balance: i64,
    date: &str,
) -> (rust_decimal::Decimal, rust_decimal::Decimal) {
    let r = client
        .post(&format!("/api/accounts/{id}/history"))
        .json(&json!({"balance": balance, "date": date}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    let body: Value = r.json();
    assert_eq!(body["date"], date);
    (d(&num(&body["balance"])), d(&num(&body["investedAmount"])))
}

#[tokio::test]
async fn a_past_balance_without_lines_invests_what_it_holds_and_repairs_a_wrong_point() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let savings = account(&app, me, "Livret", "SAVINGS", "8000").await;
    // A point written by the defect: today's invested amount on a past day.
    exec(&app, &format!(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ({savings}, '2025-03-01', 4000, 8000, now(), 'MANUAL')"
    )).await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, savings, 5000, "2025-01-15").await,
        (d("5000"), d("5000")),
        "on main: invested 8000, a loss of 3000 that never happened"
    );
    assert_eq!(
        enter(&client, savings, 4000, "2025-03-01").await,
        (d("4000"), d("4000")),
        "entering the same balance again repairs the point"
    );
    let history = client
        .get(&format!("/api/history?accountIds={savings}&months=13"))
        .send()
        .await
        .json();
    let first = &history[0];
    assert_eq!(first["date"], "2025-01-15");
    assert_eq!(d(&num(&first["pnl"])), d("0"));
    // Today too: a manual ledger computes its balance after the write, so today's cost basis
    // was the balance before this one (4000).
    assert_eq!(
        enter(&client, savings, 8200, "2026-01-15").await,
        (d("8200"), d("8200"))
    );
}

#[tokio::test]
async fn a_past_balance_with_lines_keeps_only_the_known_invested_amount_of_its_own_day() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let pea = account(&app, me, "PEA", "PEA", "2500").await;
    // Today's cost basis, 10 × 200 = 2000, matches none of the past points.
    exec(&app, &format!(
        "INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, created_at, updated_at) \
         VALUES ({pea}, 'ZZFAKE', 'Fonds inventé', 10, 200, now(), now());\
         INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) VALUES \
         ({pea}, '2023-01-01', 1000, 800, '2023-01-01T08:00:00Z', 'DERIVED'), \
         ({pea}, '2025-02-01', 1000, 900, '2025-02-01T08:00:00Z', 'DERIVED'), \
         ({pea}, '2025-06-01', 1500, 1200, '2025-06-01T08:00:00Z', 'DERIVED')"
    )).await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, pea, 1600, "2025-06-01").await,
        (d("1600"), d("1200")),
        "a point already there keeps its invested amount"
    );
    assert_eq!(
        enter(&client, pea, 1100, "2025-04-01").await,
        (d("1100"), d("1100")),
        "between two points that know different amounts, no gain"
    );
    assert_eq!(
        enter(&client, pea, 1650, "2025-06-01").await,
        (d("1650"), d("1200")),
        "a second entry the same day keeps the known amount"
    );
    assert_eq!(
        enter(&client, pea, 12000, "2026-01-14").await,
        (d("12000"), d("12000")),
        "the day before today, with no point after it: no gain"
    );
    assert_eq!(
        enter(&client, pea, 12000, "2024-12-01").await,
        (d("12000"), d("12000")),
        "neighbours that differ (800, 900): no gain"
    );
    assert_eq!(
        enter(&client, pea, 700, "2025-01-01").await,
        (d("700"), d("700")),
        "a neighbour that does not know its amount: no gain"
    );
}

#[tokio::test]
async fn a_past_balance_in_a_foreign_currency_invests_its_converted_balance() {
    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 0.8},
                "timestamp": [1768471200],
                "indicators": {"quote": [{"close": [0.8]}]}
            }], "error": null}
        })))
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let me = admin_member(&app).await;
    let dollars = account(&app, me, "Dollars", "SAVINGS", "3000").await;
    exec(
        &app,
        &format!("UPDATE account SET currency = 'USD' WHERE id = {dollars}"),
    )
    .await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, dollars, 1000, "2025-01-15").await,
        (d("800"), d("800"))
    );
}

#[tokio::test]
async fn a_past_balance_leaves_a_loan_alone_and_claims_no_insurer_gain() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let corum = account(&app, me, "CORUM Life", "ASSURANCE_VIE", "5000").await;
    exec(
        &app,
        &format!(
            "UPDATE account SET is_manual = false, external_account_id = 'corum_life_x', \
         provider_invested_eur = 4500 WHERE id = {corum}"
        ),
    )
    .await;
    let loan = account(&app, me, "Prêt", "LOAN", "90000").await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, corum, 3000, "2025-01-15").await,
        (d("3000"), d("3000")),
        "on a past day, today's insurer basis would claim a loss: no gain"
    );
    assert_eq!(
        enter(&client, corum, 5000, "2026-01-15").await,
        (d("5000"), d("4500")),
        "today keeps the insurer's cost basis"
    );
    let today_loan = enter(&client, loan, 90000, "2026-01-15").await.1;
    assert_eq!(
        enter(&client, loan, 95000, "2025-01-15").await.1,
        today_loan
    );
}

#[tokio::test]
async fn an_unknown_cost_basis_is_not_carried_into_a_later_balance() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let pea = account(&app, me, "PEA", "PEA", "25000").await;
    exec(&app, &format!(
        "INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, created_at, updated_at) \
         VALUES ({pea}, 'ZZFAKE', 'Fonds inventé', 100, 150, now(), now())"
    )).await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, pea, 10000, "2025-01-10").await,
        (d("10000"), d("10000")),
        "no point before: unknown, no gain claimed"
    );
    assert_eq!(
        enter(&client, pea, 20000, "2025-03-10").await,
        (d("20000"), d("20000")),
        "carrying 10000 would claim a gain of 10000"
    );
}

#[tokio::test]
async fn a_manual_ledger_with_operations_after_its_statements_claims_no_gain() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let livret = account(&app, me, "Livret", "SAVINGS", "300").await;
    let client = app.login_admin().await;
    let deposit = |date: &'static str, amount: i64| {
        client
            .post(&format!("/api/accounts/{livret}/transactions"))
            .json(&json!({"date": date, "description": "Versement", "amount": amount, "txType": "DEPOSIT"}))
    };
    assert_eq!(
        enter(&client, livret, 800, "2025-12-01").await,
        (d("800"), d("800"))
    );
    // Booked a minute after the statement, as a member would.
    app.clock.advance(std::time::Duration::from_secs(60));
    assert_eq!(
        deposit("2025-12-01", 50).send().await.status,
        StatusCode::CREATED
    );
    assert_eq!(
        deposit("2025-12-20", 70).send().await.status,
        StatusCode::CREATED
    );
    assert_eq!(
        enter(&client, livret, 1000, "2026-01-15").await,
        (d("1000"), d("1000"))
    );
    app.clock.advance(std::time::Duration::from_secs(60));
    assert_eq!(
        deposit("2026-01-15", 200).send().await.status,
        StatusCode::CREATED
    );
    let history = client
        .get(&format!("/api/history?accountIds={livret}&months=2"))
        .send()
        .await
        .json();
    let points = history.as_array().unwrap();
    let today = points.last().unwrap();
    assert_eq!(today["date"], "2026-01-15");
    assert_eq!(d(&num(&today["total"])), d("1200"), "the final balance");
    for p in points {
        assert_eq!(d(&num(&p["pnl"])), d("0"), "no gain on {p}");
        assert_eq!(d(&num(&p["invested"])), d(&num(&p["total"])), "{p}");
    }
}

#[tokio::test]
async fn a_missing_day_between_two_points_that_know_the_same_amount_keeps_it() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let pea = account(&app, me, "PEA", "PEA", "12000").await;
    exec(&app, &format!(
        "INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, created_at, updated_at) \
         VALUES ({pea}, 'ZZFAKE', 'Fonds inventé', 10, 1100, now(), now());\
         INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) VALUES \
         ({pea}, '2025-03-01', 12000, 10000, '2025-03-01T08:00:00Z', 'DERIVED'), \
         ({pea}, '2025-03-03', 12100, 10000, '2025-03-03T08:00:00Z', 'DERIVED')"
    )).await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, pea, 12050, "2025-03-02").await,
        (d("12050"), d("10000")),
        "nothing was paid in or out between the two: no dip in the gain"
    );
}

#[tokio::test]
async fn a_line_without_a_cost_basis_keeps_no_stand_in_amount() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let pea = account(&app, me, "PEA", "PEA", "1000").await;
    // The daily job paired a live value with the account balance as a stand-in cost.
    exec(&app, &format!(
        "INSERT INTO account_holding (account_id, ticker, name, quantity, created_at, updated_at) \
         VALUES ({pea}, 'ZZFAKE', 'Fonds inventé', 10, now(), now());\
         INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) VALUES \
         ({pea}, '2025-06-01', 1000.00, 1000.30, '2025-06-01T08:00:00Z', 'DERIVED')"
    )).await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, pea, 1100, "2025-06-01").await,
        (d("1100"), d("1100")),
        "keeping 1000.30 would show the correction as a gain"
    );
}

#[tokio::test]
async fn an_insurer_contract_keeps_its_known_amount_whatever_its_lines_carry() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let yomoni = account(&app, me, "Yomoni Vie", "ASSURANCE_VIE", "10000").await;
    // Its lines carry a value only, no cost: the contract reports the invested amount.
    exec(&app, &format!(
        "UPDATE account SET is_manual = false, external_account_id = 'yomoni_life_x', \
         provider_invested_eur = 8500 WHERE id = {yomoni};\
         INSERT INTO account_holding (account_id, ticker, name, quantity, provider_value_eur, created_at, updated_at) \
         VALUES ({yomoni}, 'ZZFAKE', 'Fonds inventé', 10, 10000, now(), now());\
         INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) VALUES \
         ({yomoni}, '2025-06-01', 10000, 8000, '2025-06-01T08:00:00Z', 'DERIVED')"
    )).await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, yomoni, 10500, "2025-06-01").await,
        (d("10500"), d("8000"))
    );
}

#[tokio::test]
async fn statements_typed_before_this_fix_are_no_neighbours_to_trust() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let pea = account(&app, me, "PEA", "PEA", "25000").await;
    // Typed in one sitting before the fix: all stored with that day's cost basis, 20000.
    exec(&app, &format!(
        "INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, created_at, updated_at) \
         VALUES ({pea}, 'ZZFAKE', 'Fonds inventé', 100, 200, now(), now());\
         INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) VALUES \
         ({pea}, '2024-01-01', 12000, 20000, now(), 'MANUAL'), \
         ({pea}, '2024-03-01', 13000, 20000, now(), 'MANUAL')"
    )).await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, pea, 12500, "2024-02-01").await,
        (d("12500"), d("12500")),
        "copying 20000 would spread a loss that never happened"
    );
}

#[tokio::test]
async fn an_amount_within_a_cent_of_its_balance_reads_as_unknown() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let pea = account(&app, me, "PEA", "PEA", "2000").await;
    exec(&app, &format!(
        "INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, created_at, updated_at) \
         VALUES ({pea}, 'ZZFAKE', 'Fonds inventé', 10, 200, now(), now());\
         INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) VALUES \
         ({pea}, '2025-06-01', 1000, 1000.0001, '2025-06-01T08:00:00Z', 'DERIVED');\
         INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) VALUES \
         ({pea}, '2025-09-01', 1000.00499999, 1000.00500001, '2025-09-01T08:00:00Z', 'DERIVED')"
    )).await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, pea, 1100, "2025-06-01").await,
        (d("1100"), d("1100")),
        "keeping 1000.0001 would show a 99.9999 gain"
    );
    // Either side of a half-cent: rounding each to the cent would split them.
    assert_eq!(
        enter(&client, pea, 1200, "2025-09-01").await,
        (d("1200"), d("1200"))
    );
}

#[tokio::test]
async fn a_day_a_rebuild_drew_after_the_fact_lends_no_amount() {
    let app = TestApp::with_admin().await;
    let me = admin_member(&app).await;
    let cto = account(&app, me, "Compte-titres", "COMPTE_TITRES", "12000").await;
    // A rebuild drew these days later on, from the securities only: the 2000 of cash is in
    // neither their value nor their invested amount.
    exec(&app, &format!(
        "UPDATE account SET cash_balance = 2000 WHERE id = {cto};\
         INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, created_at, updated_at) \
         VALUES ({cto}, 'ZZFAKE', 'Fonds inventé', 10, 800, now(), now());\
         INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) VALUES \
         ({cto}, '2025-03-01', 10000, 8000, '2025-12-01T08:00:00Z', 'DERIVED'), \
         ({cto}, '2025-05-01', 10000, 8000, '2025-12-01T08:00:00Z', 'DERIVED'), \
         ({cto}, '2025-07-01', 10000, 8000, '2025-12-01T08:00:00Z', 'DERIVED')"
    )).await;
    let client = app.login_admin().await;
    assert_eq!(
        enter(&client, cto, 12000, "2025-03-01").await,
        (d("12000"), d("12000")),
        "keeping 8000 would count the cash as a gain"
    );
    assert_eq!(
        enter(&client, cto, 12000, "2025-06-01").await,
        (d("12000"), d("12000")),
        "nor may two drawn neighbours lend theirs"
    );
}
