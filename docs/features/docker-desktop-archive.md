# Feature: Encrypted archive to move between Docker and desktop

> Last updated: 2026-12-17 (import dialog in Astryx)

## Context

A Docker install (PostgreSQL or SQLite) and the desktop app (SQLite) each keep their data and
their encryption key in places the other does not read. `picsou export-archive` packs one instance
into a single passphrase-protected file, and `picsou import-archive` restores it on a SQLite
install or into a Docker PostgreSQL database. Slices 1 to 4 of #865: the format, the commands
for a SQLite and for a PostgreSQL target, and the HTTP API the setup screen (import) and Settings
(export) call. The buttons that drive them are described under [UI](#ui).

## How it works

### Usage

The passphrase comes from `PICSOU_ARCHIVE_PASSPHRASE` only (at least 12 characters, never
printed). Prompt for it without echoing and pass the variable by name so the value stays out of
shell history and command-line arguments. The commands read the database from `DATABASE_URL` or
`SPRING_DATASOURCE_URL`, like `picsou migrate`.

Docker, export (PostgreSQL or SQLite source):

```bash
read -rs -p "Archive passphrase: " PICSOU_ARCHIVE_PASSPHRASE; echo
export PICSOU_ARCHIVE_PASSPHRASE
docker compose exec -e PICSOU_ARCHIVE_PASSPHRASE app \
  picsou export-archive /data/picsou.picsou-archive
unset PICSOU_ARCHIVE_PASSPHRASE
docker compose cp app:/data/picsou.picsou-archive .
```

The archive holds the database, `crypto_key`, and the Enable Banking key when the instance has
one (its key file, else the inline `ENABLEBANKING_PRIVATE_KEY`). It never holds `jwt_secret`,
`sidecar_api_key`, `postgres_password`, logs or backups. The export never replaces an existing
output file.

Desktop, import. **Stop the app first**: the import refuses to run while a Picsou has the
database open, and holds an exclusive lock on `<db>.lock` (shared with `SqliteDb::open` and
SQLite exports) through placement and rollback so startup cannot open a half-replaced database.
Set the variables the desktop shell sets, with `<data>` the app's data directory (quoted so paths
containing spaces, such as macOS `Application Support/Picsou`, stay one argument):

```bash
read -rs -p "Archive passphrase: " PICSOU_ARCHIVE_PASSPHRASE; echo
export PICSOU_ARCHIVE_PASSPHRASE
DATABASE_URL="sqlite:///<data>/picsou.db" \
PICSOU_SECRETS_DIR="<data>/secrets" \
ENABLEBANKING_PRIVATE_KEY_PATH="<data>/secrets/enablebanking-private.pem" \
picsou import-archive picsou.picsou-archive
unset PICSOU_ARCHIVE_PASSPHRASE
```

To replace a target database that already holds users, pass `--replace`:

```bash
read -rs -p "Archive passphrase: " PICSOU_ARCHIVE_PASSPHRASE; echo
export PICSOU_ARCHIVE_PASSPHRASE
DATABASE_URL="sqlite:///<data>/picsou.db" \
PICSOU_SECRETS_DIR="<data>/secrets" \
ENABLEBANKING_PRIVATE_KEY_PATH="<data>/secrets/enablebanking-private.pem" \
picsou import-archive picsou.picsou-archive --replace
unset PICSOU_ARCHIVE_PASSPHRASE
```

Pass `--help` (or `-h`) to `picsou export-archive` or `picsou import-archive` to print usage without
requiring a database URL.

The key is written to `PICSOU_SECRETS_DIR/crypto_key`, the only place the server reads it from
besides `CRYPTO_ENCRYPTION_KEY` (an import is refused when that variable holds a different key).

An import into a database that has any user is refused unless `--replace` is given. With
`--replace` (or on an empty target) the old `picsou.db` (with `-wal`/`-shm`/`-journal`) and
replaced keys move to `<data>/backups/<unix-seconds>-before-import/` first (seconds zero-padded to
12 digits, like the desktop upgrade backups). If the archive does not contain an Enable Banking
key, any existing Enable Banking key file on the target is left in place and is not moved to
backups. The target's `jwt_secret` is kept: users sign in again.

Docker, import into PostgreSQL (slice 3). Stop the app first: it reads `crypto_key` once at
startup and keeps it in memory, so a running app would serve requests with the old key against
rows sealed with the archive's key. Copy the archive into the stopped container, run the import as
a one-off container of the same `app` service (same `/data` volume, so the same
`PICSOU_SECRETS_DIR`, and the same PostgreSQL datasource), then start the app:

