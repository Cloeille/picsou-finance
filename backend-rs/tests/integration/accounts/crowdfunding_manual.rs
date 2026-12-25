//! Loans recorded by hand in a crowdfunding account no connector imports into: the generated
//! schedules, instalments marked paid in order, edits that keep what was paid, deletion, the
//! accounts that refuse them, and member isolation. Synthetic figures only.

use std::time::Duration;

use picsou::testing::{Client, TestApp};
use serde_json::{Value, json};

use super::support::{account, admin_member, exec};

/// Amounts come back at the column's scale on PostgreSQL, trimmed on SQLite: compare the value.
#[track_caller]
fn amount(value: &Value, expected: f64) {
    let actual = value
        .as_f64()
        .unwrap_or_else(|| panic!("expected a number, got {value}"));
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

/// A manual account named after its platform, as the add-account form writes it.
async fn crowdfunding_account(admin: &Client) -> i64 {
    let created = admin
        .post("/api/accounts")
        .json(&json!({"name": "Plateforme", "type": "CROWDFUNDING", "currency": "EUR", "currentBalance": 2500, "isManual": true, "provider": "Plateforme Synthétique"}))
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let created = created.json();
    // The platform's name is no connector: the account still takes loans by hand.
    assert_eq!(created["provider"], "Plateforme Synthétique");
    created["id"].as_i64().unwrap()
}

fn bullet() -> Value {
    json!({
        "name": "Projet Alpha",
        "investedEur": 1000,
        "ratePercent": 10,
        "startOn": "2026-01-15",
        "maturityOn": "2027-01-15",
        "repayment": "BULLET",
        "bonusEur": 20
    })
}

fn monthly(rate: &str) -> Value {
    json!({
        "name": "Projet Beta",
        "investedEur": 1200,
        "ratePercent": rate.parse::<f64>().unwrap(),
        "startOn": "2026-01-15",
        "maturityOn": "2027-01-15",
        "repayment": "MONTHLY"
    })
}

async fn create(admin: &Client, account_id: i64, body: &Value) -> Value {
    let created = admin
        .post(&format!("/api/accounts/{account_id}/loans"))
        .json(body)
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    created.json()
}

async fn mark(
    admin: &Client,
    account_id: i64,
    loan_id: i64,
    number: i64,
    body: Value,
) -> (u16, Value) {
    let answer = admin
        .put(&format!(
            "/api/accounts/{account_id}/loans/{loan_id}/instalments/{number}"
        ))
        .json(&body)
        .send()
        .await;
    (answer.status.as_u16(), answer.json())
}

#[tokio::test]
async fn a_bullet_loan_is_one_instalment_at_maturity_and_accrues_interest_on_read() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;

    let loan = create(&admin, id, &bullet()).await;
    assert_eq!(loan["provider"], "MANUAL");
    assert_eq!(loan["state"], "ONGOING");
    assert_eq!(loan["stale"], false);
    // A manual loan has no line in the account: the account's value is the member's own.
    assert!(loan.get("ticker").is_none(), "{loan}");
    amount(&loan["remainingEur"], 1000.0);
    amount(&loan["accruedInterestEur"], 0.0);
    let instalments = loan["instalments"].as_array().unwrap();
    assert_eq!(instalments.len(), 1, "{loan}");
    let only = &instalments[0];
    assert_eq!(only["dueOn"], "2027-01-15");
    amount(&only["capitalEur"], 1000.0);
    amount(&only["interestEur"], 120.0);
    amount(&only["bonusEur"], 20.0);
    amount(&only["amountEur"], 1120.0);
    assert_eq!(only["paid"], false);

    // 73 days later: 1000 × 10 % × 73 / 365.
    app.clock.advance(Duration::from_secs(73 * 86_400));
    let admin = app.login_admin().await;
    let loan_id = loan["id"].as_i64().unwrap();
    let read: Value = admin
        .get(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .send()
        .await
        .json();
    amount(&read["accruedInterestEur"], 20.0);
    assert_eq!(read["nextDueOn"], "2027-01-15");

    // Listed with the account's loans; the account's value is untouched.
    let loans: Value = admin
        .get(&format!("/api/accounts/{id}/loans"))
        .send()
        .await
        .json();
    assert_eq!(loans.as_array().map(Vec::len), Some(1), "{loans}");
    let account: Value = admin
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    amount(&account["currentBalance"], 2500.0);
}

#[tokio::test]
async fn instalments_paid_early_go_in_order_and_an_edit_keeps_them() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;
    let loan = create(&admin, id, &monthly("6")).await;
    let loan_id = loan["id"].as_i64().unwrap();
    assert_eq!(loan["instalments"].as_array().map(Vec::len), Some(12));
    amount(&loan["instalments"][0]["amountEur"], 103.28);

    // Today is the start (2026-01-15): nothing is due yet. Not the first one still owed.
    let (status, _) = mark(&admin, id, loan_id, 2, json!({"paid": true})).await;
    assert_eq!(status, 400);
    // Not in the future, nor before the loan started.
    for date in ["2026-12-01", "2026-01-01"] {
        let (status, _) = mark(
            &admin,
            id,
            loan_id,
            1,
            json!({"paid": true, "paidOn": date}),
        )
        .await;
        assert_eq!(status, 400, "{date}");
    }
    let (status, paid) = mark(&admin, id, loan_id, 1, json!({"paid": true})).await;
    assert_eq!(status, 200, "{paid}");
    let first = paid["instalments"][0].clone();
    assert_eq!(first["paid"], true);
    // Paid ahead of its due date (2026-02-15): dated the server's today.
    assert_eq!(first["paidOn"], "2026-01-15");
    amount(&paid["capitalRepaidEur"], 97.28);
    amount(&paid["remainingEur"], 1102.72);
    amount(&paid["interestEur"], 6.0);

    // The rate corrected: the paid instalment stays as it was, the rest follows the new rate on
    // what it left.
    let edited = admin
        .put(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .json(&monthly("9"))
        .send()
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    let edited = edited.json();
    assert_eq!(edited["instalments"][0], first);
    assert_eq!(edited["instalments"].as_array().map(Vec::len), Some(12));
    let second = &edited["instalments"][1];
    assert_eq!(second["number"], 2);
    assert_eq!(second["paid"], false);
    amount(&second["capitalOwedBeforeEur"], 1102.72);
    // 0.75 % a month on 1102.72.
    amount(&second["interestEur"], 8.27);
    let capital: f64 = edited["instalments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| line["capitalEur"].as_f64().unwrap())
        .sum();
    assert!((capital - 1200.0).abs() < 0.001, "{capital}");

    // Terms the payment already passed are refused, the loan left as it was.
    let mut smaller = monthly("9");
    smaller["investedEur"] = json!(50);
    let refused = admin
        .put(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .json(&smaller)
        .send()
        .await;
    assert_eq!(refused.status, 400, "{}", refused.text());

    // An early payment goes back to owed: only the last one paid.
    let (status, _) = mark(&admin, id, loan_id, 2, json!({"paid": false})).await;
    assert_eq!(status, 400);
    let (status, owed) = mark(&admin, id, loan_id, 1, json!({"paid": false})).await;
    assert_eq!(status, 200, "{owed}");
    amount(&owed["capitalRepaidEur"], 0.0);
    assert_eq!(owed["instalments"][0]["paid"], false);
}

#[tokio::test]
async fn a_payment_is_not_dated_before_a_start_moved_past_the_previous_one() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;
    let loan_id = create(&admin, id, &monthly("6")).await["id"]
        .as_i64()
        .unwrap();
    let (status, _) = mark(&admin, id, loan_id, 1, json!({"paid": true})).await;
    assert_eq!(status, 200);

    // The start moved a month later, past the payment of 2026-01-15.
    let mut later = monthly("6");
    later["startOn"] = json!("2026-02-15");
    let edited = admin
        .put(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .json(&later)
        .send()
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text());

    // Today (2026-01-15) is before the new start: no payment can be dated then.
    let (status, body) = mark(&admin, id, loan_id, 2, json!({"paid": true})).await;
    assert_eq!(status, 400, "{body}");
}

#[tokio::test]
async fn an_edit_never_drops_a_bonus_still_owed() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;
    let mut terms = monthly("0");
    terms["bonusEur"] = json!(20);
    let loan_id = create(&admin, id, &terms).await["id"].as_i64().unwrap();
    let (status, _) = mark(&admin, id, loan_id, 1, json!({"paid": true})).await;
    assert_eq!(status, 200);

    // The amount invested corrected down to the 100 the paid instalment repaid: the instalments
    // left stay, at no capital, and the last one still pays the bonus.
    let mut corrected = terms.clone();
    corrected["investedEur"] = json!(100);
    let edited = admin
        .put(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .json(&corrected)
        .send()
        .await;
    assert_eq!(edited.status, 200, "{}", edited.text());
    let edited = edited.json();
    assert_eq!(edited["repaid"], false, "{edited}");
    let lines = edited["instalments"].as_array().unwrap();
    assert_eq!(lines.len(), 12);
    amount(&lines[11]["bonusEur"], 20.0);
    amount(&lines[11]["capitalEur"], 0.0);

    // Past maturity every instalment is paid: a bonus raised has nowhere to go and is refused,
    // the loan left as it was.
    app.clock.advance(Duration::from_secs(400 * 86_400));
    let admin = app.login_admin().await;
    let mut raised = corrected.clone();
    raised["bonusEur"] = json!(25);
    let refused = admin
        .put(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .json(&raised)
        .send()
        .await;
    assert_eq!(refused.status, 400, "{}", refused.text());
    let read: Value = admin
        .get(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .send()
        .await
        .json();
    amount(&read["instalments"][11]["bonusEur"], 20.0);
}

#[tokio::test]
async fn an_instalment_is_paid_on_its_due_date_without_being_marked() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;
    let loan_id = create(&admin, id, &monthly("6")).await["id"]
        .as_i64()
        .unwrap();

    // 2026-03-16: the instalments of 02-15 and 03-15 fell due; the platform paid them.
    app.clock.advance(Duration::from_secs(60 * 86_400));
    let admin = app.login_admin().await;
    let read: Value = admin
        .get(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .send()
        .await
        .json();
    let lines = read["instalments"].as_array().unwrap();
    assert_eq!(lines[0]["paid"], true);
    assert_eq!(lines[0]["paidOn"], "2026-02-15");
    assert_eq!(lines[1]["paidOn"], "2026-03-15");
    assert_eq!(lines[2]["paid"], false);
    assert_eq!(read["late"], false);
    assert_eq!(read["nextDueOn"], "2026-04-15");
    amount(&read["capitalRepaidEur"], 195.05);
    // Interest accrues again from the last one paid: a day at 6 % on what is owed.
    assert!(read["accruedInterestEur"].as_f64().unwrap() < 0.2, "{read}");
    // Paid by the platform on its due date: not one to undo.
    let (status, _) = mark(&admin, id, loan_id, 2, json!({"paid": false})).await;
    assert_eq!(status, 400);

    // The account's monthly repayments count them.
    let months: Value = admin
        .get(&format!("/api/accounts/{id}/loans/repayments"))
        .send()
        .await
        .json();
    assert_eq!(months.as_array().map(Vec::len), Some(2), "{months}");
}

#[tokio::test]
async fn a_loan_paying_its_interest_monthly_repays_its_capital_at_maturity() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;
    let mut terms = bullet();
    terms["repayment"] = json!("MONTHLY_INTEREST");
    let loan = create(&admin, id, &terms).await;

    let lines = loan["instalments"].as_array().unwrap();
    assert_eq!(lines.len(), 12, "{loan}");
    // 1000 × 10 % ÷ 12 each month, no capital until the last one.
    amount(&lines[0]["interestEur"], 8.33);
    amount(&lines[0]["capitalEur"], 0.0);
    amount(&lines[11]["capitalEur"], 1000.0);
    amount(&lines[11]["amountEur"], 1028.33);
    assert_eq!(lines[11]["dueOn"], "2027-01-15");
}

#[tokio::test]
async fn a_loan_whose_instalments_are_all_paid_is_finished() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;
    let mut short = bullet();
    short["maturityOn"] = json!("2026-03-15");
    let loan = create(&admin, id, &short).await;
    let loan_id = loan["id"].as_i64().unwrap();
    app.clock.advance(Duration::from_secs(90 * 86_400));
    let admin = app.login_admin().await;

    // Past its maturity: paid on its due date, the loan finished, nothing to mark.
    let done: Value = admin
        .get(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .send()
        .await
        .json();
    assert_eq!(done["state"], "FINISHED", "{done}");
    assert_eq!(done["repaid"], true);
    amount(&done["remainingEur"], 0.0);
    assert!(done.get("accruedInterestEur").is_none(), "{done}");
    assert!(done.get("realizedEur").is_some(), "{done}");
}

#[tokio::test]
async fn an_instalment_paid_ahead_of_its_due_date_is_paid_today() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;
    let loan = create(&admin, id, &bullet()).await;
    let loan_id = loan["id"].as_i64().unwrap();

    // Due 2027-01-15, repaid early: dated the server's today, never the future due date.
    let (status, done) = mark(&admin, id, loan_id, 1, json!({"paid": true})).await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(done["instalments"][0]["paidOn"], "2026-01-15");
    assert_eq!(done["state"], "FINISHED");
}

#[tokio::test]
async fn a_deleted_loan_is_gone_with_its_schedule() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;
    let loan_id = create(&admin, id, &bullet()).await["id"].as_i64().unwrap();

    let deleted = admin
        .delete(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .send()
        .await;
    assert_eq!(deleted.status, 204, "{}", deleted.text());
    let read = admin
        .get(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .send()
        .await;
    assert_eq!(read.status, 404);
    let left: i64 = picsou::db::query_scalar("SELECT COUNT(*) FROM crowdfunding_instalment")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_connector_account_or_another_type_refuses_manual_loans() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member = admin_member(&app).await;

    let savings = account(&app, member, "Livret", "SAVINGS", "100").await;
    let imported = account(&app, member, "Plateforme importée", "CROWDFUNDING", "100").await;
    exec(
        &app,
        &format!(
            "UPDATE account SET is_manual = false, provider = 'La Première Brique' WHERE id = {imported}"
        ),
    )
    .await;
    // A manual account that already holds a connector's loan.
    let mixed = account(&app, member, "Mélange", "CROWDFUNDING", "100").await;
    exec(
        &app,
        &format!(
            "INSERT INTO crowdfunding_loan (account_id, provider, product, project_key, name, \
             invested_eur, capital_repaid_eur, repaid, late, last_synced_at) \
             VALUES ({mixed}, 'PREMIERE_BRIQUE', 'OPERATION', 'projet', 'Projet', 100, 0, false, false, now())"
        ),
    )
    .await;

    for id in [savings, imported, mixed] {
        let refused = admin
            .post(&format!("/api/accounts/{id}/loans"))
            .json(&bullet())
            .send()
            .await;
        assert_eq!(refused.status, 400, "{id}: {}", refused.text());
        assert!(refused.json()["detail"].is_string());
    }
    // The connector's loan cannot be edited, marked or deleted by hand either.
    let lpb: i64 =
        picsou::db::query_scalar("SELECT id FROM crowdfunding_loan WHERE account_id = $1")
            .bind(mixed)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let edit = admin
        .put(&format!("/api/accounts/{mixed}/loans/{lpb}"))
        .json(&bullet())
        .send()
        .await;
    assert_eq!(edit.status, 400);
}

#[tokio::test]
async fn another_member_can_neither_record_nor_change_nor_delete_the_loans() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;
    let loan_id = create(&admin, id, &bullet()).await["id"].as_i64().unwrap();
    let (_, _) = app.create_member("other-member", "password-1234").await;
    let other = app.login("other-member", "password-1234").await;

    let attempts = [
        other
            .post(&format!("/api/accounts/{id}/loans"))
            .json(&bullet()),
        other
            .put(&format!("/api/accounts/{id}/loans/{loan_id}"))
            .json(&monthly("9")),
        other.delete(&format!("/api/accounts/{id}/loans/{loan_id}")),
        other
            .put(&format!("/api/accounts/{id}/loans/{loan_id}/instalments/1"))
            .json(&json!({"paid": true})),
    ];
    for attempt in attempts {
        assert_eq!(attempt.send().await.status, 404);
    }
    // Nothing changed.
    let read: Value = admin
        .get(&format!("/api/accounts/{id}/loans/{loan_id}"))
        .send()
        .await
        .json();
    assert_eq!(read["name"], "Projet Alpha");
    assert_eq!(read["instalments"][0]["paid"], false);
}

#[tokio::test]
async fn an_incomplete_or_inconsistent_loan_is_refused_field_by_field() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let id = crowdfunding_account(&admin).await;

    let empty = admin
        .post(&format!("/api/accounts/{id}/loans"))
        .json(&json!({}))
        .send()
        .await;
    assert_eq!(empty.status, 422, "{}", empty.text());
    let errors = &empty.json()["errors"];
    for field in [
        "name",
        "investedEur",
        "ratePercent",
        "startOn",
        "maturityOn",
        "repayment",
    ] {
        assert!(errors[field].is_string(), "{field}: {errors}");
    }

    let mut reversed = bullet();
    reversed["maturityOn"] = json!("2026-01-01");
    let refused = admin
        .post(&format!("/api/accounts/{id}/loans"))
        .json(&reversed)
        .send()
        .await;
    assert_eq!(refused.status, 422, "{}", refused.text());
    assert!(refused.json()["errors"]["maturityOn"].is_string());
}
