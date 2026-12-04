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

/// A synced row: a trade when `kind` is set, else an untyped zero-amount movement.
async fn movement(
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
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("100"), today(), now())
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
        // A reverse split: the same ticker out and in.
        vec![("OLD", "5"), ("OLD", "1")],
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
    // Sold two days later: held, and priced, only until then.
    movement(
        &app,
        pea.id,
        days_ago(497),
        Some(TransactionType::Sell),
        "NEW",
        "5",
    )
    .await;
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("100"), today(), now())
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
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("100"), today(), now())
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
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("100"), today(), now())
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
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("100"), today(), now())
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
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("100"), today(), now())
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
    reconstruct(&mut tx.as_handle(), &pea, &prices, d("100"), today(), now())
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
    reconstruct(&mut tx.as_handle(), pea, &prices, d("100"), today(), now())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    snapshots_of(app, pea.id).await
}

async fn hold_today(app: &TestApp, account_id: i64, ticker: &str, quantity: &str) {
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
    for (ticker, quantity) in [("OLD", "5"), ("KEPT", "1")] {
        movement(
            &app,
            pea.id,
            days_ago(bought),
            Some(TransactionType::Buy),
            ticker,
            quantity,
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
    // NEW 15 days ago: MID is held until then, its 7 shares going out whole.
    let (app, pea) = old_and_kept(30).await;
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