```bash
if ! docker compose stop app; then
  echo "The app did not stop. The import did not run." >&2
elif ! docker compose cp picsou.picsou-archive app:/data/; then
  echo "Archive copy failed. The import did not run." >&2
else
  read -rs -p "Archive passphrase: " PICSOU_ARCHIVE_PASSPHRASE; echo
  export PICSOU_ARCHIVE_PASSPHRASE
  if docker compose run --rm -e PICSOU_ARCHIVE_PASSPHRASE app \
    import-archive /data/picsou.picsou-archive; then
    docker compose start app
  fi
  unset PICSOU_ARCHIVE_PASSPHRASE
fi
```

The import runs only when the app stopped and the archive was copied: a running app would keep
the old key in memory, and a failed copy could leave an older archive at the same path. The app
starts only when the import exits 0; the passphrase is unset either way. After a failed
import the app stays stopped: read the error, and recover first when it reports an unknown commit
result or an incomplete rollback (see the recovery notes below). `docker compose run` does not
publish the service's ports, and the image's entrypoint is `picsou`, so the command is the
subcommand alone.

Without `--replace` the import is refused when the database has any user. To load an archive
into a database that already holds data, add `--replace` to the `import-archive` command above.
**`--replace` empties every application table (`TRUNCATE`) and keeps no copy of the old rows:
take a `pg_dump` first and keep it until the imported data is checked.**

```bash
if docker compose exec -T db sh -c 'pg_dump -U "$POSTGRES_USER" "$POSTGRES_DB"' > picsou-before-import.sql.part; then
  mv picsou-before-import.sql.part picsou-before-import.sql
else
  rm -f picsou-before-import.sql.part
  echo "pg_dump failed. Do not run the import with --replace." >&2
fi
```

The dump is written to a temporary file and kept as `picsou-before-import.sql` only when `pg_dump`
exits 0. After a failed dump there is no backup: fix the cause and dump again before any
`--replace`.

The import runs Flyway on the target first, so an archive from a SQLite install (or an older Picsou)
lands on the current schema. `crypto_key` goes to `PICSOU_SECRETS_DIR/crypto_key` (required); the
old key moves to `backups/<unix-seconds>-before-import/` beside `PICSOU_SECRETS_DIR`.
`CRYPTO_ENCRYPTION_KEY`, when set and different, is refused, as for SQLite.

### HTTP API

Both routes take the passphrase in the request, never from `PICSOU_ARCHIVE_PASSPHRASE` (only the
commands read that variable). It follows the same rule (at least 12 characters), is never logged,
never echoed in an error and never written to disk. Errors carry a stable `code`.

**`POST /api/setup/import-archive`** (anonymous, `multipart/form-data`: file part `archive`, text
part `passphrase`). Allowed on the first screen only: setup not complete and no account yet
(otherwise `409 SETUP_ALREADY_STARTED`, or `410` once setup is complete). In Desktop Mode it
needs the gate of the app's own window like every `POST /api/setup/**`. Rate-limited like the
other setup routes (10 per minute per IP). The body is not capped by the 1 MiB anonymous cap but
by `PICSOU_ARCHIVE_MAX_UPLOAD_BYTES` (default 192 MiB); one upload at a time. The whole body must
arrive within 10 minutes (`408 UPLOAD_TIMEOUT`), so a client that stalls cannot hold the upload
slot. The file is held in memory while it is opened: it is decrypted in place, then the database
inside is read beside it and refused above the same limit once decompressed
(`413 ARCHIVE_TOO_LARGE`). The peak is about twice the limit, 384 MiB at the default, plus the
rest of the process. The upload buffer is sized once when the request announces its length, and
grows by 8 MiB steps, never past the limit, when it does not: a chunked request needs no more
than an announced one. The default stays under the 512 MiB `mem_limit` of the `app` service in
`docker/docker-compose.yml`. An instance with a bigger database and more memory raises the limit.
The plain zip stays in memory until it is written to the staging folder: it is the copy that gets
staged, so it is not dropped before the database is read.
The commands (`import-archive`) read the file from disk and keep the 1 GiB entry cap.

Requirements of the route (the commands have the same ones):

- On PostgreSQL, `PICSOU_SECRETS_DIR` must be set. It gives the data folder to stage in (its
  parent) and the place of `crypto_key`. Without it the route answers `409 IMPORT_UNAVAILABLE`
  (`StagingUnavailable`).
- `CRYPTO_ENCRYPTION_KEY` must not be set in the environment, unless it is the archived key. The
  server uses that variable over any key file, so an archive with another key would not decrypt;
  the route answers `409 KEY_OVERRIDDEN`. Unset it (and move the key into
  `PICSOU_SECRETS_DIR/crypto_key`) before importing.

The route runs every check that needs no access to the target, then **stages** the archive and
asks the server to restart. It never changes the live database or key:

