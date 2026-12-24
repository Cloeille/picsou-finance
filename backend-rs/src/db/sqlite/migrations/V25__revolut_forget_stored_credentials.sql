-- PostgreSQL V178__revolut_forget_stored_credentials: Revolut no longer takes a phone number and
-- passcode (remote browser or Desktop WebView login), so the stored credentials are forgotten.
-- The columns stay.
UPDATE revolut_session SET credentials_enc = NULL, remember_credentials = 0;
