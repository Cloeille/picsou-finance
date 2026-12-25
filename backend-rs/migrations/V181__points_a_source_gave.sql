-- A DERIVED point with a statement_entered_at is the balance a source gave that day: a rebuild of the
-- history keeps it, since no transaction leads to it. SQLite counterpart:
-- backend-rs/src/db/sqlite/migrations/V28__points_a_source_gave.sql.
--
-- This marks what Finary gave its cash accounts until now: the points written on their own day. A point
-- drawn from the transactions was written later. An account with a transaction entered by hand is left
-- out, for its points may come from that transaction. So are the zeros a history starts with: deleting
-- such a transaction left one. Only cash accounts are marked: what the others are worth does not follow
-- from their transactions.
UPDATE balance_snapshot s
SET statement_entered_at = s.created_at
FROM account a
WHERE a.id = s.account_id
  AND a.is_manual
  AND a.external_account_id LIKE 'finary!_%' ESCAPE '!'
  AND a.type IN ('CHECKING', 'SAVINGS', 'LIVRET_A', 'LDDS', 'LEP', 'LIVRET_JEUNE', 'PEL', 'CEL', 'CREDIT_CARD', 'OTHER')
  AND s.source = 'DERIVED'
  AND (s.created_at AT TIME ZONE 'UTC')::date <= s.date
  AND EXISTS (
      SELECT 1 FROM balance_snapshot b
      WHERE b.account_id = s.account_id AND b.date <= s.date AND b.balance <> 0)
  AND NOT EXISTS (SELECT 1 FROM "transaction" t WHERE t.account_id = a.id AND t.is_manual);
