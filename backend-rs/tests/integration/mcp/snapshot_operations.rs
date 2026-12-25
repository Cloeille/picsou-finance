//! The operations of a pushed snapshot (#1264): booked once, corrected in place when the source
//! sends them again with other figures, and never against what the member set by hand.

use std::time::Duration;

use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{AccountType, NewTransaction, Transaction};
use picsou::ledger::transactions;
use picsou::testing::{Client, TestApp, epoch};
use reqwest::StatusCode;
use serde_json::{Value, json};

use super::snapshot_hook::{d, envelope, points, push};

struct Fixture {
    app: TestApp,
    alice: Client,
    member_id: i64,
    key: String,
}

async fn fixture() -> Fixture {
    let app = TestApp::with_admin().await;
    let (user_id, member_id) = app.create_member("alice", "password-1234").await;
    let key = app
        .create_access_key(user_id, &["accounts:write", "transactions:write"])
        .await;
    let alice = app.login("alice", "password-1234").await;
    Fixture {
        app,
        alice,
        member_id,
        key,
    }
}

fn operation(id: &str, date: &str, amount: &str, kind: &str, description: &str) -> Value {
    json!({"externalId": id, "date": date, "description": description, "amount": amount, "type": kind})
}

/// A club wallet worth 320.50 with the operations given.
fn wallet(operations: Value) -> Value {
    envelope(json!([{
        "id": "wallet", "name": "My Club wallet", "type": "CHECKING", "currency": "EUR",
        "balance": "320.50", "transactions": operations,
    }]))
}

