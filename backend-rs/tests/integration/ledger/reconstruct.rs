//! Integration tests for the shared history sweep (`ledger::reconstruct`), on both engines:
//! skips, anchor handling, overwrite protection, one-rate FX conversion, per-account failure
//! isolation. The TestApp clock is fixed at 2026-01-15.

use chrono::{DateTime, Days, NaiveDate, TimeZone, Utc};
use http::StatusCode;
use picsou::db::AsDbHandle;
use picsou::error::AppError;
use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{Account, AccountType, NewTransaction, TransactionType};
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
    )
    .await
    .unwrap();
    let c2 = reconstruct(&mut tx.as_handle(), &cto, &prices, d("500"), today(), now())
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

async fn price(app: &TestApp, ticker: &str, date: NaiveDate, eur: &str) {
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

async fn trade(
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
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("800"), today(), now())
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
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("800"), today(), now())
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
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("800"), today(), now())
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
    reconstruct(&mut tx.as_handle(), pea, &prices, d("1000"), today(), now())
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
async fn an_account_whose_traded_lines_are_all_unpriced_is_drawn() {
    // Nothing to wait for: no traded line could ever get a price, so this is not an outage.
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
        days_ago(2),
        TransactionType::Buy,
        "UNLISTED",
        "100",
        "4",
    )
    .await;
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
    // No buy-in nor reported P&L: the line's basis is its value.
    assert_eq!(history[0], (days_ago(2).to_string(), d("500"), d("500")));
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
    let pea = insert_account(
        &app,
        &synced_account(member, "PEA", AccountType::Pea, "EUR"),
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
    assert_eq!(history[0], (days_ago(2).to_string(), d("500"), d("500")));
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
