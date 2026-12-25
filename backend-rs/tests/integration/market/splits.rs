//! Share splits read from Yahoo and stored by ticker (`market::splits`), Yahoo stubbed, on both
//! engines. Made-up instruments and figures; the TestApp clock is fixed at 2026-01-15.

use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDate, Utc};
use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{AccountType, HoldingDraft, NewTransaction, TransactionType};
use picsou::ledger::{holdings, transactions};
use picsou::market::splits::{self, Asked, Split, SplitReading, StoredSplit};
use picsou::testing::TestApp;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::writer_free::{Slow, stays_writable_while};

fn d(value: &str) -> Decimal {
    value.parse().unwrap()
}

fn day(value: &str) -> NaiveDate {
    value.parse().unwrap()
}

fn epoch(day: NaiveDate) -> i64 {
    day.and_hms_opt(8, 0, 0).unwrap().and_utc().timestamp()
}

/// A chart of two closes at 25.00, listing the given splits (date, numerator, denominator).
fn chart(listed: &[(&str, f64, f64)]) -> Value {
    let events: serde_json::Map<String, Value> = listed
        .iter()
        .map(|(date, numerator, denominator)| {
            let at = epoch(day(date));
            let event = json!({"date": at, "numerator": numerator, "denominator": denominator});
            (at.to_string(), event)
        })
        .collect();
    json!({"chart": {"result": [{
        "meta": {"currency": "EUR", "regularMarketPrice": 25.0},
        "timestamp": [epoch(day("2025-11-03")), epoch(day("2026-01-14"))],
        "events": {"splits": events},
        "indicators": {"quote": [{"close": [25.0, 25.0]}]}
    }], "error": null}})
}

async fn stub(server: &MockServer, symbol: &str, response: ResponseTemplate, times: u64) {
    Mock::given(method("GET"))
        .and(path(format!("/v8/finance/chart/{symbol}")))
        .and(query_param("events", "split"))
        .respond_with(response)
        .expect(times)
        .mount(server)
        .await;
}

async fn spawn(yahoo: &MockServer) -> TestApp {
    TestApp::builder()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await
}

async fn stored(app: &TestApp, ticker: &str) -> Vec<StoredSplit> {
    splits::of_tickers(&app.state.db, &[ticker.to_owned()])
        .await
        .unwrap()
}

/// Whether a reading of the ticker ever succeeded; None when it was never asked.
async fn checked(app: &TestApp, ticker: &str) -> Option<bool> {
    let row: Option<(Option<DateTime<Utc>>,)> =
        picsou::db::query_as("SELECT checked_at FROM price_split_check WHERE ticker = $1")
            .bind(ticker)
            .fetch_optional(&app.state.db)
            .await
            .unwrap();
    row.map(|(at,)| at.is_some())
}

async fn last_reading(app: &TestApp, ticker: &str) -> DateTime<Utc> {
    picsou::db::query_scalar("SELECT checked_at FROM price_split_check WHERE ticker = $1")
        .bind(ticker)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn checked_from(app: &TestApp, ticker: &str) -> NaiveDate {
    picsou::db::query_scalar("SELECT checked_from FROM price_split_check WHERE ticker = $1")
        .bind(ticker)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

fn split(date: &str, numerator: &str, denominator: &str) -> Split {
    Split {
        ex_date: day(date),
        numerator: d(numerator),
        denominator: d(denominator),
    }
}

async fn read(app: &TestApp, from: &str, listed: &[Split]) -> Vec<StoredSplit> {
    read_on(app, 0, from, listed).await
}

/// A reading made `later` days after the TestApp clock.
async fn read_on(app: &TestApp, later: i64, from: &str, listed: &[Split]) -> Vec<StoredSplit> {
    let at = app.state.clock.now() + chrono::Duration::days(later);
    read_at(app, at, from, listed).await
}

async fn read_at(
    app: &TestApp,
    read_at: DateTime<Utc>,
    from: &str,
    listed: &[Split],
) -> Vec<StoredSplit> {
    let reading = SplitReading {
        from: day(from),
        read_at,
        splits: listed.to_vec(),
    };
    let zone = app.state.clock.zone();
    splits::record(&app.state.db, zone, "ACME", &reading, Asked::Window)
        .await
        .unwrap();
    stored(app, "ACME").await
}

#[tokio::test]
async fn the_price_backfill_stores_the_splits_its_own_request_lists() {
    let yahoo = MockServer::start().await;
    let listed = chart(&[("2025-12-10", 1.0, 25.0)]);
    let ok = ResponseTemplate::new(200).set_body_json(listed);
    stub(&yahoo, "ACME", ok, 1).await;
    let app = spawn(&yahoo).await;

    let from = day("2025-11-01");
    let saved = app
        .state
        .market
        .prices()
        .backfill_historical_prices(&BTreeSet::from(["ACME".to_owned()]), from, false)
        .await;

    // The prices are stored as Yahoo gave them.
    assert_eq!(saved, 2);
    let rows = stored(&app, "ACME").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].ex_date, day("2025-12-10"));
    assert_eq!((rows[0].numerator, rows[0].denominator), (d("1"), d("25")));
    assert!(!rows[0].doubtful);
}

#[tokio::test]
async fn a_split_read_again_is_stored_once_and_follows_its_date() {
    let app = TestApp::builder().spawn().await;
    let first = read(&app, "2025-01-01", &[split("2025-06-10", "10", "1")]).await;
    let again = read(&app, "2025-01-01", &[split("2025-06-10", "10", "1")]).await;
    let moved = read(&app, "2025-01-01", &[split("2025-06-11", "20", "2")]).await;
    assert_eq!(first.len(), 1);
    assert_eq!(again, first);
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].id, first[0].id);
    assert_eq!(moved[0].ex_date, day("2025-06-11"));
    assert!(!moved[0].doubtful);
}

