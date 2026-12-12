-- V167: Book Trade Republic trade cash legs as TRANSFER (`investissement`) instead of EXPENSE
-- (`investissement-titres`), matching their mirrored `_inv` investment leg.
--
-- Previously, importing Trade Republic TRADING rows created an on-demand `investissement-titres`
-- EXPENSE category and booked `_cash` legs under it. That counted securities purchases as
-- spending and sales as income, inflating budget expenses and skewing cashflow.
--
-- This data migration:
-- 1. Reclassifies auto-categorized TR Cash `_cash` TRADING rows still pointing at the member's
--    `investissement-titres` category to that member's active `investissement` (TRANSFER)
--    category. Rows with `is_manual = TRUE` or `category_manual = TRUE` are preserved, and
--    members without an active `investissement` TRANSFER category are left untouched.
-- 2. Deletes the unused `investissement-titres` category only when nothing references it
--    (transactions, AI suggestions, budgets, categorization rules, recurring series, or child
--    categories).

UPDATE "transaction" t
SET category_id = target_cat.id
FROM account a,
     category old_cat,
     category target_cat
WHERE a.id = t.account_id
  AND a.provider = 'Trade Republic'
  AND a.type = 'CHECKING'::account_type
  AND t.is_manual = FALSE
  AND t.category_manual = FALSE
  AND UPPER(t.category) = 'TRADING'
  AND t.external_id LIKE '%\_cash' ESCAPE '\'
  AND old_cat.id = t.category_id
  AND old_cat.member_id = a.member_id
  AND old_cat.slug = 'investissement-titres'
  AND target_cat.member_id = a.member_id
  AND target_cat.slug = 'investissement'
  AND target_cat.kind = 'TRANSFER'::category_kind
  AND target_cat.archived = FALSE;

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
