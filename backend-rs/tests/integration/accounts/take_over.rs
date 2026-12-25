//! A synced Enable Banking cash account taken over by hand (issue #560): a livret Enable Banking
//! lists but no longer refreshes, kept up to date with manual deposits. The TestApp clock is
//! 2026-01-15.

use axum::http::StatusCode;
use picsou::testing::TestApp;
use serde_json::json;

use super::support::{admin_member, d, exec, num};

async fn enable_banking_requisition(app: &TestApp, member_id: i64, ext_id: &str) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO requisition (member_id, requisition_id, institution_id, institution_name, status, \
         created_at, updated_at) \
         VALUES ($1, $2, 'Synthetic Bank::FR::personal', 'Synthetic Bank', 'LINKED', now(), now()) \
         RETURNING id",
    )
    .bind(member_id)
    .bind(ext_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// An Enable Banking savings account the bank last valued at 1000 on 2026-01-08, after 900 on
/// 2026-01-05; the daily job copied that figure onto 2026-01-10.
async fn synced_livret(app: &TestApp) -> i64 {
    let me = admin_member(app).await;
    let req_id = enable_banking_requisition(app, me, "req-livret").await;
    let id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Livret A', 'SAVINGS', 'EUR', 1000, false, '#000000', 'uid-livret', $2, \
         '2026-01-14T08:00:00Z', now(), now()) RETURNING id",
    )
    .bind(me)
    .bind(req_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    for (date, balance) in [
        ("2026-01-05", "900"),
        ("2026-01-08", "1000"),
        ("2026-01-10", "1000"),
    ] {
        exec(
            app,
            &format!(
                "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
                 VALUES ({id}, '{date}', {balance}, {balance}, '{date}T08:00:00Z', 'DERIVED')"
            ),
        )
        .await;
    }
    id
}

async fn history(admin: &picsou::testing::Client, id: i64) -> Vec<(String, String)> {
    admin
        .get(&format!("/api/accounts/{id}/history?from=2026-01-01"))
        .send()
        .await
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let balance: rust_decimal::Decimal = num(&s["balance"]).parse().unwrap();
            (
                s["date"].as_str().unwrap().to_owned(),
                balance.normalize().to_string(),
            )
        })
        .collect()
}

async fn deposit(admin: &picsou::testing::Client, id: i64, date: &str, amount: u32) {
    admin
        .post(&format!("/api/accounts/{id}/transactions"))
        .json(&json!({"date": date, "description": "Virement", "amount": amount, "txType": "DEPOSIT"}))
        .send()
        .await;
}

async fn balance(admin: &picsou::testing::Client, id: i64) -> rust_decimal::Decimal {
    num(&admin
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json()["currentBalance"])
    .parse()
    .unwrap()
}

#[tokio::test]
async fn a_synced_livret_taken_over_by_hand_adds_its_deposits_to_the_imported_balance() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = synced_livret(&app).await;
    let before = admin
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    assert_eq!(before["canTakeOver"], true);

    deposit(&admin, id, "2026-01-12", 100).await;
    deposit(&admin, id, "2026-01-14", 250).await;
    // Still synced: the rows are annotations, the bank owns the figure.
    assert_eq!(balance(&admin, id).await, d("1000"));

    let updated = admin
        .put(&format!("/api/accounts/{id}"))
        .json(
            &json!({"name": "Livret A", "type": "SAVINGS", "currency": "EUR",
                      "isManual": true, "currentBalance": 1000}),
        )
        .send()
        .await
        .json();

    assert_eq!(updated["isManual"], true);
    assert!(updated.get("canTakeOver").is_none());
    assert_eq!(balance(&admin, id).await, d("1350"));
    assert_eq!(
        history(&admin, id).await,
        [
            ("2026-01-05", "900"),
            ("2026-01-08", "1000"),
            ("2026-01-12", "1100"),
            ("2026-01-14", "1350"),
            ("2026-01-15", "1350"),
        ]
        .map(|(date, b)| (date.to_owned(), b.to_owned()))
    );

    // From now on a deposit moves the balance and the curve like on any manual account.
    deposit(&admin, id, "2026-01-15", 50).await;
    assert_eq!(balance(&admin, id).await, d("1400"));
    let points = history(&admin, id).await;
    assert_eq!(
        points.last(),
        Some(&("2026-01-15".to_owned(), "1400".to_owned()))
    );
    assert!(
        points.iter().all(|(_, b)| !b.starts_with('-')),
        "{points:?}"
    );
}

