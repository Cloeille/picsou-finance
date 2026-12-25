//! Rewriting history valued through a wrong ticker (#705): the #683 PEA's past snapshots are
//! recomputed from LU1829219390's daily prices, a second run changes nothing, and snapshots
//! entered by hand are left alone.

use picsou::market::runners::{ISIN_HISTORY_CUTOFF_KEY, SqlAppSettings, rewrite_isin_history};
use picsou::testing::TestApp;
use rust_decimal::Decimal;

const LU: &str = "LU1829219390";

fn d(value: &str) -> Decimal {
    value.parse().unwrap()
}

async fn sql(app: &TestApp, statement: &str) {
    app.state.db.execute_batch(statement).await.unwrap();
}

/// The #683 PEA: 80 units of LU1829219390 still carrying the grey-market ticker MULYF, 100 cash.
/// Days 10 and 11 were valued through MULYF (80 x 376.28 + 100 = 30 202.40), day 12 by the bank
/// (453.08), and day 13 holds a statement typed by hand at the wrong figure.
async fn pea_683(app: &TestApp) -> i64 {
    let pea: i64 = picsou::db::query_scalar(
        "INSERT INTO account (member_id, name, type, currency, current_balance, cash_balance, \
         is_manual, provider, color, created_at, updated_at) \
         SELECT member_id, 'PEA', 'PEA', 'EUR', 453.08, 100, false, 'BoursoBank', '#000000', now(), \
         now() FROM app_user WHERE username = 'admin' RETURNING id",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    sql(
        app,
        &format!(
            "INSERT INTO account_holding (account_id, ticker, isin, quantity, provider_value_eur, \
             created_at, updated_at) VALUES ({pea}, 'MULYF', '{LU}', 80, 353.08, now(), now());\
             INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
             ('MULYF', '2026-01-10', 376.28), ('MULYF', '2026-01-11', 376.28), \
             ('MULYF', '2026-01-12', 376.28), ('MULYF', '2026-01-13', 376.28), \
             ('{LU}', '2026-01-10', 4.40), ('{LU}', '2026-01-11', 4.42), \
             ('{LU}', '2026-01-12', 4.41), ('{LU}', '2026-01-13', 4.41);\
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source) VALUES \
             ({pea}, '2026-01-10', 30202.40, 404.65, 'DERIVED'), \
             ({pea}, '2026-01-11', 30202.40, 404.65, 'DERIVED'), \
             ({pea}, '2026-01-12', 453.08, 404.65, 'DERIVED'), \
             ({pea}, '2026-01-13', 30202.40, 404.65, 'MANUAL');"
        ),
    )
    .await;
    pea
}

async fn balances(app: &TestApp, account: i64) -> Vec<(String, Decimal)> {
    picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(account)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn the_683_pea_is_recomputed_from_its_isin_prices_once_and_manual_rows_are_kept() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );

    let expected = [
        // 80 x 4.40 + 100 and 80 x 4.42 + 100.
        ("2026-01-10".to_owned(), d("452.00")),
        ("2026-01-11".to_owned(), d("453.60")),
        // Valued by the bank already: smaller than the MULYF contribution, left alone.
        ("2026-01-12".to_owned(), d("453.08")),
        // Typed by hand: never rewritten.
        ("2026-01-13".to_owned(), d("30202.40")),
    ];
    let got: Vec<(String, Decimal)> = balances(&app, pea)
        .await
        .into_iter()
        .map(|(day, b)| (day, b.normalize()))
        .collect();
    let want: Vec<(String, Decimal)> = expected
        .iter()
        .map(|(day, b)| (day.clone(), b.normalize()))
        .collect();
    assert_eq!(got, want);

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    // The rule itself leaves corrected days alone, not only the done flag.
    sql(
        &app,
        "DELETE FROM app_setting WHERE setting_key LIKE 'isin_history.rewrite_done.%'",
    )
    .await;
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    let again: Vec<(String, Decimal)> = balances(&app, pea)
        .await
        .into_iter()
        .map(|(day, b)| (day, b.normalize()))
        .collect();
    assert_eq!(again, want);
}

/// The past days of a pushed account (#1264) are what its source stated, never a ticker's value.
#[tokio::test]
async fn the_past_of_a_pushed_account_is_never_rewritten() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(
        &app,
        &format!("UPDATE account SET external_account_id = 'ext_my-club_pea' WHERE id = {pea}"),
    )
    .await;
    let before = balances(&app, pea).await;
    let settings = SqlAppSettings(app.state.db.clone());
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(balances(&app, pea).await, before);
}