| Status | `code` | Meaning |
|--------|--------|---------|
| 202 | — | `{"restarting": true, "tables": n, "rows": n}`; poll `/api/setup/status` |
| 400 | `PASSPHRASE_REQUIRED`, `PASSPHRASE_TOO_SHORT`, `WRONG_PASSPHRASE`, `NOT_AN_ARCHIVE` | nothing staged |
| 400 | `UPLOAD_MALFORMED`, `ARCHIVE_PART_MISSING`, `PASSPHRASE_INVALID` | not multipart, no `archive` part, passphrase not UTF-8 |
| 409 | `KEY_OVERRIDDEN` | `CRYPTO_ENCRYPTION_KEY` is set and differs from the archived key |
| 409 | `IMPORT_UNAVAILABLE`, `IMPORT_ALREADY_STAGED`, `IMPORT_IN_PROGRESS`, `SETUP_ALREADY_STARTED` | no data folder (PostgreSQL without `PICSOU_SECRETS_DIR`) or no key destination, already staged, busy, not a fresh instance (checked before the upload is read and again before the restart: an account created meanwhile discards the staging) |
| 408 | `UPLOAD_TIMEOUT` | the body took more than 10 minutes to arrive |
| 413 | `ARCHIVE_TOO_LARGE` | over the limit, announced or not, or a database inside that is over it once decompressed; every part counts, and the passphrase is capped at 1024 bytes |
| 422 | `CORRUPT_ARCHIVE`, `ARCHIVE_TOO_NEW`, `VERIFICATION_FAILED` | damaged file, or a newer Picsou is needed |

**Staging.** The decrypted archive goes to `<data dir>/import-pending/archive.zip` (folder 0700,
file 0600), built in a scratch folder and renamed into place so a crash never leaves a half-staged
import. `<data dir>` is the folder of the SQLite file, or the parent of `PICSOU_SECRETS_DIR` on
PostgreSQL (the `/data` volume in Docker); with neither, the route answers
`409 IMPORT_UNAVAILABLE`. Why decrypted and not the sealed file: the passphrase must not be kept
anywhere, and the next start has nobody to ask for it. The staged file holds what `picsou.db`
and `crypto_key` already hold in the same folder, with the same permissions; it is removed once
applied, or moved to `backups/`.

**Restart.** `AppState.restart` (a `RestartSignal`) is set after staging, once the instance has been
found fresh a second time (an account created while the archive was uploaded and checked deletes
the staging and answers `409 SETUP_ALREADY_STARTED`). `run` stops serving
gracefully (requests in flight finish, the database closes) and returns `Exit::Restart` instead
of `Exit::Stopped`.

- Docker and bare metal: `main.rs` loops in-process: it loads the configuration again, binds the
  same address again and calls `serve`. It does not rely on a restart policy of the container.
- Desktop: `Ready::serve` returns `Exit::Restart`, the supervisor stops the sidecars and the
  backend, and the app relaunches itself (`AppHandle::restart`, as the updater does), so the new
  process gets a new gate token and the window reloads from the first screen.

**Applying.** `picsou::start` calls `db::archive::apply_pending` before it opens the database.
It checks the target again, so an account created since the staging makes the import fail
instead of overwriting it, then places the archive as `import-archive` does. One outcome per
staged import, held by the process that applied it:

- done: the staging folder is renamed out of `import-pending` (to `.picsou-applied-<unix-seconds>`)
  and then deleted, so a folder that cannot be deleted is never applied a second time. If the
  rename and the delete both fail (a data folder that cannot be written), a `.applied` file is
  written inside `import-pending`: the next start applies nothing, reports nothing, and tries to
  delete the folder again. Only when that file cannot be written either does the next start find
  an import to apply, fail with `TARGET_NOT_EMPTY` and set it aside; the log then names the
  folder to remove by hand. The
  archived key is loaded (a `CRYPTO_ENCRYPTION_KEY` in the environment always wins and was already
  checked). Outcome `done` with the table and row counts.
- failed, for an import whose rollback completed: the data and keys stay as they were, the staging
  folder moves to `backups/<unix-seconds>-failed-import/` (deleted if it cannot move: it is never
  applied twice), outcome `failed` with the error `code`. The server still starts.
- PostgreSQL unreachable: neither; the start fails and the staging is kept for the next start.
- Unknown state: the start fails with the error, the staging folder and any key already placed are
  kept, and no `failed` outcome is reported. This covers `CommitUnknown` (the `COMMIT` reply was
  lost, so the rows may be stored and only the archived key decrypts them) and
  `RollbackIncomplete` (a step of the rollback failed, so the previous data is not guaranteed).
  Check which rows the database holds and which key matches them, as the error says. If the rows
  are the imported ones, delete `import-pending` and keep the archived key. If they are the old
  ones, delete `import-pending` and put the old key back from `backups/`. Without that, the next
  start applies the staging again: on stored rows it reports `TARGET_NOT_EMPTY` and sets the
  staging aside, with the archived key in place.