#[tokio::test]
async fn a_split_listed_twice_in_one_answer_is_stored_once() {
    let app = TestApp::builder().spawn().await;
    let listed = [
        split("2025-06-10", "1", "25"),
        split("2025-06-11", "1", "25"),
        // Another ratio the same week is another event.
        split("2025-06-12", "2", "1"),
    ];
    let rows = read(&app, "2025-01-01", &listed).await;
    let dates: Vec<NaiveDate> = rows.iter().map(|r| r.ex_date).collect();
    assert_eq!(dates, [day("2025-06-10"), day("2025-06-12")]);
    assert_eq!(read(&app, "2025-01-01", &listed).await, rows);
}

#[tokio::test]
async fn several_splits_of_one_ticker_are_all_stored() {
    let app = TestApp::builder().spawn().await;
    let both = [
        split("2024-03-04", "2", "1"),
        split("2025-06-10", "1", "25"),
    ];
    let rows = read(&app, "2024-01-01", &both).await;
    let dates: Vec<NaiveDate> = rows.iter().map(|r| r.ex_date).collect();
    assert_eq!(dates, [day("2024-03-04"), day("2025-06-10")]);
}

#[tokio::test]
async fn a_changed_ratio_is_taken_but_doubted_until_another_day_confirms_it() {
    let app = TestApp::builder().spawn().await;
    read(&app, "2025-01-01", &[split("2025-06-10", "1", "25")]).await;

    let corrected = [split("2025-06-10", "1", "20")];
    for _ in 0..2 {
        let rows = read_on(&app, 7, "2025-01-01", &corrected).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].denominator, d("20"));
        assert!(rows[0].doubtful);
    }
    let confirmed = read_on(&app, 14, "2025-01-01", &corrected).await;
    assert!(!confirmed[0].doubtful);
}

#[tokio::test]
async fn a_stored_split_is_doubted_at_once_when_another_may_replace_it() {
    // Moved by more than a few days, or withdrawn for another ratio the same week.
    for other in [
        split("2025-06-20", "10", "1"),
        split("2025-06-05", "2", "1"),
    ] {
        let app = TestApp::builder().spawn().await;
        read(&app, "2025-01-01", &[split("2025-06-02", "10", "1")]).await;
        let rows = read(&app, "2025-01-01", &[other]).await;
        let seen: Vec<(NaiveDate, bool)> = rows.iter().map(|r| (r.ex_date, r.doubtful)).collect();
        assert_eq!(seen, [(day("2025-06-02"), true), (other.ex_date, false)]);
    }
}

#[tokio::test]
async fn a_replacement_brought_by_a_short_reading_doubts_the_split_before_its_window() {
    let app = TestApp::builder().spawn().await;
    read(&app, "2025-01-01", &[split("2025-06-02", "10", "1")]).await;
    let rows = read(&app, "2025-06-04", &[split("2025-06-05", "20", "1")]).await;
    let seen: Vec<bool> = rows.iter().map(|r| r.doubtful).collect();
    assert_eq!(seen, [true, false]);

    // The full reading that follows finds each row again, or leaves the old one in doubt.
    let full = [split("2025-06-05", "20", "1")];
    let rows = read_on(&app, 7, "2025-01-01", &full).await;
    let seen: Vec<bool> = rows.iter().map(|r| r.doubtful).collect();
    assert_eq!(seen, [true, false]);
}

#[tokio::test]
async fn a_doubt_brought_by_a_short_reading_is_not_cleared_the_same_day() {
    let app = TestApp::builder().spawn().await;
    let first = split("2025-06-02", "2", "1");
    read(&app, "2025-01-01", &[first]).await;
    // Another event with the same ratio, in a window that leaves the first one out.
    let other = split("2025-06-25", "2", "1");
    assert!(read_on(&app, 7, "2025-06-04", &[other]).await[0].doubtful);
    let both = [first, other];
    assert!(read_on(&app, 7, "2025-01-01", &both).await[0].doubtful);
    assert!(!read_on(&app, 8, "2025-01-01", &both).await[0].doubtful);
}

#[tokio::test]
async fn an_answer_recorded_after_midnight_counts_for_the_day_it_was_received() {
    let yahoo = MockServer::start().await;
    let app = spawn(&yahoo).await;
    let known = split("2025-12-10", "1", "25");
    // In doubt since today.
    read(&app, "2025-01-01", &[split("2025-12-10", "1", "20")]).await;
    assert!(read(&app, "2025-01-01", &[known]).await[0].doubtful);

    let mut body = chart(&[("2025-12-10", 1.0, 25.0)]);
    body["chart"]["result"][0]["meta"]["currency"] = json!("USD");
    let ok = ResponseTemplate::new(200).set_body_json(body);
    stub(&yahoo, "ACME", ok, 1).await;
    // The day ends while the exchange rate is awaited.
    let clock = app.clock.clone();
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(move |_: &Request| {
            clock.advance(std::time::Duration::from_secs(86_400));
            ResponseTemplate::new(200).set_body_json(chart(&[]))
        })
        .expect(1)
        .mount(&yahoo)
        .await;
    let received = app.state.clock.now();

    let tickers = BTreeSet::from(["ACME".to_owned()]);
    let prices = app.state.market.prices();
    let saved = prices
        .backfill_historical_prices(&tickers, day("2025-11-01"), false)
        .await;
    assert_eq!(saved, 2);
    assert!(app.state.clock.now() > received);
    assert!(stored(&app, "ACME").await[0].doubtful);
    assert_eq!(last_reading(&app, "ACME").await, received);
}

#[tokio::test]
async fn an_older_answer_recorded_last_changes_nothing() {
    let app = TestApp::builder().spawn().await;
    let latest = app.state.clock.now();
    let rows = read(&app, "2025-01-01", &[split("2025-06-10", "1", "25")]).await;
    let older = latest - chrono::Duration::minutes(1);
    for listed in [
        vec![split("2025-06-10", "1", "20")],
        vec![],
        vec![
            split("2025-06-10", "1", "25"),
            split("2025-09-10", "3", "1"),
        ],
    ] {
        assert_eq!(read_at(&app, older, "2025-01-01", &listed).await, rows);
    }
    assert_eq!(last_reading(&app, "ACME").await, latest);
}

