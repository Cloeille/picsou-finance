-- Share splits (SQLite counterpart: V28__price_split.sql).
--
-- The splits Yahoo publishes for a ticker, a reverse split included (numerator 1, denominator 25
-- for 1-for-25). Yahoo adjusts its past prices for them, while a ledger keeps the quantities as
-- they were traded. Yahoo files a spin-off here too (1100 for 1000, say): its price is adjusted, its
-- share count is not. doubtful: Yahoo has since given another ratio for the event, left it out of
-- missed_reads readings in a row that covered its date, or listed instead one that may replace it.
-- read_on: the day of the last reading that covered it or cast doubt on it, so that two readings of
-- one day count once.
CREATE TABLE IF NOT EXISTS price_split (
    id           BIGSERIAL      PRIMARY KEY,
    ticker       VARCHAR(30)    NOT NULL,
    ex_date      DATE           NOT NULL,
    numerator    NUMERIC(20, 8) NOT NULL,
    denominator  NUMERIC(20, 8) NOT NULL,
    doubtful     BOOLEAN        NOT NULL DEFAULT FALSE,
    missed_reads INTEGER        NOT NULL DEFAULT 0,
    read_on      DATE           NOT NULL,
    created_at   TIMESTAMPTZ    NOT NULL DEFAULT NOW(),
    CONSTRAINT uk_price_split_ticker_ex_date UNIQUE (ticker, ex_date)
);

-- What was asked for each ticker, so "no split" is told from "never asked": every split from
-- checked_from to checked_at is known. Both are null until a first reading succeeds. last_pass_at:
-- when the weekly pass last asked for the whole period, answered or not. The price backfill, which
-- often asks for a few days only, leaves it alone.
CREATE TABLE IF NOT EXISTS price_split_check (
    ticker       VARCHAR(30) PRIMARY KEY,
    checked_from DATE,
    checked_at   TIMESTAMPTZ,
    last_pass_at TIMESTAMPTZ
);
