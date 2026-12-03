- **American Express logs in through a Firefox you drive, without Camoufox.** Akamai refuses the login of
  the Camoufox/Playwright browser (#604). The `amex-auth` sidecar now runs a plain Firefox with no
  automation attached, shown through VNC, and reads the session from its profile once the dashboard
  is open; the sync path is unchanged. `/initiate` and `/complete` are removed in favour of
  `/remote/start`, `/remote/status`, `/remote/cancel`, `/remote/forget` and a WebSocket
  `/remote/view`. The image moves to the Python base plus Mozilla's Firefox and TigerVNC, with an
  `amex-profiles` volume on `/data` that keeps AMEX's trusted-device cookie. One live login per member;
  the AMEX session lasts about 6 hours, after which a new login is needed.
