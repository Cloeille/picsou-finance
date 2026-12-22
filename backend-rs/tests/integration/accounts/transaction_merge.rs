//! Manual duplicate merge over HTTP: synced rows of one account only, aliases and local choices
//! transferred to the kept row, atomic refusal of unrelated rows and member scoping.

use picsou::testing::TestApp;
use reqwest::StatusCode;
use serde_json::json;

use super::support::admin_member;

async fn synced_account(app: &TestApp, member_id: i64) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, external_account_id, currency, \
         current_balance, is_manual, color, created_at, updated_at) \
         VALUES ($1, 'CCP', 'CHECKING', 'La Banque Postale', 'lbp_1001', 'EUR', 0, false, \
         '#000000', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .expect("synced account")
}

async fn synced_row(
    app: &TestApp,
    account_id: i64,
    external_id: &str,
    description: &str,
    amount: &str,
) -> i64 {
    synced_row_on(
        app,
        account_id,
        external_id,
        description,
        amount,
        "2026-11-01",
    )
    .await
}

async fn synced_row_on(
    app: &TestApp,
    account_id: i64,
    external_id: &str,
    description: &str,
    amount: &str,
    date: &str,
) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, \
         external_id, is_manual) VALUES ($1, $2::date, $3, $4, 'EUR', $5, false) RETURNING id",
    )
    .bind(account_id)
    .bind(date)
    .bind(description)
    .bind(amount.parse::<rust_decimal::Decimal>().unwrap())
    .bind(external_id)
    .fetch_one(&app.state.db)
    .await
    .expect("synced transaction")
}

async fn alias(app: &TestApp, account_id: i64, transaction_id: i64, external_id: &str) {
    picsou::db::query(
        "INSERT INTO transaction_external_id_alias (account_id, transaction_id, external_id) \
         VALUES ($1, $2, $3)",
    )
    .bind(account_id)
    .bind(transaction_id)
    .bind(external_id)
    .execute(&app.state.db)
    .await
    .expect("alias");
}

