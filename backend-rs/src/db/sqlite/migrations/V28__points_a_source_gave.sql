-- A DERIVED point with a statement_entered_at is the balance a source gave that day: a rebuild of the
-- history keeps it, since no transaction leads to it. PostgreSQL counterpart:
-- backend-rs/migrations/V181__points_a_source_gave.sql.
--
-- This marks what Finary gave its cash accounts until now: the points written on their own day. A point
-- drawn from the transactions was written later. An account with a transaction entered by hand is left
-- out, for its points may come from that transaction. So are the zeros a history starts with: deleting
-- such a transaction left one. Only cash accounts are marked: what the others are worth does not follow
-- from their transactions.
UPDATE balance_snapshot
SET statement_entered_at = created_at
WHERE source = 'DERIVED'
  AND substr(created_at, 1, 10) <= date
  AND EXISTS (
      SELECT 1 FROM balance_snapshot b
      WHERE b.account_id = balance_snapshot.account_id AND b.date <= balance_snapshot.date
        AND dec_cmp(b.balance, '0') <> 0)
  AND account_id IN (
      SELECT a.id FROM account a
      WHERE a.is_manual = 1
        AND a.external_account_id LIKE 'finary!_%' ESCAPE '!'
        AND a.type IN ('CHECKING', 'SAVINGS', 'LIVRET_A', 'LDDS', 'LEP', 'LIVRET_JEUNE', 'PEL', 'CEL', 'CREDIT_CARD', 'OTHER')
        AND NOT EXISTS (SELECT 1 FROM "transaction" t WHERE t.account_id = a.id AND t.is_manual = 1));