/// Pushes the wallet and answers its account id and what became of its operations.
async fn push_wallet(f: &Fixture, operations: Value) -> (i64, Value) {
    let (status, answer) = push(&f.app, &f.key, &wallet(operations)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let account = &answer["accounts"][0];
    (
        account["accountId"].as_i64().unwrap(),
        account["transactions"].clone(),
    )
}

async fn rows(app: &TestApp, account_id: i64) -> Vec<Transaction> {
    transactions::find_synced_by_account(&app.state.db, account_id, None)
        .await
        .unwrap()
}

/// The slug of the category a row carries.
async fn slug(app: &TestApp, row: &Transaction) -> Option<String> {
    let id = row.category_id?;
    picsou::db::query_scalar("SELECT slug FROM category WHERE id = $1")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

fn history() -> Value {
    json!([
        operation(
            "op-1",
            "2026-01-05",
            "5000.00",
            "TRANSFER",
            "Top-up by transfer"
        ),
        operation(
            "op-2",
            "2026-01-06",
            "-5000.00",
            "INVESTMENT",
            "Subscription Northwind Energy"
        ),
        operation(
            "op-3",
            "2026-01-10",
            "320.50",
            "INTEREST",
            "Distribution Acme Robotics"
        ),
        operation("op-4", "2026-01-10", "-55.30", "TAX", "Withholding"),
        operation("op-5", "2026-01-12", "-12.00", "FEE", "Account fee"),
        operation("op-6", "2026-01-13", "67.30", "OTHER", "Welcome bonus"),
    ])
}

#[tokio::test]
async fn operations_are_booked_once_and_each_type_counts_as_it_says() {
    let f = fixture().await;
    let (id, counts) = push_wallet(&f, history()).await;
    assert_eq!(
        counts,
        json!({"created": 6, "updated": 0, "unchanged": 0, "skippedLinked": 0})
    );
    let stored = rows(&f.app, id).await;
    let mut seen = Vec::new();
    for row in &stored {
        seen.push((
            row.external_id.clone().unwrap(),
            row.tx_type.map(|t| t.as_str()),
            row.budget_neutral,
            slug(&f.app, row).await,
        ));
    }
    let transfer = Some("virement-interne".to_owned());
    let income = Some("revenus-capital".to_owned());
    assert_eq!(
        seen,
        [
            ("op-1".to_owned(), None, false, transfer.clone()),
            // Cash to a position of the same source: out of the budget, never paired.
            ("op-2".to_owned(), None, true, transfer),
            ("op-3".to_owned(), Some("INTEREST"), false, income),
            (
                "op-4".to_owned(),
                Some("FEE"),
                false,
                Some("impots".to_owned())
            ),
            ("op-5".to_owned(), Some("FEE"), false, None),
            ("op-6".to_owned(), None, false, None),
        ]
    );
    assert!(stored.iter().all(|row| !row.is_manual));

    // Sent again, nothing moves; the day's point is the pushed balance, and no past day is
    // drawn from the operations.
    let (_, counts) = push_wallet(&f, history()).await;
    assert_eq!(
        counts,
        json!({"created": 0, "updated": 0, "unchanged": 6, "skippedLinked": 0})
    );
    assert_eq!(rows(&f.app, id).await, stored);
    assert_eq!(points(&f.app, id).await, [(d("320.5"), d("320.5"))]);
}

#[tokio::test]
async fn an_operation_sent_again_with_other_figures_is_corrected_in_place() {
    let f = fixture().await;
    let first = json!([
        operation("op-1", "2026-01-12", "-40.00", "OTHER", "Club dinner"),
        operation("op-2", "2026-01-13", "-12.00", "FEE", "Account fee"),
    ]);
    let (id, _) = push_wallet(&f, first).await;
    let before = rows(&f.app, id).await;
    // The member files the dinner by hand.
    let created = f
        .alice
        .post("/api/categories")
        .json(&json!({"name": "Outings", "kind": "EXPENSE"}))
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let chosen = created.json()["id"].as_i64().unwrap();
    picsou::db::query(
        "UPDATE \"transaction\" SET category_id = $2, category_manual = true WHERE id = $1",
    )
    .bind(before[0].id)
    .bind(chosen)
    .execute(&f.app.state.db)
    .await
    .unwrap();

    let corrected = json!([
        operation(
            "op-1",
            "2026-01-14",
            "-45.00",
            "FEE",
            "Club dinner (corrected)"
        ),
        operation("op-2", "2026-01-13", "-12.00", "TAX", "Account fee"),
    ]);
    let (_, counts) = push_wallet(&f, corrected).await;
    assert_eq!(
        counts,
        json!({"created": 0, "updated": 2, "unchanged": 0, "skippedLinked": 0})
    );
    let after = rows(&f.app, id).await;
    assert_eq!(after.len(), 2, "corrected, never booked twice");
    let dinner = &after[0];
    assert_eq!(dinner.id, before[0].id);
    assert_eq!(
        (
            dinner.date.to_string().as_str(),
            dinner.amount,
            dinner.description.as_str()
        ),
        ("2026-01-14", d("-45"), "Club dinner (corrected)")
    );
    // The category the member chose follows nothing, not even a new type.
    assert_eq!(
        (dinner.category_id, dinner.category_manual),
        (Some(chosen), true)
    );
    // An automatic one follows the type.
    assert_eq!(slug(&f.app, &after[1]).await.as_deref(), Some("impots"));
}

/// The member files an operation by hand while a snapshot that has already read it is correcting
/// the account: the correction is written, and the category stays the member's.
#[tokio::test]
async fn a_category_filed_by_hand_while_a_snapshot_corrects_the_row_is_kept() {
    let f = fixture().await;
    let first = json!([
        operation("op-1", "2026-01-12", "-40.00", "OTHER", "Club dinner"),
        operation("op-2", "2026-01-13", "-12.00", "OTHER", "Club shop"),
    ]);
    let (id, _) = push_wallet(&f, first).await;
    let created = f
        .alice
        .post("/api/categories")
        .json(&json!({"name": "Gifts", "kind": "EXPENSE"}))
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let gifts = created.json()["id"].as_i64().unwrap();
    let stored = rows(&f.app, id).await;
    let row_of = |external_id: &str| {
        let found = stored
            .iter()
            .find(|row| row.external_id.as_deref() == Some(external_id));
        found.unwrap().id
    };
    let (dinner, shop) = (row_of("op-1"), row_of("op-2"));

    // The snapshot has read both rows when it waits for the first one.
    let mut busy = f.app.state.db.begin().await.unwrap();
    picsou::db::query("UPDATE \"transaction\" SET description = description WHERE id = $1")
        .bind(dinner)
        .execute(&mut busy)
        .await
        .unwrap();
    let corrected = wallet(json!([
        operation("op-1", "2026-01-12", "-45.00", "OTHER", "Club dinner"),
        operation("op-2", "2026-01-13", "-15.00", "OTHER", "Club shop"),
    ]));
    let path = format!("/api/transactions/{shop}/category");
    let sqlite = f.app.state.db.is_sqlite();
    let filed = tokio::sync::Notify::new();
    let ((status, answer), by_hand, ()) = tokio::join!(
        push(&f.app, &f.key, &corrected),
        async {
            f.app.wait_for_blocked(1).await;
            let response = f
                .alice
                .put(&path)
                .json(&json!({"categoryId": gifts}))
                .send()
                .await;
            filed.notify_one();
            response
        },
        async {
            if sqlite {
                // One writer: the member's request waits for this one too.
                tokio::time::sleep(Duration::from_millis(300)).await;
            } else {
                filed.notified().await;
            }
            busy.commit().await.unwrap();
        },
    );
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(by_hand.status, 204, "{}", by_hand.text());

    let after = rows(&f.app, id).await;
    let shop = after.iter().find(|row| row.id == shop).unwrap();
    assert_eq!(shop.amount, d("-15"), "the source's correction");
    assert_eq!(
        (shop.category_id, shop.category_manual),
        (Some(gifts), true),
        "the member's choice"
    );
}

#[tokio::test]
async fn an_operation_a_peer_loan_is_built_on_keeps_its_figures() {
    let f = fixture().await;
    let first = json!([
        operation(
            "op-1",
            "2026-01-12",
            "200.00",
            "OTHER",
            "Repayment from a friend"
        ),
        operation("op-2", "2026-01-13", "-12.00", "FEE", "Account fee"),
    ]);
    let (id, _) = push_wallet(&f, first).await;
    let before = rows(&f.app, id).await;
    let loan = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Loan to a friend", AccountType::PeerLoan),
        epoch(),
    )
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO peer_loan_repayment (account_id, paid_on, amount, kind, cash_transaction_id) \
         VALUES ($1, '2026-01-12', 200, 'PRINCIPAL', $2)",
    )
    .bind(loan.id)
    .bind(before[0].id)
    .execute(&f.app.state.db)
    .await
    .unwrap();

    let changed = json!([
        operation(
            "op-1",
            "2026-01-12",
            "180.00",
            "OTHER",
            "Repayment from a friend"
        ),
        operation("op-2", "2026-01-13", "-15.00", "FEE", "Account fee"),
    ]);
    let (_, counts) = push_wallet(&f, changed).await;
    // The linked one is said, not changed; the other one is corrected all the same.
    assert_eq!(
        counts,
        json!({"created": 0, "updated": 1, "unchanged": 0, "skippedLinked": 1})
    );
    let after = rows(&f.app, id).await;
    assert_eq!(after[0], before[0]);
    assert_eq!(after[1].amount, d("-15"));
}

