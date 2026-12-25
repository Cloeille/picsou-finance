//! Integration tests for the shared history sweep (`ledger::reconstruct`), on both engines:
//! skips, anchor handling, overwrite protection, one-rate FX conversion, per-account failure
//! isolation. The TestApp clock is fixed at 2026-01-15.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Days, NaiveDate, TimeZone, Utc};
use http::StatusCode;
use picsou::db::AsDbHandle;
use picsou::error::AppError;
use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{Account, AccountType, NewTransaction, TransactionType};
use picsou::ledger::reconstruct::{
    self, reconstruct, reconstruct_accounts, reconstruct_member_accounts,
};
use picsou::ledger::snapshots::{self, NewSnapshot};
use picsou::ledger::transactions;
use picsou::testing::TestApp;
use rust_decimal::Decimal;

use super::manual_ledger::{FakePrices, d};

pub(super) fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, 15).unwrap()
}

pub(super) fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 15, 12, 0, 0).unwrap()
}

pub(super) fn days_ago(n: u64) -> NaiveDate {
    today().checked_sub_days(Days::new(n)).unwrap()
}

pub(super) async fn app() -> (TestApp, i64) {
    let app = TestApp::builder().spawn().await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    (app, member)
}

pub(super) fn synced_account(
    member: i64,
    name: &str,
    kind: AccountType,
    currency: &str,
) -> NewAccount {
    let mut account = NewAccount::new(member, name, kind);
    account.is_manual = false;
    account.currency = currency.to_owned();
    // An allow-listed source id (COMPLETE_LEDGER_ID_PREFIXES): the member sweep matches the
    // external id prefix, never the provider label (#1447); unlabelled accounts are skipped.
    account.provider = Some("Revolut".to_owned());
    account.external_account_id =
        Some(format!("revolut_{}", name.to_lowercase().replace(' ', "-")));
    account
}

pub(super) async fn insert_account(app: &TestApp, account: &NewAccount) -> Account {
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

pub(super) async fn anchor(app: &TestApp, account_id: i64, date: NaiveDate, eur: &str) {
    snapshots::insert(
        &app.state.db,
        &NewSnapshot::derived(account_id, date, d(eur), d(eur)),
        now(),
    )
    .await
    .unwrap();
}

pub(super) async fn snapshots_of(
    app: &TestApp,
    account_id: i64,
) -> Vec<(String, Decimal, Decimal)> {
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
        app.state.clock.zone(),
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

#[tokio::test]
async fn mixed_currency_rows_on_a_foreign_account_are_converted_into_account_currency() {
    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "USD", AccountType::Checking, "USD"),
    )
    .await;
    // Anchor = 200 EUR at USD=2.0 EUR/USD -> 100 USD.
    anchor(&app, account.id, today(), "200").await;
    // Day -3: +10 USD (matching account currency).
    book_synced(&app, account.id, days_ago(3), "10", "USD").await;
    // Day -2: -10 EUR on a USD account at USD=2.0 -> -5 USD (NOT -10 USD).
    book_synced(&app, account.id, days_ago(2), "-10", "EUR").await;
    // Day -1: +10 GBP at GBP=4.0 EUR/GBP -> +40 EUR -> +20 USD.
    book_synced(&app, account.id, days_ago(1), "10", "GBP").await;

    let prices = FakePrices::with(&[("USD", "2"), ("GBP", "4")]);
    let mut tx = app.state.db.begin().await.unwrap();
    let created = reconstruct(
        &mut tx.as_handle(),
        &account,
        &prices,
        d("200"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(created, 3);
    assert_eq!(
        snapshots_of(&app, account.id).await,
        vec![
            // End of day -3: 100 - 20 - (-5) = 85 USD -> 170 EUR.
            (days_ago(3).to_string(), d("170"), d("170")),
            // End of day -2: 100 - 20 = 80 USD -> 160 EUR.
            (days_ago(2).to_string(), d("160"), d("160")),
            // End of day -1: 100 USD -> 200 EUR.
            (days_ago(1).to_string(), d("200"), d("200")),
            (today().to_string(), d("200"), d("200")),
        ]
    );
}

#[tokio::test]
async fn intraday_snapshots_reconcile_while_missing_ledger_rows_still_skip() {
    let (app, member) = app().await;
    // Account 1: morning snapshot before mixed-sign same-day movements (+100 and -45 on day -4).
    // Morning balance was 1000, after -45 intraday snapshot was 955, then +100 settled -> EOD 1055.
    // Day -2 has -55 -> today balance 1000.
    let intraday = insert_account(
        &app,
        &synced_account(member, "Intraday", AccountType::Checking, "EUR"),
    )
    .await;
    anchor(&app, intraday.id, days_ago(4), "955").await;
    anchor(&app, intraday.id, today(), "1000").await;
    book_synced(&app, intraday.id, days_ago(4), "-45", "EUR").await;
    book_synced(&app, intraday.id, days_ago(4), "100", "EUR").await;
    book_synced(&app, intraday.id, days_ago(2), "-55", "EUR").await;

    // Account 2: missing -100 movement on day -3 causes day -4 snapshot (1000) to lie outside
    // the valid intraday range [890, 900] -> must be skipped.
    let partial = insert_account(
        &app,
        &synced_account(member, "Partial", AccountType::Checking, "EUR"),
    )
    .await;
    anchor(&app, partial.id, days_ago(4), "1000").await;
    anchor(&app, partial.id, today(), "880").await;
    book_synced(&app, partial.id, days_ago(4), "10", "EUR").await;
    book_synced(&app, partial.id, days_ago(2), "-20", "EUR").await;

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(created, 1);
    assert_eq!(
        snapshots_of(&app, intraday.id).await,
        vec![
            (days_ago(4).to_string(), d("955"), d("955")),
            (days_ago(2).to_string(), d("1000"), d("1000")),
            (today().to_string(), d("1000"), d("1000")),
        ]
    );
    assert_eq!(
        snapshots_of(&app, partial.id).await,
        vec![
            (days_ago(4).to_string(), d("1000"), d("1000")),
            (today().to_string(), d("880"), d("880")),
        ]
    );
}

#[tokio::test]
async fn eur_cash_and_securities_round_derived_values_consistently_across_engines() {
    let (app, member) = app().await;
    let cash_account = insert_account(
        &app,
        &synced_account(member, "EUR", AccountType::Checking, "EUR"),
    )
    .await;
    anchor(&app, cash_account.id, today(), "100").await;
    // Foreign row on an EUR account whose product has > 8 decimal places.
    book_synced(&app, cash_account.id, days_ago(3), "1", "EUR").await;
    book_synced(&app, cash_account.id, days_ago(2), "10.123456", "USD").await;

    let cto = insert_account(
        &app,
        &synced_account(member, "CTO", AccountType::CompteTitres, "EUR"),
    )
    .await;
    anchor(&app, cto.id, today(), "500").await;
    picsou::db::query(
        "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) VALUES ('ACME', $1, $2, now())",
    )
    .bind(days_ago(2))
    .bind(d("123.456789"))
    .execute(&app.state.db)
    .await
    .unwrap();
    let mut buy = NewTransaction::new(cto.id, days_ago(2), "BUY ACME", d("-123.456789"));
    buy.is_manual = false;
    buy.tx_type = Some(TransactionType::Buy);
    buy.ticker = Some("ACME".to_owned());
    buy.quantity = Some(d("1.234567"));
    buy.price_per_unit = Some(d("100.123456"));
    buy.native_currency = "USD".to_owned();
    transactions::insert(&app.state.db, &buy, now())
        .await
        .unwrap();

    let prices = FakePrices::with(&[("USD", "0.91234567")]);
    let mut tx = app.state.db.begin().await.unwrap();
    let c1 = reconstruct(
        &mut tx.as_handle(),
        &cash_account,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    let c2 = reconstruct(
        &mut tx.as_handle(),
        &cto,
        &prices,
        d("500"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(c1, 2);
    assert_eq!(c2, 1);
    // 100 - (10.123456 * 0.91234567 = 9.23609124659252) = 90.76390875340748 -> 90.76390875
    assert_eq!(
        snapshots_of(&app, cash_account.id).await,
        vec![
            (days_ago(3).to_string(), d("90.76390875"), d("90.76390875")),
            (days_ago(2).to_string(), d("100"), d("100")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
    // value: 1.234567 * 123.456789 = 152.415677634263 -> 152.41567763
    // cost:  1.234567 * 100.123456 * 0.91234567 = 112.77424057... -> 112.77424057
    assert_eq!(
        snapshots_of(&app, cto.id).await,
        vec![
            (
                days_ago(2).to_string(),
                d("152.41567763"),
                d("112.77424057")
            ),
            (today().to_string(), d("500"), d("500")),
        ]
    );
}

#[tokio::test]
async fn manual_accounts_manual_annotations_and_unanchored_accounts_are_skipped() {
    let (app, member) = app().await;
    // Manual account must be ignored completely by the sweep.
    let mut manual_acc = NewAccount::new(member, "Manual", AccountType::Checking);
    manual_acc.is_manual = true;
    let manual_acc = insert_account(&app, &manual_acc).await;
    anchor(&app, manual_acc.id, today(), "100").await;
    book_synced(&app, manual_acc.id, days_ago(2), "10", "EUR").await;

    // Synced account without any anchor <= today (only a future snapshot) must be skipped.
    let unanchored = insert_account(
        &app,
        &synced_account(member, "NoAnchor", AccountType::Checking, "EUR"),
    )
    .await;
    anchor(&app, unanchored.id, today() + Days::new(2), "100").await;
    book_synced(&app, unanchored.id, days_ago(2), "10", "EUR").await;

    // Synced account with only a manual annotation row must create nothing.
    let annotated = insert_account(
        &app,
        &synced_account(member, "Annotated", AccountType::Checking, "EUR"),
    )
    .await;
    anchor(&app, annotated.id, today(), "100").await;
    let mut manual_tx = NewTransaction::new(annotated.id, days_ago(2), "Note", d("-50"));
    manual_tx.is_manual = true;
    transactions::insert(&app.state.db, &manual_tx, now())
        .await
        .unwrap();

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(created, 0);
    assert_eq!(snapshots_of(&app, manual_acc.id).await.len(), 1);
    assert_eq!(snapshots_of(&app, unanchored.id).await.len(), 1);
    assert_eq!(snapshots_of(&app, annotated.id).await.len(), 1);
}

#[tokio::test]
async fn non_positive_fx_rate_skips_the_account_without_failing() {
    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "USD", AccountType::Checking, "USD"),
    )
    .await;
    anchor(&app, account.id, today(), "100").await;
    book_synced(&app, account.id, days_ago(2), "-10", "USD").await;

    for bad_rate in ["0", "-1.2"] {
        let prices = FakePrices::with(&[("USD", bad_rate)]);
        let mut tx = app.state.db.begin().await.unwrap();
        let created = reconstruct(
            &mut tx.as_handle(),
            &account,
            &prices,
            d("100"),
            today(),
            now(),
            app.state.clock.zone(),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(created, 0);
    }
    let mut tx = app.state.db.begin().await.unwrap();
    let missing = reconstruct(
        &mut tx.as_handle(),
        &account,
        &FakePrices::default(),
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await;
    assert!(matches!(
        missing,
        Err(AppError::Status { status, ref detail })
            if status == StatusCode::UNPROCESSABLE_ENTITY && detail.contains("USD")
    ));
    tx.rollback().await.unwrap();
    assert_eq!(snapshots_of(&app, account.id).await.len(), 1);
}

#[tokio::test]
async fn member_sweep_uses_civil_today_from_app_timezone() {
    let app = TestApp::builder()
        .env("APP_TIMEZONE", "Europe/Paris")
        .spawn()
        .await;
    // 23:30 UTC on Jan 15 is 00:30 on Jan 16 in Europe/Paris (UTC+1).
    app.clock
        .set(Utc.with_ymd_and_hms(2026, 1, 15, 23, 30, 0).unwrap());
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let account = insert_account(
        &app,
        &synced_account(member, "Paris", AccountType::Checking, "EUR"),
    )
    .await;
    let jan14 = NaiveDate::from_ymd_opt(2026, 1, 14).unwrap();
    let jan16 = NaiveDate::from_ymd_opt(2026, 1, 16).unwrap();
    let jan17 = NaiveDate::from_ymd_opt(2026, 1, 17).unwrap();
    anchor(&app, account.id, jan16, "100").await;
    book_synced(&app, account.id, jan14, "50", "EUR").await;
    book_synced(&app, account.id, jan16, "-20", "EUR").await;
    book_synced(&app, account.id, jan17, "-999", "EUR").await;

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(created, 1);
    assert_eq!(
        snapshots_of(&app, account.id).await,
        vec![
            (jan14.to_string(), d("120"), d("120")),
            (jan16.to_string(), d("100"), d("100")),
        ]
    );
}

pub(super) async fn price(app: &TestApp, ticker: &str, date: NaiveDate, eur: &str) {
    picsou::db::query(
        "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) VALUES ($1, $2, $3, now())",
    )
    .bind(ticker)
    .bind(date)
    .bind(d(eur))
    .execute(&app.state.db)
    .await
    .unwrap();
}

pub(super) async fn trade(
    app: &TestApp,
    account_id: i64,
    date: NaiveDate,
    kind: TransactionType,
    ticker: &str,
    quantity: &str,
    unit_price: &str,
) {
    let mut tx = NewTransaction::new(account_id, date, ticker, d("0"));
    tx.is_manual = false;
    tx.tx_type = Some(kind);
    tx.ticker = Some(ticker.to_owned());
    tx.quantity = Some(d(quantity));
    tx.price_per_unit = Some(d(unit_price));
    transactions::insert(&app.state.db, &tx, now())
        .await
        .unwrap();
}

#[tokio::test]
async fn shares_that_left_without_a_trade_are_not_valued() {
    // A reverse split reaches the ledger as two movements that are neither a purchase nor a
    // sale: the replay buys 1,000 old shares, never sees them leave, sells the 1 new share, and
    // used to value the 999 left over at the new share's price for ever after.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "800").await;
    for day in 1..=3 {
        price(&app, "SPLIT", days_ago(day), "30").await;
        price(&app, "KEPT", days_ago(day), "80").await;
    }
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "SPLIT",
        "1000",
        "0.004",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "KEPT",
        "10",
        "80",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Sell,
        "SPLIT",
        "1",
        "58",
    )
    .await;
    // Today the account holds the kept line only.
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "KEPT".to_owned(),
            quantity: d("10"),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();

    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("800"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Day 3 holds the 1 share that was sold the next day (basis 4 * 1/1000), never the 999.
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(3).to_string(), d("830"), d("800.004")),
            (days_ago(2).to_string(), d("800"), d("800")),
            (days_ago(1).to_string(), d("800"), d("800")),
            (today().to_string(), d("800"), d("800")),
        ]
    );
}

#[tokio::test]
async fn a_settlement_dated_sell_does_not_erase_historical_holdings() {
    // A broker can drop a sold position from live holdings immediately while booking the SELL
    // row with a T+2 settlement date (`today + 2`). Comparing only trades `<= today` against
    // today's holdings would treat the whole sold line as an unrecorded exit and omit it from
    // every reconstructed past day.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "800").await;
    for day in 1..=3 {
        price(&app, "SOLD", days_ago(day), "50").await;
        price(&app, "KEPT", days_ago(day), "80").await;
    }
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "SOLD",
        "4",
        "40",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "KEPT",
        "10",
        "80",
    )
    .await;
    let settlement_day = today() + chrono::Days::new(2);
    trade(
        &app,
        pea.id,
        settlement_day,
        TransactionType::Sell,
        "SOLD",
        "4",
        "50",
    )
    .await;
    // Live holdings already show only KEPT.
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "KEPT".to_owned(),
            quantity: d("10"),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();

    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("800"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Past days still include the 4 SOLD shares (4 * 50 = 200 value, 4 * 40 = 160 basis).
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(3).to_string(), d("1000"), d("960")),
            (days_ago(2).to_string(), d("1000"), d("960")),
            (days_ago(1).to_string(), d("1000"), d("960")),
            (today().to_string(), d("800"), d("800")),
        ]
    );
}

#[tokio::test]
async fn a_settlement_dated_buy_not_yet_in_holdings_does_not_understate_history() {
    // Symmetrically, a pending T+2 BUY not yet reflected in live holdings must not inflate the
    // replayed total and subtract a false excess from historical days.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "800").await;
    for day in 1..=2 {
        price(&app, "KEPT", days_ago(day), "80").await;
    }
    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Buy,
        "KEPT",
        "10",
        "80",
    )
    .await;
    trade(
        &app,
        pea.id,
        today() + chrono::Days::new(2),
        TransactionType::Buy,
        "KEPT",
        "4",
        "80",
    )
    .await;
    // Live holdings still show only the 10 settled shares.
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "KEPT".to_owned(),
            quantity: d("10"),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();

    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("800"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(2).to_string(), d("800"), d("800")),
            (days_ago(1).to_string(), d("800"), d("800")),
            (today().to_string(), d("800"), d("800")),
        ]
    );
}