#[tokio::test]
async fn saving_a_synced_account_without_ticking_manual_leaves_it_synced() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = synced_livret(&app).await;
    deposit(&admin, id, "2026-01-12", 100).await;

    let updated = admin
        .put(&format!("/api/accounts/{id}"))
        .json(
            &json!({"name": "Livret", "type": "SAVINGS", "currency": "EUR",
                      "isManual": false, "currentBalance": 1000}),
        )
        .send()
        .await
        .json();

    assert_eq!(updated["isManual"], false);
    assert_eq!(updated["canTakeOver"], true);
    assert_eq!(balance(&admin, id).await, d("1000"));
    let sources: Vec<String> = picsou::db::query_scalar(
        "SELECT source FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(sources, ["DERIVED", "DERIVED", "DERIVED"]);
}

#[tokio::test]
async fn editing_a_synced_loan_with_is_manual_true_keeps_it_synced() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let me = admin_member(&app).await;
    let req_id = enable_banking_requisition(&app, me, "req-loan").await;

    for (name, ext_id, requisition_id) in [
        ("BNP Loan", "bnp_loan_1", None),
        ("EB Loan", "uid-eb-loan", Some(req_id)),
    ] {
        let id: i64 = picsou::db::query_scalar(
            "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
             external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
             VALUES ($1, $2, 'LOAN', 'EUR', -120000, false, '#64748b', $3, $4, \
             '2026-01-14T08:00:00Z', now(), now()) RETURNING id",
        )
        .bind(me)
        .bind(name)
        .bind(ext_id)
        .bind(requisition_id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        exec(
            &app,
            &format!(
                "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
                 VALUES ({id}, '2026-01-10', -120000, -120000, '2026-01-10T08:00:00Z', 'DERIVED')"
            ),
        )
        .await;

        let fetched = admin
            .get(&format!("/api/accounts/{id}"))
            .send()
            .await
            .json();
        assert!(fetched.get("canTakeOver").is_none());

        let resp = admin
            .put(&format!("/api/accounts/{id}"))
            .json(&json!({
                "name": format!("{name} renamed"),
                "type": "LOAN",
                "currency": "EUR",
                "isManual": true,
                "currentBalance": 120000
            }))
            .send()
            .await;
        assert_eq!(resp.status, StatusCode::OK);
        let updated = resp.json();
        assert_eq!(updated["isManual"], false);
        assert!(updated.get("canTakeOver").is_none());

        let sources: Vec<String> =
            picsou::db::query_scalar("SELECT source FROM balance_snapshot WHERE account_id = $1")
                .bind(id)
                .fetch_all(&app.state.db)
                .await
                .unwrap();
        assert_eq!(sources, ["DERIVED"]);
    }
}

#[tokio::test]
async fn taking_over_a_non_enable_banking_synced_account_returns_400() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let me = admin_member(&app).await;
    let id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Bourso Livret', 'SAVINGS', 'EUR', 1000, false, '#000000', 'bourso_livret_1', \
         '2026-01-14T08:00:00Z', now(), now()) RETURNING id",
    )
    .bind(me)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    exec(
        &app,
        &format!(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
             VALUES ({id}, '2026-01-10', 1000, 1000, '2026-01-10T08:00:00Z', 'DERIVED')"
        ),
    )
    .await;

    let fetched = admin
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    assert!(fetched.get("canTakeOver").is_none());

    let resp = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({
            "name": "Bourso Livret",
            "type": "SAVINGS",
            "currency": "EUR",
            "isManual": true,
            "currentBalance": 1000
        }))
        .send()
        .await;
    assert_eq!(resp.status, StatusCode::BAD_REQUEST);
    let body = resp.json();
    assert_eq!(body["code"], "ACCOUNT_TAKE_OVER_UNSUPPORTED");

    let after = admin
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    assert_eq!(after["isManual"], false);
    let sources: Vec<String> =
        picsou::db::query_scalar("SELECT source FROM balance_snapshot WHERE account_id = $1")
            .bind(id)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(sources, ["DERIVED"]);
}

