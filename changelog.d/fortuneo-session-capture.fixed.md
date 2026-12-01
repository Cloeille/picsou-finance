- **Fortuneo: the session saved at login is complete.** The connector saved the browser session
  as soon as the login request fired, before Fortuneo's answer had been stored, so the first
  account sync was rejected as an expired session right after a successful login. It now waits
  for that answer and for the session to settle, and restores it before the bank's page starts.