#[tokio::test]
async fn lines_without_prices_join_the_history_at_todays_value_and_the_cash_stays_out() {
    // Without them the history stopped at the priced lines and the live point stepped up by the
    // unlisted shares and the cash, on the day of the sync.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    picsou::db::query("UPDATE account SET cash_balance = $2 WHERE id = $1")
        .bind(pea.id)
        .bind(d("50"))
        .execute(&app.state.db)
        .await
        .unwrap();
    let pea = accounts::find_by_id(&app.state.db, pea.id)
        .await
        .unwrap()
        .unwrap();
    anchor(&app, pea.id, today(), "1350").await;
    for day in 1..=3 {
        price(&app, "KEPT", days_ago(day), "80").await;
    }
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "KEPT",
        "10",
        "80",
    )
    .await;
    // An unlisted line the ledger first names two days ago (a conversion row: no type, no price).
    let mut converted = NewTransaction::new(pea.id, days_ago(2), "UNLISTED", d("0"));
    converted.is_manual = false;
    converted.ticker = Some("UNLISTED".to_owned());
    converted.quantity = Some(d("100"));
    transactions::insert(&app.state.db, &converted, now())
        .await
        .unwrap();
    for (ticker, quantity, value, buy_in) in [
        ("KEPT", "10", Some("800"), None),
        ("UNLISTED", "100", Some("500"), Some("4")),
    ] {
        picsou::ledger::holdings::insert(
            &app.state.db,
            pea.id,
            &picsou::ledger::model::HoldingDraft {
                ticker: ticker.to_owned(),
                quantity: d(quantity),
                provider_value_eur: value.map(d),
                average_buy_in: buy_in.map(d),
                ..Default::default()
            },
            now(),
        )
        .await
        .unwrap();
    }

    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("1350"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            // The priced line only: the unlisted line is not named yet, and the cash (50 today) is
            // never carried back.
            (days_ago(3).to_string(), d("800"), d("800")),
            // From its first ledger row on, at its reported value and its buy-in basis.
            (days_ago(2).to_string(), d("1300"), d("1200")),
            (days_ago(1).to_string(), d("1300"), d("1200")),
            (today().to_string(), d("1350"), d("1350")),
        ]
    );
}

#[tokio::test]
async fn a_line_without_prices_that_was_bought_is_not_also_a_position_to_price() {
    // Bought through a trade, the unlisted line is also a replayed position; asking it for a price
    // it has none of dropped every day after the purchase, the cash and the priced lines with it.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    picsou::db::query("UPDATE account SET cash_balance = $2 WHERE id = $1")
        .bind(pea.id)
        .bind(d("50"))
        .execute(&app.state.db)
        .await
        .unwrap();
    let pea = accounts::find_by_id(&app.state.db, pea.id)
        .await
        .unwrap()
        .unwrap();
    anchor(&app, pea.id, today(), "1350").await;
    for day in 1..=3 {
        price(&app, "KEPT", days_ago(day), "80").await;
    }
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "KEPT",
        "10",
        "80",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Buy,
        "UNLISTED",
        "100",
        "4",
    )
    .await;
    for (ticker, quantity, value, buy_in) in [
        ("KEPT", "10", "800", None),
        ("UNLISTED", "100", "500", Some("4")),
    ] {
        picsou::ledger::holdings::insert(
            &app.state.db,
            pea.id,
            &picsou::ledger::model::HoldingDraft {
                ticker: ticker.to_owned(),
                quantity: d(quantity),
                provider_value_eur: Some(d(value)),
                average_buy_in: buy_in.map(d),
                ..Default::default()
            },
            now(),
        )
        .await
        .unwrap();
    }

    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("1350"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(3).to_string(), d("800"), d("800")),
            (days_ago(2).to_string(), d("1300"), d("1200")),
            (days_ago(1).to_string(), d("1300"), d("1200")),
            (today().to_string(), d("1350"), d("1350")),
        ]
    );
}

#[tokio::test]
async fn an_unknown_cost_on_a_priced_line_keeps_the_fixed_lines_known_basis() {
    // KEPT was bought without an execution price: its basis is its value (no gain claimed on it),
    // but the unlisted line's buy-in and the cash keep theirs.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    picsou::db::query("UPDATE account SET cash_balance = $2 WHERE id = $1")
        .bind(pea.id)
        .bind(d("50"))
        .execute(&app.state.db)
        .await
        .unwrap();
    let pea = accounts::find_by_id(&app.state.db, pea.id)
        .await
        .unwrap()
        .unwrap();
    anchor(&app, pea.id, today(), "1350").await;
    price(&app, "KEPT", days_ago(1), "80").await;
    let mut buy = NewTransaction::new(pea.id, days_ago(1), "KEPT", d("0"));
    buy.is_manual = false;
    buy.tx_type = Some(TransactionType::Buy);
    buy.ticker = Some("KEPT".to_owned());
    buy.quantity = Some(d("10"));
    transactions::insert(&app.state.db, &buy, now())
        .await
        .unwrap();
    for (ticker, quantity, value, buy_in) in [
        ("KEPT", "10", "800", None),
        ("UNLISTED", "100", "500", Some("4")),
    ] {
        picsou::ledger::holdings::insert(
            &app.state.db,
            pea.id,
            &picsou::ledger::model::HoldingDraft {
                ticker: ticker.to_owned(),
                quantity: d(quantity),
                provider_value_eur: Some(d(value)),
                average_buy_in: buy_in.map(d),
                ..Default::default()
            },
            now(),
        )
        .await
        .unwrap();
    }

    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("1350"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            // 800 (value, unknown cost) + 400 (100 x 4); the cash stays out.
            (days_ago(1).to_string(), d("1300"), d("1200")),
            (today().to_string(), d("1350"), d("1350")),
        ]
    );
}

/// A holding: ticker, quantity, provider value, buy-in, P&L, current price, quote currency.
type Line<'a> = (
    &'a str,
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
);

/// A synced PEA with `cash`, the given holdings (ticker, quantity, provider value, buy-in, P&L,
/// current price, quote currency) and a priced KEPT line bought three days ago (80 every day).
async fn pea_with_lines(app: &TestApp, member: i64, cash: &str, lines: &[Line<'_>]) -> Account {
    let pea = insert_account(app, &synced_account(member, "PEA", AccountType::Pea, "EUR")).await;
    picsou::db::query("UPDATE account SET cash_balance = $2 WHERE id = $1")
        .bind(pea.id)
        .bind(d(cash))
        .execute(&app.state.db)
        .await
        .unwrap();
    for day in 1..=3 {
        price(app, "KEPT", days_ago(day), "80").await;
    }
    trade(
        app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "KEPT",
        "10",
        "80",
    )
    .await;
    for (ticker, quantity, value, buy_in, pnl, current, currency) in lines {
        picsou::ledger::holdings::insert(
            &app.state.db,
            pea.id,
            &picsou::ledger::model::HoldingDraft {
                ticker: (*ticker).to_owned(),
                quantity: d(quantity),
                provider_value_eur: value.map(d),
                average_buy_in: buy_in.map(d),
                provider_pnl_eur: pnl.map(d),
                current_price: current.map(d),
                quote_currency: currency.map(str::to_owned),
                ..Default::default()
            },
            now(),
        )
        .await
        .unwrap();
    }
    accounts::find_by_id(&app.state.db, pea.id)
        .await
        .unwrap()
        .unwrap()
}

async fn rebuilt(app: &TestApp, pea: &Account) -> Vec<(String, Decimal, Decimal)> {
    anchor(app, pea.id, today(), "1000").await;
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        pea,
        &prices,
        d("1000"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    snapshots_of(app, pea.id).await
}

#[tokio::test]
async fn a_fixed_lines_basis_falls_back_to_value_minus_reported_pnl() {
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[
            ("KEPT", "10", Some("800"), None, None, None, None),
            // No buy-in, but the provider reports a 100 gain: basis 400, as the live valuation.
            (
                "UNLISTED",
                "100",
                Some("500"),
                None,
                Some("100"),
                None,
                None,
            ),
        ],
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history[0], (days_ago(3).to_string(), d("1300"), d("1200")));
}

#[tokio::test]
async fn a_fixed_line_without_a_provider_value_uses_its_price_in_euros_only() {
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[
            ("KEPT", "10", Some("800"), None, None, None, None),
            (
                "UNLISTED_EUR",
                "10",
                None,
                None,
                None,
                Some("5"),
                Some("EUR"),
            ),
            // Quoted in dollars with no EUR value: no figure to count, left out.
            (
                "UNLISTED_USD",
                "10",
                None,
                None,
                None,
                Some("7"),
                Some("USD"),
            ),
        ],
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history[0], (days_ago(3).to_string(), d("850"), d("850")));
}

#[tokio::test]
async fn a_listed_line_priced_only_today_is_not_frozen_at_its_value() {
    // LISTED has a live quote for today but none over the replay window: it is a priced line
    // whose history is missing, not an unlisted one, so its days stay holes for a later sync.
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[
            ("KEPT", "10", Some("800"), None, None, None, None),
            ("LISTED", "5", Some("500"), None, None, None, None),
        ],
    )
    .await;
    price(&app, "LISTED", today(), "100").await;
    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Buy,
        "LISTED",
        "5",
        "90",
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    assert_eq!(
        history,
        vec![
            (days_ago(3).to_string(), d("800"), d("800")),
            (today().to_string(), d("1000"), d("1000")),
        ]
    );
}

#[tokio::test]
async fn no_price_at_all_over_the_replay_draws_nothing_rather_than_flat_days() {
    // A failed backfill: drawing the unlisted line and the cash alone would write days a later
    // sync could never correct.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    picsou::db::query("UPDATE account SET cash_balance = 50 WHERE id = $1")
        .bind(pea.id)
        .execute(&app.state.db)
        .await
        .unwrap();
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "KEPT",
        "10",
        "80",
    )
    .await;
    // KEPT is a listed line (it has today's quote), yet nothing over the replay window.
    price(&app, "KEPT", today(), "80").await;
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "UNLISTED".to_owned(),
            quantity: d("100"),
            provider_value_eur: Some(d("500")),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();
    let pea = accounts::find_by_id(&app.state.db, pea.id)
        .await
        .unwrap()
        .unwrap();
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history, vec![(today().to_string(), d("1000"), d("1000"))]);
}

#[tokio::test]
async fn a_fixed_lines_basis_prefers_the_providers_cost_as_the_live_valuation_does() {
    // Both a buy-in and a reported P&L: value minus P&L wins (valuation::cost_basis_of).
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[
            ("KEPT", "10", Some("800"), None, None, None, None),
            (
                "UNLISTED",
                "10",
                Some("1200"),
                Some("95"),
                Some("200"),
                None,
                None,
            ),
        ],
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history[0], (days_ago(3).to_string(), d("2000"), d("1800")));
}

#[tokio::test]
async fn empty_price_snapshot_writes_nothing_for_the_range() {
    // With an empty price_snapshot (e.g. first sync when backfill failed), listed holdings are
    // indistinguishable from unlisted ones: drawing them at provider_value_eur would permanently
    // freeze a flat year of DERIVED rows that a later sync could never overwrite.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(365),
        TransactionType::Buy,
        "CW8.PA",
        "100",
        "50",
    )
    .await;
    holding_line(&app, pea.id, "CW8.PA", "100", "5000", None).await;
    let pea = accounts::find_by_id(&app.state.db, pea.id)
        .await
        .unwrap()
        .unwrap();
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history, vec![(today().to_string(), d("1000"), d("1000"))]);
}

#[tokio::test]
async fn a_priced_line_is_recognised_whatever_the_case_of_its_holding_ticker() {
    // The line says "listed.pa", the prices are stored under "LISTED.PA": still a priced line,
    // so its missing days stay holes rather than a frozen value.
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[
            ("KEPT", "10", Some("800"), None, None, None, None),
            ("listed.pa", "5", Some("500"), None, None, None, None),
        ],
    )
    .await;
    price(&app, "LISTED.PA", today(), "100").await;
    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Buy,
        "listed.pa",
        "5",
        "90",
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    assert_eq!(
        history,
        vec![
            (days_ago(3).to_string(), d("800"), d("800")),
            (today().to_string(), d("1000"), d("1000")),
        ]
    );
}

#[tokio::test]
async fn an_unpriced_line_built_up_by_trades_counts_the_shares_held_each_day() {
    // 10 shares, then 90 more: before the second purchase a tenth of today's line was held.
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[
            ("KEPT", "10", Some("800"), None, None, None, None),
            ("UNLISTED", "100", Some("1000"), Some("8"), None, None, None),
        ],
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "UNLISTED",
        "10",
        "8",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(1),
        TransactionType::Buy,
        "UNLISTED",
        "90",
        "8",
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history[0], (days_ago(3).to_string(), d("900"), d("880")));
    assert_eq!(history[2], (days_ago(1).to_string(), d("1800"), d("1600")));
}

async fn holding_line(
    app: &TestApp,
    account_id: i64,
    ticker: &str,
    quantity: &str,
    value: &str,
    isin: Option<&str>,
) {
    picsou::ledger::holdings::insert(
        &app.state.db,
        account_id,
        &picsou::ledger::model::HoldingDraft {
            ticker: ticker.to_owned(),
            isin: isin.map(str::to_owned),
            quantity: d(quantity),
            provider_value_eur: Some(d(value)),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn a_line_priced_under_its_isin_is_not_frozen_at_its_value() {
    // XYZ has no price under its ticker but has one under its ISIN (#702): a priced line, left out
    // as any untraded priced line is, not drawn flat at its value.
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[("KEPT", "10", Some("800"), None, None, None, None)],
    )
    .await;
    holding_line(&app, pea.id, "XYZ", "5", "500", Some("FR0000000009")).await;
    price(&app, "FR0000000009", today(), "100").await;
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history[0], (days_ago(3).to_string(), d("800"), d("800")));
}

#[tokio::test]
async fn a_sold_out_line_that_was_never_priced_does_not_hold_the_history_back() {
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[("KEPT", "10", Some("800"), None, None, None, None)],
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "GONE",
        "10",
        "5",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Sell,
        "GONE",
        "10",
        "5",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Buy,
        "UNLISTED",
        "100",
        "4",
    )
    .await;
    holding_line(&app, pea.id, "UNLISTED", "100", "500", None).await;
    let pea = accounts::find_by_id(&app.state.db, pea.id)
        .await
        .unwrap()
        .unwrap();
    let history = rebuilt(&app, &pea).await;
    // Day -3 is skipped (GONE is held without a price); once GONE is sold out, day -2 and day -1
    // draw KEPT (800) + UNLISTED (500).
    assert_eq!(history[0], (days_ago(2).to_string(), d("1300"), d("1300")));
    assert_eq!(history[1], (days_ago(1).to_string(), d("1300"), d("1300")));
}

#[tokio::test]
async fn a_traded_unpriced_line_counts_nothing_before_its_first_trade() {
    // A dividend row names the line before it is bought: the line still counts from its purchase.
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[("KEPT", "10", Some("800"), None, None, None, None)],
    )
    .await;
    holding_line(&app, pea.id, "UNLISTED", "100", "500", None).await;
    let mut dividend = NewTransaction::new(pea.id, days_ago(3), "DIVIDEND", d("5"));
    dividend.is_manual = false;
    dividend.tx_type = Some(TransactionType::Dividend);
    dividend.ticker = Some("UNLISTED".to_owned());
    transactions::insert(&app.state.db, &dividend, now())
        .await
        .unwrap();
    trade(
        &app,
        pea.id,
        days_ago(1),
        TransactionType::Buy,
        "UNLISTED",
        "100",
        "5",
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history[0], (days_ago(3).to_string(), d("800"), d("800")));
    assert_eq!(history[1], (days_ago(2).to_string(), d("800"), d("800")));
    assert_eq!(history[2], (days_ago(1).to_string(), d("1300"), d("1300")));
}

#[tokio::test]
async fn two_unpriced_holdings_of_one_ticker_in_two_spellings_are_one_line() {
    // The same ticker in two spellings (the unique key is case-sensitive): 5 + 1 shares held
    // today (600); 1 share bought first, then 5: one sixth of the line before.
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[("KEPT", "10", Some("800"), None, None, None, None)],
    )
    .await;
    holding_line(&app, pea.id, "ABC", "5", "500", None).await;
    holding_line(&app, pea.id, "abc", "1", "100", None).await;
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "ABC",
        "1",
        "100",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(1),
        TransactionType::Buy,
        "ABC",
        "5",
        "100",
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history[0], (days_ago(3).to_string(), d("900"), d("900")));
    assert_eq!(history[2], (days_ago(1).to_string(), d("1400"), d("1400")));
}

#[tokio::test]
async fn an_anchor_older_than_the_holdings_sync_carries_no_fixed_line_back() {
    // The holdings were synced after the anchor (the member sweep can anchor on an older
    // snapshot): today's unpriced lines do not describe that anchor's days.
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[("KEPT", "10", Some("800"), None, None, None, None)],
    )
    .await;
    holding_line(&app, pea.id, "UNLISTED", "100", "500", None).await;
    picsou::db::query("UPDATE account SET last_synced_at = $2 WHERE id = $1")
        .bind(pea.id)
        .bind(now() + chrono::Days::new(2))
        .execute(&app.state.db)
        .await
        .unwrap();
    let pea = accounts::find_by_id(&app.state.db, pea.id)
        .await
        .unwrap()
        .unwrap();
    let history = rebuilt(&app, &pea).await;
    assert_eq!(history[0], (days_ago(3).to_string(), d("800"), d("800")));
}

#[tokio::test]
async fn a_traded_unpriced_line_subtracts_unrecorded_exits_instead_of_capping() {
    // 100 shares bought on day -3, an unrecorded 1-for-10 reverse split leaves 10 (excess 90),
    // then 10 new shares bought on day -1 -> today holds 20 shares (2000 value, 1600 basis).
    // Capping at today's 20 shares with `.min()` would value all 20 shares on day -3 and -2;
    // subtracting the excess (90) leaves the 10 surviving shares (half of today's line).
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[
            ("KEPT", "10", Some("800"), None, None, None, None),
            ("UNLISTED", "20", Some("2000"), Some("80"), None, None, None),
        ],
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "UNLISTED",
        "100",
        "8",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(1),
        TransactionType::Buy,
        "UNLISTED",
        "10",
        "80",
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    // Day -3 and -2: KEPT (800/800) + 10/20 of UNLISTED (1000/800) = 1800/1600.
    assert_eq!(history[0], (days_ago(3).to_string(), d("1800"), d("1600")));
    assert_eq!(history[1], (days_ago(2).to_string(), d("1800"), d("1600")));
    // Day -1: KEPT (800/800) + 20/20 of UNLISTED (2000/1600) = 2800/2400.
    assert_eq!(history[2], (days_ago(1).to_string(), d("2800"), d("2400")));
}

