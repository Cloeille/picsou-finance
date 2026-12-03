# ADR: American Express login through a remote Firefox the member drives

> Date: 2026-11-26
> Status: ✅ Active

## Context

The `amex-auth` sidecar logged in with Camoufox driven by Playwright. Akamai Bot Manager now answers AMEX's login POST with a 403 for that browser, so the login fails before the password is checked (#604). Earlier fixes (a stealth Firefox, fingerprint spoofing) only moved the block.

A live spike on 2026-11-26 settled what Akamai accepts:

- A Firefox 160 with no automation attached (no Playwright, no Marionette, no remote debugging), driven by a person's own taps and keystrokes through VNC, reached `global.americanexpress.com/dashboard`, the 2FA code included.
- The cookies read from that Firefox profile then worked from a plain HTTP client: `/api/servicing/v1/member`, balances and transactions all answered 200.

So the login is what Akamai guards. Reading the data is not.

## Decision

The sidecar stops logging in. The card member does, in a real Firefox that runs in the sidecar and is shown in the Picsou page through VNC (noVNC). The sidecar starts `Xvnc` and `firefox --kiosk` with a persistent profile, relays the VNC bytes over an authenticated WebSocket, and detects the end of the login by reading the profile's files, never by talking to the browser. Then the existing httpx read path (`/accounts`) runs unchanged on the cookies it found.

- Routes: `POST /remote/start`, `GET /remote/status/{id}`, `POST /remote/cancel/{id}`, `POST /remote/forget`, WebSocket `/remote/view/{id}`. Same JSON shapes as the Desktop WebView bridge, so the backend and UI reuse the Desktop flow.
- Detection: `sessionstore-backups/recovery.jsonlz4` gives the selected tab's URL; the dashboard or overview on `global.americanexpress.com` means logged in. The cookies come from a copy of `cookies.sqlite` plus the session store; `GET /member` returning 200 proves them.
- `sessionState` keeps its format. `/initiate`, `/complete` and all Camoufox and Playwright code are deleted.
- The image moves from the `camoufox` base to the `python` base, plus Mozilla's current `firefox` release, `tigervnc-standalone-server` and fonts. Profiles live on a volume mounted on `/data`.

## Alternatives considered

### Keep Camoufox and fix the fingerprint

- **Pros**: no change for the member, the login stays automatic.
- **Cons**: this is the arms race that already lost. Akamai blocks the automation signals, not one fingerprint. A fix works until the next Akamai update.

### Import the cookies from the member's own browser

- **Pros**: no browser in the sidecar.
- **Cons**: the member must export session cookies by hand, with developer tools or an extension, and on a phone that is not realistic. It also teaches users to paste credentials-grade secrets into a form.

### A TLS-impersonating HTTP client replaying the login

- **Pros**: light, no browser.
- **Cons**: Akamai scores the login's sensor data as well as the TLS fingerprint. It would mean reproducing its obfuscated JavaScript and tracking every change. It is the same arms race at a lower level, and the password would pass through code that tries to look human.

### A remote browser the member drives, over VNC (chosen)

- **Pros**: proven by the spike; nothing automated is attached, so there is nothing to detect; the member types the password into AMEX's own page; the profile keeps AMEX's trusted-device cookie, so 2FA is usually skipped next time.
- **Cons**: the login is no longer silent: a person must be there. Each attempt costs a Firefox and an Xvnc. The browser image grows.

## Reasoning

The only approach with evidence that Akamai lets it through is a real, unautomated Firefox. The spike showed the read path needs no browser at all, so the browser is used for the one step that needs it and stopped right after.

Detecting the login from files, not through an automation protocol, is what keeps the browser clean. Marionette or remote debugging would be a protocol Akamai could look for; the session store and the cookie database are files Firefox writes anyway.

## Trade-offs accepted

- A login needs the member's attention, on a screen shared by VNC. On a phone this needs a viewer built for it (keyboard, scroll buttons, no resize on keyboard open).
- One live attempt per member and 2 in total, each about 500 MB.
- The AMEX session lasts about 6 hours. A scheduled sync after that cannot renew it alone: the member logs in again.
- The profile on the volume holds live session cookies. It is `0700`, per member, and deleted when the member removes the connection.
- The VNC socket has no VNC-level password (`SecurityTypes None`). It is a unix socket reachable only through the key-protected WebSocket; the sidecar's network must stay private.
- The image no longer ships Camoufox. It installs Mozilla's own Firefox release, keyed by Mozilla's signing-key fingerprint: Debian's ESR build left Akamai's sensor unvalidated (`_abck ~-1~`) and the login click was ignored, while the current release passed. The trade-off taken: it follows Mozilla's release channel, so a future release can change the fingerprint again.

## Consequences

- `services/amex-auth` is `main.py` (accounts), `remote.py`, `display.py`, `firefox_profile.py` and `session.py`. The Camoufox-only tests are removed; new tests cover detection, lifecycle and the WebSocket without starting a browser.
- `docker/docker-compose.yml` builds `amex-auth` on `sidecar-python` and adds the `amex-profiles` volume; the Helm chart gets a persistent volume on `/data` and `fsGroup`.
- `amex-auth` is on the `python` base but stays out of the desktop bundle (`DESKTOP_EXCLUDED_SERVICES` in `.github/scripts/sidecars.py`), because the desktop serves AMEX through its WebView bridge and does not ship Firefox or Xvnc.
- `websockets` is pinned in `services/amex-auth/requirements.txt` and installed in this image only; the shared base stays free of it.
- The backend and the frontend get the remote-view path in separate changes, per the contract: backend relay and routes, noVNC component.
