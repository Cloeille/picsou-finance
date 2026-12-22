-- PostgreSQL V178__account_cash_history: the cash of a securities account at the end of each day
-- it moved, in euros, as read from the provider's cash page.
CREATE TABLE account_cash_history (
    account_id INTEGER NOT NULL REFERENCES account(id) ON DELETE CASCADE,
    date TEXT NOT NULL,
    cash_eur TEXT NOT NULL,
    PRIMARY KEY (account_id, date)
);
