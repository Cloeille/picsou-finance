//! The basis of the prices a closed holding is valued with (docs/features/fortuneo.md, "Balance-
//! history reconstruction"). The price source adjusts its past prices for later splits, reverse
//! splits and rights issues, and does not list all of them, while a ledger keeps the shares and
//! the prices as they were traded. The price paid for a line on a day says which basis the stored
//! price of that day is on: nothing else has to be known. Nothing here reads or writes.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::NaiveDate;
use rust_decimal::Decimal;

use super::model::{Transaction, TransactionType};

/// A stored price within this factor of the price paid that day is the same price: the close
/// against an order of the day.
const SAME: Decimal = Decimal::from_parts(125, 0, 0, false, 2);
/// Orders agree when each ratio is within this factor of their median: one made on a rough day
/// may stand out.
const AGREE: Decimal = Decimal::from_parts(15, 0, 0, false, 1);
/// Around a median that says "same price", an order further than this is no rough day: the basis
/// changed while the line was held.
const BREAK: Decimal = Decimal::from_parts(18, 0, 0, false, 1);

/// What the orders of a closed holding say of the stored prices of its days.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// Every stored price is this many times the price the line traded at.
    Ratio(Decimal),
    /// The orders contradict each other: the days cannot be valued.
    Unknown,
}

/// The days of one line, from `from` to the day before `until`, whose stored prices are not on
/// the basis of its trades.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Period {
    pub ticker: String,
    pub from: NaiveDate,
    pub until: NaiveDate,
    pub basis: Basis,
}

/// The closed holdings of `trades` (in date order, as the replay applies them) whose stored
/// prices are not those the line traded at.
///
/// A holding is closed when its shares are back to zero, or on a day of `breaks`: a split
/// replayed under the line's own ticker, after which the shares are no longer those of before.
/// The orders of that day are of the shares of before, as the replay applies them. The holding
/// still open at the end is never judged: what is held is valued at today's prices.
///
/// Each purchase or sale in euros with a unit price and a stored price of its day gives one
/// ratio, stored over paid. With one order, only a ratio beyond [`AGREE`] counts: no session moves
/// a price that far. With several, they must agree around their median (the mean of the two in
/// the middle for an even count); a median within [`SAME`] changes nothing. The holding a split
/// ends without an order to go by takes the ratio of the split, its shares before over its
/// shares after, times the ratio of the holding the split begins: the source restates the prices of
/// before by both. Left out like that one when its orders contradict each other. The other holdings
/// of the line are not asked: each is judged on its own orders.
pub fn of_closed_holdings(
    trades: &[&Transaction],
    prices: &HashMap<(String, NaiveDate), Decimal>,
    breaks: &BTreeSet<(String, NaiveDate)>,
) -> Vec<Period> {
    let mut by_line: BTreeMap<&str, BTreeMap<NaiveDate, Vec<&Transaction>>> = BTreeMap::new();
    for tx in trades {
        if let Some(ticker) = tx.ticker.as_deref().filter(|_| tx.quantity.is_some()) {
            let days = by_line.entry(ticker).or_default();
            days.entry(tx.date).or_default().push(tx);
        }
    }
    let mut periods = Vec::new();
    for (ticker, days) in by_line {
        let mut position = Decimal::ZERO;
        // The first day of the holding, and the ratios of its orders so far, in their order.
        let mut open: Option<(NaiveDate, Vec<Decimal>)> = None;
        // The holdings a split ended without an order to go by, each with the ratio of its split:
        // they wait for the basis of the holding after.
        let mut waiting: Vec<(NaiveDate, NaiveDate, Decimal)> = Vec::new();
        let mut close = |from: NaiveDate, until: NaiveDate, basis: Option<Basis>| {
            if let Some(basis) = basis.filter(|_| from < until) {
                periods.push(Period {
                    ticker: ticker.to_owned(),
                    from,
                    until,
                    basis,
                });
            }
        };
        for (day, orders) in days {
            let broken = breaks.contains(&(ticker.to_owned(), day));
            let mut ratios = Vec::new();
            // The shares before and after the split of the day: it comes after the orders.
            let mut split = None;
            for tx in orders {
                let Some(moved) = tx.quantity.map(|q| q.abs()) else {
                    continue;
                };
                let bought = tx.tx_type == Some(TransactionType::Buy);
                let next = position.saturating_add(if bought { moved } else { -moved });
                if broken && tx.price_per_unit.is_none() {
                    split = Some((position, next));
                }
                position = next;
                ratios.extend(ratio(tx, prices));
            }
            match open.as_mut() {
                Some((_, known)) => known.extend(ratios),
                None if position > Decimal::ZERO => open = Some((day, ratios)),
                None => {}
            }
            if let Some((before, after)) = split
                && let Some((from, ratios)) = open.take()
            {
                match before.checked_div(after).filter(|_| ratios.is_empty()) {
                    Some(restated) => waiting.push((from, day, restated)),
                    None => {
                        let basis = basis(&ratios);
                        settle(&mut waiting, basis, &mut close);
                        close(from, day, basis);
                    }
                }
                open = Some((day, Vec::new()));
            }
            if position <= Decimal::ZERO
                && let Some((from, ratios)) = open.take()
            {
                let basis = basis(&ratios);
                settle(&mut waiting, basis, &mut close);
                close(from, day, basis);
            }
        }
        // What is still held is on today's basis.
        settle(&mut waiting, None, &mut close);
    }
    periods
}

