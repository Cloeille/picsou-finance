//! A closed holding is valued on the basis of the prices it was traded at (#1515): the price
//! source restates its past prices for later splits and rights issues, a ledger does not.

use picsou::db::AsDbHandle;
use picsou::ledger::model::{Account, AccountType, TransactionType};
use picsou::ledger::reconstruct::{self, reconstruct};
use picsou::testing::TestApp;
use rust_decimal::Decimal;

use super::manual_ledger::{FakePrices, d};
use super::reconstruct::{
    anchor, app, cash, days_ago, follow, hold_today, insert_account, movement, now, price,
    reconstructed_row, snapshots_of, sync_with_cash, synced_account, today, trade,
};

use TransactionType::{Buy, Sell};

/// A synced PEA worth `balance` today.
pub(super) async fn pea(app: &TestApp, member: i64, balance: &str) -> Account {
    let account = synced_account(member, "PEA", AccountType::Pea, "EUR");
    let pea = insert_account(app, &account).await;
    anchor(app, pea.id, today(), balance).await;
    pea
}

/// The stored prices of `ticker`, one per day: the first `first` days ago, the last yesterday.
pub(super) async fn stored(app: &TestApp, ticker: &str, first: u64, prices: &[&str]) {
    assert_eq!(prices.len() as u64, first);
    for (day, eur) in (1..=first).rev().zip(prices) {
        price(app, ticker, days_ago(day), eur).await;
    }
}

/// 10 KEPT bought at 80 `first` days ago, still held and worth 80 every day: the 800 of the
/// account today.
pub(super) async fn kept_line(app: &TestApp, pea: &Account, first: u64) {
    stored(app, "KEPT", first, &vec!["80"; first as usize]).await;
    trade(app, pea.id, days_ago(first), Buy, "KEPT", "10", "80").await;
    hold_today(app, pea.id, "KEPT", "10").await;
}

/// The history the reconstruction draws, as (days ago, balance, invested).
async fn history(app: &TestApp, pea: &Account, balance: &str) -> Vec<(u64, Decimal, Decimal)> {
    let prices = FakePrices::with(&[]);
    let mut tx = app.state.db.begin().await.unwrap();
    reconstruct(
        &mut tx.as_handle(),
        pea,
        &prices,
        d(balance),
        today(),
        now(),
        app.state.clock.zone(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    drawn(app, pea).await
}

pub(super) async fn drawn(app: &TestApp, pea: &Account) -> Vec<(u64, Decimal, Decimal)> {
    let ago = |date: &str| (0..30).find(|n| days_ago(*n).to_string() == date).unwrap();
    snapshots_of(app, pea.id)
        .await
        .into_iter()
        .map(|(date, balance, invested)| (ago(&date), balance, invested))
        .collect()
}

#[tokio::test]
async fn a_line_sold_before_a_rights_issue_the_source_never_lists_keeps_what_it_was_worth() {
    // ACME traded around 2.00, then was sold. Since then a reverse split and a rights issue
    // multiplied its past prices by 25 at the source, which lists the first one only. The prices
    // paid are the proof: 50 against 2.00, 55 against 2.20, 52.50 against 2.00 on a rough day.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 6).await;
    stored(&app, "ACME", 6, &["50", "51", "55", "54", "52.5", "52"]).await;
    trade(&app, pea.id, days_ago(6), Buy, "ACME", "100", "2").await;
    trade(&app, pea.id, days_ago(4), Buy, "ACME", "100", "2.2").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "200", "2").await;

    // 100 shares at 2.00 then 2.04, 200 at 2.20 then 2.16: never 100 shares at 50.
    assert_eq!(
        history(&app, &pea, "800").await,
        vec![
            (6, d("1000"), d("1000")),
            (5, d("1004"), d("1000")),
            (4, d("1240"), d("1220")),
            (3, d("1232"), d("1220")),
            (2, d("800"), d("800")),
            (1, d("800"), d("800")),
            (0, d("800"), d("800")),
        ]
    );
}

#[tokio::test]
async fn a_line_traded_at_its_stored_prices_is_valued_at_them() {
    // Bought at 100 on a day that closed at 104, sold at 110 on a day that closed at 108: the
    // stored prices are those of the trades, and stay as they are.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 4).await;
    stored(&app, "ACME", 4, &["104", "106", "108", "109"]).await;
    trade(&app, pea.id, days_ago(4), Buy, "ACME", "10", "100").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "10", "110").await;

    assert_eq!(
        history(&app, &pea, "800").await,
        vec![
            (4, d("1840"), d("1800")),
            (3, d("1860"), d("1800")),
            (2, d("800"), d("800")),
            (1, d("800"), d("800")),
            (0, d("800"), d("800")),
        ]
    );
}

