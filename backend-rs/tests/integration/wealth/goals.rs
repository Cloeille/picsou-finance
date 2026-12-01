//! Goal endpoints: progress, member scoping, monthly entries, history start, overrides.

use picsou::ledger::accounts::NewAccount;
use picsou::ledger::model::AccountType;
use picsou::testing::{Client, TestApp};
use serde_json::{Value, json};

use super::support::{account, d};

pub struct Fixture {
    pub app: TestApp,
    pub admin: Client,
    pub member: i64,
}

impl Fixture {
    pub async fn new() -> Self {
        let app = TestApp::with_admin().await;
        let admin = app.login_admin().await;
        let member: i64 =
            picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = 'admin'")
                .fetch_one(&app.state.db)
                .await
                .unwrap();
        Self { app, admin, member }
    }

    pub async fn account(&self, member: i64, kind: AccountType, balance: &str) -> i64 {
        let mut draft = NewAccount::new(member, "Livret", kind);
        draft.is_manual = true;
        draft.current_balance = d(balance);
        account(&self.app, draft).await.id
    }

    async fn goal(&self, body: Value) -> picsou::testing::Response {
        self.admin.post("/api/goals").json(&body).send().await
    }
}

fn target(accounts: &[i64], amount: u32, deadline: &str) -> Value {
    json!({"name": "Apport", "type": "SAVINGS_TARGET", "targetAmount": amount, "deadline": deadline, "accountIds": accounts})
}

#[tokio::test]
async fn a_savings_target_reports_its_progress() {
    let f = Fixture::new().await;
    let livret = f.account(f.member, AccountType::Lep, "5000").await;
    let response = f.goal(target(&[livret], 20000, "2026-07-15")).await;
    assert_eq!(response.status, 201, "{}", response.text());
    let body = response.json();
    assert_eq!(d(&body["currentTotal"].to_string()), d("5000"));
    assert_eq!(body["percentComplete"].to_string(), "25.0000");
    assert_eq!(body["monthsLeft"], 6);
    assert_eq!(body["monthlyNeeded"].to_string(), "2500.00");
    assert_eq!(body["accounts"][0]["id"], livret);
    assert_eq!(body["isOnTrack"], true);
}

#[tokio::test]
async fn goals_are_member_scoped_and_refuse_foreign_accounts() {
    let f = Fixture::new().await;
    let (_, other) = f.app.create_member("other", "password-1234").await;
    let foreign = f.account(other, AccountType::Savings, "100").await;
    let response = f.goal(target(&[foreign], 1000, "2027-01-31")).await;
    assert_eq!(response.status, 400);
    assert_eq!(
        response.json()["detail"],
        "One or more account IDs not found"
    );

    let mine = f.account(f.member, AccountType::Savings, "100").await;
    let id = f.goal(target(&[mine], 1000, "2027-01-31")).await.json()["id"]
        .as_i64()
        .unwrap();
    let other_client = f.app.login("other", "password-1234").await;
    let response = other_client.get(&format!("/api/goals/{id}")).send().await;
    assert_eq!(response.status, 404);
    assert_eq!(response.json()["detail"], "Goal not found");
    let response = other_client
        .delete(&format!("/api/goals/{id}/months/2026-02"))
        .send()
        .await;
    assert_eq!(response.status, 404);
}

#[tokio::test]
async fn the_request_is_validated() {
    let f = Fixture::new().await;
    let response = f
        .goal(json!({"type": "SAVINGS_TARGET", "accountIds": []}))
        .await;
    assert_eq!(response.status, 422, "{}", response.text());
    assert!(response.json()["errors"]["name"].is_string());
}

#[tokio::test]
async fn extending_the_history_moves_its_start_back_a_year_then_a_month() {
    let f = Fixture::new().await;
    let livret = f.account(f.member, AccountType::Savings, "100").await;
    let id = f.goal(target(&[livret], 1000, "2027-01-31")).await.json()["id"]
        .as_i64()
        .unwrap();
    let body = f
        .admin
        .post(&format!("/api/goals/{id}/history/extend"))
        .send()
        .await
        .json();
    assert_eq!(body["historyStartMonth"], "2025-01");
    let body = f
        .admin
        .post(&format!("/api/goals/{id}/history/extend/month"))
        .send()
        .await
        .json();
    assert_eq!(body["historyStartMonth"], "2024-12");
    let months = f
        .admin
        .get(&format!("/api/goals/{id}/months"))
        .send()
        .await
        .json();
    assert_eq!(months[0]["yearMonth"], "2024-12");
}

#[tokio::test]
async fn an_objective_override_changes_the_objective_not_the_amount_saved() {
    let f = Fixture::new().await;
    let id = f
        .goal(target(
            &[f.account(f.member, AccountType::Savings, "0").await],
            1000,
            "2027-01-31",
        ))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    let response = f
        .admin
        .put(&format!("/api/goals/{id}/months/2026-01"))
        .json(&json!({"amount": 200}))
        .send()
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    // The write answers Java's shape: the objective before overrides, the amount as effective.
    let entry = response.json();
    assert_eq!(d(&entry["override"].to_string()), d("200"));
    assert_eq!(entry["objective"].to_string(), "83.33");
    assert_eq!(d(&entry["effective"].to_string()), d("200"));

    let months = f
        .admin
        .get(&format!("/api/goals/{id}/months"))
        .send()
        .await
        .json();
    let january = months
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["yearMonth"] == "2026-01")
        .unwrap()
        .clone();
    assert_eq!(d(&january["objective"].to_string()), d("200"));
    assert!(january.get("effective").is_none());

    let response = f
        .admin
        .delete(&format!("/api/goals/{id}/months/2026-01"))
        .send()
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    assert!(response.json().get("override").is_none());
}

