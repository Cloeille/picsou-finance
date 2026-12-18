- **Revolut signs in through a real Firefox you drive (Docker and server installs).** The
  `revolut-auth` sidecar no longer fills the phone and passcode itself, so Revolut stops showing an
  hCaptcha puzzle. Press "Sign in to Revolut", sign in in the browser shown in Picsou and approve in the
  Revolut app: the accounts are read as soon as you are in, and the browser closes. A Revolut session
  cannot outlive you, so the daily unattended sync no longer calls the sidecar. Picsou Desktop is unchanged.