#[tokio::test]
async fn orders_that_contradict_each_other_leave_their_days_out_and_what_was_drawn_stays() {
    // Bought 10 at 100 before a 10-for-1 split the ledger never shows, sold 100 at 11 after it.
    // The source shows 10 on the day of the purchase: one order says a tenth, the other the same
    // price. No single basis values these days.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 5).await;
    stored(&app, "ACME", 5, &["10", "10", "10.5", "11", "11"]).await;
    trade(&app, pea.id, days_ago(5), Buy, "ACME", "10", "100").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "100", "11").await;
    // An earlier reconstruction drew one of these days.
    reconstructed_row(&app, pea.id, days_ago(4), "1800").await;

    let left_out = vec![
        (4, d("1800"), d("1800")),
        (2, d("800"), d("800")),
        (1, d("800"), d("800")),
        (0, d("800"), d("800")),
    ];
    assert_eq!(history(&app, &pea, "800").await, left_out);

    // A rebuild removes the days the replay no longer draws, but not these: nothing says the
    // figure they hold is worse than none.
    reconstruct::rebuild_securities_history(&app.state, member, "ACME")
        .await
        .unwrap();
    assert_eq!(drawn(&app, &pea).await, left_out);
}

#[tokio::test]
async fn a_fraction_of_a_share_left_keeps_the_holding_open_and_its_prices_as_they_are() {
    // What is still held is valued at today's prices, whatever was paid: 0.0002 share is held.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800.02").await;
    kept_line(&app, &pea, 4).await;
    hold_today(&app, pea.id, "ACME", "0.0002").await;
    stored(&app, "ACME", 4, &["100", "100", "100", "100"]).await;
    trade(&app, pea.id, days_ago(4), Buy, "ACME", "3", "4").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "2.9998", "4").await;

    assert_eq!(
        history(&app, &pea, "800.02").await,
        vec![
            (4, d("1100"), d("812")),
            (3, d("1100"), d("812")),
            (2, d("800.02"), d("800.0008")),
            (1, d("800.02"), d("800.0008")),
            (0, d("800.02"), d("800.02")),
        ]
    );
}

#[tokio::test]
async fn a_holding_a_conversion_ends_is_valued_on_the_basis_of_its_only_order() {
    // 250 OLD bought at 4.00, exchanged for 10 NEW. The source restated OLD since: 100 on the
    // day it was bought at 4.00. One order, but no session moves a price 25 times.
    let (app, member) = app().await;
    let pea = pea(&app, member, "1000").await;
    stored(&app, "OLD", 4, &["100", "100", "100", "100"]).await;
    stored(&app, "NEW", 4, &["100", "100", "100", "100"]).await;
    trade(&app, pea.id, days_ago(4), Buy, "OLD", "250", "4").await;
    movement(&app, pea.id, days_ago(2), None, "OLD", "250").await;
    movement(&app, pea.id, days_ago(2), None, "NEW", "10").await;

    assert_eq!(
        history(&app, &pea, "1000").await,
        vec![
            (4, d("1000"), d("1000")),
            (3, d("1000"), d("1000")),
            // The new line is held: at its stored prices.
            (2, d("1000"), d("1000")),
            (1, d("1000"), d("1000")),
            (0, d("1000"), d("1000")),
        ]
    );
}

