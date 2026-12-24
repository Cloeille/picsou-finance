//! A property and a loan carried back to their purchase in the net-worth history (#1490).
//! TestApp's clock is 2026-01-15: both accounts are created that day.

use picsou::db::AsDbHandle;
use picsou::testing::{Client, TestApp};
use reqwest::StatusCode;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param, query_param_contains};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{d, exec, num};

async fn create(client: &Client, name: &str, kind: &str, balance: u32) -> i64 {
    let r = client
        .post("/api/accounts")
        .json(&json!({"name": name, "type": kind, "currency": "EUR", "isManual": true, "currentBalance": balance}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    r.json()["id"].as_i64().unwrap()
}

async fn put_property(client: &Client, id: i64, price: u32, date: Option<&str>) {
    let r = client
        .put(&format!("/api/accounts/{id}/real-estate"))
        .json(&json!({"purchasePrice": price, "purchaseDate": date}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
}

async fn put_debt(client: &Client, id: i64, start: &str, end: &str) {
    let r = client
        .put(&format!("/api/accounts/{id}/debt"))
        .json(&json!({"borrowedAmount": 12000, "interestRate": 0, "startDate": start, "endDate": end}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
}

/// The history's points as (date, total), ten years back.
async fn history(client: &Client, id: i64) -> Vec<(String, rust_decimal::Decimal)> {
    let body: Value = client
        .get(&format!("/api/history?accountIds={id}&months=120"))
        .send()
        .await
        .json();
    body.as_array()
        .unwrap()
        .iter()
        .map(|p| (p["date"].as_str().unwrap().to_owned(), d(&num(&p["total"]))))
        .collect()
}

async fn sources(app: &TestApp, id: i64) -> Vec<(String, String)> {
    let rows: Vec<(chrono::NaiveDate, String)> = picsou::db::query_as(
        "SELECT date, source FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    rows.into_iter()
        .map(|(date, source)| (date.to_string(), source))
        .collect()
}

fn point(date: &str, total: &str) -> (String, rust_decimal::Decimal) {
    (date.to_owned(), d(total))
}

#[tokio::test]
async fn a_property_counts_its_purchase_price_from_its_purchase_date_and_follows_a_new_date() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;

    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    assert_eq!(
        history(&admin, house).await,
        [point("2018-01-01", "240000"), point("2026-01-15", "275000")]
    );

    // A later purchase date moves the point: the earlier one is gone.
    put_property(&admin, house, 240000, Some("2020-05-01")).await;
    let dates: Vec<_> = history(&admin, house)
        .await
        .into_iter()
        .map(|(date, _)| date)
        .collect();
    assert_eq!(dates, ["2020-05-01", "2026-01-15"]);

    // Without a purchase date nothing is carried back.
    put_property(&admin, house, 240000, None).await;
    assert_eq!(
        sources(&app, house).await,
        [("2026-01-15".to_owned(), "DERIVED".to_owned())]
    );
}

#[tokio::test]
async fn a_loan_owes_what_its_schedule_left_after_each_instalment_since_its_start() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;

    // 12 instalments of 1 000 €, no interest, all paid before the loan was added.
    put_debt(&admin, loan, "2024-01-15", "2025-01-15").await;
    let points = history(&admin, loan).await;
    assert_eq!(points.len(), 14, "{points:?}");
    assert_eq!(points[0].0, "2024-01-15");
    assert_eq!(points[0].1, d("-12000"));
    assert_eq!(points[1].0, "2024-02-15");
    assert_eq!(points[1].1, d("-11000"));
    assert_eq!(points[12].0, "2025-01-15");
    assert_eq!(points[12].1, d("0"));
    assert_eq!(points[13].0, "2026-01-15");

    // A new schedule replaces the carried-back points.
    put_debt(&admin, loan, "2025-01-15", "2026-01-15").await;
    let points = history(&admin, loan).await;
    assert_eq!(points.first().unwrap().0, "2025-01-15");
    assert!(points.iter().all(|(date, _)| date.as_str() >= "2025-01-15"));
}

#[tokio::test]
async fn a_typed_statement_is_kept_and_nothing_is_carried_back_after_it() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    exec(
        &app,
        &format!(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
             VALUES ({house}, '2021-06-01', 248000, 248000, now(), 'MANUAL')"
        ),
    )
    .await;

    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    let derived = |s: &str| (s.to_owned(), "DERIVED".to_owned());
    let manual = ("2021-06-01".to_owned(), "MANUAL".to_owned());
    assert_eq!(
        sources(&app, house).await,
        [derived("2018-01-01"), manual.clone(), derived("2026-01-15")]
    );

    put_property(&admin, house, 240000, Some("2021-06-01")).await;
    assert_eq!(
        sources(&app, house).await,
        [manual.clone(), derived("2026-01-15")],
        "the statement's day is never written over"
    );

    put_property(&admin, house, 240000, Some("2022-01-01")).await;
    assert_eq!(sources(&app, house).await, [manual, derived("2026-01-15")]);
}

#[tokio::test]
async fn only_properties_and_loans_are_carried_back() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let card = create(&admin, "Visa", "CREDIT_CARD", 500).await;
    put_debt(&admin, card, "2024-01-15", "2025-01-15").await;
    // Only the balance typed with the card, its first statement.
    assert_eq!(
        sources(&app, card).await,
        [("2026-01-15".to_owned(), "MANUAL".to_owned())]
    );
}

#[tokio::test]
async fn an_imported_history_before_the_account_was_created_is_kept_whole() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    // As a Finary or HomeBank import writes it: DERIVED days before the account's creation.
    for (date, balance) in [("2020-01-01", 230000), ("2023-01-01", 262000)] {
        exec(
            &app,
            &format!(
                "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
                 VALUES ({house}, '{date}', {balance}, {balance}, now(), 'DERIVED')"
            ),
        )
        .await;
    }

    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    put_property(&admin, house, 240000, Some("2016-06-01")).await;
    assert_eq!(
        history(&admin, house).await,
        [
            point("2016-06-01", "240000"),
            point("2020-01-01", "230000"),
            point("2023-01-01", "262000"),
            point("2026-01-15", "275000")
        ]
    );
}

#[tokio::test]
async fn a_statement_typed_over_a_carried_back_day_survives_the_next_save() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    exec(
        &app,
        &format!(
            "UPDATE balance_snapshot SET source = 'MANUAL', balance = 243000 \
             WHERE account_id = {house} AND date = '2018-01-01'"
        ),
    )
    .await;

    put_property(&admin, house, 240000, Some("2016-06-01")).await;
    assert_eq!(
        history(&admin, house).await,
        [
            point("2016-06-01", "240000"),
            point("2018-01-01", "243000"),
            point("2026-01-15", "275000")
        ]
    );
}

#[tokio::test]
async fn a_statement_on_a_manual_loan_keeps_its_schedule_through_the_rebuild() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    put_debt(&admin, loan, "2024-01-15", "2025-01-15").await;

    // A manual loan is a ledger account: a statement rebuilds its history from its transactions.
    let r = admin
        .post(&format!("/api/accounts/{loan}/history"))
        .json(&json!({"balance": 900, "date": "2026-01-15"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    let points = history(&admin, loan).await;
    assert_eq!(points.len(), 14, "{points:?}");
    assert_eq!(points[0], point("2024-01-15", "-12000"));
}

#[tokio::test]
async fn a_property_form_saved_on_a_loan_leaves_its_schedule_alone() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    put_debt(&admin, loan, "2024-01-15", "2025-01-15").await;
    put_property(&admin, loan, 240000, Some("2018-01-01")).await;
    let points = history(&admin, loan).await;
    assert_eq!(points.len(), 14, "{points:?}");
    assert_eq!(points[0], point("2024-01-15", "-12000"));
}

#[tokio::test]
async fn a_value_written_over_a_carried_back_day_is_no_longer_rewritten() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    // As a sync writes a day: in place, still DERIVED.
    picsou::ledger::snapshots::upsert(
        &mut app.state.db.pool_handle(),
        house,
        d("251000"),
        d("251000"),
        "2018-01-01".parse().unwrap(),
        app.state.clock.now(),
    )
    .await
    .unwrap();

    put_property(&admin, house, 240000, Some("2016-06-01")).await;
    assert_eq!(
        history(&admin, house).await,
        [
            point("2016-06-01", "240000"),
            point("2018-01-01", "251000"),
            point("2026-01-15", "275000")
        ]
    );
}

async fn repay(client: &Client, loan: i64, date: &str) -> i64 {
    let r = client
        .post(&format!("/api/accounts/{loan}/transactions"))
        .json(&json!({"date": date, "description": "Remboursement", "amount": 100, "txType": "DEPOSIT"}))
        .send()
        .await;
    assert!(r.status.is_success(), "{}", r.text());
    r.json()["id"].as_i64().unwrap()
}

#[tokio::test]
async fn a_manual_loans_schedule_stops_where_its_transactions_start_whatever_came_first() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let schedule_first = create(&admin, "Prêt A", "LOAN", 1000).await;
    put_debt(&admin, schedule_first, "2024-01-15", "2025-01-15").await;
    repay(&admin, schedule_first, "2024-06-01").await;
    let transactions_first = create(&admin, "Prêt B", "LOAN", 1000).await;
    repay(&admin, transactions_first, "2024-06-01").await;
    put_debt(&admin, transactions_first, "2024-01-15", "2025-01-15").await;

    let dates = |points: Vec<(String, rust_decimal::Decimal)>| -> Vec<String> {
        points.into_iter().map(|(date, _)| date).collect()
    };
    let a = dates(history(&admin, schedule_first).await);
    assert_eq!(
        a,
        [
            "2024-01-15",
            "2024-02-15",
            "2024-03-15",
            "2024-04-15",
            "2024-05-15",
            "2024-06-01",
            "2026-01-15"
        ]
    );
    assert_eq!(dates(history(&admin, transactions_first).await), a);
}