#[tokio::test]
async fn taking_over_a_synced_investment_account_returns_400() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let me = admin_member(&app).await;
    let req_id = enable_banking_requisition(&app, me, "req-pea").await;
    let id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'PEA', 'PEA', 'EUR', 5000, false, '#000000', 'uid-pea', $2, \
         '2026-01-14T08:00:00Z', now(), now()) RETURNING id",
    )
    .bind(me)
    .bind(req_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    let fetched = admin
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    assert!(fetched.get("canTakeOver").is_none());

    let resp = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({
            "name": "PEA",
            "type": "PEA",
            "currency": "EUR",
            "isManual": true,
            "currentBalance": 5000
        }))
        .send()
        .await;
    assert_eq!(resp.status, StatusCode::BAD_REQUEST);
    assert_eq!(resp.json()["code"], "ACCOUNT_TAKE_OVER_UNSUPPORTED");
    assert_eq!(
        admin
            .get(&format!("/api/accounts/{id}"))
            .send()
            .await
            .json()["isManual"],
        false
    );
}

/// An app where one zloty is worth 0.25 EUR. The server must outlive the test.
async fn zloty_app() -> (TestApp, wiremock::MockServer) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/PLNEUR=X"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 0.25},
                "timestamp": [1768471200],
                "indicators": {"quote": [{"close": [0.25]}]}
            }], "error": null}
        })))
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    (app, yahoo)
}

/// A current account synced on 15 January at 09:30, with the daily points `(date, EUR value)`,
/// each recorded at 07:00.
async fn synced_checking(
    app: &TestApp,
    uid: &str,
    currency: &str,
    held: u32,
    points: &[(&str, &str)],
) -> i64 {
    let me = admin_member(app).await;
    let req_id = enable_banking_requisition(app, me, &format!("req-{uid}")).await;
    let id: i64 = picsou::db::query_scalar(&format!(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Compte', 'CHECKING', '{currency}', {held}, false, '#000000', $2, $3, \
         '2026-01-15T09:30:00Z', '2026-01-01T08:00:00Z', now()) RETURNING id"
    ))
    .bind(me)
    .bind(uid)
    .bind(req_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    for (date, eur) in points {
        exec(
            app,
            &format!(
                "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
                 VALUES ({id}, '{date}', {eur}, {eur}, '{date}T07:00:00Z', 'DERIVED')"
            ),
        )
        .await;
    }
    id
}

async fn take_over(admin: &picsou::testing::Client, id: i64, currency: &str, held: u32) {
    let r = admin
        .put(&format!("/api/accounts/{id}"))
        .json(
            &json!({"name": "Compte", "type": "CHECKING", "currency": currency,
                      "isManual": true, "currentBalance": held}),
        )
        .send()
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text());
}

/// The bank sent a deposit and the balance that counts it while no provider gave the rate, so that
/// day has no point. The day before must not become the statement of the new balance.
#[tokio::test]
async fn a_deposit_synced_without_a_rate_counts_once_after_a_take_over() {
    let (app, _yahoo) = zloty_app().await;
    let admin = app.login_admin().await;
    let id = synced_checking(&app, "uid-pln", "PLN", 6000, &[("2026-01-14", "1250")]).await;
    // Bound, as the app stores it: SQLite compares instants as text.
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, created_at) \
         VALUES ($1, '2026-01-15', 'Virement', 1000, 'PLN', false, $2)",
    )
    .bind(id)
    .bind("2026-01-15T09:30:00Z".parse::<chrono::DateTime<chrono::Utc>>().unwrap())
    .execute(&app.state.db)
    .await
    .unwrap();

    take_over(&admin, id, "PLN", 6000).await;

    assert_eq!(balance(&admin, id).await, d("6000"));
}

