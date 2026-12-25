//! Page reads against slow price sources: they answer with the recorded prices and leave the
//! lookups running, while a stored figure keeps waiting for the real price.

use std::time::{Duration, Instant};

use picsou::jobs::scheduler;
use picsou::market::page_prices::PageRead;
use picsou::testing::{Client, Response, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PENDING: &str = "x-prices-pending";
/// Past the two seconds a page waits, well under the ten a price without a fallback gets.
const SLOW: Duration = Duration::from_secs(4);

fn d(value: &Value) -> Decimal {
    value.to_string().parse().expect("a number")
}

/// One Yahoo chart, answered after `delay`; the mock refuses more than `calls` requests.
async fn chart(yahoo: &MockServer, symbol: &str, price: f64, delay: Duration, calls: u64) {
    Mock::given(method("GET"))
        .and(path(format!("/v8/finance/chart/{symbol}")))
        .respond_with(ResponseTemplate::new(200).set_delay(delay).set_body_json(
            json!({"chart": {"result": [{
                    "meta": {"currency": "EUR", "regularMarketPrice": price},
                    "timestamp": [1768471200],
                    "indicators": {"quote": [{"close": [price]}]}
                }], "error": null}}),
        ))
        .expect(calls)
        .mount(yahoo)
        .await;
}

async fn app(yahoo: &MockServer) -> TestApp {
    TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await
}

async fn sql(app: &TestApp, statement: &str) {
    app.state
        .db
        .execute_batch(statement)
        .await
        .expect(statement);
}

async fn account(app: &TestApp, kind: &str, currency: &str, balance: i64) -> i64 {
    picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, is_manual, color, created_at, updated_at) \
         SELECT member_id, $1, $2::account_type, $3, $4, true, '#000000', now(), now() \
         FROM app_user WHERE username = 'admin' RETURNING id",
    )
    .bind(kind)
    .bind(kind)
    .bind(currency)
    .bind(Decimal::from(balance))
    .fetch_one(&app.state.db)
    .await
    .expect("account")
}

/// A PEA holding ten shares of CW8, with yesterday's price recorded when `recorded` gives one.
async fn pea(app: &TestApp, recorded: Option<i64>) -> i64 {
    let id = account(app, "PEA", "EUR", 0).await;
    sql(
        app,
        &format!(
            "INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, created_at, updated_at) \
             VALUES ({id}, 'CW8', 'World', 10, 90, now(), now())"
        ),
    )
    .await;
    if let Some(price) = recorded {
        sql(
            app,
            &format!(
                "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) \
                 VALUES ('CW8', '2026-01-14', {price}, now())"
            ),
        )
        .await;
    }
    id
}

async fn timed(client: &Client, path: &str) -> (Response, Duration) {
    let started = Instant::now();
    let response = client.get(path).send().await;
    let elapsed = started.elapsed();
    assert_eq!(response.status, 200, "{path}: {}", response.text());
    (response, elapsed)
}

fn total(accounts: &Response) -> Decimal {
    accounts
        .json()
        .as_array()
        .expect("accounts")
        .iter()
        .map(|a| d(&a["currentBalanceEur"]))
        .sum()
}

#[tokio::test]
async fn ten_pages_answer_with_the_recorded_price_and_share_one_lookup() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "CW8", 120.0, SLOW, 1).await;
    let app = app(&yahoo).await;
    pea(&app, Some(100)).await;
    let admin = app.login_admin().await;

    let pages = (0..10).map(|_| timed(&admin, "/api/accounts"));
    for (response, elapsed) in futures::future::join_all(pages).await {
        assert!(elapsed < SLOW, "waited {elapsed:?}");
        assert_eq!(total(&response), Decimal::from(1000));
        assert_eq!(response.header(PENDING), Some("true"));
    }

    // The lookup outlived the pages that gave up on it: asking again reads its answer.
    tokio::time::sleep(SLOW).await;
    let (again, elapsed) = timed(&admin, "/api/accounts").await;
    assert!(elapsed < Duration::from_secs(1), "waited {elapsed:?}");
    assert_eq!(total(&again), Decimal::from(1200));
    assert_eq!(again.header(PENDING), None);
}