#[tokio::test]
async fn a_split_under_the_same_ticker_is_replayed_and_ends_the_holding_of_before() {
    // 20 shares bought around 100, a 4-for-1 split reported as two movements under the same
    // ticker, then 80 sold at 27. The source divided the prices of before by 4. Taken as one
    // holding, its orders would contradict each other and every day would be left out.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 5).await;
    stored(&app, "ACME", 5, &["25", "26", "26", "27", "27"]).await;
    trade(&app, pea.id, days_ago(5), Buy, "ACME", "10", "100").await;
    trade(&app, pea.id, days_ago(4), Buy, "ACME", "10", "104").await;
    movement(&app, pea.id, days_ago(3), None, "ACME", "20").await;
    movement(&app, pea.id, days_ago(3), None, "ACME", "80").await;
    trade(&app, pea.id, days_ago(1), Sell, "ACME", "80", "27").await;

    assert_eq!(
        history(&app, &pea, "800").await,
        vec![
            // Before the split: 10 shares at 100, then 20 at 104.
            (5, d("1800"), d("1800")),
            (4, d("2880"), d("2840")),
            // From the split on: 80 shares at the stored prices, for what the 20 were paid.
            (3, d("2880"), d("2840")),
            (2, d("2960"), d("2840")),
            (1, d("800"), d("800")),
            (0, d("800"), d("800")),
        ]
    );
}

#[tokio::test]
async fn a_reverse_split_under_the_same_ticker_no_longer_empties_the_holdings_of_before() {
    // ACME traded at 0.05 before a 1-for-1,000 reverse split; the source shows 50 on every day.
    // 40 shares were bought and sold, then 20,000 bought and regrouped into 20, sold since. The
    // account reports its holdings, ACME no longer among them: the replay used to keep 19,980
    // shares too many, and the anchor took them off every day, the first holding included.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 12).await;
    stored(&app, "ACME", 12, &["50"; 12]).await;
    trade(&app, pea.id, days_ago(12), Buy, "ACME", "40", "0.05").await;
    trade(&app, pea.id, days_ago(11), Sell, "ACME", "40", "0.05").await;
    trade(&app, pea.id, days_ago(9), Buy, "ACME", "20000", "0.05").await;
    movement(&app, pea.id, days_ago(6), None, "ACME", "20000").await;
    movement(&app, pea.id, days_ago(6), None, "ACME", "20").await;
    trade(&app, pea.id, days_ago(3), Sell, "ACME", "20", "50").await;

    let history = history(&app, &pea, "800").await;
    let on = |day: u64| history.iter().find(|(ago, _, _)| *ago == day).copied();
    // 40 shares at 0.05.
    assert_eq!(on(12), Some((12, d("802"), d("802"))));
    assert_eq!(on(10), Some((10, d("800"), d("800"))));
    // 20,000 shares at 0.05, then 20 at 50: the same 1,000, paid 1,000.
    for day in 4..=9 {
        assert_eq!(on(day), Some((day, d("1800"), d("1800"))), "{day} days ago");
    }
    assert_eq!(on(3), Some((3, d("800"), d("800"))));
    assert_eq!(history.len(), 13);
}

#[tokio::test]
async fn shares_no_order_prices_are_valued_by_the_ratio_of_the_split_that_regroups_them() {
    // 10 OLD bought at 100 are exchanged for 20,000 ACME, at no price, later regrouped into 20
    // and sold at 50. No order says what ACME traded at before the reverse split: the split
    // itself says the source multiplied its prices by 1,000.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 8).await;
    stored(&app, "OLD", 8, &["100"; 8]).await;
    stored(&app, "ACME", 8, &["50"; 8]).await;
    trade(&app, pea.id, days_ago(8), Buy, "OLD", "10", "100").await;
    movement(&app, pea.id, days_ago(6), None, "OLD", "10").await;
    movement(&app, pea.id, days_ago(6), None, "ACME", "20000").await;
    movement(&app, pea.id, days_ago(4), None, "ACME", "20000").await;
    movement(&app, pea.id, days_ago(4), None, "ACME", "20").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "20", "50").await;

    let balances: Vec<(u64, Decimal)> = history(&app, &pea, "800")
        .await
        .into_iter()
        .map(|(day, balance, _)| (day, balance))
        .collect();
    // 1,000 of OLD, then of ACME on both sides of its split, beside the 800 kept: never the
    // 1,000,000 that 20,000 shares at 50 would make.
    assert_eq!(
        balances,
        vec![
            (8, d("1800")),
            (7, d("1800")),
            (6, d("1800")),
            (5, d("1800")),
            (4, d("1800")),
            (3, d("1800")),
            (2, d("800")),
            (1, d("800")),
            (0, d("800")),
        ]
    );
}