#[tokio::test]
async fn merging_keeps_the_chosen_row_and_moves_its_duplicate_aliases_and_local_fields() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member_id = admin_member(&app).await;
    let account_id = synced_account(&app, member_id).await;
    let category_id: i64 = picsou::db::query_scalar(
        "INSERT INTO category (member_id, name, kind, color, sort_order) \
         VALUES ($1, 'Food', 'EXPENSE', '#6366f1', 0) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let keep_id = synced_row(&app, account_id, "lbp_new", "ETIQUETTE FINALE", "-10.00").await;
    let remove_id = synced_row(
        &app,
        account_id,
        "lbp_old",
        "ETIQUETTE TEMPORAIRE",
        "-10.00",
    )
    .await;
    picsou::db::query(
        "UPDATE \"transaction\" SET category_id = $1, category = 'Food', category_manual = true \
         WHERE id = $2",
    )
    .bind(category_id)
    .bind(remove_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    // The kept row only has an automatic category: the duplicate's manual choice must win.
    picsou::db::query("UPDATE \"transaction\" SET category = 'Auto' WHERE id = $1")
        .bind(keep_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    picsou::db::query(
        "UPDATE \"transaction\" SET counterparty = 'Marchand', \
         external_transaction_id = 'import-key' WHERE id = $1",
    )
    .bind(remove_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    alias(&app, account_id, keep_id, "lbp_new").await;
    alias(&app, account_id, remove_id, "lbp_old").await;
    alias(&app, account_id, remove_id, "lbp_older").await;
    let ai_log_id: i64 = picsou::db::query_scalar(
        "INSERT INTO ai_call_log (member_id, transaction_id, provider, status) \
         VALUES ($1, $2, 'test', 'OK') RETURNING id",
    )
    .bind(member_id)
    .bind(remove_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let counterparty_id: i64 = picsou::db::query_scalar(
        "INSERT INTO peer_counterparty (member_id, name) VALUES ($1, 'Alice') RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let terms_id: i64 = picsou::db::query_scalar(
        "INSERT INTO peer_loan_terms \
         (account_id, counterparty_id, principal, lent_at, lending_transaction_id) \
         VALUES ($1, $2, 10, '2026-11-01', $3) RETURNING id",
    )
    .bind(account_id)
    .bind(counterparty_id)
    .bind(remove_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    let response = admin
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_id, "removeId": remove_id}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let body = response.json();
    assert_eq!(body["id"], keep_id);
    assert_eq!(body["description"], "ETIQUETTE FINALE");
    assert_eq!(body["categoryId"], category_id);
    assert_eq!(body["categoryName"], "Food");
    assert_eq!(body["counterparty"], "Marchand");
    assert_eq!(body["peerLoanLink"]["kind"], "LENDING");
    assert_eq!(body["peerLoanLink"]["accountId"], account_id);

    let rows: Vec<(i64, String, Option<String>)> = picsou::db::query_as(
        "SELECT id, description, external_transaction_id FROM \"transaction\" \
         WHERE account_id = $1 ORDER BY id",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(
            keep_id,
            "ETIQUETTE FINALE".into(),
            Some("import-key".into())
        )]
    );
    let aliases: Vec<(String, i64, bool)> = picsou::db::query_as(
        "SELECT external_id, transaction_id, merge_confirmed FROM transaction_external_id_alias \
         WHERE account_id = $1 ORDER BY external_id",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        aliases,
        vec![
            ("lbp_new".into(), keep_id, true),
            ("lbp_old".into(), keep_id, true),
            ("lbp_older".into(), keep_id, true),
        ]
    );
    let ai_log_tx: i64 =
        picsou::db::query_scalar("SELECT transaction_id FROM ai_call_log WHERE id = $1")
            .bind(ai_log_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let terms_tx: Option<i64> = picsou::db::query_scalar(
        "SELECT lending_transaction_id FROM peer_loan_terms WHERE id = $1",
    )
    .bind(terms_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(ai_log_tx, keep_id);
    assert_eq!(terms_tx, Some(keep_id));

    // A concurrent or repeated merge of the same pair sees the row gone instead of answering 200.
    let replay = admin
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_id, "removeId": remove_id}))
        .send()
        .await;
    assert_eq!(replay.status, StatusCode::NOT_FOUND);

    // The account response advertises the explicit merge capability, independent of its
    // editable provider label.
    let account = admin
        .get(&format!("/api/accounts/{account_id}"))
        .send()
        .await
        .json();
    assert_eq!(account["canMergeDuplicates"], true);
}

#[tokio::test]
async fn merging_is_refused_for_non_lbp_accounts_manual_rows_and_self_merge() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member_id = admin_member(&app).await;
    let other_account: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, provider, external_account_id, currency, \
         current_balance, is_manual, color, created_at, updated_at) \
         VALUES ($1, 'Other', 'CHECKING', 'OtherBank', 'other_1', 'EUR', 0, false, \
         '#000000', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let other_keep = synced_row(&app, other_account, "other_new", "FINAL", "-10.00").await;
    let other_remove = synced_row(&app, other_account, "other_old", "TEMP", "-10.00").await;
    let response = admin
        .post(&format!("/api/accounts/{other_account}/transactions/merge"))
        .json(&json!({"keepId": other_keep, "removeId": other_remove}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    let other = admin
        .get(&format!("/api/accounts/{other_account}"))
        .send()
        .await
        .json();
    assert!(other.get("canMergeDuplicates").is_none());

    let account_id = synced_account(&app, member_id).await;
    let keep_id = synced_row(&app, account_id, "lbp_new", "FINAL", "-10.00").await;
    let remove_id = synced_row(&app, account_id, "lbp_old", "TEMP", "-10.00").await;
    let self_merge = admin
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_id, "removeId": keep_id}))
        .send()
        .await;
    assert_eq!(self_merge.status, StatusCode::BAD_REQUEST);

    picsou::db::query("UPDATE \"transaction\" SET is_manual = true WHERE id = $1")
        .bind(remove_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let manual = admin
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_id, "removeId": remove_id}))
        .send()
        .await;
    assert_eq!(manual.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn merging_refuses_rows_with_a_different_amount_and_leaves_both_untouched() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member_id = admin_member(&app).await;
    let account_id = synced_account(&app, member_id).await;
    let keep_id = synced_row(&app, account_id, "lbp_new", "FINAL", "-10.00").await;
    let remove_id = synced_row(&app, account_id, "lbp_old", "TEMP", "-11.00").await;

    let response = admin
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_id, "removeId": remove_id}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::BAD_REQUEST);
    let count: i64 =
        picsou::db::query_scalar("SELECT count(*) FROM \"transaction\" WHERE account_id = $1")
            .bind(account_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(count, 2);
}

async fn loan_account(app: &TestApp, member_id: i64, name: &str) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, \
         created_at, updated_at) \
         VALUES ($1, $2, 'PEER_LOAN', 'EUR', 0, false, '#000000', now(), now()) RETURNING id",
    )
    .bind(member_id)
    .bind(name)
    .fetch_one(&app.state.db)
    .await
    .expect("peer loan account")
}

