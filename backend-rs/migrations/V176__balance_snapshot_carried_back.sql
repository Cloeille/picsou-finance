-- Marks the points written for the days before a property or a loan was added (#1490): its
-- purchase price from its purchase date, its remaining capital at each instalment. Saving the
-- property or the loan deletes the marked points and writes them again, so a corrected date or
-- schedule moves them; an unmarked row (typed, synced, imported, the daily snapshot) is never
-- touched. Existing rows keep FALSE.
-- SQLite counterpart: backend-rs/src/db/sqlite/migrations/V23__balance_snapshot_carried_back.sql.
ALTER TABLE balance_snapshot ADD COLUMN carried_back BOOLEAN NOT NULL DEFAULT FALSE;