#[tokio::test]
async fn a_reading_made_with_the_clock_ahead_does_not_block_the_next_ones() {
    let app = TestApp::builder().spawn().await;
    let listed = [split("2025-06-10", "1", "25")];
    read_on(&app, 365, "2025-01-01", &listed).await;
    assert!(!read_on(&app, 0, "2025-01-01", &[]).await[0].doubtful);
    assert_eq!(last_reading(&app, "ACME").await, app.state.clock.now());
    assert!(read_on(&app, 7, "2025-01-01", &[]).await[0].doubtful);
    assert!(!read_on(&app, 14, "2025-01-01", &listed).await[0].doubtful);
}

#[tokio::test]
async fn the_day_of_a_reading_is_the_one_of_the_application_zone() {
    let app = TestApp::builder()
        .env("APP_TIMEZONE", "Pacific/Auckland")
        .spawn()
        .await;
    // 13:00 UTC on the 15th is the 16th in Auckland, where the line is listed that day.
    let first = day("2026-01-15").and_hms_opt(13, 0, 0).unwrap().and_utc();
    read_at(&app, first, "2026-01-16", &[]).await;
    let next = first + chrono::Duration::days(7);
    read_at(&app, next, "2026-01-16", &[]).await;
    assert_eq!(last_reading(&app, "ACME").await, next);
}

#[tokio::test]
async fn a_split_that_comes_back_to_its_first_date_is_trusted_there() {
    let app = TestApp::builder().spawn().await;
    let mut rows = Vec::new();
    for (later, date) in [
        (0, "2025-06-02"),
        (7, "2025-06-10"),
        (14, "2025-06-06"),
        (21, "2025-06-02"),
    ] {
        rows = read_on(&app, later, "2025-01-01", &[split(date, "2", "1")]).await;
    }
    let seen: Vec<(NaiveDate, bool)> = rows.iter().map(|r| (r.ex_date, r.doubtful)).collect();
    assert_eq!(
        seen,
        [(day("2025-06-02"), false), (day("2025-06-06"), true)]
    );
}

#[tokio::test]
async fn a_doubted_split_that_comes_back_on_another_date_waits_for_a_second_reading() {
    let app = TestApp::builder().spawn().await;
    read(&app, "2025-01-01", &[split("2025-06-02", "2", "1")]).await;
    read_on(&app, 7, "2025-01-01", &[]).await;
    assert!(read_on(&app, 14, "2025-01-01", &[]).await[0].doubtful);

    let back = [split("2025-06-06", "2", "1")];
    let moved = read_on(&app, 21, "2025-01-01", &back).await;
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].ex_date, day("2025-06-06"));
    assert!(moved[0].doubtful);
    assert!(!read_on(&app, 28, "2025-01-01", &back).await[0].doubtful);
}

#[tokio::test]
async fn a_split_whose_new_date_is_taken_goes_to_the_row_that_holds_it() {
    let app = TestApp::builder().spawn().await;
    let stored_first = [split("2025-06-02", "2", "1"), split("2025-06-05", "3", "1")];
    read(&app, "2025-01-01", &stored_first).await;
    for (later, trusted) in [(7, false), (14, true), (21, true)] {
        let rows = read_on(&app, later, "2025-01-01", &[split("2025-06-05", "2", "1")]).await;
        assert_eq!(rows.len(), 2);
        assert!(rows[0].doubtful);
        assert_eq!(rows[1].numerator, d("2"));
        assert_eq!(!rows[1].doubtful, trusted);
    }
}

#[tokio::test]
async fn an_unreadable_event_is_not_taken_for_no_split() {
    let yahoo = MockServer::start().await;
    let ok = ResponseTemplate::new(200).set_body_json(chart(&[("2025-12-10", 0.0, 1.0)]));
    stub(&yahoo, "ACME", ok, 2).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    bought(&app, pea, "ACME").await;

    let tickers = BTreeSet::from(["ACME".to_owned()]);
    let prices = app.state.market.prices();
    // The prices of the answer are still good.
    let saved = prices
        .backfill_historical_prices(&tickers, day("2025-11-01"), false)
        .await;
    assert_eq!(saved, 2);
    assert_eq!(checked(&app, "ACME").await, None);
    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 0);
    assert_eq!(checked(&app, "ACME").await, Some(false));
}

#[tokio::test]
async fn a_split_list_of_another_type_is_not_taken_for_no_split() {
    let with_events = |events: Value| {
        let mut body = chart(&[]);
        body["chart"]["result"][0]["events"] = events;
        ResponseTemplate::new(200).set_body_json(body)
    };
    for (events, is_a_reading) in [
        (json!({"splits": [1]}), false),
        (json!({"splits": "none"}), false),
        (json!([1]), false),
        (json!({"splits": {}}), true),
        (json!({"splits": null}), true),
        (json!({}), true),
        (json!(null), true),
    ] {
        let yahoo = MockServer::start().await;
        stub(&yahoo, "ACME", with_events(events.clone()), 1).await;
        let app = spawn(&yahoo).await;
        app.state
            .market
            .prices()
            .backfill_historical_prices(
                &BTreeSet::from(["ACME".to_owned()]),
                day("2025-11-01"),
                false,
            )
            .await;
        let expected = is_a_reading.then_some(true);
        assert_eq!(checked(&app, "ACME").await, expected, "{events}");
    }
}

#[tokio::test]
async fn the_backfill_of_a_line_first_traded_today_keeps_the_period_read_before() {
    let yahoo = MockServer::start().await;
    let ok = ResponseTemplate::new(200).set_body_json(chart(&[]));
    stub(&yahoo, "ACME", ok, 1).await;
    let app = spawn(&yahoo).await;
    read(&app, "2025-01-01", &[]).await;

    let tickers = BTreeSet::from(["ACME".to_owned()]);
    let prices = app.state.market.prices();
    prices
        .backfill_historical_prices(&tickers, app.state.clock.today(), false)
        .await;
    assert_eq!(checked_from(&app, "ACME").await, day("2025-01-01"));
}

