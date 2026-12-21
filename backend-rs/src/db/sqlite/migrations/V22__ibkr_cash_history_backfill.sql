-- PostgreSQL V175__ibkr_cash_history_backfill: whether each IBKR account's history was fetched
-- from its opening since the day-by-day cash is stored, whether its days were drawn with it, and
-- the last day a fetch from the opening asked.
ALTER TABLE ibkr_trade_history ADD COLUMN cash_from_opening INTEGER NOT NULL DEFAULT 0 CHECK (cash_from_opening IN (0, 1));
ALTER TABLE ibkr_trade_history ADD COLUMN cash_drawn INTEGER NOT NULL DEFAULT 0 CHECK (cash_drawn IN (0, 1));
ALTER TABLE ibkr_trade_history ADD COLUMN cash_asked_through TEXT;
