//! The past days of a pushed snapshot (#1264): a day without a point gets one, a point Picsou
//! worked out is corrected, and a statement the member typed is never touched.

use chrono::NaiveDate;
use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{AccountType, SnapshotSource};
use picsou::ledger::snapshots::{self, NewSnapshot};
use picsou::testing::{TestApp, epoch};
use reqwest::StatusCode;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::snapshot_hook::{d, envelope, push};

struct Fixture {
    app: TestApp,
    member_id: i64,
    key: String,
}

async fn fixture() -> Fixture {
    let app = TestApp::with_admin().await;
    let (user_id, member_id) = app.create_member("alice", "password-1234").await;
    let key = app.create_access_key(user_id, &["accounts:write"]).await;
    Fixture {
        app,
        member_id,
        key,
    }
}

fn day(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, day).unwrap()
}

/// A club savings book worth 3000 today (the 15th), with the past days given.
fn book(history: Value) -> Value {
    envelope(json!([{
        "id": "book", "name": "My Club book", "type": "SAVINGS", "currency": "EUR",
        "balance": "3000.00", "history": history,
    }]))
}

type Point = (NaiveDate, Decimal, Decimal, SnapshotSource);

async fn points(app: &TestApp, account_id: i64) -> Vec<Point> {
    snapshots::find_by_account(&app.state.db, account_id)
        .await
        .unwrap()
        .into_iter()
        .map(|point| {
            (
                point.date,
                point.balance,
                point.invested_amount,
                point.source,
            )
        })
        .collect()
}

#[tokio::test]
async fn past_days_fill_the_curve_and_correct_only_what_picsou_worked_out() {
    let f = fixture().await;
    // Another connector's account, with a day of its own: nothing here is this source's.
    let mut other = NewAccount::new(f.member_id, "Other book", AccountType::Savings);
    other.is_manual = false;
    other.provider = Some("Other Club".into());
    other.external_account_id = Some("ext_other-club_book".into());
    let other = accounts::insert(&f.app.state.db, &other, epoch())
        .await
        .unwrap();
    let theirs = NewSnapshot::derived(other.id, day(1), d("700"), d("700"));
    snapshots::insert(&f.app.state.db, &theirs, epoch())
        .await
        .unwrap();

    let first = json!([
        {"date": "2026-01-01", "balance": "1000.00", "invested": "900.00"},
        {"date": "2026-01-02", "balance": "2000.00"},
    ]);
    let (status, answer) = push(&f.app, &f.key, &book(first)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    assert_eq!(
        answer["accounts"][0]["history"],
        json!({"created": 2, "updated": 0, "unchanged": 0, "skippedManual": 0})
    );
    let derived = SnapshotSource::Derived;
    assert_eq!(
        points(&f.app, id).await,
        vec![
            (day(1), d("1000"), d("900"), derived),
            // A cost nobody gave is the balance: no gain the day cannot prove.
            (day(2), d("2000"), d("2000"), derived),
            (day(15), d("3000"), d("3000"), derived),
        ]
    );

    // The member types a statement over the second day.
    let typed = snapshots::find_by_account(&f.app.state.db, id)
        .await
        .unwrap()
        .into_iter()
        .find(|point| point.date == day(2))
        .unwrap();
    snapshots::delete(&f.app.state.db, typed.id).await.unwrap();
    let mut statement = NewSnapshot::derived(id, day(2), d("2500"), d("2400"));
    statement.source = SnapshotSource::Manual;
    snapshots::insert(&f.app.state.db, &statement, epoch())
        .await
        .unwrap();

    // The source states its past again, with other figures and one more day.
    let second = json!([
        {"date": "2026-01-01", "balance": "1100.00"},
        {"date": "2026-01-02", "balance": "2100.00", "invested": "2100.00"},
        {"date": "2026-01-03", "balance": "2200.00"},
    ]);
    let (status, answer) = push(&f.app, &f.key, &book(second.clone())).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        answer["accounts"][0]["history"],
        json!({"created": 1, "updated": 1, "unchanged": 0, "skippedManual": 1})
    );
    let expected = vec![
        // Corrected, and the cost the day had is kept: the source said nothing of it.
        (day(1), d("1100"), d("900"), derived),
        // The member's statement, as they typed it.
        (day(2), d("2500"), d("2400"), SnapshotSource::Manual),
        (day(3), d("2200"), d("2200"), derived),
        (day(15), d("3000"), d("3000"), derived),
    ];
    assert_eq!(points(&f.app, id).await, expected);

    // Sent again as it was: nothing moves.
    let (_, answer) = push(&f.app, &f.key, &book(second)).await;
    assert_eq!(
        answer["accounts"][0]["history"],
        json!({"created": 0, "updated": 0, "unchanged": 2, "skippedManual": 1})
    );
    assert_eq!(points(&f.app, id).await, expected);
    // Left out, the past stays: absent never erases.
    let (_, answer) = push(
        &f.app,
        &f.key,
        &envelope(json!([{
            "id": "book", "name": "My Club book", "type": "SAVINGS", "currency": "EUR",
            "balance": "3000.00",
        }])),
    )
    .await;
    assert_eq!(answer["accounts"][0]["history"], Value::Null);
    assert_eq!(points(&f.app, id).await, expected);
    assert_eq!(
        points(&f.app, other.id).await,
        vec![(day(1), d("700"), d("700"), derived)]
    );
}