#[tokio::test]
async fn a_line_still_held_after_a_reverse_split_is_valued_once_on_each_side() {
    // 20,000 shares bought at 0.05, regrouped into the 20 the account holds today, worth 50
    // each. Before the split the prices paid give the basis, after it the stored prices are the
    // right ones, and today's value is the one the account reports.
    let (app, member) = app().await;
    let pea = pea(&app, member, "1800").await;
    kept_line(&app, &pea, 6).await;
    stored(&app, "ACME", 6, &["50"; 6]).await;
    trade(&app, pea.id, days_ago(6), Buy, "ACME", "20000", "0.05").await;
    movement(&app, pea.id, days_ago(4), None, "ACME", "20000").await;
    movement(&app, pea.id, days_ago(4), None, "ACME", "20").await;
    hold_today(&app, pea.id, "ACME", "20").await;

    assert_eq!(
        history(&app, &pea, "1800").await,
        (0..=6)
            .rev()
            .map(|day| (day, d("1800"), d("1800")))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn the_same_movement_written_twice_is_no_split() {
    // Some statements write a transfer or a change of form as two movements of the same count:
    // the 30 shares stay 30.
    let (app, member) = app().await;
    let pea = pea(&app, member, "2300").await;
    kept_line(&app, &pea, 4).await;
    stored(&app, "ACME", 4, &["50"; 4]).await;
    trade(&app, pea.id, days_ago(4), Buy, "ACME", "30", "50").await;
    movement(&app, pea.id, days_ago(2), None, "ACME", "30").await;
    movement(&app, pea.id, days_ago(2), None, "ACME", "30").await;
    hold_today(&app, pea.id, "ACME", "30").await;

    assert_eq!(
        history(&app, &pea, "2300").await,
        (0..=4)
            .rev()
            .map(|day| (day, d("2300"), d("2300")))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_line_that_follows_another_is_judged_on_the_prices_it_is_valued_with() {
    // LINE has no price of its own and follows REF, which the account also holds. LINE was
    // traded at 4.00 where REF shows 100: its days are valued at what it traded at, REF's are not
    // touched.
    let (app, member) = app().await;
    let pea = pea(&app, member, "200").await;
    stored(&app, "REF", 4, &["100", "100", "100", "100"]).await;
    follow(&app, member, "LINE", "REF").await;
    trade(&app, pea.id, days_ago(4), Buy, "REF", "2", "100").await;
    trade(&app, pea.id, days_ago(4), Buy, "LINE", "250", "4").await;
    trade(&app, pea.id, days_ago(2), Sell, "LINE", "250", "4").await;

    assert_eq!(
        history(&app, &pea, "200").await,
        vec![
            (4, d("1200"), d("1200")),
            (3, d("1200"), d("1200")),
            (2, d("200"), d("200")),
            (1, d("200"), d("200")),
            (0, d("200"), d("200")),
        ]
    );
}

#[tokio::test]
async fn the_cash_joins_a_day_valued_on_another_basis_once() {
    // 100 ACME bought and sold at 2.00, which the source shows at 50 since. The proceeds stay in
    // the account, beside the 800 of the line kept.
    let (app, member) = app().await;
    let pea = pea(&app, member, "1100").await;
    kept_line(&app, &pea, 4).await;
    stored(&app, "ACME", 4, &["50"; 4]).await;
    trade(&app, pea.id, days_ago(4), Buy, "ACME", "100", "2").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "100", "2").await;

    let read = cash(&[(4, "100"), (2, "300")]);
    sync_with_cash(&app, member, &pea, Some(read.clone())).await;

    let every_day_at = |eur: &str| -> Vec<(u64, Decimal, Decimal)> {
        (1..=4).rev().map(|day| (day, d(eur), d(eur))).collect()
    };
    assert_eq!(drawn(&app, &pea).await[..4], every_day_at("1100"));
    // The same answer changes nothing; another cash draws the days again, on the same basis.
    assert_eq!(sync_with_cash(&app, member, &pea, Some(read)).await, 0);
    let more = cash(&[(4, "150"), (2, "350")]);
    assert_eq!(sync_with_cash(&app, member, &pea, Some(more)).await, 4);
    assert_eq!(drawn(&app, &pea).await[..4], every_day_at("1150"));
}

#[tokio::test]
async fn a_day_left_out_keeps_the_cash_its_figure_counts() {
    // The orders contradict each other, as above, and an earlier reconstruction drew one of the
    // days, at a gain of 100.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 5).await;
    stored(&app, "ACME", 5, &["10", "10", "10.5", "11", "11"]).await;
    trade(&app, pea.id, days_ago(5), Buy, "ACME", "10", "100").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "100", "11").await;
    reconstructed_row(&app, pea.id, days_ago(4), "1800").await;
    picsou::db::query("UPDATE balance_snapshot SET invested_amount = 1700 WHERE balance = 1800")
        .execute(&app.state.db)
        .await
        .unwrap();
    let with = |kept: (&str, &str), after: &str| {
        vec![
            (4, d(kept.0), d(kept.1)),
            (2, d(after), d(after)),
            (1, d(after), d(after)),
            (0, d("800"), d("800")),
        ]
    };

    // Its cash becomes known: the drawn day moves by it, the days not drawn stay out.
    let first = cash(&[(5, "50")]);
    sync_with_cash(&app, member, &pea, Some(first)).await;
    assert_eq!(drawn(&app, &pea).await, with(("1850", "1750"), "850"));

    // Its cash changes: the replay has no figure for it, so it keeps the one that counts 50.
    let second = cash(&[(5, "70")]);
    sync_with_cash(&app, member, &pea, Some(second.clone())).await;
    let kept = with(("1850", "1750"), "870");
    assert_eq!(drawn(&app, &pea).await, kept);

    // Neither the same answer nor a rebuild adds the cash to it again, or drops it.
    assert_eq!(sync_with_cash(&app, member, &pea, Some(second)).await, 0);
    reconstruct::rebuild_securities_history(&app.state, member, "ACME")
        .await
        .unwrap();
    assert_eq!(drawn(&app, &pea).await, kept);
}

#[tokio::test]
async fn a_replayed_reverse_split_leaves_no_share_gone_without_a_trade_beside_the_cash() {
    // 20,000 ACME bought at 0.05, regrouped into 20, sold at 50; the source shows 50 on every
    // day. The account holds nothing today and its cash is known: 19,980 shares used to be taken
    // off every day as gone, and what the 20,000 were paid with them.
    let (app, member) = app().await;
    let pea = pea(&app, member, "1100").await;
    stored(&app, "ACME", 6, &["50"; 6]).await;
    trade(&app, pea.id, days_ago(6), Buy, "ACME", "20000", "0.05").await;
    movement(&app, pea.id, days_ago(4), None, "ACME", "20000").await;
    movement(&app, pea.id, days_ago(4), None, "ACME", "20").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "20", "50").await;

    let read = cash(&[(6, "100"), (2, "1100")]);
    sync_with_cash(&app, member, &pea, Some(read)).await;

    // 1,000 of shares paid 1,000 and 100 of cash on both sides of the split. The days after the
    // sale stay undrawn: a ledger with a movement of shares does not prove nothing else was held.
    let on_every_day = |eur: &str| {
        let mut days: Vec<_> = (3..=6).rev().map(|day| (day, d(eur), d(eur))).collect();
        days.push((0, d("1100"), d("1100")));
        days
    };
    assert_eq!(drawn(&app, &pea).await, on_every_day("1100"));

    // A cash corrected since draws them again: no share is missing that would keep them.
    let corrected = cash(&[(6, "150"), (2, "1150")]);
    assert_eq!(sync_with_cash(&app, member, &pea, Some(corrected)).await, 4);
    assert_eq!(drawn(&app, &pea).await, on_every_day("1150"));
}

#[tokio::test]
async fn a_changed_cash_reaches_a_day_drawn_before_the_basis_beside_shares_gone_without_a_trade() {
    // ACME, traded at 2.00, was drawn at the 50 the source shows since; OTHER left without a
    // trade. Shares gone keep a day whose securities the replay values otherwise, but here only
    // the basis of ACME tells the two apart.
    let (app, member) = app().await;
    let pea = pea(&app, member, "800").await;
    kept_line(&app, &pea, 4).await;
    stored(&app, "ACME", 4, &["50"; 4]).await;
    stored(&app, "OTHER", 4, &["10"; 4]).await;
    trade(&app, pea.id, days_ago(4), Buy, "ACME", "100", "2").await;
    trade(&app, pea.id, days_ago(4), Buy, "OTHER", "5", "10").await;
    trade(&app, pea.id, days_ago(2), Sell, "ACME", "100", "2").await;
    for day in [4, 3] {
        reconstructed_row(&app, pea.id, days_ago(day), "5800").await;
    }
    picsou::db::query("UPDATE balance_snapshot SET invested_amount = 1000 WHERE balance = 5800")
        .execute(&app.state.db)
        .await
        .unwrap();
    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "50")]))).await;
    assert_eq!(drawn(&app, &pea).await[0], (4, d("5850"), d("1050")));

    sync_with_cash(&app, member, &pea, Some(cash(&[(4, "100")]))).await;

    assert_eq!(
        drawn(&app, &pea).await[..4],
        [
            (4, d("1100"), d("1100")),
            (3, d("1100"), d("1100")),
            (2, d("900"), d("900")),
            (1, d("900"), d("900")),
        ]
    );
}