/// The member links an operation to a peer loan while a snapshot corrects it: the snapshot waits,
/// then leaves the operation as the repayment read it.
#[tokio::test]
async fn an_operation_linked_to_a_peer_loan_while_a_snapshot_arrives_keeps_its_figures() {
    let f = fixture().await;
    let sent = |amount: &str| json!([operation("op-1", "2026-01-12", amount, "OTHER", "Friend")]);
    let (id, _) = push_wallet(&f, sent("200.00")).await;
    let row = rows(&f.app, id).await.remove(0);
    let loan = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Loan to a friend", AccountType::PeerLoan),
        epoch(),
    )
    .await
    .unwrap();

    let mut linking = f.app.state.db.begin().await.unwrap();
    picsou::db::query(
        "INSERT INTO peer_loan_repayment (account_id, paid_on, amount, kind, cash_transaction_id) \
         VALUES ($1, '2026-01-12', 200, 'PRINCIPAL', $2)",
    )
    .bind(loan.id)
    .bind(row.id)
    .execute(&mut linking)
    .await
    .unwrap();
    picsou::db::query("UPDATE \"transaction\" SET category_manual = true WHERE id = $1")
        .bind(row.id)
        .execute(&mut linking)
        .await
        .unwrap();
    let ((_, counts), ()) = tokio::join!(push_wallet(&f, sent("180.00")), async {
        f.app.wait_for_blocked(1).await;
        linking.commit().await.unwrap();
    });
    assert_eq!(
        counts,
        json!({"created": 0, "updated": 0, "unchanged": 0, "skippedLinked": 1})
    );
    assert_eq!(rows(&f.app, id).await[0].amount, d("200"));
}

/// A repayment that has only inserted its link may still wait for the member the snapshot holds: the
/// snapshot does not wait for it in turn. PostgreSQL only, SQLite has one writer.
#[tokio::test]
async fn a_repayment_that_has_not_written_the_operation_does_not_hold_the_snapshot() {
    let f = fixture().await;
    if f.app.state.db.is_sqlite() {
        return;
    }
    let sent = |amount: &str| json!([operation("op-1", "2026-01-12", amount, "OTHER", "Friend")]);
    let (id, _) = push_wallet(&f, sent("200.00")).await;
    let row = rows(&f.app, id).await.remove(0);
    let loan = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Loan to a friend", AccountType::PeerLoan),
        epoch(),
    )
    .await
    .unwrap();
    let mut linking = f.app.state.db.begin().await.unwrap();
    picsou::db::query(
        "INSERT INTO peer_loan_repayment (account_id, paid_on, amount, kind, cash_transaction_id) \
         VALUES ($1, '2026-01-12', 200, 'PRINCIPAL', $2)",
    )
    .bind(loan.id)
    .bind(row.id)
    .execute(&mut linking)
    .await
    .unwrap();
    let pushed = push_wallet(&f, sent("180.00"));
    let (_, counts) = tokio::time::timeout(Duration::from_secs(10), pushed)
        .await
        .expect("the snapshot does not wait for the repayment");
    assert_eq!(counts["updated"], 1, "{counts}");
    linking.rollback().await.unwrap();
}

