-- A member can hold several Caisse d'Epargne and several Banque Populaire connections, one
-- sidecar_session row each (a row costs a real bank login, so there is no cap). Every other bank
-- keeps one session per member: its lookups return a single row and rely on this.
-- identifier_fingerprint is a keyed one-way tag of the connection's identifier (see
-- CryptoEncryption::fingerprint). It outlives a forgotten identifier, so signing in again with the
-- same identifier still replaces that connection. It never logs anyone in.
-- SQLite counterpart: backend-rs/src/db/sqlite/migrations/V14__bpce_multiple_sessions.sql.
ALTER TABLE sidecar_session DROP CONSTRAINT uq_sidecar_session_bank_member;

CREATE UNIQUE INDEX uq_sidecar_session_bank_member ON sidecar_session (bank, member_id)
    WHERE bank NOT IN ('CAISSE_EPARGNE', 'BANQUE_POPULAIRE');

ALTER TABLE sidecar_session ADD COLUMN identifier_fingerprint VARCHAR(64);

ALTER TABLE sidecar_session ADD CONSTRAINT ck_sidecar_session_identifier_fingerprint
    CHECK (identifier_fingerprint IS NULL OR bank IN ('BANQUE_POPULAIRE', 'CAISSE_EPARGNE'));
