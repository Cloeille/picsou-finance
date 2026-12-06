-- PostgreSQL V165__ibkr_trade_history: the credentials generation of the IBKR connection, and
-- the day each IBKR account's trade history was fetched through.
ALTER TABLE ibkr_connection ADD COLUMN credentials_generation INTEGER NOT NULL DEFAULT 0;

CREATE TABLE ibkr_trade_history (
    account_id INTEGER PRIMARY KEY REFERENCES account(id) ON DELETE CASCADE,
    fetched_through TEXT NOT NULL
);