/// A transfer from the member's bank to the club, whose bank side `edit` changes while a snapshot
/// corrects the other: the bank's row afterwards, and its category.
async fn leg_edited_while_freed(edit: &str) -> (Transaction, Option<String>) {
    let f = fixture().await;
    let bank = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Courant", AccountType::Checking),
        epoch(),
    )
    .await
    .unwrap();
    let day = "2026-01-05".parse().unwrap();
    let debit = NewTransaction::new(bank.id, day, "VIR MY CLUB", d("-5000"));
    transactions::insert(&f.app.state.db, &debit, epoch())
        .await
        .unwrap();
    let top_up = |amount: &str| json!([operation("op-1", "2026-01-05", amount, "OTHER", "Top-up")]);
    push_wallet(&f, top_up("5000.00")).await;
    let leg = rows(&f.app, bank.id).await.remove(0);
    let paired = slug(&f.app, &leg).await;
    assert_eq!(paired.as_deref(), Some("virement-interne"));

    let mut editing = f.app.state.db.begin().await.unwrap();
    picsou::db::query(&format!("UPDATE \"transaction\" SET {edit} WHERE id = $1"))
        .bind(leg.id)
        .execute(&mut editing)
        .await
        .unwrap();
    tokio::join!(push_wallet(&f, top_up("4000.00")), async {
        f.app.wait_for_blocked(1).await;
        editing.commit().await.unwrap();
    });
    let after = rows(&f.app, bank.id).await.remove(0);
    let category = slug(&f.app, &after).await;
    (after, category)
}

#[tokio::test]
async fn a_leg_edited_while_a_snapshot_frees_it_keeps_the_edit() {
    let (leg, category) = leg_edited_while_freed("description = 'Club top-up'").await;
    assert_eq!(leg.description, "Club top-up", "the member's edit");
    assert_eq!(category, None, "no counterpart any more");
}

/// Its bank corrected it meanwhile: it is not the leg that was read any more.
#[tokio::test]
async fn a_leg_that_changed_while_a_snapshot_frees_it_is_left_alone() {
    let (leg, category) = leg_edited_while_freed("amount = -4500").await;
    assert_eq!(leg.amount, d("-4500"));
    assert_eq!(category.as_deref(), Some("virement-interne"));
}

#[tokio::test]
async fn a_transfer_that_moves_frees_its_other_leg_and_pairs_again_when_it_matches() {
    let f = fixture().await;
    // The bank's side of the top-up, on another account of the member.
    let bank = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Courant", AccountType::Checking),
        epoch(),
    )
    .await
    .unwrap();
    let mut debit = NewTransaction::new(
        bank.id,
        "2026-01-05".parse().unwrap(),
        "VIR MY CLUB",
        d("-5000"),
    );
    debit.merchant_label = Some("Club pocket".to_owned());
    transactions::insert(&f.app.state.db, &debit, epoch())
        .await
        .unwrap();
    let other_leg = || async { slug(&f.app, &rows(&f.app, bank.id).await[0]).await };
    let top_up = |amount: &str| json!([operation("op-1", "2026-01-05", amount, "OTHER", "Top-up")]);

    let (id, _) = push_wallet(&f, top_up("5000.00")).await;
    let transfer = Some("virement-interne".to_owned());
    assert_eq!(other_leg().await, transfer, "paired after the import");
    assert_eq!(slug(&f.app, &rows(&f.app, id).await[0]).await, transfer);

    // The source corrects the amount: the bank's debit has no counterpart any more.
    push_wallet(&f, top_up("4000.00")).await;
    assert_eq!(other_leg().await, None);
    let named = rows(&f.app, bank.id).await[0].merchant_label.clone();
    assert_eq!(named.as_deref(), Some("Club pocket"), "only its category");
    assert_eq!(slug(&f.app, &rows(&f.app, id).await[0]).await, None);

    // Corrected back, both legs are a transfer again.
    push_wallet(&f, top_up("5000.00")).await;
    assert_eq!(other_leg().await, transfer);
    assert_eq!(slug(&f.app, &rows(&f.app, id).await[0]).await, transfer);
}

/// Both sides of a transfer come from the source, each with its own type: correcting one says
/// nothing of the other.
#[tokio::test]
async fn a_leg_its_source_calls_a_transfer_stays_one_when_the_other_moves() {
    let f = fixture().await;
    let pair = |out: &str| {
        let account = |id: &str, operation: Value| {
            json!({"id": id, "name": id, "type": "CHECKING", "currency": "EUR",
                "balance": "300.00", "transactions": [operation]})
        };
        let left = operation("op-1", "2026-01-05", out, "TRANSFER", "To the reserve");
        let came = operation(
            "op-2",
            "2026-01-05",
            "100.00",
            "TRANSFER",
            "From the wallet",
        );
        envelope(json!([account("wallet", left), account("reserve", came)]))
    };
    let (status, answer) = push(&f.app, &f.key, &pair("-100.00")).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let reserve = answer["accounts"][1]["accountId"].as_i64().unwrap();
    let (status, answer) = push(&f.app, &f.key, &pair("-90.00")).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let came = &rows(&f.app, reserve).await[0];
    assert_eq!(
        slug(&f.app, came).await.as_deref(),
        Some("virement-interne")
    );
}