/// The cost of a day whose source gave none is its balance, and stays so once corrected: a
/// savings book never shows a gain nobody stated.
#[tokio::test]
async fn a_corrected_day_without_a_cost_shows_no_gain() {
    let f = fixture().await;
    let past = |balance: &str| book(json!([{"date": "2026-01-02", "balance": balance}]));
    push(&f.app, &f.key, &past("2000.00")).await;
    let (status, answer) = push(&f.app, &f.key, &past("2100.00")).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    let (_, balance, invested, _) = points(&f.app, id).await[0];
    assert_eq!((balance, invested), (d("2100"), d("2100")));
}

/// The cost a source stated for a past day is known: a balance the member types over that day
/// keeps it, as over a day a built-in sync wrote.
#[tokio::test]
async fn a_statement_over_a_stated_day_keeps_its_cost() {
    let f = fixture().await;
    let pushed = envelope(json!([{
        "id": "portfolio", "name": "My Club portfolio", "type": "BROKERAGE", "currency": "EUR",
        "balance": "1200.00",
        "holdings": [{"id": "line-1", "name": "Acme Robotics", "quantity": "10",
            "value": "1200.00", "averageBuyIn": "100"}],
        "history": [{"date": "2026-01-10", "balance": "1100.00", "invested": "1000.00"}],
    }]));
    let (status, answer) = push(&f.app, &f.key, &pushed).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    let alice = f.app.login("alice", "password-1234").await;
    let typed = alice
        .post(&format!("/api/accounts/{id}/history"))
        .json(&json!({"balance": 1150, "date": "2026-01-10"}))
        .send()
        .await;
    assert!(typed.status.is_success(), "{}", typed.text());
    assert_eq!(
        points(&f.app, id).await[0],
        (day(10), d("1150"), d("1000"), SnapshotSource::Manual)
    );
}

#[tokio::test]
async fn a_past_day_outside_the_contract_names_its_field_and_nothing_is_written() {
    let f = fixture().await;
    let path = "snapshot.accounts[0].history";
    let cases = [
        // Today's point is the snapshot's balance, and tomorrow has not happened.
        (
            json!([{"date": "2026-01-15", "balance": "1000.00"}]),
            format!("{path}[0].date"),
            "before today",
        ),
        (
            json!([{"date": "2026-01-01", "balance": "1000.00"}, {"date": "2026-01-16", "balance": "1000.00"}]),
            format!("{path}[1].date"),
            "before today",
        ),
        (
            json!([{"date": "2026-01-01", "balance": "1000.00"}, {"date": "2026-01-01", "balance": "2000.00"}]),
            format!("{path}[1].date"),
            "unique",
        ),
        (
            json!([{"date": "1800-01-01", "balance": "1000.00"}]),
            format!("{path}[0].date"),
            "between",
        ),
        (
            json!([{"date": "2026-01-01", "balance": "-1.00"}]),
            format!("{path}[0].balance"),
            "greater than",
        ),
        (
            json!([{"date": "2026-01-01", "balance": "1000.00", "invested": "-1.00"}]),
            format!("{path}[0].invested"),
            "greater than",
        ),
        (
            json!([{"date": "2026-01-01", "balance": "1000.00", "source": "MANUAL"}]),
            format!("{path}[0].source"),
            "unknown field",
        ),
    ];
    for (history, field, word) in cases {
        let (status, answer) = push(&f.app, &f.key, &book(history)).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}: {answer}"
        );
        let message = answer["errors"][&field].as_str().unwrap_or_default();
        assert!(message.contains(word), "{field}: {answer}");
    }
    assert!(
        accounts::find_all_by_member(&f.app.state.db, f.member_id)
            .await
            .unwrap()
            .is_empty()
    );
}
