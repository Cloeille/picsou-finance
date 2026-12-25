//! GET /api/accounts/{id}/history-gaps (#1513): the lines whose missing prices keep a synced
//! securities account's past days undrawn, and over which period. Every figure is made up; the
//! TestApp clock is fixed at 2026-01-15.

use chrono::{Datelike, Days, NaiveDate};
use picsou::ledger::model::{NewTransaction, TransactionType};
use picsou::ledger::transactions;
use picsou::testing::{Client, TestApp};
use serde_json::{Value, json};

use super::analysis_support::{Acct, account, d, get_json, holding, share, signed_in, simple, sql};

fn day(text: &str) -> NaiveDate {
    text.parse().expect("a date")
}

/// A price for `ticker` on every weekday of `from..=to`, but the days in `closed`.
async fn weekday_prices(app: &TestApp, ticker: &str, from: &str, to: &str, closed: &[&str]) {
    let closed: Vec<NaiveDate> = closed.iter().map(|c| day(c)).collect();
    let mut rows = Vec::new();
    let mut current = day(from);
    while current <= day(to) {
        if current.weekday().number_from_monday() <= 5 && !closed.contains(&current) {
            rows.push(format!("('{ticker}', '{current}', 52.5)"));
        }
        current = current + Days::new(1);
    }
    for chunk in rows.chunks(500) {
        sql(
            app,
            &format!(
                "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES {}",
                chunk.join(", ")
            ),
        )
        .await;
    }
}

async fn trade(app: &TestApp, account: i64, date: &str, kind: TransactionType, ticker: &str) {
    let mut tx = NewTransaction::new(account, day(date), ticker, d("0"));
    tx.is_manual = false;
    tx.tx_type = Some(kind);
    tx.ticker = Some(ticker.to_owned());
    tx.name = Some(format!("{ticker} SA"));
    tx.quantity = Some(d("12"));
    tx.price_per_unit = Some(d("40"));
    transactions::insert(&app.state.db, &tx, app.state.clock.now())
        .await
        .expect("trade");
}

/// Today's point of a synced account: the anchor the gaps read and the rebuild after an alias
/// replay up to.
async fn today_point(app: &TestApp, account: i64) {
    sql(
        app,
        &format!(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at) \
             VALUES ({account}, '2026-01-15', 630, 480, 'DERIVED', now())"
        ),
    )
    .await;
}

async fn synced_account(app: &TestApp, member: i64) -> i64 {
    account(
        app,
        Acct {
            manual: false,
            ..Acct::new(member, "COMPTE_TITRES", "0")
        },
    )
    .await
}

/// A synced securities account holding LISTED, priced on weekdays but two holidays (14 October,
/// GONE1's last day held, and 25 December, after both sales), and two lines that never had a
/// price and were sold since: GONE1 from 1 September to 15 October 2025, GONE2 from 1 October to
/// 28 November 2025, so they overlap.
async fn account_with_unpriced_lines(app: &TestApp, member: i64) -> i64 {
    let cto = account(
        app,
        Acct {
            manual: false,
            ..Acct::new(member, "COMPTE_TITRES", "630")
        },
    )
    .await;
    holding(app, cto, "LISTED", "12", Some("40")).await;
    weekday_prices(
        app,
        "LISTED",
        "2025-09-01",
        "2026-01-14",
        &["2025-10-14", "2025-12-25"],
    )
    .await;
    trade(app, cto, "2025-09-01", TransactionType::Buy, "LISTED").await;
    trade(app, cto, "2025-09-01", TransactionType::Buy, "GONE1").await;
    trade(app, cto, "2025-10-15", TransactionType::Sell, "GONE1").await;
    trade(app, cto, "2025-10-01", TransactionType::Buy, "GONE2").await;
    trade(app, cto, "2025-11-28", TransactionType::Sell, "GONE2").await;
    today_point(app, cto).await;
    cto
}

