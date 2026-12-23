//! A property and a loan carried back to their purchase in the net-worth history (#1490).
//! TestApp's clock is 2026-01-15: both accounts are created that day.

use picsou::testing::{Client, TestApp};
use reqwest::StatusCode;
use serde_json::{Value, json};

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

    put_property(&admin, house, 240000, Some("2017-09-18")).await;
    assert_eq!(
        history(&admin, house).await,
        [point("2017-09-18", "240000"), point("2026-01-15", "275000")]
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

    put_property(&admin, house, 240000, Some("2017-09-18")).await;
    let derived = |s: &str| (s.to_owned(), "DERIVED".to_owned());
    let manual = ("2021-06-01".to_owned(), "MANUAL".to_owned());
    assert_eq!(
        sources(&app, house).await,
        [derived("2017-09-18"), manual.clone(), derived("2026-01-15")]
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
    assert_eq!(
        sources(&app, card).await,
        [("2026-01-15".to_owned(), "DERIVED".to_owned())]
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

    put_property(&admin, house, 240000, Some("2017-09-18")).await;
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
    put_property(&admin, house, 240000, Some("2017-09-18")).await;
    exec(
        &app,
        &format!(
            "UPDATE balance_snapshot SET source = 'MANUAL', balance = 243000 \
             WHERE account_id = {house} AND date = '2017-09-18'"
        ),
    )
    .await;

    put_property(&admin, house, 240000, Some("2016-06-01")).await;
    assert_eq!(
        history(&admin, house).await,
        [
            point("2016-06-01", "240000"),
            point("2017-09-18", "243000"),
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
    put_property(&admin, loan, 240000, Some("2017-09-18")).await;
    let points = history(&admin, loan).await;
    assert_eq!(points.len(), 14, "{points:?}");
    assert_eq!(points[0], point("2024-01-15", "-12000"));
}

#[tokio::test]
async fn a_value_written_over_a_carried_back_day_is_no_longer_rewritten() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let house = create(&admin, "Chalet", "REAL_ESTATE", 275000).await;
    put_property(&admin, house, 240000, Some("2017-09-18")).await;
    // As a sync writes a day: in place, still DERIVED.
    picsou::ledger::snapshots::upsert(
        &mut app.state.db.pool_handle(),
        house,
        d("251000"),
        d("251000"),
        "2017-09-18".parse().unwrap(),
        app.state.clock.now(),
    )
    .await
    .unwrap();

    put_property(&admin, house, 240000, Some("2016-06-01")).await;
    assert_eq!(
        history(&admin, house).await,
        [
            point("2016-06-01", "240000"),
            point("2017-09-18", "251000"),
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
    put_property(&admin, house, 240000, Some("2017-09-18")).await;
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
    put_property(&admin, house, 240000, Some("2017-09-18")).await;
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
    put_property(&admin, house, 240000, Some("2017-09-18")).await;
    let r = admin
        .put(&format!("/api/accounts/{house}"))
        .json(&json!({"name": "Chalet", "type": "OTHER", "currency": "EUR", "isManual": true, "currentBalance": 275000}))
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
    assert_eq!(
        sources(&app, house).await,
        [("2026-01-15".to_owned(), "DERIVED".to_owned())]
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
             VALUES ({condo}, '2017-09-18', 380000, 380000, now(), 'DERIVED', TRUE)"
        ),
    )
    .await;

    put_property(&admin, condo, 400000, Some("2016-01-01")).await;
    assert_eq!(
        sources(&app, condo).await,
        [("2026-01-15".to_owned(), "DERIVED".to_owned())]
    );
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
    put_property(&admin, house, 240000, Some("2017-09-18")).await;
    put_debt(&admin, loan, "2017-09-18", "2027-09-18").await;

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
    assert_eq!(year[1]["date"], "2025-01-18");
    assert_eq!(year.len(), 14);
    for point in &year[..13] {
        assert_eq!(
            d(&num(&point["accounts"][house.to_string()]["total"])),
            d("240000"),
            "{point}"
        );
    }
    // 12 000 over 120 instalments, 88 of them paid on 2025-01-18.
    assert_eq!(d(&num(&year[1]["total"])), d("236800"));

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
    put_property(&admin, house, 240000, Some("2017-09-18")).await;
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
        point("2017-09-18", "240000")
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
