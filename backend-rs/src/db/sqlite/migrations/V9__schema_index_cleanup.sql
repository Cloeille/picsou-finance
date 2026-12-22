-- Drops indexes that duplicate another index or a constraint, and indexes the two transaction
-- links of peer loans (PostgreSQL V162__schema_index_cleanup, which explains each twin).
CREATE UNIQUE INDEX IF NOT EXISTS ux_transaction_account_external_id
    ON "transaction" (account_id, external_id) WHERE external_id IS NOT NULL;
DROP INDEX IF EXISTS idx_transaction_account_external;
DROP INDEX IF EXISTS idx_price_snapshot_ticker_date;
DROP INDEX IF EXISTS idx_persistent_session_series;
DROP INDEX IF EXISTS idx_savings_interest_config_account;
DROP INDEX IF EXISTS idx_goal_account_goal;
CREATE INDEX IF NOT EXISTS idx_peer_loan_terms_lending_transaction
    ON peer_loan_terms (lending_transaction_id);
CREATE INDEX IF NOT EXISTS idx_peer_loan_repayment_cash_transaction
    ON peer_loan_repayment (cash_transaction_id);
