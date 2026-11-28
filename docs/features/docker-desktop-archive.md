# Feature: Encrypted archive to move between Docker and desktop

> Last updated: 2026-11-28

## Context

A Docker install (PostgreSQL or SQLite) and the desktop app (SQLite) each keep their data and
their encryption key in places the other does not read. `picsou export-archive` packs one instance
into a single passphrase-protected file, and `picsou import-archive` restores it on a SQLite
install. Slice 1 of #865 (the format, `db::archive`) shipped first; this slice adds the commands.

Not done yet: importing into PostgreSQL, so moving from the desktop app back to a Docker
install that runs PostgreSQL is deferred, as is any in-app button. A Docker install on SQLite
(`compose.sqlite.yml`) already works in both directions through export and import.

## How it works

### Usage

The passphrase comes from `PICSOU_ARCHIVE_PASSPHRASE` only (at least 12 characters, never
printed). The commands read the database from `DATABASE_URL` or `SPRING_DATASOURCE_URL`, like
`picsou migrate`.

Docker, export (PostgreSQL or SQLite source):

```bash
docker compose exec -e PICSOU_ARCHIVE_PASSPHRASE='a long passphrase' app \
  picsou export-archive /data/picsou.picsou-archive
docker compose cp app:/data/picsou.picsou-archive .
```

The archive holds the database, `crypto_key`, and the Enable Banking key when the instance has
one (its key file, else the inline `ENABLEBANKING_PRIVATE_KEY`). It never holds `jwt_secret`,
`sidecar_api_key`, `postgres_password`, logs or backups. The export never replaces an existing
output file.

Desktop, import. **Stop the app first**: the import refuses to run while a Picsou has the
database open. Set the variables the desktop shell sets, with `<data>` the app's data directory:

```bash
PICSOU_ARCHIVE_PASSPHRASE='a long passphrase' \
DATABASE_URL=sqlite:///<data>/picsou.db \
PICSOU_SECRETS_DIR=<data>/secrets \
ENABLEBANKING_PRIVATE_KEY_PATH=<data>/secrets/enablebanking-private.pem \
picsou import-archive picsou.picsou-archive [--replace]
```

The key is written to `PICSOU_SECRETS_DIR/crypto_key`, the only place the server reads it from
besides `CRYPTO_ENCRYPTION_KEY` (an import is refused when that variable holds a different key).

An import into a database that has any user is refused unless `--replace` is given. With
`--replace` (or on an empty target) the old `picsou.db` (with `-wal`/`-shm`) and keys move to
`<data>/backups/<unix-seconds>-before-import/` first (seconds zero-padded to 12 digits, like the
desktop upgrade backups). The target's `jwt_secret` is kept: users sign in again.

### Key files

- `backend-rs/src/db/archive.rs`: format, seal/open, export and import
- `backend-rs/src/db/release_cli.rs`: the two subcommands, messages and exit codes
- `backend-rs/src/db/sqlite/export_pg.rs`: PostgreSQL to SQLite conversion reused by the export
- `backend-rs/src/crypto/secrets.rs`: `crypto_key_file`, the key location shared with startup

### Flow

```
export: PostgreSQL --history check--> export_pg_to_sqlite--> temp picsou.db ┐
        SQLite     --VACUUM INTO---------------------------> temp picsou.db ┤
        + crypto_key (+ pem) + manifest.json --zip--> seal --> temp file --hard link--> out (0600)

import: open (passphrase) -> format and manifest checks -> target must be empty or --replace
        -> target must not be open (exclusive lock) -> write picsou.db to a staging directory
        beside the target -> exact row counts and table set == manifest (before any migration)
        -> migrate, verify schema, integrity, foreign keys (all on the staged copy)
        -> move the old files to backups/ -> rename the staged db into place, write the keys
        -> on any failure: remove only what was placed, move back only what was moved
```

Format: `PICSOUA1 | salt (32) | nonce (12) | AES-256-GCM(zip)`, key = PBKDF2-HMAC-SHA256 (600 000
iterations) of the passphrase. The header is authenticated. `manifest.json` carries
`format_version` (1), `app_version`, `source_engine`, `sqlite_migration` (latest applied), per-table
row counts and `created_at`.

### Checks and limits

- A PostgreSQL source must match this binary: `flyway_schema_history` is verified like
  `picsou verify` first, because the export only knows this binary's tables and columns. A newer
  or pending migration stops the export: run `picsou migrate` with the same version.
- The key is read like the server reads it (trailing newlines removed) and must parse as an
  encryption key, at export and at import.
- The database snapshot may not exceed 1 GiB (`MAX_ENTRY_BYTES`): a larger one stops the export
  rather than write an archive that cannot be imported. An import reads the 8-byte magic first and
  refuses a file over the maximum archive size before reading the rest.
- An Enable Banking key file that exists but cannot be read stops the export; only a missing file
  counts as "no key".

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Seal the whole zip | Table names, counts and the key stay hidden; one check covers every entry | Encrypt only the key file |
| Passphrase from the environment | No new dependency and no prompt to script around | Interactive prompt (needs a terminal crate) |
| `VACUUM INTO` for a SQLite source | A consistent snapshot of a live WAL database | Copying `picsou.db` and its `-wal` |
| Refuse a newer format or migration before writing | An older binary must not open data it cannot read | Import then fail in `migrate` |
| Stage and verify the database before touching the target | A failure leaves the target as it was, and the code never deletes a file it did not create | Place, verify, then roll back |
| Refuse while the database is open (`locking_mode=EXCLUSIVE` + `BEGIN EXCLUSIVE`) | `rename` succeeds on an open file on Unix; the running server would keep writing to the moved file | Trust the user to stop the app |
| Hard link to publish the export | Never replaces an output created in the meantime | `exists()` then `rename` |

## Gotchas / Pitfalls

- A wrong passphrase and a modified file give the same error: nothing is written.
- An archive from a newer Picsou (format or SQLite migration unknown to this binary) is refused:
  update Picsou first.
- Importing into PostgreSQL is not supported yet (#865): the command stops with an error.
- The archive contains the encryption key: keep the file and the passphrase apart.
- The Docker default Enable Banking key path is `/data/keys/enablebanking-private.pem`; on the
  desktop the key is placed at `ENABLEBANKING_PRIVATE_KEY_PATH`.
- A failed write of a key file removes the empty file it created, so the server can still start.
- The staged copy is migrated before it is moved into place: the imported database is already at
  this binary's schema.

## Tests

- Unit (`db/archive.rs`): the format tests of slice 1, plus
  `the_backup_directory_name_is_zero_padded_like_the_desktop_upgrade`,
  `a_size_over_the_limit_is_refused`,
  `a_big_file_or_a_foreign_file_is_refused_before_it_is_read`,
  `write_private_never_replaces_a_file`.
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
  `export_from_postgres_refuses_a_history_ahead_of_this_binary` (always on PostgreSQL).

## Links

- Related ADR: [Dual-engine database](../decisions/2026-11-22-sqlite-dual-engine.md)
- Related feature: [Desktop app](./desktop-app.md)
- Ticket: #865