#[tokio::test]
async fn an_account_with_no_recorded_isin_history_is_retried_at_the_next_run() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(
        &app,
        &format!("DELETE FROM price_snapshot WHERE ticker = '{LU}'"),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    sql(
        &app,
        &format!("INSERT INTO price_snapshot (ticker, date, price_eur) VALUES ('{LU}', '2026-01-10', 4.40)"),
    )
    .await;

    // Day 11 falls back on day 10's close, as its snapshot did.
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    let days: Vec<Decimal> = balances(&app, pea)
        .await
        .into_iter()
        .map(|(_, b)| b.normalize())
        .collect();
    assert_eq!(days[..2], [d("452"), d("452")]);
}

#[tokio::test]
async fn a_ticker_price_that_agrees_with_the_isin_is_left_alone() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    // CW8-style line: the ticker names the right listing, within the factor of two. 810 is past
    // twice the invested amount, so only the contradiction check keeps the days as they are.
    sql(
        &app,
        &format!(
            "UPDATE price_snapshot SET price_eur = 4.50 WHERE ticker = 'MULYF';\
             UPDATE balance_snapshot SET balance = 810 WHERE account_id = {pea} AND source = 'DERIVED'"
        ),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
}

#[tokio::test]
async fn a_day_already_valued_by_isin_is_left_alone_when_the_ticker_was_far_below() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    // A penny listing: the ticker priced 0.01, so the right days hold the line at its ISIN price.
    sql(
        &app,
        &format!(
            "UPDATE price_snapshot SET price_eur = 0.01 WHERE ticker = 'MULYF';\
             UPDATE balance_snapshot SET balance = 452 WHERE account_id = {pea} AND source = 'DERIVED'"
        ),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert!(
        balances(&app, pea).await[..3]
            .iter()
            .all(|(_, b)| b.normalize() == d("452"))
    );
}

#[tokio::test]
async fn a_never_market_priced_account_is_left_alone() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(
        &app,
        &format!(
            "UPDATE account SET provider = '{}' WHERE id = {pea}",
            picsou::ledger::providers::NATIXIS
        ),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(balances(&app, pea).await[0].1.normalize(), d("30202.4"));
}

#[tokio::test]
async fn a_later_change_of_the_account_does_not_sway_the_rewrite() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    // 60 000 EUR of cash paid in since: today's account no longer looks like those days.
    sql(
        &app,
        &format!(
            "UPDATE account SET cash_balance = 60000, current_balance = 60352.8 WHERE id = {pea}"
        ),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    let days: Vec<Decimal> = balances(&app, pea)
        .await
        .into_iter()
        .map(|(_, b)| b.normalize())
        .collect();
    assert_eq!(days, vec![d("452"), d("453.6"), d("453.08"), d("30202.4")]);
}

/// A right day with an ordinary gain or loss is never moved, whichever way the ticker was off:
/// 80 x 4.40 + 100 = 452 against costs that put it at +20% and at -20%.
#[tokio::test]
async fn a_right_day_with_an_ordinary_gain_or_loss_is_left_alone() {
    for (ticker_price, invested) in [("12", "376.67"), ("0.5", "565")] {
        let app = TestApp::with_admin().await;
        let pea = pea_683(&app).await;
        sql(
            &app,
            &format!(
                "UPDATE price_snapshot SET price_eur = {ticker_price} WHERE ticker = 'MULYF';\
                 UPDATE balance_snapshot SET balance = 452, invested_amount = {invested} \
                 WHERE account_id = {pea} AND source = 'DERIVED'"
            ),
        )
        .await;
        let settings = SqlAppSettings(app.state.db.clone());

        assert_eq!(
            rewrite_isin_history(&app.state, &settings).await.unwrap(),
            0,
            "{ticker_price}"
        );
    }
}

