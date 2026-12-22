-- Cascade revolut_session rows when their owning family_member is deleted
-- (PostgreSQL V161__revolut_session_member_cascade).
CREATE TABLE revolut_session_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    member_id INTEGER NOT NULL,
    expires_at TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    credentials_enc TEXT,
    remember_credentials INTEGER NOT NULL DEFAULT 0 CHECK (remember_credentials IN (0, 1)),
    last_synced_at TEXT,
    CONSTRAINT revolut_session_member_id_fkey FOREIGN KEY (member_id) REFERENCES family_member(id) ON DELETE CASCADE
);

INSERT INTO revolut_session_new (
    id, member_id, expires_at, created_at, updated_at,
    credentials_enc, remember_credentials, last_synced_at
)
SELECT
    id, member_id, expires_at, created_at, updated_at,
    credentials_enc, remember_credentials, last_synced_at
FROM revolut_session;

DROP TABLE revolut_session;
ALTER TABLE revolut_session_new RENAME TO revolut_session;