#[tokio::test]
async fn a_new_currency_without_a_rate_drops_the_points_converted_at_the_old_one() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    let rename = |currency: &'static str| json!({"name": "Chalet", "type": "REAL_ESTATE", "currency": currency, "isManual": true, "currentBalance": 275000});
    let r = admin
        .put(&format!("/api/accounts/{house}"))
        .json(&rename("EUR"))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(sources(&app, house).await.len(), 2, "a rename keeps it");
    let r = admin
        .put(&format!("/api/accounts/{house}"))
        .json(&rename("CHF"))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(
        sources(&app, house).await,
        [("2026-01-15".to_owned(), "DERIVED".to_owned())]
    );
}

#[tokio::test]
async fn a_statement_typed_before_the_purchase_ends_what_is_carried_back_at_once() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    let r = admin
        .post(&format!("/api/accounts/{house}/history"))
        .json(&json!({"balance": 210000, "date": "2016-01-01"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    assert_eq!(
        sources(&app, house).await,
        [
            ("2016-01-01".to_owned(), "MANUAL".to_owned()),
            ("2026-01-15".to_owned(), "DERIVED".to_owned())
        ]
    );
}

#[tokio::test]
async fn a_property_turned_into_another_type_loses_its_carried_back_point() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    let r = admin
        .put(&format!("/api/accounts/{house}"))
        .json(&json!({"name": "Chalet", "type": "OTHER", "currency": "EUR", "isManual": true, "currentBalance": 275000}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    // A cash account now: the balance typed is its statement.
    assert_eq!(
        sources(&app, house).await,
        [("2026-01-15".to_owned(), "MANUAL".to_owned())]
    );
}

#[tokio::test]
async fn a_deleted_transaction_gives_its_days_back_to_the_schedule() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    put_debt(&admin, loan, "2024-01-15", "2025-01-15").await;
    let tx = repay(&admin, loan, "2024-06-01").await;
    assert_eq!(history(&admin, loan).await.len(), 7);

    let r = admin
        .delete(&format!("/api/accounts/{loan}/transactions/{tx}"))
        .send()
        .await;
    assert!(r.status.is_success(), "{}", r.text());
    let points = history(&admin, loan).await;
    assert_eq!(points.len(), 14, "{points:?}");
    assert_eq!(points[12], point("2025-01-15", "0"));
}

#[tokio::test]
async fn a_changed_purchase_without_a_rate_leaves_no_point_of_the_old_one() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let r = admin
        .post("/api/accounts")
        .json(&json!({"name": "Condo", "type": "REAL_ESTATE", "currency": "USD", "isManual": true, "currentBalance": 400000}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    let condo = r.json()["id"].as_i64().unwrap();
    // Written while a USD rate was known; the test app has none.
    exec(
        &app,
        &format!(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source, carried_back) \
             VALUES ({condo}, '2018-01-01', 380000, 380000, now(), 'DERIVED', TRUE)"
        ),
    )
    .await;

    put_property(&admin, condo, 400000, Some("2016-01-01")).await;
    // Nor a first point: the value typed without a rate waits for one.
    assert!(sources(&app, condo).await.is_empty());
}

#[tokio::test]
async fn a_synced_loan_taken_over_as_a_checking_account_keeps_no_schedule() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member: i64 =
        picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = 'admin'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let requisition: i64 = picsou::db::query_scalar(
        "INSERT INTO requisition (member_id, requisition_id, institution_id, institution_name, status, \
         created_at, updated_at) \
         VALUES ($1, 'req-loan', 'Synthetic Bank::FR::personal', 'Synthetic Bank', 'LINKED', now(), now()) \
         RETURNING id",
    )
    .bind(member)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let loan: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Prêt', 'LOAN', 'EUR', 1000, false, '#000000', 'uid-loan', $2, \
         '2026-01-14T08:00:00Z', '2026-01-15T08:00:00Z', now()) RETURNING id",
    )
    .bind(member)
    .bind(requisition)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    put_debt(&admin, loan, "2024-01-15", "2025-01-15").await;
    assert_eq!(sources(&app, loan).await.len(), 13);

    let r = admin
        .put(&format!("/api/accounts/{loan}"))
        .json(&json!({"name": "Compte", "type": "CHECKING", "currency": "EUR", "isManual": true, "currentBalance": 1000}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let before: Vec<_> = sources(&app, loan)
        .await
        .into_iter()
        .filter(|(date, _)| date.as_str() < "2026-01-01")
        .collect();
    assert!(before.is_empty(), "{before:?}");
}

#[tokio::test]
async fn a_purchase_before_the_window_counts_from_the_windows_first_day() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    put_debt(&admin, loan, "2018-01-01", "2028-01-01").await;

    // The dashboard's year: the loan has a point a month in it, the house none.
    let year: Value = admin
        .get(&format!(
            "/api/history?accountIds={house},{loan}&months=12&split=true"
        ))
        .send()
        .await
        .json();
    let year = year.as_array().unwrap();
    assert_eq!(year[0]["date"], "2025-01-15");
    assert_eq!(year[1]["date"], "2025-02-01");
    assert_eq!(year.len(), 14);
    for point in &year[..13] {
        assert_eq!(
            d(&num(&point["accounts"][house.to_string()]["total"])),
            d("240000"),
            "{point}"
        );
    }
    // 12 000 over 120 instalments, 85 of them paid on 2025-02-01.
    assert_eq!(d(&num(&year[1]["total"])), d("236500"));

    // Alone, the house still draws a line from the window's first day.
    let alone: Value = admin
        .get(&format!("/api/history?accountIds={house}&months=12"))
        .send()
        .await
        .json();
    assert_eq!(alone[0]["date"], "2025-01-15");
    assert_eq!(d(&num(&alone[0]["total"])), d("240000"));
    assert_eq!(alone.as_array().unwrap().len(), 2);

    // So it does next to an account opened within the window, or one with an earlier balance.
    let cash = create(&admin, "Courant", "CHECKING", 500).await;
    let path = format!("/api/history?accountIds={house},{cash}&months=12");
    let both: Value = admin.get(&path).send().await.json();
    assert_eq!(both[0]["date"], "2025-01-15");
    exec(
        &app,
        &format!(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
             VALUES ({cash}, '2024-12-01', 400, 400, now(), 'DERIVED')"
        ),
    )
    .await;
    let both: Value = admin.get(&path).send().await.json();
    assert_eq!(both[0]["date"], "2025-01-15");
    assert_eq!(d(&num(&both[0]["total"])), d("240400"));
}