/// The case of issue #560 without a rate: the bank lists the account without its balance, so every
/// sync moves `last_synced_at` alone, and the daily job left no point since 12 January. What the
/// member entered since the balance was served is not in it.
#[tokio::test]
async fn a_deposit_entered_on_a_foreign_account_the_bank_no_longer_serves_counts() {
    let (app, _yahoo) = zloty_app().await;
    let admin = app.login_admin().await;
    for (uid, held, eur, expected) in [
        ("uid-stale", 5000, "1250", "6000"),
        ("uid-never-served", 0, "0", "1000"),
    ] {
        let points = [("2026-01-10", eur), ("2026-01-11", eur)];
        let id = synced_checking(&app, uid, "PLN", held, &points).await;
        deposit(&admin, id, "2026-01-13", 1000).await;

        take_over(&admin, id, "PLN", held).await;

        assert_eq!(balance(&admin, id).await, d(expected), "{uid}");
    }
}

/// A card the bank lists without what it owes (only the credit left), so no sync stores a balance
/// or a point, and the daily job repeats the zero it started from. The member syncs, then switches
/// the card to manual, before the daily job of that day. The rate is known all along.
#[tokio::test]
async fn a_foreign_card_switched_before_the_daily_job_keeps_its_payments() {
    let (app, _yahoo) = zloty_app().await;
    let admin = app.login_admin().await;
    let points = [
        ("2026-01-12", "0"),
        ("2026-01-13", "0"),
        ("2026-01-14", "0"),
    ];
    let id = synced_checking(&app, "uid-card", "PLN", 0, &points).await;
    exec(
        &app,
        &format!("UPDATE account SET type = 'CREDIT_CARD' WHERE id = {id}"),
    )
    .await;
    for (date, amount, stored_at) in [
        ("2026-01-13", "-200", "2026-01-13T06:55:00Z"),
        ("2026-01-15", "-50", "2026-01-15T09:30:00Z"),
    ] {
        picsou::db::query(&format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, created_at) \
             VALUES ($1, '{date}', 'Achat', $2, 'PLN', false, $3)"
        ))
        .bind(id)
        .bind(d(amount))
        .bind(
            stored_at
                .parse::<chrono::DateTime<chrono::Utc>>()
                .unwrap(),
        )
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    let switched = admin
        .put(&format!("/api/accounts/{id}"))
        .json(
            &json!({"name": "Carte", "type": "CREDIT_CARD", "currency": "PLN",
                      "isManual": true, "currentBalance": 0}),
        )
        .send()
        .await;
    assert_eq!(switched.status, StatusCode::OK, "{}", switched.text());

    assert_eq!(balance(&admin, id).await, d("-250"));
}

/// The balance of a zloty card, at `stored` with these points, taken over after the sync of 15
/// January brought `row` and left no point.
async fn card_taken_over(points: &[(&str, &str)], stored: i64, row: i64) -> rust_decimal::Decimal {
    let (app, _yahoo) = zloty_app().await;
    let admin = app.login_admin().await;
    let id = synced_checking(&app, "uid-card-served", "PLN", 0, points).await;
    exec(
        &app,
        &format!(
            "UPDATE account SET type = 'CREDIT_CARD', current_balance = {stored} WHERE id = {id}"
        ),
    )
    .await;
    // Bound, as the app stores it: SQLite compares instants as text.
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, created_at) \
         VALUES ($1, '2026-01-15', 'Achat', $2, 'PLN', false, $3)",
    )
    .bind(id)
    .bind(rust_decimal::Decimal::from(row))
    .bind(
        "2026-01-15T09:30:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap(),
    )
    .execute(&app.state.db)
    .await
    .unwrap();

    // The form shows a card's debt without its sign.
    let switched = admin
        .put(&format!("/api/accounts/{id}"))
        .json(
            &json!({"name": "Carte", "type": "CREDIT_CARD", "currency": "PLN",
                      "isManual": true, "currentBalance": -stored}),
        )
        .send()
        .await;
    assert_eq!(switched.status, StatusCode::OK, "{}", switched.text());
    balance(&admin, id).await
}

/// The bank served -100, with its point of 14 January, then a balance no provider gave a rate for.
#[tokio::test]
async fn a_foreign_card_synced_without_a_rate_counts_its_last_row_once() {
    let point = [("2026-01-14", "-25")];
    assert_eq!(card_taken_over(&point, -150, -50).await, d("-150"));
    assert_eq!(card_taken_over(&point, 0, 100).await, d("0"));
}

