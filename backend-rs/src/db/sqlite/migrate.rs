//! Idempotent SQLite schema migrator and physical schema parity verifier.
//!
//! Tracks applied scripts in `picsou_sqlite_migrations` with SHA-256 checksums, applies the
//! consolidated baseline matching PostgreSQL Flyway `V1..V155`, and verifies that every single
//! table and column declared in `backend-rs/src/db/schema.tsv` exists with zero drift.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

/// The consolidated SQLite baseline schema matching PostgreSQL Flyway `V1..V155`.
pub const BASELINE_SCHEMA: &str = include_str!("schema.sql");

const V2_REAL_ESTATE_ENERGY_CLASS_CHECK: &str =
    include_str!("migrations/V2__real_estate_energy_class_check.sql");

const V3_ACCOUNT_HOLDING_ISIN: &str = include_str!("migrations/V3__account_holding_isin.sql");

const V4_ACCOUNT_TRACKED_ISIN: &str = include_str!("migrations/V4__account_tracked_isin.sql");

const V5_REQUISITION_ERROR_CODE: &str = include_str!("migrations/V5__requisition_error_code.sql");

const V6_BOURSO_SKIPPED_ACCOUNTS: &str = include_str!("migrations/V6__bourso_skipped_accounts.sql");

const V7_ACCOUNT_DASHBOARD_PINNED: &str =
    include_str!("migrations/V7__account_dashboard_pinned.sql");

const V8_REVOLUT_SESSION_MEMBER_CASCADE: &str =
    include_str!("migrations/V8__revolut_session_member_cascade.sql");

const V9_SCHEMA_INDEX_CLEANUP: &str = include_str!("migrations/V9__schema_index_cleanup.sql");

const V10_ACCOUNT_TYPE_CROWDFUNDING: &str =
    include_str!("migrations/V10__account_type_crowdfunding.sql");

const V11_WIDEN_DOWNSTREAM_TICKER_COLUMNS: &str =
    include_str!("migrations/V11__widen_downstream_ticker_columns.sql");
const V12_IBKR_TRADE_HISTORY: &str = include_str!("migrations/V12__ibkr_trade_history.sql");
const V13_YOMONI_CONNECTION: &str = include_str!("migrations/V13__yomoni_connection.sql");
const V14_PRICE_ALIAS: &str = include_str!("migrations/V14__price_alias.sql");
const V15_TRADE_REPUBLIC_TRADES_AS_TRANSFER: &str =
    include_str!("migrations/V15__trade_republic_trades_as_transfer.sql");
const V16_IBKR_CASH_HISTORY: &str = include_str!("migrations/V16__ibkr_cash_history.sql");
const V17_PREMIERE_BRIQUE_SIDECAR_SESSION: &str =
    include_str!("migrations/V17__premiere_brique_sidecar_session.sql");

const V18_LAST_SUCCESSFUL_SIDECAR_SYNC: &str =
    include_str!("migrations/V18__last_successful_sidecar_sync.sql");
const V19_BRICKS_SIDECAR_SESSION: &str = include_str!("migrations/V19__bricks_sidecar_session.sql");
const V20_CROWDFUNDING_LOAN: &str = include_str!("migrations/V20__crowdfunding_loan.sql");
const V21_AMEX_STORED_CREDENTIALS: &str =
    include_str!("migrations/V21__amex_stored_credentials.sql");
const V22_IBKR_CASH_HISTORY_BACKFILL: &str =
    include_str!("migrations/V22__ibkr_cash_history_backfill.sql");
const V23_LINXEA_SIDECAR_SESSION: &str = include_str!("migrations/V23__linxea_sidecar_session.sql");

const V24_BALANCE_SNAPSHOT_CARRIED_BACK: &str =
    include_str!("migrations/V24__balance_snapshot_carried_back.sql");

const V25_REVOLUT_FORGET_STORED_CREDENTIALS: &str =
    include_str!("migrations/V25__revolut_forget_stored_credentials.sql");

const V26_RECURRING_SERIES_EDITED: &str =
    include_str!("migrations/V26__recurring_series_edited.sql");

const V27_OPENING_BALANCE_STATEMENTS: &str =
    include_str!("migrations/V27__opening_balance_statements.sql");

const V28_POINTS_A_SOURCE_GAVE: &str = include_str!("migrations/V28__points_a_source_gave.sql");

const V29_ACCOUNT_CASH_HISTORY: &str = include_str!("migrations/V29__account_cash_history.sql");

const V30_PRICE_SPLIT: &str = include_str!("migrations/V30__price_split.sql");

const V31_SG_SIDECAR_SESSION: &str = include_str!("migrations/V31__sg_sidecar_session.sql");

const V32_BPCE_MULTIPLE_SESSIONS: &str = include_str!("migrations/V32__bpce_multiple_sessions.sql");

/// Metadata table tracking applied SQLite schema migrations.
pub const HISTORY_TABLE: &str = "picsou_sqlite_migrations";

/// How a SQLite migration script is executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationMode {
    /// Standard DDL / data migration executed atomically inside `BEGIN IMMEDIATE ... COMMIT`
    /// with `PRAGMA foreign_keys = ON`.
    Transactional,
    /// SQLite 12-step table-rebuild migration: disables `PRAGMA foreign_keys = OFF` outside the
    /// transaction (restoring `ON` unconditionally via a drop-guard), executes the script inside
    /// `BEGIN IMMEDIATE`, verifies `PRAGMA foreign_key_check` before commit, and rolls back if any
    /// foreign-key violation is detected.
    TableRebuild,
}

/// One embedded SQLite migration script.
#[derive(Debug, Clone)]
pub struct SqliteMigration {
    pub version: &'static str,
    pub description: &'static str,
    pub sql: &'static str,
    pub checksum: String,
    pub mode: MigrationMode,
}

