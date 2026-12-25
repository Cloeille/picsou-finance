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

- Routes: `POST /remote/start`, `GET /remote/status/{id}`, `POST /remote/cancel/{id}`, `POST /remote/forget`, `POST /remote/reconcile`, WebSocket `/remote/view/{id}`. Same JSON shapes as the Desktop WebView bridge, so the backend and UI reuse the Desktop flow.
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
- One live attempt per member and 1 in total, about 500 MB each: two would not fit the 1g/1Gi container limit.
- The AMEX session lasts about 6 hours. A scheduled sync after that cannot renew it alone: the member logs in again.
- The profile on the volume holds live session cookies. It is `0700` and per member. Removing the
connection asks the sidecar to delete it with `/remote/forget`: the backend logs a failure (status
or unreachable) and still removes the connection, and the sidecar raises an error (HTTP 500) when
the directory cannot be deleted rather than hiding it. The deletion then converges through an
idempotent reconcile, with no queue and no migration: 30 seconds after startup and every 24 hours,
the backend sends `POST /remote/reconcile` with the profile keys of the members that still have an
AMEX session, and the sidecar deletes every other profile directory. It skips a profile with a live
attempt or a start or stop in flight, and any directory touched within the last 600 s (a login in
progress for a member whose session row is not written yet). If the backend cannot list the sessions
it sends nothing, since an empty list by mistake would delete every profile. A later login reuses a
kept profile and keeps its cookies; it does not delete them. So a profile whose `forget` failed is
only deleted if its member stays disconnected until the next reconcile: a member who reconnects first
keeps the old profile. Marking the deletion as pending would need a migration, which this change
does not add.
- A member's Firefox shares one UID with every other member's Firefox and with the sidecar (`amex`),
  so the profiles are only separated by directory modes, which that UID can read. The boundary is
  what the browser lets the member reach, not the kernel. A member who got DevTools, `about:config`,
  `about:profiles`, an add-on page, or a `file://` URL could read the other profiles'
  `cookies.sqlite`. The image therefore ships a root-owned, read-only
  `/etc/firefox/policies/policies.json` (`services/amex-auth/firefox-policies.json`) that disables
  DevTools and file selection dialogs, blocks `about:config`, `about:profiles`, `about:addons` and
  `about:support`, and filters websites through an allow-list (`Block: ["<all_urls>"]`, exceptions
  `americanexpress.com` and `*.americanexpress.com`), so `file://`, internal addresses and other sites
  are refused (top-level navigations only, subresources are not filtered). The `amex` user cannot edit it. This is hardening on a browser, not isolation: a
  Firefox vulnerability or a policy gap would still cross it. One UID per live attempt would be the
  next step if members stop trusting each other.
- Xvnc and Firefox start with an explicit environment allowlist (`HOME`, `PATH`, `LANG`, `LC_ALL`,
  `TZ`, `DISPLAY`, `MOZ_*`, `XDG_*`), not the sidecar's: `APP_SIDECAR_API_KEY` would otherwise sit
  in `/proc/<pid>/environ`, readable by every process of that UID.
  uvicorn itself also clears its dumpable flag at startup (`prctl(PR_SET_DUMPABLE, 0)` through
  `ctypes`, `services/base/picsou_sidecar/remote_browser/hardening.py`, Linux only, a no-op elsewhere): `/proc/<pid>/environ`
  of the sidecar is then root-owned, so a Firefox of the same UID cannot read the key. It needs no
  capability, so it holds with `cap_drop: ALL` and `no-new-privileges`. `execve` resets the flag,
  which is why Firefox and Xvnc stay dumpable but carry no secret.
- Outbound traffic is only limited by the WebsiteFilter above, which covers top-level navigations
  in Firefox. Under Docker Compose the `amex-egress` network is an ordinary bridge: a Firefox
  that escaped the policy, or a subresource request, could reach the LAN, the host and a cloud
  metadata address. Compose has no egress filter of its own (`internal: true` cuts all outbound
  traffic, AMEX included), so the Compose files do not enforce one. The other sidecars
  (`fortuneo-auth`) have the same open egress network. The Helm chart does enforce it: the
  `amex-auth` NetworkPolicy (`networkPolicy.amexEgress`) allows DNS and public HTTPS only and
  blocks private, link-local, CGNAT and loopback ranges. A Compose operator who wants the same
  limit adds host firewall rules for the `amex-egress` subnet (`DOCKER-USER` chain), which
  Picsou cannot ship because the subnet and the firewall tool are the host's. This is the
  accepted gap on Compose, next to the browser hardening it backs up.
- A shared-memory limit applies: Firefox needs more than Docker's 64 MB `/dev/shm`, so Compose
  sets `shm_size: 512m` on `amex-auth` and the chart mounts an in-memory `emptyDir` on `/dev/shm`
  (`sidecars.amex-auth.shm.sizeLimit`, 512Mi). Both count against the 1g container memory limit.
- The VNC server has no VNC-level password (`SecurityTypes None`), so it must not be reachable
  except through the key-protected WebSocket. Xvnc runs with `-rfbport -1` (no TCP listener at all;
  `0` is not "off") and `-nolisten tcp`, and listens on a unix socket `0600` inside a per-attempt
  `mkdtemp` directory (`0700`) under the temp dir. In a running container (Xvnc and Firefox up, as
  the `amex` user), `/proc/net/tcp` and `/proc/net/tcp6` list no LISTEN socket (the image has no
  `ss`). The sidecar's network must still stay private.
- The image no longer ships Camoufox. It installs Mozilla's current Firefox release (the `firefox`
  package of `packages.mozilla.org`, not Debian's `firefox-esr`, and not pinned to a version), keyed
  by Mozilla's signing-key fingerprint: the ESR build left Akamai's sensor unvalidated (`_abck
  ~-1~`) and the login click was ignored, while the current release passed. The trade-off taken:
  each image build follows Mozilla's release channel, so a future release can change the fingerprint
  again.

## Consequences

- `services/amex-auth` is `main.py` (accounts), `remote.py`, `display.py`, `firefox_profile.py` and `session.py`. The Camoufox-only tests are removed; new tests cover detection, lifecycle and the WebSocket without starting a browser.
- `docker/docker-compose.yml` builds `amex-auth` on `sidecar-python` and adds the `amex-profiles` volume; the Helm chart gets a persistent volume on `/data` and `fsGroup`.
- `amex-auth` is on the `python` base but stays out of the desktop bundle (`DESKTOP_EXCLUDED_SERVICES` in `.github/scripts/sidecars.py`), because the desktop serves AMEX through its WebView bridge and does not ship Firefox or Xvnc.
- `websockets` is pinned in `services/amex-auth/requirements.txt` and installed in this image only; the shared base stays free of it.
- The backend and the frontend get the remote-view path in separate changes, per the contract: backend relay and routes, noVNC component.