async fn counterparty(app: &TestApp, member_id: i64) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO peer_counterparty (member_id, name) VALUES ($1, 'Alice') RETURNING id",
    )
    .bind(member_id)
    .fetch_one(&app.state.db)
    .await
    .expect("counterparty")
}

async fn link_lending(
    app: &TestApp,
    loan_account_id: i64,
    counterparty_id: i64,
    transaction_id: i64,
) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO peer_loan_terms \
         (account_id, counterparty_id, principal, lent_at, lending_transaction_id) \
         VALUES ($1, $2, 10, '2026-11-01', $3) RETURNING id",
    )
    .bind(loan_account_id)
    .bind(counterparty_id)
    .bind(transaction_id)
    .fetch_one(&app.state.db)
    .await
    .expect("terms")
}

async fn link_repayment(app: &TestApp, loan_account_id: i64, transaction_id: i64) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO peer_loan_repayment (account_id, paid_on, amount, cash_transaction_id) \
         VALUES ($1, '2026-11-01', 10, $2) RETURNING id",
    )
    .bind(loan_account_id)
    .bind(transaction_id)
    .fetch_one(&app.state.db)
    .await
    .expect("repayment")
}

#[tokio::test]
async fn merging_reports_a_repayment_link_and_refuses_conflicting_peer_loan_claims() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member_id = admin_member(&app).await;
    let account_id = synced_account(&app, member_id).await;
    let counterparty_id = counterparty(&app, member_id).await;
    let loan_a = loan_account(&app, member_id, "Loan A").await;
    let loan_b = loan_account(&app, member_id, "Loan B").await;
    let loan_c = loan_account(&app, member_id, "Loan C").await;
    let loan_d = loan_account(&app, member_id, "Loan D").await;

    let keep_id = synced_row(&app, account_id, "lbp_new", "FINAL", "-10.00").await;
    let remove_id = synced_row(&app, account_id, "lbp_old", "TEMP", "-10.00").await;
    let repayment_id = link_repayment(&app, loan_a, remove_id).await;
    let merged = admin
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_id, "removeId": remove_id}))
        .send()
        .await;
    assert_eq!(merged.status, StatusCode::OK, "{}", merged.text());
    let body = merged.json();
    assert_eq!(body["peerLoanLink"]["kind"], "REPAYMENT");
    assert_eq!(body["peerLoanLink"]["accountId"], loan_a);
    let moved: Option<i64> = picsou::db::query_scalar(
        "SELECT cash_transaction_id FROM peer_loan_repayment WHERE id = $1",
    )
    .bind(repayment_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(moved, Some(keep_id));

    // Two rows each already linked to a different loan claim cannot be folded together.
    let keep_both = synced_row(&app, account_id, "lbp_new2", "FINAL", "-11.00").await;
    let remove_both = synced_row(&app, account_id, "lbp_old2", "TEMP", "-11.00").await;
    link_lending(&app, loan_c, counterparty_id, keep_both).await;
    link_repayment(&app, loan_b, remove_both).await;
    let refused = admin
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_both, "removeId": remove_both}))
        .send()
        .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    let still_linked: Option<i64> = picsou::db::query_scalar(
        "SELECT lending_transaction_id FROM peer_loan_terms WHERE lending_transaction_id = $1",
    )
    .bind(keep_both)
    .fetch_optional(&app.state.db)
    .await
    .unwrap();
    assert!(still_linked.is_some());
    let rows: i64 =
        picsou::db::query_scalar("SELECT count(*) FROM \"transaction\" WHERE id IN ($1, $2)")
            .bind(keep_both)
            .bind(remove_both)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(rows, 2);

    // A row already claimed by two links is left untouched rather than repointing both.
    let keep_multi = synced_row(&app, account_id, "lbp_new3", "FINAL", "-12.00").await;
    let remove_multi = synced_row(&app, account_id, "lbp_old3", "TEMP", "-12.00").await;
    link_lending(&app, loan_d, counterparty_id, remove_multi).await;
    link_repayment(&app, loan_b, remove_multi).await;
    let refused = admin
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_multi, "removeId": remove_multi}))
        .send()
        .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn concurrent_merges_of_one_pair_book_once() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member_id = admin_member(&app).await;
    let account_id = synced_account(&app, member_id).await;
    let keep_id = synced_row(&app, account_id, "lbp_new", "FINAL", "-10.00").await;
    let remove_id = synced_row(&app, account_id, "lbp_old", "TEMP", "-10.00").await;
    let body = json!({"keepId": keep_id, "removeId": remove_id});
    let url = format!("/api/accounts/{account_id}/transactions/merge");
    let (first, second) = tokio::join!(
        admin.post(&url).json(&body).send(),
        admin.post(&url).json(&body).send(),
    );
    let mut statuses = [first.status.as_u16(), second.status.as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 404]);
    let count: i64 =
        picsou::db::query_scalar("SELECT count(*) FROM \"transaction\" WHERE account_id = $1")
            .bind(account_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn merging_and_linking_the_same_transaction_serialize_without_deadlock() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member_id = admin_member(&app).await;
    let account_id = synced_account(&app, member_id).await;
    let keep_id = synced_row_on(&app, account_id, "lbp_new", "FINAL", "-10.00", "2026-01-08").await;
    let remove_id =
        synced_row_on(&app, account_id, "lbp_old", "TEMP", "-10.00", "2026-01-08").await;
    let merge_body = json!({"keepId": keep_id, "removeId": remove_id});
    let loan_body = json!({"transactionId": keep_id, "beneficiary": "Alice"});
    let (merged, linked) = tokio::join!(
        admin
            .post(&format!("/api/accounts/{account_id}/transactions/merge"))
            .json(&merge_body)
            .send(),
        admin
            .post("/api/peer-loans/from-transaction")
            .json(&loan_body)
            .send(),
    );
    assert_eq!(merged.status, StatusCode::OK, "{}", merged.text());
    assert_eq!(linked.status, StatusCode::CREATED, "{}", linked.text());
    let linked_tx: Option<i64> = picsou::db::query_scalar(
        "SELECT lending_transaction_id FROM peer_loan_terms WHERE account_id = $1",
    )
    .bind(linked.json()["accountId"].as_i64().unwrap())
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(linked_tx, Some(keep_id));
}