/// The bank served this card once, at -100, and lists it without a balance since: the daily job
/// repeats that figure, which leaves the purchase of the 15th out.
#[tokio::test]
async fn a_foreign_card_no_longer_served_adds_its_last_row() {
    let points = [
        ("2026-01-12", "-25"),
        ("2026-01-13", "-25"),
        ("2026-01-14", "-25"),
    ];
    assert_eq!(card_taken_over(&points, -100, -50).await, d("-150"));
}

#[tokio::test]
async fn take_over_without_snapshots_and_zero_balance_counts_prior_deposits() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let me = admin_member(&app).await;
    let req_id = enable_banking_requisition(&app, me, "req-zero").await;
    // Enable Banking listed the livret without ever reporting a balance: balance=0, no snapshots.
    let id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Livret Sans Solde', 'SAVINGS', 'EUR', 0, false, '#000000', 'uid-zero', $2, \
         '2026-01-14T08:00:00Z', '2026-01-01T08:00:00Z', now()) RETURNING id",
    )
    .bind(me)
    .bind(req_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    deposit(&admin, id, "2026-01-10", 100).await;
    deposit(&admin, id, "2026-01-12", 250).await;

    let resp = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({
            "name": "Livret Sans Solde",
            "type": "SAVINGS",
            "currency": "EUR",
            "isManual": true,
            "currentBalance": 0
        }))
        .send()
        .await;
    assert_eq!(resp.status, StatusCode::OK);
    assert_eq!(resp.json()["isManual"], true);
    assert_eq!(balance(&admin, id).await, d("350"));
    assert_eq!(
        history(&admin, id).await,
        [
            ("2026-01-10", "100"),
            ("2026-01-12", "350"),
            ("2026-01-15", "350"),
        ]
        .map(|(date, b)| (date.to_owned(), b.to_owned()))
    );
}

#[tokio::test]
async fn take_over_without_snapshots_and_nonzero_balance_anchors_on_last_synced_at() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let me = admin_member(&app).await;
    let req_id = enable_banking_requisition(&app, me, "req-nosnap").await;
    let id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Livret Sans Historique', 'SAVINGS', 'EUR', 500, false, '#000000', 'uid-nosnap', $2, \
         '2026-01-08T08:00:00Z', '2026-01-01T08:00:00Z', now()) RETURNING id",
    )
    .bind(me)
    .bind(req_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    deposit(&admin, id, "2026-01-12", 100).await;

    let resp = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({
            "name": "Livret Sans Historique",
            "type": "SAVINGS",
            "currency": "EUR",
            "isManual": true,
            "currentBalance": 500
        }))
        .send()
        .await;
    assert_eq!(resp.status, StatusCode::OK);
    assert_eq!(balance(&admin, id).await, d("600"));
    assert_eq!(
        history(&admin, id).await,
        [
            ("2026-01-08", "500"),
            ("2026-01-12", "600"),
            ("2026-01-15", "600"),
        ]
        .map(|(date, b)| (date.to_owned(), b.to_owned()))
    );
}

#[tokio::test]
async fn take_over_preserves_existing_statement_entered_at_on_anchor_snapshot() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = synced_livret(&app).await;
    let preserved = "2026-01-08T15:30:00Z";
    exec(
        &app,
        &format!(
            "UPDATE balance_snapshot SET statement_entered_at = '{preserved}' \
             WHERE account_id = {id} AND date = '2026-01-08'"
        ),
    )
    .await;

    let resp = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&json!({
            "name": "Livret A",
            "type": "SAVINGS",
            "currency": "EUR",
            "isManual": true,
            "currentBalance": 1000
        }))
        .send()
        .await;
    assert_eq!(resp.status, StatusCode::OK);

    let entered_at: Option<chrono::DateTime<chrono::Utc>> = picsou::db::query_scalar(
        "SELECT statement_entered_at FROM balance_snapshot WHERE account_id = $1 AND date = '2026-01-08'",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        entered_at,
        Some(preserved.parse::<chrono::DateTime<chrono::Utc>>().unwrap())
    );
}

