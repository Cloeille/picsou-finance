- **American Express logs in through a Firefox you drive, without Camoufox.** Akamai refuses the login of
  the Camoufox/Playwright browser (#604). The `amex-auth` sidecar now runs a plain Firefox with no
  automation attached, shown through VNC, and reads the session from its profile once the dashboard
  is open; the sync path is unchanged. `/initiate` and `/complete` are removed in favour of
  `/remote/start`, `/remote/status`, `/remote/cancel`, `/remote/forget` and a WebSocket
  `/remote/view`. The image moves to the Python base plus Mozilla's current Firefox release (not
  Debian's ESR, not pinned to a version) and TigerVNC, with an `amex-profiles` volume on `/data`
  that keeps AMEX's trusted-device cookie. Xvnc has no TCP listener, and Xvnc and Firefox do not
  inherit the sidecar's environment. Firefox runs under a root-owned policy that disables DevTools,
  `about:config` and file dialogs and only allows the American Express domains. The sidecar
  process is non-dumpable, so another process of its user cannot read its key, and it sits on its
  own internal and egress networks (an Egress NetworkPolicy in Helm that only allows DNS and
  public HTTPS). One live login at a time (a second member retries after the first); the AMEX session lasts about 6 hours,
  after which a new login is needed. Removing the connection asks the sidecar to delete the
  profile; if that fails, the backend retries at startup and daily until it is gone. Reward
  points are not refreshed by the new login; follow-up in #1088.