async fn flags(app: &TestApp) -> i64 {
    picsou::db::query_scalar(
        "SELECT COUNT(*) FROM app_setting WHERE setting_key LIKE 'isin_history.rewrite_done.%'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// 2026-01-10 and 11 are a Saturday and a Sunday: with no price row on those days, the snapshot
/// was built from Friday's close, and so is its correction.
#[tokio::test]
async fn a_weekend_day_is_rewritten_from_the_last_close_before_it() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(
        &app,
        &format!(
            "DELETE FROM price_snapshot WHERE date IN ('2026-01-10', '2026-01-11');\
             INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
             ('MULYF', '2026-01-09', 376.28), ('{LU}', '2026-01-09', 4.39)"
        ),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    let days: Vec<Decimal> = balances(&app, pea)
        .await
        .into_iter()
        .map(|(_, b)| b.normalize())
        .collect();
    // 80 x 4.39 + 100 on both weekend days.
    assert_eq!(
        days,
        vec![d("451.2"), d("451.2"), d("453.08"), d("30202.4")]
    );
}

/// The hourly refresh wrote one recent ISIN point, but the backfill never ran: nothing can be
/// corrected yet, and the account must not be flagged done.
#[tokio::test]
async fn a_single_recent_isin_point_does_not_flag_the_account_done() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(
        &app,
        &format!("DELETE FROM price_snapshot WHERE ticker = '{LU}' AND date <> '2026-01-13'"),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(flags(&app).await, 0);

    sql(
        &app,
        &format!(
            "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
             ('{LU}', '2026-01-10', 4.40), ('{LU}', '2026-01-11', 4.42), ('{LU}', '2026-01-12', 4.41)"
        ),
    )
    .await;
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    assert_eq!(flags(&app).await, 1);
    assert_eq!(balances(&app, pea).await[0].1.normalize(), d("452"));
}

/// A line sold to zero, stored with its scale: not looked at, on SQLite (TEXT) as on PostgreSQL.
#[tokio::test]
async fn a_line_sold_to_zero_is_not_looked_at() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(
        &app,
        &format!("UPDATE account_holding SET quantity = '0.00000000' WHERE account_id = {pea}"),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(flags(&app).await, 0);
}

/// A second ISIN line whose history is not recorded yet: the day is not half-corrected, so the
/// retry corrects it whole once that history arrives.
#[tokio::test]
async fn a_day_with_a_line_still_unpriced_is_left_for_the_retry() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    // 10 units of IE00B4L5Y983 under the wrong ticker OLD (30 against 3). Correcting MULYF alone
    // would give 452 + 300 = 752, within twice the cost, and the retry could never finish the day.
    sql(
        &app,
        &format!(
            "INSERT INTO account_holding (account_id, ticker, isin, quantity, created_at, updated_at) \
             VALUES ({pea}, 'OLD', 'IE00B4L5Y983', 10, now(), now());\
             INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
             ('OLD', '2026-01-10', 30), ('OLD', '2026-01-11', 30), ('OLD', '2026-01-12', 30);\
             UPDATE balance_snapshot SET balance = balance + 300 WHERE account_id = {pea} \
             AND source = 'DERIVED' AND date <> '2026-01-12'"
        ),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(balances(&app, pea).await[0].1.normalize(), d("30502.4"));

    sql(
        &app,
        "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
         ('IE00B4L5Y983', '2026-01-10', 3), ('IE00B4L5Y983', '2026-01-11', 3), \
         ('IE00B4L5Y983', '2026-01-12', 3)",
    )
    .await;
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    let days: Vec<Decimal> = balances(&app, pea)
        .await
        .into_iter()
        .map(|(_, b)| b.normalize())
        .collect();
    // 80 x 4.40 + 10 x 3 + 100 and 80 x 4.42 + 10 x 3 + 100.
    assert_eq!(days[..2], [d("482"), d("483.6")]);
}

async fn cutoff(app: &TestApp) -> Option<String> {
    picsou::db::query_scalar("SELECT value FROM app_setting WHERE setting_key = $1")
        .bind(ISIN_HISTORY_CUTOFF_KEY)
        .fetch_optional(&app.state.db)
        .await
        .unwrap()
}

/// The first run fixes the cutoff at its own day. A later day, valued by ISIN since #701, is never
/// examined, even above twice its cost and with the account's flag cleared.
#[tokio::test]
async fn a_snapshot_after_the_cutoff_is_left_alone() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    assert_eq!(cutoff(&app).await.as_deref(), Some("2026-01-15"));

    app.clock.set("2026-01-20T10:00:00Z".parse().unwrap());
    sql(
        &app,
        &format!(
            "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
             ('MULYF', '2026-01-16', 376.28), ('{LU}', '2026-01-16', 4.40);\
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source) \
             VALUES ({pea}, '2026-01-16', 30202.40, 404.65, 'DERIVED');\
             DELETE FROM app_setting WHERE setting_key LIKE 'isin_history.rewrite_done.%'"
        ),
    )
    .await;

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(cutoff(&app).await.as_deref(), Some("2026-01-15"));
    let last = balances(&app, pea).await.pop().unwrap();
    assert_eq!(last, ("2026-01-16".to_owned(), d("30202.40")));
}