/// Summary returned by [`verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaVerificationReport {
    pub tables_verified: usize,
    pub columns_verified: usize,
    pub migrations_applied: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum SqliteMigrationError {
    #[error("SQLite migration validation failed: {0}")]
    Validation(String),
    #[error("SQLite migration {version} ({description}) failed: {source}")]
    Failed {
        version: String,
        description: String,
        source: rusqlite::Error,
    },
    #[error("SQLite schema verification failed: {0}")]
    Schema(String),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

/// Computes the lowercase SHA-256 hex digest of a migration SQL script (normalizing CRLF to LF so
/// checkouts on any platform hash identically).
pub fn sha256_checksum(sql: &str) -> String {
    let normalized = sql.strip_prefix('\u{feff}').unwrap_or(sql);
    let mut hasher = Sha256::new();
    for line in normalized.lines() {
        hasher.update(line.as_bytes());
        hasher.update(b"\n");
    }
    hex::encode(hasher.finalize())
}

/// Returns all embedded SQLite migrations in application order.
pub fn migrations() -> Vec<SqliteMigration> {
    vec![
        SqliteMigration {
            version: "1",
            description: "baseline schema v155",
            sql: BASELINE_SCHEMA,
            checksum: sha256_checksum(BASELINE_SCHEMA),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "2",
            description: "real estate energy_class 1-char check",
            sql: V2_REAL_ESTATE_ENERGY_CLASS_CHECK,
            checksum: sha256_checksum(V2_REAL_ESTATE_ENERGY_CLASS_CHECK),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "3",
            description: "account_holding isin",
            sql: V3_ACCOUNT_HOLDING_ISIN,
            checksum: sha256_checksum(V3_ACCOUNT_HOLDING_ISIN),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "4",
            description: "account tracked_isin",
            sql: V4_ACCOUNT_TRACKED_ISIN,
            checksum: sha256_checksum(V4_ACCOUNT_TRACKED_ISIN),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "5",
            description: "requisition error code",
            sql: V5_REQUISITION_ERROR_CODE,
            checksum: sha256_checksum(V5_REQUISITION_ERROR_CODE),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "6",
            description: "bourso skipped accounts",
            sql: V6_BOURSO_SKIPPED_ACCOUNTS,
            checksum: sha256_checksum(V6_BOURSO_SKIPPED_ACCOUNTS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "7",
            description: "account dashboard pinned",
            sql: V7_ACCOUNT_DASHBOARD_PINNED,
            checksum: sha256_checksum(V7_ACCOUNT_DASHBOARD_PINNED),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "8",
            description: "revolut session member cascade",
            sql: V8_REVOLUT_SESSION_MEMBER_CASCADE,
            checksum: sha256_checksum(V8_REVOLUT_SESSION_MEMBER_CASCADE),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "9",
            description: "schema index cleanup",
            sql: V9_SCHEMA_INDEX_CLEANUP,
            checksum: sha256_checksum(V9_SCHEMA_INDEX_CLEANUP),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "10",
            description: "account type crowdfunding",
            sql: V10_ACCOUNT_TYPE_CROWDFUNDING,
            checksum: sha256_checksum(V10_ACCOUNT_TYPE_CROWDFUNDING),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "11",
            description: "widen downstream ticker columns",
            sql: V11_WIDEN_DOWNSTREAM_TICKER_COLUMNS,
            checksum: sha256_checksum(V11_WIDEN_DOWNSTREAM_TICKER_COLUMNS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "12",
            description: "ibkr trade history",
            sql: V12_IBKR_TRADE_HISTORY,
            checksum: sha256_checksum(V12_IBKR_TRADE_HISTORY),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "13",
            description: "yomoni connection",
            sql: V13_YOMONI_CONNECTION,
            checksum: sha256_checksum(V13_YOMONI_CONNECTION),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "14",
            description: "price alias",
            sql: V14_PRICE_ALIAS,
            checksum: sha256_checksum(V14_PRICE_ALIAS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "15",
            description: "trade republic trades as transfer",
            sql: V15_TRADE_REPUBLIC_TRADES_AS_TRANSFER,
            checksum: sha256_checksum(V15_TRADE_REPUBLIC_TRADES_AS_TRANSFER),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "16",
            description: "ibkr cash history",
            sql: V16_IBKR_CASH_HISTORY,
            checksum: sha256_checksum(V16_IBKR_CASH_HISTORY),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "17",
            description: "premiere brique sidecar session",
            sql: V17_PREMIERE_BRIQUE_SIDECAR_SESSION,
            checksum: sha256_checksum(V17_PREMIERE_BRIQUE_SIDECAR_SESSION),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "18",
            description: "last successful sidecar sync",
            sql: V18_LAST_SUCCESSFUL_SIDECAR_SYNC,
            checksum: sha256_checksum(V18_LAST_SUCCESSFUL_SIDECAR_SYNC),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "19",
            description: "bricks sidecar session",
            sql: V19_BRICKS_SIDECAR_SESSION,
            checksum: sha256_checksum(V19_BRICKS_SIDECAR_SESSION),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "20",
            description: "crowdfunding loan",
            sql: V20_CROWDFUNDING_LOAN,
            checksum: sha256_checksum(V20_CROWDFUNDING_LOAN),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "21",
            description: "amex stored credentials",
            sql: V21_AMEX_STORED_CREDENTIALS,
            checksum: sha256_checksum(V21_AMEX_STORED_CREDENTIALS),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "22",
            description: "ibkr cash history backfill",
            sql: V22_IBKR_CASH_HISTORY_BACKFILL,
            checksum: sha256_checksum(V22_IBKR_CASH_HISTORY_BACKFILL),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "23",
            description: "linxea sidecar session",
            sql: V23_LINXEA_SIDECAR_SESSION,
            checksum: sha256_checksum(V23_LINXEA_SIDECAR_SESSION),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "24",
            description: "balance snapshot carried back",
            sql: V24_BALANCE_SNAPSHOT_CARRIED_BACK,
            checksum: sha256_checksum(V24_BALANCE_SNAPSHOT_CARRIED_BACK),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "25",
            description: "revolut forget stored credentials",
            sql: V25_REVOLUT_FORGET_STORED_CREDENTIALS,
            checksum: sha256_checksum(V25_REVOLUT_FORGET_STORED_CREDENTIALS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "26",
            description: "recurring series edited",
            sql: V26_RECURRING_SERIES_EDITED,
            checksum: sha256_checksum(V26_RECURRING_SERIES_EDITED),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "27",
            description: "opening balance statements",
            sql: V27_OPENING_BALANCE_STATEMENTS,
            checksum: sha256_checksum(V27_OPENING_BALANCE_STATEMENTS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "28",
            description: "points a source gave",
            sql: V28_POINTS_A_SOURCE_GAVE,
            checksum: sha256_checksum(V28_POINTS_A_SOURCE_GAVE),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "29",
            description: "account cash history",
            sql: V29_ACCOUNT_CASH_HISTORY,
            checksum: sha256_checksum(V29_ACCOUNT_CASH_HISTORY),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "30",
            description: "price split",
            sql: V30_PRICE_SPLIT,
            checksum: sha256_checksum(V30_PRICE_SPLIT),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "31",
            description: "sg sidecar session",
            sql: V31_SG_SIDECAR_SESSION,
            checksum: sha256_checksum(V31_SG_SIDECAR_SESSION),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "32",
            description: "bpce multiple sessions",
            sql: V32_BPCE_MULTIPLE_SESSIONS,
            checksum: sha256_checksum(V32_BPCE_MULTIPLE_SESSIONS),
            mode: MigrationMode::TableRebuild,
        },
    ]
}

/// Applies all pending embedded SQLite migrations idempotently and returns the number of newly
/// applied scripts.
pub fn migrate(conn: &mut Connection) -> Result<usize, SqliteMigrationError> {
    migrate_with(conn, &migrations())
}

/// Applies all pending migrations from `local` idempotently and returns the number of newly
/// applied scripts.
pub fn migrate_with(
    conn: &mut Connection,
    local: &[SqliteMigration],
) -> Result<usize, SqliteMigrationError> {
    ensure_history_table(conn)?;
    let applied = applied_map(conn)?;
    validate_applied(local, &applied)?;

    let mut newly_applied = 0usize;
    for migration in local {
        if applied.contains_key(migration.version) {
            continue;
        }
        let elapsed_ms = match migration.mode {
            MigrationMode::Transactional => apply_transactional(conn, migration)?,
            MigrationMode::TableRebuild => apply_table_rebuild(conn, migration)?,
        };
        newly_applied += 1;
        tracing::info!(
            "Applied SQLite migration V{} ({}, mode={:?}) in {} ms",
            migration.version,
            migration.description,
            migration.mode,
            elapsed_ms
        );
    }

    Ok(newly_applied)
}

/// Drop-guard that disables `PRAGMA foreign_keys` outside a transaction and unconditionally
/// restores `PRAGMA foreign_keys = ON` even on early error returns or panics.
struct ForeignKeysOffGuard<'a> {
    conn: &'a mut Connection,
    restored: bool,
}

impl<'a> ForeignKeysOffGuard<'a> {
    fn new(conn: &'a mut Connection) -> Result<Self, rusqlite::Error> {
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        Ok(Self {
            conn,
            restored: false,
        })
    }

    fn restore(mut self) -> Result<(), rusqlite::Error> {
        self.conn.pragma_update(None, "foreign_keys", "ON")?;
        self.restored = true;
        Ok(())
    }
}

impl Drop for ForeignKeysOffGuard<'_> {
    fn drop(&mut self) {
        if !self.restored {
            let _ = self.conn.pragma_update(None, "foreign_keys", "ON");
        }
    }
}

fn apply_transactional(
    conn: &mut Connection,
    migration: &SqliteMigration,
) -> Result<i64, SqliteMigrationError> {
    let started = Instant::now();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch(migration.sql)
        .map_err(|source| SqliteMigrationError::Failed {
            version: migration.version.to_owned(),
            description: migration.description.to_owned(),
            source,
        })?;
    let elapsed_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    record_migration(&tx, migration, elapsed_ms)?;
    tx.commit()?;
    Ok(elapsed_ms)
}

fn apply_table_rebuild(
    conn: &mut Connection,
    migration: &SqliteMigration,
) -> Result<i64, SqliteMigrationError> {
    let started = Instant::now();
    let fk_guard = ForeignKeysOffGuard::new(conn)?;
    let apply_res = (|| -> Result<i64, SqliteMigrationError> {
        let tx = fk_guard
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(migration.sql)
            .map_err(|source| SqliteMigrationError::Failed {
                version: migration.version.to_owned(),
                description: migration.description.to_owned(),
                source,
            })?;
        let violations = super::query_foreign_key_violations(&tx)?;
        if !violations.is_empty() {
            let details = violations
                .iter()
                .map(|v| {
                    format!(
                        "table={} rowid={:?} parent={} fkid={}",
                        v.table, v.rowid, v.parent, v.fkid
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            tx.rollback()?;
            return Err(SqliteMigrationError::Validation(format!(
                "migration V{} ({}) failed PRAGMA foreign_key_check: {details}",
                migration.version, migration.description
            )));
        }
        let elapsed_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        record_migration(&tx, migration, elapsed_ms)?;
        tx.commit()?;
        Ok(elapsed_ms)
    })();
    let restore_res = fk_guard.restore();
    let elapsed_ms = apply_res?;
    restore_res?;
    Ok(elapsed_ms)
}

fn record_migration(
    tx: &rusqlite::Transaction<'_>,
    migration: &SqliteMigration,
    elapsed_ms: i64,
) -> Result<(), rusqlite::Error> {
    tx.execute(
        "INSERT INTO picsou_sqlite_migrations (version, description, checksum, execution_time_ms) \
         VALUES (?1, ?2, ?3, ?4)",
        params![
            migration.version,
            migration.description,
            migration.checksum,
            elapsed_ms
        ],
    )?;
    Ok(())
}

/// Verifies that every embedded migration has been applied with matching checksum AND that the
/// physical SQLite schema matches `backend-rs/src/db/schema.tsv` 100% (0 missing tables, 0 missing
/// columns, 0 extra stray tables or columns, and 0 `REAL` columns).
pub fn verify(conn: &Connection) -> Result<SchemaVerificationReport, SqliteMigrationError> {
    let has_history: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        params![HISTORY_TABLE],
        |r| r.get(0),
    )?;
    if !has_history {
        return Err(SqliteMigrationError::Validation(
            "picsou_sqlite_migrations table does not exist".into(),
        ));
    }

    let local = migrations();
    let applied = applied_map(conn)?;
    validate_applied(&local, &applied)?;
    for m in &local {
        if !applied.contains_key(m.version) {
            return Err(SqliteMigrationError::Validation(format!(
                "migration V{} ({}) is pending",
                m.version, m.description
            )));
        }
    }

    let expected = expected_schema_from_tsv();
    let actual = introspect_sqlite_schema(conn)?;

    let mut problems = Vec::new();
    for (table, expected_cols) in &expected {
        match actual.get(table) {
            None => problems.push(format!("missing table [{table}]")),
            Some(actual_cols) => {
                for col in expected_cols.keys() {
                    if !actual_cols.contains_key(col) {
                        problems.push(format!("missing column [{col}] in table [{table}]"));
                    }
                }
                for (col, decl_type) in actual_cols {
                    if !expected_cols.contains_key(col) {
                        problems.push(format!(
                            "unexpected extra column [{col}] in table [{table}]"
                        ));
                    }
                    let upper = decl_type.to_ascii_uppercase();
                    if upper.contains("REAL") || upper.contains("FLOAT") || upper.contains("DOUBLE")
                    {
                        problems.push(format!(
                            "forbidden floating-point type [{decl_type}] on [{table}.{col}]"
                        ));
                    }
                }
            }
        }
    }
    for table in actual.keys() {
        if !expected.contains_key(table) {
            problems.push(format!("unexpected extra table [{table}]"));
        }
    }

    if !problems.is_empty() {
        return Err(SqliteMigrationError::Schema(problems.join("; ")));
    }

    let columns_verified = expected.values().map(BTreeMap::len).sum();
    Ok(SchemaVerificationReport {
        tables_verified: expected.len(),
        columns_verified,
        migrations_applied: applied.len(),
    })
}

/// Parses `crate::db::schema::EXPECTED` (`schema.tsv`) into `table -> (column -> pg_udt_name)`.
pub fn expected_schema_from_tsv() -> BTreeMap<String, BTreeMap<String, String>> {
    let mut tables: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for line in crate::db::schema::EXPECTED.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if let ["column", table, column, udt] = parts.as_slice() {
            tables
                .entry((*table).to_owned())
                .or_default()
                .insert((*column).to_owned(), (*udt).to_owned());
        }
    }
    tables
}

/// Introspects all user tables (excluding `sqlite_%` and `picsou_sqlite_migrations`) into
/// `table -> (column -> declared_type)`.
pub fn introspect_sqlite_schema(
    conn: &Connection,
) -> Result<BTreeMap<String, BTreeMap<String, String>>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master \
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name <> ?1 \
         ORDER BY name",
    )?;
    let table_names: Vec<String> = stmt
        .query_map(params![HISTORY_TABLE], |r| r.get(0))?
        .collect::<Result<_, _>>()?;

    let mut out = BTreeMap::new();
    for table in table_names {
        let escaped = table.replace('"', "\"\"");
        let mut col_stmt = conn.prepare(&format!("PRAGMA table_info(\"{escaped}\")"))?;
        let cols: BTreeMap<String, String> = col_stmt
            .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
            .collect::<Result<_, _>>()?;
        out.insert(table, cols);
    }
    Ok(out)
}

fn ensure_history_table(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS picsou_sqlite_migrations (
             version TEXT PRIMARY KEY,
             description TEXT NOT NULL,
             checksum TEXT NOT NULL,
             applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
             execution_time_ms INTEGER NOT NULL
         );",
    )
}

fn applied_map(conn: &Connection) -> Result<BTreeMap<String, (String, String)>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT version, description, checksum FROM picsou_sqlite_migrations ORDER BY version",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            (r.get::<_, String>(1)?, r.get::<_, String>(2)?),
        ))
    })?;
    rows.collect()
}