fn gaps(client_answer: &Value) -> Vec<(String, String, String)> {
    client_answer
        .as_array()
        .expect("an array")
        .iter()
        .map(|g| {
            (
                g["ticker"].as_str().unwrap().to_owned(),
                g["from"].as_str().unwrap().to_owned(),
                g["to"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

async fn history_dates(client: &Client, account: i64) -> Vec<String> {
    get_json(
        client,
        &format!("/api/accounts/{account}/history?from=2025-08-01&to=2026-01-15"),
    )
    .await
    .as_array()
    .expect("an array")
    .iter()
    .map(|row| row["date"].as_str().unwrap().to_owned())
    .collect()
}

#[tokio::test]
async fn each_unpriced_line_is_named_with_the_days_it_keeps_undrawn() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = account_with_unpriced_lines(&app, alice).await;

    let answer = get_json(&client, &format!("/api/accounts/{cto}/history-gaps")).await;

    // Each from its first weekday held to the last day only it kept undrawn, weekends inside: a
    // weekend or a LISTED holiday is no gap (GONE1's ends the day before its last day held), and
    // the overlap names both lines.
    assert_eq!(
        gaps(&answer),
        vec![
            (
                "GONE1".to_owned(),
                "2025-09-01".to_owned(),
                "2025-10-13".to_owned()
            ),
            (
                "GONE2".to_owned(),
                "2025-10-01".to_owned(),
                "2025-11-27".to_owned()
            ),
        ]
    );
    assert_eq!(answer[0]["name"], json!("GONE1 SA"));
    // Read only: nothing was drawn.
    assert_eq!(history_dates(&client, cto).await, vec!["2026-01-15"]);
}

#[tokio::test]
async fn a_co_owner_reads_the_gaps_and_a_stranger_gets_a_404() {
    let app = TestApp::with_admin().await;
    let (alice, _) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let (_, carol_client) = signed_in(&app, "carol").await;
    let cto = account_with_unpriced_lines(&app, alice).await;
    share(&app, cto, alice, "50").await;
    share(&app, cto, bob, "50").await;

    let shared = get_json(&bob_client, &format!("/api/accounts/{cto}/history-gaps")).await;
    assert_eq!(gaps(&shared).len(), 2);
    let stranger = carol_client
        .get(&format!("/api/accounts/{cto}/history-gaps"))
        .send()
        .await;
    assert_eq!(stranger.status, 404);
}

#[tokio::test]
async fn an_account_the_replay_does_not_draw_has_no_gap() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let checking = simple(&app, alice, "CHECKING", "100").await;
    let manual = simple(&app, alice, "PEA", "100").await;
    holding(&app, manual, "GONE1", "3", None).await;

    for id in [checking, manual] {
        let answer = get_json(&client, &format!("/api/accounts/{id}/history-gaps")).await;
        assert_eq!(answer, json!([]), "account {id}");
    }
}

/// The past of an account a source outside Picsou writes (#1264) is what that source states: no
/// rebuild draws it, so the same trades name no line.
#[tokio::test]
async fn a_pushed_account_has_no_gap() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = account_with_unpriced_lines(&app, alice).await;
    let url = format!("/api/accounts/{cto}/history-gaps");
    assert_eq!(gaps(&get_json(&client, &url).await).len(), 2);

    sql(
        &app,
        &format!("UPDATE account SET external_account_id = 'ext_my-club_cto' WHERE id = {cto}"),
    )
    .await;

    assert_eq!(get_json(&client, &url).await, json!([]));
}

#[tokio::test]
async fn following_a_price_settles_the_gap_and_draws_the_days() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = account_with_unpriced_lines(&app, alice).await;
    let path = format!("/api/accounts/{cto}/history-gaps");

    let first = client
        .put(&format!("/api/accounts/{cto}/holdings/GONE1/price-alias"))
        .json(&json!({"target": "LISTED"}))
        .send()
        .await;
    assert_eq!(first.status, 200, "{}", first.text());
    // GONE1 is priced now; GONE2 still keeps its own days, the overlap included, undrawn.
    assert_eq!(
        gaps(&get_json(&client, &path).await),
        vec![(
            "GONE2".to_owned(),
            "2025-10-01".to_owned(),
            "2025-11-27".to_owned()
        )]
    );
    let drawn = history_dates(&client, cto).await;
    assert!(drawn.contains(&"2025-09-02".to_owned()), "{drawn:?}");
    assert!(!drawn.contains(&"2025-10-02".to_owned()), "{drawn:?}");

    let second = client
        .put(&format!("/api/accounts/{cto}/holdings/GONE2/price-alias"))
        .json(&json!({"target": "LISTED"}))
        .send()
        .await;
    assert_eq!(second.status, 200, "{}", second.text());
    assert_eq!(get_json(&client, &path).await, json!([]));
    let drawn = history_dates(&client, cto).await;
    assert!(drawn.contains(&"2025-10-02".to_owned()), "{drawn:?}");
    assert!(drawn.contains(&"2025-11-27".to_owned()), "{drawn:?}");
}

/// The read runs at each opening of the account page: a made-up account of 40 lines over four
/// years, one of them never priced, stays answered from the database alone.
#[tokio::test]
async fn a_large_account_is_read_in_one_pass() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = account(
        &app,
        Acct {
            manual: false,
            ..Acct::new(alice, "COMPTE_TITRES", "25200")
        },
    )
    .await;
    for n in 0..39 {
        let ticker = format!("LINE{n:02}");
        holding(&app, cto, &ticker, "12", Some("40")).await;
        weekday_prices(&app, &ticker, "2022-01-03", "2026-01-14", &[]).await;
        trade(&app, cto, "2022-01-03", TransactionType::Buy, &ticker).await;
    }
    trade(&app, cto, "2022-01-03", TransactionType::Buy, "GONE1").await;
    trade(&app, cto, "2025-06-02", TransactionType::Sell, "GONE1").await;
    today_point(&app, cto).await;

    let answer = get_json(&client, &format!("/api/accounts/{cto}/history-gaps")).await;

    assert_eq!(
        gaps(&answer),
        vec![(
            "GONE1".to_owned(),
            "2022-01-03".to_owned(),
            "2025-05-30".to_owned()
        )]
    );
}

