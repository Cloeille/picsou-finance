-- V119 widened account_holding.ticker to VARCHAR(100) (for Finary RealT property tokens and
-- long instrument slugs), but downstream ticker-keyed tables stayed VARCHAR(30). On PostgreSQL,
-- classifying such a holding failed with HTTP 500 (SQLSTATE 22001) and weekly security profile,
-- dividend, and logo refresh jobs failed to persist and repeatedly consumed batch slots.
-- Widening VARCHAR(30) to VARCHAR(100) is a metadata-only change in PostgreSQL.
ALTER TABLE holding_classification
    ALTER COLUMN ticker TYPE VARCHAR(100);

ALTER TABLE security_profile
    ALTER COLUMN ticker TYPE VARCHAR(100);

ALTER TABLE dividend_source
    ALTER COLUMN ticker TYPE VARCHAR(100);

ALTER TABLE instrument_logo
    ALTER COLUMN ticker TYPE VARCHAR(100);

ALTER TABLE price_snapshot
    ALTER COLUMN ticker TYPE VARCHAR(100);
