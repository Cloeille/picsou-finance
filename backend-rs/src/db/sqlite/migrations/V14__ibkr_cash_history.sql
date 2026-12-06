-- PostgreSQL V167__ibkr_cash_history: the cash of each IBKR account at the end of each business
-- day, in the base currency.
CREATE TABLE ibkr_cash_history (
    account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    date TEXT NOT NULL,
    cash_eur TEXT NOT NULL,
    PRIMARY KEY (account_id, date)
);
