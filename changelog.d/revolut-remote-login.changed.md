- **Revolut signs in through a real Firefox you drive (Docker and server installs).** The
  `revolut-auth` sidecar no longer fills the phone and passcode itself, so Revolut stops showing an
  hCaptcha puzzle. Press "Sign in to Revolut", sign in in the browser shown in Picsou and approve in the
  Revolut app: the accounts are read as soon as you are in, and the browser closes. Picsou no longer
  asks for or stores your Revolut phone number and passcode, and the ones already stored are deleted
  on upgrade. A Revolut session cannot outlive you, so the daily sync no longer contacts Revolut: it
  asks you to sign in again, and the Sync tab and "Sync all" send you to the Revolut sign-in too.
  `revolut-auth` is now isolated like `amex-auth`: its own internal network in Docker Compose, and a
  network policy in the Helm chart that allows only DNS and public HTTPS
  (`networkPolicy.revolutEgress`). Picsou Desktop is unchanged.