/// Two other accounts exchange the same amount that day: neither leg is this operation's pair.
#[tokio::test]
async fn a_corrected_transfer_leaves_the_pair_of_two_other_accounts_alone() {
    let f = fixture().await;
    let sent = |out: &str| json!([operation("op-1", "2025-06-02", out, "TRANSFER", "Out")]);
    let (id, _) = push_wallet(&f, sent("-100.00")).await;
    let transfer = rows(&f.app, id).await[0].category_id;
    let mut banks = Vec::new();
    for (name, amount) in [("Courant", "-100"), ("Joint", "100")] {
        let bank = NewAccount::new(f.member_id, name, AccountType::Checking);
        let bank = accounts::insert(&f.app.state.db, &bank, epoch())
            .await
            .unwrap();
        let day = "2025-06-02".parse().unwrap();
        let mut leg = NewTransaction::new(bank.id, day, "VIR", d(amount));
        leg.category_id = transfer;
        transactions::insert(&f.app.state.db, &leg, epoch())
            .await
            .unwrap();
        banks.push(bank.id);
    }
    push_wallet(&f, sent("-90.00")).await;
    for bank in banks {
        assert_eq!(rows(&f.app, bank).await[0].category_id, transfer);
    }
}

/// Dates every stored row from an earlier import: past the last 90 days, the pairing that follows an
/// import takes only the rows it brought, and would hide what a correction did to the others.
async fn stored_long_ago(f: &Fixture) {
    picsou::db::query("UPDATE \"transaction\" SET created_at = $1")
        .bind(epoch() - chrono::Days::new(200))
        .execute(&f.app.state.db)
        .await
        .unwrap();
}

/// Two rows of the wallet match the bank's credit: correcting the one it was not paired with leaves it.
#[tokio::test]
async fn a_corrected_transfer_leaves_the_leg_of_another_row_of_its_account_alone() {
    let f = fixture().await;
    let bank = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Courant", AccountType::Checking),
        epoch(),
    )
    .await
    .unwrap();
    let day = "2025-06-02".parse().unwrap();
    let credit = NewTransaction::new(bank.id, day, "VIR MY CLUB", d("100"));
    transactions::insert(&f.app.state.db, &credit, epoch())
        .await
        .unwrap();
    let first = || operation("op-1", "2025-06-02", "-100.00", "OTHER", "Out");
    let second = |out: &str| operation("op-2", "2025-06-02", out, "TRANSFER", "Out again");
    let other_leg = || async { slug(&f.app, &rows(&f.app, bank.id).await[0]).await };

    push_wallet(&f, json!([first()])).await;
    let transfer = Some("virement-interne".to_owned());
    assert_eq!(other_leg().await, transfer, "paired after the import");
    push_wallet(&f, json!([first(), second("-100.00")])).await;
    stored_long_ago(&f).await;
    let (_, counts) = push_wallet(&f, json!([first(), second("-90.00")])).await;
    assert_eq!(counts["updated"], 1, "{counts}");
    assert_eq!(other_leg().await, transfer);

    // Too far from the credit to be its pair, the first row does not hold it: the second one was.
    let club = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Joint", AccountType::Checking),
        epoch(),
    )
    .await
    .unwrap();
    let day = "2025-09-07".parse().unwrap();
    let credit = NewTransaction::new(club.id, day, "VIR MY CLUB", d("70"));
    transactions::insert(&f.app.state.db, &credit, epoch())
        .await
        .unwrap();
    let far = || operation("op-3", "2025-09-02", "-70.00", "TRANSFER", "Out");
    let pair = |out: &str| operation("op-4", "2025-09-05", out, "OTHER", "Out again");
    let other_leg = || async { slug(&f.app, &rows(&f.app, club.id).await[0]).await };
    push_wallet(&f, json!([far(), pair("-70.00")])).await;
    assert_eq!(other_leg().await, transfer, "paired after the import");
    // Nor does a transfer out of the credit's own account.
    let filed = rows(&f.app, club.id).await[0].category_id;
    let leave = async |account_id: i64, date: &str, amount: &str| {
        let mut row = NewTransaction::new(account_id, date.parse().unwrap(), "VIR", d(amount));
        row.category_id = filed;
        transactions::insert(&f.app.state.db, &row, epoch())
            .await
            .unwrap();
    };
    leave(club.id, "2025-09-10", "-70").await;
    stored_long_ago(&f).await;
    push_wallet(&f, json!([far(), pair("-60.00")])).await;
    let category_of = async |amount: &str| {
        let kept = rows(&f.app, club.id).await;
        kept.iter()
            .find(|row| row.amount == d(amount))
            .unwrap()
            .category_id
    };
    assert_eq!(category_of("70").await, None);

    // A transfer near the credit, though far from the operation, may be its pair: nothing is changed.
    leave(club.id, "2025-08-07", "50").await;
    leave(bank.id, "2025-08-10", "-50").await;
    let last = |out: &str| operation("op-5", "2025-08-05", out, "TRANSFER", "Out");
    push_wallet(&f, json!([last("-50.00")])).await;
    stored_long_ago(&f).await;
    push_wallet(&f, json!([last("-40.00")])).await;
    assert_eq!(category_of("50").await, filed);
}