#[tokio::test]
async fn a_contradicted_line_whose_shares_are_all_taken_off_keeps_no_row() {
    // The orders of the first ACME holding contradict each other. The second one left without a
    // trade, so its 10 shares are taken off every day, those of the first included: ACME needs no
    // price. The day KEPT has none is undrawn because of KEPT alone, and its old row goes. The same
    // when ACME takes its prices from REF.
    for followed in [false, true] {
        let (app, member) = app().await;
        let pea = pea(&app, member, "800").await;
        kept_line(&app, &pea, 6).await;
        let source = if followed { "REF" } else { "ACME" };
        stored(&app, source, 6, &["10"; 6]).await;
        if followed {
            follow(&app, member, "ACME", "REF").await;
        }
        trade(&app, pea.id, days_ago(6), Buy, "ACME", "10", "100").await;
        trade(&app, pea.id, days_ago(4), Sell, "ACME", "10", "10").await;
        trade(&app, pea.id, days_ago(2), Buy, "ACME", "10", "10").await;
        picsou::db::query("DELETE FROM price_snapshot WHERE ticker = 'KEPT' AND date = $1")
            .bind(days_ago(5))
            .execute(&app.state.db)
            .await
            .unwrap();
        reconstructed_row(&app, pea.id, days_ago(5), "900").await;

        reconstruct::rebuild_securities_history(&app.state, member, "KEPT")
            .await
            .unwrap();

        assert_eq!(
            drawn(&app, &pea).await,
            [6, 4, 3, 2, 1, 0].map(|day| (day, d("800"), d("800"))),
            "followed={followed}"
        );
    }
}

