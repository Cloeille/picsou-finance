//! The one-time correction of the days a version before #1651 drew at prices the source restated
//! since: `reconstruct::correct_drawn_history`, run by the startup maintenance.

use chrono::NaiveDate;
use picsou::db::AsDbHandle;
use picsou::jobs::startup::run_background_maintenance;
use picsou::ledger::cash_history;
use picsou::ledger::model::{Account, HoldingDraft, SnapshotSource, TransactionType};
use picsou::ledger::reconstruct::correct_drawn_history;
use picsou::ledger::snapshots::{self, NewSnapshot};
use picsou::testing::TestApp;
use rust_decimal::Decimal;

use super::manual_ledger::d;
use super::price_basis::{drawn, kept_line, pea, stored};
use super::reconstruct::{app, cash, days_ago, hold_today, movement, now, trade};

use TransactionType::{Buy, Sell};

/// A past day of the account, as a reconstruction run today stores it.
async fn day(app: &TestApp, pea: &Account, date: NaiveDate, figures: (&str, &str)) {
    let row = NewSnapshot::derived(pea.id, date, d(figures.0), d(figures.1));
    snapshots::insert(&app.state.db, &row, now()).await.unwrap();
}

/// The stored prices since the first trades, `FIRST` days ago: KEPT was bought at its 80, ACME at
/// 2.00 before the source restated it to 50.
async fn restated_prices(app: &TestApp) {
    stored(app, "KEPT", FIRST, &["80"; FIRST as usize]).await;
    stored(app, "ACME", FIRST, &["50"; FIRST as usize]).await;
}

const FIRST: u64 = 7;

/// A PEA that still holds 10 KEPT, 800 every day, and held 100 ACME, bought and sold at 2.00, up
/// to three days ago. Drawn before #1651, a day of ACME was worth 5,800 for 1,000 invested,
/// instead of 1,000.
async fn sold_since(app: &TestApp, member: i64) -> Account {
    let pea = pea(app, member, "800").await;
    trade(app, pea.id, days_ago(FIRST), Buy, "KEPT", "10", "80").await;
    hold_today(app, pea.id, "KEPT", "10").await;
    trade(app, pea.id, days_ago(FIRST), Buy, "ACME", "100", "2").await;
    trade(app, pea.id, days_ago(2), Sell, "ACME", "100", "2").await;
    pea
}

/// A line held today that no source has a price for: it counts at what the bank says of it.
async fn never_priced(app: &TestApp, pea: &Account, value: &str) {
    let line = HoldingDraft {
        ticker: "UNQUOTED".to_owned(),
        quantity: d("1"),
        provider_value_eur: Some(d(value)),
        ..Default::default()
    };
    picsou::ledger::holdings::insert(&app.state.db, pea.id, &line, now())
        .await
        .unwrap();
}

fn figures(day: u64, balance: &str, invested: &str) -> (u64, Decimal, Decimal) {
    (day, d(balance), d(invested))
}

async fn kept_traded_in(app: &TestApp, pea: &Account, currency: &str) {
    picsou::db::query(
        "UPDATE \"transaction\" SET native_currency = $1 WHERE account_id = $2 AND ticker = 'KEPT'",
    )
    .bind(currency)
    .bind(pea.id)
    .execute(&app.state.db)
    .await
    .unwrap();
}

async fn correct(app: &TestApp) -> usize {
    correct_drawn_history(&app.state).await.unwrap()
}