/// A row the member typed with its category, before `category_manual` existed, is filed by hand.
#[tokio::test]
async fn a_corrected_transfer_leaves_a_hand_entered_row_as_the_member_filed_it() {
    let f = fixture().await;
    let sent = |out: &str| json!([operation("op-1", "2025-06-02", out, "TRANSFER", "Out")]);
    let (id, _) = push_wallet(&f, sent("-100.00")).await;
    let transfer = rows(&f.app, id).await[0].category_id;
    assert!(transfer.is_some());
    let bank = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Courant", AccountType::Checking),
        epoch(),
    )
    .await
    .unwrap();
    let day = "2025-06-02".parse().unwrap();
    let mut typed = NewTransaction::new(bank.id, day, "From the club", d("100"));
    typed.is_manual = true;
    typed.category_id = transfer;
    let typed = transactions::insert(&f.app.state.db, &typed, epoch())
        .await
        .unwrap();

    push_wallet(&f, sent("-90.00")).await;
    let after = transactions::find_by_id_and_account(&f.app.state.db, typed.id, bank.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.category_id, transfer);
}

/// An INVESTMENT has no other leg: correcting one frees no transfer of the same amount.
#[tokio::test]
async fn a_corrected_investment_leaves_the_transfers_of_other_accounts_alone() {
    let f = fixture().await;
    let sent = |amount: &str| {
        json!([
            operation("op-1", "2025-06-02", "10.00", "TRANSFER", "Top-up"),
            operation("op-2", "2025-06-02", amount, "INVESTMENT", "Subscription"),
        ])
    };
    let (id, _) = push_wallet(&f, sent("-5000.00")).await;
    let transfer = rows(&f.app, id).await[0].category_id;
    assert!(transfer.is_some());
    let bank = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Courant", AccountType::Checking),
        epoch(),
    )
    .await
    .unwrap();
    let day = "2025-06-02".parse().unwrap();
    let mut credit = NewTransaction::new(bank.id, day, "VIR SAVINGS", d("5000"));
    credit.category_id = transfer;
    transactions::insert(&f.app.state.db, &credit, epoch())
        .await
        .unwrap();

    push_wallet(&f, sent("-4900.00")).await;
    assert_eq!(rows(&f.app, bank.id).await[0].category_id, transfer);
}

#[tokio::test]
async fn a_corrected_label_takes_its_own_merchant_and_category() {
    let f = fixture().await;
    let sent = |first: &str, second: &str| {
        json!([
            operation("op-1", "2026-01-05", "-10.00", "OTHER", first),
            operation("op-2", "2026-01-06", "-10.00", "OTHER", second),
        ])
    };
    let (id, _) = push_wallet(&f, sent("NETFLIX", "Pending operation")).await;
    let before = rows(&f.app, id).await;
    let brand = before[0].merchant_brand_id;
    assert!(brand.is_some());
    assert_eq!(before[1].category_id, None);

    push_wallet(&f, sent("Local bakery", "NETFLIX")).await;
    let after = rows(&f.app, id).await;
    assert_eq!(after[0].merchant_brand_id, None, "the old label's brand");
    assert_ne!(after[0].category_id, before[0].category_id);
    assert_eq!(after[1].merchant_brand_id, brand);
    // Filed as it would have been under that label from the start.
    assert_eq!(after[1].category_id, before[0].category_id);
    assert!(after[1].category_id.is_some());
}

#[tokio::test]
async fn a_counterparty_left_out_is_kept() {
    let f = fixture().await;
    let mut named = operation("op-1", "2026-01-05", "-10.00", "OTHER", "Order");
    named["counterparty"] = json!("Local bakery");
    push_wallet(&f, json!([named])).await;

    let bare = |amount: &str| json!([operation("op-1", "2026-01-05", amount, "OTHER", "Order")]);
    let (_, counts) = push_wallet(&f, bare("-10.00")).await;
    assert_eq!(counts["unchanged"], 1, "{counts}");
    let (id, counts) = push_wallet(&f, bare("-11.00")).await;
    assert_eq!(counts["updated"], 1, "{counts}");
    let row = &rows(&f.app, id).await[0];
    assert_eq!(row.counterparty.as_deref(), Some("Local bakery"));
}

