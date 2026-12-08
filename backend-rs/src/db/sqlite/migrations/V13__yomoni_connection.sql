-- PostgreSQL V166__yomoni_connection: Yomoni Cognito refresh token, one row per family member.
CREATE TABLE yomoni_connection (
    member_id INTEGER PRIMARY KEY REFERENCES family_member(id) ON DELETE CASCADE,
    refresh_token TEXT NOT NULL,
    revision TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'CONNECTED' CHECK (status IN ('CONNECTED', 'ERROR', 'REAUTH_REQUIRED')),
    last_synced_at TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'))
);

-- Fences an in-flight sign-in, including a member who has no stored session yet.
CREATE TABLE yomoni_connect_attempt (
    member_id INTEGER PRIMARY KEY REFERENCES family_member(id) ON DELETE CASCADE,
    nonce TEXT NOT NULL
);