#[tokio::test]
async fn a_line_priced_by_the_deadline_is_marked_stale_and_dated() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "CW8", 120.0, SLOW, 1).await;
    let app = app(&yahoo).await;
    let id = pea(&app, Some(100)).await;
    let admin = app.login_admin().await;

    let (response, _) = timed(&admin, &format!("/api/accounts/{id}/holdings")).await;
    let line = &response.json()[0];
    assert_eq!(line["priceStale"], true, "{line}");
    assert_eq!(line["priceAsOf"], "2026-01-14");
    assert_eq!(d(&line["currentValueEur"]), Decimal::from(1000));
}

#[tokio::test]
async fn a_line_with_nothing_to_fall_back_on_is_waited_for() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "CW8", 120.0, SLOW, 1).await;
    let app = app(&yahoo).await;
    pea(&app, None).await;
    let admin = app.login_admin().await;

    let (response, _) = timed(&admin, "/api/accounts").await;
    assert_eq!(
        total(&response),
        Decimal::from(1200),
        "the total must not drop"
    );
    assert_eq!(response.header(PENDING), None);
}

#[tokio::test]
async fn a_line_the_bank_values_does_not_hold_the_page() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "CW8", 120.0, SLOW, 1).await;
    let app = app(&yahoo).await;
    let id = pea(&app, None).await;
    sql(
        &app,
        &format!("UPDATE account_holding SET provider_value_eur = 1100 WHERE account_id = {id}"),
    )
    .await;
    let admin = app.login_admin().await;

    let (response, elapsed) = timed(&admin, "/api/accounts").await;
    assert!(elapsed < SLOW, "waited {elapsed:?}");
    assert_eq!(total(&response), Decimal::from(1100));
    assert_eq!(response.header(PENDING), Some("true"));
}

#[tokio::test]
async fn a_known_rate_stands_in_for_a_slow_one() {
    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"chart": {"result": [{
            "meta": {"currency": "EUR", "regularMarketPrice": 0.9}
        }], "error": null}})),
        )
        .up_to_n_times(1)
        .mount(&yahoo)
        .await;
    let app = app(&yahoo).await;
    account(&app, "CHECKING", "USD", 1000).await;
    let admin = app.login_admin().await;
    let (first, _) = timed(&admin, "/api/accounts").await;
    assert_eq!(total(&first), Decimal::from(900));

    // The cached rate expired, as did the session, and the next read is slow.
    app.clock.advance(Duration::from_secs(20 * 60));
    let admin = app.login_admin().await;
    chart(&yahoo, "USDEUR=X", 0.8, SLOW, 1).await;
    let (second, elapsed) = timed(&admin, "/api/accounts").await;
    assert!(elapsed < SLOW, "waited {elapsed:?}");
    assert_eq!(
        total(&second),
        Decimal::from(900),
        "not the dollars as euros"
    );
    assert_eq!(second.header(PENDING), Some("true"));
}

#[tokio::test]
async fn a_page_does_not_ask_yahoo_during_its_pause_for_a_price_it_has() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "CW8", 120.0, Duration::ZERO, 0).await;
    let app = app(&yahoo).await;
    let id = pea(&app, Some(100)).await;
    // The gold gram is priced from a Yahoo future.
    chart(&yahoo, "GC=F", 3000.0, Duration::ZERO, 0).await;
    hold(&app, id, "GOLD:GRAM").await;
    sql(
        &app,
        "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) \
         VALUES ('GOLD:GRAM', '2026-01-14', 80, now())",
    )
    .await;
    let admin = app.login_admin().await;

    app.state.market.cooldown().arm(Some("120"));
    let (response, _) = timed(&admin, "/api/accounts").await;
    assert_eq!(total(&response), Decimal::from(1800));
    assert_eq!(response.header(PENDING), None, "nothing is on its way");
}

