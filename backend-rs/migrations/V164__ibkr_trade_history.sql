-- IBKR trade history (SQLite counterpart: V11__ibkr_trade_history.sql).
--
-- credentials_generation: bumped on every reconnection, so a background import started with the
-- previous credentials can tell it no longer owns the connection and rolls its writes back.
ALTER TABLE ibkr_connection ADD COLUMN credentials_generation INTEGER NOT NULL DEFAULT 0;

-- The last day each IBKR account's trade history was fetched through: the next sync asks again
-- from a week before it, not from the account's opening. One row per account, so an account added
-- to the query later, or one whose opening date is missing, never shares another one's progress.
CREATE TABLE ibkr_trade_history (
    account_id      BIGINT PRIMARY KEY REFERENCES account(id) ON DELETE CASCADE,
    fetched_through DATE   NOT NULL
);
