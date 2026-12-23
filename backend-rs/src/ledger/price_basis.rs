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
/// replayed under the line's own ticker, after which the shares are no longer those of before. The one still open at the end is never judged: what is
/// held is valued at today's prices. Each purchase or
/// sale in euros with a unit price and a stored price of its day gives one ratio, stored over
/// paid. With one order, only a ratio beyond [`AGREE`] counts: no session moves a price that far.
/// With several, they must agree around their median (the mean of the two in the middle for an
/// even count); a median within [`SAME`] changes nothing. The other holdings of the line are not
/// asked: each is judged on its own orders.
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
    for (ticker, day) in breaks {
        if let Some(days) = by_line.get_mut(ticker.as_str()) {
            days.entry(*day).or_default();
        }
    }
    let mut periods = Vec::new();
    for (ticker, days) in by_line {
        let mut position = Decimal::ZERO;
        // The first day of the holding, and the ratios of its orders so far.
        let mut open: Option<(NaiveDate, Vec<Decimal>)> = None;
        let mut close = |from: NaiveDate, until: NaiveDate, ratios: &[Decimal]| {
            if let Some(basis) = basis(ratios).filter(|_| from < until) {
                periods.push(Period {
                    ticker: ticker.to_owned(),
                    from,
                    until,
                    basis,
                });
            }
        };
        for (day, orders) in days {
            // The shares of before the break are another holding than those of after.
            if breaks.contains(&(ticker.to_owned(), day))
                && let Some((from, ratios)) = open.take()
            {
                close(from, day, &ratios);
                open = Some((day, Vec::new()));
            }
            let mut ratios = Vec::new();
            for tx in orders {
                let Some(moved) = tx.quantity.map(|q| q.abs()) else {
                    continue;
                };
                let bought = tx.tx_type == Some(TransactionType::Buy);
                position = position.saturating_add(if bought { moved } else { -moved });
                ratios.extend(ratio(tx, prices));
            }
            match open.as_mut() {
                Some((_, known)) => known.extend(ratios),
                None if position > Decimal::ZERO => open = Some((day, ratios)),
                None => {}
            }
            if position <= Decimal::ZERO
                && let Some((from, ratios)) = open.take()
            {
                close(from, day, &ratios);
            }
        }
    }
    periods
}

/// The stored price of the day over the price paid, for an order in euros.
fn ratio(tx: &Transaction, prices: &HashMap<(String, NaiveDate), Decimal>) -> Option<Decimal> {
    let traded = matches!(
        tx.tx_type,
        Some(TransactionType::Buy | TransactionType::Sell)
    );
    let paid = tx.price_per_unit.filter(|price| *price > Decimal::ZERO)?;
    if !traded || !tx.native_currency.eq_ignore_ascii_case("EUR") {
        return None;
    }
    let stored = prices.get(&(tx.ticker.clone()?, tx.date))?;
    stored
        .checked_div(paid)
        .filter(|ratio| *ratio > Decimal::ZERO)
}

fn basis(ratios: &[Decimal]) -> Option<Basis> {
    let mut sorted = ratios.to_vec();
    sorted.sort();
    // The two in the middle: the same one twice for an odd count.
    let low = *sorted.get(sorted.len().checked_sub(1)? / 2)?;
    let high = *sorted.get(sorted.len() / 2)?;
    let median = low.checked_add(high)?.checked_div(Decimal::TWO)?;
    // Against both, so that two orders are compared with each other and not with their mean.
    let beyond = |factor: Decimal| {
        sorted
            .iter()
            .any(|ratio| !within(*ratio, low, factor) || !within(*ratio, high, factor))
    };
    let same = within(median, Decimal::ONE, SAME);
    match sorted.len() {
        // Alone, it is compared with a price that would be the same.
        1 => (!within(median, Decimal::ONE, AGREE)).then_some(Basis::Ratio(median)),
        _ if same => beyond(BREAK).then_some(Basis::Unknown),
        _ if beyond(AGREE) => Some(Basis::Unknown),
        _ => Some(Basis::Ratio(median)),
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
        // Two orders are compared with each other, not with their mean: bought before a 2-for-1
        // split the ledger does not show, sold after it.
        let stored = [("2020-01-06", "0.5"), ("2020-03-02", "1")];
        assert_eq!(
            judged(&orders, &stored),
            [period("2020-01-06", "2020-03-02", Basis::Unknown)]
        );
    }

    #[test]
    fn orders_that_contradict_each_other_leave_the_days_unknown() {
        // Bought before a 10-for-1 split, sold after it: a tenth, then the same price.
        let orders = [
            buy("2020-01-06", "10", "100"),
            sell("2020-03-02", "100", "11"),
        ];
        let stored = [("2020-01-06", "10"), ("2020-03-02", "11")];
        assert_eq!(
            judged(&orders, &stored),
            [period("2020-01-06", "2020-03-02", Basis::Unknown)]
        );
        // Three orders on another basis, one far from them.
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

    #[test]
    fn one_order_on_a_rough_day_changes_nothing_around_orders_paid_at_the_stored_price() {
        let orders = [
            buy("2020-01-06", "10", "100"),
            buy("2020-01-07", "10", "100"),
            sell("2020-03-02", "20", "100"),
        ];
        // 1.7 times the others: a rough day. Beyond 1.8: the basis changed meanwhile.
        let rough = [
            ("2020-01-06", "100"),
            ("2020-01-07", "100"),
            ("2020-03-02", "170"),
        ];
        assert_eq!(judged(&orders, &rough), []);
        let changed = [
            ("2020-01-06", "100"),
            ("2020-01-07", "100"),
            ("2020-03-02", "190"),
        ];
        assert_eq!(
            judged(&orders, &changed),
            [period("2020-01-06", "2020-03-02", Basis::Unknown)]
        );
    }

    #[test]
    fn a_single_order_counts_only_far_from_the_stored_price() {
        // The sale is in dollars: only the purchase can be compared.
        let mut sale = sell("2020-03-02", "10", "100");
        sale.native_currency = "USD".to_owned();
        let far = [buy("2020-01-06", "10", "4"), sale.clone()];
        let stored = [("2020-01-06", "100"), ("2020-03-02", "100")];
        assert_eq!(
            judged(&far, &stored),
            [period("2020-01-06", "2020-03-02", Basis::Ratio(d("25")))]
        );
        // 1.4 times the price paid: a rough day, or a small adjustment. Left as it is.
        let near = [buy("2020-01-06", "10", "71.42857143"), sale];
        assert_eq!(judged(&near, &stored), []);
    }

    #[test]
    fn a_holding_still_open_is_never_judged() {
        let stored = [("2020-01-06", "100"), ("2020-03-02", "100")];
        let held = [buy("2020-01-06", "10", "4")];
        assert_eq!(judged(&held, &stored), []);
        // A reverse split under the same ticker leaves a real fraction of a share: not zero.
        let fraction = [
            buy("2020-01-06", "3", "4"),
            sell("2020-03-02", "2.9998", "4"),
        ];
        assert_eq!(judged(&fraction, &stored), []);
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

    #[test]
    fn a_split_no_trade_shows_ends_the_holding_of_before() {
        // Bought at 4.00 where the source shows 100.00, then shares out and in under the ticker
        // on 2020-02-03, then sold at the stored price: two holdings, not one that contradicts
        // itself.
        let orders = [
            buy("2020-01-06", "250", "4"),
            buy("2020-01-07", "250", "4"),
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
        assert_eq!(judged(&orders, &stored), []);
    }
}