#[tokio::test]
async fn the_daily_snapshot_waits_for_the_real_price_and_pages_store_nothing() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "CW8", 120.0, SLOW, 1).await;
    let app = app(&yahoo).await;
    let id = pea(&app, Some(100)).await;
    let admin = app.login_admin().await;
    let stored = || async {
        picsou::db::query_scalar::<String>(
            "SELECT balance::text FROM balance_snapshot WHERE account_id = $1",
        )
        .bind(id)
        .fetch_all(&app.state.db)
        .await
        .expect("snapshots")
    };

    let history = format!("/api/history?accountIds={id}&months=12");
    let pages = ["/api/accounts", "/api/dashboard", &history].map(|page| timed(&admin, page));
    for (response, elapsed) in futures::future::join_all(pages).await {
        assert!(elapsed < SLOW, "waited {elapsed:?}");
        assert_eq!(response.header(PENDING), Some("true"));
    }
    assert!(stored().await.is_empty(), "a page stored a point");

    // The lookup the pages gave up on is still running: the snapshot waits for its answer.
    scheduler::daily_snapshots(&app.state)
        .await
        .expect("daily snapshots");
    let points: Vec<Decimal> = stored().await.iter().map(|b| b.parse().unwrap()).collect();
    assert_eq!(points, [Decimal::from(1200)]);
}

async fn hold(app: &TestApp, account: i64, ticker: &str) {
    sql(
        app,
        &format!(
            "INSERT INTO account_holding (account_id, ticker, name, quantity, average_buy_in, created_at, updated_at) \
             VALUES ({account}, '{ticker}', '{ticker}', 10, 90, now(), now())"
        ),
    )
    .await;
}

#[tokio::test]
async fn a_slow_ticker_holds_back_no_other() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "CW8", 120.0, SLOW, 1).await;
    chart(&yahoo, "NEWX", 50.0, Duration::ZERO, 1).await;
    let app = app(&yahoo).await;
    let id = pea(&app, Some(100)).await;
    hold(&app, id, "NEWX").await;
    let admin = app.login_admin().await;

    let (response, elapsed) = timed(&admin, "/api/accounts").await;
    assert!(elapsed < SLOW, "waited {elapsed:?}");
    assert_eq!(
        total(&response),
        Decimal::from(1500),
        "NEWX has its live price"
    );
}

#[tokio::test]
async fn an_account_counted_in_units_waits_whatever_the_bank_says_of_another_line() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "CW8", 120.0, SLOW, 1).await;
    let app = app(&yahoo).await;
    let line = pea(&app, None).await;
    let units = account(&app, "OTHER", "EUR", 10).await;
    sql(
        &app,
        &format!(
            "UPDATE account_holding SET provider_value_eur = 1100 WHERE account_id = {line};\
             UPDATE account SET ticker = 'CW8' WHERE id = {units};"
        ),
    )
    .await;
    let admin = app.login_admin().await;

    let (response, _) = timed(&admin, "/api/accounts").await;
    let accounts = response.json();
    let units = accounts
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == units)
        .unwrap();
    assert_eq!(
        d(&units["currentBalanceEur"]),
        Decimal::from(1200),
        "not ten euros"
    );
}

