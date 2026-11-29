//! Integration tests for the shared history sweep (`ledger::reconstruct`), on both engines:
//! skips, anchor handling, overwrite protection, one-rate FX conversion, per-account failure
//! isolation. The TestApp clock is fixed at 2026-01-15.

use chrono::{DateTime, Days, NaiveDate, TimeZone, Utc};
use picsou::db::AsDbHandle;
use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{Account, AccountType, NewTransaction};
use picsou::ledger::reconstruct::{reconstruct, reconstruct_member_accounts};
use picsou::ledger::snapshots::{self, NewSnapshot};
use picsou::ledger::transactions;
use picsou::testing::TestApp;
use rust_decimal::Decimal;

use super::manual_ledger::{FakePrices, d};

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, 15).unwrap()
}

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 15, 12, 0, 0).unwrap()
}

fn days_ago(n: u64) -> NaiveDate {
    today().checked_sub_days(Days::new(n)).unwrap()
}

async fn app() -> (TestApp, i64) {
    let app = TestApp::builder().spawn().await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    (app, member)
}

fn synced_account(member: i64, name: &str, kind: AccountType, currency: &str) -> NewAccount {
    let mut account = NewAccount::new(member, name, kind);
    account.is_manual = false;
    account.currency = currency.to_owned();
    account
}

async fn insert_account(app: &TestApp, account: &NewAccount) -> Account {
    accounts::insert(&app.state.db, account, now())
        .await
        .unwrap()
}

async fn book_synced(
    app: &TestApp,
    account_id: i64,
    date: NaiveDate,
    amount: &str,
    currency: &str,
) {
    let mut tx = NewTransaction::new(account_id, date, "Movement", d(amount));
    tx.native_currency = currency.to_owned();
    tx.is_manual = false;
    transactions::insert(&app.state.db, &tx, now())
        .await
        .unwrap();
}

async fn anchor(app: &TestApp, account_id: i64, date: NaiveDate, eur: &str) {
    snapshots::insert(
        &app.state.db,
        &NewSnapshot::derived(account_id, date, d(eur), d(eur)),
        now(),
    )
    .await
    .unwrap();
}

async fn snapshots_of(app: &TestApp, account_id: i64) -> Vec<(String, Decimal, Decimal)> {
    picsou::db::query_as(
        "SELECT date::text, balance, invested_amount FROM balance_snapshot \
         WHERE account_id = $1 ORDER BY date",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn liabilities_and_non_ledger_types_are_skipped() {
    let (app, member) = app().await;
    let card = insert_account(
        &app,
        &synced_account(member, "Carte", AccountType::CreditCard, "EUR"),
    )
    .await;
    let property = insert_account(
        &app,
        &synced_account(member, " appart", AccountType::RealEstate, "EUR"),
    )
    .await;
    for account in [&card, &property] {
        anchor(&app, account.id, today(), "100").await;
        book_synced(&app, account.id, days_ago(2), "-10", "EUR").await;
    }

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(created, 0);
    for account in [&card, &property] {
        assert_eq!(
            snapshots_of(&app, account.id).await.len(),
            1,
            "only the anchor stays"
        );
    }
}

#[tokio::test]
async fn rows_after_the_anchor_are_not_walked_back() {
    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "Compte", AccountType::Checking, "EUR"),
    )
    .await;
    // The anchor is two days old; the newer rows belong to later snapshots.
    anchor(&app, account.id, days_ago(2), "100").await;
    book_synced(&app, account.id, days_ago(3), "10", "EUR").await;
    book_synced(&app, account.id, days_ago(2), "5", "EUR").await; // same day as the anchor
    book_synced(&app, account.id, days_ago(1), "50", "EUR").await; // after the anchor
    book_synced(&app, account.id, today(), "10", "EUR").await; // after the anchor

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(created, 1);
    assert_eq!(
        snapshots_of(&app, account.id).await,
        vec![
            // End of the day before the anchor: 100 minus the +5 booked on the anchor day.
            (days_ago(3).to_string(), d("95"), d("95")),
            (days_ago(2).to_string(), d("100"), d("100")),
        ]
    );
}