#[tokio::test]
async fn the_startup_corrects_once_the_days_drawn_at_restated_prices() {
    let (app, member) = app().await;
    restated_prices(&app).await;
    let pea = sold_since(&app, member).await;
    // Nothing held today, so that the price backfill of the startup asks no provider.
    picsou::db::query("DELETE FROM account_holding")
        .execute(&app.state.db)
        .await
        .unwrap();
    day(&app, &pea, days_ago(7), ("5800", "1000")).await;
    day(&app, &pea, days_ago(6), ("5800", "1000")).await;
    let mut typed = NewSnapshot::derived(pea.id, days_ago(5), d("5800"), d("1000"));
    typed.source = SnapshotSource::Manual;
    snapshots::insert(&app.state.db, &typed, now())
        .await
        .unwrap();
    day(&app, &pea, days_ago(4), ("5800", "1000")).await;
    // The point a sync wrote on its own day is the bank's figure.
    picsou::db::query("UPDATE balance_snapshot SET created_at = $2 WHERE date = $1")
        .bind(days_ago(4))
        .bind(now() - chrono::Duration::days(4))
        .execute(&app.state.db)
        .await
        .unwrap();
    day(&app, &pea, days_ago(2), ("800", "800")).await;

    run_background_maintenance(&app.state).await;

    // The days without a row (3 and 1 days ago) are for the next sync to fill.
    assert_eq!(
        drawn(&app, &pea).await,
        vec![
            figures(7, "1000", "1000"),
            figures(6, "1000", "1000"),
            figures(5, "5800", "1000"),
            figures(4, "5800", "1000"),
            figures(2, "800", "800"),
            figures(0, "800", "800"),
        ]
    );

    // Once: a day that looks the same later is not looked at again.
    picsou::db::query("UPDATE balance_snapshot SET balance = 5800 WHERE date = $1")
        .bind(days_ago(7))
        .execute(&app.state.db)
        .await
        .unwrap();
    run_background_maintenance(&app.state).await;
    assert_eq!(drawn(&app, &pea).await[0], figures(7, "5800", "1000"));
}

#[tokio::test]
async fn a_day_that_is_not_the_figure_of_then_is_left_alone() {
    let (app, member) = app().await;
    restated_prices(&app).await;
    let pea = sold_since(&app, member).await;
    // Drawn since at the prices paid; a total of another import, close to the figure of then; a
    // day the account was worth something else.
    day(&app, &pea, days_ago(7), ("1000", "1000")).await;
    day(&app, &pea, days_ago(6), ("5790", "5790")).await;
    day(&app, &pea, days_ago(5), ("5700", "1000")).await;
    let before = drawn(&app, &pea).await;

    assert_eq!(correct(&app).await, 0);
    assert_eq!(drawn(&app, &pea).await, before);

    // Nor is an account whose past is what its source states.
    let (_, bob) = app.create_member("bob", "pw-bob-12345").await;
    let pushed = sold_since(&app, bob).await;
    picsou::db::query("UPDATE account SET external_account_id = 'ext_1' WHERE id = $1")
        .bind(pushed.id)
        .execute(&app.state.db)
        .await
        .unwrap();
    day(&app, &pushed, days_ago(7), ("5800", "1000")).await;
    picsou::db::query("DELETE FROM app_setting WHERE setting_key LIKE 'history.%'")
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(correct(&app).await, 0);
}

#[tokio::test]
async fn a_line_without_a_price_keeps_the_figure_of_the_day_it_was_drawn() {
    // UNQUOTED has never had a price: it counts at what the bank says of it, 300 today. It was
    // 260 when a day was drawn, and did not count in the versions before that.
    let (app, member) = app().await;
    restated_prices(&app).await;
    let pea = sold_since(&app, member).await;
    never_priced(&app, &pea, "300").await;
    day(&app, &pea, days_ago(7), ("6060", "1260")).await;
    day(&app, &pea, days_ago(6), ("5800", "1000")).await;
    // Further from the figure of then than that line explains.
    day(&app, &pea, days_ago(5), ("6500", "1000")).await;
    // Close to it, but the total of another import.
    day(&app, &pea, days_ago(4), ("6060", "6060")).await;

    assert_eq!(correct(&app).await, 2);

    assert_eq!(
        drawn(&app, &pea).await[..4],
        [
            figures(7, "1260", "1260"),
            figures(6, "1000", "1000"),
            figures(5, "6500", "1000"),
            figures(4, "6060", "6060"),
        ]
    );
}

#[tokio::test]
async fn a_day_already_right_is_not_moved_beside_a_large_line_without_a_price() {
    // 6,000 of UNQUOTED is more than ACME was drawn wrong by, so the figure of now is within that
    // line's value of the figure of then.
    let (app, member) = app().await;
    restated_prices(&app).await;
    let pea = sold_since(&app, member).await;
    never_priced(&app, &pea, "6000").await;
    day(&app, &pea, days_ago(7), ("7000", "1000")).await;
    day(&app, &pea, days_ago(6), ("11800", "1000")).await;

    assert_eq!(correct(&app).await, 1);

    assert_eq!(
        drawn(&app, &pea).await[..2],
        [figures(7, "7000", "1000"), figures(6, "7000", "1000")]
    );
}

