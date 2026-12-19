-- AMEX remembers the login and password a member opted to store (encrypted with
-- CryptoEncryption), so the sync can log in again by itself when the session has expired. The
-- column already exists; the CHECK only listed the banks that keep stored credentials.
ALTER TABLE sidecar_session DROP CONSTRAINT ck_sidecar_session_credentials;
ALTER TABLE sidecar_session ADD CONSTRAINT ck_sidecar_session_credentials
    CHECK (encrypted_credentials IS NULL
        OR bank IN ('AMEX', 'BANQUE_POPULAIRE', 'BOURSO', 'CAISSE_EPARGNE', 'CIC', 'CMES', 'CORUM'));