#[tokio::test]
async fn a_line_of_an_account_never_priced_from_the_market_is_not_asked() {
    let yahoo = MockServer::start().await;
    let ok = || ResponseTemplate::new(200).set_body_json(chart(&[]));
    stub(&yahoo, "FUNDX", ok(), 0).await;
    stub(&yahoo, "FUNDY", ok(), 0).await;
    stub(&yahoo, "TARGET", ok(), 1).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let plan = account(&app, member, AccountType::Pea).await;
    picsou::db::query("UPDATE account SET provider = $2 WHERE id = $1")
        .bind(plan)
        .bind(picsou::ledger::providers::NEVER_MARKET_PRICED[0])
        .execute(&app.state.db)
        .await
        .unwrap();
    bought(&app, plan, "FUNDX").await;
    let contract = account(&app, member, AccountType::Pea).await;
    let synced = format!("{}1", picsou::ledger::model::LINXEA_EXTERNAL_ID_PREFIX);
    picsou::db::query(
        "UPDATE account SET external_account_id = $2, is_manual = false WHERE id = $1",
    )
    .bind(contract)
    .bind(synced)
    .execute(&app.state.db)
    .await
    .unwrap();
    bought(&app, contract, "FUNDY").await;
    // The instrument it follows is priced from the market.
    picsou::db::query("INSERT INTO price_alias (member_id, ticker, target) VALUES ($1, $2, $3)")
        .bind(member)
        .bind("FUNDX")
        .bind("TARGET")
        .execute(&app.state.db)
        .await
        .unwrap();

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 1);
}

#[tokio::test]
async fn a_trade_typed_for_a_later_day_is_not_asked_yet() {
    let yahoo = MockServer::start().await;
    stub(&yahoo, "LATER", ResponseTemplate::new(500), 0).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    let mut tx = NewTransaction::new(pea, day("2026-03-10"), "LATER", d("0"));
    tx.tx_type = Some(TransactionType::Buy);
    tx.ticker = Some("LATER".to_owned());
    tx.quantity = Some(d("10"));
    let now = app.state.clock.now();
    transactions::insert(&app.state.db, &tx, now).await.unwrap();

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 0);
    assert_eq!(checked(&app, "LATER").await, None);
}

#[tokio::test]
async fn two_rows_of_one_event_never_collide_on_its_date() {
    let app = TestApp::builder().spawn().await;
    read(&app, "2025-01-01", &[split("2025-06-02", "2", "1")]).await;
    let moved = read(&app, "2025-01-01", &[split("2025-06-10", "2", "1")]).await;
    let seen: Vec<bool> = moved.iter().map(|r| r.doubtful).collect();
    assert_eq!(seen, [true, false]);

    // Halfway: it answers for one of the two rows only.
    let halfway = [split("2025-06-06", "2", "1")];
    for later in [7, 14] {
        let rows = read_on(&app, later, "2025-01-01", &halfway).await;
        let seen: Vec<(NaiveDate, bool)> = rows.iter().map(|r| (r.ex_date, r.doubtful)).collect();
        assert_eq!(
            seen,
            [(day("2025-06-02"), true), (day("2025-06-06"), false)]
        );
    }
}

#[tokio::test]
async fn a_split_left_out_of_two_readings_that_cover_it_is_doubted() {
    let app = TestApp::builder().spawn().await;
    read(&app, "2025-01-01", &[split("2025-06-10", "1", "25")]).await;

    // Yahoo lists only the splits of the window asked: a later start says nothing.
    for later in 1..4 {
        assert!(!read_on(&app, later, "2025-07-01", &[]).await[0].doubtful);
    }
    // Two readings of one day count once.
    assert!(!read_on(&app, 4, "2025-01-01", &[]).await[0].doubtful);
    assert!(!read_on(&app, 4, "2025-01-01", &[]).await[0].doubtful);
    assert!(read_on(&app, 5, "2025-01-01", &[]).await[0].doubtful);
}

#[tokio::test]
async fn a_reading_that_starts_after_the_last_one_does_not_vouch_for_the_hole() {
    let app = TestApp::builder().spawn().await;
    read(&app, "2025-01-01", &[]).await;
    read_on(&app, 10, "2026-01-10", &[]).await;
    assert_eq!(checked_from(&app, "ACME").await, day("2025-01-01"));
    let known = last_reading(&app, "ACME").await;
    // Listed all the same, so stored, but the days in between were never asked.
    let rows = read_on(&app, 100, "2026-04-20", &[split("2026-04-21", "2", "1")]).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(checked_from(&app, "ACME").await, day("2025-01-01"));
    assert_eq!(last_reading(&app, "ACME").await, known);
    // The day after the last reading is a hole too: that day was read before it was over.
    read_on(&app, 11, "2026-01-26", &[]).await;
    assert_eq!(last_reading(&app, "ACME").await, known);
}

#[tokio::test]
async fn the_weekly_pass_starts_again_a_period_it_cannot_join() {
    let yahoo = MockServer::start().await;
    let ok = ResponseTemplate::new(200).set_body_json(chart(&[]));
    stub(&yahoo, "ACME", ok, 1).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    // Last read before the line was first traded.
    let before_the_trade = day("2025-01-10").and_hms_opt(12, 0, 0).unwrap().and_utc();
    read_at(&app, before_the_trade, "2024-01-01", &[]).await;
    bought(&app, pea, "ACME").await;

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 1);
    // From the first bar of the chart, up to now: the days before the trade are not needed.
    assert_eq!(checked_from(&app, "ACME").await, day("2025-11-03"));
    assert_eq!(last_reading(&app, "ACME").await, app.state.clock.now());
}

#[tokio::test]
async fn a_chart_cut_short_does_not_start_the_period_again() {
    // Read since before the first trade, then a chart whose only bars come after that reading.
    let yahoo = MockServer::start().await;
    let ok = ResponseTemplate::new(200).set_body_json(chart(&[]));
    stub(&yahoo, "ACME", ok, 1).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    let last = day("2025-10-01").and_hms_opt(12, 0, 0).unwrap().and_utc();
    read_at(&app, last, "2025-02-01", &[]).await;
    bought(&app, pea, "ACME").await;

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 1);
    assert_eq!(checked_from(&app, "ACME").await, day("2025-02-01"));
    assert_eq!(last_reading(&app, "ACME").await, last);
}

