-- Counterpart to PostgreSQL V164__widen_downstream_ticker_columns.sql.
-- SQLite already stores holding_classification.ticker, security_profile.ticker,
-- dividend_source.ticker, instrument_logo.ticker, and price_snapshot.ticker as unconstrained TEXT
-- in schema.sql, so no table rebuild is needed.
SELECT 1;