/// Without a single price stored under its tickers, the replay draws nothing at all: the line is
/// named still, its whole holding, weekends included, since no other line was held to be priced on
/// those days.
#[tokio::test]
async fn an_account_with_no_price_at_all_names_its_line() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = account(
        &app,
        Acct {
            manual: false,
            ..Acct::new(alice, "COMPTE_TITRES", "0")
        },
    )
    .await;
    trade(&app, cto, "2025-09-01", TransactionType::Buy, "gone1").await;
    trade(&app, cto, "2025-10-15", TransactionType::Sell, "gone1").await;
    // Prices under another case are not the line's: the replay reads them under its exact ticker.
    weekday_prices(&app, "GONE1", "2025-09-01", "2026-01-14", &[]).await;
    today_point(&app, cto).await;

    let answer = get_json(&client, &format!("/api/accounts/{cto}/history-gaps")).await;

    // Upper-cased, as the alias that would price it is keyed; named as the trades gave it.
    assert_eq!(
        gaps(&answer),
        vec![(
            "GONE1".to_owned(),
            "2025-09-01".to_owned(),
            "2025-10-14".to_owned()
        )]
    );
    assert_eq!(answer[0]["name"], json!("gone1 SA"));
}

/// A source that only starts months after the purchase is named for the months before it, though
/// it prices the line since; a two-week outage later is not.
#[tokio::test]
async fn prices_that_start_late_are_named_and_a_short_outage_is_not() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = account(
        &app,
        Acct {
            manual: false,
            ..Acct::new(alice, "COMPTE_TITRES", "0")
        },
    )
    .await;
    weekday_prices(&app, "LATE", "2025-06-02", "2025-08-29", &[]).await;
    weekday_prices(&app, "LATE", "2025-09-15", "2026-01-14", &[]).await;
    trade(&app, cto, "2025-01-06", TransactionType::Buy, "LATE").await;
    trade(&app, cto, "2025-12-01", TransactionType::Sell, "LATE").await;
    today_point(&app, cto).await;

    let answer = get_json(&client, &format!("/api/accounts/{cto}/history-gaps")).await;

    assert_eq!(
        gaps(&answer),
        vec![(
            "LATE".to_owned(),
            "2025-01-06".to_owned(),
            "2025-06-01".to_owned()
        )]
    );
}