#[tokio::test]
async fn a_loan_rebuilt_long_after_it_was_added_follows_its_schedule_until_then() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    put_debt(&admin, loan, "2025-07-15", "2026-07-15").await;
    app.clock
        .advance(std::time::Duration::from_secs(90 * 86400));

    // The statement's rebuild drops every DERIVED row, the creation day's included.
    let admin = app.login_admin().await;
    let r = admin
        .post(&format!("/api/accounts/{loan}/history"))
        .json(&json!({"balance": 2500, "date": "2026-04-15"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    let points = history(&admin, loan).await;
    assert!(points.contains(&point("2026-02-15", "-5000")), "{points:?}");
    assert!(points.contains(&point("2026-03-15", "-4000")), "{points:?}");
}

#[tokio::test]
async fn a_loan_a_sync_turned_back_into_cash_loses_its_schedule_at_the_daily_job() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    let kept = create(&admin, "Autre prêt", "LOAN", 1000).await;
    put_debt(&admin, loan, "2024-01-15", "2025-01-15").await;
    put_debt(&admin, kept, "2024-01-15", "2025-01-15").await;
    // As a connector writes the bank's own type, without the account form.
    exec(
        &app,
        &format!("UPDATE account SET type = 'CHECKING' WHERE id = {loan}"),
    )
    .await;
    picsou::jobs::scheduler::daily_snapshots(&app.state)
        .await
        .unwrap();
    assert_eq!(sources(&app, loan).await.len(), 1);
    assert_eq!(sources(&app, kept).await.len(), 14);
}

#[tokio::test]
async fn a_loan_follows_the_purchase_of_the_property_it_finances() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    let r = admin
        .put(&format!("/api/accounts/{loan}/debt"))
        .json(&json!({"linkedAccountId": house, "borrowedAmount": 12000, "interestRate": 0, "startDate": "2024-01-15", "endDate": "2025-01-15"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(sources(&app, loan).await.len(), 1, "no metadata at all");
    put_property(&admin, house, 0, Some("2024-01-15")).await;
    assert_eq!(sources(&app, loan).await.len(), 1, "no price");
    put_property(&admin, house, 240000, Some("2024-01-15")).await;
    assert_eq!(sources(&app, loan).await.len(), 14, "drawn at once");
    put_property(&admin, house, 240000, None).await;
    assert_eq!(sources(&app, loan).await.len(), 1, "gone with the date");
}

#[tokio::test]
async fn a_loan_that_outgrows_a_balance_is_saved_without_a_past() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    // 100 % a year and nothing repaid for 24 years.
    let r = admin
        .put(&format!("/api/accounts/{loan}/debt"))
        .json(&json!({"borrowedAmount": 200000, "interestRate": 1, "monthlyPayment": 0, "startDate": "2002-01-15", "endDate": "2027-01-15"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(sources(&app, loan).await.len(), 1);
}

#[tokio::test]
async fn the_daily_job_carries_back_only_what_was_saved_before_this_existed() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    let redrawn = create(&admin, "Studio", "REAL_ESTATE", 90000).await;
    put_property(&admin, house, 240000, Some("2018-01-01")).await;
    put_debt(&admin, loan, "2024-01-15", "2025-01-15").await;
    put_property(&admin, redrawn, 80000, Some("2020-01-01")).await;
    exec(
        &app,
        &format!(
            "DELETE FROM balance_snapshot WHERE carried_back = TRUE AND account_id IN ({house}, {loan}); \
             UPDATE balance_snapshot SET balance = 79000 WHERE carried_back = TRUE AND account_id = {redrawn}"
        ),
    )
    .await;

    picsou::jobs::scheduler::daily_snapshots(&app.state)
        .await
        .unwrap();
    assert_eq!(
        history(&admin, house).await[0],
        point("2018-01-01", "240000")
    );
    assert_eq!(sources(&app, loan).await.len(), 14);
    assert_eq!(
        history(&admin, redrawn).await[0],
        point("2020-01-01", "79000"),
        "one already carried back waits for its next save"
    );
}

#[tokio::test]
async fn the_daily_job_leaves_a_loan_until_the_property_it_finances_has_a_purchase() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    let r = admin
        .put(&format!("/api/accounts/{loan}/debt"))
        .json(&json!({"linkedAccountId": house, "borrowedAmount": 12000, "interestRate": 0, "startDate": "2024-01-15", "endDate": "2025-01-15"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    // As it stood before this existed.
    exec(
        &app,
        &format!("DELETE FROM balance_snapshot WHERE carried_back = TRUE AND account_id = {loan}"),
    )
    .await;
    let daily = || picsou::jobs::scheduler::daily_snapshots(&app.state);

    daily().await.unwrap();
    assert_eq!(sources(&app, loan).await.len(), 1, "no metadata at all");
    put_property(&admin, house, 240000, None).await;
    daily().await.unwrap();
    assert_eq!(sources(&app, loan).await.len(), 1, "no purchase date");
    put_property(&admin, house, 0, Some("2024-01-15")).await;
    daily().await.unwrap();
    assert_eq!(sources(&app, loan).await.len(), 1, "no price");

    // Dated without the form, which would draw the loan itself.
    exec(
        &app,
        &format!(
            "UPDATE real_estate_metadata SET purchase_price = 240000, purchase_date = '2024-01-15' \
             WHERE account_id = {house}"
        ),
    )
    .await;
    app.clock.advance(std::time::Duration::from_secs(86400));
    daily().await.unwrap();
    let admin = app.login_admin().await;
    assert_eq!(
        history(&admin, loan).await[0],
        point("2024-01-15", "-12000")
    );
}

#[tokio::test]
async fn a_loan_follows_the_type_of_the_account_it_finances() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let boat = create(&admin, "Bateau", "OTHER", 20000).await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    let r = admin
        .put(&format!("/api/accounts/{loan}/debt"))
        .json(&json!({"linkedAccountId": boat, "borrowedAmount": 12000, "interestRate": 0, "startDate": "2024-01-15", "endDate": "2025-01-15"}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(sources(&app, loan).await.len(), 14);
    for (kind, points) in [("REAL_ESTATE", 1), ("OTHER", 14)] {
        let r = admin
            .put(&format!("/api/accounts/{boat}"))
            .json(&json!({"name": "Bateau", "type": kind, "currency": "EUR", "isManual": true, "currentBalance": 20000}))
            .send()
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        assert_eq!(sources(&app, loan).await.len(), points, "{kind}");
    }
}

async fn wait_until_blocked(app: &TestApp, request: &tokio::task::JoinHandle<()>) {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let waiting: bool = picsou::db::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM pg_locks l JOIN pg_stat_activity a ON a.pid = l.pid \
             WHERE NOT l.granted AND a.datname = current_database())",
        )
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        if waiting {
            break;
        }
        assert!(
            !request.is_finished() && tokio::time::Instant::now() < deadline,
            "the request did not wait for the account"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// Runs `request` while another transaction holds the account, as a save of its form does, and
/// checks that it waits without holding any of the account's days, nor its debt or property: that
/// save writes them next, and the two would wait for each other.
async fn waits_for_the_account_before_its_days(
    app: &TestApp,
    id: i64,
    request: impl Future<Output = ()> + Send + 'static,
) {
    let mut save = app.state.db.begin().await.unwrap();
    picsou::db::query("SELECT id FROM account WHERE id = $1 FOR NO KEY UPDATE")
        .bind(id)
        .execute(&mut save)
        .await
        .unwrap();
    let request = tokio::spawn(request);
    wait_until_blocked(app, &request).await;
    for table in ["balance_snapshot", "debt", "real_estate_metadata"] {
        picsou::db::query(&format!(
            "SELECT id FROM {table} WHERE account_id = $1 FOR UPDATE NOWAIT"
        ))
        .bind(id)
        .execute(&mut save)
        .await
        .unwrap_or_else(|e| panic!("the waiting request holds a row of {table}: {e}"));
    }
    save.commit().await.unwrap();
    request.await.unwrap();
}

#[tokio::test]
async fn whatever_writes_an_accounts_days_locks_it_first() {
    let app = TestApp::with_admin().await;
    // SQLite has one writer: two transactions never hold rows at once.
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    put_debt(&admin, loan, "2024-01-15", "2025-01-15").await;

    let client = admin.clone();
    waits_for_the_account_before_its_days(&app, loan, async move {
        put_debt(&client, loan, "2024-02-15", "2025-02-15").await;
    })
    .await;

    // On a carried-back day, which the statement takes over.
    let client = admin.clone();
    waits_for_the_account_before_its_days(&app, loan, async move {
        let r = client
            .post(&format!("/api/accounts/{loan}/history"))
            .json(&json!({"balance": 9000, "date": "2024-06-15"}))
            .send()
            .await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    })
    .await;

    let client = admin.clone();
    waits_for_the_account_before_its_days(&app, loan, async move {
        let r = client
            .put(&format!("/api/accounts/{loan}"))
            .json(&json!({"name": "Prêt", "type": "LOAN", "currency": "EUR", "isManual": true, "currentBalance": 800}))
            .send()
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    })
    .await;

    let house = create(&admin, "Chalet", "REAL_ESTATE", 0).await;
    put_property(&admin, house, 240000, None).await;
    let client = admin.clone();
    waits_for_the_account_before_its_days(&app, house, async move {
        put_property(&client, house, 240000, Some("2018-01-01")).await;
    })
    .await;

    // As an import rebuilds an account, before it updates it: any manual ledger, not only a loan.
    let cash = create(&admin, "Courant", "CHECKING", 500).await;
    let state = app.state.clone();
    waits_for_the_account_before_its_days(&app, cash, async move {
        let mut tx = state.db.begin().await.unwrap();
        let account = picsou::ledger::accounts::find_by_id(&mut tx, cash)
            .await
            .unwrap()
            .unwrap();
        picsou::ledger::manual_ledger::reconstruct_snapshots_from_db(
            &mut tx.as_handle(),
            &account,
            &*state.ledger.prices,
            state.clock.today(),
            state.clock.now(),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    })
    .await;
}

/// Runs `request` while another transaction holds what `lock` selects, as a sync does before it
/// writes its next account, and checks that it waits without holding the account.
async fn waits_before_it_locks_the_account(
    app: &TestApp,
    id: i64,
    lock: &str,
    request: impl Future<Output = ()> + Send + 'static,
) {
    let mut sync = app.state.db.begin().await.unwrap();
    picsou::db::query(lock).execute(&mut sync).await.unwrap();
    let request = tokio::spawn(request);
    wait_until_blocked(app, &request).await;
    picsou::db::query("SELECT id FROM account WHERE id = $1 FOR NO KEY UPDATE NOWAIT")
        .bind(id)
        .execute(&mut sync)
        .await
        .unwrap_or_else(|e| panic!("the waiting request holds the account: {e}"));
    sync.commit().await.unwrap();
    request.await.unwrap();
}

/// The first save of a loan or a property inserts a row that refers to the member.
#[tokio::test]
async fn a_first_save_waits_for_a_sync_before_it_locks_the_account() {
    let app = TestApp::with_admin().await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    let member = "SELECT id FROM family_member FOR UPDATE";
    let loan = create(&admin, "Prêt", "LOAN", 1000).await;
    let client = admin.clone();
    waits_before_it_locks_the_account(&app, loan, member, async move {
        put_debt(&client, loan, "2024-01-15", "2025-01-15").await;
    })
    .await;

    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    let client = admin.clone();
    waits_before_it_locks_the_account(&app, house, member, async move {
        put_property(&client, house, 240000, Some("2018-01-01")).await;
    })
    .await;

    // A later one inserts nothing, and a sync may hold the account before it asks for the member.
    let mut sync = app.state.db.begin().await.unwrap();
    picsou::db::query(member).execute(&mut sync).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        put_debt(&admin, loan, "2024-02-15", "2025-02-15").await;
        put_property(&admin, house, 240000, Some("2020-01-01")).await;
    })
    .await
    .expect("a later save waited for the member");
    sync.commit().await.unwrap();
}

/// An import records its ISINs, then writes the account.
#[tokio::test]
async fn a_trade_entered_by_isin_records_it_before_it_locks_the_account() {
    let app = TestApp::with_admin().await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    let shares = create(&admin, "Titres", "COMPTE_TITRES", 0).await;
    let trade = |quantity: i64| {
        json!({"date": "2026-01-12", "description": "Achat", "amount": -1000, "txType": "BUY",
               "ticker": "IE000BI8OT95", "quantity": quantity, "pricePerUnit": 100})
    };
    let url = format!("/api/accounts/{shares}/transactions");
    let r = admin.post(&url).json(&trade(10)).send().await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    let stored = r.json()["id"].as_i64().unwrap();
    let profile = "SELECT id FROM security_profile WHERE isin = 'IE000BI8OT95' FOR UPDATE";

    let (client, body, to) = (admin.clone(), trade(10), url.clone());
    waits_before_it_locks_the_account(&app, shares, profile, async move {
        let r = client.post(&to).json(&body).send().await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
    })
    .await;
    let body = trade(20);
    waits_before_it_locks_the_account(&app, shares, profile, async move {
        let r = admin
            .put(&format!("{url}/{stored}"))
            .json(&body)
            .send()
            .await;
        assert!(r.status.is_success(), "{}", r.text());
    })
    .await;
}

/// An import changes or removes a row, then writes the balance of its account.
#[tokio::test]
async fn an_edited_or_deleted_row_is_locked_before_its_account() {
    let app = TestApp::with_admin().await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    let cash = create(&admin, "Courant", "CHECKING", 500).await;
    let row = repay(&admin, cash, "2026-01-12").await;

    // The edit leaves the fees out: they stay as the other request stored them.
    let other = format!("UPDATE \"transaction\" SET fees = 3 WHERE id = {row}");
    let client = admin.clone();
    waits_before_it_locks_the_account(&app, cash, &other, async move {
        edit_repayment(&client, cash, row).await;
    })
    .await;
    let fees: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT fees FROM \"transaction\" WHERE id = $1")
            .bind(row)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(fees, d("3"));

    waits_before_it_locks_the_account(&app, cash, &other, async move {
        delete_repayment(&admin, cash, row).await;
    })
    .await;
}

/// A synced account's figures are its sync's: an entry rewrites none, and a sync that holds the
/// account may be about to record the same ISIN.
#[tokio::test]
async fn an_entry_on_a_synced_account_does_not_wait_for_its_sync() {
    let app = TestApp::with_admin().await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    let shares = create(&admin, "Titres", "COMPTE_TITRES", 0).await;
    exec(
        &app,
        &format!("UPDATE account SET is_manual = false WHERE id = {shares}"),
    )
    .await;
    let mut sync = app.state.db.begin().await.unwrap();
    picsou::db::query("SELECT id FROM account WHERE id = $1 FOR NO KEY UPDATE")
        .bind(shares)
        .execute(&mut sync)
        .await
        .unwrap();
    let url = format!("/api/accounts/{shares}/transactions");
    let trade = json!({"date": "2026-01-12", "description": "Achat", "amount": -1000, "txType": "BUY",
                       "ticker": "IE000BI8OT95", "quantity": 10, "pricePerUnit": 100});
    let entries = async {
        let r = admin.post(&url).json(&trade).send().await;
        assert_eq!(r.status, StatusCode::CREATED, "{}", r.text());
        let entry = format!("{url}/{}", r.json()["id"]);
        let r = admin.put(&entry).json(&trade).send().await;
        assert!(r.status.is_success(), "{}", r.text());
        let r = admin.delete(&entry).send().await;
        assert!(r.status.is_success(), "{}", r.text());
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), entries)
        .await
        .expect("an entry waited for the sync");
    sync.commit().await.unwrap();
}

/// Both ends of an estimate, a value found and none, write the address then the balance.
#[tokio::test]
async fn an_estimate_locks_the_property_before_its_address() {
    let ign = MockServer::start().await;
    let cerema = MockServer::start().await;
    // Prices are known in the first town only.
    for (address, code) in [("10 Rue Test", "33063"), ("20 Rue Test", "33999")] {
        Mock::given(method("GET"))
            .and(path("/search"))
            .and(query_param_contains("q", address))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"features": [{
                "geometry": {"coordinates": [-0.58, 44.84]},
                "properties": {"label": address, "score": 0.95, "citycode": code, "postcode": "33000", "city": "Bordeaux"}
            }]})))
            .mount(&ign)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/indicateurs/dv3f/prix/annuel/"))
        .and(query_param("code", "33063"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"count":1,"results":[{"annee":"2024","echelle":"communes","code":"33063",
               "nbtrans_cod111":200,"pxm2_median_cod111":4000.00,"pxm2_q25_cod111":3500.00,"pxm2_q75_cod111":4700.00}]}"#,
        ))
        .mount(&cerema)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("GEOCODING_API_URL", ign.uri())
        .env("CEREMA_API_URL", cerema.uri())
        .env("INSEE_API_URL", cerema.uri())
        .spawn()
        .await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    for address in ["10 Rue Test", "20 Rue Test"] {
        let house = create(&admin, "Chalet", "REAL_ESTATE", 200000).await;
        let r = admin
            .put(&format!("/api/accounts/{house}/real-estate"))
            .json(&json!({"purchasePrice": 200000, "propertyType": "HOUSE", "address": address, "city": "Bordeaux", "surfaceArea": 100}))
            .send()
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        let state = app.state.clone();
        waits_for_the_account_before_its_days(&app, house, async move {
            let member = picsou::ledger::accounts::find_by_id(&state.db, house)
                .await
                .unwrap()
                .unwrap()
                .member_id;
            picsou::wealth::real_estate::valuation::estimate(&state, house, member)
                .await
                .unwrap();
        })
        .await;
    }
}