#[tokio::test]
async fn pages_share_one_logo_lookup_and_keep_the_logos_they_have() {
    let coingecko = MockServer::start().await;
    let markets =
        |id: &str, delay: Duration| {
            Mock::given(method("GET"))
            .and(path("/coins/markets"))
            .and(wiremock::matchers::query_param("ids", id))
            .respond_with(ResponseTemplate::new(200).set_delay(delay).set_body_json(json!([
                {"id": id, "symbol": id, "image": format!("https://logos.test/{id}.png")}
            ])))
            .expect(1)
        };
    markets("bitcoin", Duration::ZERO).mount(&coingecko).await;
    markets("ethereum", SLOW).mount(&coingecko).await;
    Mock::given(method("GET"))
        .and(path("/simple/price"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "bitcoin": {"eur": 50000}, "ethereum": {"eur": 3000}
        })))
        .mount(&coingecko)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("COINGECKO_BASE_URL", coingecko.uri())
        .spawn()
        .await;
    let id = account(&app, "CRYPTO", "EUR", 0).await;
    hold(&app, id, "BTC").await;
    let admin = app.login_admin().await;
    let holdings = format!("/api/accounts/{id}/holdings");
    timed(&admin, &holdings).await;

    hold(&app, id, "ETH").await;
    let pages = (0..5).map(|_| timed(&admin, &holdings));
    for (response, elapsed) in futures::future::join_all(pages).await {
        assert!(elapsed < SLOW, "waited {elapsed:?}");
        let lines = response.json();
        let btc = lines
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["ticker"] == "BTC")
            .unwrap();
        assert_eq!(btc["logoUrl"], "https://logos.test/bitcoin.png");
        assert_eq!(response.header(PENDING), Some("true"));
    }
    // Let the one lookup end before the mock counts its calls.
    tokio::time::sleep(SLOW).await;
}

#[tokio::test]
async fn a_line_without_a_fallback_is_looked_up_first() {
    let yahoo = MockServer::start().await;
    for slow in ["AAA", "BBB", "CCC", "DDD", "EEE"] {
        chart(&yahoo, slow, 100.0, SLOW * 3, 1).await;
    }
    chart(&yahoo, "ZZZ", 50.0, Duration::ZERO, 1).await;
    let app = app(&yahoo).await;
    let id = account(&app, "PEA", "EUR", 0).await;
    for slow in ["AAA", "BBB", "CCC", "DDD", "EEE"] {
        hold(&app, id, slow).await;
        sql(
            &app,
            &format!(
                "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) \
                 VALUES ('{slow}', '2026-01-14', 100, now())"
            ),
        )
        .await;
    }
    hold(&app, id, "ZZZ").await;
    let admin = app.login_admin().await;

    let (response, elapsed) = timed(&admin, "/api/accounts").await;
    assert!(elapsed < SLOW, "waited {elapsed:?}");
    assert_eq!(total(&response), Decimal::from(5500));
    // The fifth slow lookup starts when one of the first four ends: let it reach the mock.
    tokio::time::sleep(SLOW * 3).await;
}

#[tokio::test]
async fn a_slow_isin_is_answered_from_its_recorded_price() {
    const ISIN: &str = "LU1681043599";
    let justetf = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404).set_delay(SLOW))
        .mount(&justetf)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("JUSTETF_BASE_URL", justetf.uri())
        .spawn()
        .await;
    let id = pea(&app, None).await;
    sql(
        &app,
        &format!(
            "UPDATE account_holding SET isin = '{ISIN}' WHERE account_id = {id};\
             INSERT INTO price_snapshot (ticker, date, price_eur, created_at) \
             VALUES ('{ISIN}', '2026-01-14', 100, now())"
        ),
    )
    .await;
    let admin = app.login_admin().await;

    let (response, elapsed) = timed(&admin, "/api/accounts").await;
    assert!(elapsed < SLOW, "waited {elapsed:?}");
    assert_eq!(total(&response), Decimal::from(1000));
    assert_eq!(response.header(PENDING), Some("true"));
}

#[tokio::test]
async fn the_prices_route_answers_with_what_it_knows() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "NEWX", 50.0, Duration::ZERO, 1).await;
    chart(&yahoo, "CW8", 120.0, SLOW, 1).await;
    let app = app(&yahoo).await;
    let admin = app.login_admin().await;
    timed(&admin, "/api/prices?tickers=NEWX").await;

    let (response, elapsed) = timed(&admin, "/api/prices?tickers=NEWX,CW8,EUR").await;
    assert!(elapsed < SLOW, "waited {elapsed:?}");
    assert_eq!(response.header(PENDING), Some("true"));
    let prices = response.json();
    assert_eq!(d(&prices["NEWX"]), Decimal::from(50));
    assert_eq!(d(&prices["EUR"]), Decimal::ONE);
    assert!(prices.get("CW8").is_none(), "{prices}");
}

