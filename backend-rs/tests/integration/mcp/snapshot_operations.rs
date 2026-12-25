//! The operations of a pushed snapshot (#1264): booked once, corrected in place when the source
//! sends them again with other figures, and never against what the member set by hand.

use std::time::Duration;

use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{AccountType, NewTransaction, Transaction, TransactionType};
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

    // Under another label it is the same purchase a day later, and another expense nine days later.
    for (day, left_out) in [("2025-06-04", true), ("2025-06-12", false)] {
        picsou::db::query(
            "UPDATE \"transaction\" SET description = 'PayPal Europe', date = $2, budget_neutral = true \
             WHERE account_id = $1 AND external_id = 'op-5'",
        )
        .bind(id)
        .bind("2025-06-03".parse::<chrono::NaiveDate>().unwrap())
        .execute(&f.app.state.db)
        .await
        .unwrap();
        let bakery = operation("op-5", day, "-40.00", "OTHER", "Local bakery");
        push_wallet(&f, json!([bakery])).await;
        assert_eq!(copies().await[3..], [false, left_out], "{day}");
    }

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
    let on_another_type = envelope(json!([{
        "id": "other", "name": "Other", "type": "OTHER", "currency": "EUR",
        "balance": "0", "transactions": [good()],
    }]));
    let operation_path = "snapshot.accounts[0].transactions[0]";
    let cases = [
        (
            with("type", json!("CARD")),
            format!("{operation_path}.type"),
            "must be one of",
        ),
        // A trade is an operation of the account that holds the position.
        (
            with("type", json!("BUY")),
            format!("{operation_path}.type"),
            "holds positions",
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
            "BUY or SELL",
        ),
        (
            with("pending", json!(true)),
            format!("{operation_path}.pending"),
            "unknown field",
        ),
        (
            wallet(json!([good(), good()])),
            "snapshot.accounts[0].transactions[1].externalId".to_owned(),
            "unique",
        ),
        (
            on_a_portfolio,
            format!("{operation_path}.type"),
            "BUY or SELL",
        ),
        (
            on_another_type,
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

fn trade(id: &str, kind: &str, amount: &str, extra: Value) -> Value {
    let mut trade = operation(id, "2026-01-08", amount, kind, "Order");
    trade
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    trade
}

/// A portfolio of one listed line worth 1000, with the trades given.
fn portfolio(trades: Value) -> Value {
    envelope(json!([{
        "id": "portfolio", "name": "My Club portfolio", "type": "BROKERAGE", "currency": "EUR",
        "balance": "1000.00",
        "holdings": [{ "id": "line-1", "name": "Northwind Energy", "isin": "FR0019990001",
            "quantity": "10", "value": "1000.00" }],
        "transactions": trades,
    }]))
}

fn trades() -> Value {
    json!([
        trade(
            "t-1",
            "BUY",
            "-902.00",
            json!({
                "holdingId": "line-1", "quantity": "10", "unitPrice": "90", "fees": "2"
            })
        ),
        // Sold out since: the snapshot lists the position no more, the trade names it itself.
        trade(
            "t-2",
            "SELL",
            "500.00",
            json!({
                "holdingId": "line-0", "name": "Acme Robotics (Series A)", "quantity": "5",
                "unitPrice": "100"
            })
        ),
    ])
}

#[tokio::test]
async fn a_trade_is_filed_under_its_position_and_changes_no_line() {
    let f = fixture().await;
    let (status, answer) = push(&f.app, &f.key, &portfolio(trades())).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    assert_eq!(
        answer["accounts"][0]["transactions"],
        json!({"created": 2, "updated": 0, "unchanged": 0, "skippedLinked": 0})
    );

    let stored = rows(&f.app, id).await;
    let of = |external: &str| {
        stored
            .iter()
            .find(|row| row.external_id.as_deref() == Some(external))
            .unwrap()
    };
    let buy = of("t-1");
    assert_eq!(buy.tx_type, Some(TransactionType::Buy));
    // The position's own key and name: the trade gave neither.
    assert_eq!(buy.ticker.as_deref(), Some("FR0019990001"));
    assert_eq!(buy.name.as_deref(), Some("Northwind Energy"));
    assert_eq!(
        (buy.amount, buy.quantity, buy.price_per_unit, buy.fees),
        (d("-902"), Some(d("10")), Some(d("90")), Some(d("2")))
    );
    let sell = of("t-2");
    assert_eq!(sell.tx_type, Some(TransactionType::Sell));
    assert!(sell.ticker.as_deref().unwrap().starts_with("UNLISTED-"));
    assert_eq!(sell.name.as_deref(), Some("Acme Robotics (Series A)"));
    assert_eq!((sell.quantity, sell.fees), (Some(d("5")), None));
    // Out of the budget, and no rule of the member files a trade.
    for row in [buy, sell] {
        assert!(row.budget_neutral && !row.is_manual);
        assert_eq!(row.category_id, None);
    }
    // The lines are the snapshot's own: ten units, whatever the trades add up to.
    let lines: Vec<(String, rust_decimal::Decimal)> =
        picsou::db::query_as("SELECT ticker, quantity FROM account_holding WHERE account_id = $1")
            .bind(id)
            .fetch_all(&f.app.state.db)
            .await
            .unwrap();
    assert_eq!(lines, vec![("FR0019990001".to_owned(), d("10"))]);

    // Sent again as it was, then with another quantity: corrected in place, never doubled.
    let (_, again) = push(&f.app, &f.key, &portfolio(trades())).await;
    assert_eq!(again["accounts"][0]["transactions"]["unchanged"], 2);
    let mut corrected = trades();
    corrected[1]["quantity"] = json!("4");
    corrected[1]["unitPrice"] = json!("125");
    let (_, after) = push(&f.app, &f.key, &portfolio(corrected)).await;
    assert_eq!(
        after["accounts"][0]["transactions"],
        json!({"created": 0, "updated": 1, "unchanged": 1, "skippedLinked": 0})
    );
    let stored = rows(&f.app, id).await;
    assert_eq!(stored.len(), 2);
    let sell = stored
        .iter()
        .find(|row| row.external_id.as_deref() == Some("t-2"))
        .unwrap();
    assert_eq!(
        (sell.quantity, sell.price_per_unit),
        (Some(d("4")), Some(d("125")))
    );
}

/// The position is sold out: the snapshot lists it no more, and its past purchase, sent again
/// with its id alone, stays under its line with the fees it had.
#[tokio::test]
async fn a_trade_sent_again_keeps_what_it_leaves_out() {
    let f = fixture().await;
    let buy = |extra: Value| {
        let mut buy = trade("t-1", "BUY", "-902.00", extra);
        buy["holdingId"] = json!("line-1");
        buy["quantity"] = json!("10");
        buy["unitPrice"] = json!("90");
        buy
    };
    let mut first = portfolio(json!([buy(json!({"fees": "2"}))]));
    // A position's name may be longer than an operation keeps.
    let long = "Northwind ".repeat(13);
    first["snapshot"]["accounts"][0]["holdings"][0]["name"] = json!(long.trim());
    let (row, _) = counted(&f, &first).await;
    assert_eq!(row.name.as_ref().unwrap().chars().count(), 100);

    let mut sold = portfolio(json!([buy(json!({}))]));
    sold["snapshot"]["accounts"][0]["holdings"] = json!([]);
    sold["snapshot"]["accounts"][0]["cash"] = json!("1000.00");
    let (status, answer) = push(&f.app, &f.key, &sold).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        answer["accounts"][0]["transactions"]["unchanged"], 1,
        "{answer}"
    );
    assert_eq!(
        rows(&f.app, row.account_id).await,
        std::slice::from_ref(&row)
    );

    // Its last sale, first seen once the position is gone, joins the purchase on its line.
    let extra = json!({"holdingId": "line-1", "quantity": "10", "unitPrice": "100"});
    let sale = trade("t-2", "SELL", "1000.00", extra);
    sold["snapshot"]["accounts"][0]["transactions"] = json!([sale, buy(json!({}))]);
    let (status, answer) = push(&f.app, &f.key, &sold).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let stored = rows(&f.app, row.account_id).await;
    assert_eq!(stored.len(), 2);
    assert!(stored.iter().all(|trade| trade.ticker == row.ticker));
}

/// The position is sold out and one order alone names the instrument: the others join its line.
#[tokio::test]
async fn an_order_that_names_no_instrument_joins_the_one_that_does() {
    let f = fixture().await;
    let order = |id: &str, kind: &str, line: &str, named: Value| {
        let amount = if kind == "BUY" { "-900.00" } else { "1000.00" };
        let mut order = trade(id, kind, amount, named);
        order["holdingId"] = json!(line);
        order["quantity"] = json!("10");
        order["unitPrice"] = json!("90");
        order
    };
    let sold = |orders: Value| {
        let mut body = portfolio(orders);
        body["snapshot"]["accounts"][0]["holdings"] = json!([]);
        body["snapshot"]["accounts"][0]["cash"] = json!("1000.00");
        body
    };
    let acme = || order("t-1", "BUY", "line-1", json!({"ticker": "ACME"}));
    let other = |id: &str, isin: &str| order(id, "BUY", "line-2", json!({"isin": isin}));
    let alone = order("t-3", "SELL", "line-2", json!({"name": "Acme"}));
    let (status, answer) = push(&f.app, &f.key, &sold(json!([acme(), alone]))).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    // The line of each order, by its id.
    let lines = || async {
        let mut stored = rows(&f.app, id).await;
        stored.sort_by(|a, b| a.external_id.cmp(&b.external_id));
        let lines = stored.into_iter().map(|row| row.ticker.unwrap());
        lines.collect::<Vec<_>>()
    };

    let orders = json!([
        order("t-2", "SELL", "line-1", json!({})),
        acme(),
        order("t-2b", "BUY", "line-1", json!({"isin": LINE})),
        order("t-3", "SELL", "line-2", json!({})),
        other("t-4", "FR0019990001"),
    ]);
    let (status, answer) = push(&f.app, &f.key, &sold(orders.clone())).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(lines().await, ["ACME", "ACME", "ACME", LINE, LINE]);
    // Filed under its own code until then, it keeps the name it had.
    let joined = rows(&f.app, id).await;
    assert!(joined.iter().any(|row| row.name.as_deref() == Some("Acme")));

    let (_, again) = push(&f.app, &f.key, &sold(orders)).await;
    let counts = &again["accounts"][0]["transactions"];
    assert_eq!(counts["unchanged"], 5, "{again}");

    // Two names for one position: each order keeps its own.
    let mut quoted = other("t-7", "FR0019990001");
    quoted["ticker"] = json!("NWE.PA");
    let orders = json!([
        other("t-5", "FR0019990001"),
        other("t-6", "FR0019990002"),
        quoted
    ]);
    push(&f.app, &f.key, &sold(orders)).await;
    assert_eq!(lines().await[5..], [LINE, "FR0019990002", "NWE.PA"]);

    // A purchase that is not sent again keeps its sale, whatever another order of the position states.
    let mut quoted = other("t-9", LINE);
    quoted["ticker"] = json!("NWE.PA");
    let sale = order("t-8", "SELL", "line-2", json!({"isin": LINE}));
    push(&f.app, &f.key, &sold(json!([sale, quoted]))).await;
    assert_eq!(lines().await[8..], [LINE, "NWE.PA"]);
}

/// The member chose the merchant of a dividend: its source calls it a trade, then a dividend again.
#[tokio::test]
async fn a_merchant_chosen_by_hand_survives_a_type_corrected_twice() {
    let f = fixture().await;
    let dividend = || {
        let paid = of_the_portfolio("d-1", "DIVIDEND", "40.00", "Payment", json!({}));
        portfolio(json!([paid]))
    };
    let (row, _) = counted(&f, &dividend()).await;
    let bought = json!({"holdingId": "line-1", "quantity": "10", "unitPrice": "90"});
    let bought = portfolio(json!([trade("d-1", "BUY", "-900.00", bought)]));
    // The second one is also what the label of the trade would give by itself.
    for merchant in ["My club", "Order"] {
        picsou::db::query("UPDATE \"transaction\" SET merchant_label = $2 WHERE id = $1")
            .bind(row.id)
            .bind(merchant)
            .execute(&f.app.state.db)
            .await
            .unwrap();
        for body in [bought.clone(), dividend()] {
            let (row, _) = counted(&f, &body).await;
            assert_eq!(row.merchant_label.as_deref(), Some(merchant), "{body}");
        }
    }
}

/// The source corrects the type of an operation: nothing of the old type is left behind.
#[tokio::test]
async fn an_operation_that_becomes_a_trade_or_a_transfer_leaves_its_old_type() {
    let f = fixture().await;
    let line = json!({"holdingId": "line-1"});
    let dividend = of_the_portfolio("d-1", "DIVIDEND", "500.00", "Payment", line);
    let (_, paid) = counted(&f, &portfolio(json!([dividend]))).await;
    assert_eq!(paid.3.as_deref(), Some(LINE));

    // Cash paid in names no position.
    let transfer = of_the_portfolio("d-1", "TRANSFER", "500.00", "Payment", json!({}));
    let (row, moved) = counted(&f, &portfolio(json!([transfer]))).await;
    let filed = Some("virement-interne".to_owned());
    assert_eq!(moved, (None, false, filed.clone(), None));

    // Its other leg, on the member's bank account.
    let bank = accounts::insert(
        &f.app.state.db,
        &NewAccount::new(f.member_id, "Courant", AccountType::Checking),
        epoch(),
    )
    .await
    .unwrap();
    let mut debit = NewTransaction::new(bank.id, row.date, "VIR MY CLUB", d("-500"));
    debit.category_id = row.category_id;
    transactions::insert(&f.app.state.db, &debit, epoch())
        .await
        .unwrap();

    let extra = json!({"holdingId": "line-1", "quantity": "5", "unitPrice": "100"});
    let sell = of_the_portfolio("d-1", "SELL", "500.00", "Payment", extra);
    let (row, sold) = counted(&f, &portfolio(json!([sell]))).await;
    assert_eq!(sold, (Some("SELL"), true, None, Some(LINE.to_owned())));
    assert_eq!((row.merchant_label, row.merchant_brand_id), (None, None));
    let freed = &rows(&f.app, bank.id).await[0];
    assert_eq!(freed.category_id, None, "no counterpart any more");
}

#[tokio::test]
async fn a_trade_outside_the_contract_names_its_field() {
    let f = fixture().await;
    let good = || {
        trade(
            "t-1",
            "BUY",
            "-900.00",
            json!({"holdingId": "line-1", "quantity": "10", "unitPrice": "90"}),
        )
    };
    let with = |field: &str, value: Value| {
        let mut trade = good();
        trade[field] = value;
        portfolio(json!([trade]))
    };
    let without = |field: &str| {
        let mut trade = good();
        trade.as_object_mut().unwrap().remove(field);
        portfolio(json!([trade]))
    };
    let path = "snapshot.accounts[0].transactions[0]";
    let cases = [
        (without("holdingId"), "holdingId", "required"),
        (without("quantity"), "quantity", "required"),
        (without("unitPrice"), "unitPrice", "required"),
        (with("quantity", json!("0")), "quantity", "zero"),
        (with("quantity", json!("-1")), "quantity", "greater than"),
        (with("fees", json!("-1")), "fees", "greater than"),
        (
            with("amount", json!("900.00")),
            "amount",
            "negative on a BUY",
        ),
        (with("type", json!("SELL")), "amount", "positive on a SELL"),
        (with("isin", json!("FR0019990002")), "isin", "position"),
        (with("ticker", json!("NWE.PA")), "ticker", "position"),
        (with("isin", json!("nope")), "isin", "12-character"),
        // Neither a trade, nor what a position paid or cost, nor cash paid in or taken out.
        (with("type", json!("OTHER")), "type", "BUY or SELL"),
        (with("type", json!("INVESTMENT")), "type", "BUY or SELL"),
        // A dividend carries no units: they are a trade's.
        (with("type", json!("DIVIDEND")), "quantity", "BUY or SELL"),
    ];
    for (body, field, word) in cases {
        let (status, answer) = push(&f.app, &f.key, &body).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}: {answer}"
        );
        let message = answer["errors"][format!("{path}.{field}")]
            .as_str()
            .unwrap_or_default();
        assert!(message.contains(word), "{field}: {answer}");
    }
}