/// Runs `request` while another one, holding the account, stores what `sql` writes to it, then
/// lets both finish.
async fn while_another_writes(
    app: &TestApp,
    id: i64,
    sql: &str,
    request: impl Future<Output = ()> + Send + 'static,
) {
    let mut other = app.state.db.begin().await.unwrap();
    picsou::db::query("SELECT id FROM account WHERE id = $1 FOR NO KEY UPDATE")
        .bind(id)
        .execute(&mut other)
        .await
        .unwrap();
    picsou::db::query(sql).execute(&mut other).await.unwrap();
    let request = tokio::spawn(request);
    wait_until_blocked(app, &request).await;
    other.commit().await.unwrap();
    request.await.unwrap();
}

async fn edit_repayment(client: &Client, id: i64, tx: i64) {
    let r = client
        .put(&format!("/api/accounts/{id}/transactions/{tx}"))
        .json(&json!({"date": "2026-01-12", "description": "Remboursement", "amount": 70, "txType": "DEPOSIT"}))
        .send()
        .await;
    assert!(r.status.is_success(), "{}", r.text());
}

async fn delete_repayment(client: &Client, id: i64, tx: i64) {
    let r = client
        .delete(&format!("/api/accounts/{id}/transactions/{tx}"))
        .send()
        .await;
    assert!(r.status.is_success(), "{}", r.text());
}

