CREATE TABLE yomoni_connection (
    member_id INTEGER PRIMARY KEY REFERENCES family_member(id) ON DELETE CASCADE,
    refresh_token TEXT NOT NULL,
    revision TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('CONNECTED', 'REAUTH_REQUIRED'))
);
