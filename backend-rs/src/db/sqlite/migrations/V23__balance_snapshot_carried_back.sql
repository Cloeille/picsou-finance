-- PostgreSQL V176__balance_snapshot_carried_back: marks the points written for the days before a
-- property or a loan was added (#1490); only these are deleted and written again on each save.
ALTER TABLE balance_snapshot ADD COLUMN carried_back INTEGER NOT NULL DEFAULT 0 CHECK (carried_back IN (0, 1));