fn stored_repayment(id: i64, date: &str) -> String {
    format!(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, created_at) \
         VALUES ({id}, '{date}', 'Remboursement', 100, 'EUR', true, now())"
    )
}

#[tokio::test]
async fn a_transaction_counts_what_another_one_stored_while_it_waited() {
    let app = TestApp::with_admin().await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    let one_by_one = create(&admin, "Courant", "CHECKING", 500).await;
    let at_once = create(&admin, "Commun", "CHECKING", 500).await;
    let same = async || {
        assert_eq!(
            history(&admin, at_once).await,
            history(&admin, one_by_one).await
        );
    };

    repay(&admin, one_by_one, "2026-01-10").await;
    let kept = repay(&admin, one_by_one, "2026-01-12").await;
    let client = admin.clone();
    while_another_writes(
        &app,
        at_once,
        &stored_repayment(at_once, "2026-01-10"),
        async move {
            repay(&client, at_once, "2026-01-12").await;
        },
    )
    .await;
    same().await;
    let changed: i64 = picsou::db::query_scalar(
        "SELECT id FROM \"transaction\" WHERE account_id = $1 AND date = '2026-01-12'",
    )
    .bind(at_once)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    repay(&admin, one_by_one, "2026-01-08").await;
    edit_repayment(&admin, one_by_one, kept).await;
    let client = admin.clone();
    while_another_writes(
        &app,
        at_once,
        &stored_repayment(at_once, "2026-01-08"),
        async move {
            edit_repayment(&client, at_once, changed).await;
        },
    )
    .await;
    same().await;

    repay(&admin, one_by_one, "2026-01-06").await;
    delete_repayment(&admin, one_by_one, kept).await;
    let client = admin.clone();
    while_another_writes(
        &app,
        at_once,
        &stored_repayment(at_once, "2026-01-06"),
        async move {
            delete_repayment(&client, at_once, changed).await;
        },
    )
    .await;
    same().await;
}

