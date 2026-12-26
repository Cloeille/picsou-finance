# Feature: Admin instance-status alert

> Last updated: 2026-12-23

## Context

An install can drift from what the release expects without anyone noticing until a sync
fails. The typical case came with the shared sidecar base images
([ADR 2026-10-21](../decisions/2026-10-21-shared-sidecar-base-image.md)): every sidecar is
built `FROM sidecar-python`, `sidecar-chromium` or `sidecar-camoufox`. When that base is missing (custom Compose
file without the three build-only services, Compose older than v2.33, base not pulled), the
sidecar build fails, Compose aborts, and the old sidecar keeps running or none runs at all.
Self-hosters also have no in-app signal that a newer release exists. An admin now gets a
pop-up for both.

## How it works

`GET /api/admin/instance-status` (ADMIN only, through the `/api/admin/**` matcher) returns:

```json
{
  "currentVersion": "1.1.0",
  "update": { "latestVersion": "1.2.0", "releaseUrl": "https://github.com/Cloeille/picsou-finance/releases/tag/1.2.0" },
  "issues": [
    { "code": "SIDECAR_UNREACHABLE", "sidecar": "corum-auth", "expectedBase": "sidecar-chromium" },
    { "code": "SIDECAR_OUTDATED", "sidecar": "bourso-auth", "expectedBase": "sidecar-python" }
  ]
}
```

**Sidecar check.** The registry covers all seventeen authentication sidecars, including
`cic-auth` (CIC online banking), separately from `cmes-auth` (employee savings),
plus `banque-populaire-auth`, `lbp-auth` (La Banque Postale), `natixis-auth` (Natixis Interépargne)
and `bnp-auth` (BNP Paribas and Hello bank!).
Only sidecars the household uses are probed: one with at least one row in its session table,
including an expired session. Each in-use sidecar gets `GET /health` (2 s per probe, in
parallel, 3 s overall). CIC uses `app.sidecars.cic-auth.url` (`CIC_AUTH_URL`) and expects `sidecar-python`.
The session counts run one after another in the background under the same 3 s deadline (one
DB connection at a time): a sidecar whose count is not known by the deadline reports nothing,
since it is unknown whether the household uses it. Only one count run is in flight at a time
per backend: an interrupted database query keeps its connection after the response, so repeated
requests must not each start a new run. While a previous run is still waiting on the database,
the check starts no counts and reports no sidecar issue.

- No answer, or a non-2xx answer: `SIDECAR_UNREACHABLE`.
- A 2xx answer whose `base` field is missing or not the expected base: `SIDECAR_OUTDATED`. The
  base images set `PICSOU_SIDECAR_BASE` (`services/base/Dockerfile`) and every base-built
  sidecar echoes it in `/health`. An image from before the base images answers
  `{"status":"ok"}` only, so it is caught.
- amex-auth and revolut-auth report `sidecar-python`: both run a plain Firefox over VNC, with no
  Camoufox. An image from before that switch reports `sidecar-camoufox` and is caught.

**Declared connectors.** A connector the operator declared
([external connectors](./external-connectors.md)) that a member is connected to and that is not
ready is an issue too, with `sidecar` set to its id, `expectedBase` null and `name` the name
its members' connections kept (what the dialog calls it by):
`CONNECTOR_UNREACHABLE`, `CONNECTOR_UNAUTHORIZED`, `CONNECTOR_INCOMPATIBLE` or
`CONNECTOR_MANIFEST_INVALID`, after the built-in services and in the order of the declaration.
The codes are its own: a declared connector that does not answer is not a
`SIDECAR_UNREACHABLE`, whose fix is Picsou's images. A connector that is
only slow is not reported: past 2 seconds, the last state read is the one that counts. The dialog
says each in a sentence, in a section of its own. The `docker compose` commands are shown only when a built-in service is at fault:
pulling Picsou's images does not fix a container of the operator's own. When nothing else is
reported (no built-in service, no release), the dialog says it is about external connectors
instead of a misconfiguration. A connector nobody is connected to raises nothing.

**Update check.** `ReleaseCheckService` reads `tag_name` from
`GET https://api.github.com/repos/Cloeille/picsou-finance/releases/latest` (5 s timeout) and
keeps the answer, success or failure, in memory for 6 hours. The fetch runs on its own
virtual thread and concurrent callers share it. It shares the endpoint's 3 s deadline with the
sidecar probes: on a cold cache the first response may carry `update: null` while the fetch
finishes and fills the cache for the next call. The link is built from the tag
(`https://github.com/Cloeille/picsou-finance/releases/tag/<tag>`), and the tag must be a plain
version, so the link the admin clicks can only point at this project's releases. `html_url` is
not read: if the repository is renamed or transferred it names the new address, while the old one
keeps redirecting, both for the API and for the link. `update` is `null` when the
check is off, failed, finds nothing newer, or when `APP_VERSION` is not plain `X.Y.Z`
(`dev`, `nightly-…`, branch builds). Versions compare numerically (`1.0.10` > `1.0.9`).

