# Feature: Migration-safe release deployment

> Last updated: 2026-12-25

## Context

Issue [#195](https://github.com/Cloeille/picsou-finance/issues/195) (on the pre-1.3.0 Java backend)
upgraded application code while production Flyway was disabled. Missing schema caused API 502s; a
later hand-written recovery missed V100's `CREDIT_CARD` enum value despite successful Hibernate
validation. Static frontend HTTP 200 and the highest history version are not proof that the
packaged migrations have all been applied.

`docker/deploy.sh` is the authoritative upgrade path for `docker/docker-compose.yml`. Since 1.3.0,
the Rust backend's embedded Flyway-compatible migrator (`backend-rs/src/db/flyway.rs`) always runs
during ordinary application startup as defence in depth. The explicit migration subcommands
(`picsou migrate` and `picsou verify`) run standalone without starting the HTTP server, schedulers,
or secret bootstrap, and the Rust binary ignores any legacy `SPRING_FLYWAY_ENABLED=false` flag
(which previously existed only as a temporary pre-1.3.0 workaround for issue #174).

## Usage

Run from a checkout containing these tools on the Docker host. Requires Bash, Docker Compose v2.17+,
`flock`, `curl`, Python 3 (private Compose override generation and active proxy config validation), PostgreSQL-owner privileges to create/drop a temporary database, and sufficient
space for a full backup plus a restored copy. Configure `docker/.env` and matching sidecars as usual.
The proxy health wait uses `up --wait --wait-timeout`, supported since
[Compose v2.17.0](https://github.com/docker/compose/releases/tag/v2.17.0).
No provider login is performed by preflight. Use a 1.3.0 or later image;
earlier images do not contain the `picsou` binary's `migrate`/`verify` subcommands and fail before app replacement.
On a completely new installation, supply the documented bootstrap admin configuration or complete
the setup wizard before expecting API 401. While setup is incomplete, the real backend returns
503 `setup_required`; migrations may already have succeeded, but this tool intentionally does not
declare the application ready. Complete setup and rerun the idempotent workflow.

Before upgrading, check the new `tls-proxy` subnet `172.30.253.0/29` against existing
Docker, LAN, and VPN networks. The app always joins this bridge, so this check applies to
non-TLS installs too. If Docker reports `networks have overlapping IPv4`, both `deploy.sh` and
`docker compose up -d` cannot proceed. If it conflicts, set `PICSOU_PROXY_SUBNET`, `PICSOU_PROXY_IP`,
and `PICSOU_PROXY_IP_RANGE` together in your existing `docker/.env` before running the upgrade.
Choose an unused subnet, a usable proxy address within it, and an automatic allocation range
inside that subnet. Keep the proxy address and gateway outside the range, with at least two
usable addresses in the range for the live app and a migration container. See the
[proxy network requirements](./docker-deployment.md#trusted-proxy-client-addresses).

```sh
bash docker/deploy.sh ghcr.io/cloeille/picsou-finance:1.3.0 \
  https://picsou.example.internal "$HOME/picsou-backups" -p picsou_prod
```

The script refuses to run unless the addressed Compose project already has a `db` and an `app`
container, and prints the project name and database container it backs up. A forgotten `-p` or
`COMPOSE_PROJECT_NAME` would otherwise address a new, empty project: back up and migrate an empty
database, start a second app, and possibly probe the untouched production URL. For a first
installation only, put `--fresh` before the image to allow missing containers:
`bash docker/deploy.sh --fresh IMAGE URL BACKUP_DIR [flags...]`.

Preserve the existing Compose project name and all its flags. Additional Compose flags, such as
`-f docker/docker-compose.no-http.yml`, follow the three required arguments. Keep `tls` in
`COMPOSE_PROFILES` in `docker/.env` when you use the proxy.
Supply the real origin of this application, not another deployment behind the same proxy.
Do not include credentials, query parameters, or fragments in that URL; the probe rejects them
and disables curl's default configuration so it cannot silently inherit authentication settings.
The image reference is resolved once to an immutable local ID; every phase uses that same ID.
An already-built `sha256:` image ID can be supplied directly without a registry pull.
All deployments of one project must use the same backup directory so its lock serializes them.
The backup directory must be private: a missing one is created with mode 0700, and an existing one
with any group or other permission is refused rather than changed. Pass a dedicated subdirectory
such as `/var/backups/picsou`, not a shared directory like `/var/backups` or `$HOME`.

## Ordered gates

1. Lock deployment, require the existing `db` and `app` containers (unless `--fresh`), and resolve
   the candidate image to a runnable local image ID. Start only the database if needed.
2. Check free space: the backup directory and the PostgreSQL data directory must each have at
   least twice the current database size plus 256 MiB free. The margin covers a dump that does
   not compress, and the tables rewritten and the WAL written while the clone migrates. Then take
   a full custom-format PostgreSQL backup. The archive is retained on success and failure, with
   mode 0600 in a private directory. Store it on encrypted storage and manage retention: it
   includes sensitive financial data and encrypted bank sessions. Backups are never pruned by
   the script. The image ID of the app that is running before the upgrade is written next to it
   as `picsou-<stamp>-<pid>.previous-image` and printed as `Previous app image:`.
3. Restore it into a uniquely named temporary database on the same PostgreSQL server. Run the
   candidate image's standalone `picsou migrate`, then `picsou verify`
   (`backend-rs/src/db/release_cli.rs`), against that copy. Both subcommands validate the live
   PostgreSQL schema (`information_schema.columns` table, column, and type names plus `pg_enum`
   labels, for example `account_type` with `CREDIT_CARD`) against the embedded expected schema
   snapshot (`backend-rs/src/db/schema.tsv`). A missing or mismatched physical object fails even if
   history claims success (baselined databases skip the snapshot check). No HTTP server, scheduler,
   banking request, or secret bootstrap starts.
4. Only after clone migration and verification pass, migrate and verify the live database with
   the same image. The embedded Flyway-compatible migrator (`backend-rs/src/db/flyway.rs`) executes
   the packaged SQL (`backend-rs/migrations/`), with strict validation, out-of-order migrations,
   and the narrowly matched legacy-renumbering step (issues #174 and #265). No baseline, clean, or
   broad history repair is attempted.
5. Hand `/data` ownership to the `picsou` user with the candidate image's `data-permissions`
   service, then recreate `app` with the pinned image. Require that this project's `app` container is
   running the candidate image ID. If a bundled TLS `proxy` was running when deployment started,
   force-recreate it with `--no-deps` to apply its current networks and Caddyfile without
   replacing the pinned app again. This migrates older, default-network-only Caddy containers
   to `tls-proxy`, where `app-tls` resolves and Caddy uses the app's trusted peer address.
   Certificate and configuration volumes are preserved. Wait up to 60 seconds for the recreated
   proxy's health check with `--wait --wait-timeout 60`; recreation or health failure exits nonzero
   with a TLS proxy error before probing the API, even if the app's published HTTP port responds.
   After successful recreation, read Caddy's active JSON configuration through its container-local
   admin API. Require at least one reverse-proxy upstream dialing exactly `app-tls:8080` and
   reject other `app` or `app-tls` targets on any port. Unrelated upstream hosts are ignored,
   allowing other sites on the same Caddy. An unreadable or invalid configuration exits nonzero
   before the API probe; update the Caddyfile's `reverse_proxy` target to `app-tls:8080`.
   Stopped or absent proxies remain untouched, even when the `tls` profile is enabled.
   Then probe `/api/auth/me` without credentials.
   A bounded wait must receive HTTP **401**. Static HTML 200, redirects, gateway 502, and connection
   failure never report success.

On every exit, success or failure, an `EXIT` trap drops the temporary database and removes the
temporary credentials/configuration. The backup is retained. A `SIGKILL` or power loss skips the
trap: it can leave `<backup dir>/.deploy-*/override.yml` (0600, contains the database password)
and a `picsou_deploy_*` database behind. Remove both after such an interruption.

`verify` is read-only and checks the physical schema snapshot (`schema.tsv`) and PostgreSQL enum
labels as well as every embedded migration against successful applied rows in
`flyway_schema_history`. It rejects pending, failed, missing/unrecognized (future),
checksum/description-mismatched, and too-high-baseline migrations, not just `MAX(version)`.
Recording V101–V106 without V100 cannot conceal the gap. `migrate` fills missing migrations through
the embedded Flyway-compatible migrator; rerunning it does not execute already-applied SQL. A clone
migration also catches untracked manual objects that collide with the authoritative SQL. A schema
with falsely recorded history requires an independent audit: checksums cannot prove correctness of
manual DDL.

On failure the CLI prints a redacted diagnosis after the generic error
(`Migration command failed; database state was not accepted.`): `Command: <command>`, plus
allow-listed details depending on the failure — `Failing migration: <script>`,
`Schema validation: ...` (missing table/column, wrong column type, or missing PostgreSQL enum
labels), `Reason: ...` (checksum or description mismatch, applied version missing locally,
high baseline, incomplete inventory, or unreachable database), and `SQLState: <code>` when present.
It never prints the database URL, user name, password, SQL text, or row data.

Dump, restore, candidate CLI, or clone validation failures leave the current application running
and do not migrate the live schema. The rehearsal database contains sensitive production data too;
it is dropped on normal exit or interruption. After a host crash, inspect and remove stale copies.
Never publish dumps, complete container environment, SQL values, or banking credentials.

### Scope and limits

This is not a zero-downtime promise. Live migrations must remain compatible with the old running
binary (expand/contract); destructive changes require a planned offline upgrade. The migrator commits
successful migrations individually, so a later live failure may leave earlier changes applied even
though the old app was not replaced. The clone is a consistent snapshot, not a lock on ongoing
production writes. This tool changes only `app`; install/start matching sidecars separately and keep
`APP_SIDECAR_API_KEY` synchronized. A fresh installation still needs its sidecars and first-launch
configuration; the migration task itself starts no sidecars.

For manually patched issue #195 databases, rehearse a reviewed incident-specific reconciliation
on a restored copy. Do not copy the old ad-hoc SQL, insert only the highest history version, or
use `baseline`/`repair` as a shortcut. The incident's manual tables lacked CHECK constraints, and
V100 was absent even though startup succeeded. Restore a known-good pre-drift database or prove
all migration effects identical before recording their history. The workflow fails closed rather
than guessing that reconciliation.

## Backup, rollback, and API verification

Also securely back up `picsou_data` and operator configuration/key files before upgrading. A database
archive does not preserve the crypto key needed to decrypt stored credentials. The script records
the previous app image ID in the backup directory; keep that image locally and do not prune it
during the upgrade.

**CIC and Crédit Mutuel account selection.** The previous release rejects the migration
history as soon as PostgreSQL V182 commits in step 4, before Compose replaces the app
or checks its health. The old process may still answer requests but cannot restart on
that database. The same restriction applies to SQLite once V29 commits. It applies
even if the new tables are empty and nobody has synced a bank account.

If the upgrade stops there, block writes and check the migration history on a copy.
Prefer fixing the new version to keep changes since the backup. If you need to go back,
preserve the failed upgrade separately and reconcile later writes before reopening access.

- **PostgreSQL** follows the database restore procedure below. Use the pre-upgrade
  archive, earlier image and matching keys.
- **Docker with SQLite** needs an offline copy of the complete `/data` volume taken
  before the upgrade. Stop the app. Restore that copy into a clean volume, including
  any SQLite WAL files, `.secrets/` and `keys/`. Use the matching external secrets
  if configured. Check the restored volume with the earlier image in isolation.
- **Desktop** keeps its own backup. For a failed migration, use the
  [Desktop restore procedure](desktop-app.md#updates-and-failed-migrations-588)
  before reinstalling the previous version.

The cutover passes the database user and password to the new `app` container through a temporary
Compose override, so they appear in its environment (`docker inspect`) the same way as values from
`.env`. They differ from the checked-in Compose specification only in form; a later plain
`docker compose up` recreates `app` from `.env` as usual. Anyone allowed to run `docker inspect`
already has full control of the host's containers. No automatic production restore
is attempted, because it would silently discard writes made since backup.

- **Preflight failure:** leave the old API running. Investigate and reconcile drift on a restored
  copy. Rerun without bypassing the gate or schema validation.
- **Live migration failure:** retain the backup and inspect migration history with an approved
  diagnostic plan. Do not assume earlier migrations were rolled back or blindly retry manual SQL.
- **API failure after cutover:** restore the image in `picsou-<stamp>-<pid>.previous-image` only if that binary is compatible
  with the upgraded schema. Test this against the migrated clone first. Future-history validation
  may prevent arbitrary downgrade. Verify the API again.
- **Database restore needed:** schedule downtime, block writes and stop app/schedulers. Restore the
  retained custom-format archive into a clean database with `pg_restore --exit-on-error --no-owner
  --no-acl`, reconnect the matching old image, and preserve its crypto-key volume. Rehearse on a
  separate database first. Explicitly approve loss of writes after backup before reopening access.

Independent verification through the actual proxy:

```sh
curl --silent --show-error --max-time 10 --output /dev/null \
  --write-out '%{http_code}\n' https://picsou.example.internal/api/auth/me
# Expected without authentication: 401. Frontend-only 200 does not count.
```

Inspect history with `docker compose ... exec -T db psql`, resolving credentials inside the database
container. Do not put passwords in command arguments or print `compose config` into reports.

## Desktop release assets

Publishing a GitHub Release runs `.github/workflows/desktop-release.yml`, which copies each desktop
installer to a version-less name (`Picsou-macOS-arm64.dmg`, `Picsou-Windows-x64.exe`,
`Picsou-Linux-x64.AppImage`) before uploading so `README.md` can link to
`/releases/latest/download/<name>`. The versioned installers and `latest.json` stay untouched for
the in-app updater; see [Desktop app](./desktop-app.md#releases-and-updates-591).

## Tests

- `python3 -m pytest docker/tests/test_deploy.py -v`: real shell script exercised against command
  doubles, checking ordering, failure isolation, cleanup, image pinning, real API readiness gates,
  refusal of an unknown Compose project, the post-cutover image check, the backup-directory mode,
  the previous-image record, and the free-space check. It also checks that a running TLS proxy
  is recreated after the app check and before the API probe, while migration or cutover failures
  leave it untouched and proxy recreation or health-wait failures return nonzero without reporting
  deployment success. Active-config checks cover nested routes, the required `app-tls:8080`
  target, rejection of legacy/mixed app targets, unrelated upstreams, malformed or missing config,
  and admin API query failures. Absent proxies are not started or queried.
  Stopped proxies stay stopped whether or not `tls` is in `COMPOSE_PROFILES` or passed as
`--profile tls`.
  CI also runs `shellcheck -x docker/deploy.sh`.
- `backend-rs/src/db/release_cli.rs` and `backend-rs/src/db/flyway.rs` unit tests (`make unit-backend`,
  no Docker): database URL/credential precedence (`DATABASE_URL`, `SPRING_DATASOURCE_*`,
  `POSTGRES_PASSWORD`), Flyway checksum parity, unique migration versions,
  and advisory lock compatibility.
- `backend-rs/tests/integration/foundation/migrations.rs` and
  `backend-rs/tests/integration/db_dual_engine.rs` (`make integration-backend`, PostgreSQL 16):
  Flyway history parity (`writes_the_history_flyway_writes`), expected schema snapshot parity
  (`the_expected_schema_is_the_one_the_migrations_build`), compiled `picsou migrate`/`verify`
  subcommands (`the_release_cli_migrates_and_verifies_like_the_java_one` — repeated migration,
  incomplete history, column drift, baseline handling, and config errors), `PICSOU_SECRETS_DIR` resolution
  (`release_cli_reads_same_database_config_as_server`), future-version and
  checksum failures, out-of-order lower-version gaps, legacy history renumbering, and
  `release_cli_reads_same_database_config_as_server` (including SQLite `migrate`/`verify`).
- `PICSOU_RELEASE_TEST_IMAGE=<built-image> python3 -m pytest docker/tests/test_deploy_integration.py -v -s`:
  full isolated production Compose smoke test using synthetic data. It covers refusal of an unknown
  project without `--fresh`, the packaged `picsou` binary's `migrate`/`verify` subcommands, normal
  entrypoint/API 401, repeat deployment with data preserved,
  an upgrade from the old default-network-only Caddy layout to `tls-proxy` with the current
  `app-tls` upstream (restoring the current Caddyfile before each recreation), HTTPS API 401 using the preserved internal CA,
  missing physical schema and future-history failures that leave the running API untouched. CI builds
  the actual release image (layer-cached, see [Docker deployment](./docker-deployment.md#tests)) and
  runs it. With no image supplied, only this expensive integration test skips.
- Migration CLI errors return nonzero with an allow-listed diagnosis (`Command:`,
  `Failing migration:`, `Schema validation:`, `Reason:`, `SQLState:`), naming the table, column,
  migration, or enum while never printing the database URL, user name, or password.
- Not covered: an image pulled from a registry under the containerd image store. The script checks
  that the resolved ID is runnable and fails early otherwise; pass the local `sha256:` image ID then.

Related: [Docker deployment](./docker-deployment.md), [Flyway schema ownership](../decisions/2026-01-01-flyway-schema-ownership.md).