#[tokio::test]
async fn goal_creation_embeds_wired_account_response() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member: i64 =
        picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = 'admin'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let mut draft = NewAccount::new(member, "Livret", AccountType::Savings);
    draft.is_manual = true;
    draft.current_balance = d("250");
    let livret = account(&app, draft).await.id;
    let response = admin
        .post("/api/goals")
        .json(&target(&[livret], 1000, "2027-01-31"))
        .send()
        .await;
    assert_eq!(response.status, 201, "{}", response.text());
    let body = response.json();
    assert_eq!(body["accounts"][0]["id"], livret);
    assert_eq!(body["accounts"][0]["type"], "SAVINGS");
    assert_eq!(
        d(&body["accounts"][0]["currentBalanceEur"].to_string()),
        d("250")
    );
}

#[tokio::test]
async fn recurring_goal_allocations_summing_past_decimal_max_return_validation_error() {
    let f = Fixture::new().await;
    let pea = f.account(f.member, AccountType::Pea, "0").await;
    let body: Value = serde_json::from_str(&format!(
        r#"{{"name": "DCA", "type": "RECURRING_INVESTMENT", "monthlyAmount": 500, "accountIds": [{pea}], "allocations": [{{"ticker": "AAA", "monthlyAmount": 79228162514264337593543950335}}, {{"ticker": "BBB", "monthlyAmount": 1}}]}}"#
    ))
    .unwrap();
    let response = f.goal(body).await;
    assert_eq!(response.status, 422, "{}", response.text());
    assert_eq!(
        response.json()["errors"],
        json!({"allocationWithinMonthlyAmount": "the split cannot exceed the monthly amount"})
    );
}

#[tokio::test]
async fn a_co_owned_account_counts_only_the_member_share_of_its_monthly_progress() {
    let f = Fixture::new().await;
    let (_, partner) = f.app.create_member("partner", "partner-password-1").await;
    let home = f.account(f.member, AccountType::RealEstate, "102000").await;
    // A 50/50 property whose snapshots hold the whole account's value (ownership ADR).
    f.app
        .state
        .db
        .execute_batch(&format!(
            "INSERT INTO account_ownership (account_id, member_id, share_percent, created_at, updated_at) \
             VALUES ({home}, {owner}, 50, now(), now()), ({home}, {partner}, 50, now(), now()); \
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
             VALUES ({home}, '2025-12-31', 100000, 100000, now(), 'DERIVED'), \
                    ({home}, '2026-01-10', 102000, 100000, now(), 'DERIVED')",
            owner = f.member,
        ))
        .await
        .unwrap();
    let id = f.goal(target(&[home], 200000, "2027-01-31")).await.json()["id"]
        .as_i64()
        .unwrap();

    let months = f
        .admin
        .get(&format!("/api/goals/{id}/months"))
        .send()
        .await
        .json();
    let january = months
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["yearMonth"] == "2026-01")
        .unwrap()
        .clone();
    // The account gained 2000 in January; the member owns half of it.
    assert_eq!(d(&january["effective"].to_string()), d("1000"));
}

#[tokio::test]
async fn monthly_progress_reads_the_last_snapshot_of_each_month_and_counts_a_loan_paid_down() {
    let f = Fixture::new().await;
    let livret = f.account(f.member, AccountType::Savings, "0").await;
    let loan = f.account(f.member, AccountType::Loan, "0").await;
    // Several snapshots in a month: the last one on or before the month's end counts. A month
    // without a snapshot carries the previous balance. The loan going down is progress.
    f.app
        .state
        .db
        .execute_batch(&format!(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) VALUES \
             ({livret}, '2025-09-30', 1000, 1000, now(), 'DERIVED'), \
             ({livret}, '2025-10-05', 1100, 1000, now(), 'DERIVED'), \
             ({livret}, '2025-10-31', 1300, 1000, now(), 'DERIVED'), \
             ({livret}, '2025-12-15', 1500, 1000, now(), 'DERIVED'), \
             ({loan}, '2025-09-30', 9000, 9000, now(), 'DERIVED'), \
             ({loan}, '2025-10-31', 8800, 8800, now(), 'DERIVED'), \
             ({loan}, '2025-11-30', 8600, 8600, now(), 'DERIVED')"
        ))
        .await
        .unwrap();
    let id = f
        .goal(target(&[livret, loan], 20000, "2027-01-31"))
        .await
        .json()["id"]
        .as_i64()
        .unwrap();
    f.admin
        .post(&format!("/api/goals/{id}/history/extend"))
        .send()
        .await;
    let months = f
        .admin
        .get(&format!("/api/goals/{id}/months"))
        .send()
        .await
        .json();
    let actual = |ym: &str| {
        months
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["yearMonth"] == ym)
            .map(|m| m["actual"].clone())
            .unwrap()
    };
    // October: livret 1000 -> 1300, loan 9000 -> 8800 (+200).
    assert_eq!(d(&actual("2025-10").to_string()), d("500"));
    // November: livret unchanged (1300 -> 1300), loan 8800 -> 8600.
    assert_eq!(d(&actual("2025-11").to_string()), d("200"));
    // December: livret 1300 -> 1500, loan unchanged.
    assert_eq!(d(&actual("2025-12").to_string()), d("200"));
    // September: no snapshot before it, so no month delta.
    assert_eq!(actual("2025-09"), Value::Null);
    // A month after the current one has no actual yet.
    assert_eq!(actual("2026-02"), Value::Null);
}