**`GET /api/setup/status`** gains `archiveImport`, absent when there is nothing to say:
`{"state": "pending"}` (staged, restarting), `{"state": "done", "tables": n, "rows": n}` or
`{"state": "failed", "code": "..."}`. While setup is not complete every read returns it. Once
setup is complete (the usual case: an archive comes from a working instance) the first read
returns it and clears it. It is memory only: a later restart reports nothing.

**`POST /api/admin/archive`** (admin session, JSON `{"passphrase", "reAuth"}`). Same proof as
`POST /api/me/export`: `reAuth` (`totpCode` when 2FA is on, `password` otherwise) or the
`reauth_proof` cookie; `401 REAUTH_FAILED` otherwise. Limited like the other exports (5 per hour
per user). The sealed file is built in a scratch folder under the data folder and streamed as
`picsou-<date>.picsou-archive` (`application/octet-stream`, `Cache-Control: no-store`); the folder
is deleted when the stream ends or the client drops. Works on a PostgreSQL and a SQLite source.
In Desktop Mode the quick-start account has a random password nobody knows, so the window's gate
can stand in for the proof (`reauth::verify`, the same path as `/api/me/export`). It does so only
for the account autologin signs in (`desktop::autologin_admits`): the desktop password lock is
off, the user is the primary active account, and 2FA is off. With the lock on, or for any other
account, a request from the window needs the normal `reAuth` like any other client. A browser on
the same machine without the gate also needs it: the UI asks the user to set a password in
Settings first.

### UI

Both screens reuse the same pieces; nothing here adds a design language.

**Import (first screen only).** `ImportArchiveEntry` renders a secondary ghost button, "J'ai déjà
des données Picsou" / "I already use Picsou", under the primary action of the desktop welcome
(`DesktopWelcomeStep`) and of the Docker wizard intro (`SetupStepIntro`). It shows only while
`GET /api/setup/status` says `state: PENDING_ADMIN` and `needsSetup`, and never in demo mode.
`ImportArchiveDialog` (`pages/setup/components/`) is the single dialog behind it:

1. **Form.** An Astryx `FileInput` (`accept=".picsou-archive"`, the chosen name shown), the
   passphrase in the shared `PasswordField` with its show toggle, at least 12 characters (counted
   like the server, in characters), and a short list: data, settings and bank connections are
   restored, you sign in again with your previous account, and the server (Docker) or the whole
   app window (desktop) restarts. The import button is never disabled: a first press with a field
   missing says under that field what is missing, puts the focus on it and sends nothing. While
   the import runs the dialog is `purpose="required"`, so Escape and the backdrop cannot close it.
2. **Upload.** `POST /api/setup/import-archive` as multipart with `onUploadProgress`; the dialog
   cannot be closed meanwhile. A refusal keeps the form open with the file and an error mapped from
   its `code` (`setup.archive.errors.<CODE>`, one message per code of the table above, plus
   rate limit, 410, 403 and a dropped connection); the passphrase is never displayed back.
3. **Restart.** "Import en cours" while `waitForArchiveImport` polls `GET /api/setup/status` every
   1.5 s for up to 5 minutes. Network errors are expected (Docker restarts in-process, the desktop
   relaunches its window, which may simply reload the page) and only switch the line to "waiting for
   the server". `pending` keeps waiting; a reload during the restart reopens the dialog on it.