**Pop-up.** `InstanceStatusDialog` (mounted in `AppLayout`) opens for an admin, outside demo
mode, when there is an issue or an update. It waits for the one-time sidebar-style prompt and
for the telemetry consent dialog, so two modals never stack. It waits only while that dialog
is on screen (`useTelemetryConsentPrompt`): closing it unanswered leaves consent `UNSET` but
lets the alert through for the rest of the page load. It lists each issue with the fix
(`docker compose pull` then `docker compose up -d`, or `docker compose up -d --build` with
Compose v2.33+) in copyable code blocks, and the update as the two versions with an arrow icon
between them (an icon, not a typed arrow) and a link to the release notes. The build instructions
name all three bases (`sidecar-python`, `sidecar-chromium` and `sidecar-camoufox`)
in each supported language. Closing it stores a
fingerprint (sorted `code:sidecar` plus the latest version) in the persisted app store; it
shows again only when that fingerprint changes. A clean status clears the stored fingerprint,
so a problem that is fixed and later comes back alerts again. The request opts out of the
global error redirect: a 5xx on this optional check never sends the app to `/error/500`.

### Key files

- `backend-rs/src/admin/status.rs` — sidecar registry,
  probes, classification
- `backend-rs/src/admin/status.rs` — GitHub release check
  and cache
- `backend-rs/src/admin/settings.rs` — `GET /instance-status`
- `services/base/Dockerfile` — `PICSOU_SIDECAR_BASE`; each base-built sidecar's `main.py`
  echoes it in `/health`
- `frontend/src/components/shared/InstanceStatusDialog.tsx`, `instance-status.ts`
  (fingerprint)
- `frontend/src/features/admin/{api,hooks}.ts`, `frontend/src/stores/app-store.ts`

### Configuration

| Variable | Default | Effect |
|----------|---------|--------|
| `APP_UPDATE_CHECK_ENABLED` | `true` | `false` makes no outbound call at all |

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Probe only sidecars with a session row | An install that never uses a bank may run without its sidecar; warning it forever is noise. | Probe all seventeen (false alarms on lean installs). |
| Base reported by `/health` from an image `ENV` | The only signal that tells "new image" from "old container still running", without Docker socket access. | Reading the Docker API from the app (needs the socket, a privilege escalation). |
| Backend calls GitHub, not the browser | The CSP keeps `connect-src 'self'`, and one cached call serves every admin. | Browser `fetch` to api.github.com (CSP change, one call per page load). |
| Failure cached for 6 h too | An offline install would otherwise call GitHub on every admin page load. | Cache successes only. |
| Dismiss by fingerprint, client-side | No migration; a new problem or a new release still surfaces. | Server-side "seen" flag (a table or setting for a UI preference). |

## Gotchas / Pitfalls

- A sidecar that has never been used (no session row) is never probed, even if it is down.
  The setup wizard's BoursoBank health check covers first-time setup.
- `nightly-…` and branch builds never get an update notice: their `APP_VERSION` is not semver.
- The sidecar tests that assert `/health == {"status":"ok"}` remove `PICSOU_SIDECAR_BASE`
  for the request, since the rebuilt test images now carry it.
- Adding a base-built sidecar: add it to the registry in `InstanceStatusService` with its
  base and session repository, and echo `PICSOU_SIDECAR_BASE` in its `/health`.

## Tests

- `InstanceStatusServiceTest` — all seventeen registry targets, including CIC's, Banque Populaire's, LBP's, Natixis' and BNP's base, URL and
  session-count supplier; classification against stub HTTP servers, not-in-use sidecars never probed;
  session counts run one at a time; a slow count stays within the deadline and neither reports
  its own sidecar nor marks an already counted one unreachable; a count still blocked on the
  database is not started again by the next request
- `ReleaseCheckServiceTest` — semver ordering, disabled/non-semver make no call, 6 h cache,
  GitHub errors
- `AdminControllerTest` — endpoint returns the service result
- `InstanceStatusDialog.test.tsx` — admin/demo/stacking gates, fingerprint dismiss
- `TelemetryConsentInstanceStatus.test.tsx` — both dialogs mounted together: X, Escape, Yes
  and No each let the alert through, and closing never records consent
- Each base-built sidecar's `test_sidecar_auth.py`, including CIC — `/health` echoes the base
  when set and remains accessible without a key
