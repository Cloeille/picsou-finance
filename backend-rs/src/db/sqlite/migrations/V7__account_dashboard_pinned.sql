-- The member's dashboard pin of an account, display-only (PostgreSQL V160__account_dashboard_pinned).
ALTER TABLE account_display_pref ADD COLUMN dashboard_pinned INTEGER NOT NULL DEFAULT 0 CHECK (dashboard_pinned IN (0, 1));