/// A purchase the member's PayPal account carries too is counted once, whatever its age when its
/// source corrects the amount.
#[tokio::test]
async fn an_old_copy_of_a_paypal_purchase_stays_out_of_the_budget_when_its_amount_is_corrected() {
    let f = fixture().await;
    let mut paypal = NewAccount::new(f.member_id, "PayPal", AccountType::Checking);
    paypal.provider = Some("PayPal".to_owned());
    let paypal = accounts::insert(&f.app.state.db, &paypal, epoch())
        .await
        .unwrap();
    for amount in ["-10", "-11", "-20", "-30", "-31", "-40"] {
        let day = "2025-06-02".parse().unwrap();
        let purchase = NewTransaction::new(paypal.id, day, "Local bakery", d(amount));
        transactions::insert(&f.app.state.db, &purchase, epoch())
            .await
            .unwrap();
    }
    let debit = |amount: &str| {
        json!([operation(
            "op-1",
            "2025-06-03",
            amount,
            "OTHER",
            "PayPal Europe"
        )])
    };
    let (id, _) = push_wallet(&f, debit("-10.00")).await;
    let left_out = || async { rows(&f.app, id).await[0].budget_neutral };
    assert!(left_out().await, "a copy of the first purchase");

    stored_long_ago(&f).await;
    let (_, counts) = push_wallet(&f, debit("-11.00")).await;
    assert_eq!(counts["updated"], 1, "{counts}");
    assert!(left_out().await, "a copy of the second one");

    // The copy of no purchase: money spent, which nothing else counts.
    push_wallet(&f, debit("-12.00")).await;
    assert!(!left_out().await);

    // Two candidates for one purchase: neither is its copy, until a correction takes one away.
    let two = |second: &str| {
        json!([
            operation("op-2", "2025-06-03", "-20.00", "OTHER", "PayPal Europe"),
            operation("op-3", "2025-06-05", second, "OTHER", "PayPal Europe"),
        ])
    };
    let copies = || async {
        let mut kept = rows(&f.app, id).await;
        kept.sort_by(|a, b| a.external_id.cmp(&b.external_id));
        let flags = kept.into_iter().map(|row| row.budget_neutral);
        flags.collect::<Vec<_>>()
    };
    push_wallet(&f, two("-20.00")).await;
    assert_eq!(copies().await, [false, false, false]);
    stored_long_ago(&f).await;
    push_wallet(&f, two("-21.00")).await;
    assert_eq!(copies().await, [false, true, false]);

    // The copy and another expense exchange their dates: one of them is left out, not both.
    let dated = |first: &str, second: &str| {
        json!([
            operation("op-4", first, "-40.00", "OTHER", "PayPal Europe"),
            operation("op-5", second, "-40.00", "OTHER", "PayPal Europe"),
        ])
    };
    push_wallet(&f, dated("2025-06-03", "2025-06-12")).await;
    assert_eq!(copies().await[3..], [true, false]);
    stored_long_ago(&f).await;
    push_wallet(&f, dated("2025-06-12", "2025-06-03")).await;
    assert_eq!(copies().await[3..], [false, true]);
    // The purchase is gone since: an old copy stays out when only its label changes.
    picsou::db::query("DELETE FROM \"transaction\" WHERE account_id = $1 AND amount = -40")
        .bind(paypal.id)
        .execute(&f.app.state.db)
        .await
        .unwrap();
    stored_long_ago(&f).await;
    let relabelled = operation("op-5", "2025-06-03", "-40.00", "OTHER", "PayPal Europe 1");
    let (_, counts) = push_wallet(&f, json!([relabelled])).await;
    assert_eq!(counts["updated"], 1, "{counts}");
    assert_eq!(copies().await[3..], [false, true]);

    // One snapshot corrects two accounts, each with the amount the other had.
    let swap = |first: &str, second: &str| {
        let account = |id: &str, date: &str, amount: &str| {
            json!({
                "id": id, "name": id, "type": "CHECKING", "currency": "EUR", "balance": "100.00",
                "transactions": [operation("op-1", date, amount, "OTHER", "PayPal Europe")],
            })
        };
        envelope(json!([
            account("bank-1", "2025-06-03", first),
            account("bank-2", "2025-06-04", second),
        ]))
    };
    for (first, second) in [("-30.00", "-31.00"), ("-31.00", "-30.00")] {
        let (status, answer) = push(&f.app, &f.key, &swap(first, second)).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        for account in answer["accounts"].as_array().unwrap() {
            let id = account["accountId"].as_i64().unwrap();
            assert!(rows(&f.app, id).await[0].budget_neutral, "{first} {id}");
        }
        stored_long_ago(&f).await;
    }
}

