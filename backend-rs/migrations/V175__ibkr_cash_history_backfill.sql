-- IBKR cash history backfill (SQLite counterpart: V22__ibkr_cash_history_backfill.sql).
--
-- An account whose trade history was imported before the day-by-day cash was stored (V169) has
-- its cash only from the week before its first sync after it, and its past days were drawn
-- without it. cash_from_opening: the history was fetched from the account's opening since, so
-- every day's cash is stored; until then the next import asks from the opening, once.
-- cash_drawn: the days already drawn were drawn again with that cash. cash_asked_through: the last
-- day a fetch from the opening asked; one that did not bring two days of cash is asked again only
-- once two days are stored, the last one later than it. A reconnection deletes the row, so all
-- three start over.
ALTER TABLE ibkr_trade_history ADD COLUMN cash_from_opening BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE ibkr_trade_history ADD COLUMN cash_drawn BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE ibkr_trade_history ADD COLUMN cash_asked_through DATE;
