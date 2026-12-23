-- Account cash history (SQLite counterpart: V26__account_cash_history.sql).
--
-- The cash of a securities account at the end of each day it moved, in euros, as read from the
-- provider's own cash page (Fortuneo). The history reconstruction adds to each day it draws the
-- last known cash; a day before the first row has none known and counts the securities only.
-- IBKR keeps its own table (V169), one row per business day of its Cash Report.
CREATE TABLE account_cash_history (
    account_id BIGINT         NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    date       DATE           NOT NULL,
    cash_eur   NUMERIC(20, 8) NOT NULL,
    PRIMARY KEY (account_id, date)
);