#[tokio::test]
async fn deleting_the_last_synced_account_removes_the_requisition_after_a_sibling_was_taken_over() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let me = admin_member(&app).await;
    let req_id = enable_banking_requisition(&app, me, "req-shared").await;

    let checking: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Courant', 'CHECKING', 'EUR', 2000, false, '#000000', 'uid-checking', $2, \
         '2026-01-14T08:00:00Z', now(), now()) RETURNING id",
    )
    .bind(me)
    .bind(req_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    let livret: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Livret A', 'SAVINGS', 'EUR', 1000, false, '#000000', 'uid-livret-shared', $2, \
         '2026-01-14T08:00:00Z', now(), now()) RETURNING id",
    )
    .bind(me)
    .bind(req_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    let take_over = admin
        .put(&format!("/api/accounts/{livret}"))
        .json(&json!({
            "name": "Livret A",
            "type": "SAVINGS",
            "currency": "EUR",
            "isManual": true,
            "currentBalance": 1000
        }))
        .send()
        .await;
    assert_eq!(take_over.status, StatusCode::OK);
    assert_eq!(take_over.json()["isManual"], true);

    let livret_req_id: Option<i64> =
        picsou::db::query_scalar("SELECT requisition_id FROM account WHERE id = $1")
            .bind(livret)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(livret_req_id, None);

    let livret_impact = admin
        .get(&format!("/api/accounts/{livret}/deletion-impact"))
        .send()
        .await
        .json();
    assert_eq!(livret_impact, json!({"removesConnection": false}));

    let checking_impact = admin
        .get(&format!("/api/accounts/{checking}/deletion-impact"))
        .send()
        .await
        .json();
    assert_eq!(
        checking_impact,
        json!({"removesConnection": true, "connectionLabel": "Synthetic Bank"})
    );

    let deleted = admin
        .delete(&format!("/api/accounts/{checking}"))
        .send()
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);

    let left: i64 = picsou::db::query_scalar("SELECT count(*) FROM requisition WHERE id = $1")
        .bind(req_id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(
        admin
            .get(&format!("/api/accounts/{livret}"))
            .send()
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn an_already_manual_account_with_requisition_id_is_ignored_for_connection_removal() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let me = admin_member(&app).await;
    let req_shared = enable_banking_requisition(&app, me, "req-legacy-shared").await;

    let checking: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Courant', 'CHECKING', 'EUR', 2000, false, '#000000', 'uid-legacy-checking', $2, \
         '2026-01-14T08:00:00Z', now(), now()) RETURNING id",
    )
    .bind(me)
    .bind(req_shared)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    // Simulate a row taken over before requisition_id was cleared: is_manual=true with requisition_id still set.
    let manual_livret: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Livret A', 'SAVINGS', 'EUR', 1000, true, '#000000', 'uid-legacy-livret', $2, \
         '2026-01-14T08:00:00Z', now(), now()) RETURNING id",
    )
    .bind(me)
    .bind(req_shared)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    assert_eq!(
        admin
            .get(&format!("/api/accounts/{manual_livret}/deletion-impact"))
            .send()
            .await
            .json(),
        json!({"removesConnection": false})
    );
    assert_eq!(
        admin
            .get(&format!("/api/accounts/{checking}/deletion-impact"))
            .send()
            .await
            .json(),
        json!({"removesConnection": true, "connectionLabel": "Synthetic Bank"})
    );
    assert_eq!(
        admin
            .delete(&format!("/api/accounts/{checking}"))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let left: i64 = picsou::db::query_scalar("SELECT count(*) FROM requisition WHERE id = $1")
        .bind(req_shared)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0);

    // Deleting a lone already-manual account with a stale requisition_id must not report or delete the requisition.
    let req_lone = enable_banking_requisition(&app, me, "req-legacy-lone").await;
    let lone_manual: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Livret Seul', 'SAVINGS', 'EUR', 500, true, '#000000', 'uid-legacy-lone', $2, \
         '2026-01-14T08:00:00Z', now(), now()) RETURNING id",
    )
    .bind(me)
    .bind(req_lone)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    assert_eq!(
        admin
            .get(&format!("/api/accounts/{lone_manual}/deletion-impact"))
            .send()
            .await
            .json(),
        json!({"removesConnection": false})
    );
    assert_eq!(
        admin
            .delete(&format!("/api/accounts/{lone_manual}"))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let lone_left: i64 = picsou::db::query_scalar("SELECT count(*) FROM requisition WHERE id = $1")
        .bind(req_lone)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(lone_left, 1);
}