#[tokio::test]
async fn a_split_left_out_once_is_not_doubted_for_a_neighbour_listed_as_before() {
    // A split and a spin-off in one week: two events, both stored.
    let app = TestApp::builder().spawn().await;
    let both = [
        split("2025-06-02", "2", "1"),
        split("2025-06-05", "1100", "1000"),
    ];
    read(&app, "2025-01-01", &both).await;
    let rows = read_on(&app, 7, "2025-01-01", &both[1..]).await;
    assert_eq!((rows[0].missed_reads, rows[0].doubtful), (1, false));
    // A second reading without it is what doubts it.
    assert!(read_on(&app, 14, "2025-01-01", &both[1..]).await[0].doubtful);
}

#[tokio::test]
async fn one_of_two_dates_of_a_split_left_out_is_doubted_at_once() {
    // Listed under its old and its new date for one reading, then under the new one only.
    let app = TestApp::builder().spawn().await;
    let both = [split("2025-06-02", "2", "1"), split("2025-06-20", "2", "1")];
    read(&app, "2025-01-01", &both).await;
    let rows = read_on(&app, 7, "2025-01-01", &both[1..]).await;
    assert_eq!((rows[0].doubtful, rows[1].doubtful), (true, false));
}

#[tokio::test]
async fn a_bar_dated_at_the_end_of_the_calendar_is_no_reading() {
    // The last day of the calendar, then its last minutes: in a zone ahead of UTC, those have no
    // local time at all.
    for before_the_end in [chrono::Duration::hours(14), chrono::Duration::minutes(30)] {
        let yahoo = MockServer::start().await;
        let mut body = chart(&[]);
        let last = DateTime::<Utc>::MAX_UTC - before_the_end;
        body["chart"]["result"][0]["timestamp"] = json!([last.timestamp()]);
        body["chart"]["result"][0]["indicators"]["quote"][0]["close"] = json!([25.0]);
        stub(
            &yahoo,
            "ACME",
            ResponseTemplate::new(200).set_body_json(body),
            1,
        )
        .await;
        let app = TestApp::builder()
            .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
            .env("APP_TIMEZONE", "Pacific/Auckland")
            .spawn()
            .await;

        let tickers = BTreeSet::from(["ACME".to_owned()]);
        let prices = app.state.market.prices();
        let saved = prices
            .backfill_historical_prices(&tickers, day("2025-11-01"), false)
            .await;
        assert_eq!(saved, 0);
        assert_eq!(checked(&app, "ACME").await, None);
    }
}

#[tokio::test]
async fn the_quotes_and_the_coin_series_leave_out_the_end_of_the_calendar_too() {
    let the_end = DateTime::<Utc>::MAX_UTC - chrono::Duration::minutes(30);
    let provider = MockServer::start().await;
    let mut body = chart(&[]);
    body["chart"]["result"][0]["timestamp"] = json!([the_end.timestamp()]);
    body["chart"]["result"][0]["indicators"]["quote"][0]["close"] = json!([25.0]);
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ACME"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&provider)
        .await;
    Mock::given(method("GET"))
        .and(path("/coins/bitcoin/market_chart/range"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"prices": [[the_end.timestamp_millis(), 1000.0]]})),
        )
        .expect(2)
        .mount(&provider)
        .await;
    let app = TestApp::builder()
        .env("YAHOO_FINANCE_BASE_URL", provider.uri())
        .env("COINGECKO_BASE_URL", provider.uri())
        .env("APP_TIMEZONE", "Pacific/Auckland")
        .spawn()
        .await;
    let (from, to) = (day("2026-01-14"), day("2026-01-15"));
    let (start, end) = (
        from.and_hms_opt(0, 0, 0).unwrap(),
        to.and_hms_opt(0, 0, 0).unwrap(),
    );

    let yahoo = app.state.market.yahoo();
    let quote = yahoo.listing_quote("ACME").await.unwrap().unwrap();
    assert_eq!((quote.price, quote.as_of), (d("25.0"), None));
    assert_eq!(yahoo.intraday_prices_eur("ACME", start, end).await, vec![]);
    let coins = app.state.market.coingecko();
    assert_eq!(coins.historical_prices_eur("BTC", from, to).await, vec![]);
    assert_eq!(coins.intraday_prices_eur("BTC", start, end).await, vec![]);
}

#[tokio::test]
async fn a_chart_that_starts_after_today_does_not_start_the_period_again() {
    // The period the weekly pass knows, then an answer whose only bar is dated a year ahead, or
    // in the last minutes of the calendar.
    let next_year = day("2027-01-15").and_hms_opt(8, 0, 0).unwrap().and_utc();
    let the_end = DateTime::<Utc>::MAX_UTC - chrono::Duration::minutes(30);
    for first_bar in [next_year, the_end] {
        let yahoo = MockServer::start().await;
        let mut body = chart(&[]);
        body["chart"]["result"][0]["timestamp"] = json!([first_bar.timestamp()]);
        stub(
            &yahoo,
            "ACME",
            ResponseTemplate::new(200).set_body_json(body),
            1,
        )
        .await;
        let app = TestApp::builder()
            .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
            .env("APP_TIMEZONE", "Pacific/Auckland")
            .spawn()
            .await;
        let (_, member) = app.create_member("alice", "pw-alice-123").await;
        let pea = account(&app, member, AccountType::Pea).await;
        bought(&app, pea, "ACME").await;
        let last_week = app.state.clock.now() - chrono::Duration::days(7);
        read_at(&app, last_week, "2025-02-01", &[]).await;

        assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 0);
        assert_eq!(checked_from(&app, "ACME").await, day("2025-02-01"));
        assert_eq!(last_reading(&app, "ACME").await, last_week);
    }
}