#[tokio::test]
async fn a_429_met_on_the_way_spares_the_tickers_with_a_recorded_price() {
    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "60"))
        .mount(&yahoo)
        .await;
    let app = app(&yahoo).await;
    let id = account(&app, "PEA", "EUR", 0).await;
    for n in 0..12 {
        hold(&app, id, &format!("TST{n}")).await;
        sql(
            &app,
            &format!(
                "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) \
                 VALUES ('TST{n}', '2026-01-14', 100, now())"
            ),
        )
        .await;
    }
    let admin = app.login_admin().await;

    let (response, _) = timed(&admin, "/api/accounts").await;
    assert_eq!(total(&response), Decimal::from(12_000));
    let (_, _) = timed(&admin, "/api/prices?tickers=TST10,TST11").await;
    let asked = yahoo.received_requests().await.unwrap().len();
    assert!(
        asked <= 4,
        "{asked} requests to a source asking for a pause"
    );
}

#[tokio::test]
async fn one_slow_ticker_leaves_the_prices_route_its_fast_ones() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "NEWX", 50.0, Duration::ZERO, 1).await;
    chart(&yahoo, "CW8", 120.0, SLOW, 1).await;
    let app = app(&yahoo).await;
    let admin = app.login_admin().await;

    let (response, _) = timed(&admin, "/api/prices?tickers=CW8,NEWX").await;
    assert_eq!(d(&response.json()["NEWX"]), Decimal::from(50));
}

/// Two foreign currencies, both slow, neither ever read.
async fn slow_rates(yahoo: &MockServer) {
    chart(yahoo, "USDEUR=X", 0.9, SLOW, 1).await;
    chart(yahoo, "GBPEUR=X", 1.2, SLOW, 1).await;
}

#[tokio::test]
async fn a_rate_that_never_comes_costs_the_others_nothing() {
    let yahoo = MockServer::start().await;
    // Never within the ten seconds Yahoo is given.
    for silent in ["USD", "CHF", "JPY", "SEK"] {
        chart(&yahoo, &format!("{silent}EUR=X"), 0.5, SLOW * 5, 1).await;
    }
    chart(&yahoo, "GBPEUR=X", 1.2, Duration::from_secs(1), 1).await;
    let app = app(&yahoo).await;
    for currency in ["USD", "CHF", "JPY", "SEK", "GBP"] {
        account(&app, "REAL_ESTATE", currency, 1000).await;
    }
    let admin = app.login_admin().await;

    let (response, elapsed) = timed(&admin, "/api/real-estate/summary").await;
    let body = response.json();
    // The four unknown rates leave their amount unconverted, as any missing rate does.
    assert_eq!(d(&body["grossValue"]), Decimal::from(5200), "{body}");
    assert!(
        elapsed < Duration::from_secs(12),
        "the waits add up: {elapsed:?}"
    );
}

#[tokio::test]
async fn expenses_in_two_currencies_wait_for_both_rates_at_once() {
    let yahoo = MockServer::start().await;
    slow_rates(&yahoo).await;
    let app = app(&yahoo).await;
    let id = account(&app, "CHECKING", "EUR", 0).await;
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual) VALUES \
             ({id}, '2025-12-10', 'Rent', -1000, 'USD', true), \
             ({id}, '2025-12-11', 'Food', -1000, 'GBP', true)"
        ),
    )
    .await;
    let admin = app.login_admin().await;

    let path = "/api/analysis/essential-expenses/estimate";
    let (response, elapsed) = timed(&admin, path).await;
    assert_eq!(d(&response.json()["estimate"]), Decimal::from(2100));
    assert!(elapsed < SLOW * 2, "one rate after the other: {elapsed:?}");
}