#[tokio::test]
async fn a_partially_sold_unpriced_line_is_not_capped_at_todays_quantity() {
    // 100 shares bought on day -3, 80 sold on day -2 -> today holds 20 shares (200 value, 160
    // basis), excess = 0. On day -3 all 100 shares were held (5x today's line = 1000/800).
    let (app, member) = app().await;
    let pea = pea_with_lines(
        &app,
        member,
        "0",
        &[
            ("KEPT", "10", Some("800"), None, None, None, None),
            ("UNLISTED", "20", Some("200"), Some("8"), None, None, None),
        ],
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "UNLISTED",
        "100",
        "8",
    )
    .await;
    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Sell,
        "UNLISTED",
        "80",
        "10",
    )
    .await;
    let history = rebuilt(&app, &pea).await;
    // Day -3: KEPT (800/800) + 100/20 of UNLISTED (1000/800) = 1800/1600.
    assert_eq!(history[0], (days_ago(3).to_string(), d("1800"), d("1600")));
    // Day -2 and -1: KEPT (800/800) + 20/20 of UNLISTED (200/160) = 1000/960.
    assert_eq!(history[1], (days_ago(2).to_string(), d("1000"), d("960")));
    assert_eq!(history[2], (days_ago(1).to_string(), d("1000"), d("960")));
}

#[tokio::test]
async fn last_synced_at_comparison_uses_the_application_timezone_around_midnight() {
    let (app, member) = app().await;

    // 1) East of UTC (Europe/Paris, UTC+1): synced at 2026-01-15T23:30:00Z = 2026-01-16 00:30
    // local. An anchor on 2026-01-15 is older than the sync's local date (Jan 16), so fixed lines
    // must NOT be carried back (comparing against UTC date Jan 15 would wrongly include them).
    let paris_pea = pea_with_lines(
        &app,
        member,
        "0",
        &[("KEPT", "10", Some("800"), None, None, None, None)],
    )
    .await;
    holding_line(&app, paris_pea.id, "UNLISTED", "100", "500", None).await;
    let paris_synced = Utc.with_ymd_and_hms(2026, 1, 15, 23, 30, 0).unwrap();
    picsou::db::query("UPDATE account SET last_synced_at = $2 WHERE id = $1")
        .bind(paris_pea.id)
        .bind(paris_synced)
        .execute(&app.state.db)
        .await
        .unwrap();
    let paris_pea = accounts::find_by_id(&app.state.db, paris_pea.id)
        .await
        .unwrap()
        .unwrap();
    anchor(&app, paris_pea.id, today(), "800").await;
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &paris_pea,
        &prices,
        d("800"),
        today(),
        paris_synced,
        chrono_tz::Europe::Paris,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        snapshots_of(&app, paris_pea.id).await[0],
        (days_ago(3).to_string(), d("800"), d("800"))
    );

    // 2) West of UTC (America/New_York, UTC-5): synced at 2026-01-16T01:00:00Z = 2026-01-15 20:00
    // local. An anchor on 2026-01-15 matches the sync's local date (Jan 15), so fixed lines MUST
    // be carried back (comparing against UTC date Jan 16 would wrongly exclude them).
    let ny_pea = insert_account(
        &app,
        &synced_account(member, "PEA NY", AccountType::Pea, "EUR"),
    )
    .await;
    trade(
        &app,
        ny_pea.id,
        days_ago(3),
        TransactionType::Buy,
        "KEPT",
        "10",
        "80",
    )
    .await;
    holding_line(&app, ny_pea.id, "KEPT", "10", "800", None).await;
    holding_line(&app, ny_pea.id, "UNLISTED", "100", "500", None).await;
    let ny_synced = Utc.with_ymd_and_hms(2026, 1, 16, 1, 0, 0).unwrap();
    picsou::db::query("UPDATE account SET last_synced_at = $2 WHERE id = $1")
        .bind(ny_pea.id)
        .bind(ny_synced)
        .execute(&app.state.db)
        .await
        .unwrap();
    let ny_pea = accounts::find_by_id(&app.state.db, ny_pea.id)
        .await
        .unwrap()
        .unwrap();
    anchor(&app, ny_pea.id, today(), "1300").await;
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &ny_pea,
        &prices,
        d("1300"),
        today(),
        ny_synced,
        chrono_tz::America::New_York,
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        snapshots_of(&app, ny_pea.id).await[0],
        (days_ago(3).to_string(), d("1300"), d("1300"))
    );
}

/// A synced row: a trade when `kind` is set, else an untyped zero-amount conversion movement
/// (`type = "Echange"`, as Fortuneo reports exchanges).
pub(super) async fn movement(
    app: &TestApp,
    account_id: i64,
    date: NaiveDate,
    kind: Option<TransactionType>,
    ticker: &str,
    quantity: &str,
) {
    let mut tx = NewTransaction::new(account_id, date, ticker, d("0"));
    tx.is_manual = false;
    tx.tx_type = kind;
    tx.kind = kind.is_none().then(|| "Echange".to_owned());
    tx.ticker = Some(ticker.to_owned());
    tx.quantity = Some(d(quantity));
    tx.price_per_unit = kind.map(|_| d("10"));
    transactions::insert(&app.state.db, &tx, now())
        .await
        .unwrap();
}

/// A PEA holding 5 OLD bought four days ago (priced 10 every day), then the untyped movements
/// `moves` two days ago; returns the reconstructed history.
async fn history_after(
    moves: &[(&str, &str)],
    new_priced: bool,
) -> Vec<(String, Decimal, Decimal)> {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    for day in 1..=4 {
        price(&app, "OLD", days_ago(day), "10").await;
        if new_priced {
            price(&app, "NEW", days_ago(day), "20").await;
        }
    }
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    for (ticker, quantity) in moves {
        movement(&app, pea.id, days_ago(2), None, ticker, quantity).await;
    }
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    snapshots_of(&app, pea.id).await
}

#[tokio::test]
async fn a_conversion_into_a_line_without_prices_ends_the_old_line_on_its_day() {
    let history = history_after(&[("OLD", "5"), ("NEW", "5")], false).await;
    // OLD until the day before the conversion; from then on nothing the replay can value.
    assert_eq!(
        history,
        vec![
            (days_ago(4).to_string(), d("50"), d("50")),
            (days_ago(3).to_string(), d("50"), d("50")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}

#[tokio::test]
async fn a_conversion_into_a_priced_line_carries_on_under_the_new_ticker() {
    let history = history_after(&[("OLD", "5"), ("NEW", "5")], true).await;
    assert_eq!(
        history,
        vec![
            (days_ago(4).to_string(), d("50"), d("50")),
            (days_ago(3).to_string(), d("50"), d("50")),
            // No execution price on the new line: its basis is unknown, so no gain is claimed.
            (days_ago(2).to_string(), d("100"), d("100")),
            (days_ago(1).to_string(), d("100"), d("100")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}

#[tokio::test]
async fn movements_that_are_not_an_unambiguous_conversion_change_nothing() {
    let unchanged = vec![
        (days_ago(4).to_string(), d("50"), d("50")),
        (days_ago(3).to_string(), d("50"), d("50")),
        (days_ago(2).to_string(), d("50"), d("50")),
        (days_ago(1).to_string(), d("50"), d("50")),
        (today().to_string(), d("100"), d("100")),
    ];
    for moves in [
        // The same ticker out and in, the same count: a change of form.
        vec![("OLD", "5"), ("OLD", "5")],
        // The same ticker twice, neither count the position.
        vec![("OLD", "4"), ("OLD", "1")],
        // An "out" that is not the whole position: a restructuring the ledger only partly shows.
        vec![("OLD", "4"), ("NEW", "4")],
        // The whole position out, but nothing in: not a conversion.
        vec![("OLD", "5")],
    ] {
        assert_eq!(history_after(&moves, true).await, unchanged, "{moves:?}");
    }
}

#[tokio::test]
async fn an_old_conversion_still_carries_on_under_a_new_line_priced_only_back_then() {
    // The new line's prices all predate the last year, but cover the time it is held: the
    // conversion still buys it.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    for day in 497..=500 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "NEW", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(500),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    movement(&app, pea.id, days_ago(499), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(499), None, "NEW", "5").await;
    // Sold two days later, at the price of the day: held, and priced, only until then.
    trade(
        &app,
        pea.id,
        days_ago(497),
        TransactionType::Sell,
        "NEW",
        "5",
        "20",
    )
    .await;
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let history = snapshots_of(&app, pea.id).await;
    assert_eq!(
        &history[..3],
        &[
            (days_ago(500).to_string(), d("50"), d("50")),
            (days_ago(499).to_string(), d("100"), d("100")),
            (days_ago(498).to_string(), d("100"), d("100")),
        ]
    );
    // Sold on day 497: nothing held from then on.
    assert_eq!(history[3].0, today().to_string());
}

#[tokio::test]
async fn a_new_line_priced_only_before_the_conversion_is_not_bought() {
    // Bought, it would be held with no price on every later day and blank them all.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    for day in 1..=4 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "KEPT", days_ago(day), "20").await;
    }
    price(&app, "NEW", days_ago(4), "20").await;
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "KEPT",
        "1",
    )
    .await;
    movement(&app, pea.id, days_ago(2), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(2), None, "NEW", "5").await;
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            // Both bought at 10 a share: 5 OLD + 1 KEPT cost 60.
            (days_ago(4).to_string(), d("70"), d("60")),
            (days_ago(3).to_string(), d("70"), d("60")),
            // The old line ends; the other line keeps being drawn.
            (days_ago(2).to_string(), d("20"), d("10")),
            (days_ago(1).to_string(), d("20"), d("10")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}

/// The first sync of a zloty account finds no exchange rate, the next day's finds one.
#[tokio::test]
async fn a_foreign_account_first_synced_without_a_rate_gets_its_past_once_there_is_one() {
    use picsou::ledger::valuation::{SnapshotContext, upsert_synced_snapshot};

    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "PLN", AccountType::Checking, "PLN"),
    )
    .await;
    book_synced(&app, account.id, days_ago(5), "-100", "PLN").await;

    let no_rate = FakePrices::with(&[]);
    let with_rate = FakePrices::with(&[("PLN", "0.25")]);
    // The bank says 5,000 zlotys on both days, which are 1,250 euros.
    for (prices, day) in [(&no_rate, days_ago(1)), (&with_rate, today())] {
        let mut tx = app.state.db.begin().await.unwrap();
        let ctx = SnapshotContext {
            prices,
            today: day,
            now: now(),
        };
        upsert_synced_snapshot(&mut tx.as_handle(), &ctx, &account, d("5000"), day)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &account,
        &with_rate,
        d("1250"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let curve = snapshots_of(&app, account.id).await;
    let past = curve
        .iter()
        .find(|(date, _, _)| *date == days_ago(5).to_string());
    assert_eq!(
        past.map(|(_, balance, _)| *balance),
        Some(d("1250")),
        "the day of the operation is drawn once the rate is known: {curve:?}"
    );
}

#[tokio::test]
async fn a_converted_line_held_today_is_not_taken_off_before_its_conversion() {
    // The account holds the new line today and not the old one: the holdings anchor must count
    // the conversion's sale, or it takes the old line off every day, before the conversion too.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    for day in 1..=4 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "NEW", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    movement(&app, pea.id, days_ago(2), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(2), None, "NEW", "5").await;
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "NEW".to_owned(),
            quantity: d("5"),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(4).to_string(), d("50"), d("50")),
            (days_ago(3).to_string(), d("50"), d("50")),
            (days_ago(2).to_string(), d("100"), d("100")),
            (days_ago(1).to_string(), d("100"), d("100")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}

/// A PEA holding 5 OLD and 1 KEPT (both priced every day of the last four), OLD converted into
/// NEW two days ago; `new_prices` are the days NEW is priced on. Returns the history.
async fn converted_next_to_a_kept_line(
    new_prices: &[NaiveDate],
) -> Vec<(String, Decimal, Decimal)> {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    for day in 1..=4 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "KEPT", days_ago(day), "20").await;
    }
    for day in new_prices {
        price(&app, "NEW", *day, "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "KEPT",
        "1",
    )
    .await;
    movement(&app, pea.id, days_ago(2), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(2), None, "NEW", "5").await;
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    snapshots_of(&app, pea.id).await
}

/// OLD until the conversion, then KEPT alone: the new line is not bought, and the days after the
/// conversion are still drawn for the line kept.
fn kept_line_carries_on() -> Vec<(String, Decimal, Decimal)> {
    vec![
        (days_ago(4).to_string(), d("70"), d("60")),
        (days_ago(3).to_string(), d("70"), d("60")),
        (days_ago(2).to_string(), d("20"), d("10")),
        (days_ago(1).to_string(), d("20"), d("10")),
        (today().to_string(), d("100"), d("100")),
    ]
}

#[tokio::test]
async fn a_new_line_priced_only_today_is_not_bought() {
    // Today's live quote is outside the replay, which stops the day before the anchor.
    assert_eq!(
        converted_next_to_a_kept_line(&[today()]).await,
        kept_line_carries_on()
    );
}

#[tokio::test]
async fn a_new_line_whose_prices_stop_while_held_is_not_bought() {
    // NEW is priced on the conversion day only, then held nine more days without a price (longer
    // than the week a series may miss): bought, it would blank those days for the whole account.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    for day in 1..=12 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "KEPT", days_ago(day), "20").await;
    }
    price(&app, "NEW", days_ago(10), "20").await;
    movement(
        &app,
        pea.id,
        days_ago(12),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(12),
        Some(TransactionType::Buy),
        "KEPT",
        "1",
    )
    .await;
    movement(&app, pea.id, days_ago(10), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(10), None, "NEW", "5").await;
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let history = snapshots_of(&app, pea.id).await;
    // Every day is still drawn: OLD and KEPT before the conversion, KEPT alone after it.
    assert_eq!(history.len(), 13);
    assert_eq!(history[1], (days_ago(11).to_string(), d("70"), d("60")));
    assert_eq!(history[2], (days_ago(10).to_string(), d("20"), d("10")));
    assert_eq!(history[11], (days_ago(1).to_string(), d("20"), d("10")));
}

#[tokio::test]
async fn a_same_day_sale_ordered_before_the_conversion_does_not_poison_later_purchases() {
    // A sale of NEW on the conversion day is replayed before the synthetic purchase: the position
    // goes below zero, then back to zero with an unknown basis. A later priced purchase must start
    // from a known basis again.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    for day in 1..=4 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "NEW", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    movement(&app, pea.id, days_ago(2), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(2), None, "NEW", "5").await;
    movement(
        &app,
        pea.id,
        days_ago(2),
        Some(TransactionType::Sell),
        "NEW",
        "5",
    )
    .await;
    // Bought at 10 a share (the helper's execution price): basis 20.
    movement(
        &app,
        pea.id,
        days_ago(1),
        Some(TransactionType::Buy),
        "NEW",
        "2",
    )
    .await;
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let history = snapshots_of(&app, pea.id).await;
    assert_eq!(
        history
            .iter()
            .find(|(day, ..)| *day == days_ago(1).to_string()),
        Some(&(days_ago(1).to_string(), d("40"), d("20")))
    );
}

async fn rebuild(app: &TestApp, pea: &Account) -> Vec<(String, Decimal, Decimal)> {
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        pea,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    snapshots_of(app, pea.id).await
}

pub(super) async fn hold_today(app: &TestApp, account_id: i64, ticker: &str, quantity: &str) {
    picsou::ledger::holdings::insert(
        &app.state.db,
        account_id,
        &picsou::ledger::model::HoldingDraft {
            ticker: ticker.to_owned(),
            quantity: d(quantity),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();
}

/// A PEA with 5 OLD and 1 KEPT bought `bought` days ago, both priced (10 and 20) every day since.
async fn old_and_kept(bought: u64) -> (TestApp, Account) {
    old_and_kept_paid(bought, "10").await
}

/// The same, KEPT bought at `kept_paid`.
async fn old_and_kept_paid(bought: u64, kept_paid: &str) -> (TestApp, Account) {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    for day in 1..=bought {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "KEPT", days_ago(day), "20").await;
    }
    for (ticker, quantity, paid) in [("OLD", "5", "10"), ("KEPT", "1", kept_paid)] {
        trade(
            &app,
            pea.id,
            days_ago(bought),
            TransactionType::Buy,
            ticker,
            quantity,
            paid,
        )
        .await;
    }
    (app, pea)
}

#[tokio::test]
async fn a_conversion_on_the_anchor_day_is_not_read_as_shares_gone_without_a_trade() {
    // OLD becomes NEW today: today's holdings show NEW, and the anchor must count OLD's sale, or
    // OLD is taken off every earlier day.
    let (app, pea) = old_and_kept(4).await;
    movement(&app, pea.id, today(), None, "OLD", "5").await;
    movement(&app, pea.id, today(), None, "NEW", "5").await;
    hold_today(&app, pea.id, "NEW", "5").await;
    hold_today(&app, pea.id, "KEPT", "1").await;
    let history = rebuild(&app, &pea).await;
    for day in 1..=4 {
        assert_eq!(
            history[4 - day as usize],
            (days_ago(day).to_string(), d("70"), d("60")),
            "OLD still held {day} day(s) ago"
        );
    }
}

#[tokio::test]
async fn a_partial_sale_does_not_end_the_time_a_converted_line_must_be_priced() {
    // NEW is priced from the conversion until nine days ago, and one share of five is sold eight
    // days ago: four are still held, unpriced, for eight days afterwards. Bought, the line would
    // blank those days for the whole account.
    let (app, pea) = old_and_kept(12).await;
    movement(&app, pea.id, days_ago(10), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(10), None, "NEW", "5").await;
    for day in 9..=10 {
        price(&app, "NEW", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(8),
        Some(TransactionType::Sell),
        "NEW",
        "1",
    )
    .await;
    let history = rebuild(&app, &pea).await;
    // Every day is still drawn: KEPT alone after the conversion.
    assert_eq!(history.len(), 13);
    assert_eq!(history[2], (days_ago(10).to_string(), d("20"), d("10")));
    assert_eq!(history[11], (days_ago(1).to_string(), d("20"), d("10")));
}

/// The reconstructed value on the day `day` days ago, if drawn.
fn value_on(history: &[(String, Decimal, Decimal)], day: u64) -> Option<Decimal> {
    history
        .iter()
        .find(|(date, _, _)| *date == days_ago(day).to_string())
        .map(|(_, value, _)| *value)
}

#[tokio::test]
async fn a_line_converted_again_later_is_priced_only_until_that_conversion() {
    // OLD becomes MID 25 days ago, MID becomes NEW 15 days ago. MID is priced only while held,
    // its last price 14 days before the end: its window must end at the second conversion.
    let (app, pea) = old_and_kept(30).await;
    movement(&app, pea.id, days_ago(25), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(25), None, "MID", "5").await;
    movement(&app, pea.id, days_ago(15), None, "MID", "5").await;
    movement(&app, pea.id, days_ago(15), None, "NEW", "5").await;
    for day in 15..=25 {
        price(&app, "MID", days_ago(day), "20").await;
    }
    for day in 1..=15 {
        price(&app, "NEW", days_ago(day), "30").await;
    }
    let history = rebuild(&app, &pea).await;
    assert_eq!(value_on(&history, 26), Some(d("70")), "OLD and KEPT");
    assert_eq!(value_on(&history, 20), Some(d("120")), "MID and KEPT");
    assert_eq!(value_on(&history, 2), Some(d("170")), "NEW and KEPT");
}

#[tokio::test]
async fn a_later_conversion_into_the_same_line_counts_in_its_holding() {
    // OLD becomes 5 MID 25 days ago, KEPT becomes 2 more MID 20 days ago, and the 7 MID become
    // NEW 15 days ago: MID is held until then, its 7 shares going out whole. KEPT, which leaves,
    // was bought at the price of its day.
    let (app, pea) = old_and_kept_paid(30, "20").await;
    movement(&app, pea.id, days_ago(25), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(25), None, "MID", "5").await;
    movement(&app, pea.id, days_ago(20), None, "KEPT", "1").await;
    movement(&app, pea.id, days_ago(20), None, "MID", "2").await;
    movement(&app, pea.id, days_ago(15), None, "MID", "7").await;
    movement(&app, pea.id, days_ago(15), None, "NEW", "7").await;
    for day in 15..=25 {
        price(&app, "MID", days_ago(day), "20").await;
    }
    for day in 1..=15 {
        price(&app, "NEW", days_ago(day), "30").await;
    }
    let history = rebuild(&app, &pea).await;
    assert_eq!(value_on(&history, 22), Some(d("120")), "5 MID and KEPT");
    assert_eq!(value_on(&history, 17), Some(d("140")), "7 MID");
    assert_eq!(value_on(&history, 2), Some(d("210")), "7 NEW");
}

#[tokio::test]
async fn an_ambiguous_later_day_does_not_end_a_converted_lines_holding() {
    // OLD becomes MID 25 days ago. Fifteen days ago MID and KEPT both go out whole while NEW comes
    // in: ambiguous, not read, so MID stays held, unpriced for the last 14 days. Bought, it would
    // blank them for the whole account; it is not, and KEPT carries on alone.
    let (app, pea) = old_and_kept(30).await;
    movement(&app, pea.id, days_ago(25), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(25), None, "MID", "5").await;
    movement(&app, pea.id, days_ago(15), None, "MID", "5").await;
    movement(&app, pea.id, days_ago(15), None, "KEPT", "1").await;
    movement(&app, pea.id, days_ago(15), None, "NEW", "5").await;
    for day in 15..=25 {
        price(&app, "MID", days_ago(day), "20").await;
    }
    for day in 1..=15 {
        price(&app, "NEW", days_ago(day), "30").await;
    }
    let history = rebuild(&app, &pea).await;
    assert_eq!(value_on(&history, 20), Some(d("20")), "KEPT alone");
    assert_eq!(value_on(&history, 5), Some(d("20")), "KEPT alone");
}

#[tokio::test]
async fn unsigned_outflows_on_the_same_day_are_not_misread_as_a_conversion() {
    // Fortuneo reports untyped movement quantities without a sign: transferring out all 10 A and
    // 6 of 10 B on the same day must not turn B's +6 outflow into a synthetic BUY (which would
    // push B's excess to 12 and wipe B from every earlier day).
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "80").await;
    for day in 1..=4 {
        price(&app, "AAA", days_ago(day), "10").await;
        price(&app, "BBB", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "AAA",
        "10",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "BBB",
        "10",
    )
    .await;
    labelled_movement(
        &app,
        pea.id,
        days_ago(2),
        Some("Transfert sortant"),
        "AAA",
        "10",
    )
    .await;
    labelled_movement(
        &app,
        pea.id,
        days_ago(2),
        Some("Transfert sortant"),
        "BBB",
        "6",
    )
    .await;
    hold_today(&app, pea.id, "BBB", "4").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(
        history,
        vec![
            (days_ago(4).to_string(), d("80"), d("40")),
            (days_ago(3).to_string(), d("80"), d("40")),
            (days_ago(2).to_string(), d("80"), d("40")),
            (days_ago(1).to_string(), d("80"), d("40")),
            (today().to_string(), d("80"), d("80")),
        ]
    );
}

#[tokio::test]
async fn an_unsigned_inflow_matching_held_shares_is_not_misread_as_a_conversion_exit() {
    // A 1-for-1 bonus share or doubling split reported without a sign (+10 A on 10 held A) on the
    // same day as another untyped movement (+2 B) must not be read as a full exit of A when live
    // holdings still show 20 A today.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "440").await;
    for day in 1..=4 {
        price(&app, "AAA", days_ago(day), "10").await;
        price(&app, "BBB", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "AAA",
        "10",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "BBB",
        "10",
    )
    .await;
    labelled_movement(
        &app,
        pea.id,
        days_ago(2),
        Some("Attribution gratuite"),
        "AAA",
        "10",
    )
    .await;
    labelled_movement(
        &app,
        pea.id,
        days_ago(2),
        Some("Attribution gratuite"),
        "BBB",
        "2",
    )
    .await;
    hold_today(&app, pea.id, "AAA", "20").await;
    hold_today(&app, pea.id, "BBB", "12").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(
        history,
        vec![
            (days_ago(4).to_string(), d("300"), d("200")),
            (days_ago(3).to_string(), d("300"), d("200")),
            (days_ago(2).to_string(), d("300"), d("200")),
            (days_ago(1).to_string(), d("300"), d("200")),
            (today().to_string(), d("440"), d("440")),
        ]
    );
}

#[tokio::test]
async fn a_signed_conversion_into_an_already_held_line_is_not_blocked_as_ambiguous() {
    // When a connector signs outflows negatively (-5 OLD, +5 NEW), holding 5 NEW already must not
    // make +5 NEW look like a second candidate exit.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "200").await;
    for day in 1..=4 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "NEW", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "NEW",
        "5",
    )
    .await;
    movement(&app, pea.id, days_ago(2), None, "OLD", "-5").await;
    movement(&app, pea.id, days_ago(2), None, "NEW", "5").await;
    hold_today(&app, pea.id, "NEW", "10").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(
        history,
        vec![
            (days_ago(4).to_string(), d("150"), d("100")),
            (days_ago(3).to_string(), d("150"), d("100")),
            (days_ago(2).to_string(), d("200"), d("200")),
            (days_ago(1).to_string(), d("200"), d("200")),
            (today().to_string(), d("200"), d("200")),
        ]
    );
}

/// A synced untyped zero-amount movement carrying the provider's operation label (`type`/`kind`).
async fn labelled_movement(
    app: &TestApp,
    account_id: i64,
    date: NaiveDate,
    operation: Option<&str>,
    ticker: &str,
    quantity: &str,
) {
    let mut tx = NewTransaction::new(account_id, date, ticker, d("0"));
    tx.is_manual = false;
    tx.kind = operation.map(str::to_owned);
    tx.ticker = Some(ticker.to_owned());
    tx.quantity = Some(d(quantity));
    transactions::insert(&app.state.db, &tx, now())
        .await
        .unwrap();
}

#[tokio::test]
async fn unsigned_conversion_followed_by_reverse_split_keeps_old_line_before_conversion() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "40").await;
    for day in 1..=15 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "KEPT", days_ago(day), "20").await;
        price(&app, "NEW", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(15),
        Some(TransactionType::Buy),
        "OLD",
        "10",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(15),
        Some(TransactionType::Buy),
        "KEPT",
        "1",
    )
    .await;
    labelled_movement(&app, pea.id, days_ago(10), Some("Echange"), "OLD", "10").await;
    labelled_movement(&app, pea.id, days_ago(10), Some("Echange"), "NEW", "10").await;
    // 10:1 reverse split on NEW (same ticker out and in).
    labelled_movement(
        &app,
        pea.id,
        days_ago(4),
        Some("OST de mutation - Echange automatique"),
        "NEW",
        "10",
    )
    .await;
    labelled_movement(
        &app,
        pea.id,
        days_ago(4),
        Some("OST de mutation - Echange automatique"),
        "NEW",
        "1",
    )
    .await;
    hold_today(&app, pea.id, "NEW", "1").await;
    hold_today(&app, pea.id, "KEPT", "1").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(
        value_on(&history, 12),
        Some(d("120")),
        "10 OLD + 1 KEPT before conversion"
    );
}

#[tokio::test]
async fn signed_conversion_followed_by_unrecorded_partial_transfer_out_keeps_old_line() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "140").await;
    for day in 1..=15 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "KEPT", days_ago(day), "20").await;
        price(&app, "NEW", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(15),
        Some(TransactionType::Buy),
        "OLD",
        "10",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(15),
        Some(TransactionType::Buy),
        "KEPT",
        "1",
    )
    .await;
    labelled_movement(&app, pea.id, days_ago(6), Some("Echange"), "OLD", "-10").await;
    labelled_movement(&app, pea.id, days_ago(6), Some("Echange"), "NEW", "10").await;
    // Unrecorded partial transfer-out of 4 NEW on day -3 leaves 6 NEW held today.
    labelled_movement(
        &app,
        pea.id,
        days_ago(3),
        Some("Transfert sortant"),
        "NEW",
        "-4",
    )
    .await;
    hold_today(&app, pea.id, "NEW", "6").await;
    hold_today(&app, pea.id, "KEPT", "1").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(
        value_on(&history, 8),
        Some(d("120")),
        "10 OLD + 1 KEPT before signed conversion"
    );
}