#[tokio::test]
async fn hiding_an_account_keeps_what_another_request_stored_while_it_waited() {
    let app = TestApp::with_admin().await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    let cash = create(&admin, "Courant", "CHECKING", 500).await;
    let client = admin.clone();
    while_another_writes(
        &app,
        cash,
        &format!("UPDATE account SET name = 'Commun' WHERE id = {cash}"),
        async move {
            let r = client
                .put(&format!("/api/accounts/{cash}/visibility"))
                .json(&json!({"hidden": true}))
                .send()
                .await;
            assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        },
    )
    .await;
    let account = admin
        .get(&format!("/api/accounts/{cash}"))
        .send()
        .await
        .json();
    assert_eq!(account["name"], "Commun");
    assert_eq!(account["hidden"], true);
}

async fn balance(client: &Client, id: i64) -> rust_decimal::Decimal {
    let account = client
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    d(&num(&account["currentBalance"]))
}

/// The form resends the balance it opened with: a statement of it would cancel the entry for good.
#[tokio::test]
async fn renaming_an_account_keeps_an_entry_stored_while_it_waited() {
    let app = TestApp::with_admin().await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    let one_by_one = create(&admin, "Courant", "CHECKING", 500).await;
    let at_once = create(&admin, "Commun", "CHECKING", 500).await;
    repay(&admin, one_by_one, "2026-01-10").await;
    let counted = balance(&admin, one_by_one).await;
    let client = admin.clone();
    while_another_writes(
        &app,
        at_once,
        &format!(
            "WITH entry AS ({}) UPDATE account SET current_balance = {counted} WHERE id = {at_once}",
            stored_repayment(at_once, "2026-01-10")
        ),
        async move {
            let r = client
                .put(&format!("/api/accounts/{at_once}"))
                .json(&json!({"name": "Vacances", "type": "CHECKING", "currency": "EUR", "isManual": true, "currentBalance": 500}))
                .send()
                .await;
            assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        },
    )
    .await;
    assert_eq!(balance(&admin, at_once).await, counted);

    for id in [one_by_one, at_once] {
        repay(&admin, id, "2026-01-12").await;
    }
    assert_eq!(
        balance(&admin, at_once).await,
        balance(&admin, one_by_one).await
    );
}