#[tokio::test]
async fn an_existing_snapshot_is_never_overwritten() {
    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "Compte", AccountType::Checking, "EUR"),
    )
    .await;
    anchor(&app, account.id, today(), "100").await;
    book_synced(&app, account.id, days_ago(2), "10", "EUR").await;
    // A stored row on the movement day, consistent with the walk but with its own invested value.
    let mut stored = NewSnapshot::derived(account.id, days_ago(2), d("100"), d("999"));
    stored.source = picsou::ledger::model::SnapshotSource::Manual;
    snapshots::insert(&app.state.db, &stored, now())
        .await
        .unwrap();

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(created, 0, "the hole is already filled by a better row");
    assert_eq!(
        snapshots_of(&app, account.id).await,
        vec![
            (days_ago(2).to_string(), d("100"), d("999")),
            (today().to_string(), d("100"), d("100")),
        ],
        "the manual row kept its own invested_amount"
    );
}

#[tokio::test]
async fn a_foreign_account_is_walked_native_and_converted_at_one_rate() {
    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "USD", AccountType::Checking, "USD"),
    )
    .await;
    anchor(&app, account.id, today(), "120").await; // 100 USD at 1.2
    book_synced(&app, account.id, days_ago(3), "10", "USD").await;
    book_synced(&app, account.id, days_ago(2), "-10", "USD").await;

    let prices = FakePrices::with(&[("USD", "1.2")]);
    let mut tx = app.state.db.begin().await.unwrap();
    let created = reconstruct(
        &mut tx.as_handle(),
        &account,
        &prices,
        d("120"),
        today(),
        now(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(created, 2);
    assert_eq!(
        snapshots_of(&app, account.id).await,
        vec![
            (days_ago(3).to_string(), d("132"), d("132")), // 110 USD at the same 1.2
            (days_ago(2).to_string(), d("120"), d("120")), // 100 USD
            (today().to_string(), d("120"), d("120")),
        ]
    );
}

#[tokio::test]
async fn a_missing_rate_aborts_only_that_account() {
    let (app, member) = app().await;
    let eur = insert_account(
        &app,
        &synced_account(member, "EUR", AccountType::Checking, "EUR"),
    )
    .await;
    let usd = insert_account(
        &app,
        &synced_account(member, "USD", AccountType::Checking, "USD"),
    )
    .await;
    for account in [&eur, &usd] {
        anchor(&app, account.id, today(), "100").await;
        book_synced(&app, account.id, days_ago(2), "-10", "EUR").await;
    }
    // The USD row carries USD: with no recorded rate the sweep cannot price that account.
    book_synced(&app, usd.id, days_ago(1), "-5", "USD").await;

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(created, 1, "only the EUR account was reconstructed");
    assert_eq!(snapshots_of(&app, eur.id).await.len(), 2);
    assert_eq!(
        snapshots_of(&app, usd.id).await.len(),
        1,
        "the USD account kept only its anchor"
    );
}

#[tokio::test]
async fn one_failing_account_does_not_roll_back_the_others() {
    let (app, member) = app().await;
    let mut accounts = Vec::new();
    for name in ["A", "B", "C"] {
        accounts.push(
            insert_account(
                &app,
                &synced_account(member, name, AccountType::Checking, "EUR"),
            )
            .await,
        );
    }
    for account in &accounts {
        anchor(&app, account.id, today(), "100").await;
        book_synced(&app, account.id, days_ago(2), "10", "EUR").await;
    }
    // The middle account's stored snapshot contradicts its ledger: it must be skipped alone.
    snapshots::insert(
        &app.state.db,
        &NewSnapshot::derived(accounts[1].id, days_ago(2), d("999"), d("999")),
        now(),
    )
    .await
    .unwrap();

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(created, 2, "the two consistent accounts were reconstructed");
    assert_eq!(snapshots_of(&app, accounts[0].id).await.len(), 2);
    assert_eq!(
        snapshots_of(&app, accounts[1].id).await,
        vec![
            (days_ago(2).to_string(), d("999"), d("999")),
            (today().to_string(), d("100"), d("100")),
        ],
        "the conflicting account kept its stored rows untouched"
    );
    assert_eq!(snapshots_of(&app, accounts[2].id).await.len(), 2);
}