#[tokio::test]
async fn a_rebuild_keeps_the_rows_of_a_contradicted_line_that_follows_another() {
    // The contradicted holding above, priced by REF, which ACME follows, on one day or on all: the
    // instrument may be the right one, and a split the ledger never shows the cause.
    for lent in [3..=3, 1..=5] {
        let (app, member) = app().await;
        let pea = pea(&app, member, "800").await;
        kept_line(&app, &pea, 5).await;
        stored(&app, "ACME", 5, &["10", "10", "10.5", "11", "11"]).await;
        for day in lent {
            picsou::db::query(
                "UPDATE price_snapshot SET ticker = 'REF' WHERE ticker = 'ACME' AND date = $1",
            )
            .bind(days_ago(day))
            .execute(&app.state.db)
            .await
            .unwrap();
        }
        follow(&app, member, "ACME", "REF").await;
        trade(&app, pea.id, days_ago(5), Buy, "ACME", "10", "100").await;
        trade(&app, pea.id, days_ago(2), Sell, "ACME", "100", "11").await;
        reconstructed_row(&app, pea.id, days_ago(4), "1800").await;

        reconstruct::rebuild_securities_history(&app.state, member, "ACME")
            .await
            .unwrap();

        assert_eq!(
            drawn(&app, &pea).await,
            vec![
                (4, d("1800"), d("1800")),
                (2, d("800"), d("800")),
                (1, d("800"), d("800")),
                (0, d("800"), d("800")),
            ]
        );
    }
}