#[tokio::test]
async fn an_account_keeps_the_logo_of_the_bank_it_is_saved_with() {
    let app = TestApp::with_admin().await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    let cash = create(&admin, "Courant", "CHECKING", 500).await;
    let bank = |name: &str| {
        format!(
            "UPDATE account SET provider = '{name}', logo_url = 'https://{name}.example/logo.png' WHERE id = {cash}"
        )
    };
    exec(&app, &bank("first")).await;
    let client = admin.clone();
    while_another_writes(&app, cash, &bank("second"), async move {
        let r = client
            .put(&format!("/api/accounts/{cash}"))
            .json(&json!({"name": "Courant", "type": "CHECKING", "provider": "first", "currency": "EUR", "isManual": true, "currentBalance": 500}))
            .send()
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    })
    .await;
    let saved: (String, String) =
        picsou::db::query_as("SELECT provider, logo_url FROM account WHERE id = $1")
            .bind(cash)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        saved,
        (
            "first".to_owned(),
            "https://first.example/logo.png".to_owned()
        )
    );
}

/// An import removes the row, which clears its link in the loan's terms; a repayment locks those
/// terms, then the cash account. A deletion follows both orders.
#[tokio::test]
async fn deleting_a_peer_loans_outflow_locks_the_row_then_the_terms_then_the_account() {
    let app = TestApp::with_admin().await;
    if app.state.db.is_sqlite() {
        return;
    }
    let admin = app.login_admin().await;
    for (held, free) in [("row", "terms"), ("terms", "account")] {
        let cash = create(&admin, "Courant", "CHECKING", 5000).await;
        let loan = create(&admin, "Alice", "PEER_LOAN", 0).await;
        let r = admin
            .put(&format!("/api/accounts/{loan}/peer-loan"))
            .json(&json!({"principal": 1000, "lentAt": "2026-01-05", "linkedAccountId": cash}))
            .send()
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        let outflow: i64 = picsou::db::query_scalar(
            "SELECT lending_transaction_id FROM peer_loan_terms WHERE account_id = $1",
        )
        .bind(loan)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        let rows = |what: &str| match what {
            "row" => format!("SELECT id FROM \"transaction\" WHERE id = {outflow}"),
            "terms" => format!("SELECT id FROM peer_loan_terms WHERE account_id = {loan}"),
            _ => format!("SELECT id FROM account WHERE id = {cash}"),
        };

        let mut other = app.state.db.begin().await.unwrap();
        picsou::db::query(&format!("{} FOR UPDATE", rows(held)))
            .execute(&mut other)
            .await
            .unwrap();
        let client = admin.clone();
        let deletion = tokio::spawn(async move { delete_repayment(&client, cash, outflow).await });
        wait_until_blocked(&app, &deletion).await;
        picsou::db::query(&format!("{} FOR NO KEY UPDATE NOWAIT", rows(free)))
            .execute(&mut other)
            .await
            .unwrap_or_else(|e| panic!("waiting for the {held}, it holds the {free}: {e}"));
        other.commit().await.unwrap();
        deletion.await.unwrap();
    }
}

