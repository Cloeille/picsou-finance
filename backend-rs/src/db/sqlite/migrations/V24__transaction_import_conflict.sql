-- Unresolved La Banque Postale import identities, pending explicit member resolution.
CREATE TABLE IF NOT EXISTS transaction_import_conflict (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id INTEGER NOT NULL,
    external_id TEXT NOT NULL,
    date TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    amount TEXT NOT NULL,
    native_currency TEXT NOT NULL DEFAULT 'EUR',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    CONSTRAINT uk_transaction_import_conflict_account_external UNIQUE (account_id, external_id),
    CONSTRAINT fk_transaction_import_conflict_account FOREIGN KEY (account_id) REFERENCES account(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_transaction_import_conflict_account
    ON transaction_import_conflict(account_id);