#[tokio::test]
async fn unsigned_conversion_followed_by_repurchase_and_split_of_old_line() {
    let (app, pea) = old_and_kept(15).await;
    for day in 1..=15 {
        price(&app, "NEW", days_ago(day), "20").await;
    }
    labelled_movement(&app, pea.id, days_ago(12), Some("Echange"), "OLD", "5").await;
    labelled_movement(&app, pea.id, days_ago(12), Some("Echange"), "NEW", "5").await;
    movement(
        &app,
        pea.id,
        days_ago(8),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    // 2:1 split on OLD leaves 10 OLD held today.
    hold_today(&app, pea.id, "OLD", "10").await;
    hold_today(&app, pea.id, "NEW", "5").await;
    hold_today(&app, pea.id, "KEPT", "1").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(
        value_on(&history, 10),
        Some(d("120")),
        "5 NEW + 1 KEPT after conversion and before repurchase"
    );
}

#[tokio::test]
async fn unsigned_conversion_followed_by_repurchase_and_later_unsigned_bonus_inflows() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "590").await;
    for day in 1..=15 {
        price(&app, "AAA", days_ago(day), "10").await;
        price(&app, "BBB", days_ago(day), "20").await;
        price(&app, "CCC", days_ago(day), "15").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(15),
        Some(TransactionType::Buy),
        "AAA",
        "10",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(15),
        Some(TransactionType::Buy),
        "BBB",
        "10",
    )
    .await;
    labelled_movement(&app, pea.id, days_ago(12), Some("Echange"), "AAA", "10").await;
    labelled_movement(&app, pea.id, days_ago(12), Some("Echange"), "CCC", "10").await;
    movement(
        &app,
        pea.id,
        days_ago(8),
        Some(TransactionType::Buy),
        "AAA",
        "10",
    )
    .await;
    labelled_movement(
        &app,
        pea.id,
        days_ago(4),
        Some("Attribution gratuite"),
        "AAA",
        "10",
    )
    .await;
    labelled_movement(
        &app,
        pea.id,
        days_ago(4),
        Some("Attribution gratuite"),
        "BBB",
        "2",
    )
    .await;
    hold_today(&app, pea.id, "AAA", "20").await;
    hold_today(&app, pea.id, "BBB", "12").await;
    hold_today(&app, pea.id, "CCC", "10").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(
        value_on(&history, 10),
        Some(d("350")),
        "10 CCC + 10 BBB after conversion"
    );
    assert_eq!(
        value_on(&history, 3),
        Some(d("450")),
        "10 AAA + 10 BBB + 10 CCC: bonus inflows on day -4 are not a conversion"
    );
}

#[tokio::test]
async fn unsigned_conversion_on_same_day_as_unrelated_signed_movement() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "260").await;
    for day in 1..=10 {
        price(&app, "OLD", days_ago(day), "10").await;
        price(&app, "NEW", days_ago(day), "20").await;
        price(&app, "OTHER", days_ago(day), "20").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(10),
        Some(TransactionType::Buy),
        "OLD",
        "5",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(10),
        Some(TransactionType::Buy),
        "OTHER",
        "10",
    )
    .await;
    labelled_movement(&app, pea.id, days_ago(5), Some("Echange"), "OLD", "5").await;
    labelled_movement(&app, pea.id, days_ago(5), Some("Echange"), "NEW", "5").await;
    labelled_movement(
        &app,
        pea.id,
        days_ago(5),
        Some("Transfert sortant"),
        "OTHER",
        "-2",
    )
    .await;
    hold_today(&app, pea.id, "NEW", "5").await;
    hold_today(&app, pea.id, "OTHER", "8").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(
        value_on(&history, 7),
        Some(d("210")),
        "5 OLD + 8 OTHER before conversion"
    );
}

#[tokio::test]
async fn older_anchor_ignores_later_conversion_after_as_of() {
    let (app, pea) = old_and_kept(15).await;
    for day in 1..=15 {
        price(&app, "NEW", days_ago(day), "20").await;
        price(&app, "FINAL", days_ago(day), "20").await;
    }
    labelled_movement(&app, pea.id, days_ago(10), Some("Echange"), "OLD", "5").await;
    labelled_movement(&app, pea.id, days_ago(10), Some("Echange"), "NEW", "5").await;
    labelled_movement(&app, pea.id, days_ago(2), Some("Echange"), "NEW", "5").await;
    labelled_movement(&app, pea.id, days_ago(2), Some("Echange"), "FINAL", "5").await;
    hold_today(&app, pea.id, "FINAL", "5").await;
    hold_today(&app, pea.id, "KEPT", "1").await;
    picsou::db::query("UPDATE account SET last_synced_at = $2 WHERE id = $1")
        .bind(pea.id)
        .bind(now())
        .execute(&app.state.db)
        .await
        .unwrap();
    let pea = accounts::find_by_id(&app.state.db, pea.id)
        .await
        .unwrap()
        .unwrap();

    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("120"),
        days_ago(5),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let history = snapshots_of(&app, pea.id).await;
    assert_eq!(
        value_on(&history, 12),
        Some(d("70")),
        "5 OLD + 1 KEPT before conversion"
    );
}

#[tokio::test]
async fn a_conversion_whose_destination_is_later_fully_sold_keeps_both_legs() {
    let (app, pea) = old_and_kept(15).await;
    for day in 1..=15 {
        price(&app, "NEW", days_ago(day), "20").await;
    }
    labelled_movement(&app, pea.id, days_ago(10), Some("Echange"), "OLD", "5").await;
    labelled_movement(&app, pea.id, days_ago(10), Some("Echange"), "NEW", "5").await;
    // At the price of the day.
    trade(
        &app,
        pea.id,
        days_ago(5),
        TransactionType::Sell,
        "NEW",
        "5",
        "20",
    )
    .await;
    hold_today(&app, pea.id, "KEPT", "1").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(value_on(&history, 12), Some(d("70")), "5 OLD + 1 KEPT");
    assert_eq!(value_on(&history, 8), Some(d("120")), "5 NEW + 1 KEPT");
    assert_eq!(value_on(&history, 3), Some(d("20")), "1 KEPT after sale");
}

#[tokio::test]
async fn unlabelled_and_cancelled_movements_are_not_read_as_a_conversion() {
    for operation in [None, Some("ANNUL. Echange")] {
        let (app, pea) = old_and_kept(4).await;
        for day in 1..=4 {
            price(&app, "NEW", days_ago(day), "20").await;
        }
        labelled_movement(&app, pea.id, days_ago(2), operation, "OLD", "5").await;
        labelled_movement(&app, pea.id, days_ago(2), operation, "NEW", "5").await;

        let history = rebuild(&app, &pea).await;
        assert_eq!(
            value_on(&history, 1),
            Some(d("70")),
            "OLD and KEPT stay unchanged for operation {operation:?}"
        );
    }
}

#[tokio::test]
async fn a_same_day_conversion_and_full_sale_on_an_unpriced_day_stays_balanced() {
    // OLD converts to NEW and all 5 NEW are sold on the same day, with no price for NEW on that
    // day. Because NEW is never held at end of day, the synthetic BUY needs no price coverage and
    // must be kept so the real SELL does not leave held[NEW] = -5 and erase a later repurchase.
    let (app, pea) = old_and_kept(10).await;
    movement(&app, pea.id, days_ago(6), None, "OLD", "5").await;
    movement(&app, pea.id, days_ago(6), None, "NEW", "5").await;
    movement(
        &app,
        pea.id,
        days_ago(6),
        Some(TransactionType::Sell),
        "NEW",
        "5",
    )
    .await;
    movement(
        &app,
        pea.id,
        days_ago(4),
        Some(TransactionType::Buy),
        "NEW",
        "5",
    )
    .await;
    for day in 1..=4 {
        price(&app, "NEW", days_ago(day), "20").await;
    }
    hold_today(&app, pea.id, "NEW", "5").await;
    hold_today(&app, pea.id, "KEPT", "1").await;

    let history = rebuild(&app, &pea).await;
    assert_eq!(value_on(&history, 7), Some(d("70")), "OLD and KEPT");
    assert_eq!(
        value_on(&history, 6),
        Some(d("20")),
        "KEPT alone after same-day conversion and full sale"
    );
    assert_eq!(value_on(&history, 5), Some(d("20")), "KEPT alone");
    assert_eq!(
        history
            .iter()
            .find(|(day, ..)| *day == days_ago(4).to_string()),
        Some(&(days_ago(4).to_string(), d("120"), d("60"))),
        "later repurchase of 5 NEW + 1 KEPT keeps full quantity and known basis"
    );
    assert_eq!(
        history
            .iter()
            .find(|(day, ..)| *day == days_ago(1).to_string()),
        Some(&(days_ago(1).to_string(), d("120"), d("60")))
    );
}

