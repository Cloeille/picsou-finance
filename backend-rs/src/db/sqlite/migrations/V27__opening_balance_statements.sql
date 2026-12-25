-- The balance typed when a manual cash account was added is its first statement (PostgreSQL counterpart:
-- V180__opening_balance_statements.sql).
--
-- `opening` marks the balance a manual cash account was added with: its first statement, and the one
-- the days before lead up to, as any other statement hides them. It is CORRECTED once the member
-- types another figure over the one GIVEN, which a file that brings its own then leaves alone.
--
-- It was stored as a DERIVED point, which the first transaction replaced by the sum of the
-- transactions. Accounts added from now on have the statement; this gives it to those whose balance
-- still stands, the ones with no transaction. The balance may have been typed again before such a
-- figure was a statement, so the point is the first day of the newest run of equal ones: the last
-- point in a foreign currency, whose value in euros moves every day.
-- Accounts a source created (external_account_id) follow that source, a loan its schedule.
ALTER TABLE balance_snapshot ADD COLUMN opening TEXT CHECK (opening IN ('GIVEN', 'CORRECTED'));

UPDATE balance_snapshot
SET source = 'MANUAL',
    opening = 'GIVEN',
    native_balance = a.current_balance,
    statement_entered_at = a.created_at
FROM account a
WHERE a.id = balance_snapshot.account_id
  AND a.is_manual = 1
  AND a.external_account_id IS NULL
  AND dec_cmp(a.current_balance, '0') <> 0
  AND a.type IN ('CHECKING', 'SAVINGS', 'LIVRET_A', 'LDDS', 'LEP', 'LIVRET_JEUNE', 'PEL', 'CEL', 'CREDIT_CARD', 'OTHER')
  AND NOT EXISTS (SELECT 1 FROM "transaction" t WHERE t.account_id = a.id)
  AND NOT EXISTS (
      SELECT 1 FROM balance_snapshot m WHERE m.account_id = a.id AND m.source = 'MANUAL')
  AND NOT EXISTS (
      SELECT 1 FROM balance_snapshot later
      WHERE later.account_id = a.id AND later.date > balance_snapshot.date
        AND dec_cmp(later.balance, balance_snapshot.balance) <> 0)
  AND COALESCE(dec_cmp(balance_snapshot.balance, (
      SELECT before.balance FROM balance_snapshot before
      WHERE before.account_id = a.id AND before.date < balance_snapshot.date
      ORDER BY before.date DESC LIMIT 1)), 1) <> 0;

-- The bank's last point becomes a statement when its account is taken over (it keeps the bank's id).
-- Nobody typed it: only a statement the member typed says when. Readers fall back on created_at.
UPDATE balance_snapshot SET statement_entered_at = NULL
WHERE source = 'MANUAL'
  AND statement_entered_at = created_at
  AND account_id IN (SELECT id FROM account WHERE is_manual = 1 AND external_account_id IS NOT NULL);
