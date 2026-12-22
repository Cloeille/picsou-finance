-- Cascade revolut_session rows when their owning family_member is deleted, matching every
-- other member-owned table (SQLite counterpart:
-- backend-rs/src/db/sqlite/migrations/V8__revolut_session_member_cascade.sql).
ALTER TABLE revolut_session DROP CONSTRAINT IF EXISTS revolut_session_member_id_fkey;
ALTER TABLE revolut_session ADD CONSTRAINT revolut_session_member_id_fkey
    FOREIGN KEY (member_id) REFERENCES family_member(id) ON DELETE CASCADE;