async fn quote(app: &TestApp, ticker: &str, date: NaiveDate, eur: &str) {
    picsou::db::query(
        "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) VALUES ($1, $2, $3, now())",
    )
    .bind(ticker)
    .bind(date)
    .bind(d(eur))
    .execute(&app.state.db)
    .await
    .unwrap();
}
/// A synced PEA that bought 2 LINE at 40 three days ago; LINE has no price of its own, REF is
/// priced 50 every day, and the account holds LINE today.
async fn pea_holding_an_unquoted_line(app: &TestApp, member: i64) -> Account {
    let pea = insert_account(app, &synced_account(member, "PEA", AccountType::Pea, "EUR")).await;
    anchor(app, pea.id, today(), "100").await;
    for day in 1..=3 {
        quote(app, "REF", days_ago(day), "50").await;
    }
    let mut buy = NewTransaction::new(pea.id, days_ago(3), "BUY LINE", d("-80"));
    buy.is_manual = false;
    buy.tx_type = Some(TransactionType::Buy);
    buy.ticker = Some("LINE".to_owned());
    buy.quantity = Some(d("2"));
    buy.price_per_unit = Some(d("40"));
    transactions::insert(&app.state.db, &buy, now())
        .await
        .unwrap();
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "LINE".to_owned(),
            quantity: d("2"),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();
    pea
}
pub(super) async fn follow(app: &TestApp, member: i64, ticker: &str, target: &str) {
    picsou::db::query("INSERT INTO price_alias (member_id, ticker, target) VALUES ($1, $2, $3)")
        .bind(member)
        .bind(ticker)
        .bind(target)
        .execute(&app.state.db)
        .await
        .unwrap();
}
#[tokio::test]
async fn a_line_without_a_price_of_its_own_follows_its_price_alias() {
    let (app, member) = app().await;
    let pea = pea_holding_an_unquoted_line(&app, member).await;
    follow(&app, member, "LINE", "REF").await;
    // The line's own price, when there is one, still wins over the one it follows.
    quote(&app, "LINE", days_ago(1), "60").await;

    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(3).to_string(), d("100"), d("80")),
            (days_ago(2).to_string(), d("100"), d("80")),
            (days_ago(1).to_string(), d("120"), d("80")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}
#[tokio::test]
async fn setting_an_alias_rebuilds_the_derived_days_already_drawn_and_keeps_manual_ones() {
    let (app, member) = app().await;
    let pea = pea_holding_an_unquoted_line(&app, member).await;
    // Days an earlier reconstruction drew (wrongly), and a balance the member typed.
    for day in [3, 2] {
        snapshots::insert(
            &app.state.db,
            &NewSnapshot::derived(pea.id, days_ago(day), d("999"), d("999")),
            now(),
        )
        .await
        .unwrap();
    }
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at) \
         VALUES ($1, $2, 77, 77, 'MANUAL', now())",
    )
    .bind(pea.id)
    .bind(days_ago(1))
    .execute(&app.state.db)
    .await
    .unwrap();
    follow(&app, member, "LINE", "REF").await;

    let written = reconstruct::rebuild_securities_history(&app.state, member, "line")
        .await
        .unwrap();

    assert_eq!(written, 2);
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(3).to_string(), d("100"), d("80")),
            (days_ago(2).to_string(), d("100"), d("80")),
            (days_ago(1).to_string(), d("77"), d("77")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}
/// The trades of a pushed snapshot (#1264) may start halfway: they redraw nothing.
#[tokio::test]
async fn an_alias_rebuild_leaves_the_days_of_a_pushed_account_alone() {
    let (app, member) = app().await;
    let pea = pea_holding_an_unquoted_line(&app, member).await;
    picsou::db::query("UPDATE account SET external_account_id = 'ext_my-club_pea' WHERE id = $1")
        .bind(pea.id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let before = snapshots_of(&app, pea.id).await;
    follow(&app, member, "LINE", "REF").await;

    let written = reconstruct::rebuild_securities_history(&app.state, member, "LINE")
        .await
        .unwrap();
    assert_eq!(written, 0);
    assert_eq!(snapshots_of(&app, pea.id).await, before);
}

async fn alias_rebuild_keeps_the_cash_of(table: &str) {
    let (app, member) = app().await;
    let pea = pea_holding_an_unquoted_line(&app, member).await;
    for day in [3, 2] {
        snapshots::insert(
            &app.state.db,
            &NewSnapshot::derived(pea.id, days_ago(day), d("999"), d("999")),
            now(),
        )
        .await
        .unwrap();
    }
    // The end-of-day cash the provider gave: 20 EUR three days ago, nothing reported since.
    picsou::db::query(&format!(
        "INSERT INTO {table} (account_id, date, cash_eur) VALUES ($1, $2, 20)",
    ))
    .bind(pea.id)
    .bind(days_ago(3))
    .execute(&app.state.db)
    .await
    .unwrap();
    follow(&app, member, "LINE", "REF").await;

    reconstruct::rebuild_securities_history(&app.state, member, "LINE")
        .await
        .unwrap();

    // The redrawn days count the cash on both sides, the last known cash carrying on.
    assert_eq!(
        snapshots_of(&app, pea.id).await[..2],
        [
            (days_ago(3).to_string(), d("120"), d("100")),
            (days_ago(2).to_string(), d("120"), d("100")),
        ]
    );
}
#[tokio::test]
async fn an_alias_rebuild_keeps_the_ibkr_cash_of_each_day() {
    alias_rebuild_keeps_the_cash_of("ibkr_cash_history").await;
}
#[tokio::test]
async fn an_alias_rebuild_keeps_the_cash_read_from_a_cash_page() {
    alias_rebuild_keeps_the_cash_of("account_cash_history").await;
}
#[tokio::test]
async fn a_rebuild_without_a_trade_the_replay_accepts_leaves_the_history_alone() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    snapshots::insert(
        &app.state.db,
        &NewSnapshot::derived(pea.id, days_ago(2), d("90"), d("90")),
        now(),
    )
    .await
    .unwrap();
    // A synced purchase without a quantity: the replay skips it, so nothing could be redrawn.
    let mut buy = NewTransaction::new(pea.id, days_ago(3), "BUY LINE", d("-80"));
    buy.is_manual = false;
    buy.tx_type = Some(TransactionType::Buy);
    buy.ticker = Some("LINE".to_owned());
    transactions::insert(&app.state.db, &buy, now())
        .await
        .unwrap();
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "LINE".to_owned(),
            quantity: d("2"),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();

    let written = reconstruct::rebuild_securities_history(&app.state, member, "LINE")
        .await
        .unwrap();

    assert_eq!(written, 0);
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(2).to_string(), d("90"), d("90")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}
#[tokio::test]
async fn a_rebuild_that_draws_nothing_leaves_the_history_alone() {
    // The followed instrument has no stored prices yet: the replay draws nothing, and the days
    // already drawn stay as they were.
    let (app, member) = app().await;
    let pea = pea_holding_an_unquoted_line(&app, member).await;
    for day in [3, 2] {
        snapshots::insert(
            &app.state.db,
            &NewSnapshot::derived(pea.id, days_ago(day), d("95"), d("80")),
            now(),
        )
        .await
        .unwrap();
    }
    follow(&app, member, "LINE", "NOPRICES").await;

    let written = reconstruct::rebuild_securities_history(&app.state, member, "LINE")
        .await
        .unwrap();

    assert_eq!(written, 0);
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(3).to_string(), d("95"), d("80")),
            (days_ago(2).to_string(), d("95"), d("80")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}
#[tokio::test]
async fn a_rebuild_redraws_only_reconstructed_days_and_keeps_the_banks_own() {
    // A daily sync writes the bank's balance (cash included) on the day it runs; an earlier
    // reconstruction wrote its days afterwards. Only the latter are the replay's to redraw: one on
    // a replayed day takes the new figures, one on a day without a price goes. Rows before the
    // first trade and the bank's own rows stay.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "100").await;
    // REF is priced on days 3 and 1 only: day 2 plays a weekend.
    for day in [3, 1] {
        quote(&app, "REF", days_ago(day), "50").await;
    }
    let mut buy = NewTransaction::new(pea.id, days_ago(3), "BUY LINE", d("-80"));
    buy.is_manual = false;
    buy.tx_type = Some(TransactionType::Buy);
    buy.ticker = Some("LINE".to_owned());
    buy.quantity = Some(d("2"));
    buy.price_per_unit = Some(d("40"));
    transactions::insert(&app.state.db, &buy, now())
        .await
        .unwrap();
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "LINE".to_owned(),
            quantity: d("2"),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();
    bank_row(&app, pea.id, days_ago(5), "70").await;
    reconstructed_row(&app, pea.id, days_ago(3), "70").await;
    reconstructed_row(&app, pea.id, days_ago(2), "70").await;
    bank_row(&app, pea.id, days_ago(1), "130").await;
    follow(&app, member, "LINE", "REF").await;

    let written = reconstruct::rebuild_securities_history(&app.state, member, "LINE")
        .await
        .unwrap();

    assert_eq!(written, 1);
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(5).to_string(), d("70"), d("70")),
            (days_ago(3).to_string(), d("100"), d("80")),
            (days_ago(1).to_string(), d("130"), d("130")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}

#[tokio::test]
async fn a_rebuild_never_overwrites_the_banks_daily_balances() {
    // The bank's rows count 30 of cash the securities replay cannot see: setting an alias must
    // not wipe it from every day.
    let (app, member) = app().await;
    let pea = pea_holding_an_unquoted_line(&app, member).await;
    for day in [3, 2, 1] {
        bank_row(&app, pea.id, days_ago(day), "130").await;
    }
    follow(&app, member, "LINE", "REF").await;

    let written = reconstruct::rebuild_securities_history(&app.state, member, "LINE")
        .await
        .unwrap();

    assert_eq!(written, 0);
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(3).to_string(), d("130"), d("130")),
            (days_ago(2).to_string(), d("130"), d("130")),
            (days_ago(1).to_string(), d("130"), d("130")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}

#[tokio::test]
async fn removing_an_alias_removes_the_days_it_drew() {
    let (app, member) = app().await;
    let pea = pea_holding_an_unquoted_line(&app, member).await;
    // Another line with its own price, so the account still has something to replay.
    for day in 1..=3 {
        quote(&app, "OTHER", days_ago(day), "10").await;
    }
    let mut buy = NewTransaction::new(pea.id, days_ago(3), "BUY OTHER", d("-10"));
    buy.is_manual = false;
    buy.tx_type = Some(TransactionType::Buy);
    buy.ticker = Some("OTHER".to_owned());
    buy.quantity = Some(d("1"));
    buy.price_per_unit = Some(d("10"));
    transactions::insert(&app.state.db, &buy, now())
        .await
        .unwrap();
    follow(&app, member, "LINE", "REF").await;
    reconstruct::rebuild_securities_history(&app.state, member, "LINE")
        .await
        .unwrap();
    assert_eq!(snapshots_of(&app, pea.id).await.len(), 4);
    picsou::db::query("DELETE FROM price_alias WHERE member_id = $1")
        .bind(member)
        .execute(&app.state.db)
        .await
        .unwrap();

    reconstruct::rebuild_securities_history(&app.state, member, "LINE")
        .await
        .unwrap();

    // LINE has no price of its own any more: no day can be drawn with it.
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![(today().to_string(), d("100"), d("100"))]
    );
}

#[tokio::test]
async fn a_rebuild_reaches_a_line_sold_since() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "0.01").await;
    for day in 1..=4 {
        quote(&app, "REF", days_ago(day), "50").await;
    }
    for (day, kind, label, amount) in [
        (4, TransactionType::Buy, "BUY OLD", "-80"),
        (1, TransactionType::Sell, "SELL OLD", "100"),
    ] {
        let mut trade = NewTransaction::new(pea.id, days_ago(day), label, d(amount));
        trade.is_manual = false;
        trade.tx_type = Some(kind);
        trade.ticker = Some("OLD".to_owned());
        trade.quantity = Some(d("2"));
        trade.price_per_unit = Some(d("40"));
        transactions::insert(&app.state.db, &trade, now())
            .await
            .unwrap();
    }
    for day in [4, 3, 2] {
        reconstructed_row(&app, pea.id, days_ago(day), "999").await;
    }
    follow(&app, member, "OLD", "REF").await;

    let written = reconstruct::rebuild_securities_history(&app.state, member, "OLD")
        .await
        .unwrap();

    assert_eq!(written, 3);
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(4).to_string(), d("100"), d("80")),
            (days_ago(3).to_string(), d("100"), d("80")),
            (days_ago(2).to_string(), d("100"), d("80")),
            (today().to_string(), d("0.01"), d("0.01")),
        ]
    );
}

#[tokio::test]
async fn an_untraded_line_follows_its_alias_instead_of_dropping_out() {
    // Issue #1034's case: loyalty-bonus shares the account never bought, held today at the bank's
    // value, next to the listed share they follow.
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "240").await;
    for (day, price) in [(3, "50"), (2, "55"), (1, "60")] {
        quote(&app, "REF", days_ago(day), price).await;
    }
    let mut buy = NewTransaction::new(pea.id, days_ago(3), "BUY REF", d("-100"));
    buy.is_manual = false;
    buy.tx_type = Some(TransactionType::Buy);
    buy.ticker = Some("REF".to_owned());
    buy.quantity = Some(d("2"));
    buy.price_per_unit = Some(d("50"));
    transactions::insert(&app.state.db, &buy, now())
        .await
        .unwrap();
    // The grant, on the day of the first REF buy: the bonus counts from then.
    movement(&app, pea.id, days_ago(3), None, "BONUS", "2").await;
    for ticker in ["REF", "BONUS"] {
        picsou::ledger::holdings::insert(
            &app.state.db,
            pea.id,
            &picsou::ledger::model::HoldingDraft {
                ticker: ticker.to_owned(),
                quantity: d("2"),
                provider_value_eur: Some(d("120")),
                ..Default::default()
            },
            now(),
        )
        .await
        .unwrap();
    }
    follow(&app, member, "BONUS", "REF").await;

    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("240"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // Without the alias the bonus line counts a flat 120; with it, 2 shares at REF's price. Its
    // cost is unknown, so its basis is its value.
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(3).to_string(), d("200"), d("200")),
            (days_ago(2).to_string(), d("220"), d("210")),
            (days_ago(1).to_string(), d("240"), d("220")),
            (today().to_string(), d("240"), d("240")),
        ]
    );
}

/// A DERIVED row the bank wrote on its own day (a daily sync or the daily job).
async fn bank_row(app: &TestApp, account_id: i64, date: NaiveDate, eur: &str) {
    let written_at = Utc.from_utc_datetime(&date.and_hms_opt(18, 0, 0).unwrap());
    snapshots::insert(
        &app.state.db,
        &NewSnapshot::derived(account_id, date, d(eur), d(eur)),
        written_at,
    )
    .await
    .unwrap();
}

/// A DERIVED row a reconstruction wrote, after its day.
pub(super) async fn reconstructed_row(app: &TestApp, account_id: i64, date: NaiveDate, eur: &str) {
    snapshots::insert(
        &app.state.db,
        &NewSnapshot::derived(account_id, date, d(eur), d(eur)),
        now(),
    )
    .await
    .unwrap();
}

/// A PEA that bought 2 REF ten days ago (REF at 50 every day since) and holds 2 BONUS that follow
/// REF, granted `granted` days ago by a ledger row of their own, or with no such row. Returns the
/// reconstructed days before today.
async fn bonus_granted_after_the_first_trade(
    granted: Option<u64>,
) -> Vec<(String, Decimal, Decimal)> {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "200").await;
    for day in 1..=10 {
        quote(&app, "REF", days_ago(day), "50").await;
    }
    movement(
        &app,
        pea.id,
        days_ago(10),
        Some(TransactionType::Buy),
        "REF",
        "2",
    )
    .await;
    if let Some(day) = granted {
        movement(&app, pea.id, days_ago(day), None, "BONUS", "2").await;
    }
    for ticker in ["REF", "BONUS"] {
        picsou::ledger::holdings::insert(
            &app.state.db,
            pea.id,
            &picsou::ledger::model::HoldingDraft {
                ticker: ticker.to_owned(),
                quantity: d("2"),
                provider_value_eur: Some(d("100")),
                ..Default::default()
            },
            now(),
        )
        .await
        .unwrap();
    }
    follow(&app, member, "BONUS", "REF").await;
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        &pea,
        &prices,
        d("200"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    snapshots_of(&app, pea.id)
        .await
        .into_iter()
        .filter(|(date, _, _)| *date != today().to_string())
        .collect()
}

#[tokio::test]
async fn a_bonus_granted_after_the_first_trade_counts_from_its_grant_only() {
    let history = bonus_granted_after_the_first_trade(Some(3)).await;
    assert_eq!(history.len(), 10);
    for (date, value, _) in &history {
        // 2 REF at 50, plus the 2 BONUS at REF's price from their grant on.
        let expected = if *date >= days_ago(3).to_string() {
            d("200")
        } else {
            d("100")
        };
        assert_eq!(value, &expected, "{date}");
    }
}