#[tokio::test]
async fn the_backfill_of_an_isin_starts_again_a_period_it_cannot_join() {
    // Nothing else reads the key of an ISIN: its period must not stay where a hole left it.
    const ISIN: &str = "LU0000000001";
    let app = TestApp::builder().spawn().await;
    let zone = app.state.clock.zone();
    let now = app.state.clock.now();
    for (read_at, from) in [
        (now, "2025-01-16"),
        (now + chrono::Duration::days(400), "2026-02-20"),
    ] {
        let reading = SplitReading {
            from: day(from),
            read_at,
            splits: Vec::new(),
        };
        splits::record(&app.state.db, zone, ISIN, &reading, Asked::IsinHistory)
            .await
            .unwrap();
        assert_eq!(checked_from(&app, ISIN).await, day(from));
        assert_eq!(last_reading(&app, ISIN).await, read_at);
    }
}

#[tokio::test]
async fn a_few_days_of_an_isin_do_not_replace_the_year_known() {
    // Another member first buys the same instrument three weeks later: their backfill asks from
    // that trade.
    const ISIN: &str = "LU0000000001";
    let app = TestApp::builder().spawn().await;
    let now = app.state.clock.now();
    for (read_at, from) in [
        (now, "2025-01-16"),
        (now + chrono::Duration::days(21), "2026-02-02"),
    ] {
        let reading = SplitReading {
            from: day(from),
            read_at,
            splits: Vec::new(),
        };
        let zone = app.state.clock.zone();
        splits::record(&app.state.db, zone, ISIN, &reading, Asked::IsinHistory)
            .await
            .unwrap();
    }
    assert_eq!(checked_from(&app, ISIN).await, day("2025-01-16"));
    assert_eq!(last_reading(&app, ISIN).await, now);
}

#[tokio::test]
async fn the_splits_of_the_listing_an_isin_is_priced_by_are_stored_under_the_isin() {
    const ISIN: &str = "LU0000000001";
    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/finance/search"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"quotes": [
            {"symbol": "ACME.PA", "longname": "Acme", "isYahooFinance": true}
        ]})))
        .mount(&yahoo)
        .await;
    // The quote that finds the listing, then its history.
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ACME.PA"))
        .respond_with(ResponseTemplate::new(200).set_body_json(chart(&[("2025-12-10", 1.0, 25.0)])))
        .mount(&yahoo)
        .await;
    let app = spawn(&yahoo).await;

    let prices = app.state.market.prices();
    let saved = prices
        .backfill_isin_history(&BTreeSet::from([ISIN.to_owned()]), day("2025-11-01"))
        .await;
    assert_eq!(saved, 2);
    let rows = stored(&app, ISIN).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].ex_date, day("2025-12-10"));
    assert_eq!((rows[0].numerator, rows[0].denominator), (d("1"), d("25")));
    assert!(stored(&app, "ACME.PA").await.is_empty());
}

async fn bought(app: &TestApp, account_id: i64, ticker: &str) {
    let now = app.state.clock.now();
    let mut tx = NewTransaction::new(account_id, day("2025-02-14"), ticker, d("0"));
    tx.tx_type = Some(TransactionType::Buy);
    tx.ticker = Some(ticker.to_owned());
    tx.quantity = Some(d("10"));
    transactions::insert(&app.state.db, &tx, now).await.unwrap();
}

async fn account(app: &TestApp, member: i64, kind: AccountType) -> i64 {
    let draft = NewAccount::new(member, "Account", kind);
    accounts::insert(&app.state.db, &draft, app.state.clock.now())
        .await
        .unwrap()
        .id
}

#[tokio::test]
async fn the_weekly_pass_reads_held_lines_first_then_the_rest_and_never_a_coin() {
    // ETC is a coin of the registry, here bought in an ordinary account.
    let yahoo = MockServer::start().await;
    let ok = |listed: &[(&str, f64, f64)]| ResponseTemplate::new(200).set_body_json(chart(listed));
    stub(&yahoo, "HELD", ok(&[]), 1).await;
    // Listed in the middle of the month its first bar stands for.
    let mut late = chart(&[("2025-06-10", 1.0, 25.0)]);
    late["chart"]["result"][0]["meta"]["firstTradeDate"] = json!(epoch(day("2025-11-14")));
    let late = ResponseTemplate::new(200).set_body_json(late);
    stub(&yahoo, "SOLD", late, 1).await;
    stub(&yahoo, "COIN", ok(&[]), 0).await;
    stub(&yahoo, "ETC", ok(&[]), 0).await;
    stub(&yahoo, "EUR", ok(&[]), 0).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    let crypto = account(&app, member, AccountType::Crypto).await;
    bought(&app, pea, "SOLD").await;
    bought(&app, pea, "HELD").await;
    bought(&app, crypto, "COIN").await;
    bought(&app, pea, "ETC").await;
    // Cash, as for prices.
    bought(&app, pea, "EUR").await;
    let draft = HoldingDraft {
        ticker: "HELD".to_owned(),
        quantity: d("10"),
        ..Default::default()
    };
    holdings::insert(&app.state.db, pea, &draft, app.state.clock.now())
        .await
        .unwrap();

    assert_eq!(splits::refresh_stale(&app.state, 1).await.unwrap(), 1);
    // Read without a split is not the same as never read.
    assert_eq!(checked(&app, "HELD").await, Some(true));
    assert_eq!(checked(&app, "SOLD").await, None);

    assert_eq!(splits::refresh_stale(&app.state, 1).await.unwrap(), 1);
    assert_eq!(stored(&app, "SOLD").await.len(), 1);
    // Listed after the trade: the months before are not vouched for.
    assert_eq!(checked_from(&app, "SOLD").await, day("2025-11-14"));
    // Both are fresh now: nothing is asked again (each mock expects one call).
    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 0);

    // The request starts the day before the month, never on the day of the trade.
    let asked = yahoo.received_requests().await.unwrap();
    let start_day = day("2025-01-31");
    for request in asked.iter().filter(|r| r.url.path().contains("/chart/")) {
        let start = request.url.query_pairs().find(|(k, _)| k == "period1");
        let start: i64 = start.unwrap().1.parse().unwrap();
        let at = DateTime::from_timestamp(start, 0).unwrap();
        let local = at.with_timezone(&app.state.clock.zone()).date_naive();
        assert_eq!(local, start_day);
    }
}