#[tokio::test]
async fn editing_a_synced_real_estate_account_or_reclassifying_to_real_estate_keeps_it_synced() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let me = admin_member(&app).await;
    let req_id = enable_banking_requisition(&app, me, "req-re").await;

    for (name, initial_type, ext_id, requisition_id) in [
        ("BNP Property", "REAL_ESTATE", "bnp_re_1", None),
        ("EB Property", "REAL_ESTATE", "uid-eb-re", Some(req_id)),
        ("BNP Reclassified", "CHECKING", "bnp_re_2", None),
        ("EB Reclassified", "CHECKING", "uid-eb-re-2", Some(req_id)),
    ] {
        let id: i64 = picsou::db::query_scalar(&format!(
            "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
             external_account_id, requisition_id, last_synced_at, created_at, updated_at) \
             VALUES ($1, $2, '{initial_type}', 'EUR', 250000, false, '#64748b', $3, $4, \
             '2026-01-14T08:00:00Z', now(), now()) RETURNING id"
        ))
        .bind(me)
        .bind(name)
        .bind(ext_id)
        .bind(requisition_id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        exec(
            &app,
            &format!(
                "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
                 VALUES ({id}, '2026-01-10', 250000, 250000, '2026-01-10T08:00:00Z', 'DERIVED')"
            ),
        )
        .await;

        let resp = admin
            .put(&format!("/api/accounts/{id}"))
            .json(&json!({
                "name": format!("{name} renamed"),
                "type": "REAL_ESTATE",
                "currency": "EUR",
                "isManual": true,
                "currentBalance": 250000
            }))
            .send()
            .await;
        assert_eq!(resp.status, StatusCode::OK, "{name}");
        let updated = resp.json();
        assert_eq!(updated["type"], "REAL_ESTATE");
        assert_eq!(updated["isManual"], false);
        assert!(updated.get("canTakeOver").is_none());

        let sources: Vec<String> =
            picsou::db::query_scalar("SELECT source FROM balance_snapshot WHERE account_id = $1")
                .bind(id)
                .fetch_all(&app.state.db)
                .await
                .unwrap();
        assert_eq!(sources, ["DERIVED"]);
    }
}

/// The bank served 5,000 owed once, and lists the card without a balance since. The zloty was worth
/// 0.2488 on the 14th, and 0.25 today: that point reads 4,976. The 30 bought on the 15th is in
/// neither figure.
#[tokio::test]
async fn a_small_purchase_is_not_lost_when_the_rate_moved_since_the_last_point() {
    let point = [("2026-01-14", "-1244")];
    assert_eq!(card_taken_over(&point, -5000, -30).await, d("-5030"));
}

/// Added in euros by mistake, then corrected: 1,000 zlotys were 250 EUR that day, and the ledger
/// counts from them.
#[tokio::test]
async fn correcting_the_currency_revalues_the_balance_typed_with_the_account() {
    let (app, _yahoo) = zloty_app().await;
    let admin = app.login_admin().await;
    let account = |currency: &str| {
        json!({"name": "Compte", "type": "CHECKING", "currency": currency, "isManual": true,
               "currentBalance": 1000})
    };
    let created = admin
        .post("/api/accounts")
        .json(&account("EUR"))
        .send()
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text());
    let id = created.json()["id"].as_i64().unwrap();
    app.clock.advance(std::time::Duration::from_secs(60));

    let corrected = admin
        .put(&format!("/api/accounts/{id}"))
        .json(&account("PLN"))
        .send()
        .await;
    assert_eq!(corrected.status, StatusCode::OK, "{}", corrected.text());
    let point: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT balance FROM balance_snapshot WHERE account_id = $1")
            .bind(id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(point, d("250"));

    let row = admin
        .post(&format!("/api/accounts/{id}/transactions"))
        .json(
            &json!({"date": app.state.clock.today().to_string(), "description": "Entry",
                      "amount": -50}),
        )
        .send()
        .await;
    assert_eq!(row.status, StatusCode::CREATED, "{}", row.text());
    assert_eq!(balance(&admin, id).await, d("950"));
}