/// Closes the `waiting` holdings, last one first, from the basis of the holding `after` them.
fn settle(
    waiting: &mut Vec<(NaiveDate, NaiveDate, Decimal)>,
    after: Option<Basis>,
    close: &mut impl FnMut(NaiveDate, NaiveDate, Option<Basis>),
) {
    let mut after = after.unwrap_or(Basis::Ratio(Decimal::ONE));
    for (from, until, split) in waiting.drain(..).rev() {
        if let Basis::Ratio(ratio) = after {
            after = split
                .checked_mul(ratio)
                .map_or(Basis::Unknown, Basis::Ratio);
        }
        close(from, until, Some(after));
    }
}

/// The stored price of the day over the price paid, for an order in euros.
fn ratio(tx: &Transaction, prices: &HashMap<(String, NaiveDate), Decimal>) -> Option<Decimal> {
    let traded = matches!(
        tx.tx_type,
        Some(TransactionType::Buy | TransactionType::Sell)
    );
    let paid = tx.price_per_unit.filter(|price| *price > Decimal::ZERO)?;
    if !traded || !tx.native_currency.eq_ignore_ascii_case("EUR") || !in_euros(tx, paid) {
        return None;
    }
    let stored = prices.get(&(tx.ticker.clone()?, tx.date))?;
    stored
        .checked_div(paid)
        .filter(|ratio| *ratio > Decimal::ZERO)
}

/// Whether the cash the order moved, when its row carries it, is its shares at `paid`. A row may
/// give the unit price in the currency of the listing without saying so: its ratio would be an
/// exchange rate.
fn in_euros(tx: &Transaction, paid: Decimal) -> bool {
    let cost = tx
        .quantity
        .and_then(|shares| shares.abs().checked_mul(paid));
    tx.amount.is_zero() || cost.is_some_and(|cost| within(tx.amount.abs(), cost, SAME))
}

/// What `ratios`, in the order of their orders, say of the stored prices.
fn basis(ratios: &[Decimal]) -> Option<Basis> {
    let mut sorted = ratios.to_vec();
    sorted.sort();
    // The two in the middle: the same one twice for an odd count.
    let low = *sorted.get(sorted.len().checked_sub(1)? / 2)?;
    let high = *sorted.get(sorted.len() / 2)?;
    let median = low.checked_add(high)?.checked_div(Decimal::TWO)?;
    // Against both, so that two orders are compared with each other and not with their mean. An
    // order that stands out counts when it is the first or the last: a basis that changed while
    // the line was held leaves the orders of before on one side. In between, one price is off.
    let apart = |factor: Decimal| {
        let out = |ratio: &Decimal| !within(*ratio, low, factor) || !within(*ratio, high, factor);
        ratios.first().is_some_and(out) || ratios.last().is_some_and(out)
    };
    let same = within(low, Decimal::ONE, SAME) && within(high, Decimal::ONE, SAME);
    match ratios.len() {
        // Alone, it is compared with a price that would be the same.
        1 => (!within(median, Decimal::ONE, AGREE)).then_some(Basis::Ratio(median)),
        _ if same => apart(BREAK).then_some(Basis::Unknown),
        _ if apart(AGREE) => Some(Basis::Unknown),
        // The two in the middle may agree around the same price without both being within [`SAME`]
        // of it (1 and 1.4): the median still changes nothing, as for an odd count.
        _ => (!within(median, Decimal::ONE, SAME)).then_some(Basis::Ratio(median)),
    }
}