async fn asked_by_the_pass(app: &TestApp, ticker: &str, at: DateTime<Utc>) {
    picsou::db::query("INSERT INTO price_split_check (ticker, last_pass_at) VALUES ($1, $2)")
        .bind(ticker)
        .bind(at)
        .execute(&app.state.db)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_backfill_of_a_few_days_does_not_delay_the_reading_of_the_whole_period() {
    let yahoo = MockServer::start().await;
    let ok = ResponseTemplate::new(200).set_body_json(chart(&[("2025-06-10", 1.0, 25.0)]));
    stub(&yahoo, "ACME", ok, 1).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    bought(&app, pea, "ACME").await;
    asked_by_the_pass(
        &app,
        "ACME",
        app.state.clock.now() - chrono::Duration::days(7),
    )
    .await;
    read(&app, "2025-01-01", &[]).await;
    read(&app, "2026-01-10", &[]).await;

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 1);
    assert_eq!(stored(&app, "ACME").await.len(), 1);
}

#[tokio::test]
async fn a_reading_that_does_not_cover_a_split_leaves_the_day_to_one_that_does() {
    let app = TestApp::builder().spawn().await;
    read(&app, "2025-01-01", &[split("2025-06-10", "1", "25")]).await;
    read_on(&app, 7, "2025-01-01", &[]).await;
    read_on(&app, 14, "2026-01-20", &[]).await;
    assert!(read_on(&app, 14, "2025-01-01", &[]).await[0].doubtful);
}

#[tokio::test]
async fn a_line_received_in_an_exchange_is_read_too() {
    let yahoo = MockServer::start().await;
    let ok = ResponseTemplate::new(200).set_body_json(chart(&[]));
    stub(&yahoo, "NEWCO", ok, 1).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    let mut tx = NewTransaction::new(pea, day("2025-02-14"), "NEWCO", d("0"));
    tx.ticker = Some("NEWCO".to_owned());
    tx.quantity = Some(d("10"));
    let now = app.state.clock.now();
    transactions::insert(&app.state.db, &tx, now).await.unwrap();

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 1);
}

#[tokio::test]
async fn two_events_of_one_day_are_stored_as_one_ratio() {
    let yahoo = MockServer::start().await;
    let at = epoch(day("2025-12-10"));
    let mut body = chart(&[]);
    body["chart"]["result"][0]["events"]["splits"] = json!({
        "1": {"date": at, "numerator": 2.0, "denominator": 1.0},
        "2": {"date": at + 60, "numerator": 1100.0, "denominator": 1000.0},
        "3": {"date": at + 120, "numerator": 2.0, "denominator": 1.0}
    });
    stub(
        &yahoo,
        "ACME",
        ResponseTemplate::new(200).set_body_json(body),
        1,
    )
    .await;
    let app = spawn(&yahoo).await;

    let tickers = BTreeSet::from(["ACME".to_owned()]);
    let prices = app.state.market.prices();
    prices
        .backfill_historical_prices(&tickers, day("2025-11-01"), false)
        .await;
    let rows = stored(&app, "ACME").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].numerator / rows[0].denominator, d("2.2"));
}

#[tokio::test]
async fn a_line_never_read_goes_before_a_held_one_that_is_due_again() {
    let yahoo = MockServer::start().await;
    let ok = || ResponseTemplate::new(200).set_body_json(chart(&[]));
    stub(&yahoo, "HELD", ok(), 0).await;
    stub(&yahoo, "SOLD", ok(), 1).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    bought(&app, pea, "HELD").await;
    bought(&app, pea, "SOLD").await;
    let now = app.state.clock.now();
    let draft = HoldingDraft {
        ticker: "HELD".to_owned(),
        quantity: d("10"),
        ..Default::default()
    };
    holdings::insert(&app.state.db, pea, &draft, now)
        .await
        .unwrap();
    asked_by_the_pass(&app, "HELD", now - chrono::Duration::days(30)).await;

    assert_eq!(splits::refresh_stale(&app.state, 1).await.unwrap(), 1);
}

#[tokio::test]
async fn the_weekly_pass_reads_the_instrument_a_line_follows() {
    let yahoo = MockServer::start().await;
    let ok = |listed: &[(&str, f64, f64)]| ResponseTemplate::new(200).set_body_json(chart(listed));
    stub(&yahoo, "LINE", ok(&[]), 1).await;
    stub(&yahoo, "TARGET", ok(&[("2025-06-10", 10.0, 1.0)]), 1).await;
    stub(&yahoo, "OTHER", ok(&[]), 0).await;
    let app = spawn(&yahoo).await;
    let (_, alice) = app.create_member("alice", "pw-alice-123").await;
    let (_, bob) = app.create_member("bob", "pw-bob-12345").await;
    let pea = account(&app, alice, AccountType::Pea).await;
    bought(&app, pea, "LINE").await;
    // Bob follows another instrument for the same line, without a trade in it.
    for (member, target) in [(alice, "TARGET"), (bob, "OTHER")] {
        picsou::db::query(
            "INSERT INTO price_alias (member_id, ticker, target) VALUES ($1, $2, $3)",
        )
        .bind(member)
        .bind("LINE")
        .bind(target)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 2);
    assert_eq!(stored(&app, "TARGET").await.len(), 1);
}