#[tokio::test]
async fn a_bonus_without_a_grant_row_is_not_backdated_to_the_first_trade() {
    // No row of its own: the line is held from the day its holding was stored (today), never
    // from REF's first buy, so no past day carries it.
    let history = bonus_granted_after_the_first_trade(None).await;
    assert_eq!(history.len(), 10);
    for (date, value, _) in &history {
        assert_eq!(value, &d("100"), "{date}");
    }
}

#[tokio::test]
async fn cash_opening_balance_guard_skips_an_inconsistent_account() {
    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "Compte", AccountType::Checking, "EUR"),
    )
    .await;
    // A stored snapshot before the first movement that the ledger cannot explain (9999 vs an
    // implied opening of 90): the account is skipped, not written with shifted days.
    anchor(&app, account.id, days_ago(3), "9999").await;
    book_synced(&app, account.id, days_ago(2), "10", "EUR").await;
    anchor(&app, account.id, today(), "100").await;

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(
        created, 0,
        "the pre-first-movement snapshot does not reconcile"
    );
    assert_eq!(
        snapshots_of(&app, account.id).await,
        vec![
            (days_ago(3).to_string(), d("9999"), d("9999")),
            (today().to_string(), d("100"), d("100")),
        ]
    );
}

#[tokio::test]
async fn batch_insert_reconstructs_over_one_hundred_days_and_preserves_manual_snapshots() {
    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "Long History", AccountType::Checking, "EUR"),
    )
    .await;
    anchor(&app, account.id, today(), "500").await;

    // 125 daily movements of +1 EUR (exceeds CHUNK_SIZE = 100 so multi-chunk batching runs).
    for offset in 1..=125u64 {
        book_synced(&app, account.id, days_ago(offset), "1", "EUR").await;
    }
    // Pre-existing MANUAL snapshot on day -60: exact EOD balance = 500 - 59 = 441, custom invested = 777.
    let manual_day = days_ago(60);
    let mut manual = NewSnapshot::derived(account.id, manual_day, d("441"), d("777"));
    manual.source = picsou::ledger::model::SnapshotSource::Manual;
    snapshots::insert(&app.state.db, &manual, now())
        .await
        .unwrap();

    let created = reconstruct_accounts(&app.state, member, &[account.id])
        .await
        .unwrap();
    assert_eq!(
        created, 124,
        "125 movement days minus 1 existing MANUAL day"
    );

    // Re-running is idempotent.
    assert_eq!(
        reconstruct_accounts(&app.state, member, &[account.id])
            .await
            .unwrap(),
        0
    );

    let snaps = snapshots_of(&app, account.id).await;
    assert_eq!(snaps.len(), 126, "125 movement days + today anchor");
    // Oldest day (-125): 500 - 124 = 376.
    assert_eq!(snaps[0], (days_ago(125).to_string(), d("376"), d("376")));
    // MANUAL snapshot on day -60 preserved intact (source and invested_amount untouched).
    let manual_row: (String, Decimal, Decimal) = picsou::db::query_as(
        "SELECT source, balance, invested_amount FROM balance_snapshot \
         WHERE account_id = $1 AND date = $2",
    )
    .bind(account.id)
    .bind(manual_day)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(manual_row, ("MANUAL".to_owned(), d("441"), d("777")));
}

#[tokio::test]
async fn enable_banking_rows_are_member_swept_and_sidecar_prefixes_are_not() {
    let (app, member) = app().await;
    // An Enable Banking account at an institution NAMED "Fortuneo": identified by its
    // requisition, so the member sweep covers it even though the provider label says Fortuneo.
    let req_id: i64 = picsou::db::query_scalar(
        "INSERT INTO requisition (requisition_id, institution_id, institution_name, status, member_id, created_at, updated_at)          VALUES ('r-42', 'FORTUNEO::FR', 'Fortuneo', 'LINKED', $1, now(), now()) RETURNING id",
    )
    .bind(member)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let mut eb = synced_account(member, "EB at Fortuneo", AccountType::Checking, "EUR");
    eb.provider = Some("Fortuneo".to_owned());
    eb.external_account_id = Some("opaque-bank-id-1".to_owned());
    eb.requisition_id = Some(req_id);
    let eb = insert_account(&app, &eb).await;
    // A BNP sidecar account (bnp_ prefix, also covering Hello bank!): not on the allow-list, so
    // neither sweep touches it.
    let mut sidecar = synced_account(member, "BNP", AccountType::Checking, "EUR");
    sidecar.provider = Some("BNP Paribas".to_owned());
    sidecar.external_account_id = Some("bnp_123".to_owned());
    let sidecar = insert_account(&app, &sidecar).await;
    for account in [&eb, &sidecar] {
        anchor(&app, account.id, today(), "100").await;
        book_synced(&app, account.id, days_ago(2), "-10", "EUR").await;
    }

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(
        created, 1,
        "only the Enable Banking account is member-swept"
    );
    assert_eq!(
        snapshots_of(&app, eb.id).await,
        vec![
            (days_ago(2).to_string(), d("100"), d("100")), // movement day: eod includes the -10
            (today().to_string(), d("100"), d("100")),
        ]
    );
    assert_eq!(
        snapshots_of(&app, sidecar.id).await.len(),
        1,
        "the bnp_-prefixed account keeps only its anchor"
    );
}

#[tokio::test]
async fn the_sweeps_follow_the_allow_list_by_id_prefix_and_provider_never_by_label() {
    let (app, member) = app().await;
    let mut ids = Vec::new();
    // (name, provider label, external id): only the Bourso id prefix is job-swept, only a
    // revolut_ id prefix is member-swept (see COMPLETE_LEDGER_PREFIXES /
    // COMPLETE_LEDGER_ID_PREFIXES) — never the provider label.
    for (name, provider, external) in [
        ("Bourso", Some("BoursoBank"), "bourso_chk"),
        ("Trade Republic", Some("Trade Republic"), "tr_cash"),
        ("Wise", Some("Wise"), "wise-1"),
        // A user can relabel or clear `provider`: neither makes an account part of a sweep.
        ("Relabelled", Some("BoursoBank"), "tr_other"),
        ("Unlabelled", None, "bnp_9"),
    ] {
        let mut draft = synced_account(member, name, AccountType::Checking, "EUR");
        draft.provider = provider.map(str::to_owned);
        draft.external_account_id = Some(external.to_owned());
        let account = insert_account(&app, &draft).await;
        anchor(&app, account.id, today(), "100").await;
        book_synced(&app, account.id, days_ago(2), "-10", "EUR").await;
        ids.push(account.id);
    }
    let [bourso, tr, wise, relabelled, unlabelled] = ids[..] else {
        unreachable!()
    };

    // The member sweep covers neither a Bourso id prefix nor Wise, nor an unlabelled account.
    assert_eq!(
        reconstruct_member_accounts(&app.state, member)
            .await
            .unwrap(),
        0
    );
    for id in &ids {
        assert_eq!(snapshots_of(&app, *id).await.len(), 1, "account {id}");
    }

    // The Bourso job sweep reconstructs `bourso_` accounts and nothing else, whatever the label.
    assert_eq!(
        reconstruct::reconstruct_provider_accounts(&app.state, member, "bourso_")
            .await
            .unwrap(),
        1
    );
    assert_eq!(snapshots_of(&app, bourso).await.len(), 2);
    for id in [tr, wise, relabelled, unlabelled] {
        assert_eq!(snapshots_of(&app, id).await.len(), 1, "account {id}");
    }
}

/// The past of a pushed account (#1264) is its source's.
#[tokio::test]
async fn no_sweep_draws_the_past_of_a_pushed_account() {
    let (app, member) = app().await;
    let mut draft = synced_account(member, "My Club wallet", AccountType::Checking, "EUR");
    draft.external_account_id = Some("ext_my-club_wallet".to_owned());
    let account = insert_account(&app, &draft).await;
    anchor(&app, account.id, today(), "100").await;
    book_synced(&app, account.id, days_ago(2), "-10", "EUR").await;

    let swept = reconstruct_member_accounts(&app.state, member).await;
    assert_eq!(swept.unwrap(), 0);
    let asked = reconstruct_accounts(&app.state, member, &[account.id]).await;
    assert_eq!(asked.unwrap(), 0);
    assert_eq!(snapshots_of(&app, account.id).await.len(), 1);
}

#[tokio::test]
async fn reconstruct_accounts_scopes_to_requested_ids_and_owner_only() {
    let (app, alice) = app().await;
    let (_, bob) = app.create_member("bob", "pw-bob-123").await;
    let alice_target = insert_account(
        &app,
        &synced_account(alice, "Alice Fortuneo", AccountType::Checking, "EUR"),
    )
    .await;
    let alice_other = insert_account(
        &app,
        &synced_account(alice, "Alice Other", AccountType::Checking, "EUR"),
    )
    .await;
    let bob_shared = insert_account(
        &app,
        &synced_account(bob, "Bob Shared", AccountType::Checking, "EUR"),
    )
    .await;
    // Share Bob's account 50/50 with Alice: Alice can read it, but Alice's sweep must never touch it.
    for (member, pct) in [(bob, d("50")), (alice, d("50"))] {
        picsou::db::query(
            "INSERT INTO account_ownership (account_id, member_id, share_percent, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $4)",
        )
        .bind(bob_shared.id)
        .bind(member)
        .bind(pct)
        .bind(now())
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    for acc in [&alice_target, &alice_other, &bob_shared] {
        anchor(&app, acc.id, today(), "100").await;
        book_synced(&app, acc.id, days_ago(3), "-10", "EUR").await;
    }

    assert_eq!(
        reconstruct_accounts(&app.state, alice, &[]).await.unwrap(),
        0
    );

    let created = reconstruct_accounts(&app.state, alice, &[alice_target.id, bob_shared.id])
        .await
        .unwrap();

    assert_eq!(created, 1);
    assert_eq!(snapshots_of(&app, alice_target.id).await.len(), 2);
    assert_eq!(
        snapshots_of(&app, alice_other.id).await.len(),
        1,
        "unlisted account of the same member stays untouched"
    );
    assert_eq!(
        snapshots_of(&app, bob_shared.id).await.len(),
        1,
        "shared account owned by another member stays untouched"
    );
}

#[tokio::test]
async fn waiting_sweep_sees_movements_committed_by_concurrent_member_lock_holder() {
    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "Concurrent", AccountType::Checking, "EUR"),
    )
    .await;
    // Pre-commit state: today anchor = 100, day -5 movement = +20.
    // A stale read would reconstruct day -5 = 100 and omit day -2.
    anchor(&app, account.id, today(), "100").await;
    book_synced(&app, account.id, days_ago(5), "20", "EUR").await;

    // Simulate a Fortuneo commit transaction holding the member row lock while writing
    // a newly settled movement (day -2 = -30) and updating today's anchor to 120.
    let mut writer_tx = app.state.db.begin().await.unwrap();
    picsou::ledger::members::lock_or_throw(&mut writer_tx.as_handle(), member)
        .await
        .unwrap();
    let mut new_tx = NewTransaction::new(account.id, days_ago(2), "LATE DEBIT", d("-30"));
    new_tx.native_currency = "EUR".to_owned();
    new_tx.is_manual = false;
    transactions::insert(&mut writer_tx.as_handle(), &new_tx, now())
        .await
        .unwrap();
    snapshots::upsert(
        &mut writer_tx.as_handle(),
        account.id,
        d("120"),
        d("120"),
        today(),
        now(),
    )
    .await
    .unwrap();

    // Launch the sweep while the writer still holds the member lock.
    let state = app.state.clone();
    let account_id = account.id;
    let sweep_task =
        tokio::spawn(async move { reconstruct_accounts(&state, member, &[account_id]).await });

    if !app.state.db.is_sqlite() {
        // Wait deterministically until the sweep is actively blocked on PostgreSQL's row lock.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let waiting: bool = picsou::db::query_scalar(
                "SELECT EXISTS( \
                    SELECT 1 FROM pg_locks l \
                    JOIN pg_stat_activity a ON a.pid = l.pid \
                    WHERE NOT l.granted AND a.datname = current_database() \
                )",
            )
            .fetch_one(&app.state.db)
            .await
            .unwrap();
            if waiting {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for sweep to block on family_member FOR UPDATE"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    } else {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    writer_tx.commit().await.unwrap();
    let created = sweep_task.await.unwrap().unwrap();
    assert_eq!(created, 2);
    assert_eq!(
        snapshots_of(&app, account.id).await,
        vec![
            // Day -5 EOD = 120 - (-30) = 150 (NOT stale 100).
            (days_ago(5).to_string(), d("150"), d("150")),
            // Day -2 EOD = 120.
            (days_ago(2).to_string(), d("120"), d("120")),
            (today().to_string(), d("120"), d("120")),
        ],
        "waiting sweep must observe the freshly committed movement and anchor after lock release"
    );
}

#[tokio::test]
async fn revolut_accounts_are_member_swept_by_id_prefix_never_by_provider_label() {
    let (app, member) = app().await;
    // Prefixed id, provider label renamed by the member: still swept (#1447).
    let mut renamed = synced_account(member, "Pocket", AccountType::Checking, "EUR");
    renamed.provider = Some("My custom label".to_owned());
    renamed.external_account_id = Some("revolut_pocket-1".to_owned());
    let renamed = insert_account(&app, &renamed).await;
    // Prefixed id with the stock label: swept as well.
    let mut stock = synced_account(member, "Wallet", AccountType::Checking, "EUR");
    stock.provider = Some("Revolut".to_owned());
    stock.external_account_id = Some("revolut_wallet-1".to_owned());
    let stock = insert_account(&app, &stock).await;
    // The editable label alone no longer covers an account: a legacy raw id under the
    // "Revolut" label is left out until its next sync stores the prefixed id.
    let mut legacy = synced_account(member, "Legacy", AccountType::Checking, "EUR");
    legacy.provider = Some("Revolut".to_owned());
    legacy.external_account_id = Some("raw-legacy-id".to_owned());
    let legacy = insert_account(&app, &legacy).await;
    for account in [&renamed, &stock, &legacy] {
        anchor(&app, account.id, today(), "100").await;
        book_synced(&app, account.id, days_ago(2), "-10", "EUR").await;
    }

    let created = reconstruct_member_accounts(&app.state, member)
        .await
        .unwrap();

    assert_eq!(created, 2, "only the prefixed-id accounts are member-swept");
    for account in [&renamed, &stock] {
        assert_eq!(
            snapshots_of(&app, account.id).await,
            vec![
                (days_ago(2).to_string(), d("100"), d("100")),
                (today().to_string(), d("100"), d("100")),
            ]
        );
    }
    assert_eq!(
        snapshots_of(&app, legacy.id).await.len(),
        1,
        "a label-only match keeps no sweep coverage"
    );
}

#[tokio::test]
async fn a_foreign_account_with_a_pre_window_snapshot_is_not_rejected_on_a_rate_move() {
    // The opening-balance guard compares in EUR only for EUR accounts: on a foreign account
    // the stored pre-window snapshot is in EUR at its write-time rate, so a rate move must not
    // reject an otherwise reconciling ledger (#1447 review).
    let (app, member) = app().await;
    let account = insert_account(
        &app,
        &synced_account(member, "USD", AccountType::Checking, "USD"),
    )
    .await;
    anchor(&app, account.id, today(), "100").await; // 100 USD at today's 1.0
    // Pre-window snapshot stored at the old rate 1.2 (100 USD -> 120 EUR)...
    anchor(&app, account.id, days_ago(10), "120").await;
    book_synced(&app, account.id, days_ago(3), "10", "USD").await;
    book_synced(&app, account.id, days_ago(2), "-10", "USD").await;

    // ...while today's rate moved to 1.0: the guard would compare 100 EUR against 120 EUR.
    let prices = FakePrices::with(&[("USD", "1.0")]);
    let mut tx = app.state.db.begin().await.unwrap();
    let created = reconstruct(
        &mut tx.as_handle(),
        &account,
        &prices,
        d("100"),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    assert_eq!(created, 2, "the rate move must not reject the account");
    assert_eq!(
        snapshots_of(&app, account.id).await,
        vec![
            (days_ago(10).to_string(), d("120"), d("120")), // pre-window row kept as it was
            (days_ago(3).to_string(), d("110"), d("110")),  // 110 USD at today's 1.0
            (days_ago(2).to_string(), d("100"), d("100")),  // 100 USD
            (today().to_string(), d("100"), d("100")),
        ]
    );
}

/// A PEA that bought 10 KEPT at 80 four days ago and sold 5 of them at 90 two days ago, priced at
/// 90 every day, with its live point today.
async fn pea_after_a_sale(app: &TestApp, member: i64) -> Account {
    let pea = insert_account(app, &synced_account(member, "PEA", AccountType::Pea, "EUR")).await;
    anchor(app, pea.id, today(), "950").await;
    for day in 1..=4 {
        price(app, "KEPT", days_ago(day), "90").await;
    }
    for (day, kind, quantity, unit) in [
        (4, TransactionType::Buy, "10", "80"),
        (2, TransactionType::Sell, "5", "90"),
    ] {
        trade(app, pea.id, days_ago(day), kind, "KEPT", quantity, unit).await;
    }
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "KEPT".to_owned(),
            quantity: d("5"),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();
    // Known before any day is drawn: the clock of the app is two hours behind `now()`.
    stored_at(app, "true", app.state.clock.now()).await;
    pea
}

pub(super) fn cash(days: &[(u64, &str)]) -> BTreeMap<NaiveDate, Decimal> {
    days.iter()
        .map(|(day, eur)| (days_ago(*day), d(eur)))
        .collect()
}

/// The account's only position; none for zero shares.
async fn holds(app: &TestApp, pea: &Account, ticker: &str, quantity: &str) {
    let position = picsou::ledger::model::HoldingDraft {
        ticker: ticker.to_owned(),
        quantity: d(quantity),
        ..Default::default()
    };
    let held = if position.quantity.is_zero() {
        vec![]
    } else {
        vec![position]
    };
    let mut tx = app.state.db.begin().await.unwrap();
    picsou::ledger::holdings::replace_all(&mut tx.as_handle(), pea.id, &held, now())
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn balances_of(app: &TestApp, account_id: i64) -> Vec<(String, Decimal)> {
    snapshots_of(app, account_id)
        .await
        .into_iter()
        .map(|(date, balance, _)| (date, balance))
        .collect()
}

async fn stored_at(app: &TestApp, which: &str, at: DateTime<Utc>) {
    picsou::db::query(&format!(
        "UPDATE \"transaction\" SET created_at = $1 WHERE {which}"
    ))
    .bind(at)
    .execute(&app.state.db)
    .await
    .unwrap();
}

/// The transactions a later sync brought.
async fn stored_an_hour_later(app: &TestApp, which: &str) {
    stored_at(app, which, now() + chrono::Duration::hours(1)).await;
}

pub(super) async fn sync_with_cash(
    app: &TestApp,
    member: i64,
    pea: &Account,
    read: Option<BTreeMap<NaiveDate, Decimal>>,
) -> usize {
    reconstruct::reconstruct_accounts_with_cash(
        &app.state,
        member,
        &[pea.id],
        &HashMap::from([(pea.id, read)]),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn the_proceeds_of_a_sale_stay_in_the_history_as_cash() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;

    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50"), (2, "500")]))).await;

    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(4).to_string(), d("950"), d("850")),
            // A day without a movement carries the cash of the day before.
            (days_ago(3).to_string(), d("950"), d("850")),
            (days_ago(2).to_string(), d("950"), d("900")),
            (days_ago(1).to_string(), d("950"), d("900")),
            (today().to_string(), d("950"), d("950")),
        ]
    );
}

