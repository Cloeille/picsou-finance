-- Alternate provider/import identifiers for one transaction. A transaction keeps its Picsou id
-- and first external_id; identifiers from relabelled imports and manual duplicate merges are
-- recorded here.
CREATE TABLE IF NOT EXISTS transaction_external_id_alias (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id INTEGER NOT NULL,
    transaction_id INTEGER NOT NULL,
    external_id TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    CONSTRAINT uk_transaction_external_id_alias_account_external UNIQUE (account_id, external_id),
    CONSTRAINT fk_transaction_external_id_alias_account FOREIGN KEY (account_id) REFERENCES account(id) ON DELETE CASCADE,
    CONSTRAINT fk_transaction_external_id_alias_transaction FOREIGN KEY (transaction_id) REFERENCES "transaction"(id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_transaction_external_id_alias_transaction
    ON transaction_external_id_alias(transaction_id);

INSERT OR IGNORE INTO transaction_external_id_alias (account_id, transaction_id, external_id)
SELECT account_id, id, external_id
FROM "transaction"
WHERE external_id IS NOT NULL AND substr(external_id, 1, 4) = 'lbp_';
