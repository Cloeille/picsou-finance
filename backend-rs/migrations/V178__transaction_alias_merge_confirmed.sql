-- Distinguishes identifiers the member explicitly approved as naming the same movement (manual
-- duplicate merge or import-conflict MERGE) from ordinary alias history. Sync may ignore a line
-- reusing an explicitly merged identifier beside the row's current identifier without reopening
-- review; an unconfirmed identifier collision stays in transaction_import_conflict.
ALTER TABLE transaction_external_id_alias
    ADD COLUMN IF NOT EXISTS merge_confirmed BOOLEAN NOT NULL DEFAULT FALSE;

-- Existing aliases that are not the row's current identifier came from explicit relabels/merges
-- before this flag existed; the current identifier itself is already matched directly.
UPDATE transaction_external_id_alias a
SET merge_confirmed = TRUE
WHERE EXISTS (
    SELECT 1 FROM "transaction" t
    WHERE t.id = a.transaction_id
      AND t.external_id IS DISTINCT FROM a.external_id
);
