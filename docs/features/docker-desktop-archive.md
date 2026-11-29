# Feature: Encrypted archive to move between Docker and desktop

> Last updated: 2026-11-28

## Context

A Docker install (PostgreSQL or SQLite) and the desktop app (SQLite) each keep their data and
their encryption key in places the other does not read. The plan (#865) is one
passphrase-protected file that carries an instance from one to the other. This slice is the
file format only, as a library (`db::archive`): sealing, opening, packing and unpacking. There is
no command yet: `picsou export-archive` and `picsou import-archive` come in the next slice.

## How it works

### Layout

The archive is a zip sealed as a whole:

```
PICSOUA1 | salt (32) | nonce (12) | AES-256-GCM(zip) | tag (16)
```

The zip holds, and may hold nothing else:

| Entry | Content |
|-------|---------|
| `manifest.json` | Format version, app version, source engine, SQLite migration, row counts, creation time |
| `picsou.db` | A SQLite database |
| `secrets/crypto_key` | The encryption key (base64, as `crypto_key` in the secrets directory) |
| `keys/enablebanking-private.pem` | The Enable Banking key, when the instance has one |

It never holds `jwt_secret`, `sidecar_api_key`, `postgres_password`, logs or backups.

### Crypto

- The key is PBKDF2-HMAC-SHA256 of the passphrase, 600 000 iterations, with a random 32-byte salt.
- The nonce is random; the header (magic, salt, nonce) is authenticated as associated data.
- A wrong passphrase and a modified byte give the same error: the file does not say which.
- The passphrase comes from `PICSOU_ARCHIVE_PASSPHRASE` (at least 12 characters, never printed).
- The passphrase, the derived key, the plaintext zip and the archived keys live in `Zeroizing`
  buffers. `pack` writes the zip into a `ZeroizingCursor`, which moves to a larger `Zeroizing`
  buffer when it grows, so the buffers it outgrows are wiped too, not freed with the plaintext.
  `Contents` has a hand-written `Debug` that prints the manifest and sizes only.

### Manifest

`format_version` (1), `app_version`, `source_engine` (`postgres` or `sqlite`),
`sqlite_migration` (latest applied), `table_counts` (one row count per table) and `created_at`.

### Checks on opening

`unpack` accepts an archive only when:

1. the zip has no duplicate entry name and no entry outside the four above;
2. the manifest is valid JSON, its `format_version` is not newer than this binary supports, and
   its `sqlite_migration` is one this binary knows (a newer one means "update Picsou first");
3. `picsou.db` and `secrets/crypto_key` are present;
4. `secrets/crypto_key` parses as a Picsou key (`check_crypto_key`: base64 of 16, 24 or 32
   bytes, trailing newlines ignored);
5. the key entries are at most 64 KiB and the manifest at most 1 MiB; the database entry is
   capped at 1 GiB (`MAX_ENTRY_BYTES`), because the whole archive is held in memory.

### Key files

- `backend-rs/src/db/archive.rs`: format, seal/open, pack/unpack

## Technical choices

| Choice | Why | Rejected alternative |
|--------|-----|----------------------|
| Seal the whole zip | Table names, counts and the key stay hidden; one check covers every entry | Encrypt only the key file |
| Passphrase from the environment | No new dependency and no prompt to script around | Interactive prompt (needs a terminal crate) |
| Closed list of entries | An archive cannot smuggle a file the importer did not plan for | Extract whatever the zip holds |
| Refuse a newer format or migration | An older binary must not open data it cannot read | Open, then fail in `migrate` |
| `zeroize` for secrets | `fill(0)` on a `Vec` can be optimized away; `Zeroizing` cannot | Manual `Drop` |

## Gotchas / Pitfalls

- The archive contains the encryption key: keep the file and the passphrase apart.
- An archive from a newer Picsou (format or SQLite migration unknown to this binary) is refused:
  update Picsou first.

## Tests

Unit tests in `db/archive.rs`: seal/open round trip, wrong passphrase, tampered byte, short
passphrase, pack/unpack round trip, newer format, unknown migration, missing database,
unexpected entry, duplicate entry name, key entry over the cap, invalid encryption key, `Debug`
hiding the keys.

## Links

- Related ADR: [Dual-engine database](../decisions/2026-11-22-sqlite-dual-engine.md)
- Related feature: [Desktop app](./desktop-app.md)
- Ticket: #865