#[tokio::test]
async fn the_cash_a_day_counts_stays_in_it() {
    let (app, member) = app().await;
    restated_prices(&app).await;
    let pea = sold_since(&app, member).await;
    let mut tx = app.state.db.begin().await.unwrap();
    cash_history::store(
        &mut tx.as_handle(),
        pea.id,
        &cash(&[(7, "100"), (2, "300")]),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    for ago in [4, 3] {
        day(&app, &pea, days_ago(ago), ("5900", "1100")).await;
    }
    day(&app, &pea, days_ago(2), ("1100", "1100")).await;

    assert_eq!(correct(&app).await, 2);

    assert_eq!(
        drawn(&app, &pea).await[..3],
        [4, 3, 2].map(|ago| figures(ago, "1100", "1100"))
    );
}

#[tokio::test]
async fn the_days_of_a_split_under_the_same_ticker_get_their_shares_and_cost_back() {
    // ACME traded at 0.05 before a 1-for-1,000 reverse split; the source shows 50 on every day.
    // 40 shares were bought and sold, then 20,000 bought and regrouped into 20, sold since. The
    // split was not read: 19,980 shares too many were taken off every day, the first holding
    // included, and what they were paid with them.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 9).await;
    stored(&app, "ACME", 9, &["50"; 9]).await;
    trade(&app, pea.id, days_ago(9), Buy, "ACME", "40", "0.05").await;
    trade(&app, pea.id, days_ago(8), Sell, "ACME", "40", "0.05").await;
    trade(&app, pea.id, days_ago(7), Buy, "ACME", "20000", "0.05").await;
    movement(&app, pea.id, days_ago(5), None, "ACME", "20000").await;
    movement(&app, pea.id, days_ago(5), None, "ACME", "20").await;
    trade(&app, pea.id, days_ago(3), Sell, "ACME", "20", "50").await;
    day(&app, &pea, days_ago(9), ("800", "800")).await;
    for ago in [7, 6, 5, 4] {
        // 20 shares at 50, for the 1.00 that 20 of the 20,000 were paid.
        day(&app, &pea, days_ago(ago), ("1800", "801")).await;
    }

    assert_eq!(correct(&app).await, 5);

    let mut expected = vec![figures(9, "802", "802")];
    expected.extend([7, 6, 5, 4].map(|ago| figures(ago, "1800", "1800")));
    assert_eq!(drawn(&app, &pea).await[..5], expected);
}

#[tokio::test]
async fn contradicting_orders_keep_the_days_drawn() {
    // Bought at 100 before a split the ledger never shows, sold at 11 after it: no basis values
    // these days.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 5).await;
    stored(&app, "ACME", 5, &["10", "10", "10.5", "11", "11"]).await;
    trade(&app, pea.id, days_ago(5), Buy, "ACME", "10", "100").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "100", "11").await;
    day(&app, &pea, days_ago(4), ("900", "1800")).await;

    assert_eq!(correct(&app).await, 0);
    assert_eq!(drawn(&app, &pea).await[0], figures(4, "900", "1800"));
}

#[tokio::test]
async fn an_account_that_cannot_be_read_waits_for_the_next_start_and_stops_no_other() {
    let (app, alice) = app().await;
    let (_, bob) = app.create_member("bob", "pw-bob-12345").await;
    restated_prices(&app).await;
    let unread = sold_since(&app, alice).await;
    let read = sold_since(&app, bob).await;
    for pea in [&unread, &read] {
        day(&app, pea, days_ago(4), ("5800", "1000")).await;
    }
    // Orders in a currency no rate is known for: their cost cannot be read.
    kept_traded_in(&app, &unread, "USD").await;

    assert_eq!(correct(&app).await, 1);
    assert_eq!(drawn(&app, &unread).await[0], figures(4, "5800", "1000"));
    assert_eq!(drawn(&app, &read).await[0], figures(4, "1000", "1000"));

    kept_traded_in(&app, &unread, "EUR").await;
    assert_eq!(
        correct(&app).await,
        1,
        "a corrected day is not corrected twice"
    );
    for pea in [&unread, &read] {
        assert_eq!(drawn(&app, pea).await[0], figures(4, "1000", "1000"));
    }
    assert_eq!(correct(&app).await, 0);
}