#[tokio::test]
async fn a_rate_asked_late_still_gets_its_own_wait() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "USDEUR=X", 0.9, SLOW, 1).await;
    chart(&yahoo, "GBPEUR=X", 1.2, Duration::from_millis(500), 1).await;
    let app = app(&yahoo).await;
    let prices = &app.state.ledger.prices;

    let page = PageRead::new(Duration::from_millis(100), Duration::from_secs(1));
    let (dollar, pound) = page
        .scope(async {
            (
                prices.fx_rate_eur("USD").await,
                prices.fx_rate_eur("GBP").await,
            )
        })
        .await;
    assert_eq!(dollar, None);
    assert_eq!(pound, Some("1.2".parse().unwrap()));
    // Let the slow lookup reach its end before the mock counts its calls.
    tokio::time::sleep(SLOW).await;
}

/// The time a goal on a dollar and a pound account takes to answer at `path`, and its answer.
async fn goal_with_slow_rates(path: &str) -> (Value, Duration) {
    let yahoo = MockServer::start().await;
    slow_rates(&yahoo).await;
    let app = app(&yahoo).await;
    let ids = [
        account(&app, "SAVINGS", "USD", 1000).await,
        account(&app, "SAVINGS", "GBP", 1000).await,
    ];
    let goal: i64 = picsou::db::query_scalar(
        "INSERT INTO goal (member_id, name, type, target_amount, deadline) \
         SELECT member_id, 'House', 'SAVINGS_TARGET', 10000, '2030-01-01' \
         FROM app_user WHERE username = 'admin' RETURNING id",
    )
    .fetch_one(&app.state.db)
    .await
    .expect("goal");
    for id in ids {
        sql(
            &app,
            &format!("INSERT INTO goal_account (goal_id, account_id) VALUES ({goal}, {id})"),
        )
        .await;
    }
    let admin = app.login_admin().await;
    let (response, elapsed) = timed(&admin, &path.replace("{id}", &goal.to_string())).await;
    (response.json(), elapsed)
}

#[tokio::test]
async fn a_goal_waits_for_the_rates_of_its_accounts_at_once() {
    let (goal, elapsed) = goal_with_slow_rates("/api/goals/{id}").await;
    assert_eq!(d(&goal["currentTotal"]), Decimal::from(2100));
    assert!(elapsed < SLOW * 2, "one rate after the other: {elapsed:?}");
}

#[tokio::test]
async fn the_months_of_a_goal_wait_for_its_rates_at_once() {
    let (_, elapsed) = goal_with_slow_rates("/api/goals/{id}/months").await;
    assert!(elapsed < SLOW * 2, "one rate after the other: {elapsed:?}");
}

#[tokio::test]
async fn the_budget_allocation_waits_for_its_rates_at_once() {
    let yahoo = MockServer::start().await;
    slow_rates(&yahoo).await;
    let app = app(&yahoo).await;
    account(&app, "SAVINGS", "USD", 1000).await;
    account(&app, "SAVINGS", "GBP", 1000).await;
    let admin = app.login_admin().await;
    let (_, elapsed) = timed(&admin, "/api/allocation").await;
    assert!(elapsed < SLOW * 2, "one rate after the other: {elapsed:?}");
}

#[tokio::test]
async fn pence_use_the_pound_a_job_read_when_yahoo_is_slow() {
    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/GBPEUR=X"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"chart": {"result": [{
            "meta": {"currency": "EUR", "regularMarketPrice": 1.2}
        }], "error": null}})),
        )
        .up_to_n_times(1)
        .mount(&yahoo)
        .await;
    let app = app(&yahoo).await;
    // Outside a page, as the daily snapshot reads it.
    app.state.ledger.prices.fx_rate_eur("GBX").await;
    app.clock.advance(Duration::from_secs(20 * 60));
    chart(&yahoo, "GBPEUR=X", 1.3, SLOW, 1).await;

    let page = PageRead::new(Duration::from_millis(100), Duration::from_millis(200));
    let penny = page.scope(app.state.ledger.prices.fx_rate_eur("GBp")).await;
    assert_eq!(penny, Some("0.012".parse().unwrap()));
    // Let the slow lookup reach its end before the mock counts its calls.
    tokio::time::sleep(SLOW).await;
}

