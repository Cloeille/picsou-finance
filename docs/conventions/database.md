# Convention: Database

## Schema ownership

**Migrations own the schema.** The backend never creates or alters a table outside a migration.
It applies the pending migrations at startup, Flyway-compatibly (`backend-rs/src/db/flyway.rs`).

Two engines, two sets of migrations: PostgreSQL in `backend-rs/migrations/`, SQLite in
`backend-rs/src/db/sqlite/migrations/` on top of the frozen `schema.sql` baseline
([how to add one](../../backend-rs/src/db/sqlite/migrations/README.md)).

A schema change needs both, and `backend-rs/src/db/schema.tsv`, the schema the release CLI
(`picsou verify`) expects. A test keeps that file equal to what the migrations build.

## Migrations

PostgreSQL migration files live in `backend-rs/migrations/`.

### Naming

```
V{n}__description.sql
```

- `V` prefix for versioned migrations.
- `{n}` is the next free integer above every version on `main`, every `release/*` branch and the working tree, which is what `make new-migration` computes; gaps exist. The command reads the remote-tracking refs `<remote>/main` and `<remote>/release/*` (never local branches) after a plain `git fetch --prune <remote>`, which follows the remote's configured fetch refspecs: a single-branch clone never updates `<remote>/release/*`. With such a clone, or with `NO_FETCH=1`, those refs can be stale or missing, so the number can be too low. The same scope applies when renumbering an unmerged migration by hand.
- Double underscore before the description.
- Description in snake_case.

### Writing a new migration