#[tokio::test]
async fn the_first_cash_read_redraws_the_drawn_days_once_and_keeps_the_syncs_own_points() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    // The point a sync wrote on its own day counts the cash already.
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at) \
         VALUES ($1, $2, 961, 911, 'DERIVED', $3)",
    )
    .bind(pea.id)
    .bind(days_ago(1))
    .bind(now() - chrono::Duration::days(1))
    .execute(&app.state.db)
    .await
    .unwrap();
    reconstruct::reconstruct_accounts(&app.state, member, &[pea.id])
        .await
        .unwrap();
    assert_eq!(snapshots_of(&app, pea.id).await[2].1, d("450"));

    // Cash known from two days ago only: the days before it stay the securities alone.
    sync_with_cash(&app, member, &pea, Some(cash(&[(2, "500")]))).await;

    let drawn = snapshots_of(&app, pea.id).await;
    assert_eq!(
        drawn,
        vec![
            (days_ago(4).to_string(), d("900"), d("800")),
            (days_ago(3).to_string(), d("900"), d("800")),
            (days_ago(2).to_string(), d("950"), d("900")),
            (days_ago(1).to_string(), d("961"), d("911")),
            (today().to_string(), d("950"), d("950")),
        ]
    );
    // The same answer again changes nothing; one that reaches further back redraws those days.
    let again = Some(cash(&[(2, "500")]));
    assert_eq!(sync_with_cash(&app, member, &pea, again).await, 0);
    let further = Some(cash(&[(4, "50"), (2, "500")]));
    assert_eq!(sync_with_cash(&app, member, &pea, further).await, 2);
    assert_eq!(snapshots_of(&app, pea.id).await[0].1, d("950"));
}

#[tokio::test]
async fn cash_not_read_leaves_the_holes_of_an_account_whose_cash_is_known() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    // Never read: drawn with the securities alone, as before.
    assert_eq!(sync_with_cash(&app, member, &pea, None).await, 4);
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50"), (2, "500")]))).await;
    picsou::db::query("DELETE FROM balance_snapshot WHERE account_id = $1 AND date = $2")
        .bind(pea.id)
        .bind(days_ago(1))
        .execute(&app.state.db)
        .await
        .unwrap();

    assert_eq!(sync_with_cash(&app, member, &pea, None).await, 0);
    assert_eq!(snapshots_of(&app, pea.id).await.len(), 4);

    // Read again, over a window that starts later: the older cash is kept, the hole is drawn.
    let window = Some(cash(&[(2, "500")]));
    assert_eq!(sync_with_cash(&app, member, &pea, window).await, 1);
    let drawn = snapshots_of(&app, pea.id).await;
    assert_eq!((drawn[0].1, drawn[3].1), (d("950"), d("950")));
}

#[tokio::test]
async fn a_day_with_everything_sold_is_worth_its_cash_when_it_is_known() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "900").await;
    price(&app, "KEPT", days_ago(4), "90").await;
    for (day, kind) in [(4, TransactionType::Buy), (3, TransactionType::Sell)] {
        trade(&app, pea.id, days_ago(day), kind, "KEPT", "10", "90").await;
    }

    sync_with_cash(
        &app,
        member,
        &pea,
        Some(cash(&[(4, "0"), (3, "900"), (2, "0")])),
    )
    .await;

    // Two days ago the cash left too: the account is known to be empty.
    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(4).to_string(), d("900"), d("900")),
            (days_ago(3).to_string(), d("900"), d("900")),
            (days_ago(2).to_string(), d("0"), d("0")),
            (days_ago(1).to_string(), d("0"), d("0")),
            (today().to_string(), d("900"), d("900")),
        ]
    );
}

#[tokio::test]
async fn a_movement_posted_after_the_days_were_drawn_corrects_them() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50"), (2, "500")]))).await;

    // A dividend valued yesterday, posted since; the days before it do not change.
    let late = Some(cash(&[(4, "50"), (2, "500"), (1, "520")]));
    assert_eq!(sync_with_cash(&app, member, &pea, late).await, 1);

    let drawn = snapshots_of(&app, pea.id).await;
    assert_eq!((drawn[2].1, drawn[3].1), (d("950"), d("970")));
}

#[tokio::test]
async fn shares_gone_without_a_trade_do_not_leave_a_day_worth_its_cash_alone() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "90").await;
    for (day, ticker) in [(4, "GONE"), (1, "KEPT")] {
        price(&app, ticker, days_ago(day), "90").await;
        trade(
            &app,
            pea.id,
            days_ago(day),
            TransactionType::Buy,
            ticker,
            "1",
            "90",
        )
        .await;
    }
    picsou::ledger::holdings::insert(
        &app.state.db,
        pea.id,
        &picsou::ledger::model::HoldingDraft {
            ticker: "KEPT".to_owned(),
            quantity: d("1"),
            ..Default::default()
        },
        now(),
    )
    .await
    .unwrap();

    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50")]))).await;

    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(1).to_string(), d("140"), d("140")),
            (today().to_string(), d("90"), d("90")),
        ]
    );
}

#[tokio::test]
async fn shares_the_replay_cannot_see_keep_a_day_from_being_all_cash() {
    // Transferred in without a trade, and quoted: still held today, or sold since.
    for (still_held, sold) in [(Some("100"), None), (None, Some("100"))] {
        let (app, member) = app().await;
        let pea = insert_account(
            &app,
            &synced_account(member, "PEA", AccountType::Pea, "EUR"),
        )
        .await;
        anchor(&app, pea.id, today(), "900").await;
        price(&app, "KEPT", days_ago(4), "90").await;
        price(&app, "MOVED", days_ago(4), "100").await;
        for (day, kind) in [(4, TransactionType::Buy), (3, TransactionType::Sell)] {
            trade(&app, pea.id, days_ago(day), kind, "KEPT", "10", "90").await;
        }
        if let Some(quantity) = sold {
            trade(
                &app,
                pea.id,
                days_ago(1),
                TransactionType::Sell,
                "MOVED",
                quantity,
                "100",
            )
            .await;
        }
        if let Some(quantity) = still_held {
            picsou::ledger::holdings::insert(
                &app.state.db,
                pea.id,
                &picsou::ledger::model::HoldingDraft {
                    ticker: "MOVED".to_owned(),
                    quantity: d(quantity),
                    ..Default::default()
                },
                now(),
            )
            .await
            .unwrap();
        }

        sync_with_cash(&app, member, &pea, Some(cash(&[(4, "0"), (3, "900")]))).await;

        let drawn = snapshots_of(&app, pea.id).await;
        assert_eq!(drawn.len(), 2, "only the purchase day and today: {drawn:?}");
    }
}

#[tokio::test]
async fn a_trade_without_an_instrument_keeps_a_day_from_being_all_cash() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "900").await;
    price(&app, "KEPT", days_ago(4), "90").await;
    for (day, kind) in [(4, TransactionType::Buy), (3, TransactionType::Sell)] {
        trade(&app, pea.id, days_ago(day), kind, "KEPT", "10", "90").await;
    }
    // The proceeds went into a fund the provider gives no ISIN for.
    let mut fund = NewTransaction::new(pea.id, days_ago(2), "FUND", d("-900"));
    fund.is_manual = false;
    fund.tx_type = Some(TransactionType::Buy);
    fund.quantity = Some(d("1"));
    transactions::insert(&app.state.db, &fund, now())
        .await
        .unwrap();

    sync_with_cash(
        &app,
        member,
        &pea,
        Some(cash(&[(4, "0"), (3, "900"), (2, "0")])),
    )
    .await;

    assert_eq!(snapshots_of(&app, pea.id).await.len(), 2);
}

#[tokio::test]
async fn a_late_movement_rewrites_only_the_days_whose_cash_it_changes() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50"), (2, "500")]))).await;
    // The price of an older day changed since it was drawn: the day keeps its figure.
    picsou::db::query("UPDATE price_snapshot SET price_eur = 10 WHERE date = $1")
        .bind(days_ago(4))
        .execute(&app.state.db)
        .await
        .unwrap();

    let late = Some(cash(&[(4, "50"), (2, "500"), (1, "520")]));
    assert_eq!(sync_with_cash(&app, member, &pea, late).await, 1);

    let drawn = snapshots_of(&app, pea.id).await;
    assert_eq!((drawn[0].1, drawn[3].1), (d("950"), d("970")));
}

#[tokio::test]
async fn a_share_movement_or_a_shortfall_keeps_a_day_from_being_all_cash() {
    // KEPT is bought then sold; the shares of MOVED leave no trace the replay can value.
    for untyped in [true, false] {
        let (app, member) = app().await;
        let pea = insert_account(
            &app,
            &synced_account(member, "PEA", AccountType::Pea, "EUR"),
        )
        .await;
        anchor(&app, pea.id, today(), "900").await;
        price(&app, "KEPT", days_ago(4), "90").await;
        for (day, kind) in [(4, TransactionType::Buy), (3, TransactionType::Sell)] {
            trade(&app, pea.id, days_ago(day), kind, "KEPT", "10", "90").await;
        }
        if untyped {
            let mut movement = NewTransaction::new(pea.id, days_ago(1), "TRANSFER", d("0"));
            movement.is_manual = false;
            movement.ticker = Some("MOVED".to_owned());
            movement.quantity = Some(d("5"));
            transactions::insert(&app.state.db, &movement, now())
                .await
                .unwrap();
        } else {
            for (day, kind) in [(2, TransactionType::Sell), (1, TransactionType::Buy)] {
                trade(&app, pea.id, days_ago(day), kind, "MOVED", "5", "10").await;
            }
        }

        sync_with_cash(&app, member, &pea, Some(cash(&[(4, "0"), (3, "900")]))).await;

        assert_eq!(
            snapshots_of(&app, pea.id).await.len(),
            2,
            "untyped={untyped}"
        );
    }
}

#[tokio::test]
async fn a_trade_posted_after_the_day_was_drawn_moves_the_shares_with_the_cash() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "900").await;
    for day in 1..=4 {
        price(&app, "KEPT", days_ago(day), "90").await;
    }
    trade(
        &app,
        pea.id,
        days_ago(4),
        TransactionType::Buy,
        "KEPT",
        "10",
        "90",
    )
    .await;
    holds(&app, &pea, "KEPT", "10").await;
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "0")]))).await;

    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Sell,
        "KEPT",
        "5",
        "90",
    )
    .await;
    stored_an_hour_later(&app, "tx_type = 'SELL'").await;
    holds(&app, &pea, "KEPT", "5").await;
    // Without a price the day keeps its figure; the days before the sale are not concerned.
    picsou::db::query("UPDATE price_snapshot SET ticker = 'AWAY' WHERE date = $1")
        .bind(days_ago(1))
        .execute(&app.state.db)
        .await
        .unwrap();
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "0"), (2, "450")]))).await;

    assert_eq!(
        snapshots_of(&app, pea.id).await,
        [4, 3, 2, 1, 0].map(|ago| (days_ago(ago).to_string(), d("900"), d("900")))
    );
}

#[tokio::test]
async fn an_alias_rebuild_keeps_a_sold_out_day_a_later_movement_makes_doubtful() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "900").await;
    price(&app, "KEPT", days_ago(4), "90").await;
    for (day, kind) in [(4, TransactionType::Buy), (3, TransactionType::Sell)] {
        trade(&app, pea.id, days_ago(day), kind, "KEPT", "10", "90").await;
    }
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "0"), (3, "900")]))).await;
    let drawn = snapshots_of(&app, pea.id).await;
    assert_eq!(drawn.len(), 5);
    let mut movement = NewTransaction::new(pea.id, today(), "TRANSFER", d("0"));
    movement.is_manual = false;
    movement.ticker = Some("MOVED".to_owned());
    movement.quantity = Some(d("5"));
    transactions::insert(&app.state.db, &movement, now())
        .await
        .unwrap();

    reconstruct::rebuild_securities_history(&app.state, member, "KEPT")
        .await
        .unwrap();

    assert_eq!(snapshots_of(&app, pea.id).await, drawn);
}

#[tokio::test]
async fn past_balances_another_import_stored_never_count_the_cash_twice() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    // A Finary import stores past totals, cash included, the day it runs.
    for (day, total) in [(6, "700"), (3, "950")] {
        snapshots::insert(
            &app.state.db,
            &NewSnapshot::derived(pea.id, days_ago(day), d(total), d(total)),
            now(),
        )
        .await
        .unwrap();
    }

    // It also replaces the ledger, which the next sync stores again.
    stored_an_hour_later(&app, "tx_type IS NOT NULL").await;

    let read = Some(cash(&[(7, "50"), (2, "500")]));
    sync_with_cash(&app, member, &pea, read).await;

    let drawn = snapshots_of(&app, pea.id).await;
    // Before the first trade nothing is replayed: the import's figure stays. After it, the day is
    // the replay's: 10 shares at 90 and 50 of cash.
    assert_eq!(drawn[0], (days_ago(6).to_string(), d("700"), d("700")));
    assert_eq!(drawn[2], (days_ago(3).to_string(), d("950"), d("850")));
}

/// The same import when it names the trades as the bank does: the rows stay in place, as old as
/// they were.
#[tokio::test]
async fn past_balances_another_import_stored_never_count_the_cash_twice_when_it_keeps_the_trades() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    snapshots::insert(
        &app.state.db,
        &NewSnapshot::derived(pea.id, days_ago(3), d("950"), d("950")),
        now(),
    )
    .await
    .unwrap();
    let reported = [4, 2].map(|day| NewTransaction::new(pea.id, days_ago(day), "KEPT", d("0")));
    transactions::replace_synced(
        &mut app.state.db.pool_handle(),
        pea.id,
        &reported,
        &HashMap::new(),
        now(),
    )
    .await
    .unwrap();

    let read = Some(cash(&[(7, "50"), (2, "500")]));
    sync_with_cash(&app, member, &pea, read).await;

    let drawn = snapshots_of(&app, pea.id).await;
    let day = days_ago(3).to_string();
    let day = drawn.iter().find(|row| row.0 == day).unwrap();
    assert_eq!((day.1, day.2), (d("950"), d("850")));
}

/// Its first days are drawn again with a gain; the older ones are still totals when a longer read
/// gives their cash.
#[tokio::test]
async fn past_balances_another_import_stored_never_count_the_cash_twice_over_two_reads() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    for day in 1..=4 {
        snapshots::insert(
            &app.state.db,
            &NewSnapshot::derived(pea.id, days_ago(day), d("950"), d("950")),
            now(),
        )
        .await
        .unwrap();
    }
    let invested = async || -> Vec<Decimal> {
        let days = snapshots_of(&app, pea.id).await;
        assert!(days.iter().all(|day| day.1 == d("950")), "{days:?}");
        days[..4].iter().map(|day| day.2).collect()
    };

    sync_with_cash(&app, member, &pea, Some(cash(&[(2, "500")]))).await;
    assert_eq!(invested().await, ["950", "950", "900", "900"].map(d));

    let longer = Some(cash(&[(4, "50"), (2, "500")]));
    sync_with_cash(&app, member, &pea, longer).await;
    assert_eq!(invested().await, ["850", "850", "900", "900"].map(d));
}

#[tokio::test]
async fn the_cash_corrects_drawn_days_without_any_price_and_touches_nothing_else() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    reconstruct::reconstruct_accounts(&app.state, member, &[pea.id])
        .await
        .unwrap();
    // A balance typed by hand, a point a sync wrote on its own day, and no price left at all.
    for (day, balance, source, written) in [(3, "777", "MANUAL", 0), (1, "961", "DERIVED", 1)] {
        picsou::db::query(
            "UPDATE balance_snapshot SET balance = $3, invested_amount = $3, \
             source = $4, created_at = $5 \
             WHERE account_id = $1 AND date = $2",
        )
        .bind(pea.id)
        .bind(days_ago(day))
        .bind(d(balance))
        .bind(source)
        .bind(now() - chrono::Duration::days(written))
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    picsou::db::query("DELETE FROM price_snapshot")
        .execute(&app.state.db)
        .await
        .unwrap();

    let read = Some(cash(&[(4, "50"), (2, "500")]));
    assert_eq!(sync_with_cash(&app, member, &pea, read).await, 2);

    assert_eq!(
        snapshots_of(&app, pea.id).await,
        vec![
            (days_ago(4).to_string(), d("950"), d("850")),
            (days_ago(3).to_string(), d("777"), d("777")),
            (days_ago(2).to_string(), d("950"), d("900")),
            (days_ago(1).to_string(), d("961"), d("961")),
            (today().to_string(), d("950"), d("950")),
        ]
    );
}

