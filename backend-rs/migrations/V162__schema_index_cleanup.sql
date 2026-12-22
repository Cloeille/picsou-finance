-- Drops indexes that duplicate another index or a constraint, and indexes the two transaction
-- links of peer loans (SQLite counterpart:
-- backend-rs/src/db/sqlite/migrations/V9__schema_index_cleanup.sql).
--
-- Every dropped index has an identical twin that stays, so no query plan loses an index and no
-- uniqueness rule changes:
--   idx_transaction_account_external   = ux_transaction_account_external_id (V93), same partial
--                                         UNIQUE (account_id, external_id) WHERE external_id IS NOT NULL
--   idx_price_snapshot_ticker_date      = uk_price_snapshot_ticker_date (UNIQUE (ticker, date))
--   idx_persistent_session_series       = persistent_session_series_id_key (UNIQUE (series_id))
--   idx_savings_interest_config_account = savings_interest_config_account_id_key (UNIQUE (account_id))
--   idx_goal_account_goal               = goal_account_pkey (goal_id, account_id): goal_id leads it
-- The twin of the first one is created first in case a database lacks it, so the uniqueness of
-- an account's external ids never lapses.

CREATE UNIQUE INDEX IF NOT EXISTS ux_transaction_account_external_id
    ON transaction (account_id, external_id) WHERE external_id IS NOT NULL;
DROP INDEX IF EXISTS idx_transaction_account_external;
DROP INDEX IF EXISTS idx_price_snapshot_ticker_date;
DROP INDEX IF EXISTS idx_persistent_session_series;
DROP INDEX IF EXISTS idx_savings_interest_config_account;
DROP INDEX IF EXISTS idx_goal_account_goal;

-- The transaction list looks up peer-loan links by transaction id, and deleting a transaction
-- sets these columns to NULL (ON DELETE SET NULL): both scanned the whole table.
CREATE INDEX IF NOT EXISTS idx_peer_loan_terms_lending_transaction
    ON peer_loan_terms (lending_transaction_id);
CREATE INDEX IF NOT EXISTS idx_peer_loan_repayment_cash_transaction
    ON peer_loan_repayment (cash_transaction_id);