#[tokio::test]
async fn saving_terms_concurrent_with_merge_keeps_the_kept_transaction_link() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member_id = admin_member(&app).await;
    let cash_account = synced_account(&app, member_id).await;
    let loan = loan_account(&app, member_id, "Alice").await;
    let counterparty_id = counterparty(&app, member_id).await;
    let keep_id = synced_row_on(
        &app,
        cash_account,
        "lbp_new",
        "FINAL",
        "-10.00",
        "2026-01-08",
    )
    .await;
    let remove_id = synced_row_on(
        &app,
        cash_account,
        "lbp_old",
        "TEMP",
        "-10.00",
        "2026-01-08",
    )
    .await;
    picsou::db::query(
        "INSERT INTO peer_loan_terms \
         (account_id, counterparty_id, principal, lent_at, linked_account_id, lending_transaction_id) \
         VALUES ($1, $2, 10, '2026-01-08', $3, $4)",
    )
    .bind(loan)
    .bind(counterparty_id)
    .bind(cash_account)
    .bind(remove_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    let save_body = json!({
        "principal": 10,
        "lentAt": "2026-01-08",
        "linkedAccountId": cash_account,
    });
    let merge_body = json!({"keepId": keep_id, "removeId": remove_id});
    let (saved, merged) = tokio::join!(
        admin
            .put(&format!("/api/accounts/{loan}/peer-loan"))
            .json(&save_body)
            .send(),
        admin
            .post(&format!("/api/accounts/{cash_account}/transactions/merge"))
            .json(&merge_body)
            .send(),
    );
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    assert_eq!(merged.status, StatusCode::OK, "{}", merged.text());
    let linked_tx: Option<i64> = picsou::db::query_scalar(
        "SELECT lending_transaction_id FROM peer_loan_terms WHERE account_id = $1",
    )
    .bind(loan)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(linked_tx, Some(keep_id));
}

#[tokio::test]
async fn another_member_cannot_merge_rows_of_the_owners_account() {
    let app = TestApp::with_admin().await;
    let _admin = app.login_admin().await;
    let member_id = admin_member(&app).await;
    let account_id = synced_account(&app, member_id).await;
    let keep_id = synced_row(&app, account_id, "lbp_new", "FINAL", "-10.00").await;
    let remove_id = synced_row(&app, account_id, "lbp_old", "TEMP", "-10.00").await;
    let (_, _) = app.create_member("dominique", "password-1234").await;
    let other = app.login("dominique", "password-1234").await;

    let response = other
        .post(&format!("/api/accounts/{account_id}/transactions/merge"))
        .json(&json!({"keepId": keep_id, "removeId": remove_id}))
        .send()
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    let count: i64 =
        picsou::db::query_scalar("SELECT count(*) FROM \"transaction\" WHERE account_id = $1")
            .bind(account_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(count, 2);
}