/// MULYF's history failed to backfill at the first boot (a Yahoo 429): nothing can be corrected,
/// and the account must not be flagged done, so the retry corrects it once the history arrives.
#[tokio::test]
async fn a_ticker_history_arriving_after_the_isin_history_is_still_corrected() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(&app, "DELETE FROM price_snapshot WHERE ticker = 'MULYF'").await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(flags(&app).await, 0);

    sql(
        &app,
        "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
         ('MULYF', '2026-01-10', 376.28), ('MULYF', '2026-01-11', 376.28), \
         ('MULYF', '2026-01-12', 376.28), ('MULYF', '2026-01-13', 376.28)",
    )
    .await;
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    assert_eq!(flags(&app).await, 1);
    assert_eq!(balances(&app, pea).await[0].1.normalize(), d("452"));
}

/// The coverage window is the one the backfill had when the cutoff was fixed. A year later the
/// same days must still be checked, not left out of a window that moved with the clock: the
/// account stays unflagged and is corrected once the history arrives.
#[tokio::test]
async fn an_account_left_incomplete_is_still_retried_a_year_after_the_cutoff() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(&app, "DELETE FROM price_snapshot WHERE ticker = 'MULYF'").await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(cutoff(&app).await.as_deref(), Some("2026-01-15"));

    app.clock.set("2027-02-01T10:00:00Z".parse().unwrap());
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(flags(&app).await, 0);

    sql(
        &app,
        "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
         ('MULYF', '2026-01-10', 376.28), ('MULYF', '2026-01-11', 376.28), \
         ('MULYF', '2026-01-12', 376.28), ('MULYF', '2026-01-13', 376.28)",
    )
    .await;
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    assert_eq!(flags(&app).await, 1);
    assert_eq!(balances(&app, pea).await[0].1.normalize(), d("452"));
}

/// A second wrong line whose ticker history failed to backfill (a Yahoo 429): its days are not
/// half-corrected through MULYF alone, which would bring them within twice the cost for good, and
/// the retry corrects them whole once that history arrives.
#[tokio::test]
async fn a_day_whose_second_ticker_history_is_missing_is_left_whole_for_the_retry() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    // 10 units of IE00B4L5Y983 under the wrong ticker OLD (30 against 3). Correcting MULYF alone
    // would give 452 + 300 = 752, within twice the cost.
    sql(
        &app,
        &format!(
            "INSERT INTO account_holding (account_id, ticker, isin, quantity, created_at, updated_at) \
             VALUES ({pea}, 'OLD', 'IE00B4L5Y983', 10, now(), now());\
             INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
             ('IE00B4L5Y983', '2026-01-10', 3), ('IE00B4L5Y983', '2026-01-11', 3), \
             ('IE00B4L5Y983', '2026-01-12', 3);\
             UPDATE balance_snapshot SET balance = balance + 300 WHERE account_id = {pea} \
             AND source = 'DERIVED' AND date <> '2026-01-12'"
        ),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(flags(&app).await, 0);
    assert_eq!(balances(&app, pea).await[0].1.normalize(), d("30502.4"));

    sql(
        &app,
        "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
         ('OLD', '2026-01-10', 30), ('OLD', '2026-01-11', 30), ('OLD', '2026-01-12', 30)",
    )
    .await;
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    let days: Vec<Decimal> = balances(&app, pea)
        .await
        .into_iter()
        .map(|(_, b)| b.normalize())
        .collect();
    // 80 x 4.40 + 10 x 3 + 100 and 80 x 4.42 + 10 x 3 + 100.
    assert_eq!(days[..2], [d("482"), d("483.6")]);
}

/// An instance that priced by ISIN since 1.3.1 (#701): the migration that shipped with it was
/// applied on 2026-01-11, before this version first started on 2026-01-15. The cutoff is that day,
/// so day 11, valued by ISIN since, is left alone even above twice its cost; day 10 is corrected.
#[tokio::test]
async fn days_since_this_instance_started_pricing_by_isin_are_left_alone() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    let history = if app.state.db.is_sqlite() {
        "UPDATE picsou_sqlite_migrations SET applied_at = '2026-01-11T09:00:00.000000Z' \
         WHERE version = '3'"
    } else {
        "UPDATE flyway_schema_history SET installed_on = \
         TIMESTAMPTZ '2026-01-11 09:00:00+00' AT TIME ZONE current_setting('TimeZone') \
         WHERE version = '156'"
    };
    let done = picsou::db::query(history)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(done.rows_affected(), 1);
    // TestApp's own startup ran this version already: forget the cutoff it fixed, as if this were
    // the first start after 1.3.1.
    picsou::db::query("DELETE FROM app_setting WHERE setting_key = $1")
        .bind(ISIN_HISTORY_CUTOFF_KEY)
        .execute(&app.state.db)
        .await
        .unwrap();
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        1
    );
    assert_eq!(cutoff(&app).await.as_deref(), Some("2026-01-11"));
    let got: Vec<(String, Decimal)> = balances(&app, pea)
        .await
        .into_iter()
        .map(|(day, b)| (day, b.normalize()))
        .collect();
    assert_eq!(
        got,
        [
            ("2026-01-10".to_owned(), d("452")),
            ("2026-01-11".to_owned(), d("30202.4")),
            ("2026-01-12".to_owned(), d("453.08")),
            ("2026-01-13".to_owned(), d("30202.4")),
        ]
    );
}

