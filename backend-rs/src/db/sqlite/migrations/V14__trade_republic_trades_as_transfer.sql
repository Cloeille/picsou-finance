-- V14: Book Trade Republic trade cash legs as TRANSFER (`investissement`) instead of EXPENSE
-- (`investissement-titres`). Mirrors PostgreSQL V167.
--
-- 1. Reclassifies auto-categorized TR Cash `_cash` TRADING rows still pointing at the member's
--    `investissement-titres` category to that member's active `investissement` (TRANSFER)
--    category. Rows with `is_manual = 1` or `category_manual = 1` are preserved, and members
--    without an active `investissement` TRANSFER category are left untouched.
-- 2. Deletes the unused `investissement-titres` category only when nothing references it
--    (transactions, AI suggestions, budgets, categorization rules, recurring series, or child
--    categories).

UPDATE "transaction"
SET category_id = (
    SELECT target_cat.id
    FROM account a
    JOIN category target_cat ON target_cat.member_id = a.member_id
    WHERE a.id = "transaction".account_id
      AND target_cat.slug = 'investissement'
      AND target_cat.kind = 'TRANSFER'
      AND target_cat.archived = 0
    LIMIT 1
)
WHERE is_manual = 0
  AND category_manual = 0
  AND UPPER(category) = 'TRADING'
  AND external_id LIKE '%\_cash' ESCAPE '\'
  AND EXISTS (
      SELECT 1
      FROM account a
      JOIN category old_cat ON old_cat.id = "transaction".category_id
      JOIN category target_cat ON target_cat.member_id = a.member_id
      WHERE a.id = "transaction".account_id
        AND a.provider = 'Trade Republic'
        AND a.type = 'CHECKING'
        AND old_cat.member_id = a.member_id
        AND old_cat.slug = 'investissement-titres'
        AND target_cat.slug = 'investissement'
        AND target_cat.kind = 'TRANSFER'
        AND target_cat.archived = 0
  );

DELETE FROM category
WHERE slug = 'investissement-titres'
  AND NOT EXISTS (
      SELECT 1 FROM "transaction" t
      WHERE t.category_id = category.id
         OR t.ai_suggested_category_id = category.id
  )
  AND NOT EXISTS (
      SELECT 1 FROM budget b
      WHERE b.category_id = category.id
  )
  AND NOT EXISTS (
      SELECT 1 FROM categorization_rule r
      WHERE r.category_id = category.id
  )
  AND NOT EXISTS (
      SELECT 1 FROM recurring_series rs
      WHERE rs.category_id = category.id
  )
  AND NOT EXISTS (
      SELECT 1 FROM category child
      WHERE child.parent_id = category.id
  );