/// Two passes write on the operations of a member, on recent days alone: correcting the label of
/// an older operation must not undo what they found.
#[tokio::test]
async fn what_picsou_found_on_an_old_operation_survives_a_corrected_label() {
    let f = fixture().await;
    let sent = |credit: &str, label: &str| {
        json!([
            operation("op-1", "2025-06-02", credit, "OTHER", label),
            operation("op-2", "2025-06-03", "-30.00", "OTHER", label),
        ])
    };
    let (id, _) = push_wallet(&f, sent("20.00", "Payment")).await;
    for statement in [
        "UPDATE \"transaction\" SET tx_type = 'DIVIDEND', ticker = 'ACME', name = 'Acme' \
         WHERE account_id = $1 AND amount > 0",
        // A purchase the member's PayPal account carries too.
        "UPDATE \"transaction\" SET budget_neutral = true WHERE account_id = $1 AND amount < 0",
    ] {
        picsou::db::query(statement)
            .bind(id)
            .execute(&f.app.state.db)
            .await
            .unwrap();
    }
    let dividend = |row: &Transaction| (row.tx_type.map(|t| t.as_str()), row.ticker.clone());

    let (_, counts) = push_wallet(&f, sent("20.00", "Payment received")).await;
    assert_eq!(counts["updated"], 2, "{counts}");
    let after = rows(&f.app, id).await;
    assert_eq!(
        dividend(&after[0]),
        (Some("DIVIDEND"), Some("ACME".to_owned()))
    );
    assert!(after[1].budget_neutral);
    let redated = operation("op-2", "2025-06-04", "-30.00", "OTHER", "Payment received");
    push_wallet(&f, json!([redated])).await;
    assert!(rows(&f.app, id).await[1].budget_neutral);

    // Money that leaves is no dividend any more.
    push_wallet(&f, sent("-20.00", "Payment received")).await;
    assert_eq!(dividend(&rows(&f.app, id).await[0]), (None, None));
}

#[tokio::test]
async fn operations_need_their_own_scope() {
    let f = fixture().await;
    let user_id: i64 = picsou::db::query_scalar("SELECT id FROM app_user WHERE member_id = $1")
        .bind(f.member_id)
        .fetch_one(&f.app.state.db)
        .await
        .unwrap();
    picsou::db::query("DELETE FROM access_key")
        .execute(&f.app.state.db)
        .await
        .unwrap();
    let accounts_only = f.app.create_access_key(user_id, &["accounts:write"]).await;
    let (status, _) = push(&f.app, &accounts_only, &wallet(history())).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        accounts::find_all_by_member(&f.app.state.db, f.member_id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn an_operation_outside_the_contract_names_its_field() {
    let f = fixture().await;
    let good = || operation("op-1", "2026-01-05", "10.00", "OTHER", "Top-up");
    let with = |field: &str, value: Value| {
        let mut operation = good();
        operation[field] = value;
        wallet(json!([operation]))
    };
    let without_type = {
        let mut operation = good();
        operation.as_object_mut().unwrap().remove("type");
        wallet(json!([operation]))
    };
    let on_a_portfolio = envelope(json!([{
        "id": "portfolio", "name": "Portfolio", "type": "BROKERAGE", "currency": "EUR",
        "balance": "0", "holdings": [], "transactions": [good()],
    }]));
    let operation_path = "snapshot.accounts[0].transactions[0]";
    let cases = [
        (
            with("type", json!("CARD")),
            format!("{operation_path}.type"),
            "must be one of",
        ),
        // A trade needs its quantity, price, fees and instrument together: reserved.
        (
            with("type", json!("BUY")),
            format!("{operation_path}.type"),
            "reserved",
        ),
        (
            without_type,
            operation_path.to_owned(),
            "missing field `type`",
        ),
        (
            with("amount", json!("0")),
            format!("{operation_path}.amount"),
            "zero",
        ),
        (
            with("externalId", json!("op 1")),
            format!("{operation_path}.externalId"),
            "ASCII",
        ),
        (
            with("description", json!(" ")),
            format!("{operation_path}.description"),
            "printable",
        ),
        (
            with("date", json!("1800-01-01")),
            format!("{operation_path}.date"),
            "between",
        ),
        (
            with("quantity", json!("2")),
            format!("{operation_path}.quantity"),
            "unknown field",
        ),
        (
            wallet(json!([good(), good()])),
            "snapshot.accounts[0].transactions[1].externalId".to_owned(),
            "unique",
        ),
        (
            on_a_portfolio,
            "snapshot.accounts[0].transactions".to_owned(),
            "CHECKING or SAVINGS",
        ),
    ];
    for (body, field, word) in cases {
        let (status, answer) = push(&f.app, &f.key, &body).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}: {answer}"
        );
        let message = answer["errors"][&field].as_str().unwrap_or_default();
        assert!(message.contains(word), "{field}: {answer}");
    }
}
