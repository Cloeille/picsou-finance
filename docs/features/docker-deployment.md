# Feature: Docker deployment

> Last updated: 2026-12-24

## Context

Picsou deploys with either `docker/docker-compose.yml` (PostgreSQL 16, optional Caddy TLS and opt-in authentication sidecars) or `docker/compose.sqlite.yml` (embedded SQLite, a single container by default and opt-in browser-based sidecars). Both stacks run CIC and Crédit Mutuel inside the app. Four optional Python containers on PostgreSQL still support `APP_NATIVE_SIDECARS=false` for their own banks.
- **`picsou:latest`** — main app: frontend + backend in one process (the Rust backend serves the SPA), no Python, no nginx. Published to GHCR as `ghcr.io/cloeille/picsou-finance`.
- **`docker-tr-auth`** — Trade Republic auth sidecar: headless Chromium + Python/uvicorn. Published to GHCR as `ghcr.io/cloeille/picsou-finance/tr-auth`.
- **`bourse-direct-auth`** — isolated Bourse Direct login/2FA sidecar, published to GHCR as `ghcr.io/cloeille/picsou-finance/bourse-direct-auth` and reachable only on the Compose network.
- **`amundi-auth`** — Amundi login/2FA sidecar, published to GHCR as `ghcr.io/cloeille/picsou-finance/amundi-auth`.
- **`bourso-auth`** — BoursoBank login/2FA sidecar, published to GHCR as `ghcr.io/cloeille/picsou-finance/bourso-auth`.
- **`caisse-epargne-auth`** — Caisse d'Epargne browser-assisted login (keypad + Sécur'Pass) and session-replay read sidecar, published to GHCR as `ghcr.io/cloeille/picsou-finance/caisse-epargne-auth`.
- **`banque-populaire-auth`** — Banque Populaire sidecar on the same shared BPCE code (region + keypad + Sécur'Pass login, session-replay reads), published to GHCR as `ghcr.io/cloeille/picsou-finance/banque-populaire-auth`.
- **`lbp-auth`** — La Banque Postale browser-login sidecar (current account and livrets, on demand), published to GHCR as `ghcr.io/cloeille/picsou-finance/lbp-auth`.
- **`bnp-auth`** — BNP Paribas / Hello bank! login (customer number, keypad clicked in the member's browser, app approval or SMS code) and account sidecar, on the shared `sidecar-camoufox` base, published as `ghcr.io/cloeille/picsou-finance/bnp-auth`. Opt-in through the Compose profile `bnp` (or `all-connectors`); the backend reaches it at `BNP_AUTH_URL` (`sidecars.tsv` defaults to `http://bnp-auth:8001`); see [`bnp-paribas.md`](bnp-paribas.md).
- **`bricks-auth`** — Bricks.co login (e-mail, password, e-mailed code) and portfolio sidecar, on the shared `sidecar-camoufox` base, published as `ghcr.io/cloeille/picsou-finance/bricks-auth`. Opt-in through the Compose profile `bricks` (or `all-connectors`); `BRICKS_AUTH_URL` (`sidecars.tsv` defaults to `http://bricks-auth:8001`) is where the backend connector (`/api/bricks`) reaches it; see [`bricks.md`](bricks.md).
- **`premiere-brique-auth`** — La Première Brique login (e-mail and password) and export sidecar (loans, instalments, wallet balance and operations), on the shared `sidecar-camoufox` base, published as `ghcr.io/cloeille/picsou-finance/premiere-brique-auth`. Opt-in through the Compose profile `premiere-brique` (or `all-connectors`); `PREMIERE_BRIQUE_AUTH_URL` (`sidecars.tsv` defaults to `http://premiere-brique-auth:8001`) is where the backend connector (`/api/premiere-brique`) reaches it; see [`la-premiere-brique.md`](la-premiere-brique.md).
- **`fortuneo-auth`** — Fortuneo login/2FA, positions and transaction-history sidecar, published to GHCR as `ghcr.io/cloeille/picsou-finance/fortuneo-auth`.
- **`revolut-auth`**, **`corum-auth`** — provider sidecars published under the same GHCR repository prefix.
- **Sofidy** has no sidecar: the app serves it in-process (`SOFIDY_AUTH_URL` defaults to `native://sofidy-auth` in `sidecars.tsv`). The `sofidy-auth` image is no longer published. An explicit `SOFIDY_AUTH_URL=http://…` still routes to a container you run yourself, from an image you keep yourself.
- **`cmes-auth`** — browserless Crédit Mutuel / CIC Épargne Salariale login/2FA and plans sidecar, on the shared `sidecar-python` base, published as `ghcr.io/cloeille/picsou-finance/cmes-auth`. The backend reaches it at `CMES_AUTH_URL` (`sidecars.tsv` defaults to `http://cmes-auth:8001`); see [`cmes-epargne-salariale.md`](cmes-epargne-salariale.md).
- **`natixis-auth`** — browserless Natixis Interépargne login/2FA and plans sidecar, on the shared `sidecar-python` base, published as `ghcr.io/cloeille/picsou-finance/natixis-auth`. The backend reaches it at `NATIXIS_AUTH_URL` (`sidecars.tsv` defaults to `http://natixis-auth:8001`); see [`natixis-interepargne.md`](natixis-interepargne.md).
- **`credit-agricole-auth`** — browserless Crédit Agricole login (regional bank, keypad, SécuriPass or SMS) and balances sidecar, on the shared `sidecar-python` base, published as `ghcr.io/cloeille/picsou-finance/credit-agricole-auth`. Opt-in through the Compose profile `credit-agricole` (or `all-connectors`); `sidecars.tsv` reserves `CREDIT_AGRICOLE_AUTH_URL` (`http://credit-agricole-auth:8001`) for the backend connector that comes next. Off in the Helm chart until then; see [`credit-agricole.md`](credit-agricole.md).
- **`amex-auth`** — American Express login and account sidecar, on the shared `sidecar-python` base plus Mozilla's `firefox` release and `tigervnc-standalone-server`, published as `ghcr.io/cloeille/picsou-finance/amex-auth`. The card member logs in in a Firefox shown through VNC; the `amex-profiles` volume mounted on `/data` keeps the Firefox profiles; see [`amex-sidecar.md`](amex-sidecar.md).
- **`degiro-auth`** — browserless DEGIRO authentication and portfolio sidecar, published as `ghcr.io/cloeille/picsou-finance/degiro-auth`.

All sidecars use the Docker workflow's shared `linux/amd64,linux/arm64` platforms
and tag strategy. The shared Camoufox base pins Camoufox `152.0.4-beta.30`
and selects the Linux archive matching the container architecture (`x86_64` or
`arm64`). Its `services/base/pin_camoufox.py` pins every downloaded artifact to
an immutable URL and verifies its SHA-256 digest before extracting or moving it
into place: both `x86_64` and `arm64` Camoufox archives and each default addon
XPI at a fixed AMO version. Download or digest verification failures fail the
build; no token is baked into the image and no IP-geolocation database is
installed (AMEX and Revolut set `fr-FR` / `Europe/Paris` explicitly).
A version tag `1.1.0` publishes `:1.1.0`; `:latest` and `:stable` move only to the highest
stable version tag, never on a branch push. The deployment Compose file
offers both `image:` and `build:` for AMEX and DEGIRO, like the other sidecars.
For a pinned release deployment, override their image values with
`ghcr.io/cloeille/picsou-finance/amex-auth:1.1.0` and
`ghcr.io/cloeille/picsou-finance/degiro-auth:1.1.0` and pull before starting.

New GHCR packages may initially be private. After the first upstream build,
the repository owner must check both packages' visibility and make them public
if needed. Before that build, the workflow change alone does not prove public
availability. Verify from a Docker client with an empty authentication config:

```sh
DOCKER_CONFIG="$(mktemp -d)"
export DOCKER_CONFIG
docker pull ghcr.io/cloeille/picsou-finance/amex-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/degiro-auth:1.1.0
rmdir "$DOCKER_CONFIG"
```

CI builds both Dockerfiles and runs credential-free tests inside their images,
with the server command overridden by Python unittest. No real provider login
or banking credentials are used.

PostgreSQL 16 and the optional Caddy TLS proxy use upstream images.

On Kubernetes, the Helm chart in `charts/picsou` deploys the same images; the `chart` job of
`docker.yml` publishes it after the image builds. See [helm-chart.md](./helm-chart.md).

## How it works

### Main image — `docker/Dockerfile` (3-stage build, context: project root)

1. **`frontend-build`** — `oven/bun:1.4-alpine` (digest-pinned). `bun install --frozen-lockfile`, `bun run build`. Output: `dist/`.
2. **`backend-build`** — `rust:1.100-bookworm` (digest-pinned). Compiles the dependencies in their own layer, from `Cargo.toml`, `Cargo.lock`, the `macros` crate and empty stand-ins for the sources, so a source change rebuilds only the `picsou` crate. Then copies `backend-rs/` and the migrations it embeds (`backend-rs/migrations`) and runs `cargo build --release --locked --bin picsou` for the target's triple; the build products leave the layer, which keeps the cache export small. Output: one binary linked against glibc, `picsou` (the backend, ADR [rust-backend](../decisions/2026-11-21-rust-backend.md)).
3. **Runtime** — `debian:bookworm-slim` (digest-pinned, matching the build stage's Debian release so glibc matches), no extra package: TLS is rustls with built-in roots. Creates user and group `picsou` (uid/gid 1000, no login shell, home `/app`) and `/data` owned by it, copies `dist/` to `/app/spa` (served by the backend, `SPA_LOCATION=/app/spa`) and the binary to `/usr/local/bin/picsou`, sets `APP_STARTUP_SYNC_ENABLED=false`, then runs as `USER 1000:1000` with an exec-form `ENTRYPOINT ["picsou"]`. A shell and coreutils stay: Compose's `data-permissions` service runs `chown` in this image and the Helm migration job runs `picsou migrate` through `sh`. `picsou migrate` and `picsou verify` are the release migration check (below).

The backend serves the SPA, the API and every response header on port 8080, and resolves the client address and the public scheme/host/port itself. See [the SPA ADR](../decisions/2026-11-03-spring-serves-the-spa.md) and [the one-process ADR](../decisions/2026-11-03-one-non-root-process.md).

The Rust server caches versioned assets under `/assets/` for one year. When the
client revalidates one, a matching modification time and length let the server
return a 304 after confirming it can open the file, without reading its contents.
Other files, including the SPA entry point and client route fallbacks, use
`no-cache` and a digest of the actual bytes.

The two build stages run on `--platform=$BUILDPLATFORM`: `dist/` is the same on every
architecture, and the backend is cross-compiled on the builder for `TARGETARCH` (Debian's
`gcc-<arch>-linux-gnu` links it and builds `ring`'s C code), so no compiler runs under QEMU;
only the runtime stage's `useradd` does. `APP_VERSION` and `VITE_*` are declared after
the dependency installs, so a new `APP_VERSION` reuses the bun and cargo layers (an edit to
`frontend/package.json` still reinstalls the bun dependencies). The
Dockerfile therefore needs BuildKit (the default builder once `docker buildx` is installed);
the legacy builder rejects the empty `$BUILDPLATFORM`.

The main container runs **one** process: the Rust backend `picsou` is PID 1, as uid 1000, and
uses about 10 MB at rest (10.5 MB RSS measured on macOS; the JVM image needed a 1.5 GB limit,
the chart now requests 128 Mi).

| Process | Port | Role |
|---------|------|------|
| `picsou` (Rust backend) | 8080 | Serves the SPA, the API and every response header; resolves the client address from the one trusted proxy; the public origin is applied from any peer |

There is no supervisor: Docker (`restart: unless-stopped`) and Kubernetes restart the container when the process exits. Behaviour that nginx used to provide and that changed:

- **No proxy timeouts.** nginx cut requests at 60 s (90 s for the Caisse d'Epargne keypad, 180 s for the Caisse d'Epargne, CMES and CIC login completions). The backend sets no response timeout, and caps its own waits on third-party APIs and sidecars.
- **`/mcp` streams** straight from the backend. The SSE keep-alive (`MCP_KEEP_ALIVE_INTERVAL`, 60 s by default) is unchanged.
- **Request size.** nginx's default 1 MB body limit used to apply everywhere. Authenticated file uploads are limited to 10 MB. The endpoints an anonymous client can reach (`/api/setup`, `/api/auth/`, `/oauth2/register`) keep a 1 MB cap (`anonymous_body_limit` in `backend-rs/src/http/mod.rs`), which answers 413 from the `Content-Length` before the body is read (a chunked body, of unknown length, is refused too).
- **Slow clients.** nginx buffered request bodies, so a slow client held an nginx connection, not a backend one. The backend gives each connection a lightweight task, not a thread, and sets no read deadline: a client that sends its headers or its body slowly holds its socket for as long as it likes, and enough of them use up the container's file descriptors. An instance reachable from the internet belongs behind a reverse proxy that buffers request bodies (nginx does by default), and the proxy must be the only route to port 8080: the default Compose file publishes 8080 on every host interface, so add [`docker/docker-compose.no-http.yml`](../../docker/docker-compose.no-http.yml) when the proxy reaches the app over the Docker network. With nginx, set `client_max_body_size 10m` (its 1 MB default would refuse the 10 MB uploads) and keep `/mcp` unbuffered (`proxy_buffering off`), see [MCP proxy settings](mcp-server.md#gotchas--pitfalls).
- **Existing `/data` and `docker run`.** Compose and `deploy.sh` hand `/data` to uid 1000 themselves. With a plain `docker run`, do it once: `docker run --rm --user 0 --entrypoint chown -v <volume>:/data <image> -R 1000:1000 /data`. Until then the app refuses to start (`Cannot write secret file … AccessDeniedException`) and generates no new secret.
- **No 502/504 pages from the image.** A stopped app is a refused connection, or your own proxy's error page.

### Shared sidecar bases — `services/base/Dockerfile`

Every sidecar builds `FROM` one of three shared bases, built from one common pin
set (`services/base/requirements.txt`, `services/base/requirements-chromium.txt`, and
`services/base/targets/camoufox/requirements.txt`): `python` (Python 3.12 slim bookworm,
fastapi, uvicorn, pydantic, httpx), `chromium` (the same plus upstream Playwright and the
headless build of Chromium in `/opt/playwright-browsers`), and `camoufox` (the same Python base plus
Playwright 1.64.1, Camoufox 0.4.11, Firefox 152.0.4-beta.30 and Xvfb).
BNP Paribas uses `camoufox`, including the target CPU's x86_64 or arm64 browser.
Their shared browser/addons live in `/opt/camoufox-cache/camoufox`, readable by
both service users; no IP-geolocation database is downloaded.
Camoufox ships the fonts of Linux, macOS and Windows. The build keeps the Linux ones only,
since every sidecar launches with `os="linux"`; `.github/tests/test_sidecar_workflows.py` checks each launch.
A page still finds the same font families. At a normal weight they measure the same; five of them
(Armenian, Kannada, Myanmar twice, Oriya) differ in light and bold weights, which used to come from the
macOS file of the same name. A sidecar that must imitate another system needs that system's fonts back in the base.
AMEX uses `python` and adds Firefox, TigerVNC and the `websockets` pin in its own Dockerfile. A sidecar Dockerfile otherwise only adds its user and code.

The `chromium-download` stage runs Playwright on the builder's CPU. This avoids
running its Node downloader under QEMU when building ARM64 images on AMD64.
`services/base/chromium_target.py` selects the browser for the target CPU and
checks the ELF headers of the headless shell and FFmpeg. The full Chromium is not
installed, and the check refuses it: `launch(headless=True)`, the only launch the Chromium
sidecars make, runs the headless shell. A sidecar that ever needs a window, or
`channel="chromium"`, needs the full browser back in this stage. Only the
browser directory crosses stages. The runtime installs its own Playwright wheel
from the same pin. Keep the platform names in sync with the pinned Debian release.

Camoufox protocol compatibility depends on the Firefox release pinned in
`services/base/pin_camoufox.py`, not just the Camoufox Python package version.
Keep browser-specific requirements separate even when their Playwright pins match.
For browser updates, run `services/base/smoke_camoufox.py` in the BNP
image, in headless and headful modes on AMD64 and native ARM64, and run the
Chromium navigation tests in `services/fortuneo-auth/test_navigation.py` and
`services/bourse-direct-auth/test_navigation.py`. These offline checks cover
browser launch and page operations, not provider login compatibility.

Retain Camoufox 0.4.11 and Playwright 1.64.1 in `services/base/targets/camoufox/requirements.txt`
until one migration updates the installer and its tests, the Firefox and Playwright pins,
and persistent-profile fingerprint handling. Camoufox 0.5.8 requires Playwright below 1.63,
changes the installer base class that `pin_camoufox.py` subclasses, and removes
`camoufox.locale` (still patched in `services/base/test_pin_camoufox.py`); Playwright 1.65
sends a Juggler field (`downloadOptions.legacyInterceptor`) that the pinned Firefox rejects.
Keeping the Camoufox requirements file two levels below `services/base/` isolates it from
Dependabot's `/services/base` pip entry (which also scans immediate subdirectories) so
`.github/dependabot.yml` can ignore `camoufox >= 0.5` and `playwright >= 1.65` for Camoufox
without freezing Chromium's Playwright updates. Run the existing image smoke checks and
validate each provider login privately before deploying that migration.

All three targets retain Python 3.12 because the pinned Pydantic core has no CPython
3.15 wheels and the slim base lacks the native toolchain for a source build. A Python
runtime upgrade requires compatible dependency pins and successful builds of all
three targets on amd64 and arm64. `services/base/test_dockerfile.py` guards the supported
runtime and Chromium's inheritance from it in the `sidecar-base` CI job.

The base build context excludes local bytecode and test helpers (`picsou_sidecar/contract.py`
and `euro_information/testing.py`). CI mounts the helpers read-only for image tests;
they are absent from published images. The shared packages (`picsou_sidecar`,
`euro_information`) live in the `python` base, so `chromium`, `camoufox` and every
sidecar built on them get them.
`picsou_sidecar.remote_browser` is the Firefox-over-VNC login shared by the sidecars whose
login refuses an automated browser (Xvnc and Firefox processes, profile readers, attempts and
the `/remote/*` router; each service supplies a `Bank` and its own Firefox policy file). It needs
Firefox and Xvnc in the sidecar's own image, not in the base: see [AMEX](amex-sidecar.md).

The publish workflow pushes `sidecar-python`, `sidecar-chromium` and
`sidecar-camoufox` first, then passes their immutable digests to the sidecar
builds. AMEX and Revolut therefore share exactly the same base layers. With
`docker compose up --build`, the three build-only base services (`scale: 0`,
never started) are built first; this needs Compose v2.33+
(`additional_contexts: service:`), tested on 5.6.0. Each base carries the profiles
of the connectors built on it, so it is active exactly when one of them is.
`docker compose pull` needs no particular version and also pulls the active bases by name
(`ghcr.io/cloeille/picsou-finance/sidecar-*:latest`); their layers are already
shared with the sidecars. The new `sidecar-camoufox` package must be public on
GHCR after its first publication, as must the other bases. See
[ADR 2026-10-21](../decisions/2026-10-21-shared-sidecar-base-image.md).

AMEX no longer uses that entrypoint. Its image starts uvicorn on port 8001 directly,
and each login starts its own Xvnc display (numbers 20 to 199, a socket in a private
directory, no TCP listener) and its own Firefox, stopped when the login ends.

The Camoufox entrypoint preserves BNP's port 8001/display :98/screen 1366x768x24,
with a 65-second keep-alive. Revolut no longer uses it: it runs on the `python` base
with Xvnc and Firefox like AMEX (port 8002, uvicorn started directly).
It clears stale display locks on restart and fails explicitly if Xvfb exits before
its display is ready or has not become ready within five seconds. Xvfb is not
supervised after that: if it exits later, the API keeps running and the next
headful login (BNP) fails until the container restarts. Revolut profiles still persist on the
`revolut_profiles` volume. Its `revoauth` user stays at UID 999 so upgrades retain
read/write access to existing volumes and their mode-700 member directories.
The group is automatically allocated, and a test run inside the built Revolut image
checks its UID. On both native ARM64 and AMD64, CI runs both derived images as
non-root and starts headless/headful Firefox against offline HTML without network
access; every sidecar job also checks `PICSOU_SIDECAR_BASE` in its built image;
login compatibility requires a separate release check.

A sidecar whose base is missing, or still on a pre-base image, is reported to the admin
by the [instance-status alert](./admin-instance-status.md).

### tr-auth sidecar — `services/tr-auth/Dockerfile`

Built on the shared `chromium` base (Chromium only, no Firefox/WebKit). The sidecar exposes port 8001 and is reached by the backend via `TR_AUTH_URL=http://tr-auth:8001`.

### Bourse Direct sidecar — `services/bourse-direct-auth/Dockerfile`

Built on the shared `chromium` base. It runs as a
dedicated non-root user and is reached by the backend at
`BOURSE_DIRECT_AUTH_URL=http://bourse-direct-auth:8001`. Compose does not
publish its port, so login, 2FA and portfolio endpoints remain internal.

### Fortuneo sidecar — `services/fortuneo-auth/Dockerfile`

Built on the shared `chromium` base. It runs as a
dedicated non-root user and is reached by the backend at
`FORTUNEO_AUTH_URL=http://fortuneo-auth:8001`. Compose does not publish its
port. Its API is attached to `fortuneo-auth-net`, an internal network shared
only with the application, while `fortuneo-egress` gives the sidecar outbound
provider access without exposing that API to the other containers. Custom
remote sidecar URLs must use HTTPS; HTTP is accepted only for a single-label
Compose service name or loopback development, the rule every sidecar adapter
applies through `SidecarBaseUrl`.

### AMEX and Revolut sidecar networks

`amex-auth` and `revolut-auth` run a Firefox a member drives, so each is isolated like Fortuneo: its
API is on its own internal network (`amex-auth-net`, `revolut-auth-net`), shared only with the
application, and an egress network (`amex-egress`, `revolut-egress`) gives it outbound access to
AMEX or Revolut. No other container joins these networks, and the two sidecars do not share one.
Both Compose files declare them. The Helm chart cannot split networks; its `picsou-amex-auth` and
`picsou-revolut-auth` NetworkPolicies have an Egress rule instead (DNS, then TCP 443 to the public
internet, with private, link-local, CGNAT and loopback ranges excluded).

### CIC and Crédit Mutuel online banking

Both banks run in the Rust app on PostgreSQL and SQLite. The production and dev
defaults in `backend-rs/src/sidecars.tsv` are `native://cic-auth` even when
`APP_NATIVE_SIDECARS=false`. No profile or `APP_SIDECAR_API_KEY` is needed for them.

On upgrade, remove `cic` from `COMPOSE_PROFILES` and unset any `CIC_AUTH_URL` that
points at the former service. Retire the old container if it is still running.
To keep using an independently managed sidecar, set its URL and matching shared
key in `docker/.env`. An explicit URL takes precedence over native dispatch.
[Employee savings](cmes-epargne-salariale.md) runs in the app by default and keeps
its own `cmes` fallback profile. See [CIC and Crédit Mutuel](cic-banking.md).

Leave the upstream bank overrides `CIC_BASE_URL`, `CREDIT_MUTUEL_BASE_URL`, `CMES_BASE_URL`,
`DEGIRO_BASE_URL` and `SOFIDY_BASE_URL` unset for normal deployments. Startup validates
them even if a separate sidecar is selected. An override must be an HTTPS origin without
credentials, path, query or fragment. Local tests can use HTTP on loopback.
This check is separate from the `*_AUTH_URL` settings for sidecar services.

### Opt-in connectors — Compose profiles

With no profiles selected, the PostgreSQL stack starts the app, its data permissions
helper and the database. Each `*-auth` service belongs to `all-connectors` and a profile
named after the service without `-auth` (`bourso`, `revolut`, `tr`, …).
List the banks in `COMPOSE_PROFILES` in `docker/.env`, which Compose reads for
every command, so `pull`, `up` and `down` all address the same connectors. Add `tls` to this
list when you use the bundled proxy. Do not pass `--profile` on these commands. Any command-line
profile selection replaces `COMPOSE_PROFILES`, even when that environment variable lists every
connector.

`bourso`, `cmes`, `degiro` and `natixis` run inside the app by default
([ADR](../decisions/2026-12-23-native-banks-by-default.md)). The PostgreSQL stack
still ships their fallback services and profiles for `APP_NATIVE_SIDECARS=false`.
When that setting is present without a CIC override, startup warns that CIC and
Crédit Mutuel now run in the app regardless of the flag.

- A disabled connector's service is still resolved by Compose: its variables are
  interpolated, so no sidecar uses `${VAR:?}`. A required variable there would make
  every install need it, connectors or not.
- An upgrade from a stack where the app depended on every connector leaves the running
  connector containers untouched (`up -d` only manages active services). Without a
  profile, Compose stops pulling, recreating or stopping them, and `down` leaves them
  running. Existing installs set `COMPOSE_PROFILES=all-connectors`, as the CHANGELOG
  migration says. For a partial profile list, Compose leaves excluded containers running,
  even with `up -d --remove-orphans` or `down`, because they are still services in the file.
  They keep syncing with the app and its valid key. Stop excluded containers after setting the
  list with `docker compose -f docker/docker-compose.yml rm --stop --force <bank>-auth`.
  Repeat this when you disable a bank. `all-connectors` needs no stop step.
- A sync against a disabled connector reaches no host. DEGIRO and Revolut show their existing
  "No response" messages. Every other sidecar, Trade Republic included, maps it to
  `UPSTREAM_UNAVAILABLE`. None of them surfaces a 500. Connection failures
  handled by the shared translator, Fortuneo adapter, and Revolut scheduled sync log one-line
  warnings without a stack trace. A scheduled sync that cannot be queued, Trade Republic
  included, and Revolut progress polling still log their errors with a stack trace.
- The [instance-status alert](./admin-instance-status.md) probes only sidecars that hold
  sessions, so a bank nobody connected never raises `SIDECAR_UNREACHABLE`. A connector
  disabled after it was used does, which is the intended warning.
- The Helm chart keeps its own switch, `sidecars.<name>.enabled`; `sync-sidecars.sh`
  treats Compose `profiles`, `cap_drop`, `security_opt`, and `mem_limit` as standard keys
  (covered by `sidecarDefaults` in the chart).

#### SQLite Compose stack (`docker/compose.sqlite.yml`)

`docker/compose.sqlite.yml` runs CIC, Crédit Mutuel and the four connectors with a PostgreSQL fallback inside `app`. To sync a browser-based connector on SQLite, Trade Republic (`tr-auth`, Chromium) included, enable its Compose profile in `COMPOSE_PROFILES` (or `all-connectors`) and set `APP_SIDECAR_API_KEY` in `docker/.env`:

- **Chromium profiles (8):** `amundi`, `banque-populaire`, `bourse-direct`, `caisse-epargne`, `corum`, `fortuneo`, `lbp`, `tr` (Trade Republic)
- **Remote Firefox profiles (2):** `amex`, `revolut`
- **Camoufox profile (1):** `bnp`

With no profile set, `docker compose -f docker/compose.sqlite.yml up -d` starts only the `app` container. Sidecar URLs still come from `backend-rs/src/sidecars.tsv` (for example `TR_AUTH_URL` defaults to `http://tr-auth:8001` on the Compose `default` network). Compose passes `APP_SIDECAR_API_KEY` to `app` and to each sidecar, and `app` sends it in the `X-Picsou-Sidecar-Key` header. Unlike `docker/docker-compose.yml`, `docker/compose.sqlite.yml` has no `fortuneo-auth-net` / `fortuneo-egress` split, and its `app` declares only `default`, `amex-auth-net` and `revolut-auth-net` under `networks:`: `fortuneo-auth` stays on the Compose `default` network like the other browser sidecars, `amex-auth` and `revolut-auth` are the exceptions (each has its own `*-auth-net` / `*-egress` pair: `amex-auth-net` / `amex-egress`, `revolut-auth-net` / `revolut-egress`), and `revolut-auth` keeps the `revolut_profiles` volume. If a Compose override places `app` on an external reverse-proxy network (such as `proxy`) and enables a browser connector profile, keep `default`, `amex-auth-net` and `revolut-auth-net` in the override (`networks: [default, amex-auth-net, revolut-auth-net, proxy]`) so `app` can still reach the sidecars, and point the proxy at the right network (for Traefik, the `traefik.docker.network` label), since `app` is then on four.

### Sidecar shared secret — `APP_SIDECAR_API_KEY`

The backend shares one secret with the sidecars running in separate containers.
Generate it with `openssl rand -base64 32`. `docker/docker-compose.yml` and `docker/compose.sqlite.yml` forward it
explicitly to the app and to every sidecar service. The app can start without the key.
Each separate sidecar requires a nonempty key. Native connectors do not use it.
`backend-rs/src/sidecars.tsv` defines the default URLs. A native connector uses
`native://<service>`. A container uses its Compose service name in production and
a `127.0.0.1` port in development. The AMEX, BNP Paribas and Revolut services use `init: true` so an init process reaps orphaned
browser children during repeated logins. The app does not generate the
shared secret: the sidecars run in separate containers and
cannot read the app's `/data/.secrets/` volume.

- The backend sends it as `X-Picsou-Sidecar-Key` on HTTP calls through `SidecarHttp`.
  Configure the final sidecar URL directly. The backend treats redirects as transport
  errors, even on the same origin. It ignores any login or session error in a redirect
  body. A blank key allows the backend to start without sending
  the header. A running sidecar then answers 401, which surfaces as `SIDECAR_UNAUTHORIZED`.
- Each sidecar refuses to start when it is missing or whitespace-only. Every
  route except the exact `/health` path, including `/docs` and
  `/openapi.json`, requires the header. A constant-time comparison
  (`secrets.compare_digest`) runs in an HTTP middleware, before routing, body
  parsing or any upstream work. That middleware lives once, in the shared
  `services/base/picsou_sidecar` package, and every sidecar's
  `test_sidecar_auth.py` runs the same contract (`picsou_sidecar.contract`)
  against its own app.
- A missing or wrong key returns HTTP 401 `{"detail": "UNAUTHORIZED"}` with
  `WWW-Authenticate: Picsou-Sidecar-Key`. The backend uses that challenge to
  distinguish `SIDECAR_UNAUTHORIZED` from a bank-side 401 such as
  `INVALID_CREDENTIALS` or `SESSION_EXPIRED`.
- The key is never logged. After rotating it, recreate the backend and every
  sidecar together.
- If a connector starts without the key, its lifespan check exits and Compose restarts it.
  Check `docker compose -f docker/docker-compose.yml ps` and
  `docker compose -f docker/docker-compose.yml logs <bank>-auth`, then set the key and
  recreate the app and enabled sidecars.

### Database isolation, health checks and container hardening

- **Internal database network (`db-net`).** In `docker/docker-compose.yml`, `db` attaches only to the internal `db-net` bridge network, shared exclusively with `app`. Connector sidecars, `proxy`, and `ollama` cannot reach `db:5432` over the `default` network. Existing deployments upgraded with `docker/deploy.sh` keep working without recreating `db` immediately because `app` remains attached to `default` as well; run `docker compose -f docker/docker-compose.yml up -d db` once to move an existing `db` container onto `db-net`.
- **Health checks.** `db` defines a `pg_isready -h 127.0.0.1` health check against the container's `POSTGRES_USER` and `POSTGRES_DB` (probing TCP loopback so PostgreSQL's Unix-socket-only `initdb` phase cannot report healthy early), and `app` waits on `db` with `condition: service_healthy` to avoid startup races during `initdb` or recovery. `services/base/Dockerfile` defines a stdlib Python `HEALTHCHECK` on the `python` stage (inherited by `chromium`, `camoufox`, and every sidecar) probing `http://127.0.0.1:${SIDECAR_PORT:-8001}/health` over a plain socket, which no proxy setting reaches. It runs every 30 s in each sidecar, so it starts Python without site-packages (`-I -S`) and imports no HTTP client. A sidecar that listens on another port sets `SIDECAR_PORT` in its Dockerfile, as Revolut does (8002); `.github/tests/test_sidecar_workflows.py` checks it for all of them. `docker/Dockerfile.demo` defines a `wget` `HEALTHCHECK` against `http://127.0.0.1:8080/`.
- **Container hardening and memory limits.** Across both `docker/docker-compose.yml` and `docker/compose.sqlite.yml`, `app` (`512m`), Camoufox sidecars (`2g`: `bnp-auth`, `bricks-auth`, `premiere-brique-auth` and `revolut-auth`, whose browser was measured between 1.2 and 1.8 GiB, #1254), the other browser sidecars (`1g`), and Python sidecars (`256m`) drop all Linux capabilities (`cap_drop: ["ALL"]`), set `security_opt: ["no-new-privileges:true"]`, and bound container memory with `mem_limit`. `data-permissions`, `db`, and `proxy` are excluded because they require root/privileged capabilities (`chown`, `gosu`, binding ports 80/443).

### Secrets and the trusted proxy

The image sets `PICSOU_SECRETS_DIR=/data/.secrets`. Before it reads its configuration, the backend
(`backend-rs/src/crypto/secrets.rs`) generates two secrets in
that directory (mounted named volume) on first boot:
- `JWT_SECRET` (`jwt_secret`): 48-byte base64
- `CRYPTO_ENCRYPTION_KEY` (`crypto_key`): 32-byte base64

`POSTGRES_PASSWORD` (`postgres_password`) is never generated: the app cannot set the
database's password, so a generated one could only mismatch it. It comes from the
`POSTGRES_PASSWORD` variable, else from an existing `postgres_password` file written by an
earlier version. The app never writes that file. With neither, the default `picsou` applies.

On subsequent boots, re-reads from the files. If `JWT_SECRET` or `CRYPTO_ENCRYPTION_KEY` is already set by the operator, it is respected and written to the file for consistency (an existing file is never overwritten). Secrets are **never** regenerated once created: doing so would invalidate JWTs and corrupt all encrypted data in the DB. An empty secret file stops the app, naming the file and the variable, when the variable is unset. A set variable is used and the empty file is left as is, so the next start without it fails: delete the empty file to let the value be copied again. Files are written through a temp file and a hard link, mode `0600` in a `0700` directory, so the final name never shows a partial value and an existing file is never replaced. A filesystem without hard links (some NAS mounts) falls back to renaming the complete temp file into place under a `<file>.lock` created with `CREATE_NEW`: the final name still never shows a partial value and never replaces a file another process created first. A start that finds the lock waits up to 10 seconds for the other start's file; a lock left by a crashed start stops the app and names the lock to delete. A filesystem that cannot apply the modes only logs a warning. Without `PICSOU_SECRETS_DIR`, nothing is generated.

`PICSOU_PROXY_IP` names the only peer the backend takes the client address from (`backend-rs/src/config.rs`). Unset or empty, no peer is trusted. Anything but one plain IPv4 address (no leading zeros, octets up to 255) stops startup with `PICSOU_PROXY_IP must be one plain IPv4 address.`, without echoing the value; this check runs whenever the variable is set. **An explicitly set `SERVER_TOMCAT_REMOTEIP_INTERNAL_PROXIES` wins** (a regular expression on the peer address; the variable keeps the name the Java backend read): `PICSOU_PROXY_IP` is then ignored, and an empty value trusts no peer. Compose always sets `PICSOU_PROXY_IP` (default `172.30.253.2`), which is why the explicit variable has to outrank it.

The datasource password is, in this order: a non-empty `SPRING_DATASOURCE_PASSWORD`, a non-empty
`POSTGRES_PASSWORD`, the legacy `postgres_password` file (read only with `PICSOU_SECRETS_DIR`
set and neither variable given), then `picsou`. An empty `SPRING_DATASOURCE_PASSWORD` or
`POSTGRES_PASSWORD` (what a Compose-style file gives for an unset variable) behaves as unset.
The backend reads the environment only: `SPRING_APPLICATION_JSON`, `-D` properties and
`--spring.*` arguments, which the Java backend accepted, are ignored.

The Helm migration hook maps `SPRING_DATASOURCE_PASSWORD` to `POSTGRES_PASSWORD` in the shell.

This does not synchronize or rotate the database container's password. Set
`POSTGRES_PASSWORD` in `docker/.env` to the actual database password before
starting the stack. Compose explicitly passes `${POSTGRES_PASSWORD:-picsou}`
to both the app and PostgreSQL, so an unset or empty password retains their
shared `picsou` default. A standalone `docker run` without `POSTGRES_PASSWORD`
and without an existing `postgres_password` file also uses `picsou`, so set
`POSTGRES_PASSWORD` to the external database's password. Changing an environment
variable does not change the password of an already initialized database volume.

### TLS — the optional `tls` compose profile

The app container serves **plain HTTP on 8080 only**; it never terminates TLS itself. HTTPS comes
from a terminator in front, and the stack ships an optional one: a `caddy:2.11-alpine` (digest-pinned) service named
`proxy`, gated behind `profiles: ["tls"]` so it is inert unless explicitly requested
(`COMPOSE_PROFILES=tls` in `docker/.env`). It stays opt-in because publishing `:80`/`:443`
unconditionally would collide with an ingress proxy the operator already runs.

This is not cosmetic: **Enable Banking rejects `http://` callback URLs for PRODUCTION applications**,
and PRODUCTION is the only mode listing real banks — so bank sync is unreachable without TLS. See
[bank-sync.md](./bank-sync.md).

`docker/Caddyfile` is a single site block, `{$PICSOU_DOMAIN:picsou.localhost}` →
`reverse_proxy app-tls:8080`. Caddy resolves the certificate strategy at **runtime** from the hostname
(not at config-adapt time — the adapted JSON shows no explicit issuer for either case):

| `PICSOU_DOMAIN` | Runtime issuer | Trust |
|---|---|---|
| Public FQDN | ACME (Let's Encrypt / ZeroSSL) | Public, zero manual steps |
| `.localhost` / `.local` / `.internal` / bare IP | `local` (Caddy's built-in CA) | Root must be installed per device, from `/data/caddy/pki/authorities/local/root.crt` in the `caddy_data` volume |

When a client omits SNI (common for HTTPS URLs whose host is a literal IP address), Caddy uses
`PICSOU_DOMAIN` as `default_sni`. Because it is also the site address, this selects the matching
managed certificate rather than failing the TLS handshake with no certificate. Clients that send
an explicit SNI continue to use their requested name. This does not change certificate trust:
LAN devices must still trust the Caddy local CA.

Caddy sets `X-Forwarded-Proto`/`-Host`/`-For` by default. The backend reads
them from the known Caddy peer only. See [trusted proxy client addresses](#trusted-proxy-client-addresses).

#### TLS is a first-boot decision, not an add-on

The setup wizard derives three values from the origin the operator happens to be visiting:
`EBStep2Credentials.tsx` proposes `${window.location.origin}/sync/callback`, CORS is auto-detected
from the browser origin, and `app.secure-cookies` from the protocol. All three are then written to
`app_setting`.

Because `EnableBankingConfigProvider.resolve()` (and the CORS/cookie equivalents) read the
**database first** and fall back to env only when the row is absent, those values become sticky the
moment setup completes:

| Order | Result |
|---|---|
| TLS on **before** the wizard | Everything derives to `https://…` on its own. Zero manual configuration |
| TLS on **after** the wizard | Three rows still hold the HTTP values, and `.env` cannot override them — they must be corrected via Admin → Integrations and Admin → Security |

Concretely, an install set up over HTTP leaves rows like
`enablebanking.redirect-uri = http://localhost:8080/sync/callback` and
`cors.allowed-origins = http://localhost:8080,…`, plus `app.secure-cookies = false`. The operator
symptom is a `REDIRECT_URI_NOT_ALLOWED` that "ignores" the corrected `ENABLEBANKING_REDIRECT_URI`
in `.env`. README step 3f documents the recovery path.

### HSTS is opt-in (`HSTS_ENABLED`, default off)

The backend is the **only** emitter: one layer (`backend-rs/src/http/mod.rs`) sets the security
headers on every response, so the gate applies to the SPA, `/api`, `/actuator`, `/mcp`, `/oauth2`
and `/.well-known/oauth-*` alike. No proxy in the image adds headers.

**Accepted values:** `true`, `1`, `yes`, `on`, case-insensitive, surrounding whitespace tolerated.
Anything else disables the header. A value that is neither one of those nor `false`, `0`, `no`,
`off` or blank logs `HSTS_ENABLED='...' not understood, HSTS disabled.` once at startup, so a typo
is visible rather than silent. Interior whitespace is deliberately *not* stripped, so `t rue`
warns instead of enabling.

The header goes out on any request the backend sees as HTTPS, which `X-Forwarded-Proto: https`
sent by a configured proxy makes true. Since the SPA calls the API on load, an ungated response pins the policy on the
very first page view. Before the single-process change the OAuth2 chain was ungated (it sent HSTS
on `/oauth2/jwks` over HTTPS with the flag off); the shared customizer closes that.

It was previously emitted unconditionally, which is a **lockout trap** once a locally-issued
certificate is in play: the browser stores the HSTS policy, then refuses to offer the "proceed
anyway" bypass for the untrusted cert — leaving no in-app recovery, only clearing HSTS state in
browser internals. Enable it only behind a publicly-trusted certificate.

Because `HSTS_ENABLED` only reaches the app through `env_file`, changing it may not recreate the
container. Use `up -d --force-recreate app` so the backend re-reads the variable. **`restart app` does not work** — it reuses the existing container, whose environment was
fixed at create time, so the new value is never seen.

> **Behavior change:** deployments already behind a TLS proxy stop receiving HSTS until they set
> `HSTS_ENABLED=true`. Intentional — the header only helps when the certificate is already trusted,
> and defaulting it on is what created the trap.

### Trusted proxy client addresses

The bundled path is `client -> Caddy -> backend`. The optional `proxy` service has
one exact IPv4 address on the dedicated internal `tls-proxy` bridge, with its default network
retained for ACME egress. It reaches the app through the bridge-only `app-tls` alias. No sidecar
joins this bridge. The backend is the edge: it trusts only `PICSOU_PROXY_IP`
(not loopback, not the private networks), and a request from any other address keeps its socket
address whatever headers it sends. Rate limiters, session metadata and audit logs share the
resolved remote address. The public origin is not restricted that way: `ForwardedOriginCustomizer`
applies `X-Forwarded-Proto` and `X-Forwarded-Host` from any peer and takes the port of the
forwarded host (bracketed IPv6 included), else a numeric `X-Forwarded-Port`, else the scheme
default, as nginx did. A proxy left out of `PICSOU_PROXY_IP` therefore keeps HTTPS logins
working; only the client address (rate limits, audit) shows the proxy instead of the browser.
`X-Forwarded-Proto: wss` counts as `https` and `ws` as `http`: Traefik sends `wss` on a WebSocket
upgrade, where nginx and Caddy send `https`. Without this, the AMEX remote browser behind Traefik
stays on "Connection lost. Retrying soon…" and its WebSocket answers `403 Cross-origin request`;
on a release older than this fix, force `X-Forwarded-Proto: "https"` with a Traefik `headers`
middleware (`customRequestHeaders`) on the Picsou router, confirmed in #1400.

Defaults in `docker/docker-compose.yml` are `PICSOU_PROXY_SUBNET=172.30.253.0/29`,
`PICSOU_PROXY_IP=172.30.253.2` for Caddy, and `PICSOU_PROXY_IP_RANGE=172.30.253.4/30`
for Docker's automatic address allocation. The app has no fixed TLS address, so `deploy.sh`
can run one-off migration containers while the live app remains up. Caddy stays outside the
allocation range, preventing the app from taking its address when it starts first. Set all
three in `docker/.env` if this subnet overlaps an existing network. The range must be inside
the subnet and exclude Caddy's address and the gateway; Caddy needs a usable host address
inside the subnet. Allow at least two usable addresses in the range for the live app and
one migration container. Compose also passes `PICSOU_PROXY_IP` to the app as its trusted
peer. The app rejects proxy values other than a plain IPv4 literal. Standalone image
runs with `PICSOU_PROXY_IP` unset trust no upstream client-address header.

The app always joins `tls-proxy`, even when the `tls` profile is disabled. Check for subnet
overlap before upgrading non-TLS installs too. If Docker reports `networks have overlapping IPv4`,
`docker compose up -d` and `deploy.sh` cannot proceed. Set all three variables above in your existing
`docker/.env` to non-conflicting values before upgrading.

For a custom proxy, set `PICSOU_PROXY_IP` to that proxy's exact address as seen by the app and
recreate the app.
Do not use a shared Docker subnet or all private networks as a trust list.

When upgrading an existing bundled TLS deployment, use the
[release deployment script](./release-deployment.md). After checking the new app container,
it force-recreates `proxy` only if it was running when deployment started. Recreation uses
`--no-deps` and preserves Caddy's certificate volumes. This applies the new `tls-proxy` attachment
and loads the `app-tls` upstream. The script requires Compose v2.17+ for
`--wait --wait-timeout 60` and waits for Caddy's health check before the API readiness probe.
After recreation it reads the active JSON config through Caddy's container-local admin API.
It requires at least one `app-tls:8080` reverse-proxy upstream and rejects other `app` or
`app-tls` targets; unrelated upstream hosts are ignored. Update operator-edited Caddyfiles
to use `reverse_proxy app-tls:8080` before deployment.
Proxy recreation, health-wait or active-config verification failure exits nonzero with a clear error, even when the API URL
points directly at the app's published HTTP port. Restarting Caddy alone
does not apply Compose network changes. Stopped or absent proxies remain untouched, even when
the `tls` profile is enabled. Migration or app cutover failures leave the proxy untouched.

Backend deployments outside the image set `PICSOU_PROXY_IP` the same way, or
`SERVER_TOMCAT_REMOTEIP_INTERNAL_PROXIES` to an exact peer expression when more than one
address is needed. When both are set, `SERVER_TOMCAT_REMOTEIP_INTERNAL_PROXIES` wins and
`PICSOU_PROXY_IP` is only validated; Compose always passes `PICSOU_PROXY_IP`, so it can stay
in the file.

The backend tests cover it: `forwarded_for_only_from_the_trusted_proxy` and
`forwarded_origin_from_any_peer` (`backend-rs/src/http/client_ip.rs`), then, on the running
server, `the_client_address_comes_from_the_trusted_proxy_only` and
`hsts_only_when_enabled_and_secure` (`backend-rs/tests/integration/foundation/security.rs`). See [CORS & cookie security](./security-cors-cookies.md) and the
[proxy address ADR](../decisions/2026-10-31-trusted-proxy-client-address.md).

`docker/tests/test_proxy_client_ip.py` starts fresh isolated Compose projects with real Caddy
and a lightweight app stand-in. It preserves the shipped network attachments and startup
dependency, checks default and custom addresses, waits for Caddy's health check, and probes
the `app-tls` upstream. It also runs a one-off app container alongside the live app to cover
repeat deployments. The fixtures create explicit randomized subnets for static test
addresses, retrying subnet overlaps for compatibility with Docker versions used in CI.
The Compose tests publish no host ports and remove their test containers, networks and volumes.
Both live cases reserve an unused private subnet and use an external test network, so an existing
install or concurrent test can keep its bridge. The defaults case asserts the rendered defaults
before substituting its reserved /29; the custom-addresses case derives all three environment
values from its reserved /28 and asserts their Compose interpolation before startup.
Network allocation retries across
multiple private `/16`s on overlap; a timed-out Docker availability check skips rather than
failing test collection.
`docker/tests/test_deploy_integration.py` also upgrades a running Caddy from the old
default-network-only layout and verifies the new network, active upstream, preserved CA
and HTTPS API response through the deployment script.

### Key files

- `docker/Dockerfile` — main image, 3-stage build
- `docker/docker-compose.yml` — orchestration (app + proxy + opt-in connector sidecars + PostgreSQL + volumes)
- `docker/compose.sqlite.yml` — embedded SQLite orchestration (app + opt-in browser connector sidecars + volumes)
- `docker/Caddyfile` — optional TLS terminator (profile `tls`)
- `services/tr-auth/Dockerfile` — tr-auth sidecar image
- `services/bourse-direct-auth/Dockerfile` — Bourse Direct sidecar image
- `services/fortuneo-auth/Dockerfile` — Fortuneo sidecar image
- `docker/Dockerfile` — non-root runtime stage, the Rust backend as PID 1 (secrets: `backend-rs/src/crypto`, trusted proxy: `backend-rs/src/config.rs`)

### Flow

```
docker compose -f docker/docker-compose.yml up        # COMPOSE_PROFILES selects the connectors
  → data-permissions (one-shot: chown -R 1000:1000 /data)
  → picsou:latest  (the backend, :8080, serves the SPA and the API, uid 1000)
  → postgres:16-alpine (:5432)
  enabled connectors only:
  → docker-tr-auth (uvicorn:8001)
  → revolut-auth (uvicorn:8002, internal only)
  → bourse-direct-auth (uvicorn:8001, internal only)
  → amundi-auth (uvicorn:8001, internal only)
  → bourso-auth (uvicorn:8001, internal only)
  → caisse-epargne-auth (uvicorn:8001, internal only)
  → banque-populaire-auth (uvicorn:8001, internal only)
  → bnp-auth (uvicorn:8001, internal only)
  → fortuneo-auth (uvicorn:8001, internal only)
  → corum-auth (uvicorn:8001, internal only)
  → cmes-auth (uvicorn:8001, internal only)
  → natixis-auth (uvicorn:8001, internal only)
  → amex-auth (uvicorn:8001, internal only)
  → degiro-auth (uvicorn:8001, internal only)
```

`/mcp` is the embedded MCP HTTP+SSE transport (access-key auth). The backend streams it
with no proxy buffering or timeout. It never answers a backend prefix with
`index.html`, so a missing MCP route is a 404, not HTML.

### Moving the stack to another machine

Git has the images’ source, not the live install. Postgres lives in the `pgdata` volume;
JWT / encryption / DB password live in `picsou_data` (`/data/.secrets/`). Copy **both**
or Finary and bank secrets in the database will not decrypt. With the `tls` profile, also copy
`caddy_data`: it holds the internal CA's root key, and a new one makes every device that trusted
the old root reject the certificate.

Always copy `docker/.env` too. Postgres applies `POSTGRES_USER`, `POSTGRES_DB` and
`POSTGRES_PASSWORD` only when it initialises an empty volume, so a restored volume keeps the
source's values, and `COMPOSE_PROFILES` and `APP_SIDECAR_API_KEY` decide which connectors start.

Volume names are prefixed with the Compose project name: `docker` by default when you run from
the repository root, or the value you pass with `-p` (an install started with `-p picsou_prod`
uses `picsou_prod_pgdata`). Set `PROJECT` to that name on both machines. `docker run -v` creates
a missing volume empty, so the backup checks each one first. The archives hold the database, the
encryption key and the CA key: they are created owner-only (`umask 077`, owned by you rather than the container's root),
and must never be committed.

On the source machine, from the repository root:

```bash
PROJECT=docker
VOLUMES="pgdata picsou_data"   # add caddy_data with the tls profile
docker compose -p "$PROJECT" -f docker/docker-compose.yml stop
for v in $VOLUMES; do
  docker volume inspect "${PROJECT}_$v" >/dev/null && rm -f "$v.tar.gz" &&
    docker run --rm -v "${PROJECT}_$v:/from:ro" -v "$PWD:/to" alpine \
      sh -c "umask 077 && tar czf /to/$v.tar.gz -C /from . && chown $(id -u):$(id -g) /to/$v.tar.gz"
done
ls -l ./*.tar.gz   # one owner-only archive per volume; a missing one was reported above
```

Copy the archives and `docker/.env` to the target. On the target, after cloning, put
`docker/.env` in place and restore the volumes **before** the first `up`:

```bash
PROJECT=docker
VOLUMES="pgdata picsou_data"   # add caddy_data with the tls profile
for v in $VOLUMES; do
  docker volume create "${PROJECT}_$v"
  docker run --rm -v "${PROJECT}_$v:/to" -v "$PWD:/from:ro" alpine tar xzf "/from/$v.tar.gz" -C /to
done
docker compose -p "$PROJECT" -f docker/docker-compose.yml up -d
```

### Building a release archive

```bash
COMPOSE_PROFILES=all-connectors docker compose -f docker/docker-compose.yml build
docker save ghcr.io/cloeille/picsou-finance:latest \
  ghcr.io/cloeille/picsou-finance/tr-auth:latest \
  ghcr.io/cloeille/picsou-finance/revolut-auth:latest \
  ghcr.io/cloeille/picsou-finance/bourse-direct-auth:latest \
  ghcr.io/cloeille/picsou-finance/amundi-auth:latest \
  ghcr.io/cloeille/picsou-finance/bourso-auth:latest \
  ghcr.io/cloeille/picsou-finance/caisse-epargne-auth:latest \
  ghcr.io/cloeille/picsou-finance/banque-populaire-auth:latest \
  ghcr.io/cloeille/picsou-finance/bnp-auth:latest \
  ghcr.io/cloeille/picsou-finance/fortuneo-auth:latest \
  ghcr.io/cloeille/picsou-finance/corum-auth:latest \
  ghcr.io/cloeille/picsou-finance/cmes-auth:latest \
  ghcr.io/cloeille/picsou-finance/natixis-auth:latest \
  ghcr.io/cloeille/picsou-finance/amex-auth:latest \
  ghcr.io/cloeille/picsou-finance/degiro-auth:latest \
  | gzip > picsou-release.tar.gz
# On target machine:
docker load < picsou-release.tar.gz
```

### Release channels

| Channel | Tag | What it is | When it moves |
|---|---|---|---|
| Stable | `stable`, also named `latest` | the newest release | at each release, about every week or two |
| Nightly | `nightly` | a commit of `main` whose CI run is green | when a maintainer runs **Publish nightly** |
| One version | `1.3.0`, `1.3`, `1`, `sha-<short>` | that release, line or commit | see the tags in `docker.yml` |

`PICSOU_TAG` in `docker/.env` picks the tag of the app and of every connector in both Compose files. The
default is `latest`. The app and its connectors must run the same version, so set the variable
rather than the tag of one image.

A nightly may carry migrations that no release has yet. Back up first, and expect to stay on `nightly`
until the next release: an older image [refuses to start](#starting-an-older-image-on-a-newer-database) on
a database that a newer one migrated.

To publish a nightly, run Actions > **Publish nightly** > **Run workflow**. The run takes the newest green commit
of `main`, and its summary links what that commit adds to the last release. The app shows
`nightly-<short sha>` as its version ([why it works this way](../decisions/2026-12-23-stable-and-nightly-channels.md)).
The same run then builds the [desktop nightly](desktop-app.md#nightly-channel) from that commit.

### Pulling from GHCR

The app, the demo frontend (`ghcr.io/cloeille/picsou-finance/demo`, see
[demo mode](demo-mode.md#published-image)) and every sidecar image are published by
`.github/workflows/docker.yml` (matrix build, one entry per image, the sidecars listed
from `services/*-auth` by `.github/scripts/sidecars.py`) **only after CI is green**: backend tests, frontend
lint/typecheck/unit, Playwright e2e, every sidecar's image tests, the Compose sidecar build
and the workflow inventory, then the `ci-ok` gate. `ci.yml` calls that workflow on a successful `push` to `main` or a
version tag — not on pull requests, so a failing test never produces `sha-<short>` / `latest` / `stable` /
semver. `docker.yml` has no `workflow_dispatch`: a manual run would publish without that gate.

Pushes to `main` run one at a time. While a run is in progress, only the newest waiting push
keeps its place, so a commit merged in a burst may have no `sha-` image ([why](../decisions/2026-12-23-one-main-ci-run-at-a-time.md)).

On a pull request, the `changes` job selects jobs by path. A new push cancels the stale run.
Editing one connector selects just that connector for image tests. Changes to `services/base`
or the CI workflow select all connectors, as do branch pushes, tags and pull requests with
at least 3000 changed files. Drafts normally skip image tests until marked ready.

The `sidecar` matrix groups up to four selected connectors by base and native architecture.
Each runner loads its base once and calls `make test-sidecar` separately for each connector.
Camoufox runs on both x86-64 and ARM64. If a test fails, the runner finishes the remaining
connectors and fails the job. A retry repeats that batch. Publishing still builds each image
separately from its pinned base digest. Adding a connector folder updates both matrices.

When CI selects both the backend and sidecars, two sidecar batches can run at once.
Four pairs of jobs each share one slot within that run. The two lints form one pair,
the deployment unit tests and Compose checks another. The sidecar base tests share
with the Compose build, and the workflow inventory shares with Playwright.
Each job still runs on a fresh machine and has its own result. Either job in a pair
can start first. Other PRs can run up to six sidecar batches in parallel.

The current full selection can use 20 slots after selection, or 17 on a tag alongside
the three signed desktop builds. CodeQL uses at most two slots when scanning Rust.
Docker publication runs up to 12 image builds at once. These limits apply per run.
Other workflows and simultaneous PRs still compete for the same account capacity.

`ci-ok` fails when a selected job did not succeed or when any job failed or was cancelled,
so it is the one CI check branch protection needs. A draft reports it as `ci-ok-draft`: only a full
run can satisfy the required `ci-ok`.

To deploy from the registry instead of building or loading a tar.gz:

```bash
# Replace 1.1.0 with the desired tag (nightly, stable, latest, or semver).
docker pull ghcr.io/cloeille/picsou-finance:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/tr-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/revolut-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/bourse-direct-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/amundi-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/bourso-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/caisse-epargne-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/banque-populaire-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/fortuneo-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/corum-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/cmes-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/natixis-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/amex-auth:1.1.0
docker pull ghcr.io/cloeille/picsou-finance/degiro-auth:1.1.0
```

Tag scheme:
- `main` push (CI green) → `sha-<short>`; [Publish nightly](#release-channels) then names one of them `nightly`
- version tag (`1.0.0` or `v1.0.0`, CI green) → semver (`1.0.0`, `1.0`), plus `1` when it is
  the highest release of its major, and `latest` and `stable` when it is the highest stable tag. A patch of an
  older line (`1.0.19` after `1.1.0`) or a prerelease (`1.2.0-rc.1`) leaves both where they are.
- `latest` and `stable` never follow `main`: a revert on `main` would hand installs that auto-update
  `:latest` an image with fewer migrations than their database already ran (#553).
- feature-branch pushes no longer publish an image (open a PR to run CI; build
  locally if you need a one-off image)

### Upgrading a 1.0.x database to 1.1.0

Merging main into 1.1.0 (1906d3a) moved migrations that the 1.0.11–1.0.18 releases had already
applied: V38 to V94, V54–V63 to V56–V65, V64 to V96. It also added comments to V51 and V55–V58,
which changes their checksum but not their SQL. The 1.1.0 image then stopped at boot with
`Migration checksum mismatch` on up to 13 versions
([#265](https://github.com/Cloeille/picsou-finance/issues/265)). Release 1.0.6 had applied today's
V36 `transaction security name` as V33 (1.0.7 renamed it, see the CHANGELOG entry for 1.0.7);
today's V33 is `budget foundation`, so a 1.0.6 database failed validation too. It is handled the
same way.

The same callback as below now handles these rows. It moves each one to its new version and, for
the five edited files, stores the new checksum. A row moves only when its old version,
description and checksum all match the 1.0.x file, and only when no other row already holds the
new version. Flyway then applies the 1.1.0 migrations that sat behind the old versions (V33–V35,
V38–V49, V54, V55, V72, V82–V85, V88–V93, V95, V97 and later) out of order. The INFO line lists
the moves:

```
Renumbered 13 legacy Flyway schema-history row(s) (issues #174, #265): V64 'backfill trade republic valuations' -> V96, ...
```

Do not run `flyway repair` on such a database: it would mark `budget categorization foundation`
(V38), `oauth2 authorization server` (V54), `account hidden` (V55) and others as applied
although they never ran. Take a backup and use the [safe release deployment](#safe-release-deployment).
If you started the 1.1.0 image with `SPRING_FLYWAY_ENABLED=false` to get past the error, follow
[the steps below](#upgrading-a-110-install-that-applied-the-old-v80v88-numbering) as well.

**Check for duplicate external account ids first.** Among the migrations a 1.0.x database has
never run, V47 `account external unique` deletes every active account that shares its
`external_account_id` and member with another active account, keeping the highest id, whatever
their provider and even for manual accounts. Their holdings, transactions and snapshots go with
them (`ON DELETE CASCADE`). V72 narrows the index to provider and non-manual accounts afterwards,
too late for the rows V47 deleted. 1.0.x never enforced this. The backend refuses to migrate
while V47 is pending and this query returns rows (`N group(s) of active accounts share an
external_account_id and member`), and nothing is changed. It checks again just before V47, with
writes to `account` blocked until V47 commits, because the running 1.0.x instance can still sync
during the migration. A duplicate that appears only then stops the upgrade at V47; the 1.1.0
migrations before V47 stay applied, and the next start resumes at V47. Check before upgrading:

```sql
SELECT member_id, external_account_id, count(*)
FROM account
WHERE deleted_at IS NULL AND external_account_id IS NOT NULL
GROUP BY member_id, external_account_id
HAVING count(*) > 1;
```

An empty result means V47 deletes nothing. Otherwise, in each group, soft-delete the accounts
you no longer need (`UPDATE account SET deleted_at = now() WHERE id = ...`), or give each account
you want to keep its own `external_account_id`. Renaming an account does not help: the query, and
V47, ignore the name. Re-run the query and upgrade only once it returns no rows. Rehearse on a
restored copy.

Covered: every 1.0.x release, including 1.0.6, whose V33 is moved to V36 (1.0.6 has no git tag;
1.0.2–1.0.5 applied no migration beyond 1.0.1's V32). `nightly` images of main between two tags
are matched row by row, so a build between 1.0.15 and 1.0.16 that applied only one of V51 and
V64 is handled too.
Builds of main from before cfc70930 shipped two V57 files and could not boot, so they left no
history to repair. A row whose checksum matches no released file is left alone, and Flyway still
rejects it.

### Upgrading a 1.1.0 install that applied the old V80–V88 numbering

Commit 2839c94 renumbered seven 1.1.0 migrations that some databases had already applied
(V80, V81 and V86–V88 became V93–V99). On those databases the 1.1.0 image failed at boot with a
Flyway validation error ([#174](https://github.com/Cloeille/picsou-finance/issues/174)), and some
operators started it with `SPRING_FLYWAY_ENABLED=false` as a workaround.

The backend now repairs the history itself. Before Flyway validates, `LegacyMigrationRenumberingCallback`
moves each legacy row to its new version, inside Flyway's transaction. A row is moved only when its
old version, description and checksum all match one of the renamed files, and only when the new
version is not in the history yet. On a fresh or already repaired database it does nothing. When it
moves rows it logs them once at INFO:

```
Renumbered 2 legacy Flyway schema-history row(s) (issues #174, #265): V80 'backfill tr crypto transaction tickers' -> V94, V81 'backfill trade republic valuations' -> V96
```

Flyway then applies the migrations the database has not run yet (out-of-order is enabled), without
re-running V93–V99.

**If you disabled Flyway as a workaround:**

1. **Remove `SPRING_FLYWAY_ENABLED=false`** from your environment. With
   Flyway off, no new migration ever runs, and Hibernate refuses to boot as soon as an entity needs
   a column a skipped migration adds (for example `bourso_session.encrypted_credentials`, V103).
2. Use the [safe release deployment](#safe-release-deployment) below. It takes a backup and
   rehearses the callback and migrations on a restored database before replacing the running app.
   The renumbering line above is expected. A failed rehearsal leaves the current app untouched.

The callback only renames history rows. It does not reconcile a schema that changed while Flyway
was off. If objects exist that the history does not record (a table or column created by hand, or
by an image that ran with Flyway disabled), the first migration that creates them again fails with
`already exists` and the application does not start. Flyway commits each migration on its own, so
only the failing one is rolled back. The renumbered rows and every migration that succeeded earlier
in that start stay applied and recorded. For example, with a history that stops at the old V80/V81
rows, V80 `widen tr and degiro session tokens` is applied and committed before V82 fails. The
release CLI's error output names the failing script and version (the redacted diagnosis in the
release runbook); at application startup the Flyway log names it. Reconcile on a restored copy first, with a reviewed, incident-specific
plan: restore a known-good pre-drift database or prove that every migration effect matches before
repairing its history. Do not simply insert the highest version, run `baseline`/`repair`, or copy
the incident's ad-hoc SQL. Issue #195's hand-created tables were missing CHECK constraints and V100's
`CREDIT_CARD` enum value despite successful Hibernate validation. History cannot prove correctness
of unrecorded or falsely recorded manual changes. Do not keep `SPRING_FLYWAY_ENABLED=false` as a
lasting fix. The release workflow deliberately refuses to guess how to reconcile that drift.

### Starting an older image on a newer database

The backend refuses to start when the database has applied a Flyway version that its image does
not ship ([#553](https://github.com/Cloeille/picsou-finance/issues/553)). Before this, Spring
Boot's default (`ignore-migration-patterns: *:future`) only logged `Schema "public" has a version
(146) that is newer than the latest available migration (128)` and the app died later in Hibernate
with `Schema-validation: missing table [amex_session]`. Now Flyway fails first:

```
Detected applied migration not resolved locally: 146.
```

Run an image at or above the database's newest version, or restore a backup taken before the newer
image migrated. Never delete rows from `flyway_schema_history` to get past it: the schema still
holds what those migrations created. This also applies to a rolling update where an old replica
restarts after a new one has migrated.

### Safe release deployment

Follow [the production release runbook](./release-deployment.md). `docker/deploy.sh` is the
authoritative upgrade path: back up, restore and rehearse the candidate image's complete Flyway
chain on a temporary database, migrate and verify the live database, then replace only the app
with that same pinned image and require a real unauthenticated `/api/auth/me` HTTP 401.
Do not use a bare `compose up` for a production upgrade.

### Build version shown in the app

The published Docker workflow computes `APP_VERSION` from the Git ref and passes
it to the main image build. Version-tag builds display the normalized tag value
in Settings → About (for example both `1.0.13` and `v1.0.13` tags display
`1.0.13`), `main` builds display `nightly-<short-sha>`, and branch builds display
`<branch-name>-<short-sha>`.

Local source builds fall back to `frontend/package.json` for the frontend About
screen. Backend runtime metadata (`/actuator/info` and the embedded MCP server
version) uses `APP_VERSION` when it is set and otherwise falls back to `dev`.
A single `APP_VERSION` build arg feeds both the frontend and backend. For a
local release-style build, pass it explicitly:

```bash
docker build -f docker/Dockerfile --build-arg APP_VERSION=1.0.13 .
```

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Bun for frontend build | Project uses bun exclusively (`bun.lock`) | npm (would need a separate lock file) |
| Browser connectors as separate containers | Keeps the main image slim (one binary, no Python/Playwright) and isolates unofficial browser protocols | Embed browser automation in the main image via supervisord |
| `python:3.12-slim` + Chromium only | Only Chromium is used (`p.chromium.launch()`); base image is ~5× smaller than `mcr.microsoft.com/playwright/python` which pre-installs all three browsers | `mcr.microsoft.com/playwright/python:v1.44.0-jammy` — included Firefox + WebKit unnecessarily (+~1.5GB uncompressed) |
| Auto-generated JWT and encryption keys on first boot | Zero-config install: user runs `docker compose up` with no pre-configuration | Require operator to set secrets manually before first boot |
| Database password never generated by the app | The app cannot set the database's password, so a generated one could only mismatch it; Compose and Helm always pass one | Generating it like the other secrets, which broke bare-metal and standalone starts against an existing database |
| `.dockerignore` excludes `docker/Dockerfile` | Prevents the Dockerfile from being part of its own build context | No exclusion (harmless but unnecessary) |

## Gotchas / Pitfalls

- **`.dockerignore` must NOT exclude `docker/` entirely.** The Compose file and `deploy.sh` live there; the runtime stage itself copies nothing from it.
- **Frontend lock file is `bun.lock`.** The Dockerfile must use `oven/bun` and `bun install --frozen-lockfile`. npm will fail.
- **`VITE_DEMO_MODE` build arg** defaults to `false`. Pass `--build-arg VITE_DEMO_MODE=true` for a demo build.
- **The backend listens on 8080** (`SERVER_PORT`) and is the only process; there is no 9090 any more.
- **`/data` must be writable by uid 1000.** Compose runs the one-shot `data-permissions` service (same image, `user: "0:0"`, `chown -R 1000:1000 /data`) before the app; `deploy.sh` runs it explicitly because it recreates the app with `--no-deps`. A bind mount whose filesystem ignores `chown` (NAS, CIFS) needs mount options `uid=1000,gid=1000` instead.
  `docker compose up app --no-deps` skips that service too: run `data-permissions` once first, with the same Compose options as the app (same `-f` files and `-p` project name, so it chowns the same volume): `docker compose -f docker/docker-compose.yml run --rm --no-deps data-permissions` from the repository root, or `docker compose run --rm --no-deps data-permissions` from `docker/`. A plain `docker run` install needs the one-off `chown` given under the main image above.
- **`SPA_LOCATION` blank means no SPA.** Nothing is served when it is empty (development uses Vite, backend tests are unaffected). A SPA file that the backend cannot read gives `index.html` for routes and a 404 for any path with a static extension. An unreadable `index.html` itself gives a 404 for every route, since there is no page to fall back to.
- **`docker/tests/header_diff.py BASE CANDIDATE`** compares status and headers of two running instances, path by path, plain and with `X-Forwarded-Proto: https`. Use it against a pre-change image to prove nothing observable changed.
- **`caddy_data` must persist.** It holds issued certificates *and the internal CA's root key*. Deleting the volume regenerates the root, invalidating the certificate every device was told to trust — everyone has to re-install it.
- **Closing the plain-HTTP `:8080` publish uses an overlay file**, `docker/docker-compose.no-http.yml` (`ports: !reset []`), not an env var. Compose cannot vary `ports` by profile, and two env-var forms were tried and rejected: `${VAR:-0.0.0.0}:8080:8080` binds IPv4 only and silently drops the `[::]` binding the unqualified short form gives (breaking IPv6 clients on *every* deployment), while the prefix form `${VAR:-}8080:8080` turns a value missing its trailing colon into `127.0.0.18080:8080` — an opaque "invalid published port" that aborts the whole stack, db and tr-auth included. Long-syntax `host_ip: ""` is rejected as an invalid IP. Requires Compose v2.24+ for `!reset`.
- **`picsou.localhost` (the `PICSOU_DOMAIN` default) only resolves on the Docker host itself** — browsers map `*.localhost` to loopback. Fine for verifying the profile works; set a LAN IP or a real domain for access from other devices. Enable Banking's portal may also refuse to register a `.localhost` redirect URL.
- **Enabling the `tls` profile against a pre-built GHCR image does not get the HSTS fix.** An image built before the HSTS gate existed still sends HSTS unconditionally — which is precisely the lockout combination with an internal-CA certificate. Pull a current image, or rebuild with `--build`.
- **Sidecar URLs live only in `backend-rs/src/sidecars.tsv`.** Compose sets no `*_AUTH_URL`; an operator `.env` value still overrides the default.
- **Bourse Direct 2FA state is process-local.** Keep `bourse-direct-auth` at one replica unless request affinity or shared pending state is added.
- **La Banque Postale state is process-local for the whole sync, not just the login.** Keep `app` at one replica (or route all `/api/lbp/*` requests for the same member to the same replica for the duration of an active sync): `/auth/keypad`, `/auth/complete`, the following reads, and a disconnect from another device must reach the backend that handled `/auth/initiate`, or the pending login is lost (`AUTH_ATTEMPT_EXPIRED`) and the generation guard misfires. Keep `lbp-auth` at one replica too: it holds the pending Chromium context, so `/keypad` and `/complete` must reach the same sidecar. A restart, rollout or redeploy of either service drops the pending state and fails the active sync; the user starts again.
- **Secrets are never regenerated.** If `/data/.secrets/jwt_secret` exists, it is reused. Deleting it will log out all users and invalidate all encrypted secrets in the DB.
- **Variable names** are the ones the Java backend read (`APP_…`, `SPRING_DATASOURCE_…`, `JWT_SECRET`): `backend-rs/src/config.rs` reads each of them by name.
- **Stale env vars removed (2026-04-19):** `TR_PHONE_NUMBER`, `TR_PIN`, `FINARY_TOTP`, `POWENS_*`, `FINARY_EMAIL`, `FINARY_PASSWORD`. Do not re-add them.

## Tests

- `python3 -m pytest docker/tests/test_proxy_client_ip.py -v` runs the Compose address and TLS
  start-order checks in Docker.
- `python3 -m unittest discover -s docker/tests -p 'test_compose.py' -v` checks the Compose
  database network isolation, `pg_isready` / `service_healthy` dependency, password expressions,
  `data-permissions` wiring, Camoufox `init: true`, container hardening (`cap_drop`, `security_opt`,
  `mem_limit`), and base/demo Dockerfile `HEALTHCHECK` definitions.

- `python3 -m pytest docker/tests/test_deploy.py -v` exercises deployment ordering and failure
  isolation against command doubles. CI runs it independently of the application tests.
- `picsou migrate` and `picsou verify` replace the Java `ReleaseMigrationCli` in `deploy.sh`
  and the Helm pre-upgrade job: the same strict history (validation, out of order, the high
  baseline and duplicate-account checks, every local script applied for `verify`), then the
  physical schema: every table, column and type and every enum label the migrations create must
  exist (`backend-rs/src/db/schema.tsv`, kept current by a test), unless the history has a
  `BASELINE` row (that schema was not built by these scripts). Unlike Hibernate's `validate`,
  this compares every column the migrations create, mapped or not, and types exactly. Output is limited to
  migration names, our own messages and SQLSTATE codes. Tested in `backend-rs`
  (`foundation::migrations`) on real PostgreSQL.
- CI builds the release image and runs `test_deploy_integration.py` against real PostgreSQL,
  the packaged binary, the normal application entrypoint, and its API route. The build goes
  through Buildx with the layer caches kept as tags of the app's package on GHCR
  (`buildcache-release-smoke`, plus the release build's `buildcache-app` from `docker.yml`), so
  crates.io and the npm registry are only contacted when the backend's manifests or `macros` crate,
  `frontend/package.json` or `frontend/bun.lock` change, or when the registry is unavailable. Only
  a push to `main` writes these tags (the `http` leg here, the base, app and demo builds in
  `docker.yml`); pull requests, release branches and tags read them, a fork's without a token.
  The Actions cache held them until its 10 GB eviction deleted layers the indexes still listed:
  see [BuildKit layer caches in GHCR](../decisions/2026-12-14-buildkit-layer-cache-in-ghcr.md).
  Cold builds from shared runners were rejected by Maven Central with `429 Too Many Requests`.
- Build validation: `docker build -f docker/Dockerfile .`.
- Backend unit tests run separately via `./mvnw test` (not in Docker build — skipped with `-DskipTests`).
- `LegacyMigrationRenumberingTest` (Testcontainers) upgrades databases built under the old V80–V88
  numbering and a fresh database to head, and checks that a second start changes nothing. It also
  builds 1.0.18, 1.0.15, 1.0.11 and 1.0.6 databases from those releases' files (the five
  comment-edited 1.0.18 files are kept verbatim under `src/test/resources/db/legacy-1.0.18`),
  upgrades them, and compares the resulting schema with a fresh database. It also checks that a
  1.0.18 database with duplicate external account ids stops before V47 without losing an account,
  also when a second connection commits the duplicate after the first check, and that account
  writes wait for V47. With a Flyway target below V47, or a baseline at or above V47 (`47.0`
  included), the check is skipped.

### Shared pending-login lifecycle

`services/base/picsou_sidecar.PendingStore` enforces each sidecar's TTL when a
completion takes an attempt. Expired states are disposed and returned as missing,
without waiting for the background sweep. Parking inserts immediately when there is
room, so retries do not wait for unrelated expired browsers to close. Only a full
store expires old entries and rechecks capacity under the lock, since another
request may fill a reclaimed slot during disposal. Routes use `put_or_raise()` so
a still-full store answers 503 with the provider's existing capacity detail;
callers dispose resources if initial parking
fails. Retrying routes transfer ownership to `repark()`, which disposes the state
if parking fails or is cancelled. A failed background sweep logs only the exception
type, keeping upstream URLs and exception messages out of logs, and continues
with the next sweep.
A retryable OTP whose state cannot be parked also answers 503 instead of promising
a retry for an attempt that no longer exists. Initiation also sweeps before
opening a new upstream client or browser.

## Links

- Related: [Trade Republic feature](./trade-republic.md) (tr-auth microservice)