fn validate_applied(
    local: &[SqliteMigration],
    applied: &BTreeMap<String, (String, String)>,
) -> Result<(), SqliteMigrationError> {
    let local_by_ver: BTreeMap<&str, &SqliteMigration> =
        local.iter().map(|m| (m.version, m)).collect();
    let mut errors = Vec::new();
    let seen: BTreeSet<&str> = local_by_ver.keys().copied().collect();

    for (version, (desc, checksum)) in applied {
        if !seen.contains(version.as_str()) {
            errors.push(format!(
                "applied migration V{version} ({desc}) is not known to this binary"
            ));
            continue;
        }
        let expected = local_by_ver[version.as_str()];
        if expected.checksum != *checksum {
            errors.push(format!(
                "checksum mismatch for migration V{version}: database has {checksum}, binary expects {}",
                expected.checksum
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(SqliteMigrationError::Validation(errors.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::sqlite::SqliteDb;

    /// Frozen SHA-256 digest of the V1 baseline `schema.sql`. Never modify `schema.sql` after
    /// release; add a new `V<n>__<slug>.sql` migration in `migrations/` instead.
    const FROZEN_V1_BASELINE_CHECKSUM: &str =
        "80be67f6d98fc0a44b557c88ae58ca45f4026268f7a88c910c34ff6a1ba3ee38";

    #[test]
    fn v1_baseline_checksum_is_frozen() {
        assert_eq!(
            sha256_checksum(BASELINE_SCHEMA),
            FROZEN_V1_BASELINE_CHECKSUM,
            "V1 baseline schema.sql is frozen! Add a new V2+ migration under \
             backend-rs/src/db/sqlite/migrations/ instead of editing schema.sql."
        );
        let list = migrations();
        assert_eq!(list[0].version, "1");
        assert_eq!(list[0].checksum, FROZEN_V1_BASELINE_CHECKSUM);
    }

    #[test]
    fn v1_to_v2_table_rebuild_migration_succeeds_and_checks_foreign_keys() {
        // 1. Happy path: built-in migrations -> synthetic TableRebuild migration preserves data &
        //    FKs, records it in picsou_sqlite_migrations, restores PRAGMA foreign_keys = ON, and
        //    is idempotent.
        let builtin = migrations();
        let builtin_versions: Vec<String> = builtin.iter().map(|m| m.version.to_owned()).collect();
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        assert_eq!(
            db.migrate().expect("apply built-in migrations"),
            builtin.len()
        );

        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Alice', 0)",
                [],
            )?;
            conn.execute(
                "INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id) \
                 VALUES (10, 'Checking', 'CHECKING', 'EUR', '100.00', 1, 1)",
                [],
            )?;

            let rebuild_sql = "\
                CREATE TABLE family_member_new (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    display_name TEXT NOT NULL,
                    avatar_color TEXT NOT NULL DEFAULT '#6366f1',
                    is_managed INTEGER NOT NULL DEFAULT 0 CHECK (is_managed IN (0, 1)),
                    notes TEXT NOT NULL DEFAULT '',
                    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
                    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'))
                );
                INSERT INTO family_member_new
                    (id, display_name, avatar_color, is_managed, created_at, updated_at)
                SELECT id, display_name, avatar_color, is_managed, created_at, updated_at
                FROM family_member;
                DROP TABLE family_member;
                ALTER TABLE family_member_new RENAME TO family_member;";

            let mut plan = migrations();
            plan.push(SqliteMigration {
                version: "99",
                description: "rebuild family_member with notes column",
                sql: rebuild_sql,
                checksum: sha256_checksum(rebuild_sql),
                mode: MigrationMode::TableRebuild,
            });

            assert_eq!(migrate_with(conn, &plan)?, 1);
            // Re-running is strictly idempotent.
            assert_eq!(migrate_with(conn, &plan)?, 0);

            // PRAGMA foreign_keys must be ON after rebuild.
            let fk_on: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
            assert_eq!(fk_on, 1, "PRAGMA foreign_keys must be restored to ON");

            // History table contains all built-in migrations plus synthetic 99.
            let versions: Vec<String> = conn
                .prepare("SELECT version FROM picsou_sqlite_migrations ORDER BY CAST(version AS INTEGER)")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut expected_versions = builtin_versions.clone();
            expected_versions.push("99".to_owned());
            assert_eq!(versions, expected_versions);

            // Existing data and foreign-key integrity are preserved.
            let (name, notes): (String, String) = conn.query_row(
                "SELECT display_name, notes FROM family_member WHERE id = 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!(name, "Alice");
            assert_eq!(notes, "");
            assert!(super::super::query_foreign_key_violations(conn)?.is_empty());

            Ok(())
        })
        .expect("happy-path table rebuild");

        // 2. Failure path: a broken TableRebuild that breaks a foreign key is rejected & rolled
        //    back cleanly, leaving PRAGMA foreign_keys = ON and the database at built-in versions.
        let broken_db = SqliteDb::open_in_memory().expect("open second in-memory SQLite");
        assert_eq!(
            broken_db.migrate().expect("apply built-in migrations"),
            builtin.len()
        );

        broken_db
            .with_conn(|conn| {
                conn.execute(
                    "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Alice', 0)",
                    [],
                )?;
                conn.execute(
                    "INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id) \
                     VALUES (10, 'Checking', 'CHECKING', 'EUR', '100.00', 1, 1)",
                    [],
                )?;

                // Drops the parent row while foreign_keys = OFF, leaving account.member_id dangling.
                let broken_sql = "DELETE FROM family_member WHERE id = 1;";
                let mut broken_plan = migrations();
                broken_plan.push(SqliteMigration {
                    version: "99",
                    description: "broken rebuild violating fk",
                    sql: broken_sql,
                    checksum: sha256_checksum(broken_sql),
                    mode: MigrationMode::TableRebuild,
                });

                let err = migrate_with(conn, &broken_plan)
                    .expect_err("broken TableRebuild migration must be rejected");
                assert!(
                    matches!(err, SqliteMigrationError::Validation(ref msg) if msg.contains("foreign_key_check")),
                    "expected Validation error mentioning foreign_key_check, got: {err}"
                );

                // PRAGMA foreign_keys must STILL be restored to ON even after error!
                let fk_on: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
                assert_eq!(fk_on, 1, "PRAGMA foreign_keys must be restored to ON after failure");

                // Transaction rolled back cleanly: Alice still exists, and only built-in versions are recorded.
                let member_count: i64 =
                    conn.query_row("SELECT COUNT(*) FROM family_member WHERE id = 1", [], |r| {
                        r.get(0)
                    })?;
                assert_eq!(member_count, 1, "failed migration must roll back parent deletion");

                let versions: Vec<String> = conn
                    .prepare("SELECT version FROM picsou_sqlite_migrations ORDER BY CAST(version AS INTEGER)")?
                    .query_map([], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                assert_eq!(versions, builtin_versions);
                assert!(super::super::query_foreign_key_violations(conn)?.is_empty());

                Ok(())
            })
            .expect("broken-fk rollback verification");
    }

    #[test]
    fn real_estate_energy_class_rejects_multi_character_values() {
        // Apply V1 only first, seed an existing real_estate_metadata row, then upgrade to V2
        // to prove V2 preserves existing data & indexes while tightening the CHECK constraint.
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..1])?, 1);
            conn.execute(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Jane Doe', 0)",
                [],
            )?;
            conn.execute(
                "INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id) \
                 VALUES (10, 'Home', 'REAL_ESTATE', 'EUR', '250000.00', 1, 1)",
                [],
            )?;
            conn.execute(
                "INSERT INTO real_estate_metadata (account_id, member_id, purchase_price, insee_code, energy_class) \
                 VALUES (10, 1, '250000.00', '75101', 'C')",
                [],
            )?;

            assert_eq!(migrate_with(conn, &all)?, all.len() - 1);

            let (insee, energy): (Option<String>, Option<String>) = conn.query_row(
                "SELECT insee_code, energy_class FROM real_estate_metadata WHERE account_id = 10",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!(insee.as_deref(), Some("75101"));
            assert_eq!(energy.as_deref(), Some("C"));

            for valid in [Some("A"), Some("D"), Some("G"), None] {
                conn.execute(
                    "UPDATE real_estate_metadata SET energy_class = ?1 WHERE account_id = 10",
                    params![valid],
                )?;
            }

            for invalid in ["AB", "A+", "F9", "H", "a", ""] {
                let err = conn
                    .execute(
                        "UPDATE real_estate_metadata SET energy_class = ?1 WHERE account_id = 10",
                        params![invalid],
                    )
                    .expect_err(&format!(
                        "energy_class={invalid:?} must be rejected by CHECK constraint"
                    ));
                assert!(
                    err.to_string().contains("CHECK constraint failed"),
                    "expected CHECK constraint violation for {invalid:?}, got: {err}"
                );
            }

            Ok(())
        })
        .expect("energy_class check");

        db.verify_schema().expect("schema parity after V2");
        let integrity = db.check_integrity().expect("integrity check after V2");
        assert!(integrity.integrity_ok, "{:?}", integrity.integrity_messages);
        assert!(integrity.foreign_key_violations.is_empty());
    }

    #[test]
    fn v3_backfills_each_holding_with_the_isin_its_ticker_or_profile_knew() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..2])?, 2);
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Doe', 0);
                 INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id)
                     VALUES (10, 'PEA', 'PEA', 'EUR', '0', 1, 1);
                 INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id)
                     VALUES (20, 'Crypto', 'CRYPTO', 'EUR', '0', 1, 1);
                 INSERT INTO security_profile (ticker, asset_type, isin) VALUES ('MULYF', 'ETF', 'LU1829219390');
                 INSERT INTO security_profile (ticker, asset_type, isin) VALUES ('CW8.PA', 'ETF', 'LU1681043599');
                 INSERT INTO security_profile (ticker, asset_type, isin) VALUES ('BTC', 'ETF', 'US0000000001');
                 INSERT INTO security_profile (ticker, asset_type, isin) VALUES ('ETH', 'CRYPTO', 'XF000ETH0015');
                 INSERT INTO account_holding (account_id, ticker, quantity) VALUES (10, 'MULYF', '80');
                 INSERT INTO account_holding (account_id, ticker, quantity) VALUES (10, 'fr0010135103', '3');
                 INSERT INTO account_holding (account_id, ticker, quantity) VALUES (10, ' cw8.pa ', '2');
                 INSERT INTO account_holding (account_id, ticker, quantity) VALUES (10, 'XF000BTC0017', '1');
                 INSERT INTO account_holding (account_id, ticker, quantity) VALUES (10, 'ETH', '1');
                 INSERT INTO account_holding (account_id, ticker, quantity) VALUES (10, 'SOL', '1');
                 INSERT INTO account_holding (account_id, ticker, quantity) VALUES (20, 'BTC', '1');
                 INSERT INTO account_holding (account_id, ticker, quantity) VALUES (20, 'XF000BTC0017', '1');
                 INSERT INTO account_holding (account_id, ticker, quantity) VALUES (20, 'FR0010135103', '1');",
            )?;

            assert_eq!(migrate_with(conn, &all)?, all.len() - 2);

            let mut stmt = conn.prepare(
                "SELECT account_id, ticker, isin FROM account_holding ORDER BY account_id, ticker",
            )?;
            let rows: Vec<(i64, String, Option<String>)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?;
            assert_eq!(
                rows,
                vec![
                    (10, " cw8.pa ".to_owned(), Some("LU1681043599".to_owned())),
                    (10, "ETH".to_owned(), None),
                    (10, "MULYF".to_owned(), Some("LU1829219390".to_owned())),
                    (10, "SOL".to_owned(), None),
                    (10, "XF000BTC0017".to_owned(), None),
                    (10, "fr0010135103".to_owned(), Some("FR0010135103".to_owned())),
                    (20, "BTC".to_owned(), None),
                    (20, "FR0010135103".to_owned(), None),
                    (20, "XF000BTC0017".to_owned(), None),
                ]
            );
            Ok(())
        })
        .expect("v3 backfill");
        db.verify_schema().expect("schema parity after V3");
    }

    #[test]
    fn v27_makes_the_balance_typed_with_an_account_its_first_statement() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..26])?, 26);
            conn.execute_batch(
                r#"INSERT INTO family_member (id, display_name, is_managed) VALUES (900, 'Doe', 0);
             INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id, external_account_id, created_at) VALUES
                 (1, 'Typed once', 'CHECKING', 'EUR', '1000', 1, 900, NULL, '2026-01-02T08:00:00.000000Z'),
                 (2, 'Typed twice', 'SAVINGS', 'EUR', '1200', 1, 900, NULL, '2026-01-02T08:00:00.000000Z'),
                 (3, 'Has a row', 'CHECKING', 'EUR', '-50', 1, 900, NULL, '2026-01-02T08:00:00.000000Z'),
                 (4, 'Has a statement', 'CHECKING', 'EUR', '300', 1, 900, NULL, '2026-01-02T08:00:00.000000Z'),
                 (5, 'Loan', 'LOAN', 'EUR', '5000', 1, 900, NULL, '2026-01-02T08:00:00.000000Z'),
                 (6, 'From a file', 'CHECKING', 'EUR', '700', 1, 900, 'finary_1', '2026-01-02T08:00:00.000000Z'),
                 (7, 'Synced', 'CHECKING', 'EUR', '800', 0, 900, NULL, '2026-01-02T08:00:00.000000Z'),
                 (8, 'Taken over', 'CHECKING', 'EUR', '900', 1, 900, 'bank-1', '2026-01-02T08:00:00.000000Z');
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at, statement_entered_at) VALUES
                 (8, '2026-01-03', '900', '900', 'MANUAL', '2026-01-03T07:00:00.000000Z', '2026-01-03T07:00:00.000000Z'),
                 (8, '2026-01-04', '950', '950', 'MANUAL', '2026-01-04T07:00:00.000000Z', '2026-01-04T09:00:00.000000Z');
             INSERT INTO "transaction" (account_id, date, description, amount, native_currency) VALUES
                 (3, '2026-01-04', 'Expense', '-50', 'EUR');
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source) VALUES
                 (1, '2026-01-02', '1000', '1000', 'DERIVED'),
                 (1, '2026-01-03', '1000', '1000', 'DERIVED'),
                 (2, '2026-01-02', '1000', '1000', 'DERIVED'),
                 (2, '2026-01-03', '1200', '1200', 'DERIVED'),
                 (2, '2026-01-04', '1200', '1200', 'DERIVED'),
                 (3, '2026-01-04', '-50', '-50', 'DERIVED'),
                 (4, '2026-01-02', '300', '300', 'DERIVED'),
                 (4, '2026-01-03', '300', '300', 'MANUAL'),
                 (5, '2026-01-02', '5000', '5000', 'DERIVED'),
                 (6, '2026-01-02', '700', '700', 'DERIVED'),
                 (7, '2026-01-02', '800', '800', 'DERIVED');"#,
            )?;
            assert_eq!(migrate_with(conn, &all[..27])?, 1);

            let mut stmt = conn.prepare(
                "SELECT s.account_id, s.date, s.native_balance FROM balance_snapshot s \
                 JOIN account a ON a.id = s.account_id \
                 WHERE s.source = 'MANUAL' AND s.opening = 'GIVEN' AND s.statement_entered_at = a.created_at \
                 ORDER BY s.account_id",
            )?;
            let statements: Vec<(i64, String, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?;
            let statement = |id, date: &str, balance: &str| (id, date.to_owned(), balance.to_owned());
            assert_eq!(
                statements,
                [
                    statement(1, "2026-01-02", "1000"),
                    statement(2, "2026-01-03", "1200"),
                ]
            );
            // The bank gave the first at its sync, the member typed the second over it.
            let typed: i64 = conn.query_row(
                "SELECT COUNT(*) FROM balance_snapshot \
                 WHERE account_id = 8 AND (statement_entered_at IS NOT NULL) = (date = '2026-01-04')",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(typed, 2);
            drop(stmt);
            migrate_with(conn, &all)?;
            Ok(())
        })
        .expect("v27 statements");
        db.verify_schema().expect("schema parity after V27");
    }

    #[test]
    fn v28_marks_the_points_finary_gave() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..27])?, 27);
            conn.execute_batch(
                r#"INSERT INTO family_member (id, display_name, is_managed) VALUES (900, 'Doe', 0);
             INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id, external_account_id) VALUES
                 (1, 'By its balance', 'SAVINGS', 'EUR', '1500', 1, 900, 'finary_savings_1'),
                 (2, 'With a hand entry', 'SAVINGS', 'EUR', '1500', 1, 900, 'finary_savings_2'),
                 (3, 'Loan', 'LOAN', 'EUR', '1500', 1, 900, 'finary_loans_3'),
                 (4, 'By hand', 'SAVINGS', 'EUR', '1500', 1, 900, NULL),
                 (5, 'Emptied by a deleted entry', 'SAVINGS', 'EUR', '1500', 1, 900, 'finary_savings_5'),
                 (6, 'Securities', 'PEA', 'EUR', '1500', 1, 900, 'finary_investments_6');
             INSERT INTO "transaction" (account_id, date, description, amount, native_currency, is_manual) VALUES
                 (1, '2026-01-02', 'Expense', '-50', 'EUR', 0),
                 (2, '2026-01-02', 'Expense', '-50', 'EUR', 1);
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at) VALUES
                 (1, '2026-01-02', '1400', '1400', 'DERIVED', '2026-01-05T07:00:00.000000Z'),
                 (1, '2026-01-05', '1500', '1500', 'DERIVED', '2026-01-05T07:00:00.000000Z'),
                 (1, '2026-01-06', '1500', '1500', 'DERIVED', '2026-01-05T23:05:00.000000Z'),
                 (2, '2026-01-05', '1500', '1500', 'DERIVED', '2026-01-05T07:00:00.000000Z'),
                 (3, '2026-01-05', '1500', '1500', 'DERIVED', '2026-01-05T07:00:00.000000Z'),
                 (4, '2026-01-05', '1500', '1500', 'DERIVED', '2026-01-05T07:00:00.000000Z'),
                 (5, '2026-01-04', '0', '0', 'DERIVED', '2026-01-04T09:00:00.000000Z'),
                 (5, '2026-01-05', '1500', '1500', 'DERIVED', '2026-01-05T07:00:00.000000Z'),
                 (6, '2026-01-05', '1500', '1500', 'DERIVED', '2026-01-05T07:00:00.000000Z');"#,
            )?;
            assert_eq!(migrate_with(conn, &all[..28])?, 1);

            let mut stmt = conn.prepare(
                "SELECT account_id, date FROM balance_snapshot \
                 WHERE statement_entered_at = created_at ORDER BY account_id, date",
            )?;
            let given: Vec<(i64, String)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            assert_eq!(
                given,
                [
            (1, "2026-01-05".to_owned()),
            (1, "2026-01-06".to_owned()),
            (5, "2026-01-05".to_owned()),
        ]
            );
            drop(stmt);
            migrate_with(conn, &all)?;
            Ok(())
        })
        .expect("v28 points");
        db.verify_schema().expect("schema parity after V28");
    }

    #[test]
    fn v3_refuses_a_malformed_isin() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        assert_eq!(db.migrate().expect("migrate"), migrations().len());
        db.with_conn(|conn| {
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Doe', 0);
                 INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id)
                     VALUES (10, 'PEA', 'PEA', 'EUR', '0', 1, 1);",
            )?;
            for bad in ["lu1829219390", "LU182921939A", "LU18292193", "LU1829219390X"] {
                let err = conn
                    .execute(
                        "INSERT INTO account_holding (account_id, ticker, quantity, isin) VALUES (10, 'X', '1', ?1)",
                        params![bad],
                    )
                    .expect_err(&format!("{bad:?} must be rejected"));
                assert!(
                    err.to_string().contains("CHECK constraint failed"),
                    "{bad:?}: {err}"
                );
            }
            Ok(())
        })
        .expect("malformed isin");
    }

    #[test]
    fn v8_cascades_revolut_session_on_member_delete_and_preserves_rows() {
        #[derive(Debug, PartialEq)]
        struct SessionRow {
            id: i64,
            member_id: i64,
            expires_at: Option<String>,
            created_at: String,
            updated_at: String,
            credentials_enc: Option<String>,
            remember_credentials: i64,
            last_synced_at: Option<String>,
        }

        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..7])?, 7);
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Bob', 0);
                 INSERT INTO family_member (id, display_name, is_managed) VALUES (2, 'Carol', 0);
                 INSERT INTO revolut_session
                     (id, member_id, expires_at, created_at, updated_at, credentials_enc, remember_credentials, last_synced_at)
                 VALUES
                     (10, 1, '2026-02-01T00:00:00.000000Z', '2026-01-15T10:00:00.000000Z',
                      '2026-01-15T10:05:00.000000Z', NULL, 0, '2026-01-15T10:05:00.000000Z'),
                     (11, 2, NULL, '2026-01-15T11:00:00.000000Z',
                      '2026-01-15T11:10:00.000000Z', 'enc-synthetic-carol', 1, '2026-01-15T11:10:00.000000Z');",
            )?;

            // Before V8, deleting a member with a revolut_session fails the foreign-key check.
            let pre_err = conn
                .execute("DELETE FROM family_member WHERE id = 1", [])
                .expect_err("deleting member with revolut_session must fail before V8");
            assert!(
                pre_err.to_string().contains("FOREIGN KEY constraint failed"),
                "expected FOREIGN KEY constraint failed, got: {pre_err}"
            );

            // Stop at V8: V25 forgets the stored credentials this test checks are kept.
            assert_eq!(migrate_with(conn, &all[..8])?, 1);

            // Existing rows survive the table rebuild with every column intact.
            let mut stmt = conn.prepare(
                "SELECT id, member_id, expires_at, created_at, updated_at, \
                 credentials_enc, remember_credentials, last_synced_at \
                 FROM revolut_session ORDER BY id",
            )?;
            let before_delete: Vec<SessionRow> = stmt
                .query_map([], |r| {
                    Ok(SessionRow {
                        id: r.get(0)?,
                        member_id: r.get(1)?,
                        expires_at: r.get(2)?,
                        created_at: r.get(3)?,
                        updated_at: r.get(4)?,
                        credentials_enc: r.get(5)?,
                        remember_credentials: r.get(6)?,
                        last_synced_at: r.get(7)?,
                    })
                })?
                .collect::<Result<_, _>>()?;
            assert_eq!(
                before_delete,
                vec![
                    SessionRow {
                        id: 10,
                        member_id: 1,
                        expires_at: Some("2026-02-01T00:00:00.000000Z".to_owned()),
                        created_at: "2026-01-15T10:00:00.000000Z".to_owned(),
                        updated_at: "2026-01-15T10:05:00.000000Z".to_owned(),
                        credentials_enc: None,
                        remember_credentials: 0,
                        last_synced_at: Some("2026-01-15T10:05:00.000000Z".to_owned()),
                    },
                    SessionRow {
                        id: 11,
                        member_id: 2,
                        expires_at: None,
                        created_at: "2026-01-15T11:00:00.000000Z".to_owned(),
                        updated_at: "2026-01-15T11:10:00.000000Z".to_owned(),
                        credentials_enc: Some("enc-synthetic-carol".to_owned()),
                        remember_credentials: 1,
                        last_synced_at: Some("2026-01-15T11:10:00.000000Z".to_owned()),
                    },
                ]
            );

            // After V8, deleting Bob cascades Bob's session without touching Carol's.
            conn.execute("DELETE FROM family_member WHERE id = 1", [])?;
            let remaining: Vec<(i64, i64, Option<String>)> = conn
                .prepare("SELECT id, member_id, credentials_enc FROM revolut_session ORDER BY id")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?;
            assert_eq!(
                remaining,
                vec![(11, 2, Some("enc-synthetic-carol".to_owned()))]
            );
            drop(stmt);
            assert_eq!(migrate_with(conn, &all)?, all.len() - 8);
            Ok(())
        })
        .expect("v8 revolut_session cascade");

        db.verify_schema().expect("schema parity after V8");
        let integrity = db.check_integrity().expect("integrity check after V8");
        assert!(integrity.integrity_ok, "{:?}", integrity.integrity_messages);
        assert!(integrity.foreign_key_violations.is_empty());
    }

    #[test]
    fn v9_drops_the_duplicate_indexes_and_keeps_external_id_unique() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all)?, all.len());
            let indexes: Vec<String> = conn
                .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND name NOT LIKE 'sqlite_%'")?
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            for gone in [
                "idx_transaction_account_external",
                "idx_price_snapshot_ticker_date",
                "idx_persistent_session_series",
                "idx_savings_interest_config_account",
                "idx_goal_account_goal",
            ] {
                assert!(!indexes.iter().any(|i| i == gone), "{gone} still exists");
            }
            for kept in [
                "ux_transaction_account_external_id",
                "idx_peer_loan_terms_lending_transaction",
                "idx_peer_loan_repayment_cash_transaction",
            ] {
                assert!(indexes.iter().any(|i| i == kept), "{kept} is missing");
            }
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Bob', 0);
                 INSERT INTO account (id, member_id, name, type) VALUES (1, 1, 'Main', 'CHECKING');
                 INSERT INTO \"transaction\" (account_id, date, amount, external_id) VALUES (1, '2026-01-02', '-1', 'ext-1');",
            )?;
            let duplicate = conn.execute(
                "INSERT INTO \"transaction\" (account_id, date, amount, external_id) VALUES (1, '2026-01-03', '-2', 'ext-1')",
                [],
            );
            assert!(duplicate.is_err(), "an account's external id stays unique");
            Ok(())
        })
        .expect("v9");
        db.verify_schema().expect("schema parity after V9");
    }

    #[test]
    fn v10_accepts_crowdfunding_and_keeps_the_accounts_their_children_and_indexes() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        let before_v10: Vec<SqliteMigration> =
            all.iter().filter(|m| m.version != "10").cloned().collect();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &before_v10)?, all.len() - 1);
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Bob', 0);
                 INSERT INTO account (id, member_id, name, type, current_balance) VALUES (1, 1, 'Main', 'CHECKING', '12.34');
                 INSERT INTO account (id, member_id, name, type, parent_account_id, tracked_isin) VALUES (2, 1, 'Pocket', 'SAVINGS', 1, 'FR0000120271');
                 INSERT INTO \"transaction\" (account_id, date, amount, external_id) VALUES (1, '2026-01-02', '-1', 'ext-1');",
            )?;
            let refused = conn.execute(
                "INSERT INTO account (member_id, name, type) VALUES (1, 'Bricks', 'CROWDFUNDING')",
                [],
            );
            assert!(refused.is_err(), "the old CHECK refuses the new type");

            assert_eq!(migrate_with(conn, &all)?, 1);

            let fk_on: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
            assert_eq!(fk_on, 1);
            let kept: (String, Option<i64>, Option<String>) = conn.query_row(
                "SELECT (SELECT current_balance FROM account WHERE id = 1), parent_account_id, tracked_isin \
                 FROM account WHERE id = 2",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            assert_eq!(
                kept,
                ("12.34".to_owned(), Some(1), Some("FR0000120271".to_owned()))
            );
            let children: i64 = conn.query_row(
                "SELECT count(*) FROM \"transaction\" WHERE account_id = 1",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(children, 1);
            assert!(super::super::query_foreign_key_violations(conn)?.is_empty());

            conn.execute(
                "INSERT INTO account (member_id, name, type) VALUES (1, 'Bricks', 'CROWDFUNDING')",
                [],
            )?;
            let bogus = conn.execute(
                "INSERT INTO account (member_id, name, type) VALUES (1, 'X', 'BOGUS')",
                [],
            );
            assert!(bogus.is_err(), "unknown types are still refused");

            let indexes: Vec<String> = conn
                .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'account' AND name NOT LIKE 'sqlite_%'")?
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            for index in [
                "account_external_unique_active",
                "idx_account_deleted_at",
                "idx_account_external_id",
                "idx_account_iban_member",
                "idx_account_member",
                "idx_account_parent_account_id",
                "idx_account_requisition",
            ] {
                assert!(indexes.iter().any(|i| i == index), "{index} is missing");
            }
            Ok(())
        })
        .expect("v10");
        db.verify_schema().expect("schema parity after V10");
    }

    #[test]
    fn v13_creates_yomoni_connection_with_constraints_and_member_cascade() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all)?, all.len());
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Alice', 0);",
            )?;
            conn.execute(
                "INSERT INTO yomoni_connection (member_id, refresh_token, revision, status) \
                 VALUES (1, 'enc-tok', 'rev-1', 'CONNECTED')",
                [],
            )?;
            assert!(
                conn.execute(
                    "INSERT INTO yomoni_connection (member_id, refresh_token, revision, status) \
                     VALUES (1, 'enc-tok-2', 'rev-2', 'CONNECTED')",
                    [],
                )
                .is_err(),
                "at most one Yomoni connection per member"
            );
            assert!(
                conn.execute(
                    "INSERT INTO yomoni_connection (member_id, refresh_token, revision, status) \
                     VALUES (2, 'enc-tok', 'rev-1', 'CONNECTED')",
                    [],
                )
                .is_err(),
                "member_id must reference family_member"
            );
            assert!(
                conn.execute(
                    "UPDATE yomoni_connection SET status = 'BOGUS' WHERE member_id = 1",
                    [],
                )
                .is_err(),
                "status CHECK rejects unknown values"
            );
            for status in ["ERROR", "REAUTH_REQUIRED", "CONNECTED"] {
                conn.execute(
                    "UPDATE yomoni_connection SET status = ?1 WHERE member_id = 1",
                    [status],
                )?;
            }
            conn.execute("DELETE FROM family_member WHERE id = 1", [])?;
            let remaining: i64 =
                conn.query_row("SELECT count(*) FROM yomoni_connection", [], |row| {
                    row.get(0)
                })?;
            assert_eq!(
                remaining, 0,
                "deleting a member cascades to yomoni_connection"
            );
            Ok(())
        })
        .expect("v13");
        db.verify_schema().expect("schema parity after V13");
    }

    #[test]
    fn v15_reclassifies_auto_tr_cash_legs_and_drops_unused_purchase_category() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..14])?, 14);
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES
                     (1, 'Alice', 0),
                     (2, 'Bob', 0),
                     (3, 'Carol', 0),
                     (4, 'Dave', 0),
                     (5, 'Eve', 0);
                 INSERT INTO account (id, member_id, name, type, provider, currency, current_balance, is_manual) VALUES
                     (10, 1, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', '100', 0),
                     (20, 2, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', '100', 0),
                     (21, 2, 'Other Bank', 'CHECKING', 'OtherBank', 'EUR', '100', 0),
                     (30, 3, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', '100', 0),
                     (40, 4, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', '100', 0),
                     (50, 5, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', '100', 0);
                 INSERT INTO category (id, member_id, slug, name, kind, archived) VALUES
                     (101, 1, 'investissement', 'Investissement', 'TRANSFER', 0),
                     (102, 1, 'investissement-titres', 'Investissement', 'EXPENSE', 0),
                     (201, 2, 'investissement', 'Investissement', 'TRANSFER', 0),
                     (202, 2, 'investissement-titres', 'Investissement', 'EXPENSE', 0),
                     (301, 3, 'investissement', 'Investissement', 'TRANSFER', 0),
                     (302, 3, 'investissement-titres', 'Investissement', 'EXPENSE', 0),
                     (401, 4, 'investissement', 'Investissement', 'TRANSFER', 1),
                     (402, 4, 'investissement-titres', 'Investissement', 'EXPENSE', 0),
                     (501, 5, 'investissement', 'Investissement', 'EXPENSE', 0),
                     (502, 5, 'investissement-titres', 'Investissement', 'EXPENSE', 0);
                 INSERT INTO \"transaction\"
                     (id, account_id, date, description, amount, category, is_manual, category_manual, external_id, category_id)
                 VALUES
                     (1001, 10, '2026-01-05', 'BUY World ETF', '-100', 'TRADING', 0, 0, 'tr-1_cash', 102),
                     (1002, 10, '2026-01-06', 'SELL World ETF', '50', 'trading', 0, 0, 'tr-2_cash', 102),
                     (2001, 20, '2026-01-05', 'Auto TR buy', '-100', 'TRADING', 0, 0, 'tr-b1_cash', 202),
                     (2002, 20, '2026-01-06', 'Manual category', '-200', 'TRADING', 0, 1, 'tr-b2_cash', 202),
                     (2003, 20, '2026-01-07', 'Manual row', '-300', 'TRADING', 1, 0, 'tr-b3_cash', 202),
                     (2004, 21, '2026-01-08', 'Other bank', '-50', 'TRADING', 0, 0, 'other-1_cash', 202),
                     (3001, 30, '2026-01-05', 'Auto TR buy', '-100', 'TRADING', 0, 0, 'tr-c1_cash', 302),
                     (4001, 40, '2026-01-05', 'Archived target', '-100', 'TRADING', 0, 0, 'tr-d1_cash', 402),
                     (5001, 50, '2026-01-05', 'Non-transfer target', '-100', 'TRADING', 0, 0, 'tr-e1_cash', 502);
                 INSERT INTO budget (id, member_id, category_id, monthly_limit)
                     VALUES (1, 3, 302, '500.00');
                 INSERT INTO categorization_rule (id, member_id, match_type, pattern, category_id)
                     VALUES (1, 3, 'KEYWORD', 'etf', 302);",
            )?;

            assert_eq!(migrate_with(conn, &all)?, all.len() - 14);

            let tx_categories: Vec<(i64, Option<i64>)> = conn
                .prepare("SELECT id, category_id FROM \"transaction\" ORDER BY id")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            assert_eq!(
                tx_categories,
                vec![
                    (1001, Some(101)),
                    (1002, Some(101)),
                    (2001, Some(201)),
                    (2002, Some(202)),
                    (2003, Some(202)),
                    (2004, Some(202)),
                    (3001, Some(301)),
                    (4001, Some(402)),
                    (5001, Some(502)),
                ]
            );

            let remaining_old: Vec<i64> = conn
                .prepare(
                    "SELECT id FROM category WHERE slug = 'investissement-titres' ORDER BY id",
                )?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            assert_eq!(remaining_old, vec![202, 302, 402, 502]);
            assert!(super::super::query_foreign_key_violations(conn)?.is_empty());
            Ok(())
        })
        .expect("v15");
        db.verify_schema().expect("schema parity after V15");
        let integrity = db.check_integrity().expect("integrity check after V15");
        assert!(integrity.integrity_ok, "{:?}", integrity.integrity_messages);
        assert!(integrity.foreign_key_violations.is_empty());
    }

    #[test]
    fn v19_accepts_bricks_and_keeps_the_stored_sessions() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        let sessions = "SELECT bank, session_state, skipped_accounts, region, last_successful_sync_at \
                        FROM sidecar_session ORDER BY id";
        type Stored = (
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
        );
        let read = |conn: &Connection| -> Result<Vec<Stored>, rusqlite::Error> {
            conn.prepare(sessions)?
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?
                .collect()
        };
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..18])?, 18);
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Bob', 0);
                 INSERT INTO sidecar_session (bank, member_id, session_state, skipped_accounts, last_successful_sync_at)
                     VALUES ('BOURSO', 1, 'a', '1', '2026-01-02T03:04:05.000000Z');
                 INSERT INTO sidecar_session (bank, member_id, session_state, region)
                     VALUES ('BANQUE_POPULAIRE', 1, 'b', 'BRED');
                 INSERT INTO sidecar_session (bank, member_id, session_state, last_successful_sync_at)
                     VALUES ('PREMIERE_BRIQUE', 1, 'c', '2026-01-03T03:04:05.000000Z');",
            )?;
            let bricks =
                "INSERT INTO sidecar_session (bank, member_id, session_state) VALUES ('BRICKS', 1, 'd')";
            assert!(
                conn.execute(bricks, []).is_err(),
                "the old CHECK refuses the new bank"
            );
            let before = read(conn)?;
            assert_eq!(before.len(), 3);

            assert_eq!(migrate_with(conn, &all[..19])?, 1);

            assert_eq!(read(conn)?, before);
            conn.execute(bricks, [])?;
            assert!(super::super::query_foreign_key_violations(conn)?.is_empty());
            Ok(())
        })
        .expect("v19");
    }

    #[test]
    fn v21_lets_an_amex_session_keep_credentials_and_keeps_the_rows_and_index() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..20])?, 20);
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Bob', 0);
                 INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials) VALUES ('CORUM', 1, 's', 'c');
                 INSERT INTO sidecar_session (bank, member_id, session_state, skipped_accounts) VALUES ('BOURSO', 1, 's', 'x');
                 INSERT INTO sidecar_session (bank, member_id, session_state, last_successful_sync_at) VALUES ('PREMIERE_BRIQUE', 1, 's', '2026-01-02T03:04:05.000000Z');
                 INSERT INTO sidecar_session (bank, member_id, session_state) VALUES ('BRICKS', 1, 'b');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state) VALUES (50, 'SOFIDY', 1, 's');
                 DELETE FROM sidecar_session WHERE id = 50;",
            )?;
            let refused = conn.execute(
                "INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials) VALUES ('AMEX', 1, 's', 'c')",
                [],
            );
            assert!(refused.is_err(), "the old CHECK refuses AMEX credentials");

            assert_eq!(migrate_with(conn, &all[..21])?, 1);

            let fk_on: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
            assert_eq!(fk_on, 1);
            let kept: (String, Option<String>) = conn.query_row(
                "SELECT (SELECT encrypted_credentials FROM sidecar_session WHERE bank = 'CORUM'), skipped_accounts \
                 FROM sidecar_session WHERE bank = 'BOURSO'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!(kept, ("c".to_owned(), Some("x".to_owned())));
            let last_success: Option<String> = conn.query_row(
                "SELECT last_successful_sync_at FROM sidecar_session WHERE bank = 'PREMIERE_BRIQUE'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(
                last_success.as_deref(),
                Some("2026-01-02T03:04:05.000000Z"),
                "the column V18 added and the bank V17 added survive the rebuild"
            );
            let bricks: i64 = conn.query_row(
                "SELECT count(*) FROM sidecar_session WHERE bank = 'BRICKS'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(bricks, 1, "the bank V19 added survives the rebuild");
            assert!(super::super::query_foreign_key_violations(conn)?.is_empty());

            conn.execute(
                "INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials) VALUES ('AMEX', 1, 's', 'c')",
                [],
            )?;
            assert!(
                conn.last_insert_rowid() > 50,
                "the id of a deleted row is not reused after the rebuild"
            );
            let other = conn.execute(
                "INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials) VALUES ('TRADE_REPUBLIC', 1, 's', 'c')",
                [],
            );
            assert!(other.is_err(), "banks without a stored login are still refused");
            let index: i64 = conn.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'ix_sidecar_session_member'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(index, 1);
            migrate_with(conn, &all)?;
            Ok(())
        })
        .expect("v21");
        db.verify_schema().expect("schema parity after V21");
    }

    #[test]
    fn v23_accepts_linxea_and_keeps_the_stored_sessions() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        let sessions = "SELECT bank, session_state, encrypted_credentials, skipped_accounts, region, last_successful_sync_at \
                        FROM sidecar_session ORDER BY id";
        type Stored = (
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        );
        let read = |conn: &Connection| -> Result<Vec<Stored>, rusqlite::Error> {
            conn.prepare(sessions)?
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                })?
                .collect()
        };
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..22])?, 22);
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Bob', 0);
                 INSERT INTO sidecar_session (bank, member_id, session_state, skipped_accounts, last_successful_sync_at)
                     VALUES ('BOURSO', 1, 'a', '1', '2026-01-02T03:04:05.000000Z');
                 INSERT INTO sidecar_session (bank, member_id, session_state, region)
                     VALUES ('BANQUE_POPULAIRE', 1, 'b', 'BRED');
                 INSERT INTO sidecar_session (bank, member_id, session_state, last_successful_sync_at)
                     VALUES ('PREMIERE_BRIQUE', 1, 'c', '2026-01-03T03:04:05.000000Z');
                 INSERT INTO sidecar_session (bank, member_id, session_state, last_successful_sync_at)
                     VALUES ('BRICKS', 1, 'd', '2026-01-04T03:04:05.000000Z');
                 INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials)
                     VALUES ('AMEX', 1, 'e', 'amex-enc');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state) VALUES (50, 'SOFIDY', 1, 's');
                 DELETE FROM sidecar_session WHERE id = 50;",
            )?;
            let linxea = "INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials) \
                          VALUES ('LINXEA', 1, 'f', 'enc')";
            assert!(
                conn.execute(linxea, []).is_err(),
                "the old CHECK refuses the new bank"
            );
            let before = read(conn)?;
            assert_eq!(before.len(), 5);

            assert_eq!(migrate_with(conn, &all[..23])?, 1);

            assert_eq!(read(conn)?, before);
            conn.execute(linxea, [])?;
            assert!(
                conn.last_insert_rowid() > 50,
                "the id of a deleted row is not reused after the rebuild"
            );
            assert!(super::super::query_foreign_key_violations(conn)?.is_empty());
            migrate_with(conn, &all)?;
            Ok(())
        })
        .expect("v23");
        db.verify_schema().expect("schema parity after V23");
    }

    #[test]
    fn v31_accepts_sg_and_keeps_existing_rows() {
        let db = super::super::SqliteDb::open_in_memory().expect("open");
        let all = migrations();
        type Stored = (
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        );
        let read = |conn: &Connection| -> rusqlite::Result<Vec<Stored>> {
            conn.prepare(
                "SELECT bank, session_state, encrypted_credentials, region, skipped_accounts, last_successful_sync_at
                   FROM sidecar_session ORDER BY id",
            )?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })?
            .collect()
        };
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..30])?, 30);
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Bob', 0);
                 INSERT INTO sidecar_session (bank, member_id, session_state, skipped_accounts, last_successful_sync_at)
                     VALUES ('BOURSO', 1, 'a', '1', '2026-01-02T03:04:05.000000Z');
                 INSERT INTO sidecar_session (bank, member_id, session_state, last_successful_sync_at)
                     VALUES ('BRICKS', 1, 'b', '2026-01-03T03:04:05.000000Z');
                 INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials)
                     VALUES ('AMEX', 1, 'x', 'c');
                 INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials)
                     VALUES ('LINXEA', 1, 'l', 'linxea-enc');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state)
                     VALUES (50, 'SOFIDY', 1, 's');
                 DELETE FROM sidecar_session WHERE id = 50;",
            )?;
            let sg =
                "INSERT INTO sidecar_session (bank, member_id, session_state) VALUES ('SOCIETE_GENERALE', 1, 'c')";
            assert!(
                conn.execute(sg, []).is_err(),
                "the old CHECK refuses the new bank"
            );
            let before = read(conn)?;
            assert_eq!(before.len(), 4);

            assert_eq!(migrate_with(conn, &all[..31])?, 1);

            assert_eq!(read(conn)?, before);
            conn.execute(sg, [])?;
            assert!(
                conn.last_insert_rowid() > 50,
                "the id of a deleted row is not reused after the rebuild"
            );
            assert!(super::super::query_foreign_key_violations(conn)?.is_empty());
            migrate_with(conn, &all)?;
            Ok(())
        })
        .expect("v31");
        db.verify_schema().expect("schema parity after V31");
    }

    #[test]
    fn v32_lets_bpce_banks_hold_several_sessions_and_keeps_the_rows_and_ids() {
        let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
        let all = migrations();
        db.with_conn(|conn| {
            assert_eq!(migrate_with(conn, &all[..31])?, 31);
            conn.execute_batch(
                "INSERT INTO family_member (id, display_name, is_managed) VALUES (1, 'Bob', 0);
                 INSERT INTO sidecar_session (id, bank, member_id, session_state, skipped_accounts, last_successful_sync_at) VALUES (7, 'BOURSO', 1, 's', '[]', '2026-12-01T10:00:00.000000Z');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state) VALUES (5, 'PREMIERE_BRIQUE', 1, 's');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state) VALUES (8, 'CAISSE_EPARGNE', 1, 's');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state) VALUES (20, 'CMES', 1, 's');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state) VALUES (10, 'BRICKS', 1, 's');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state, encrypted_credentials) VALUES (11, 'AMEX', 1, 's', 'c');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state, encrypted_credentials) VALUES (14, 'LINXEA', 1, 's', 'l');
                 INSERT INTO sidecar_session (id, bank, member_id, session_state) VALUES (15, 'SOCIETE_GENERALE', 1, 's');
                 DELETE FROM sidecar_session WHERE id = 20;",
            )?;

            assert_eq!(migrate_with(conn, &all)?, 1);

            let fk_on: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
            assert_eq!(fk_on, 1);
            let skipped: Option<String> = conn.query_row(
                "SELECT skipped_accounts FROM sidecar_session WHERE id = 7",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(skipped.as_deref(), Some("[]"));
            let succeeded: Option<String> = conn.query_row(
                "SELECT last_successful_sync_at FROM sidecar_session WHERE id = 7",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(
                succeeded.as_deref(),
                Some("2026-12-01T10:00:00.000000Z"),
                "V18's last_successful_sync_at survives the rebuild"
            );
            let kept: i64 = conn.query_row(
                "SELECT count(*) FROM sidecar_session WHERE id = 5 AND bank = 'PREMIERE_BRIQUE'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(kept, 1, "V17's PREMIERE_BRIQUE bank survives the rebuild");
            let later: i64 = conn.query_row(
                "SELECT count(*) FROM sidecar_session WHERE (id = 10 AND bank = 'BRICKS') OR (id = 11 AND bank = 'AMEX' AND encrypted_credentials = 'c')",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(later, 2, "V19's BRICKS bank and V21's AMEX stored login survive the rebuild");
            let latest: i64 = conn.query_row(
                "SELECT count(*) FROM sidecar_session WHERE (id = 14 AND bank = 'LINXEA' AND encrypted_credentials = 'l') OR (id = 15 AND bank = 'SOCIETE_GENERALE')",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(latest, 2, "V23's LINXEA stored login and V31's SOCIETE_GENERALE survive the rebuild");
            conn.execute(
                "INSERT INTO sidecar_session (bank, member_id, session_state) VALUES ('CAISSE_EPARGNE', 1, 's')",
                [],
            )?;
            let new_id: i64 =
                conn.query_row("SELECT max(id) FROM sidecar_session", [], |r| r.get(0))?;
            assert_eq!(new_id, 21, "a deleted id is never handed out again");
            for region in ["SUD", "NORD"] {
                conn.execute(
                    "INSERT INTO sidecar_session (bank, member_id, session_state, region) VALUES ('BANQUE_POPULAIRE', 1, 's', ?1)",
                    [region],
                )?;
            }
            assert!(
                conn.execute(
                    "INSERT INTO sidecar_session (bank, member_id, session_state) VALUES ('BOURSO', 1, 's')",
                    [],
                )
                .is_err(),
                "every other bank keeps one session per member"
            );
            assert!(
                conn.execute(
                    "INSERT INTO sidecar_session (bank, member_id, session_state, skipped_accounts) VALUES ('CORUM', 1, 's', '[]')",
                    [],
                )
                .is_err(),
                "V6's CHECK survives the rebuild"
            );
            let indexes: Vec<String> = conn
                .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'sidecar_session' AND name NOT LIKE 'sqlite_%'")?
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            for index in ["ix_sidecar_session_member", "uq_sidecar_session_bank_member"] {
                assert!(indexes.iter().any(|i| i == index), "{index} is missing");
            }
            conn.execute("DELETE FROM family_member WHERE id = 1", [])?;
            let remaining: i64 =
                conn.query_row("SELECT count(*) FROM sidecar_session", [], |r| r.get(0))?;
            assert_eq!(remaining, 0, "deleting a member still cascades");
            Ok(())
        })
        .expect("v32");
        db.verify_schema().expect("schema parity after V32");
    }
}
