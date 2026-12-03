//! A synced cash account taken over by hand (issue #560): a livret Enable Banking lists but no
//! longer refreshes, kept up to date with manual deposits. The TestApp clock is 2026-01-15.

use picsou::testing::TestApp;
use serde_json::json;

use super::support::{admin_member, d, exec, num};

/// A savings account the bank last valued at 1000 on 2026-01-08, after 900 on 2026-01-05; the
/// daily job copied that figure onto 2026-01-10.
async fn synced_livret(app: &TestApp) -> i64 {
    let me = admin_member(app).await;
    let id: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         external_account_id, last_synced_at, created_at, updated_at) \
         VALUES ($1, 'Livret A', 'SAVINGS', 'EUR', 1000, false, '#000000', 'uid-livret', \
         '2026-01-14 08:00:00+00', now(), now()) RETURNING id",
    )
    .bind(me)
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
                 VALUES ({id}, '{date}', {balance}, {balance}, '{date} 08:00:00+00', 'DERIVED')"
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