/// One operation of the portfolio, a securities account, dated the 9th.
fn of_the_portfolio(id: &str, kind: &str, amount: &str, description: &str, extra: Value) -> Value {
    let mut operation = operation(id, "2026-01-09", amount, kind, description);
    operation
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    operation
}

/// What a stored row says of how it counts: its type, whether it is out of the budget, its
/// category, and the line it is filed under.
type Counted = (Option<&'static str>, bool, Option<String>, Option<String>);

/// Pushes the portfolio with one operation and answers how its row counts.
async fn counted(f: &Fixture, body: &Value) -> (Transaction, Counted) {
    let (status, answer) = push(&f.app, &f.key, body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    let row = rows(&f.app, id).await.pop().unwrap();
    let counted = (
        row.tx_type.map(|kind| kind.as_str()),
        row.budget_neutral,
        slug(&f.app, &row).await,
        row.ticker.clone(),
    );
    (row, counted)
}

const LINE: &str = "FR0019990001";

#[tokio::test]
async fn a_dividend_of_a_position_is_income_filed_under_its_line() {
    let f = fixture().await;
    let dividend = |extra: Value| {
        let paid = of_the_portfolio("d-1", "DIVIDEND", "40.00", "Dividend Northwind", extra);
        portfolio(json!([paid]))
    };
    let income = Some("revenus-capital".to_owned());

    // Without its position: income all the same, under no line.
    let (_, bare) = counted(&f, &dividend(json!({}))).await;
    assert_eq!(bare, (Some("DIVIDEND"), false, income.clone(), None));

    // Sent again with its position: corrected in place, under the position's own key and name.
    let named = dividend(json!({"holdingId": "line-1"}));
    let (row, counted_named) = counted(&f, &named).await;
    assert_eq!(
        counted_named,
        (Some("DIVIDEND"), false, income, Some(LINE.to_owned()))
    );
    assert_eq!(row.name.as_deref(), Some("Northwind Energy"));
    assert_eq!(
        (row.quantity, row.price_per_unit, row.fees),
        (None, None, None)
    );

    // Then without it again: an absent position erases nothing, and nothing is written.
    let (_, answer) = push(&f.app, &f.key, &dividend(json!({}))).await;
    assert_eq!(answer["accounts"][0]["transactions"]["unchanged"], 1);
    let (row, _) = counted(&f, &named).await;
    assert_eq!(row.ticker.as_deref(), Some(LINE));
    // The position itself is the snapshot's: a dividend changes no line.
    let lines: Vec<(String, rust_decimal::Decimal)> =
        picsou::db::query_as("SELECT ticker, quantity FROM account_holding WHERE account_id = $1")
            .bind(row.account_id)
            .fetch_all(&f.app.state.db)
            .await
            .unwrap();
    assert_eq!(lines, vec![(LINE.to_owned(), d("10"))]);
}

#[tokio::test]
async fn an_interest_of_a_position_is_income_even_once_the_position_is_gone() {
    let f = fixture().await;
    // Repaid since: the snapshot lists the position no more, the interest names it itself.
    let interest = of_the_portfolio(
        "i-1",
        "INTEREST",
        "12.00",
        "Coupon",
        json!({"holdingId": "line-0", "name": "Harbor Bond 2030"}),
    );
    let (row, (kind, neutral, category, line)) = counted(&f, &portfolio(json!([interest]))).await;
    assert_eq!(
        (kind, neutral, category.as_deref()),
        (Some("INTEREST"), false, Some("revenus-capital"))
    );
    assert!(line.unwrap().starts_with("UNLISTED-"));
    assert_eq!(row.name.as_deref(), Some("Harbor Bond 2030"));
}

#[tokio::test]
async fn a_tax_of_a_securities_account_is_no_spending_of_the_household() {
    let f = fixture().await;
    let tax = || of_the_portfolio("x-1", "TAX", "-8.00", "Withholding", json!({}));
    let (_, on_securities) = counted(&f, &portfolio(json!([tax()]))).await;
    assert_eq!(
        on_securities,
        (Some("FEE"), true, Some("impots".to_owned()), None)
    );

    // Loans of a crowdfunding platform are no securities account: the tax it withholds is
    // spending, as on its wallet.
    let loans = envelope(json!([{
        "id": "loans", "name": "My Club loans", "type": "CROWDFUNDING", "currency": "EUR",
        "balance": "100.00",
        "holdings": [{"id": "loan-1", "name": "Harbor Bond 2030", "quantity": "1",
            "value": "100.00"}],
        "transactions": [tax()],
    }]));
    let (_, on_loans) = counted(&f, &loans).await;
    assert_eq!(
        on_loans,
        (Some("FEE"), false, Some("impots".to_owned()), None)
    );
}

/// A bank row out of the budget for another reason (a copy of a PayPal purchase) stays out.
#[tokio::test]
async fn a_fee_left_out_of_a_cash_account_stays_out() {
    let f = fixture().await;
    let fee = || {
        json!([operation(
            "op-1",
            "2026-01-12",
            "-12.00",
            "FEE",
            "Account fee"
        )])
    };
    let (id, _) = push_wallet(&f, fee()).await;
    picsou::db::query("UPDATE \"transaction\" SET budget_neutral = true WHERE account_id = $1")
        .bind(id)
        .execute(&f.app.state.db)
        .await
        .unwrap();
    push_wallet(&f, fee()).await;
    assert!(rows(&f.app, id).await[0].budget_neutral);
}

/// The source corrects the type of the account: what it charged counts as on the new one, sent again
/// or not.
#[tokio::test]
async fn a_tax_and_a_fee_follow_the_type_of_their_account() {
    let f = fixture().await;
    let account = |kind: &str, operations: Value| {
        envelope(json!([{
            "id": "loans", "name": "My Club loans", "type": kind, "currency": "EUR",
            "balance": "100.00",
            "holdings": [{"id": "loan-1", "name": "Harbor Bond 2030", "quantity": "1",
                "value": "100.00"}],
            "transactions": operations,
        }]))
    };
    let charges = json!([
        of_the_portfolio("x-1", "TAX", "-8.00", "Withholding", json!({})),
        of_the_portfolio("f-1", "FEE", "-3.00", "Custody fee", json!({})),
    ]);
    for (kind, operations, neutral) in [
        ("BROKERAGE", charges.clone(), true),
        ("CROWDFUNDING", charges, false),
        ("BROKERAGE", json!([]), true),
    ] {
        let (status, answer) = push(&f.app, &f.key, &account(kind, operations)).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
        let out: Vec<bool> = rows(&f.app, id)
            .await
            .iter()
            .map(|row| row.budget_neutral)
            .collect();
        assert_eq!(out, [neutral, neutral], "{kind}");
    }

    // The member corrects the type first, then the source does.
    picsou::db::query("UPDATE account SET type = 'CROWDFUNDING' WHERE name = 'My Club loans'")
        .execute(&f.app.state.db)
        .await
        .unwrap();
    let (status, answer) = push(&f.app, &f.key, &account("CROWDFUNDING", json!([]))).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    assert!(rows(&f.app, id).await.iter().all(|row| !row.budget_neutral));
}

#[tokio::test]
async fn a_fee_of_a_securities_account_is_no_spending_of_the_household() {
    let f = fixture().await;
    let fee = of_the_portfolio(
        "f-1",
        "FEE",
        "-3.00",
        "Custody fee",
        json!({"holdingId": "line-1"}),
    );
    let (_, counted_fee) = counted(&f, &portfolio(json!([fee]))).await;
    assert_eq!(
        counted_fee,
        (Some("FEE"), true, None, Some(LINE.to_owned()))
    );
}

#[tokio::test]
async fn cash_paid_into_an_account_that_holds_positions_is_a_transfer() {
    let f = fixture().await;
    let paid_in = of_the_portfolio("v-1", "TRANSFER", "500.00", "Payment in", json!({}));
    let (row, counted_transfer) = counted(&f, &portfolio(json!([paid_in]))).await;
    // Untyped and in the budget, so pairing can find its other leg on the bank account.
    assert_eq!(
        counted_transfer,
        (None, false, Some("virement-interne".to_owned()), None)
    );
    // The balance is the snapshot's: the day's point is not moved by the cash paid in.
    assert_eq!(points(&f.app, row.account_id).await.len(), 1);
    assert_eq!(points(&f.app, row.account_id).await[0].0, d("1000"));
}

#[tokio::test]
async fn what_a_position_paid_outside_the_contract_names_its_field() {
    let f = fixture().await;
    let dividend = |extra: Value| {
        let paid = of_the_portfolio("d-1", "DIVIDEND", "40.00", "Dividend Northwind", extra);
        portfolio(json!([paid]))
    };
    let transfer = of_the_portfolio(
        "v-1",
        "TRANSFER",
        "500.00",
        "Payment in",
        json!({"holdingId": "line-1"}),
    );
    let mut on_a_wallet = operation("d-1", "2026-01-09", "40.00", "DIVIDEND", "Dividend");
    on_a_wallet["holdingId"] = json!("line-1");
    let cases = [
        // What the instrument is, is said of a position.
        (dividend(json!({"isin": LINE})), "isin", "with holdingId"),
        (
            dividend(json!({"name": "Northwind Energy"})),
            "name",
            "with holdingId",
        ),
        (
            dividend(json!({"holdingId": "line-1", "isin": "FR0019990002"})),
            "isin",
            "position",
        ),
        (
            dividend(json!({"holdingId": "line 1"})),
            "holdingId",
            "letters",
        ),
        (
            dividend(json!({"holdingId": "line-1", "fees": "1"})),
            "fees",
            "BUY or SELL",
        ),
        // Cash paid in is no position's.
        (portfolio(json!([transfer])), "holdingId", "paid or cost"),
        // A cash account holds no position to name.
        (wallet(json!([on_a_wallet])), "holdingId", "holds positions"),
    ];
    for (body, field, word) in cases {
        let (status, answer) = push(&f.app, &f.key, &body).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}: {answer}"
        );
        let message = answer["errors"][format!("snapshot.accounts[0].transactions[0].{field}")]
            .as_str()
            .unwrap_or_default();
        assert!(message.contains(word), "{field}: {answer}");
    }
}
