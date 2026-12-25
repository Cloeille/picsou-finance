-- PostgreSQL V183__price_split: the splits Yahoo publishes for a ticker, and what was asked for
-- each ticker, so "no split" is told from "never asked".
CREATE TABLE IF NOT EXISTS price_split (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ticker TEXT NOT NULL,
    ex_date TEXT NOT NULL,
    numerator TEXT NOT NULL,
    denominator TEXT NOT NULL,
    doubtful INTEGER NOT NULL DEFAULT 0 CHECK (doubtful IN (0, 1)),
    missed_reads INTEGER NOT NULL DEFAULT 0,
    read_on TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    CONSTRAINT uk_price_split_ticker_ex_date UNIQUE (ticker, ex_date)
);

CREATE TABLE IF NOT EXISTS price_split_check (
    ticker TEXT PRIMARY KEY,
    checked_from TEXT,
    checked_at TEXT,
    last_pass_at TEXT
);