#[tokio::test]
async fn shares_gone_since_a_day_was_drawn_stay_in_it_when_its_cash_changes() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    reconstruct::reconstruct_accounts(&app.state, member, &[pea.id])
        .await
        .unwrap();
    // A reverse split: today's holding is a tenth of the shares the past days rightly count.
    picsou::db::query("UPDATE account_holding SET quantity = 0.5 WHERE account_id = $1")
        .bind(pea.id)
        .execute(&app.state.db)
        .await
        .unwrap();

    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50"), (2, "500")]))).await;

    let balances: Vec<Decimal> = snapshots_of(&app, pea.id)
        .await
        .into_iter()
        .map(|(_, balance, _)| balance)
        .collect();
    assert_eq!(balances, ["950", "950", "950", "950", "950"].map(d));
}

#[tokio::test]
async fn an_alias_rebuild_still_removes_a_sold_day_whose_cash_is_unknown() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "900").await;
    for day in 1..=4 {
        price(&app, "KEPT", days_ago(day), "90").await;
    }
    trade(
        &app,
        pea.id,
        days_ago(4),
        TransactionType::Buy,
        "KEPT",
        "10",
        "90",
    )
    .await;
    reconstruct::reconstruct_accounts(&app.state, member, &[pea.id])
        .await
        .unwrap();
    trade(
        &app,
        pea.id,
        days_ago(2),
        TransactionType::Sell,
        "KEPT",
        "10",
        "90",
    )
    .await;

    reconstruct::rebuild_securities_history(&app.state, member, "KEPT")
        .await
        .unwrap();

    assert_eq!(snapshots_of(&app, pea.id).await.len(), 3);
}

#[tokio::test]
async fn a_purchase_moved_to_a_later_day_leaves_its_cash_alone_on_the_days_before() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "1800").await;
    for day in 1..=4 {
        price(&app, "KEPT", days_ago(day), "90").await;
    }
    for day in [4, 3] {
        trade(
            &app,
            pea.id,
            days_ago(day),
            TransactionType::Buy,
            "KEPT",
            "10",
            "90",
        )
        .await;
    }
    stored_at(&app, "true", app.state.clock.now()).await;
    holds(&app, &pea, "KEPT", "20").await;
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "900"), (3, "0")]))).await;
    assert_eq!(snapshots_of(&app, pea.id).await[1].1, d("1800"));

    // The provider corrects the second purchase's date: its row is replaced by one dated later.
    picsou::db::query("UPDATE \"transaction\" SET date = $2, created_at = $3 WHERE date = $1")
        .bind(days_ago(3))
        .bind(days_ago(1))
        .bind(now())
        .execute(&app.state.db)
        .await
        .unwrap();
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "900"), (1, "0")]))).await;

    assert_eq!(
        balances_of(&app, pea.id).await,
        [4, 3, 2, 1, 0].map(|ago| (days_ago(ago).to_string(), d("1800")))
    );
}

#[tokio::test]
async fn shares_redeemed_without_a_trade_are_not_counted_with_their_proceeds() {
    let (app, member) = app().await;
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
    )
    .await;
    anchor(&app, pea.id, today(), "900").await;
    for day in 1..=4 {
        price(&app, "GONE", days_ago(day), "90").await;
    }
    trade(
        &app,
        pea.id,
        days_ago(4),
        TransactionType::Buy,
        "GONE",
        "10",
        "90",
    )
    .await;
    stored_at(&app, "true", app.state.clock.now()).await;
    holds(&app, &pea, "GONE", "10").await;
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "0")]))).await;

    // Redeemed two days ago, shown today: an untyped exit, and its cash.
    let mut exit = NewTransaction::new(pea.id, days_ago(2), "REDEMPTION", d("900"));
    exit.is_manual = false;
    exit.ticker = Some("GONE".to_owned());
    exit.quantity = Some(d("10"));
    transactions::insert(&app.state.db, &exit, now())
        .await
        .unwrap();
    holds(&app, &pea, "GONE", "0").await;
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "0"), (2, "900")]))).await;

    assert_eq!(
        balances_of(&app, pea.id).await,
        [4, 3, 2, 1, 0].map(|ago| (days_ago(ago).to_string(), d("900")))
    );

    // An alias rebuild cannot value those days any more: they keep their row.
    let drawn = snapshots_of(&app, pea.id).await;
    reconstruct::rebuild_securities_history(&app.state, member, "GONE")
        .await
        .unwrap();
    assert_eq!(snapshots_of(&app, pea.id).await, drawn);
}

/// 100 SPLIT bought four days ago at 9 and drawn at 900, become 10 today by a reverse split.
async fn pea_split_since(app: &TestApp, member: i64, known: &[(u64, &str)]) -> Account {
    let pea = insert_account(app, &synced_account(member, "PEA", AccountType::Pea, "EUR")).await;
    anchor(app, pea.id, today(), "900").await;
    for day in 1..=4 {
        price(app, "SPLIT", days_ago(day), "9").await;
    }
    trade(
        app,
        pea.id,
        days_ago(4),
        TransactionType::Buy,
        "SPLIT",
        "100",
        "9",
    )
    .await;
    stored_at(app, "true", app.state.clock.now()).await;
    holds(app, &pea, "SPLIT", "100").await;
    sync_with_cash(app, member, &pea, Some(cash(known))).await;
    holds(app, &pea, "SPLIT", "10").await;
    pea
}

#[tokio::test]
async fn a_late_movement_after_a_reverse_split_never_divides_the_days_before_it() {
    let (app, member) = app().await;
    let pea = pea_split_since(&app, member, &[(4, "0")]).await;

    // A dividend valued three days ago, posted after the split.
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "0"), (3, "20")]))).await;

    assert_eq!(
        balances_of(&app, pea.id).await,
        [4, 3, 2, 1, 0].map(|ago| (days_ago(ago).to_string(), d("900")))
    );
}

#[tokio::test]
async fn a_renamed_trade_does_not_stop_the_first_cash_when_the_replay_agrees() {
    let (app, member) = app().await;
    let pea = pea_split_since(&app, member, &[]).await;
    // Drawn again after the split, at ten shares, then the trade's row is stored anew.
    picsou::db::query("DELETE FROM balance_snapshot WHERE date < $1")
        .bind(today())
        .execute(&app.state.db)
        .await
        .unwrap();
    reconstruct::reconstruct_accounts(&app.state, member, &[pea.id])
        .await
        .unwrap();
    stored_an_hour_later(&app, "true").await;

    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50")]))).await;

    let drawn = snapshots_of(&app, pea.id).await;
    assert_eq!((drawn[0].1, drawn[3].1), (d("140"), d("140")));
}

#[tokio::test]
async fn a_day_kept_without_its_cash_gets_it_once_the_replay_agrees() {
    let (app, member) = app().await;
    let pea = pea_split_since(&app, member, &[]).await;
    // Drawn at 100 shares, 900, before the split; its trade is stored anew since.
    stored_an_hour_later(&app, "true").await;
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50")]))).await;
    // The replay only knows ten shares: the days keep their figure, without the cash.
    assert_eq!(snapshots_of(&app, pea.id).await[3].1, d("900"));

    // Today's count agrees with the ledger but for one share, and yesterday's cash changes: the
    // replay still disagrees.
    holds(&app, &pea, "SPLIT", "99").await;
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50"), (1, "60")]))).await;
    assert_eq!(snapshots_of(&app, pea.id).await[3].1, d("900"));

    // Yesterday was drawn at 99 shares after all: the replay agrees, and its cash is added.
    picsou::db::query("UPDATE balance_snapshot SET balance = 891 WHERE date = $1")
        .bind(days_ago(1))
        .execute(&app.state.db)
        .await
        .unwrap();
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50"), (1, "70")]))).await;
    assert_eq!(snapshots_of(&app, pea.id).await[3].1, d("961"));
}

#[tokio::test]
async fn a_day_kept_for_want_of_a_price_gets_its_cash_when_the_price_is_back() {
    let (app, member) = app().await;
    let pea = pea_split_since(&app, member, &[]).await;
    holds(&app, &pea, "SPLIT", "100").await;
    // A trade stored since the days were drawn, and no price left for yesterday.
    stored_an_hour_later(&app, "true").await;
    picsou::db::query("UPDATE price_snapshot SET ticker = 'AWAY' WHERE date = $1")
        .bind(days_ago(1))
        .execute(&app.state.db)
        .await
        .unwrap();
    let read = || Some(cash(&[(4, "20")]));
    assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 3);
    assert_eq!(snapshots_of(&app, pea.id).await[3].1, d("900"));

    price(&app, "SPLIT", days_ago(1), "9").await;

    assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 1);
    let drawn = snapshots_of(&app, pea.id).await;
    assert_eq!((drawn[3].1, drawn[3].2), (d("920"), d("920")));
    // Never a second time.
    for _ in 0..2 {
        assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 0);
    }
    assert_eq!(snapshots_of(&app, pea.id).await, drawn);
}

#[tokio::test]
async fn a_late_trade_counts_on_a_day_whose_cash_becomes_known_as_zero() {
    let (app, member) = app().await;
    let pea = pea_split_since(&app, member, &[]).await;
    // Ten more shares bought three days ago with a deposit of that day, stored since.
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "SPLIT",
        "10",
        "9",
    )
    .await;
    stored_an_hour_later(&app, "quantity = 10").await;
    holds(&app, &pea, "SPLIT", "110").await;

    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "0"), (3, "0")]))).await;

    let drawn = balances_of(&app, pea.id).await;
    assert_eq!(drawn[0].1, d("900"));
    assert_eq!([&drawn[1].1, &drawn[2].1, &drawn[3].1], [&d("990"); 3]);
}

#[tokio::test]
async fn identical_reads_never_add_the_cash_a_day_already_counts() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    reconstruct::reconstruct_accounts(&app.state, member, &[pea.id])
        .await
        .unwrap();
    // 450 of cash beside 450 of shares, a day without cash, and every trade stored since.
    stored_an_hour_later(&app, "true").await;
    let read = || Some(cash(&[(4, "0"), (3, "50"), (2, "450")]));
    sync_with_cash(&app, member, &pea, read()).await;
    let drawn = snapshots_of(&app, pea.id).await;
    assert_eq!(
        drawn.iter().map(|day| day.1).collect::<Vec<_>>(),
        ["900", "950", "900", "900", "950"].map(d)
    );

    for _ in 0..3 {
        assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 0);
    }
    assert_eq!(snapshots_of(&app, pea.id).await, drawn);
}

#[tokio::test]
async fn an_ibkr_account_keeps_its_own_pass() {
    let (app, member) = app().await;
    let pea = pea_after_a_sale(&app, member).await;
    reconstruct::reconstruct_accounts(&app.state, member, &[pea.id])
        .await
        .unwrap();
    let drawn = snapshots_of(&app, pea.id).await;
    picsou::db::query(
        "INSERT INTO ibkr_cash_history (account_id, date, cash_eur) VALUES ($1, $2, 50)",
    )
    .bind(pea.id)
    .bind(days_ago(4))
    .execute(&app.state.db)
    .await
    .unwrap();

    reconstruct::reconstruct_accounts(&app.state, member, &[pea.id])
        .await
        .unwrap();

    // Its days are drawn again with that cash by the IBKR import, once, not by this sweep.
    assert_eq!(snapshots_of(&app, pea.id).await, drawn);
}

/// Takes the prices of these days away, or gives them back.
async fn prices_away(app: &TestApp, days: &[u64], away: bool) {
    let (from, to) = if away {
        ("SPLIT", "AWAY")
    } else {
        ("AWAY", "SPLIT")
    };
    for day in days {
        picsou::db::query("UPDATE price_snapshot SET ticker = $1 WHERE ticker = $2 AND date = $3")
            .bind(to)
            .bind(from)
            .bind(days_ago(*day))
            .execute(&app.state.db)
            .await
            .unwrap();
    }
}

async fn balances_only(app: &TestApp, pea: &Account) -> Vec<Decimal> {
    balances_of(app, pea.id)
        .await
        .into_iter()
        .map(|(_, balance)| balance)
        .collect()
}

/// Days of ours written together without any gain nor loss look like another import's totals: without
/// a price they wait, instead of moving by their cash at once.
#[tokio::test]
async fn a_day_worth_its_cost_waits_for_its_price_to_get_its_cash() {
    let (app, member) = app().await;
    let pea = pea_split_since(&app, member, &[]).await;
    holds(&app, &pea, "SPLIT", "100").await;
    let read = || Some(cash(&[(4, "20")]));
    prices_away(&app, &[1], true).await;

    assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 3);
    let waiting = snapshots_of(&app, pea.id).await;
    assert_eq!((waiting[2].1, waiting[2].2), (d("920"), d("920")));
    assert_eq!((waiting[3].1, waiting[3].2), (d("900"), d("900")));
    assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 0);

    prices_away(&app, &[1], false).await;

    assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 1);
    let drawn = snapshots_of(&app, pea.id).await;
    assert_eq!((drawn[3].1, drawn[3].2), (d("920"), d("920")));
    assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 0);
    assert_eq!(snapshots_of(&app, pea.id).await, drawn);
}

#[tokio::test]
async fn a_day_worth_its_cost_moves_by_its_cash_as_the_days_written_with_it_do() {
    // With every price; without any; after a reverse split, which the replay cannot follow.
    for case in ["priced", "unpriced", "split"] {
        let (app, member) = app().await;
        let pea = pea_after_a_sale(&app, member).await;
        // Three days ago the price was the purchase price.
        picsou::db::query("UPDATE price_snapshot SET price_eur = 80 WHERE date = $1")
            .bind(days_ago(3))
            .execute(&app.state.db)
            .await
            .unwrap();
        reconstruct::reconstruct_accounts(&app.state, member, &[pea.id])
            .await
            .unwrap();
        let before = snapshots_of(&app, pea.id).await;
        assert_eq!((before[1].1, before[1].2), (d("800"), d("800")));
        match case {
            "unpriced" => {
                picsou::db::query("DELETE FROM price_snapshot")
                    .execute(&app.state.db)
                    .await
                    .unwrap();
            }
            "split" => holds(&app, &pea, "KEPT", "0.5").await,
            _ => {}
        }

        sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50"), (2, "500")]))).await;

        let mut expected = before;
        for (day, eur) in expected.iter_mut().zip(["50", "50", "500", "500"]) {
            day.1 += d(eur);
            day.2 += d(eur);
        }
        assert_eq!(snapshots_of(&app, pea.id).await, expected, "{case}");
    }
}

#[tokio::test]
async fn a_known_cash_that_changes_without_a_price_is_counted_when_the_price_is_back() {
    // Days kept one after the other, then apart: the day after each goes on with the new cash.
    for missing in [&[1][..], &[4, 3], &[4, 2]] {
        let (app, member) = app().await;
        let pea = pea_split_since(&app, member, &[(4, "100")]).await;
        holds(&app, &pea, "SPLIT", "100").await;
        assert_eq!(balances_only(&app, &pea).await[..4], ["1000"; 4].map(d));

        prices_away(&app, missing, true).await;
        let read = || Some(cash(&[(4, "120")]));
        let written = 4 - missing.len();
        assert_eq!(sync_with_cash(&app, member, &pea, read()).await, written);
        let expected = [4, 3, 2, 1].map(|ago| {
            d(if missing.contains(&ago) {
                "1000"
            } else {
                "1020"
            })
        });
        assert_eq!(balances_only(&app, &pea).await[..4], expected);
        // Asked again without a price, then a sync that could not read the page.
        assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 0);
        assert_eq!(sync_with_cash(&app, member, &pea, None).await, 0);

        prices_away(&app, missing, false).await;

        assert_eq!(
            sync_with_cash(&app, member, &pea, read()).await,
            missing.len()
        );
        let drawn = snapshots_of(&app, pea.id).await;
        for day in &drawn[..4] {
            assert_eq!((day.1, day.2), (d("1020"), d("1020")));
        }
        for _ in 0..3 {
            assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 0);
        }
        assert_eq!(snapshots_of(&app, pea.id).await, drawn);
    }
}

#[tokio::test]
async fn a_day_kept_with_wrong_shares_gets_both_the_shares_and_the_cash() {
    let (app, member) = app().await;
    let pea = pea_split_since(&app, member, &[]).await;
    // Ten more shares stored after the days were drawn, while yesterday has no price.
    trade(
        &app,
        pea.id,
        days_ago(3),
        TransactionType::Buy,
        "SPLIT",
        "10",
        "9",
    )
    .await;
    stored_an_hour_later(&app, "quantity = 10").await;
    holds(&app, &pea, "SPLIT", "110").await;
    prices_away(&app, &[1], true).await;
    let read = || Some(cash(&[(4, "50")]));
    sync_with_cash(&app, member, &pea, read()).await;
    assert_eq!(
        balances_only(&app, &pea).await[..4],
        ["950", "1040", "1040", "900"].map(d)
    );

    prices_away(&app, &[1], false).await;
    assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 1);

    assert_eq!(balances_only(&app, &pea).await[3], d("1040"));
}

#[tokio::test]
async fn an_alias_rebuild_during_the_wait_is_completed_by_the_next_sync() {
    let (app, member) = app().await;
    let pea = pea_split_since(&app, member, &[(4, "100")]).await;
    holds(&app, &pea, "SPLIT", "100").await;
    prices_away(&app, &[1], true).await;
    let read = || Some(cash(&[(4, "120")]));
    sync_with_cash(&app, member, &pea, read()).await;
    prices_away(&app, &[1], false).await;

    // Drawn with the cash its figure counted, as every other day.
    reconstruct::rebuild_securities_history(&app.state, member, "SPLIT")
        .await
        .unwrap();
    assert_eq!(
        balances_only(&app, &pea).await[..4],
        ["1020", "1020", "1020", "1000"].map(d)
    );

    assert_eq!(sync_with_cash(&app, member, &pea, read()).await, 1);
    assert_eq!(balances_only(&app, &pea).await[..4], ["1020"; 4].map(d));
}