/// A fund priced once a month or a quarter is not named before three of its usual gaps without a
/// price, though its last one is over 45 days old; a daily line whose prices stopped is.
#[tokio::test]
async fn a_fund_priced_rarely_is_not_named_and_a_stopped_line_is() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = synced_account(&app, alice).await;
    for date in ["2025-04-01", "2025-07-01", "2025-10-01"] {
        weekday_prices(&app, "QUARTERLY", date, date, &[]).await;
    }
    for date in ["2025-08-28", "2025-09-29", "2025-10-28", "2025-11-28"] {
        weekday_prices(&app, "MONTHLY", date, date, &[]).await;
    }
    for fund in ["QUARTERLY", "MONTHLY"] {
        holding(&app, cto, fund, "12", Some("40")).await;
        trade(&app, cto, "2025-12-15", TransactionType::Buy, fund).await;
    }
    weekday_prices(&app, "STOPPED", "2025-06-02", "2025-10-31", &[]).await;
    trade(&app, cto, "2025-06-02", TransactionType::Buy, "STOPPED").await;
    trade(&app, cto, "2025-12-01", TransactionType::Sell, "STOPPED").await;
    today_point(&app, cto).await;

    let answer = get_json(&client, &format!("/api/accounts/{cto}/history-gaps")).await;

    assert_eq!(
        gaps(&answer),
        vec![(
            "STOPPED".to_owned(),
            "2025-11-01".to_owned(),
            "2025-11-30".to_owned()
        )]
    );
}

/// Prices that stopped 45 days before the latest stored day name the line, 44 days do not.
#[tokio::test]
async fn a_daily_line_is_named_from_45_days_without_a_price() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    for (ticker, last_price, named) in [
        ("STOP45", "2025-12-01", vec![("2025-12-02", "2025-12-09")]),
        ("STOP44", "2025-12-02", vec![]),
    ] {
        let cto = synced_account(&app, alice).await;
        weekday_prices(&app, ticker, "2025-11-03", last_price, &[]).await;
        trade(&app, cto, "2025-11-03", TransactionType::Buy, ticker).await;
        trade(&app, cto, "2025-12-10", TransactionType::Sell, ticker).await;
        today_point(&app, cto).await;

        let answer = get_json(&client, &format!("/api/accounts/{cto}/history-gaps")).await;

        let expected: Vec<_> = named
            .into_iter()
            .map(|(from, to)| (ticker.to_owned(), from.to_owned(), to.to_owned()))
            .collect();
        assert_eq!(gaps(&answer), expected, "{ticker}");
    }
}

/// A fund priced once a month or a quarter is not named, and does not hide a line without a
/// source held on the same days: after the quarterly fund's last price, or between two prices of
/// a monthly one still priced.
#[tokio::test]
async fn a_fund_priced_rarely_does_not_hide_a_line_without_a_source() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    for date in ["2025-04-01", "2025-07-01", "2025-10-01"] {
        weekday_prices(&app, "QUARTERLY", date, date, &[]).await;
    }
    for date in [
        "2025-08-28",
        "2025-09-29",
        "2025-10-28",
        "2025-11-28",
        "2025-12-29",
    ] {
        weekday_prices(&app, "MONTHLY", date, date, &[]).await;
    }
    for (fund, bought, sold, last_day) in [
        ("QUARTERLY", "2025-11-03", "2025-12-10", "2025-12-09"),
        ("MONTHLY", "2025-09-01", "2025-10-15", "2025-10-14"),
    ] {
        let cto = synced_account(&app, alice).await;
        holding(&app, cto, fund, "12", Some("40")).await;
        trade(&app, cto, bought, TransactionType::Buy, fund).await;
        trade(&app, cto, bought, TransactionType::Buy, "GONE1").await;
        trade(&app, cto, sold, TransactionType::Sell, "GONE1").await;
        today_point(&app, cto).await;

        let answer = get_json(&client, &format!("/api/accounts/{cto}/history-gaps")).await;

        assert_eq!(
            gaps(&answer),
            vec![("GONE1".to_owned(), bought.to_owned(), last_day.to_owned())],
            "{fund}"
        );
    }
}

