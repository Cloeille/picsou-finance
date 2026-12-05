-- IBKR cash history (SQLite counterpart: V14__ibkr_cash_history.sql).
--
-- The cash of each IBKR account at the end of each business day, in the base currency (EUR):
-- the Flex Cash Report's BASE_SUMMARY row of that day (with "Breakout by Day"), read from the
-- dated statements the trade history already fetches. The reconstruction adds the day's cash
-- (the last known one on a day without a row) to the securities it replays. Number reserved
-- after V166 (#1035, price alias), which is merged first.
CREATE TABLE ibkr_cash_history (
    account_id BIGINT        NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    date       DATE          NOT NULL,
    cash_eur   NUMERIC(20, 8) NOT NULL,
    PRIMARY KEY (account_id, date)
);