/// Whether each is within `factor` of the other.
fn within(a: Decimal, b: Decimal, factor: Decimal) -> bool {
    let bounded = |x: Decimal, y: Decimal| y.checked_mul(factor).is_some_and(|limit| x <= limit);
    bounded(a, b) && bounded(b, a)
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};

    use super::*;

    fn d(value: &str) -> Decimal {
        value.parse().unwrap()
    }

    fn day(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    fn order(date: &str, kind: TransactionType, quantity: &str, price: &str) -> Transaction {
        Transaction {
            id: 0,
            account_id: 1,
            date: day(date),
            description: String::new(),
            amount: Decimal::ZERO,
            kind: None,
            category: None,
            category_id: None,
            category_manual: false,
            counterparty: None,
            merchant_label: None,
            merchant_brand_id: None,
            ai_suggested_category_id: None,
            ai_confidence: None,
            external_id: None,
            recurring_series_id: None,
            native_currency: "EUR".to_owned(),
            created_at: DateTime::<Utc>::default(),
            is_manual: false,
            budget_neutral: false,
            external_transaction_id: None,
            tx_type: Some(kind),
            ticker: Some("ACME".to_owned()),
            name: None,
            quantity: Some(d(quantity)),
            price_per_unit: Some(d(price)),
            fees: None,
        }
    }

    fn buy(date: &str, quantity: &str, price: &str) -> Transaction {
        order(date, TransactionType::Buy, quantity, price)
    }

    fn sell(date: &str, quantity: &str, price: &str) -> Transaction {
        order(date, TransactionType::Sell, quantity, price)
    }

    /// The periods of `orders`, given the stored price of ACME on some days.
    fn judged(orders: &[Transaction], stored: &[(&str, &str)]) -> Vec<Period> {
        judged_with(orders, stored, &[])
    }

    fn judged_with(
        orders: &[Transaction],
        stored: &[(&str, &str)],
        breaks: &[&str],
    ) -> Vec<Period> {
        let trades: Vec<&Transaction> = orders.iter().collect();
        let prices = stored
            .iter()
            .map(|(date, price)| (("ACME".to_owned(), day(date)), d(price)))
            .collect();
        let breaks = breaks
            .iter()
            .map(|date| ("ACME".to_owned(), day(date)))
            .collect();
        of_closed_holdings(&trades, &prices, &breaks)
    }

    fn period(from: &str, until: &str, basis: Basis) -> Period {
        Period {
            ticker: "ACME".to_owned(),
            from: day(from),
            until: day(until),
            basis,
        }
    }

    #[test]
    fn orders_paid_at_the_stored_price_change_nothing() {
        let orders = [
            buy("2020-01-06", "10", "100"),
            sell("2020-03-02", "10", "110"),
        ];
        // Within a quarter of the close, on both sides.
        let stored = [("2020-01-06", "80"), ("2020-03-02", "137")];
        assert_eq!(judged(&orders, &stored), []);
    }

    #[test]
    fn orders_that_agree_on_another_basis_give_its_ratio() {
        // Paid 1.00 and 1.20; the source now shows 6.00 and 7.50: a reverse split and a rights
        // issue since, of which it lists one or none.
        let orders = [
            buy("2020-01-06", "100", "1"),
            buy("2020-02-03", "50", "1.2"),
            sell("2020-03-02", "150", "1.1"),
        ];
        let stored = [
            ("2020-01-06", "6"),
            ("2020-02-03", "7.5"),
            ("2020-03-02", "6.6"),
        ];
        assert_eq!(
            judged(&orders, &stored),
            [period("2020-01-06", "2020-03-02", Basis::Ratio(d("6")))]
        );
    }

    #[test]
    fn an_even_number_of_orders_gives_the_mean_of_the_two_in_the_middle() {
        // Bought where the source shows 6 times the price paid, sold where it shows 7 times:
        // neither is the basis more than the other.
        let orders = [buy("2020-01-06", "10", "1"), sell("2020-03-02", "10", "1")];
        let stored = [("2020-01-06", "6"), ("2020-03-02", "7")];
        assert_eq!(
            judged(&orders, &stored),
            [period("2020-01-06", "2020-03-02", Basis::Ratio(d("6.5")))]
        );
    }

    #[test]
    fn an_even_number_of_orders_whose_median_is_the_same_price_changes_nothing() {
        // Bought at a 30 % discount (an employee offer), sold at the price of the day: the
        // stored prices are the right ones, and dividing them by 1.21 would be wrong on every day.
        let orders = [
            buy("2020-01-06", "10", "70"),
            sell("2020-03-02", "10", "100"),
        ];
        let stored = [("2020-01-06", "100"), ("2020-03-02", "100")];
        assert_eq!(judged(&orders, &stored), []);
    }

    #[test]
    fn two_orders_are_compared_with_each_other_not_with_their_mean() {
        // Bought before a 2-for-1 split the ledger does not show, sold after it: half the price
        // paid, then the same price. Each is within 3/2 of their mean, not of the other.
        let orders = [buy("2020-01-06", "10", "1"), sell("2020-03-02", "10", "1")];
        let stored = [("2020-01-06", "0.5"), ("2020-03-02", "1")];
        assert_eq!(
            judged(&orders, &stored),
            [period("2020-01-06", "2020-03-02", Basis::Unknown)]
        );
    }

    #[test]
    fn the_last_order_far_from_those_that_agree_leaves_the_days_unknown() {
        // Three orders on another basis, the sale far from them.
        let orders = [
            buy("2020-01-06", "10", "1"),
            buy("2020-01-07", "10", "1"),
            buy("2020-01-08", "10", "1"),
            sell("2020-03-02", "30", "1"),
        ];
        let stored = [
            ("2020-01-06", "6"),
            ("2020-01-07", "6"),
            ("2020-01-08", "6"),
            ("2020-03-02", "10"),
        ];
        assert_eq!(
            judged(&orders, &stored),
            [period("2020-01-06", "2020-03-02", Basis::Unknown)]
        );
    }

    /// Two purchases at the stored price, then a sale on a day stored at `last`.
    fn sold_on_a_day_stored_at(last: &str) -> Vec<Period> {
        let orders = [
            buy("2020-01-06", "10", "100"),
            buy("2020-01-07", "10", "100"),
            sell("2020-03-02", "20", "100"),
        ];
        let stored = [
            ("2020-01-06", "100"),
            ("2020-01-07", "100"),
            ("2020-03-02", last),
        ];
        judged(&orders, &stored)
    }

    #[test]
    fn a_last_order_on_a_rough_day_changes_nothing() {
        assert_eq!(sold_on_a_day_stored_at("170"), []);
    }

    #[test]
    fn a_last_order_beyond_a_rough_day_says_the_basis_changed_meanwhile() {
        assert_eq!(
            sold_on_a_day_stored_at("190"),
            [period("2020-01-06", "2020-03-02", Basis::Unknown)]
        );
    }

    #[test]
    fn one_order_that_stands_out_between_two_that_agree_is_one_price_off() {
        // A split in the middle would leave the orders of before on one side: here the first
        // and the last agree, and the days stay drawn as they were.
        let orders = [
            buy("2020-01-06", "10", "100"),
            buy("2020-01-07", "10", "100"),
            sell("2020-03-02", "20", "100"),
        ];
        let stored = [
            ("2020-01-06", "100"),
            ("2020-01-07", "190"),
            ("2020-03-02", "100"),
        ];
        assert_eq!(judged(&orders, &stored), []);
    }

    /// A purchase at `paid` on a day stored at 100, the only order that can be compared: the
    /// sale is in dollars.
    fn bought_alone_at(paid: &str) -> Vec<Period> {
        let mut sale = sell("2020-03-02", "10", "100");
        sale.native_currency = "USD".to_owned();
        let orders = [buy("2020-01-06", "10", paid), sale];
        let stored = [("2020-01-06", "100"), ("2020-03-02", "100")];
        judged(&orders, &stored)
    }

    #[test]
    fn a_single_order_far_from_the_stored_price_gives_the_basis() {
        assert_eq!(
            bought_alone_at("4"),
            [period("2020-01-06", "2020-03-02", Basis::Ratio(d("25")))]
        );
    }

    #[test]
    fn a_single_order_near_the_stored_price_changes_nothing() {
        // 1.4 times the price paid: a rough day, or a small adjustment.
        assert_eq!(bought_alone_at("70"), []);
    }

    #[test]
    fn an_order_whose_cash_is_not_its_shares_at_its_price_is_not_in_euros() {
        // 10 shares at 8,000 that cost 1,000: the unit price is in another unit than the cash,
        // pence or a foreign currency, and the stored price in euros says nothing of a split.
        let mut bought = buy("2020-01-06", "10", "8000");
        bought.amount = d("-1000");
        let mut sold = sell("2020-03-02", "10", "8000");
        sold.amount = d("1000");
        let stored = [("2020-01-06", "100"), ("2020-03-02", "100")];
        assert_eq!(judged(&[bought, sold], &stored), []);
    }

    #[test]
    fn an_order_whose_cash_is_its_shares_at_its_price_counts() {
        // Fees included: 10 shares at 4 for 41.
        let mut bought = buy("2020-01-06", "10", "4");
        bought.amount = d("-41");
        let mut sold = sell("2020-03-02", "10", "4");
        sold.amount = d("39");
        let stored = [("2020-01-06", "100"), ("2020-03-02", "100")];
        assert_eq!(
            judged(&[bought, sold], &stored),
            [period("2020-01-06", "2020-03-02", Basis::Ratio(d("25")))]
        );
    }

    #[test]
    fn a_holding_still_open_is_never_judged() {
        let stored = [("2020-01-06", "100")];
        assert_eq!(judged(&[buy("2020-01-06", "10", "4")], &stored), []);
    }

    #[test]
    fn a_fraction_of_a_share_left_keeps_the_holding_open() {
        // A reverse split under the same ticker leaves a real fraction of a share: not zero.
        let orders = [
            buy("2020-01-06", "3", "4"),
            sell("2020-03-02", "2.9998", "4"),
        ];
        let stored = [("2020-01-06", "100"), ("2020-03-02", "100")];
        assert_eq!(judged(&orders, &stored), []);
    }

    #[test]
    fn each_closed_holding_of_a_line_is_judged_apart() {
        // Sold out, bought again later: the first on another basis, the second at today's prices.
        let orders = [
            buy("2020-01-06", "10", "4"),
            sell("2020-01-20", "10", "4"),
            buy("2020-02-03", "10", "100"),
            sell("2020-03-02", "10", "100"),
        ];
        let stored = [
            ("2020-01-06", "100"),
            ("2020-01-20", "100"),
            ("2020-02-03", "100"),
            ("2020-03-02", "100"),
        ];
        assert_eq!(
            judged(&orders, &stored),
            [period("2020-01-06", "2020-01-20", Basis::Ratio(d("25")))]
        );
    }

    /// The order that brings a line from `before` shares to `after` on the day of a split
    /// replayed under its ticker: shares in or out, at no price.
    fn split(date: &str, before: &str, after: &str) -> Transaction {
        let moved = d(after) - d(before);
        let kind = if moved > Decimal::ZERO {
            TransactionType::Buy
        } else {
            TransactionType::Sell
        };
        let mut tx = order(date, kind, &moved.abs().to_string(), "0");
        tx.price_per_unit = None;
        tx
    }

    #[test]
    fn a_split_replayed_under_the_ticker_ends_the_holding_of_before() {
        // Bought at 4.00 where the source shows 100.00, regrouped 25 for 1 on 2020-02-03, then
        // sold at the stored price: two holdings, not one that contradicts itself.
        let orders = [
            buy("2020-01-06", "250", "4"),
            buy("2020-01-07", "250", "4"),
            split("2020-02-03", "500", "20"),
            sell("2020-03-02", "20", "100"),
        ];
        let stored = [
            ("2020-01-06", "100"),
            ("2020-01-07", "100"),
            ("2020-03-02", "100"),
        ];
        assert_eq!(
            judged_with(&orders, &stored, &["2020-02-03"]),
            [period("2020-01-06", "2020-02-03", Basis::Ratio(d("25")))]
        );
    }

    #[test]
    fn an_order_of_the_day_of_a_split_is_of_the_shares_of_before() {
        // The replay applies the orders of the day, then the split: the 250 shares bought that
        // day at 4.00 are regrouped with the others.
        let orders = [
            buy("2020-01-06", "250", "4"),
            buy("2020-02-03", "250", "4"),
            split("2020-02-03", "500", "20"),
            sell("2020-03-02", "20", "100"),
        ];
        let stored = [
            ("2020-01-06", "100"),
            ("2020-02-03", "100"),
            ("2020-03-02", "100"),
        ];
        assert_eq!(
            judged_with(&orders, &stored, &["2020-02-03"]),
            [period("2020-01-06", "2020-02-03", Basis::Ratio(d("25")))]
        );
    }

    #[test]
    fn a_holding_a_split_ends_without_an_order_to_go_by_takes_the_ratio_of_the_split() {
        // The shares came in at no price (a conversion): 500 regrouped into 20 says the source
        // multiplied the prices of before by 25.
        let mut entry = buy("2020-01-06", "500", "0");
        entry.price_per_unit = None;
        let orders = [
            entry,
            split("2020-02-03", "500", "20"),
            sell("2020-03-02", "20", "100"),
        ];
        let stored = [("2020-01-06", "100"), ("2020-03-02", "100")];
        assert_eq!(
            judged_with(&orders, &stored, &["2020-02-03"]),
            [period("2020-01-06", "2020-02-03", Basis::Ratio(d("25")))]
        );
    }

    /// 20,000 shares that came in at no price on 2020-01-06.
    fn entry_without_a_price() -> Transaction {
        let mut entry = buy("2020-01-06", "20000", "0");
        entry.price_per_unit = None;
        entry
    }

    #[test]
    fn two_splits_in_a_row_without_an_order_to_go_by_count_together() {
        // 20,000 regrouped into 200, then into 20: the prices of the first days were multiplied by
        // 100, then by 10.
        let orders = [
            entry_without_a_price(),
            split("2020-01-20", "20000", "200"),
            split("2020-02-03", "200", "20"),
            sell("2020-03-02", "20", "50"),
        ];
        assert_eq!(
            judged_with(
                &orders,
                &[("2020-03-02", "50")],
                &["2020-01-20", "2020-02-03"]
            ),
            [
                period("2020-01-20", "2020-02-03", Basis::Ratio(d("10"))),
                period("2020-01-06", "2020-01-20", Basis::Ratio(d("1000"))),
            ]
        );
    }

    #[test]
    fn a_split_without_an_order_before_it_adds_to_the_basis_of_the_holding_after() {
        // 20,000 regrouped into 200, sold at 2.00 where the source shows 50.00 since: 100 for the
        // split, 25 for what came after the sale.
        let orders = [
            entry_without_a_price(),
            split("2020-02-03", "20000", "200"),
            sell("2020-03-02", "200", "2"),
        ];
        assert_eq!(
            judged_with(&orders, &[("2020-03-02", "50")], &["2020-02-03"]),
            [
                period("2020-01-06", "2020-02-03", Basis::Ratio(d("2500"))),
                period("2020-02-03", "2020-03-02", Basis::Ratio(d("25"))),
            ]
        );
    }

    #[test]
    fn a_split_without_an_order_before_it_is_left_out_with_the_holding_that_contradicts_itself() {
        let orders = [
            entry_without_a_price(),
            split("2020-01-20", "20000", "200"),
            sell("2020-02-03", "100", "2"),
            sell("2020-03-02", "100", "50"),
        ];
        assert_eq!(
            judged_with(
                &orders,
                &[("2020-02-03", "50"), ("2020-03-02", "50")],
                &["2020-01-20"]
            ),
            [
                period("2020-01-06", "2020-01-20", Basis::Unknown),
                period("2020-01-20", "2020-03-02", Basis::Unknown),
            ]
        );
    }
}
