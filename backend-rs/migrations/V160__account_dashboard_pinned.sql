-- Display-only dashboard pin, per member: the pinned accounts get a card on the dashboard.
--
-- Like list_collapsed, it changes nothing but the view: a pinned account stays in every total,
-- budget and chart. Absence of a row, or FALSE, means not pinned (SQLite counterpart:
-- backend-rs/src/db/sqlite/migrations/V7__account_dashboard_pinned.sql).
ALTER TABLE account_display_pref ADD COLUMN IF NOT EXISTS dashboard_pinned BOOLEAN NOT NULL DEFAULT FALSE;