#[tokio::test]
async fn the_instrument_a_held_line_follows_is_read_with_the_held_lines() {
    let yahoo = MockServer::start().await;
    let ok = || ResponseTemplate::new(200).set_body_json(chart(&[]));
    stub(&yahoo, "LINE", ok(), 1).await;
    stub(&yahoo, "TARGET", ok(), 1).await;
    // Sold: it waits for the next pass, though its name comes before TARGET.
    stub(&yahoo, "SOLD", ok(), 0).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    bought(&app, pea, "LINE").await;
    bought(&app, pea, "SOLD").await;
    let draft = HoldingDraft {
        ticker: "LINE".to_owned(),
        quantity: d("10"),
        ..Default::default()
    };
    holdings::insert(&app.state.db, pea, &draft, app.state.clock.now())
        .await
        .unwrap();
    picsou::db::query("INSERT INTO price_alias (member_id, ticker, target) VALUES ($1, $2, $3)")
        .bind(member)
        .bind("LINE")
        .bind("TARGET")
        .execute(&app.state.db)
        .await
        .unwrap();

    assert_eq!(splits::refresh_stale(&app.state, 2).await.unwrap(), 2);
}

#[tokio::test]
async fn the_database_stays_writable_while_the_splits_are_read() {
    let yahoo = MockServer::start().await;
    let listed = chart(&[("2025-06-10", 1.0, 25.0)]);
    let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(listed));
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ACME"))
        .respond_with(slow)
        .mount(&yahoo)
        .await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    bought(&app, pea, "ACME").await;

    let pass = splits::refresh_stale(&app.state, 40);
    let read = stays_writable_while(&app.state.db, &asked, pass).await;
    assert_eq!(read.unwrap(), 1);
    assert_eq!(stored(&app, "ACME").await.len(), 1);
}

#[tokio::test]
async fn an_event_is_dated_on_its_exchange_and_keeps_the_ratio_the_column_holds() {
    let yahoo = MockServer::start().await;
    // 10:00 in Sydney on the 10th is 23:00 UTC on the 9th.
    let at = day("2025-12-09").and_hms_opt(23, 0, 0).unwrap().and_utc();
    let mut body = chart(&[]);
    let result = &mut body["chart"]["result"][0];
    result["meta"]["gmtoffset"] = json!(39_600);
    result["events"]["splits"] =
        json!({"1": {"date": at.timestamp(), "numerator": 1.1234567891, "denominator": 1.0}});
    let ok = ResponseTemplate::new(200).set_body_json(body);
    stub(&yahoo, "ACME", ok, 2).await;
    let app = spawn(&yahoo).await;

    let tickers = BTreeSet::from(["ACME".to_owned()]);
    let prices = app.state.market.prices();
    // A range of two weeks or less is asked again each time.
    for _ in 0..2 {
        prices
            .backfill_historical_prices(&tickers, day("2026-01-10"), false)
            .await;
    }
    // Outside that window: said by the answer all the same, so stored.
    let rows = stored(&app, "ACME").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].ex_date, day("2025-12-10"));
    assert_eq!(rows[0].numerator, d("1.12345679"));
    assert!(!rows[0].doubtful);
}

#[tokio::test]
async fn a_split_of_today_is_stored_where_the_day_is_ahead_and_a_later_one_is_not() {
    let yahoo = MockServer::start().await;
    let app = spawn(&yahoo).await;
    let now = app.state.clock.now();
    // An exchange whose clock reads the next day.
    let seconds_left = 86_400 - now.timestamp().rem_euclid(86_400);
    let mut body = chart(&[]);
    let result = &mut body["chart"]["result"][0];
    result["meta"]["gmtoffset"] = json!(seconds_left);
    let event = |at: i64| json!({"date": at, "numerator": 10.0, "denominator": 1.0});
    let (today, later) = (now.timestamp(), now.timestamp() + 10 * 86_400);
    // The later one is not even read: its ratio is not settled yet.
    let mut pending = event(later);
    pending["numerator"] = json!(0.0);
    result["events"]["splits"] = json!({"1": event(today), "2": pending});
    stub(
        &yahoo,
        "ACME",
        ResponseTemplate::new(200).set_body_json(body),
        1,
    )
    .await;

    let tickers = BTreeSet::from(["ACME".to_owned()]);
    let prices = app.state.market.prices();
    prices
        .backfill_historical_prices(&tickers, day("2026-01-10"), false)
        .await;
    let dates: Vec<NaiveDate> = stored(&app, "ACME")
        .await
        .iter()
        .map(|r| r.ex_date)
        .collect();
    assert_eq!(dates, [now.date_naive() + chrono::Days::new(1)]);
}

#[tokio::test]
async fn the_weekly_pass_stops_at_the_first_429() {
    let yahoo = MockServer::start().await;
    stub(&yahoo, "AAA", ResponseTemplate::new(429), 1).await;
    stub(&yahoo, "BBB", ResponseTemplate::new(429), 0).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    bought(&app, pea, "AAA").await;
    bought(&app, pea, "BBB").await;

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 0);
    assert_eq!(checked(&app, "AAA").await, None);
    // Nothing is asked while the pause lasts (each mock counts its calls).
    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 0);
}

#[tokio::test]
async fn a_failed_reading_is_not_taken_for_no_split() {
    let yahoo = MockServer::start().await;
    stub(&yahoo, "ACME", ResponseTemplate::new(500), 1).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    bought(&app, pea, "ACME").await;

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 0);
    assert_eq!(checked(&app, "ACME").await, Some(false));
    // Tried just now: left for a later pass.
    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 0);
}

#[tokio::test]
async fn a_chart_without_a_single_price_is_not_taken_for_no_split() {
    let yahoo = MockServer::start().await;
    let empty = json!({"chart": {"result": [{"meta": {"currency": "EUR"}}], "error": null}});
    let ok = ResponseTemplate::new(200).set_body_json(empty);
    stub(&yahoo, "ACME", ok, 2).await;
    let app = spawn(&yahoo).await;
    let (_, member) = app.create_member("alice", "pw-alice-123").await;
    let pea = account(&app, member, AccountType::Pea).await;
    bought(&app, pea, "ACME").await;

    let tickers = BTreeSet::from(["ACME".to_owned()]);
    let prices = app.state.market.prices();
    prices
        .backfill_historical_prices(&tickers, day("2025-11-01"), false)
        .await;
    assert_eq!(checked(&app, "ACME").await, None);

    assert_eq!(splits::refresh_stale(&app.state, 40).await.unwrap(), 0);
    assert_eq!(checked(&app, "ACME").await, Some(false));
}
