-- Revolut no longer takes a phone number and passcode: the member signs in through a remote
-- browser (server/Docker) or the Desktop WebView, and the sidecar keeps no login to replay.
-- Stored credentials are dead weight that would sit encrypted in the database for nothing, so
-- forget them. The columns stay (dropping them is a later change).
-- SQLite counterpart: backend-rs/src/db/sqlite/migrations/V25__revolut_forget_stored_credentials.sql.
UPDATE revolut_session SET credentials_enc = NULL, remember_credentials = FALSE;