4. **Outcome.** `done`: tables and rows restored, button to `/login` (the imported accounts; the
   wizard's cached status is invalidated only then, as it would unmount the dialog earlier).
   `failed`: the message for its `code`, "none of your current data was changed", retry. Timeout:
   check again. A `done` already read by another request (complete setup, no report) is still
   shown as done, using the counts of the 202.

**Export (Settings, Space and system, administrators, not in demo).** The exports card
(`DataExportCard`) lists it under the member's own export and opens `ExportArchiveDialog`: archive passphrase and its confirmation
(at least 12 characters, must match), a note that the file holds the key protecting the bank
credentials and that the passphrase cannot be recovered, then the proof of `ExportDataDialog`:
password (or TOTP when 2FA is on), or `ReauthPanel` for a password-less account (the IdP round
trip returns with `/settings?resume=archive`, which reopens the dialog confirmed). Desktop without
the password lock asks for nothing: the window stands for the proof. If the server refuses it
anyway (401 on an account that is not the one autologin signs in), the password field appears and
the dialog points to the app lock, in Settings, Security, to set one first. The file is downloaded as a
blob under the name of `Content-Disposition` (`picsou-<date>.picsou-archive`); a refusal arrives as
a blob too, so `exportApi.downloadArchive` reads its JSON back to expose the `code`.

Each opening gets a fresh form, even when it interrupts the previous close animation. The
passphrase, confirmation, password and TOTP belong to that form. Only the opening on return
from the identity provider starts confirmed. A previous download can finish in the background
without closing the new form.

### Key files

- `backend-rs/src/db/archive.rs`: format, seal/open, export and import, staging and applying
- `backend-rs/src/setup_auth/archive.rs`: the import route and the status it adds
- `backend-rs/src/admin/archive.rs`: the export route
- `frontend/src/features/setup/{api,archive-import,hooks}.ts`: the upload, the status polling and its outcome
- `frontend/src/pages/setup/components/Import{ArchiveEntry,ArchiveDialog}.tsx`: the entry point and the dialog
- `frontend/src/pages/settings/sections/DataExportCard.tsx`, `frontend/src/pages/settings/security/ExportArchiveDialog.tsx`: the export
- `backend-rs/src/lib.rs`: `RestartSignal`, `Exit`, `start` applying a staged import
- `backend-rs/src/main.rs`, `desktop/src-tauri/src/{supervisor,main}.rs`: the restart
- `backend-rs/src/db/archive_pg.rs`: the load into PostgreSQL (SQLite value to bind, FK order,
  sequences, counts)
- `backend-rs/src/db/release_cli.rs`: the two subcommands, messages and exit codes
- `backend-rs/src/db/sqlite/export_pg.rs`: PostgreSQL to SQLite conversion reused by the export (holds Flyway's shared advisory lock and verifies migration history inside the `REPEATABLE READ` snapshot)
- `backend-rs/src/db/sqlite/mod.rs`: `SqliteDb::open` shared `<db>.lock` interlock with `import_archive`
- `backend-rs/src/crypto/secrets.rs`: `crypto_key_file`, the key location shared with startup
- `backend-rs/src/config.rs`: `Config::enablebanking_private_key_path_of`, shared by startup, export, and import

### Flow

```
export: PostgreSQL --shared migration lock + verify + snapshot--> temp picsou.db ┐
        SQLite     --shared <db>.lock across keys + VACUUM INTO-> temp picsou.db ┤
        + crypto_key (+ pem) + manifest.json --zip--> seal --> temp file
        --hard link (fallback: create_new)--> out (0600)

import: open (passphrase) -> format and manifest checks -> fast read-only target-empty & symlink checks
        -> write picsou.db to a staging directory beside the target
        -> exact row counts and table set == manifest (before any migration)
        -> migrate, verify schema, integrity, foreign keys (all on the staged copy)
        -> acquire exclusive <db>.lock -> re-check target empty, symlink destinations & exclusive SQLite probe
        -> move the old files (including -wal/-shm/-journal) to backups/
        -> rename the staged db into place, write the keys
        -> on any failure: remove only what was placed, move back only what was moved
           (and report retained backup paths if any rollback step fails)
```

PostgreSQL import, after the same open and checks (no PostgreSQL access before they pass):

```
write picsou.db to a 0700 staging dir beside PICSOU_SECRETS_DIR
  -> exact row counts and table set == manifest, then SQLite migrate + verify_schema + integrity
  -> take the session advisory lock ARCHIVE_IMPORT_LOCK, BEFORE the empty-target check
  -> refuse non-empty target (any app_user) unless --replace
  -> Flyway migrate + schema.tsv check on the target
  -> ONE transaction: read the archived tables, TRUNCATE every schema.tsv table RESTART IDENTITY
     RESTRICT, INSERT parents first, PostgreSQL counts == the migrated SQLite rows, then move
     every sequence past max(id)
  -> only then, right before COMMIT: place keys (old ones to backups/); a failure rolls back
  -> COMMIT: put the old keys back only when the rollback is confirmed;
     an error from COMMIT itself (CommitUnknown) keeps both keys
  -> release the lock
```

Format: `PICSOUA1 | salt (32) | nonce (12) | AES-256-GCM(zip)`, key = PBKDF2-HMAC-SHA256 (600 000
iterations) of the passphrase. The header is authenticated. `manifest.json` carries
`format_version` (1), `app_version`, `source_engine`, `sqlite_migration` (latest applied), per-table
row counts and `created_at`.

### Checks and limits

- A PostgreSQL source must match this binary: the export holds Flyway's shared PostgreSQL advisory
  lock across the `REPEATABLE READ` snapshot and runs `flyway::verify` inside that transaction, so
  a concurrent `picsou migrate` cannot alter the schema between the check and the table reads. A
  newer or pending migration stops the export: run `picsou migrate` with the same version.
- The key is read like the server reads it (bounded to `MAX_KEY_BYTES`, trailing newlines removed)
  and must parse as an encryption key, at export and at import.
- The database snapshot may not exceed 1 GiB (`MAX_ENTRY_BYTES`): a larger one stops the export
  rather than write an archive that cannot be imported. An import reads the 8-byte magic first and
  refuses a file over the maximum archive size before reading past the cap.
- An Enable Banking key file that exists but cannot be read stops the export; only a missing file
  counts as "no key". Its path matches the runtime (`ENABLEBANKING_PRIVATE_KEY_PATH` when set,
  including an explicit empty value to skip the file and use inline `ENABLEBANKING_PRIVATE_KEY`;
  otherwise `.local/keys/enablebanking-private.pem` under `SPRING_PROFILES_ACTIVE=dev`, else
  `/data/keys/enablebanking-private.pem`).
- A SQLite export acquires the shared `<db>.lock` before reading keys and holds it until the
  snapshot finishes, so a concurrent import cannot mix keys from one generation with a database from
  another (filesystems that cannot create or lock `<db>.lock` continue without it).
- A PostgreSQL import holds the session advisory lock `ARCHIVE_IMPORT_LOCK` (exclusive) from before
  the empty-target check until the load and the key placement or rollback are finished; a second
  import on the same database waits. A PostgreSQL export takes the same lock shared before it
  reads the keys and holds it through the snapshot, so keys and rows come from the same side of an
  import. The key files are per host and the lock is per database: this covers the supported setup
  (one host, one database), not two hosts that share a database but not their secrets directory.
- `TRUNCATE ONLY ... RESTRICT`: a table outside `schema.tsv` that references an application table makes
  the import fail (and roll back) instead of being emptied; one that inherits from an application
  table keeps its rows, and the row counts read `ONLY` the archive tables too.
- Import refuses symlinked key destinations (`crypto_key` or `ENABLEBANKING_PRIVATE_KEY_PATH` when
  the archive carries one) before moving any target file.

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Seal the whole zip | Table names, counts and the key stay hidden; one check covers every entry | Encrypt only the key file |
| Passphrase from the environment | No new dependency and no prompt to script around | Interactive prompt (needs a terminal crate) |
| `VACUUM INTO` for a SQLite source | A consistent snapshot of a live WAL database | Copying `picsou.db` and its `-wal` |
| Insert parents first, self-references set afterwards | No foreign key is deferrable, and `session_replication_role = replica` needs a superuser the app role is not | `SET CONSTRAINTS ALL DEFERRED`; disabling triggers |
| Place keys right before the PostgreSQL commit, restore them after a confirmed rollback | A commit followed by a failed key write would leave data the key cannot decrypt. Placing the keys last (after the rows are loaded and checked) means a load, constraint or count failure, and a kill during the long load, never touch them; only the key placement and the `COMMIT` round trip remain. Restoring a key can still fail (for example a read-only secrets directory): the error then names the retained backup paths. An error the server reports for `COMMIT` (a deferred constraint) is a confirmed rollback and restores the keys; any other `COMMIT` error leaves the result unknown, so both keys are kept | Place keys before the load (a kill leaves the new key beside the old rows); place keys after the commit; a marker table (needs a migration) |
| Count against the migrated SQLite rows, not the manifest | The manifest counts the archive before its SQLite migrations; a later migration that drops a table or changes a count would otherwise reject every older archive | Compare with `manifest.table_counts` |
| No PostgreSQL backup copy | The transaction is the rollback; `pg_dump` is the operator's tool | Dump the old rows into the archive directory |
| Refuse a newer format or migration before writing | An older binary must not open data it cannot read | Import then fail in `migrate` |
| Stage and verify the database before touching the target | A failure leaves the target (including any uncheckpointed WAL) untouched, and the code never deletes a file it did not create | Place, verify, then roll back |
| Shared `<db>.lock` interlock plus SQLite exclusive probe | Keeps `SqliteDb::open` and concurrent imports out through placement and rollback (even before the target file exists), and still detects external SQLite clients | Short-lived SQLite probe alone |
| Hard link to publish the export, with `create_new` fallback | Never replaces an output created in the meantime, and still works on filesystems without hard links (e.g. exFAT) | `exists()` then `rename` |
| Stage the decrypted zip, apply at the next start | The running server holds the database and the key; the passphrase is never stored | Keep the sealed file and the passphrase until the restart; swap the database live |
| Restart in-process on Docker | Works without a restart policy | `exit(0)` and rely on `restart: unless-stopped` |
| Re-check the target when applying | An account created between staging and start is never overwritten | `--replace` semantics |

## Gotchas / Pitfalls

- A wrong passphrase and a modified file give the same error: nothing is written.
- An archive from a newer Picsou (format or SQLite migration unknown to this binary) is refused:
  update Picsou first.
- `--replace` truncates the application tables with `TRUNCATE ONLY`: a table that inherits from one
  of them keeps its rows, and one that references them makes the import fail and roll back.
- Importing into PostgreSQL gives no backup copy of the old rows: `--replace` empties every
  application table first. Take a `pg_dump` before if you may want them back.
- A PostgreSQL import is all or nothing for the data (one transaction), but a running app keeps
  its old caches and key until restarted: stop it before the import and start it afterwards (the
  HTTP import restarts the server itself).
- If the connection fails while PostgreSQL commits (a closed connection or an I/O failure; an
  error the server reports for `COMMIT`, such as a deferred constraint, is a confirmed rollback and
  puts the old keys back), the import cannot tell whether the rows are
  stored. It does not roll the keys back: the error says the commit result is unknown and names the
  imported key in `PICSOU_SECRETS_DIR` and the previous key in `backups/`. The keys change right
  before `COMMIT`, so a `SIGKILL` or an out-of-memory kill during that round trip leaves the same
  state without any message (the import cannot report it): the imported key is in place and the
  database holds either the old or the imported rows. A kill earlier (while the rows load) leaves
  the keys and the rows as they were; a kill between the two key moves leaves no `crypto_key`, the
  previous one being in `backups/`. The users do not tell the two states apart (the old database
  and the archive may hold the same ones). What differs is the key: after a commit only the
  imported key decrypts the stored encrypted values (for example `ibkr_connection.token` or
  `wise_connection.api_token`), before it only the previous key
  does. There is no CLI check: decrypt one stored value with each key (AES-GCM, the value is
  `base64(iv (12) || ciphertext || tag (16))`, the key file holds base64; needs Python's
  `cryptography`):

  ```bash
  docker compose exec -T db sh -c 'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -At -c "SELECT token FROM ibkr_connection LIMIT 1"' > value.txt
  python3 -c 'import base64,sys; from cryptography.hazmat.primitives.ciphers.aead import AESGCM; key,value=[base64.b64decode(open(f).read().strip()) for f in sys.argv[1:]]; AESGCM(key).decrypt(value[:12], value[12:], None); print("this key decrypts the value")' <key file> value.txt
  ```

  Run it with the imported key (`crypto_key` in `PICSOU_SECRETS_DIR`) and with the previous one
  (in `backups/`): an `InvalidTag` error means that key does not match. The query above reads
  `ibkr_connection.token`; any other encrypted column works the same way. The columns sealed with
  this key are `ibkr_connection.token` and `query_id`, `wise_connection.api_token`,
  `simplefin_connection.access_url`, `finary_session.email` and `password`,
  `crypto_exchange_session.api_key`, `api_secret` and `api_passphrase`, `degiro_session.session_blob`,
  `lbp_session.session_state` and `encrypted_identifier`, `revolut_session.credentials_enc`,
  `louve_connection.token_state` and `oauth_verifier`, `sidecar_session.session_state` and
  `encrypted_credentials`, `user_mfa.totp_secret_enc`, and the `app_setting` rows `ai.api-key`
  and `bourso.proxy-url`.
  Nothing depends on the key only when none of them holds a value: an empty `ibkr_connection` says
  nothing about the others. Then pick the key that goes with the rows you want (the archive's
  counts, or your `pg_dump`).

  Keep the whole key set from one generation. The import places `crypto_key` and, when the
  archive holds one, `keys/enablebanking-private.pem` (the Enable Banking path), and moves the
  previous copies of both to `backups/`. If the imported rows were committed, keep both imported
  files. If the previous rows remain, move the imported `crypto_key` and the imported
  `keys/enablebanking-private.pem` aside, then restore both previous copies from `backups/`. Skip
  the PEM step when the target had no PEM before the import (`backups/` holds none).
- A staged import is applied by the next start, wherever it comes from: removing
  `<data dir>/import-pending/` cancels it.
- The archive contains the encryption key: keep the file and the passphrase apart.
- When `ENABLEBANKING_PRIVATE_KEY_PATH` is unset, the default is `.local/keys/enablebanking-private.pem`
  under `SPRING_PROFILES_ACTIVE=dev` and `/data/keys/enablebanking-private.pem` otherwise; on the
  desktop the shell sets `ENABLEBANKING_PRIVATE_KEY_PATH`.
- A failed write of a key file removes the empty file it created, so the server can still start.
- If a rollback step itself fails (for example, the secrets filesystem became read-only mid-import),
  the error keeps the primary failure and prints the exact paths of any retained backup files so
  they can be restored manually. A rollback never removes or replaces a file it did not place: it
  records the device and inode of each file it places (plus size and modification time), and removes
  it only while the file at that path is still that one. When another import has put a key there in
  the meantime (for example after this import lost its PostgreSQL session and with it the advisory
  lock), that key stays, the previous file stays in `backups/`, and the error names both paths.
- The staged copy is migrated before it is moved into place: the imported database is already at
  this binary's schema.

## Tests

- Unit (`setup_auth/archive.rs`): the upload buffer grows in steps within the cap, and a stalled
  upload times out. Unit (`db/archive.rs`): an applied staging that can be neither moved nor
  deleted gets the `.applied` marker (Unix).
- Unit (`config.rs`, `db/archive.rs`, `db/sqlite/mod.rs`, `db/release_cli.rs`): the format tests of
  slice 1, plus
  `empty_enablebanking_private_key_path_disables_default_file_lookup`,
  `the_backup_directory_name_is_zero_padded_like_the_desktop_upgrade`,
  `a_size_over_the_limit_is_refused`,
  `a_big_file_or_a_foreign_file_is_refused_before_it_is_read`,
  `write_private_never_replaces_a_file`,
  `oversized_key_files_are_rejected_without_reading_past_the_cap`,
  `enablebanking_key_path_matches_runtime_dev_and_default_rules`,
  `move_aside_refuses_a_symlink_without_creating_a_backup` (Unix),
  `sqlite_export_acquires_shared_lock_before_reading_keys`,
  `move_aside_allocates_distinct_backup_names_for_three_same_basenames`,
  `rollback_reports_retained_backup_paths_when_restoration_fails` (Unix, skipped as root),
  `rollback_never_replaces_a_file_it_did_not_place`,
  `rollback_leaves_a_key_another_import_put_over_the_one_it_placed`,
  `rollback_removes_the_key_it_placed_and_restores_the_old_one`,
  `move_file_no_clobber_moves_to_a_free_path_and_refuses_an_existing_one`,
  `exclusive_db_lock_blocks_sqlite_open_and_shared_locks_coexist`,
  `help_flag_prints_usage_without_touching_database_or_files`.
- Integration (`tests/integration/archive.rs`, both engines):
  `a_sqlite_instance_round_trips_into_a_fresh_one`, `a_postgres_instance_round_trips_into_sqlite`,
  `export_refuses_an_existing_output_and_a_weak_passphrase`,
  `import_refuses_a_target_with_users_unless_replace`, `replace_moves_the_old_data_into_backups`,
  `a_wrong_passphrase_writes_nothing`, `a_different_key_in_the_target_environment_is_refused`,
  `a_failed_verification_leaves_the_target_untouched`,
  `a_manifest_that_omits_a_table_is_refused_before_anything_moves`,
  `the_key_is_written_where_startup_reads_it`, `an_import_needs_a_secrets_directory_for_the_key`,
  `the_exported_key_is_trimmed_and_must_parse`,
  `an_inline_enable_banking_key_is_archived_and_placed`,
  `an_unreadable_enable_banking_key_fails_the_export` (Unix, skipped as root),
  `a_backups_directory_that_cannot_be_written_loses_nothing` (Unix, skipped as root),
  `a_target_open_by_a_running_picsou_is_refused_until_it_closes`,
  `export_from_postgres_refuses_a_history_ahead_of_this_binary` (always on PostgreSQL),
  `an_external_sqlite_connection_without_lockfile_is_still_refused`,
  `a_failed_verification_leaves_an_uncheckpointed_target_wal_untouched`,
  `a_stale_rollback_journal_is_moved_aside_on_replace`,
  `sqlite_export_succeeds_while_picsou_holds_shared_lock`,
  `empty_enablebanking_key_path_uses_inline_key_and_refuses_import_when_empty`,
  `import_refuses_symlinked_key_destinations_before_moving_anything` (Unix),
  `a_sqlite_instance_round_trips_into_an_empty_postgres`,
  `a_postgres_instance_replaces_another_one_only_with_replace`,
  `a_failed_load_leaves_the_keys_alone_and_rolls_back_rows_and_sequences`,
  `a_row_count_that_differs_from_the_source_rolls_back_before_the_keys_move`,
  `a_key_that_cannot_be_placed_rolls_back_rows_and_sequences`,
  `a_commit_the_server_rejects_is_a_known_rollback_that_restores_the_keys`,
  `a_table_outside_the_archive_that_inherits_from_one_keeps_its_rows`,
  `a_postgres_import_waits_for_the_import_lock_and_releases_it` (always on PostgreSQL).
- Integration (`tests/integration/archive_api.rs`): staging and restart request without touching
  the data; wrong, short or missing passphrase, not an archive, overridden key, missing file
  (nothing staged, no restart); refusal once an account exists or setup is complete; the upload
  limit versus the 1 MiB anonymous cap; rate limit; Desktop Mode gate; the next start applying a
  staged import into SQLite and PostgreSQL; a failed apply keeping the data, moving the staging
  aside and reporting `failed` once; a corrupt staging; a staging marked `.applied` ignored by the next start; an account created
  while the archive uploads discarding the staging; `run` returning `Exit::Restart`; the
  export (admin only, re-authentication, file read back by `import_archive`, no scratch left, the
  desktop quick-start account).

## Links

- Related ADR: [Dual-engine database](../decisions/2026-11-22-sqlite-dual-engine.md)
- Related feature: [Desktop app](./desktop-app.md)
- Ticket: #865
