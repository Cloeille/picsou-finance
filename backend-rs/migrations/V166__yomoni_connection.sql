-- V166: Yomoni Cognito refresh token, one row per family member.
--
-- The encrypted refresh token mints short-lived ID tokens for unattended syncs.
-- revision fences concurrent syncs against reconnects and disconnects.

CREATE TABLE yomoni_connection (
    member_id       BIGINT        PRIMARY KEY REFERENCES family_member(id) ON DELETE CASCADE,
    refresh_token   TEXT          NOT NULL,
    revision        TEXT          NOT NULL,
    status          VARCHAR(20)   NOT NULL DEFAULT 'CONNECTED'
        CHECK (status IN ('CONNECTED', 'ERROR', 'REAUTH_REQUIRED')),
    last_synced_at  TIMESTAMPTZ,
    created_at      TIMESTAMPTZ   NOT NULL DEFAULT NOW(),
    updated_at      TIMESTAMPTZ   NOT NULL DEFAULT NOW()
);

-- Fences an in-flight sign-in, including a member who has no stored session yet.
CREATE TABLE yomoni_connect_attempt (
    member_id BIGINT PRIMARY KEY REFERENCES family_member(id) ON DELETE CASCADE,
    nonce TEXT NOT NULL
);