/// SPLIT, bought at 40 before a split the ledger never shows (the source has 4 that day) and sold
/// at 40 after it, is priced every weekday: its orders contradict its prices and its days are left
/// out (#1515), but no price is missing. An order on a day only REF, which it follows, has a price
/// does not make REF the cause: SPLIT has prices of its own.
#[tokio::test]
async fn a_line_whose_orders_contradict_its_prices_is_not_a_line_without_a_price() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = synced_account(&app, alice).await;
    holding(&app, cto, "LISTED", "12", Some("40")).await;
    for ticker in ["LISTED", "SPLIT"] {
        weekday_prices(&app, ticker, "2025-09-01", "2026-01-14", &[]).await;
        trade(&app, cto, "2025-09-01", TransactionType::Buy, ticker).await;
    }
    for change in [
        "UPDATE price_snapshot SET price_eur = 4 WHERE ticker = 'SPLIT' AND date = '2025-09-01'"
            .to_owned(),
        "UPDATE price_snapshot SET ticker = 'REF' WHERE ticker = 'SPLIT' AND date = '2025-10-15'"
            .to_owned(),
        format!(
            "INSERT INTO price_alias (member_id, ticker, target) VALUES ({alice}, 'SPLIT', 'REF')"
        ),
    ] {
        sql(&app, &change).await;
    }
    trade(&app, cto, "2025-10-15", TransactionType::Buy, "SPLIT").await;
    for _ in 0..2 {
        trade(&app, cto, "2025-11-28", TransactionType::Sell, "SPLIT").await;
    }
    today_point(&app, cto).await;
    let url = format!("/api/accounts/{cto}/history-gaps");

    assert_eq!(gaps(&get_json(&client, &url).await), vec![]);

    // GONE1 never had a price: it alone keeps the days after the sale of SPLIT undrawn, and
    // following a price would not draw the ones before.
    trade(&app, cto, "2025-09-01", TransactionType::Buy, "GONE1").await;
    trade(&app, cto, "2025-12-16", TransactionType::Sell, "GONE1").await;
    assert_eq!(
        gaps(&get_json(&client, &url).await),
        vec![(
            "GONE1".to_owned(),
            "2025-11-28".to_owned(),
            "2025-12-15".to_owned()
        )]
    );
}

/// GONE1 never had a price and follows REF, which shows 4 on the day GONE1 was bought at 40 and
/// 52.50 on the day it was sold at 40: the wrong instrument. The line stays listed, or the member
/// would read that all is settled beside an empty curve, however short the holding.
#[tokio::test]
async fn a_line_whose_orders_contradict_the_price_it_follows_stays_listed() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = synced_account(&app, alice).await;
    holding(&app, cto, "LISTED", "12", Some("40")).await;
    for ticker in ["LISTED", "REF"] {
        weekday_prices(&app, ticker, "2025-09-01", "2026-01-14", &[]).await;
    }
    for change in [
        "UPDATE price_snapshot SET price_eur = 4 WHERE ticker = 'REF' AND date = '2025-09-01'"
            .to_owned(),
        format!(
            "INSERT INTO price_alias (member_id, ticker, target) VALUES ({alice}, 'GONE1', 'REF')"
        ),
    ] {
        sql(&app, &change).await;
    }
    for ticker in ["LISTED", "GONE1"] {
        trade(&app, cto, "2025-09-01", TransactionType::Buy, ticker).await;
    }
    trade(&app, cto, "2025-09-30", TransactionType::Sell, "GONE1").await;
    today_point(&app, cto).await;

    let answer = get_json(&client, &format!("/api/accounts/{cto}/history-gaps")).await;

    assert_eq!(
        gaps(&answer),
        vec![(
            "GONE1".to_owned(),
            "2025-09-01".to_owned(),
            "2025-09-29".to_owned()
        )]
    );
}