/// The transaction id comes from the URL: another member's must not lock their loan.
#[tokio::test]
async fn deleting_another_members_outflow_is_refused_without_waiting_for_their_loan() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let cash = create(&admin, "Courant", "CHECKING", 5000).await;
    let loan = create(&admin, "Alice", "PEER_LOAN", 0).await;
    let r = admin
        .put(&format!("/api/accounts/{loan}/peer-loan"))
        .json(&json!({"principal": 1000, "lentAt": "2026-01-05", "linkedAccountId": cash}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    let outflow: i64 = picsou::db::query_scalar(
        "SELECT lending_transaction_id FROM peer_loan_terms WHERE account_id = $1",
    )
    .bind(loan)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    app.create_member("bob", "bob-password-1000").await;
    let bob = app.login("bob", "bob-password-1000").await;
    let own = create(&bob, "Courant", "CHECKING", 500).await;

    // SQLite has one writer: there, only the refusal is checked.
    let mut repayment = None;
    if !app.state.db.is_sqlite() {
        let mut tx = app.state.db.begin().await.unwrap();
        picsou::db::query("SELECT id FROM peer_loan_terms WHERE account_id = $1 FOR UPDATE")
            .bind(loan)
            .execute(&mut tx)
            .await
            .unwrap();
        repayment = Some(tx);
    }
    for account in [own, cash] {
        let url = format!("/api/accounts/{account}/transactions/{outflow}");
        let r = tokio::time::timeout(std::time::Duration::from_secs(10), bob.delete(&url).send())
            .await
            .expect("the request waited for another member's loan");
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{}", r.text());
    }
    if let Some(tx) = repayment {
        tx.commit().await.unwrap();
    }
    let kept: i64 = picsou::db::query_scalar("SELECT COUNT(*) FROM \"transaction\" WHERE id = $1")
        .bind(outflow)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(kept, 1);
}
