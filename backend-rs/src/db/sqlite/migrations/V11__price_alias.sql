-- A line without a price of its own follows another instrument's price (PostgreSQL
-- V164__price_alias).
CREATE TABLE IF NOT EXISTS price_alias (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    member_id INTEGER NOT NULL,
    ticker TEXT NOT NULL,
    target TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    CONSTRAINT uk_price_alias_member_ticker UNIQUE (member_id, ticker),
    CONSTRAINT ck_price_alias_not_itself CHECK (ticker <> target),
    CONSTRAINT price_alias_member_id_fkey FOREIGN KEY (member_id) REFERENCES family_member(id) ON DELETE CASCADE
);