/// ACME, the only line, is priced every weekday. Regrouped on a Monday, then sold at prices that
/// contradict each other: the weekend before is no part of the three months left out.
#[tokio::test]
async fn a_weekend_beside_the_days_left_out_is_not_a_long_run_without_a_price() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = synced_account(&app, alice).await;
    weekday_prices(&app, "ACME", "2025-09-01", "2026-01-14", &[]).await;
    trade(&app, cto, "2025-09-01", TransactionType::Buy, "ACME").await;
    for (date, kind, quantity, price) in [
        ("2025-10-06", None, "12", None),
        ("2025-10-06", None, "6", None),
        ("2025-10-07", Some(TransactionType::Sell), "3", Some("4")),
        ("2026-01-06", Some(TransactionType::Sell), "3", Some("40")),
    ] {
        let mut tx = NewTransaction::new(cto, day(date), "ACME", d("0"));
        tx.is_manual = false;
        tx.kind = kind.is_none().then(|| "ECHANGE".to_owned());
        tx.tx_type = kind;
        tx.ticker = Some("ACME".to_owned());
        tx.quantity = Some(d(quantity));
        tx.price_per_unit = price.map(d);
        transactions::insert(&app.state.db, &tx, app.state.clock.now())
            .await
            .expect("movement");
    }
    today_point(&app, cto).await;

    let answer = get_json(&client, &format!("/api/accounts/{cto}/history-gaps")).await;

    assert_eq!(gaps(&answer), vec![]);
}

/// Its cash known, an emptied account holds no share: GONE1, never priced, left without a trade and
/// is taken off every day, as when the history is drawn. Naming it would offer a price to follow
/// that draws no more days.
#[tokio::test]
async fn an_emptied_account_with_known_cash_does_not_name_a_line_that_left_without_a_trade() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = synced_account(&app, alice).await;
    weekday_prices(&app, "LISTED", "2025-09-01", "2026-01-14", &[]).await;
    for ticker in ["LISTED", "GONE1"] {
        trade(&app, cto, "2025-09-01", TransactionType::Buy, ticker).await;
    }
    trade(&app, cto, "2025-10-01", TransactionType::Sell, "LISTED").await;
    today_point(&app, cto).await;
    let url = format!("/api/accounts/{cto}/history-gaps");

    // Without known cash, nothing says the positions were read in full: the line is named.
    let named = gaps(&get_json(&client, &url).await);
    assert_eq!(named.len(), 1, "{named:?}");

    sql(
        &app,
        &format!(
            "INSERT INTO account_cash_history (account_id, date, cash_eur) \
             VALUES ({cto}, '2025-09-01', 100)"
        ),
    )
    .await;
    picsou::ledger::reconstruct::reconstruct_accounts(&app.state, alice, &[cto])
        .await
        .expect("reconstruction");
    let drawn = history_dates(&client, cto).await;
    assert!(drawn.contains(&"2025-09-02".to_owned()), "{drawn:?}");
    assert_eq!(gaps(&get_json(&client, &url).await), vec![]);

    // The price it would have offered to follow draws nothing more.
    let answer = client
        .put(&format!("/api/accounts/{cto}/holdings/GONE1/price-alias"))
        .json(&json!({"target": "LISTED"}))
        .send()
        .await;
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(history_dates(&client, cto).await, drawn);
}
