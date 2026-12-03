-- PostgreSQL V164__ibkr_trades_fetched_through: the last day the IBKR trade history was fetched
-- through, NULL until a first complete fetch.
ALTER TABLE ibkr_connection ADD COLUMN trades_fetched_through TEXT;
