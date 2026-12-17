-- Only a completed success proves an import. A validated session may only
-- have refreshed its token. Leave unknown historical dates empty.
ALTER TABLE sidecar_session ADD COLUMN IF NOT EXISTS last_successful_sync_at TIMESTAMPTZ;
UPDATE sidecar_session
SET last_successful_sync_at = last_sync_completed_at
WHERE sync_status = 'SUCCESS' AND last_successful_sync_at IS NULL;

ALTER TABLE lbp_session ADD COLUMN IF NOT EXISTS last_successful_sync_at TIMESTAMPTZ;
UPDATE lbp_session
SET last_successful_sync_at = last_sync_completed_at
WHERE sync_status = 'SUCCESS' AND last_successful_sync_at IS NULL;