/// A line with an ISIN but a blank ticker has no ticker history to compare: it is not looked at,
/// so it neither blocks the correction of the other lines nor keeps the account open forever.
#[tokio::test]
async fn a_line_with_a_blank_ticker_is_not_looked_at() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(
        &app,
        &format!(
            "INSERT INTO account_holding (account_id, ticker, isin, quantity, created_at, updated_at) \
             VALUES ({pea}, '  ', 'FR0010135103', 1, now(), now())"
        ),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    assert_eq!(flags(&app).await, 1);
}

/// The cutoff is fixed at the first boot even when no account holds an ISIN line yet: an account
/// that gets one later is not examined on days valued by ISIN since.
#[tokio::test]
async fn the_cutoff_is_fixed_before_any_isin_line_exists() {
    let app = TestApp::with_admin().await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        0
    );
    assert_eq!(cutoff(&app).await.as_deref(), Some("2026-01-15"));

    app.clock.set("2026-03-01T10:00:00Z".parse().unwrap());
    let pea = pea_683(&app).await;
    sql(
        &app,
        &format!(
            "INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
             ('MULYF', '2026-02-20', 376.28), ('{LU}', '2026-02-20', 4.40);\
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source) \
             VALUES ({pea}, '2026-02-20', 30202.40, 404.65, 'DERIVED')"
        ),
    )
    .await;
    // The two January days before the cutoff are corrected, the February one is not.
    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    let last = balances(&app, pea).await.pop().unwrap();
    assert_eq!(last, ("2026-02-20".to_owned(), d("30202.40")));
}

/// Today's snapshot is never examined, even under a cutoff later than today, so only the guard
/// on today keeps it.
#[tokio::test]
async fn todays_derived_snapshot_is_left_alone() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    sql(
        &app,
        &format!(
            "INSERT INTO app_setting (setting_key, value) VALUES ('{ISIN_HISTORY_CUTOFF_KEY}', '2026-02-01') \
             ON CONFLICT (setting_key) DO UPDATE SET value = EXCLUDED.value;\
             INSERT INTO price_snapshot (ticker, date, price_eur) VALUES \
             ('MULYF', '2026-01-15', 376.28), ('{LU}', '2026-01-15', 4.40);\
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source) \
             VALUES ({pea}, '2026-01-15', 30202.40, 404.65, 'DERIVED')"
        ),
    )
    .await;
    let settings = SqlAppSettings(app.state.db.clone());

    assert_eq!(
        rewrite_isin_history(&app.state, &settings).await.unwrap(),
        2
    );
    let last = balances(&app, pea).await.pop().unwrap();
    assert_eq!(last, ("2026-01-15".to_owned(), d("30202.40")));
}

/// The rewrite's write: a row marked MANUAL after it was read (by another instance) is left alone.
#[tokio::test]
async fn a_snapshot_turned_manual_after_the_read_is_not_written() {
    let app = TestApp::with_admin().await;
    let pea = pea_683(&app).await;
    let id: i64 = picsou::db::query_scalar(
        "SELECT id FROM balance_snapshot WHERE account_id = $1 AND date = '2026-01-10'",
    )
    .bind(pea)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    sql(
        &app,
        &format!("UPDATE balance_snapshot SET source = 'MANUAL' WHERE id = {id}"),
    )
    .await;

    let written = picsou::ledger::snapshots::update_derived_balance(&app.state.db, id, d("452"))
        .await
        .unwrap();
    assert!(!written);
    assert_eq!(balances(&app, pea).await[0].1.normalize(), d("30202.4"));

    sql(
        &app,
        &format!("UPDATE balance_snapshot SET source = 'DERIVED' WHERE id = {id}"),
    )
    .await;
    assert!(
        picsou::ledger::snapshots::update_derived_balance(&app.state.db, id, d("452"))
            .await
            .unwrap()
    );
    assert_eq!(balances(&app, pea).await[0].1.normalize(), d("452"));
}