#[tokio::test]
async fn pence_follow_the_pound() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "GBPEUR=X", 1.2, Duration::ZERO, 1).await;
    let app = app(&yahoo).await;
    let prices = &app.state.ledger.prices;
    let page = PageRead::new(Duration::from_millis(500), Duration::from_secs(1));
    let (pound, penny) = page
        .scope(async {
            (
                prices.fx_rate_eur("GBP").await,
                prices.fx_rate_eur("GBp").await,
            )
        })
        .await;
    assert_eq!(pound, Some("1.2".parse().unwrap()));
    assert_eq!(penny, Some("0.012".parse().unwrap()));
}

#[tokio::test]
async fn a_currency_code_in_lower_case_finds_the_rate_already_read() {
    let yahoo = MockServer::start().await;
    chart(&yahoo, "USDEUR=X", 0.9, SLOW, 1).await;
    let app = app(&yahoo).await;
    let prices = &app.state.ledger.prices;
    prices.fx_rate_eur("USD").await;
    app.clock.advance(Duration::from_secs(20 * 60));
    yahoo.reset().await;
    chart(&yahoo, "USDEUR=X", 0.8, SLOW, 1).await;

    let page = PageRead::new(Duration::from_millis(100), Duration::from_millis(200));
    let rate = page.scope(prices.fx_rate_eur("usd")).await;
    assert_eq!(rate, Some("0.9".parse().unwrap()));
    // Let the slow lookup reach its end before the mock counts its calls.
    tokio::time::sleep(SLOW).await;
}

#[tokio::test]
async fn an_account_counted_in_units_never_shows_them_as_euros() {
    let yahoo = MockServer::start().await;
    // Quoted in dollars: the price, then the rate, take longer together than the ten seconds a
    // line without a fallback gets.
    let slow = Duration::from_secs(6);
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/CW8"))
        .respond_with(ResponseTemplate::new(200).set_delay(slow).set_body_json(
            json!({"chart": {"result": [{
                "meta": {"currency": "USD", "regularMarketPrice": 100.0}
            }], "error": null}}),
        ))
        .mount(&yahoo)
        .await;
    chart(&yahoo, "USDEUR=X", 0.9, slow, 1).await;
    let app = app(&yahoo).await;
    let units = account(&app, "OTHER", "EUR", 10).await;
    sql(
        &app,
        &format!("UPDATE account SET ticker = 'CW8' WHERE id = {units}"),
    )
    .await;
    let admin = app.login_admin().await;

    let (response, _) = timed(&admin, "/api/accounts").await;
    assert_eq!(total(&response), Decimal::from(900), "not ten euros");
}

#[tokio::test]
async fn answers_that_keep_coming_do_not_push_the_deadline_back() {
    let yahoo = MockServer::start().await;
    let app = app(&yahoo).await;
    let id = account(&app, "PEA", "EUR", 0).await;
    // Four at a time, one answer every 70 ms: sixty of them last more than four seconds.
    for n in 0..60_u64 {
        let ticker = format!("T{n:02}");
        let delay = Duration::from_millis(if n < 4 { 70 * (n + 1) } else { 280 });
        Mock::given(method("GET"))
            .and(path(format!("/v8/finance/chart/{ticker}")))
            .respond_with(ResponseTemplate::new(200).set_delay(delay).set_body_json(
                json!({"chart": {"result": [{
                    "meta": {"currency": "EUR", "regularMarketPrice": 100.0}
                }], "error": null}}),
            ))
            .mount(&yahoo)
            .await;
        hold(&app, id, &ticker).await;
        sql(
            &app,
            &format!(
                "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) \
                 VALUES ('{ticker}', '2026-01-14', 100, now())"
            ),
        )
        .await;
    }
    let admin = app.login_admin().await;

    let (response, elapsed) = timed(&admin, "/api/accounts").await;
    assert_eq!(total(&response), Decimal::from(60_000));
    assert!(elapsed < Duration::from_secs(3), "waited {elapsed:?}");
}
