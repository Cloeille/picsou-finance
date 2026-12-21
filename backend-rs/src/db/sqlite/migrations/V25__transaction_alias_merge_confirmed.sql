-- Distinguishes explicitly merged identifiers from ordinary alias history.
ALTER TABLE transaction_external_id_alias
    ADD COLUMN merge_confirmed INTEGER NOT NULL DEFAULT 0;

UPDATE transaction_external_id_alias
SET merge_confirmed = 1
WHERE EXISTS (
    SELECT 1 FROM "transaction" t
    WHERE t.id = transaction_external_id_alias.transaction_id
      AND t.external_id IS NOT transaction_external_id_alias.external_id
);
