- **American Express can log in again by itself (Docker and server installs, opt-in).** Tick
  "Automatic reconnection" in the AMEX panel and Picsou stores your login and password, encrypted with
  the instance key. When the session has expired, the `amex-auth` sidecar types them into the same
  Firefox profile over VNC, so AMEX still sees your trusted device. One attempt per sync; a refused
  password is wiped at once; a code request stops and waits for you. Not on Picsou Desktop.
