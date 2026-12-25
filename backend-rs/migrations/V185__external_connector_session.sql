-- Connectors that live outside the repository (#1264) keep their session in sidecar_session too,
-- under one bank value, EXTERNAL, whatever their number: connector_id says which connector, so
-- adding one never needs a migration. connector_url and connector_name say who the session was
-- opened with (the connector's URL, which holds no login, and the name its manifest gave): when either
-- changes, the session is set aside, never sent. Built-in banks keep connector_id = '' and neither.

ALTER TABLE sidecar_session ADD COLUMN connector_id VARCHAR(24) NOT NULL DEFAULT '';
ALTER TABLE sidecar_session ADD COLUMN connector_url VARCHAR(255);
ALTER TABLE sidecar_session ADD COLUMN connector_name VARCHAR(40);

-- One session per member and bank for the built-in banks, per member and connector for the
-- external ones. NOT NULL DEFAULT '' rather than NULL, so the existing rows stay unique.
ALTER TABLE sidecar_session DROP CONSTRAINT uq_sidecar_session_bank_member;
ALTER TABLE sidecar_session ADD CONSTRAINT uq_sidecar_session_bank_member
    UNIQUE (bank, connector_id, member_id);

ALTER TABLE sidecar_session ADD CONSTRAINT ck_sidecar_session_connector
    CHECK ((bank = 'EXTERNAL') = (connector_id <> '')
        AND (bank = 'EXTERNAL') = (connector_url IS NOT NULL)
        AND (bank = 'EXTERNAL') = (connector_name IS NOT NULL));

-- The bank and codes CHECKs are rebuilt from V184 with EXTERNAL added; the sidecar codes test
-- keeps them equal to SidecarBank. The per-bank column CHECKs (credentials, unsupported
-- contracts, region, skipped accounts, life ambiguity) list the banks they allow: EXTERNAL is in
-- none, so an external session stores no login and none of those columns.
ALTER TABLE sidecar_session DROP CONSTRAINT ck_sidecar_session_bank;
ALTER TABLE sidecar_session ADD CONSTRAINT ck_sidecar_session_bank
    CHECK (bank IN ('AMEX', 'AMUNDI', 'BANQUE_POPULAIRE', 'BNP', 'BOURSE_DIRECT', 'BOURSO',
                    'BRICKS', 'CAISSE_EPARGNE', 'CIC', 'CMES', 'CORUM', 'EXTERNAL',
                    'FORTUNEO', 'LINXEA',
                    'NATIXIS', 'PREMIERE_BRIQUE', 'SOCIETE_GENERALE', 'SOFIDY', 'TRADE_REPUBLIC'));

-- The codes each bank may store; the sidecar codes test keeps them equal to SidecarBank.
ALTER TABLE sidecar_session DROP CONSTRAINT ck_sidecar_session_last_sync_error;
ALTER TABLE sidecar_session ADD CONSTRAINT ck_sidecar_session_last_sync_error
    CHECK (
        last_sync_error IS NULL
        OR (bank = 'AMEX' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'INVALID_OTP', 'AUTH_ATTEMPT_EXPIRED',
            'SESSION_EXPIRED', 'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA',
            'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'AMUNDI' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'CAPTCHA_BLOCKED', 'INVALID_OTP',
            'APP_VALIDATION_TIMEOUT', 'AUTH_ATTEMPT_EXPIRED', 'SESSION_EXPIRED',
            'PORTFOLIO_INCOMPLETE', 'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA',
            'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'BANQUE_POPULAIRE' AND last_sync_error IN (
            'SESSION_EXPIRED', 'INVALID_SESSION_STATE', 'INVALID_CREDENTIALS',
            'KEYPAD_EXPIRED', 'INVALID_POSITIONS', 'KEYPAD_CHANGED',
            'APP_VALIDATION_TIMEOUT', 'AUTH_ATTEMPT_EXPIRED', 'UPSTREAM_FORMAT_CHANGED',
            'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'BNP' AND last_sync_error IN (
            'SESSION_EXPIRED', 'INVALID_SESSION_STATE', 'INVALID_CREDENTIALS',
            'KEYPAD_EXPIRED', 'INVALID_POSITIONS', 'KEYPAD_CHANGED',
            'MFA_TYPE_UNSUPPORTED', 'INVALID_OTP', 'APP_VALIDATION_TIMEOUT',
            'AUTH_ATTEMPT_EXPIRED', 'RATE_LIMITED', 'ACTION_REQUIRED',
            'PORTFOLIO_INCOMPLETE', 'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA',
            'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'BOURSE_DIRECT' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'INVALID_OTP', 'AUTH_ATTEMPT_EXPIRED',
            'SESSION_EXPIRED', 'PORTFOLIO_INCOMPLETE', 'UPSTREAM_FORMAT_CHANGED',
            'INVALID_DATA', 'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'BOURSO' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'FRAUD_ACK_REQUIRED', 'IDENTITY_SELECTION_UNSUPPORTED',
            'MFA_TYPE_UNSUPPORTED', 'APP_VALIDATION_TIMEOUT', 'AUTH_ATTEMPT_EXPIRED',
            'SESSION_EXPIRED', 'PORTFOLIO_INCOMPLETE', 'UPSTREAM_FORMAT_CHANGED',
            'INVALID_DATA', 'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'BRICKS' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'INVALID_OTP', 'AUTH_ATTEMPT_EXPIRED',
            'SESSION_EXPIRED', 'CAPTCHA_BLOCKED', 'MFA_TYPE_UNSUPPORTED',
            'RATE_LIMITED', 'INVALID_SESSION_STATE', 'PORTFOLIO_INCOMPLETE',
            'UPSTREAM_FORMAT_CHANGED', 'UPSTREAM_UNAVAILABLE', 'INVALID_DATA',
            'INTERNAL_ERROR'))
        OR (bank = 'CAISSE_EPARGNE' AND last_sync_error IN (
            'SESSION_EXPIRED', 'INVALID_SESSION_STATE', 'INVALID_CREDENTIALS',
            'KEYPAD_EXPIRED', 'INVALID_POSITIONS', 'KEYPAD_CHANGED',
            'APP_VALIDATION_TIMEOUT', 'AUTH_ATTEMPT_EXPIRED', 'UPSTREAM_FORMAT_CHANGED',
            'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'CIC' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'ACTION_REQUIRED', 'MFA_TYPE_UNSUPPORTED',
            'INVALID_OTP', 'APP_VALIDATION_TIMEOUT', 'APP_VALIDATION_CANCELLED',
            'AUTH_ATTEMPT_EXPIRED', 'SESSION_EXPIRED', 'PORTFOLIO_INCOMPLETE',
            'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA', 'UPSTREAM_UNAVAILABLE',
            'INTERNAL_ERROR'))
        OR (bank = 'CMES' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'ACTION_REQUIRED', 'MFA_TYPE_UNSUPPORTED',
            'INVALID_OTP', 'APP_VALIDATION_TIMEOUT', 'APP_VALIDATION_CANCELLED',
            'AUTH_ATTEMPT_EXPIRED', 'SESSION_EXPIRED', 'PORTFOLIO_INCOMPLETE',
            'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA', 'UPSTREAM_UNAVAILABLE',
            'INTERNAL_ERROR'))
        OR (bank = 'CORUM' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'SESSION_EXPIRED', 'MULTIPLE_CONTRACTS',
            'PORTFOLIO_INCOMPLETE', 'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA',
            'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'EXTERNAL' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'INVALID_OTP', 'AUTH_ATTEMPT_EXPIRED',
            'APP_VALIDATION_TIMEOUT', 'APP_VALIDATION_CANCELLED', 'MFA_TYPE_UNSUPPORTED',
            'ACTION_REQUIRED', 'CAPTCHA_BLOCKED', 'RATE_LIMITED',
            'SESSION_EXPIRED', 'INVALID_SESSION_STATE', 'PORTFOLIO_INCOMPLETE',
            'UPSTREAM_FORMAT_CHANGED', 'UPSTREAM_UNAVAILABLE', 'INVALID_DATA',
            'INTERNAL_ERROR'))
        OR (bank = 'FORTUNEO' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'INVALID_OTP', 'AUTH_ATTEMPT_EXPIRED',
            'SESSION_EXPIRED', 'INVESTOR_PROFILE_REQUIRED', 'PORTFOLIO_INCOMPLETE',
            'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA', 'UPSTREAM_UNAVAILABLE',
            'INTERNAL_ERROR'))
        OR (bank = 'LINXEA' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'MFA_TYPE_UNSUPPORTED', 'INVALID_OTP',
            'RATE_LIMITED', 'AUTH_ATTEMPT_EXPIRED', 'SESSION_EXPIRED',
            'PORTFOLIO_INCOMPLETE', 'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA',
            'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'NATIXIS' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'MFA_TYPE_UNSUPPORTED', 'INVALID_OTP',
            'RATE_LIMITED', 'AUTH_ATTEMPT_EXPIRED', 'SESSION_EXPIRED',
            'PORTFOLIO_INCOMPLETE', 'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA',
            'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'PREMIERE_BRIQUE' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'SESSION_EXPIRED', 'CAPTCHA_BLOCKED',
            'RATE_LIMITED', 'INVALID_SESSION_STATE', 'PORTFOLIO_INCOMPLETE',
            'UPSTREAM_FORMAT_CHANGED', 'UPSTREAM_UNAVAILABLE', 'INVALID_DATA',
            'INTERNAL_ERROR'))
        OR (bank = 'SOCIETE_GENERALE' AND last_sync_error IN (
            'SESSION_EXPIRED', 'INVALID_SESSION_STATE', 'INVALID_CREDENTIALS',
            'KEYPAD_CHANGED', 'MFA_TYPE_UNSUPPORTED', 'APP_VALIDATION_TIMEOUT',
            'APP_VALIDATION_CANCELLED', 'AUTH_ATTEMPT_EXPIRED', 'RATE_LIMITED',
            'ACTION_REQUIRED', 'PORTFOLIO_INCOMPLETE', 'UPSTREAM_FORMAT_CHANGED',
            'INVALID_DATA', 'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
        OR (bank = 'SOFIDY' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'MFA_INVALID', 'FIRST_VISIT_PENDING',
            'EMAIL_UNREACHABLE', 'ACCOUNT_INACTIVE', 'RATE_LIMITED',
            'AUTH_ATTEMPT_EXPIRED', 'SESSION_EXPIRED', 'PORTFOLIO_INCOMPLETE',
            'UPSTREAM_FORMAT_CHANGED', 'INVALID_DATA', 'UPSTREAM_UNAVAILABLE',
            'INTERNAL_ERROR'))
        OR (bank = 'TRADE_REPUBLIC' AND last_sync_error IN (
            'INVALID_CREDENTIALS', 'INVALID_OTP', 'APP_VALIDATION_TIMEOUT',
            'APP_VALIDATION_CANCELLED', 'AUTH_ATTEMPT_EXPIRED', 'SESSION_EXPIRED',
            'INVALID_SESSION_STATE', 'RATE_LIMITED', 'UPSTREAM_FORMAT_CHANGED',
            'INVALID_DATA', 'UPSTREAM_UNAVAILABLE', 'INTERNAL_ERROR'))
    );