1. **Scaffold both migrations:** run `make new-migration NAME=<snake_case>` (options in
   [`CONTRIBUTING.md`](../../CONTRIBUTING.md#commands), implementation in
   `backend-rs/scripts/migrations.py`). It creates both files and registers the SQLite one in
   `backend-rs/src/db/sqlite/migrate.rs`.
   - Another open pull request may still pick the same number before merge; the one that merges
     second renumbers its own, still unmerged, files after syncing with `main`, along
     with every test or doc that names them. Keep their relative order and number them above every
     version on `main`, every `release/*` branch and the working tree, as `make new-migration`
     does: a later migration may depend on an earlier one. A local database that already applied
     the old numbers has to be recreated, which deletes its data and encryption key
     ([how to do it safely](../../CONTRIBUTING.md#before-you-open-a-pull-request)).
     The `every_migration_has_a_unique_version` test fails on a duplicate version.
2. **Write the SQL in both files:**
   - PostgreSQL (`backend-rs/migrations/V{next}__<name>.sql`): plain SQL, explicit constraints,
     indexes and foreign keys, `CREATE TYPE ... AS ENUM (...)` at the top for new enums, and
     `IF NOT EXISTS` / `IF EXISTS` where practical so an unmerged migration stays replayable if
     renumbered.
   - SQLite (`backend-rs/src/db/sqlite/migrations/V{sqlite_next}__<name>.sql`): store `NUMERIC`
     columns as `TEXT` (never `REAL`, `FLOAT` or `DOUBLE`), and switch the entry in
     `backend-rs/src/db/sqlite/migrate.rs` to `MigrationMode::TableRebuild` when altering an
     existing table beyond additive `ALTER TABLE ... ADD COLUMN`
     ([details](../../backend-rs/src/db/sqlite/migrations/README.md)).
3. **Update `backend-rs/src/db/schema.tsv`:** run
   `PICSOU_WRITE_SCHEMA=1 cargo test the_expected_schema` from `backend-rs/` (requires the
   PostgreSQL 16 test instance on `127.0.0.1:55432`) so
   `the_expected_schema_is_the_one_the_migrations_build` rewrites `src/db/schema.tsv` from the
   applied migrations.
4. Run `make test-backend` (both engines).

**Never rename or renumber a migration that is on `main`, or that any deployed database may have
applied**, even to fix a version collision. Flyway resolves applied rows by version: the old row stops matching any file
and the renamed file runs a second time. When it happened anyway (commit 2839c94 moved 1.1.0's
V80, V81 and V86–V88 to V93–V99), the repair is a startup step that rewrites those history rows
before validation, matching old version, description and checksum together. Merging main into
1.1.0 did it again to the 1.0.x releases' V38 and V54–V64 (#265), and also edited comments in
applied files: a comment change alters the checksum just like a SQL change. See
the legacy renumbering in `backend-rs/src/db/flyway.rs` and
[the upgrade note](../features/docker-deployment.md#upgrading-a-110-install-that-applied-the-old-v80v88-numbering).

## Rows and queries

A table row is a plain struct deriving `DbFromRow` next to the queries that use it (for example
`Account` in `backend-rs/src/ledger/model.rs`). Queries go through `crate::db::query`, `query_as`
and `query_scalar` with `$n` placeholders: the SQLite dialect layer
(`backend-rs/src/db/sqlite/dialect.rs`) translates PostgreSQL syntax, so a query is written once.

### Key patterns

| Pattern | Convention |
|---------|-----------|
| Monetary values | `NUMERIC(20, 8)` in SQL, `rust_decimal::Decimal` in Rust. `f32` and `f64` fail a test (`no_floats.rs`) |
| Timestamps | `TIMESTAMPTZ` in SQL, `chrono::DateTime<Utc>` in Rust, taken from `state.clock` (`clippy.toml` refuses `Utc::now`) |
| Dates | `DATE` in SQL, `chrono::NaiveDate` in Rust |
| Enums | A `string_enum!` type in Rust. In SQL, older types are native enums cast in the query (`$4::account_type`); recent migrations use `VARCHAR` + `CHECK (... IN (...))` |
| Nullable columns | `Option<T>` |
| `created_at`, `updated_at` | set by the query, from the `now` the caller passes |
| Foreign keys | Always `ON DELETE CASCADE` where appropriate |
| Unique constraints | Named: `CONSTRAINT uk_{table}_{columns}` |
| Indexes | Named: `idx_{table}_{columns}`; partial indexes with `WHERE` clause for nullable columns |

## Connection

Connection settings are read in `backend-rs/src/config.rs` (PostgreSQL via the `SPRING_DATASOURCE_*`
names the Java backend used, SQLite via `DATABASE_URL=sqlite:///path/picsou.db`). The SQLite engine
(`backend-rs/src/db/sqlite/mod.rs`) needs WAL and runs one writer at a time.

`picsou migrate`, `picsou verify` and `picsou export-sqlite` read the server's configuration.
`verify` opens a SQLite file read-write, so to check a read-only backup, verify a copy of it.

### One writer on SQLite

`db.begin()` takes the only writer connection until the transaction commits or rolls back.
Reads outside a transaction use the WAL reader pool and are not affected.

- **Fetch first, then write.** Do the outbound calls (a bank or broker API, an ISIN lookup,
  prices, FX rates) before `db.begin()`. Inside a transaction they keep every other write of the
  instance waiting, and a write that waits 30 s fails with `503 DB_BUSY`.
  - A sync fetches everything it writes first, then opens its transaction: see
    `sync/enable_banking/service.rs` (`ask_first`) and `sync/ibkr/service.rs`.
  - **Prices are asked ahead too.** Valuing an account inside a transaction (the day's snapshot,
    the response) reads quotes and rates through `PriceRead`. Collect what the write is about to
    price in a `PriceNeeds` and call `state.ledger.prices.prefetch(&needs, today)` before
    `db.begin()`: the live price service remembers each answer, a miss included, so the same
    lookups inside the transaction are answered from memory. A sync announces what its payload
    brings (the currencies it converts, the tickers its accounts will hold) and the account as
    stored (`valuation::needs_of_external`: a currency or a ticker the member edited, holdings
    the sync leaves alone). A connector built on `SyncTemplate` returns its payload's from
    `SyncStrategy::price_needs`, and the template adds the stored currency and ticker of the
    member's synced accounts (`valuation::account_needs_of_member`); a handler on an existing account reads them with
    `valuation::needs_of`.
  - **A long read uses `db.begin_read()`**, not `db.begin()`: a read-only transaction that sees
    the database as it was at its first read. On SQLite it is a WAL snapshot on a reader of its
    own, with slots apart from the read pool; on PostgreSQL, a repeatable-read transaction. The
    data export streams from one, at the pace of its download, without ever holding the writer.
  - The test helper `backend-rs/tests/integration/writer_free.rs` proves a flow follows the rule: a stubbed
    provider answers slowly, and writes made from then until the flow is done have to go through
    (`stays_writable_while`). It says something on SQLite only, so it counts in the
    `PICSOU_TEST_DB=sqlite` run. Add a case with every flow that calls a provider and writes.
  - What is left to the convention: a write that prices a ticker or a currency it did not
    announce, or whose provider was so slow that a remembered miss (60 seconds) ran out before
    the transaction opened, asks again inside it. The write is slower; its figures are the same.

## JSON serialization

Response types carry `#[serde_with::skip_serializing_none]` (a `null` field is omitted) and
`#[serde(rename_all = "camelCase")]`. Dates and timestamps are ISO-8601 strings.

## Don'ts

- **Never change the schema outside a migration**, and never edit a migration that shipped.
- **Never use `f32` or `f64` for monetary values** — always `Decimal` / `NUMERIC(20, 8)`.
- **Never skip `ON DELETE CASCADE`** on child table FKs unless orphan rows are intentional.
- **Never use unnamed constraints** — always `CONSTRAINT uk_{table}_{columns}` / `idx_{table}_{columns}`.
