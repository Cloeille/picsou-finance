//! Encrypted portable archive of a Picsou instance (`picsou export-archive <out>` and
//! `picsou import-archive <in> [--replace]`), the way to move data between the Docker and the
//! desktop install (issue #865).
//!
//! The archive is a zip (`manifest.json`, `picsou.db`, `secrets/crypto_key` and, when the
//! instance has one, `keys/enablebanking-private.pem`) sealed as a whole:
//! `b"PICSOUA1" | salt (32) | nonce (12) | AES-256-GCM(zip)`, the key being
//! PBKDF2-HMAC-SHA256(passphrase, salt, 600 000). The JWT secret, the sidecar key, the PostgreSQL
//! password, logs and backups never enter it.
//!
//! Messages carry paths, table names and counts only: never the passphrase, a key or SQL text.
//! Key material and the plaintext zip live in `Zeroizing` buffers.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use aes_gcm::aead::{Aead, AeadInOut, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use rand::RngExt;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sqlx::{Connection as _, PgConnection, PgPool};
use zeroize::Zeroizing;

use super::sqlite::export_pg::{ExportError, export_pg_to_sqlite_verified};
use super::sqlite::migrate::{HISTORY_TABLE, migrations};
use super::sqlite::{SqliteDb, SqliteError};
use super::{archive_pg, connect_options, flyway, schema};
use crate::clock::{Clock, SystemClock};
use crate::config::{Config, Datasource, Env};
use crate::crypto::encryption::CryptoEncryption;
use crate::crypto::secrets::crypto_key_file;

pub const FORMAT_VERSION: u32 = 1;
pub const PASSPHRASE_VARIABLE: &str = "PICSOU_ARCHIVE_PASSPHRASE";
pub const MIN_PASSPHRASE_CHARS: usize = 12;

const MAGIC: &[u8; 8] = b"PICSOUA1";
const SALT_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;
const TAG_BYTES: usize = 16;
const PBKDF2_ITERATIONS: u32 = 600_000;
const MANIFEST_ENTRY: &str = "manifest.json";
const DB_ENTRY: &str = "picsou.db";
const CRYPTO_KEY_ENTRY: &str = "secrets/crypto_key";
const ENABLEBANKING_ENTRY: &str = "keys/enablebanking-private.pem";
/// The only entries an archive may hold.
const ENTRIES: [&str; 4] = [
    MANIFEST_ENTRY,
    DB_ENTRY,
    CRYPTO_KEY_ENTRY,
    ENABLEBANKING_ENTRY,
];
const MAX_MANIFEST_BYTES: u64 = 1 << 20;
/// A key file is a few hundred bytes at most (an RSA PEM is about 2 KiB).
const MAX_KEY_BYTES: u64 = 64 << 10;
/// The whole archive is held in memory, so one entry is capped well below AES-GCM's limit.
pub const MAX_ENTRY_BYTES: u64 = 1 << 30;
/// A sealed archive: the largest entry plus the zip framing, the manifest and the keys.
pub const MAX_ARCHIVE_BYTES: u64 = MAX_ENTRY_BYTES + (16 << 20);
const INUSE_BUSY_TIMEOUT: Duration = Duration::from_millis(100);

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("{PASSPHRASE_VARIABLE} is required")]
    PassphraseMissing,
    #[error("{PASSPHRASE_VARIABLE} must have at least {MIN_PASSPHRASE_CHARS} characters")]
    PassphraseTooShort,
    #[error("output file already exists: {0}")]
    OutputExists(PathBuf),
    #[error(
        "no encryption key to archive: set CRYPTO_ENCRYPTION_KEY or put crypto_key in PICSOU_SECRETS_DIR"
    )]
    NoCryptoKey,
    #[error("SQLite database file does not exist: {0}")]
    SourceMissing(PathBuf),
    #[error("not a Picsou archive")]
    NotAnArchive,
    #[error("wrong passphrase or corrupted archive")]
    Decrypt,
    #[error("corrupted archive: {0}")]
    Corrupt(String),
    #[error(
        "archive format {0} is newer than this binary supports ({FORMAT_VERSION}): update Picsou"
    )]
    NewerFormat(u32),
    #[error(
        "archive has SQLite migration V{0}, which this binary does not know: update Picsou first"
    )]
    NewerSchema(String),
    #[error("target database already holds data: {0} (pass --replace to move it to backups/)")]
    TargetNotEmpty(PathBuf),
    #[error("the target database is open by a running Picsou: stop the app first ({0})")]
    InUse(PathBuf),
    #[error(
        "target database already holds data (pass --replace to overwrite it; PostgreSQL data is not backed up, only the key files move to backups/)"
    )]
    DatabaseNotEmpty,
    #[error("no place for the encryption key: set PICSOU_SECRETS_DIR on the target")]
    NoKeyDestination,
    #[error(
        "no place for the Enable Banking key: ENABLEBANKING_PRIVATE_KEY_PATH is empty on the target"
    )]
    NoEnableBankingKeyDestination,
    #[error("refusing to replace a symbolic link: {0}")]
    SymlinkDestination(PathBuf),
    #[error(
        "CRYPTO_ENCRYPTION_KEY is set on the target and differs from the archived key: the server would ignore the imported key, unset it first"
    )]
    KeyOverridden,
    #[error("imported database failed verification: {0}")]
    Verification(String),
    #[error("{what} is larger than {}", format_size_limit(*limit))]
    TooLarge { what: &'static str, limit: u64 },
    #[error(
        "the database migration history does not match this binary ({0}): run `picsou migrate` with the same version first"
    )]
    SchemaMismatch(String),
    #[error("{context}: {source}")]
    Io {
        context: &'static str,
        source: std::io::Error,
    },
    #[error("SQLite error: {0}")]
    Sqlite(#[from] SqliteError),
    #[error("SQLite driver error: {0}")]
    Rusqlite(#[from] rusqlite::Error),
    #[error("PostgreSQL export failed: {0}")]
    Export(#[from] ExportError),
    #[error(
        "{primary}; rollback was incomplete (restore manually from the retained backup paths): {}",
        failures.join("; ")
    )]
    RollbackIncomplete {
        primary: Box<ArchiveError>,
        failures: Vec<String>,
    },
    /// The driver error is kept for its SQLSTATE only: its text can quote a value.
    #[error("PostgreSQL import failed on [{table}]")]
    Import { table: String, source: sqlx::Error },
    #[error("a value of [{table}.{column}] cannot be converted for PostgreSQL")]
    Convert { table: String, column: String },
    /// `COMMIT` itself returned an error: the rows may or may not be in the database. `keys`
    /// names the key files (filled in by the caller, which knows the paths).
    ///
    /// The keys change right before `COMMIT`, so this is also the state a `SIGKILL` or an OOM kill
    /// during the `COMMIT` round trip leaves behind, without an error message: the imported key is
    /// in place and PostgreSQL holds either the old or the imported rows. The only kill windows
    /// are that round trip and the key placement just before it (a kill between the two moves
    /// leaves no key file; the old key is in `backups/`). A kill at any earlier point leaves the
    /// keys and the rows as they were.
    #[error(
        "the PostgreSQL commit result is unknown (the connection failed while committing), so the imported rows may or may not be stored; the archived key was kept in place and was NOT rolled back{keys}: check which rows the database holds, then keep the key that matches them"
    )]
    CommitUnknown { keys: String },
    #[error("PostgreSQL migration failed: {0}")]
    Migrate(#[from] flyway::MigrationError),
    #[error(
        "no data folder to stage an import in: use a file-backed SQLite database or set PICSOU_SECRETS_DIR"
    )]
    StagingUnavailable,
}

fn format_size_limit(limit: u64) -> String {
    if limit >= (1 << 20) && limit.is_multiple_of(1 << 20) {
        format!("{} MiB", limit >> 20)
    } else if limit >= (1 << 10) && limit.is_multiple_of(1 << 10) {
        format!("{} KiB", limit >> 10)
    } else {
        format!("{limit} bytes")
    }
}

impl ArchiveError {
    /// A stable machine-readable code for the HTTP API and the status of a staged import. It
    /// never carries a path, a table name or any other detail of the instance.
    pub fn code(&self) -> &'static str {
        match self {
            Self::PassphraseMissing => "PASSPHRASE_REQUIRED",
            Self::PassphraseTooShort => "PASSPHRASE_TOO_SHORT",
            Self::NotAnArchive => "NOT_AN_ARCHIVE",
            Self::Decrypt => "WRONG_PASSPHRASE",
            Self::Corrupt(_) => "CORRUPT_ARCHIVE",
            Self::NewerFormat(_) | Self::NewerSchema(_) => "ARCHIVE_TOO_NEW",
            Self::KeyOverridden => "KEY_OVERRIDDEN",
            Self::NoKeyDestination | Self::StagingUnavailable => "IMPORT_UNAVAILABLE",
            Self::TargetNotEmpty(_) | Self::DatabaseNotEmpty => "TARGET_NOT_EMPTY",
            Self::Verification(_) => "VERIFICATION_FAILED",
            Self::TooLarge { .. } => "ARCHIVE_TOO_LARGE",
            _ => "ARCHIVE_FAILED",
        }
    }
}

pub(super) fn io_err(context: &'static str) -> impl FnOnce(std::io::Error) -> ArchiveError {
    move |source| ArchiveError::Io { context, source }
}

fn corrupt(reason: impl Into<String>) -> ArchiveError {
    ArchiveError::Corrupt(reason.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceEngine {
    Postgres,
    Sqlite,
}

impl SourceEngine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::Sqlite => "sqlite",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format_version: u32,
    pub app_version: String,
    pub source_engine: SourceEngine,
    /// Latest SQLite migration applied to the archived database.
    pub sqlite_migration: String,
    pub table_counts: BTreeMap<String, u64>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct ExportReport {
    pub source_engine: SourceEngine,
    pub tables: usize,
    pub rows: u64,
    pub enablebanking_key: bool,
}

#[derive(Debug, Clone)]
pub struct ImportReport {
    pub tables: usize,
    pub rows: u64,
    pub backup_dir: Option<PathBuf>,
    pub enablebanking_key: bool,
}

pub enum ExportSource<'a> {
    Postgres(&'a PgPool),
    Sqlite(&'a Path),
}

/// What an archive holds once opened. Key material is zeroed on drop and never printed.
pub struct Contents {
    pub manifest: Manifest,
    pub database: Vec<u8>,
    pub crypto_key: Zeroizing<Vec<u8>>,
    pub enablebanking_key: Option<Zeroizing<Vec<u8>>>,
}

impl fmt::Debug for Contents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Contents")
            .field("manifest", &self.manifest)
            .field("database_bytes", &self.database.len())
            .field("crypto_key_bytes", &self.crypto_key.len())
            .field(
                "enablebanking_key_bytes",
                &self.enablebanking_key.as_ref().map(|key| key.len()),
            )
            .finish()
    }
}

/// A passphrase is required and has at least 12 characters.
pub fn check_passphrase(value: &str) -> Result<(), ArchiveError> {
    if value.is_empty() {
        return Err(ArchiveError::PassphraseMissing);
    }
    if value.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(ArchiveError::PassphraseTooShort);
    }
    Ok(())
}

/// Reads the passphrase of the command line from `PICSOU_ARCHIVE_PASSPHRASE`.
pub fn passphrase(env: &Env) -> Result<Zeroizing<String>, ArchiveError> {
    let value = env
        .raw(PASSPHRASE_VARIABLE)
        .ok_or(ArchiveError::PassphraseMissing)?;
    check_passphrase(value)?;
    Ok(Zeroizing::new(value.to_owned()))
}

fn derive_cipher(passphrase: &str, salt: &[u8]) -> Result<Aes256Gcm, ArchiveError> {
    let mut key = Zeroizing::new([0u8; 32]);
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(
        passphrase.as_bytes(),
        salt,
        PBKDF2_ITERATIONS,
        key.as_mut_slice(),
    );
    Aes256Gcm::new_from_slice(key.as_slice()).map_err(|_| ArchiveError::Decrypt)
}

/// Seals `plain` under the passphrase: header (magic, salt, nonce), then the AES-GCM ciphertext,
/// with the header as associated data.
pub fn seal(plain: &[u8], passphrase: &str) -> Result<Vec<u8>, ArchiveError> {
    let mut header = Vec::with_capacity(MAGIC.len() + SALT_BYTES + NONCE_BYTES);
    header.extend_from_slice(MAGIC);
    let mut random = [0u8; SALT_BYTES + NONCE_BYTES];
    rand::rng().fill(&mut random[..]);
    header.extend_from_slice(&random);
    let cipher = derive_cipher(passphrase, &header[MAGIC.len()..MAGIC.len() + SALT_BYTES])?;
    let nonce = Nonce::try_from(&header[MAGIC.len() + SALT_BYTES..])
        .map_err(|_| corrupt("invalid nonce"))?;
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plain,
                aad: &header,
            },
        )
        .map_err(|_| corrupt("encryption failed"))?;
    header.extend_from_slice(&ciphertext);
    Ok(header)
}

/// Opens a sealed archive. A wrong passphrase and a modified byte are the same error.
pub fn open(file: &[u8], passphrase: &str) -> Result<Zeroizing<Vec<u8>>, ArchiveError> {
    let header_len = MAGIC.len() + SALT_BYTES + NONCE_BYTES;
    if file.len() < header_len || &file[..MAGIC.len()] != MAGIC {
        return Err(ArchiveError::NotAnArchive);
    }
    if file.len() < header_len + TAG_BYTES {
        return Err(ArchiveError::Decrypt);
    }
    let (header, ciphertext) = file.split_at(header_len);
    let cipher = derive_cipher(passphrase, &header[MAGIC.len()..MAGIC.len() + SALT_BYTES])?;
    let nonce =
        Nonce::try_from(&header[MAGIC.len() + SALT_BYTES..]).map_err(|_| ArchiveError::Decrypt)?;
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad: header,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| ArchiveError::Decrypt)
}

/// As [`open`], on a sealed archive it owns: the ciphertext is decrypted where it lies, so the
/// plain zip reuses the upload's buffer instead of adding a second one of the same size.
pub fn open_owned(file: Vec<u8>, passphrase: &str) -> Result<Zeroizing<Vec<u8>>, ArchiveError> {
    let mut file = Zeroizing::new(file);
    let header_len = MAGIC.len() + SALT_BYTES + NONCE_BYTES;
    if file.len() < header_len || &file[..MAGIC.len()] != MAGIC {
        return Err(ArchiveError::NotAnArchive);
    }
    if file.len() < header_len + TAG_BYTES {
        return Err(ArchiveError::Decrypt);
    }
    let header = file[..header_len].to_vec();
    let cipher = derive_cipher(passphrase, &header[MAGIC.len()..MAGIC.len() + SALT_BYTES])?;
    let nonce =
        Nonce::try_from(&header[MAGIC.len() + SALT_BYTES..]).map_err(|_| ArchiveError::Decrypt)?;
    file.drain(..header_len);
    cipher
        .decrypt_in_place(&nonce, &header, &mut *file)
        .map_err(|_| ArchiveError::Decrypt)?;
    Ok(file)
}

/// Builds the zip of an archive.
pub fn pack(contents: &Contents) -> Result<Zeroizing<Vec<u8>>, ArchiveError> {
    let manifest = serde_json::to_vec_pretty(&contents.manifest)
        .map_err(|_| corrupt("manifest cannot be written"))?;
    let mut entries: Vec<(&str, &[u8], u64)> = vec![
        (MANIFEST_ENTRY, &manifest, MAX_MANIFEST_BYTES),
        (DB_ENTRY, contents.database.as_slice(), MAX_ENTRY_BYTES),
        (
            CRYPTO_KEY_ENTRY,
            contents.crypto_key.as_slice(),
            MAX_KEY_BYTES,
        ),
    ];
    if let Some(key) = &contents.enablebanking_key {
        entries.push((ENABLEBANKING_ENTRY, key.as_slice(), MAX_KEY_BYTES));
    }
    // Refuse here what `unpack` would refuse, so no archive is written that cannot be restored.
    for (name, bytes, limit) in &entries {
        if bytes.len() as u64 > *limit {
            return Err(corrupt(format!("{name} is too large")));
        }
    }
    check_crypto_key(&contents.crypto_key)?;
    let mut zip = zip::ZipWriter::new(ZeroizingCursor::default());
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes, _) in entries {
        zip.start_file(name, options)
            .map_err(|_| corrupt(format!("cannot add {name}")))?;
        zip.write_all(bytes)
            .map_err(io_err("cannot add an entry"))?;
    }
    Ok(zip
        .finish()
        .map_err(|_| corrupt("cannot finish the zip"))?
        .buf)
}

/// An in-memory `Write + Seek` sink for the plaintext zip. A `Cursor<Vec<u8>>` frees its old
/// buffer unwiped each time it grows; this one copies into a larger `Zeroizing` buffer and lets
/// the old one wipe itself on drop, so no copy of the zip outlives `pack` in freed memory.
#[derive(Default)]
struct ZeroizingCursor {
    buf: Zeroizing<Vec<u8>>,
    pos: usize,
}

impl Write for ZeroizingCursor {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let end = self
            .pos
            .checked_add(data.len())
            .ok_or_else(|| std::io::Error::other("zip too large"))?;
        if end > self.buf.capacity() {
            let mut grown = Zeroizing::new(Vec::with_capacity(
                end.max(self.buf.capacity().saturating_mul(2)),
            ));
            grown.extend_from_slice(&self.buf);
            self.buf = grown;
        }
        if end > self.buf.len() {
            self.buf.resize(end, 0);
        }
        self.buf[self.pos..end].copy_from_slice(data);
        self.pos = end;
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl std::io::Seek for ZeroizingCursor {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        use std::io::SeekFrom;
        let (base, offset) = match to {
            SeekFrom::Start(n) => (0, i64::try_from(n).map_err(std::io::Error::other)?),
            SeekFrom::End(n) => (self.buf.len(), n),
            SeekFrom::Current(n) => (self.pos, n),
        };
        let pos = i64::try_from(base)
            .ok()
            .and_then(|b| b.checked_add(offset))
            .and_then(|p| usize::try_from(p).ok())
            .ok_or_else(|| std::io::Error::other("seek out of range"))?;
        self.pos = pos;
        Ok(pos as u64)
    }
}

fn read_entry<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Result<Option<Zeroizing<Vec<u8>>>, ArchiveError> {
    let entry = match zip.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(_) => return Err(corrupt(format!("cannot read {name}"))),
    };
    // Sized up front so `read_to_end` never reallocates and frees an unwiped copy.
    let capacity = usize::try_from(entry.size().min(limit) + 1).unwrap_or(0);
    let mut bytes = Zeroizing::new(Vec::with_capacity(capacity));
    entry
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| corrupt(format!("cannot read {name}")))?;
    if bytes.len() as u64 > limit {
        return Err(corrupt(format!("{name} is too large")));
    }
    Ok(Some(bytes))
}

/// The secret loader reads a key file without its trailing newlines.
pub fn trim_newline(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().rposition(|b| *b != b'\n').map_or(0, |i| i + 1);
    &bytes[..end]
}

/// Checks that `bytes` (trailing newlines ignored) parse as a Picsou encryption key: base64 of
/// 16, 24 or 32 bytes.
pub fn check_crypto_key(bytes: &[u8]) -> Result<(), ArchiveError> {
    let trimmed = trim_newline(bytes);
    if trimmed.is_empty() {
        return Err(corrupt("secrets/crypto_key is empty"));
    }
    std::str::from_utf8(trimmed)
        .ok()
        .and_then(|key| CryptoEncryption::new(key).ok())
        .map(|_| ())
        .ok_or_else(|| corrupt("secrets/crypto_key is not a valid encryption key"))
}

/// Parses the zip of an archive and checks the entries and the manifest (format and migration)
/// before anything else is looked at.
pub fn unpack(zip_bytes: &[u8]) -> Result<Contents, ArchiveError> {
    unpack_bounded(zip_bytes, MAX_ENTRY_BYTES)
}

/// As [`unpack`], with the database refused above `database_limit` bytes once decompressed (at
/// most [`MAX_ENTRY_BYTES`]): a small upload can hold a far larger database, and that database
/// is held in memory.
pub fn unpack_bounded(zip_bytes: &[u8], database_limit: u64) -> Result<Contents, ArchiveError> {
    let database_limit = database_limit.min(MAX_ENTRY_BYTES);
    let mut zip = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|_| corrupt("the content is not a zip"))?;
    if zip.has_duplicate_names() {
        return Err(corrupt("the zip has duplicate entry names"));
    }
    for name in zip.file_names() {
        let known = name.as_deref().is_ok_and(|name| ENTRIES.contains(&name));
        if !known {
            return Err(corrupt("the zip has an unexpected entry"));
        }
    }
    let manifest_bytes = read_entry(&mut zip, MANIFEST_ENTRY, MAX_MANIFEST_BYTES)?
        .ok_or_else(|| corrupt("manifest.json is missing"))?;
    let manifest = parse_manifest(&manifest_bytes)?;
    if let Ok(entry) = zip.by_name(DB_ENTRY) {
        check_size("the archived database", entry.size(), database_limit)?;
    }
    let mut database = read_entry(&mut zip, DB_ENTRY, database_limit)?
        .ok_or_else(|| corrupt(format!("{DB_ENTRY} is missing")))?;
    let crypto_key = read_entry(&mut zip, CRYPTO_KEY_ENTRY, MAX_KEY_BYTES)?
        .ok_or_else(|| corrupt(format!("{CRYPTO_KEY_ENTRY} is missing")))?;
    check_crypto_key(&crypto_key)?;
    let enablebanking_key = read_entry(&mut zip, ENABLEBANKING_ENTRY, MAX_KEY_BYTES)?;
    Ok(Contents {
        manifest,
        database: std::mem::take(&mut *database),
        crypto_key,
        enablebanking_key,
    })
}

pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest, ArchiveError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| corrupt("manifest.json is not valid JSON"))?;
    let version = value
        .get("format_version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| corrupt("manifest.json has no format_version"))?;
    let version = u32::try_from(version).unwrap_or(u32::MAX);
    if version > FORMAT_VERSION {
        return Err(ArchiveError::NewerFormat(version));
    }
    let manifest: Manifest =
        serde_json::from_value(value).map_err(|_| corrupt("manifest.json is malformed"))?;
    if manifest.format_version != FORMAT_VERSION {
        return Err(corrupt("unsupported format_version"));
    }
    if !migrations()
        .iter()
        .any(|m| m.version == manifest.sqlite_migration)
    {
        return Err(ArchiveError::NewerSchema(manifest.sqlite_migration));
    }
    Ok(manifest)
}

pub(super) fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Row count of every application table (the migration history is not one).
fn table_counts(conn: &Connection) -> Result<BTreeMap<String, u64>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' \
         AND substr(name, 1, 7) <> 'sqlite_' AND name <> ?1 ORDER BY name",
    )?;
    let names = stmt
        .query_map([HISTORY_TABLE], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    names
        .into_iter()
        .map(|name| {
            let sql = format!("SELECT COUNT(*) FROM {}", quote_ident(&name));
            let count: i64 = conn.query_row(&sql, [], |r| r.get(0))?;
            Ok((name, u64::try_from(count).unwrap_or(0)))
        })
        .collect()
}

/// The highest migration version the history table records, by numeric order.
fn latest_migration(conn: &Connection) -> Result<String, ArchiveError> {
    let mut stmt = conn.prepare(&format!("SELECT version FROM {HISTORY_TABLE}"))?;
    let versions = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    versions
        .into_iter()
        .max_by_key(|v| v.parse::<u64>().unwrap_or(0))
        .ok_or_else(|| corrupt("the database has no migration history"))
}

fn open_read_only(path: &Path) -> Result<Connection, rusqlite::Error> {
    super::sqlite::initialize_library();
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
}

#[cfg(unix)]
fn chmod_unsupported(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::Unsupported
        || matches!(err.raw_os_error(), Some(libc::EOPNOTSUPP | libc::ENOSYS))
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<(), ArchiveError> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)) {
        Ok(()) => Ok(()),
        Err(err) if chmod_unsupported(&err) => {
            tracing::warn!(
                "could not chmod {:o} {}: {err} (the filesystem may not support it; archive files may be readable by other users on the host)",
                mode,
                path.display()
            );
            Ok(())
        }
        Err(err) => Err(io_err("cannot restrict file permissions")(err)),
    }
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<(), ArchiveError> {
    Ok(())
}

fn create_private_dir(dir: &Path, context: &'static str) -> Result<(), ArchiveError> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir).map_err(io_err(context))?;
    if let Err(err) = set_mode(dir, 0o700) {
        let _ = std::fs::remove_dir(dir);
        return Err(err);
    }
    Ok(())
}

/// Creates a new file readable by its owner only; never overwrites. A file this call created and
/// could not finish writing is removed, so no empty key file is left behind.
pub(super) fn write_private(path: &Path, bytes: &[u8]) -> Result<(), ArchiveError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(io_err("cannot write a file"))?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(source) = written {
        let _ = std::fs::remove_file(path);
        return Err(ArchiveError::Io {
            context: "cannot write a file",
            source,
        });
    }
    Ok(())
}

pub(super) fn ensure_dir(dir: &Path) -> Result<(), ArchiveError> {
    if dir.as_os_str().is_empty() || dir.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(io_err("cannot create a directory"))?;
    set_mode(dir, 0o700)
}

/// A private scratch directory beside the output or the target, removed on every path.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn create(parent: &Path, prefix: &str) -> Result<Self, ArchiveError> {
        let name = format!(
            "{prefix}-{}-{:016x}",
            std::process::id(),
            rand::rng().random::<u64>()
        );
        let dir = parent.join(name);
        create_private_dir(&dir, "cannot create a scratch directory")?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn parent_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Refuses a file or snapshot too large for the archive, so that nothing is written that this
/// binary would refuse to read back.
fn check_size(what: &'static str, len: u64, limit: u64) -> Result<(), ArchiveError> {
    if len > limit {
        return Err(ArchiveError::TooLarge { what, limit });
    }
    Ok(())
}

/// Reads a file up to `limit` bytes into a `Zeroizing` buffer. Returns `Ok(None)` when the file
/// does not exist; any other I/O error fails explicitly, and files larger than `limit` fail with
/// `TooLarge` before allocating more than `limit + 1` bytes.
fn read_bounded(
    path: &Path,
    what: &'static str,
    limit: u64,
    context: &'static str,
) -> Result<Option<Zeroizing<Vec<u8>>>, ArchiveError> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_err(context)(e)),
    };
    let meta_len = file.metadata().map_err(io_err(context))?.len();
    check_size(what, meta_len, limit)?;
    let capacity = usize::try_from(meta_len.min(limit) + 1).unwrap_or(0);
    let mut bytes = Zeroizing::new(Vec::with_capacity(capacity));
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(io_err(context))?;
    check_size(what, bytes.len() as u64, limit)?;
    Ok(Some(bytes))
}

/// The key as the server reads it: from `CRYPTO_ENCRYPTION_KEY`, else from
/// `PICSOU_SECRETS_DIR/crypto_key`, without trailing newlines, and parseable.
fn crypto_key_for_export(env: &Env) -> Result<Zeroizing<Vec<u8>>, ArchiveError> {
    let raw = match env.raw("CRYPTO_ENCRYPTION_KEY").filter(|v| !v.is_empty()) {
        Some(key) => {
            check_size("the encryption key", key.len() as u64, MAX_KEY_BYTES)?;
            Zeroizing::new(key.as_bytes().to_vec())
        }
        None => {
            let file = crypto_key_file(env).ok_or(ArchiveError::NoCryptoKey)?;
            read_bounded(
                &file,
                "the encryption key",
                MAX_KEY_BYTES,
                "cannot read the encryption key",
            )?
            .ok_or(ArchiveError::NoCryptoKey)?
        }
    };
    let key = trim_newline(&raw);
    if key.is_empty() {
        return Err(ArchiveError::NoCryptoKey);
    }
    check_crypto_key(key)?;
    Ok(Zeroizing::new(key.to_vec()))
}

fn enablebanking_key_path(env: &Env) -> Option<PathBuf> {
    let path = Config::enablebanking_private_key_path_of(env);
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// The Enable Banking key the instance uses: its file (unless `ENABLEBANKING_PRIVATE_KEY_PATH` is
/// explicitly empty), else the inline `ENABLEBANKING_PRIVATE_KEY` (literal `\n` standing for
/// newlines, as the server reads it). A file that exists but cannot be read is an error, never
/// "no key".
fn enablebanking_key_for_export(env: &Env) -> Result<Option<Zeroizing<Vec<u8>>>, ArchiveError> {
    let file_key = match enablebanking_key_path(env) {
        Some(path) => read_bounded(
            &path,
            "the Enable Banking key",
            MAX_KEY_BYTES,
            "cannot read the Enable Banking key",
        )?,
        None => None,
    };
    let key = match file_key {
        Some(bytes) => Some(bytes),
        None => env
            .raw("ENABLEBANKING_PRIVATE_KEY")
            .filter(|v| !v.trim().is_empty())
            .map(|inline| Zeroizing::new(inline.replace("\\n", "\n").into_bytes())),
    };
    if let Some(key) = &key {
        check_size("the Enable Banking key", key.len() as u64, MAX_KEY_BYTES)?;
    }
    Ok(key)
}

fn hard_link_unsupported(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::Unsupported {
        return true;
    }
    #[cfg(unix)]
    {
        if matches!(
            err.raw_os_error(),
            Some(libc::EOPNOTSUPP | libc::ENOSYS | libc::EPERM | libc::EXDEV | libc::EINVAL)
        ) {
            return true;
        }
    }
    false
}

/// Publishes a staged archive to `output` without ever replacing an existing file.
///
/// Prefers `hard_link` for atomic visibility on POSIX/NTFS filesystems, and falls back to
/// `create_new` (`write_private`) on filesystems without hard links (such as exFAT/FAT32).
fn publish_archive(staged: &Path, output: &Path, sealed: &[u8]) -> Result<(), ArchiveError> {
    match std::fs::hard_link(staged, output) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(ArchiveError::OutputExists(output.to_path_buf()))
        }
        Err(e) if hard_link_unsupported(&e) => match write_private(output, sealed) {
            Ok(()) => Ok(()),
            Err(ArchiveError::Io { source, .. })
                if source.kind() == std::io::ErrorKind::AlreadyExists =>
            {
                Err(ArchiveError::OutputExists(output.to_path_buf()))
            }
            Err(other) => Err(other),
        },
        Err(e) => Err(io_err("cannot move the archive into place")(e)),
    }
}

async fn lock_import_shared(pool: &PgPool) -> Result<PgConnection, ArchiveError> {
    let mut conn = PgConnection::connect_with(&pool.connect_options())
        .await
        .map_err(pg_err("<connection>"))?;
    sqlx::query("SELECT pg_advisory_lock_shared($1)")
        .bind(ARCHIVE_IMPORT_LOCK)
        .execute(&mut conn)
        .await
        .map_err(pg_err("<lock>"))?;
    Ok(conn)
}

/// Releases the shared lock; closing the connection would release it anyway.
async fn unlock_import_shared(mut conn: PgConnection) {
    let _ = sqlx::query("SELECT pg_advisory_unlock_shared($1)")
        .bind(ARCHIVE_IMPORT_LOCK)
        .execute(&mut conn)
        .await;
    let _ = conn.close().await;
}

/// Writes a sealed archive of the instance to `output`, which must not exist.
pub async fn export_archive(
    source: ExportSource<'_>,
    output: &Path,
    passphrase: &str,
    env: &Env,
) -> Result<ExportReport, ArchiveError> {
    check_passphrase(passphrase)?;
    if output.exists() {
        return Err(ArchiveError::OutputExists(output.to_path_buf()));
    }
    // For SQLite exports, hold the shared database lock across key reads and the snapshot so a
    // concurrent import cannot swap the database and keys between reads. Filesystems that cannot
    // create or lock `<db>.lock` continue without it.
    let sqlite_lock = match source {
        ExportSource::Postgres(_) => None,
        ExportSource::Sqlite(path) => {
            if !path.exists() && !super::sqlite::db_lock_path(path).exists() {
                return Err(ArchiveError::SourceMissing(path.to_path_buf()));
            }
            let lock = super::sqlite::try_lock_db_shared(path)?;
            if !path.exists() {
                return Err(ArchiveError::SourceMissing(path.to_path_buf()));
            }
            lock
        }
    };
    // PostgreSQL: take the import interlock shared BEFORE reading the keys and hold it through
    // the snapshot, so the keys and the rows come from the same side of an import. It sits on a
    // dedicated connection (not a pool slot, which the snapshot also needs). See
    // [`ARCHIVE_IMPORT_LOCK`] for what it covers.
    let pg_lock = match source {
        ExportSource::Postgres(pool) => Some(lock_import_shared(pool).await?),
        ExportSource::Sqlite(_) => None,
    };
    let crypto_key = crypto_key_for_export(env)?;
    let enablebanking_key = enablebanking_key_for_export(env)?;
    let parent = parent_of(output);
    ensure_dir(parent)?;
    let scratch = Scratch::create(parent, ".picsou-archive")?;
    let snapshot = scratch.0.join(DB_ENTRY);
    let source_engine = match source {
        ExportSource::Postgres(pool) => {
            export_pg_to_sqlite_verified(pool, &snapshot)
                .await
                .map_err(|err| match err {
                    ExportError::SchemaMismatch(msg) => ArchiveError::SchemaMismatch(msg),
                    other => ArchiveError::Export(other),
                })?;
            SourceEngine::Postgres
        }
        ExportSource::Sqlite(path) => {
            snapshot_sqlite(path, &snapshot).await?;
            SourceEngine::Sqlite
        }
    };
    drop(sqlite_lock);
    if let Some(lock) = pg_lock {
        unlock_import_shared(lock).await;
    }
    let snapshot_bytes = std::fs::metadata(&snapshot)
        .map_err(io_err("cannot read the snapshot"))?
        .len();
    check_size("the database", snapshot_bytes, MAX_ENTRY_BYTES)?;
    let (sqlite_migration, table_counts) = {
        let conn = open_read_only(&snapshot)?;
        (latest_migration(&conn)?, table_counts(&conn)?)
    };
    if !migrations().iter().any(|m| m.version == sqlite_migration) {
        return Err(ArchiveError::NewerSchema(sqlite_migration));
    }
    let report = ExportReport {
        source_engine,
        tables: table_counts.len(),
        rows: table_counts.values().sum(),
        enablebanking_key: enablebanking_key.is_some(),
    };
    let mut database = Vec::with_capacity(usize::try_from(snapshot_bytes).unwrap_or(0));
    std::fs::File::open(&snapshot)
        .map_err(io_err("cannot read the snapshot"))?
        .take(MAX_ENTRY_BYTES + 1)
        .read_to_end(&mut database)
        .map_err(io_err("cannot read the snapshot"))?;
    check_size("the database", database.len() as u64, MAX_ENTRY_BYTES)?;
    let contents = Contents {
        manifest: Manifest {
            format_version: FORMAT_VERSION,
            app_version: env
                .raw("APP_VERSION")
                .filter(|v| !v.is_empty())
                .unwrap_or(env!("CARGO_PKG_VERSION"))
                .to_owned(),
            source_engine,
            sqlite_migration,
            table_counts,
            created_at: SystemClock.now().to_rfc3339(),
        },
        database,
        crypto_key,
        enablebanking_key,
    };
    let zip = pack(&contents)?;
    drop(contents);
    let sealed = seal(&zip, passphrase)?;
    drop(zip);
    let staged = scratch.0.join("archive");
    write_private(&staged, &sealed)?;
    publish_archive(&staged, output, &sealed)?;
    Ok(report)
}

/// A consistent copy of a live SQLite database (`VACUUM INTO`).
async fn snapshot_sqlite(source: &Path, snapshot: &Path) -> Result<(), ArchiveError> {
    if !source.exists() {
        return Err(ArchiveError::SourceMissing(source.to_path_buf()));
    }
    let target = snapshot
        .to_str()
        .ok_or_else(|| corrupt("the scratch path is not valid UTF-8"))?
        .to_owned();
    let db = SqliteDb::open(source)?;
    let copied = db.with_conn(|conn| {
        conn.execute("VACUUM INTO ?1", [&target])?;
        Ok(())
    });
    db.close().await;
    copied?;
    set_mode(snapshot, 0o600)
}

fn sidecars(db: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    ["", "-wal", "-shm", "-journal"].into_iter().map(|suffix| {
        let mut name = db.as_os_str().to_os_string();
        name.push(suffix);
        PathBuf::from(name)
    })
}

/// Moves a file, copying across devices with `0o600` permissions from creation and `sync_all`
/// before removing the source. A partial copy this call made is removed if copying or removing
/// the source fails; a destination that existed before is never touched.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    copy_then_remove(from, to)
}

/// Moves a file like [`move_file`], but never replaces `to`: a destination that exists (a symlink
/// included) fails with `AlreadyExists` and both files stay where they are. `rename` would
/// replace it silently, so the file is linked into place first (atomic, fails when `to` exists),
/// with a `create_new` copy where the filesystem has no hard links.
fn move_file_no_clobber(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(from, to) {
        Ok(()) => {
            if let Err(e) = std::fs::remove_file(from) {
                let _ = std::fs::remove_file(to);
                return Err(e);
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => copy_then_remove(from, to),
    }
}

fn copy_then_remove(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut src = std::fs::File::open(from)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut dst = options.open(to)?;
    let copied = std::io::copy(&mut src, &mut dst).and_then(|_| dst.sync_all());
    drop(dst);
    drop(src);
    if let Err(e) = copied {
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    if let Err(e) = std::fs::remove_file(from) {
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    Ok(())
}

/// The name of the backup directory: zero-padded like the desktop upgrade backups, so that they
/// sort and prune together; `attempt` 1 is the plain name.
fn backup_dir_name(secs: i64, attempt: u32) -> String {
    if attempt <= 1 {
        format!("{secs:012}-before-import")
    } else {
        format!("{secs:012}-before-import-{attempt}")
    }
}

/// What identifies the file an import placed, so the rollback can tell it from a file that
/// another import put at the same path afterwards (the advisory lock of a lost PostgreSQL session
/// no longer keeps that import out). The inode stays allocated while the file lives, even when it
/// is renamed into a backup directory; the size and modification time guard against a reused
/// inode number. Platforms without inodes compare size and modification time only.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileId {
    #[cfg(unix)]
    dev_ino: (u64, u64),
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl FileId {
    fn of(meta: &std::fs::Metadata) -> Self {
        Self {
            #[cfg(unix)]
            dev_ino: {
                use std::os::unix::fs::MetadataExt;
                (meta.dev(), meta.ino())
            },
            len: meta.len(),
            modified: meta.modified().ok(),
        }
    }

    /// The identity of the entry at `path`, without following a symlink.
    fn at(path: &Path) -> std::io::Result<Self> {
        path.symlink_metadata().map(|meta| Self::of(&meta))
    }
}

/// Files moved aside and files placed by an import, so a failed import can be undone. Only what is
/// recorded here is ever removed or moved back, and a placed file is removed only while it is still
/// the file this import wrote.
struct Placement {
    moved: Vec<(PathBuf, PathBuf)>,
    placed: Vec<(PathBuf, FileId)>,
    backup_dir: Option<PathBuf>,
    backup_root: PathBuf,
    now_secs: i64,
}

impl Placement {
    fn new(backup_root: PathBuf, now_secs: i64) -> Self {
        Self {
            moved: Vec::new(),
            placed: Vec::new(),
            backup_dir: None,
            backup_root,
            now_secs,
        }
    }

    fn backup_dir(&mut self) -> Result<PathBuf, ArchiveError> {
        if let Some(dir) = &self.backup_dir {
            return Ok(dir.clone());
        }
        ensure_dir(&self.backup_root)?;
        let mut attempt = 1;
        let mut dir = self
            .backup_root
            .join(backup_dir_name(self.now_secs, attempt));
        while dir.symlink_metadata().is_ok() {
            attempt += 1;
            dir = self
                .backup_root
                .join(backup_dir_name(self.now_secs, attempt));
        }
        create_private_dir(&dir, "cannot create the backup directory")?;
        self.backup_dir = Some(dir.clone());
        Ok(dir)
    }

    fn move_aside(&mut self, original: &Path) -> Result<(), ArchiveError> {
        let meta = match original.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(io_err("cannot inspect an existing file")(e)),
        };
        if meta.file_type().is_symlink() {
            return Err(ArchiveError::SymlinkDestination(original.to_path_buf()));
        }
        let dir = self.backup_dir()?;
        let name = original.file_name().unwrap_or_default();
        let mut backup = dir.join(name);
        let mut suffix = 1u32;
        while backup.symlink_metadata().is_ok() {
            suffix += 1;
            let mut renamed = name.to_os_string();
            renamed.push(format!(".{suffix}"));
            backup = dir.join(renamed);
        }
        move_file(original, &backup).map_err(io_err("cannot move a file to backups"))?;
        // Recorded before the chmod so a failed chmod still lets the rollback move it back.
        self.moved.push((original.to_path_buf(), backup.clone()));
        set_mode(&backup, 0o600)?;
        Ok(())
    }

    /// Writes a new file; recorded only once it is complete.
    fn place(&mut self, dest: &Path, bytes: &[u8]) -> Result<(), ArchiveError> {
        ensure_dir(parent_of(dest))?;
        write_private(dest, bytes)?;
        self.record_placed(dest)
    }

    /// Records `dest` with the identity of the file now at that path. A file whose identity cannot
    /// be read is removed again, since a rollback could not tell it from another file.
    fn record_placed(&mut self, dest: &Path) -> Result<(), ArchiveError> {
        match FileId::at(dest) {
            Ok(id) => {
                self.placed.push((dest.to_path_buf(), id));
                Ok(())
            }
            Err(e) => {
                let _ = std::fs::remove_file(dest);
                Err(io_err("cannot inspect a file this import placed")(e))
            }
        }
    }

    /// Renames a staged file into place.
    fn install(&mut self, staged: &Path, dest: &Path) -> Result<(), ArchiveError> {
        ensure_dir(parent_of(dest))?;
        std::fs::rename(staged, dest)
            .map_err(io_err("cannot move the imported database into place"))?;
        self.record_placed(dest)
    }

    /// Where the new and the old key files are, for a message that lets the user pick one.
    fn describe_keys(&self) -> String {
        let new: Vec<String> = self
            .placed
            .iter()
            .map(|(path, _)| path.display().to_string())
            .collect();
        let old: Vec<String> = self
            .moved
            .iter()
            .map(|(original, backup)| format!("{} (was {})", backup.display(), original.display()))
            .collect();
        format!(
            " (imported key in place: {}; previous key in backups: {})",
            if new.is_empty() {
                "none".into()
            } else {
                new.join(", ")
            },
            if old.is_empty() {
                "none".into()
            } else {
                old.join(", ")
            },
        )
    }

    /// Undoes everything recorded in `placed` and `moved`. A file is removed only while it is still
    /// the one this import placed; a file another import put there since stays, and so does the
    /// previous file in its backup. Returns human-readable descriptions (including exact retained
    /// backup paths) for any step that could not be undone.
    fn rollback(&mut self) -> Vec<String> {
        let mut failures = Vec::new();
        for (path, placed_id) in self.placed.drain(..).rev() {
            match FileId::at(&path) {
                Ok(current) if current == placed_id => {
                    if let Err(e) = std::fs::remove_file(&path)
                        && e.kind() != std::io::ErrorKind::NotFound
                    {
                        failures.push(format!("could not remove {}: {e}", path.display()));
                    }
                }
                Ok(_) => failures.push(format!(
                    "did not remove {}: it is no longer the file this import placed (another import replaced it), so it stays in place",
                    path.display()
                )),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => failures.push(format!("could not inspect {}: {e}", path.display())),
            }
        }
        for (original, backup) in self.moved.drain(..).rev() {
            match move_file_no_clobber(&backup, &original) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    failures.push(format!(
                        "did not restore {}: a file this import did not place is there, so the previous file stays in retained backup {}",
                        original.display(),
                        backup.display()
                    ));
                }
                Err(e) => failures.push(format!(
                    "could not restore {} from retained backup {}: {e}",
                    original.display(),
                    backup.display()
                )),
            }
        }
        if failures.is_empty()
            && let Some(dir) = self.backup_dir.take()
        {
            let _ = std::fs::remove_dir(dir);
        }
        failures
    }
}

/// Whether the SQLite file at `path` holds an `app_user` row. A file that cannot be read counts
/// as holding data: it is not ours to overwrite without `--replace`.
fn holds_data(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let Ok(conn) = open_read_only(path) else {
        return true;
    };
    let table = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'app_user')",
        [],
        |r| r.get::<_, bool>(0),
    );
    match table {
        Ok(false) => false,
        Ok(true) => conn
            .query_row("SELECT EXISTS (SELECT 1 FROM app_user)", [], |r| {
                r.get::<_, bool>(0)
            })
            .unwrap_or(true),
        Err(_) => true,
    }
}

/// Refuses to go on while a running Picsou has the database open. Renaming an open file succeeds
/// on Unix and the server would keep writing into the moved file, so the file is locked the way
/// only a lone process can: exclusive locking mode, then an exclusive transaction. A WAL database
/// held by another connection, even an idle one, makes this fail.
fn ensure_not_in_use(path: &Path) -> Result<(), ArchiveError> {
    if !path.exists() {
        return Ok(());
    }
    let refused = |e: rusqlite::Error| match e.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => {
            ArchiveError::InUse(path.to_path_buf())
        }
        _ => ArchiveError::Rusqlite(e),
    };
    super::sqlite::initialize_library();
    let conn =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(refused)?;
    conn.busy_timeout(INUSE_BUSY_TIMEOUT).map_err(refused)?;
    conn.pragma_update(None, "locking_mode", "EXCLUSIVE")
        .map_err(refused)?;
    conn.execute_batch("BEGIN EXCLUSIVE").map_err(refused)?;
    conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(refused)?;
    conn.execute_batch("COMMIT").map_err(refused)?;
    Ok(())
}

/// Compares the archived database with the manifest before it is migrated: the same tables, the
/// same row counts.
fn check_counts(path: &Path, manifest: &Manifest) -> Result<(), ArchiveError> {
    let failed = |e: rusqlite::Error| {
        ArchiveError::Verification(format!("the archived database cannot be read: {e}"))
    };
    let conn = open_read_only(path).map_err(failed)?;
    let actual = table_counts(&conn).map_err(failed)?;
    let tables: std::collections::BTreeSet<&String> =
        actual.keys().chain(manifest.table_counts.keys()).collect();
    for table in tables {
        match (manifest.table_counts.get(table), actual.get(table)) {
            (Some(expected), Some(found)) if expected == found => {}
            (Some(expected), Some(found)) => {
                return Err(ArchiveError::Verification(format!(
                    "row count mismatch on table [{table}]: archive had {expected}, database has {found}"
                )));
            }
            (Some(_), None) => {
                return Err(ArchiveError::Verification(format!(
                    "table [{table}] is in the manifest but not in the database"
                )));
            }
            (None, _) => {
                return Err(ArchiveError::Verification(format!(
                    "table [{table}] is in the database but not in the manifest"
                )));
            }
        }
    }
    Ok(())
}

/// Verifies the staged database before the target is touched: exact counts first, then the
/// database is opened like the server, brought to this binary's schema and checked.
async fn verify_staged(db_path: &Path, manifest: &Manifest) -> Result<u64, ArchiveError> {
    check_counts(db_path, manifest)?;
    let db = SqliteDb::open(db_path)?;
    let outcome = check_schema(&db);
    db.close().await;
    outcome?;
    Ok(manifest.table_counts.values().sum())
}

fn check_schema(db: &SqliteDb) -> Result<(), ArchiveError> {
    db.migrate()?;
    db.verify_schema()?;
    let integrity = db.check_integrity()?;
    if !integrity.integrity_ok {
        return Err(ArchiveError::Verification("integrity_check failed".into()));
    }
    if !integrity.foreign_key_violations.is_empty() {
        return Err(ArchiveError::Verification(format!(
            "foreign_key_check reports {} violation(s)",
            integrity.foreign_key_violations.len()
        )));
    }
    Ok(())
}

/// Reads a sealed archive: the size is checked and the magic read before the rest.
fn read_sealed(path: &Path) -> Result<Vec<u8>, ArchiveError> {
    let mut file = std::fs::File::open(path).map_err(io_err("cannot read the archive"))?;
    let len = file
        .metadata()
        .map_err(io_err("cannot read the archive"))?
        .len();
    check_size("the archive", len, MAX_ARCHIVE_BYTES)?;
    let mut magic = [0u8; MAGIC.len()];
    match file.read_exact(&mut magic) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(ArchiveError::NotAnArchive);
        }
        Err(e) => return Err(io_err("cannot read the archive")(e)),
    }
    if &magic != MAGIC {
        return Err(ArchiveError::NotAnArchive);
    }
    let mut bytes = Vec::with_capacity(usize::try_from(len.min(MAX_ARCHIVE_BYTES)).unwrap_or(0));
    bytes.extend_from_slice(&magic);
    let remaining_limit = MAX_ARCHIVE_BYTES - MAGIC.len() as u64;
    file.take(remaining_limit + 1)
        .read_to_end(&mut bytes)
        .map_err(io_err("cannot read the archive"))?;
    check_size("the archive", bytes.len() as u64, MAX_ARCHIVE_BYTES)?;
    Ok(bytes)
}

/// Refuses a key destination that is a symbolic link before replacement moves any file.
fn reject_symlink(path: &Path) -> Result<(), ArchiveError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(ArchiveError::SymlinkDestination(path.to_path_buf()))
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_err("cannot inspect a key destination")(e)),
    }
}

/// Where an archive is restored.
#[derive(Clone, Copy)]
pub enum ImportTarget<'a> {
    Sqlite(&'a Path),
    Postgres(&'a Datasource),
}

/// An archive that passed every check that needs no access to the target's database.
struct Prepared {
    contents: Contents,
    key_dest: PathBuf,
    enablebanking_dest: Option<PathBuf>,
}

impl Prepared {
    /// Reads, decrypts and parses the archive, then refuses a key the server would ignore and a
    /// key destination that is a symbolic link.
    fn open(archive: &Path, passphrase: &str, env: &Env) -> Result<Self, ArchiveError> {
        check_passphrase(passphrase)?;
        let zip = open_owned(read_sealed(archive)?, passphrase)?;
        Self::from_zip(&zip, env)
    }

    /// As [`Prepared::open`] on the bytes of a sealed archive, also returning the plain zip.
    fn open_keeping_zip(
        file: Vec<u8>,
        passphrase: &str,
        database_limit: u64,
        env: &Env,
    ) -> Result<(Zeroizing<Vec<u8>>, Self), ArchiveError> {
        check_passphrase(passphrase)?;
        let zip = open_owned(file, passphrase)?;
        let prepared = Self::from_contents(unpack_bounded(&zip, database_limit)?, env)?;
        Ok((zip, prepared))
    }

    fn from_zip(zip: &[u8], env: &Env) -> Result<Self, ArchiveError> {
        Self::from_contents(unpack(zip)?, env)
    }

    fn from_contents(contents: Contents, env: &Env) -> Result<Self, ArchiveError> {
        let key_dest = crypto_key_file(env).ok_or(ArchiveError::NoKeyDestination)?;
        let enablebanking_dest = match &contents.enablebanking_key {
            Some(_) => Some(
                enablebanking_key_path(env).ok_or(ArchiveError::NoEnableBankingKeyDestination)?,
            ),
            None => None,
        };
        if env
            .raw("CRYPTO_ENCRYPTION_KEY")
            .filter(|v| !v.is_empty())
            .is_some_and(|key| key.as_bytes() != trim_newline(&contents.crypto_key))
        {
            return Err(ArchiveError::KeyOverridden);
        }
        let prepared = Self {
            contents,
            key_dest,
            enablebanking_dest,
        };
        prepared.reject_symlinks()?;
        Ok(prepared)
    }

    fn reject_symlinks(&self) -> Result<(), ArchiveError> {
        reject_symlink(&self.key_dest)?;
        if let Some(dest) = &self.enablebanking_dest {
            reject_symlink(dest)?;
        }
        Ok(())
    }

    /// Moves the target's keys to backups/.
    fn move_keys_aside(&self, placement: &mut Placement) -> Result<(), ArchiveError> {
        placement.move_aside(&self.key_dest)?;
        if let Some(dest) = &self.enablebanking_dest {
            placement.move_aside(dest)?;
        }
        Ok(())
    }

    /// Writes the archived keys where the server reads them.
    fn place_keys(&self, placement: &mut Placement) -> Result<(), ArchiveError> {
        placement.place(&self.key_dest, trim_newline(&self.contents.crypto_key))?;
        if let (Some(dest), Some(key)) =
            (&self.enablebanking_dest, &self.contents.enablebanking_key)
        {
            placement.place(dest, key)?;
        }
        Ok(())
    }

    fn report(&self, rows: u64, placement: &Placement) -> ImportReport {
        ImportReport {
            tables: self.contents.manifest.table_counts.len(),
            rows,
            backup_dir: placement.backup_dir.clone(),
            enablebanking_key: self.enablebanking_dest.is_some(),
        }
    }
}

/// Settles the key files after a failed PostgreSQL load. An unknown commit result keeps both
/// keys where they are (the rows may be committed, and only the new key decrypts them); every
/// other error is a confirmed rollback and restores the old keys.
fn settle_failed_load(placement: &mut Placement, err: ArchiveError) -> ArchiveError {
    match err {
        ArchiveError::CommitUnknown { .. } => ArchiveError::CommitUnknown {
            keys: placement.describe_keys(),
        },
        other => roll_back(placement, other),
    }
}

/// Undoes `placement` after `err`, and keeps both errors when the undo itself fails.
fn roll_back(placement: &mut Placement, err: ArchiveError) -> ArchiveError {
    let failures = placement.rollback();
    if failures.is_empty() {
        err
    } else {
        ArchiveError::RollbackIncomplete {
            primary: Box::new(err),
            failures,
        }
    }
}

/// Restores an archive into the SQLite database file `db_path` (see [`import_archive_into`]).
pub async fn import_archive(
    archive: &Path,
    db_path: &Path,
    passphrase: &str,
    replace: bool,
    env: &Env,
) -> Result<ImportReport, ArchiveError> {
    import_archive_into(
        archive,
        ImportTarget::Sqlite(db_path),
        passphrase,
        replace,
        env,
    )
    .await
}

/// Restores an archive into a SQLite file or a PostgreSQL database.
///
/// Nothing of the target is touched before the passphrase, the format, the migration, the key,
/// the row counts and the schema of the archived database are accepted: it is written to a
/// staging directory and verified there. A target that holds users is refused unless `replace`.
/// The target's `jwt_secret` is left alone.
///
/// SQLite: once verified, an exclusive lock on `<db_path>.lock` (shared with [`SqliteDb::open`])
/// is held across the final target checks, placement, and any rollback, so the server cannot
/// open the database mid-import and another import cannot race with it. A target that a running
/// Picsou or an external SQLite connection has open is refused. The old database and keys move to
/// `<db dir>/backups/<unix-secs>-before-import/`, the staged database is renamed into place, and
/// the keys are written; if any step fails, what was placed is removed and what was moved comes
/// back.
///
/// PostgreSQL: the target is migrated with Flyway, then every table is reloaded in one
/// transaction. The keys are placed after the rows are loaded and checked, right before `COMMIT`
/// (the old ones go to `backups/` beside `PICSOU_SECRETS_DIR`), and put back when the transaction
/// is confirmed rolled back, which avoids a commit followed by a failed key write (data the key
/// cannot decrypt). Restoring the keys is attempted, not guaranteed: when it fails the error
/// names the retained backup paths. When `COMMIT` itself fails the outcome is unknown and both
/// keys are kept ([`ArchiveError::CommitUnknown`]). Imports on one database are serialized by a
/// PostgreSQL advisory lock ([`ARCHIVE_IMPORT_LOCK`]). The PostgreSQL data itself has no backup
/// copy.
pub async fn import_archive_into(
    archive: &Path,
    target: ImportTarget<'_>,
    passphrase: &str,
    replace: bool,
    env: &Env,
) -> Result<ImportReport, ArchiveError> {
    let prepared = Prepared::open(archive, passphrase, env)?;
    place(&prepared, target, replace).await
}

async fn place(
    prepared: &Prepared,
    target: ImportTarget<'_>,
    replace: bool,
) -> Result<ImportReport, ArchiveError> {
    match target {
        ImportTarget::Sqlite(db_path) => import_sqlite(prepared, db_path, replace).await,
        ImportTarget::Postgres(datasource) => import_postgres(prepared, datasource, replace).await,
    }
}

/// What a staged import will bring, known before anything is placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StagedSummary {
    pub tables: usize,
    pub rows: u64,
}

/// What became of the import staged by the previous run, as `/api/setup/status` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportOutcome {
    Done { tables: usize, rows: u64 },
    Failed { code: &'static str },
}

/// The folder (inside the data folder) holding an import waiting for the next start.
pub const STAGING_DIR: &str = "import-pending";
const STAGED_ARCHIVE: &str = "archive.zip";
/// An applied staging folder is renamed to this prefix plus a timestamp before it is deleted.
const RETIRED_PREFIX: &str = ".picsou-applied-";
/// Written inside a staging folder that was applied but can be neither moved nor deleted: the
/// next start sees it, applies nothing and tries to delete the folder again.
pub const APPLIED_MARKER: &str = ".applied";

/// Checks everything about an uploaded archive that needs no access to the target's database
/// (passphrase, format, migration, key, the archived database itself) and stages it for the next
/// start: the decrypted zip goes to `<data dir>/import-pending/archive.zip`, in a private folder
/// built beside it and renamed into place, so a crash never leaves a half-staged import. It
/// replaces an import staged earlier and never touches the live data. The passphrase is not kept.
///
/// Memory: the upload is decrypted in place, so what is held while it is checked is the plain zip
/// plus the database it contains, which is refused above `database_limit` bytes
/// ([`ArchiveError::TooLarge`]).
pub async fn stage_import(
    data_dir: &Path,
    file: Vec<u8>,
    passphrase: String,
    database_limit: u64,
    env: &Env,
) -> Result<StagedSummary, ArchiveError> {
    let blocking_env = env.clone();
    let (zip, prepared) = tokio::task::spawn_blocking(move || {
        Prepared::open_keeping_zip(file, &passphrase, database_limit, &blocking_env)
    })
    .await
    .map_err(|_| corrupt("the archive check was interrupted"))??;
    let summary = StagedSummary {
        tables: prepared.contents.manifest.table_counts.len(),
        rows: prepared.contents.manifest.table_counts.values().sum(),
    };
    place_in_staging(data_dir, &prepared, &zip).await?;
    Ok(summary)
}

/// Deletes the staging folder, for an import that must not be applied after all (the instance
/// stopped being fresh while the upload was checked). Best effort: a folder that stays is set
/// aside by the next start, which refuses it for the same reason.
pub fn discard_staging(data_dir: &Path) {
    let target = data_dir.join(STAGING_DIR);
    if let Err(error) = std::fs::remove_dir_all(&target)
        && target.exists()
    {
        tracing::error!(
            "the staged import was discarded but its folder cannot be removed ({error}): remove {} by hand",
            target.display()
        );
    }
}

async fn place_in_staging(
    data_dir: &Path,
    prepared: &Prepared,
    zip: &[u8],
) -> Result<(), ArchiveError> {
    ensure_dir(data_dir)?;
    {
        let check = Scratch::create(data_dir, ".picsou-check")?;
        let database = check.path().join(DB_ENTRY);
        write_private(&database, &prepared.contents.database)?;
        verify_staged(&database, &prepared.contents.manifest)
            .await
            .map_err(|err| match err {
                ArchiveError::Verification(message) => ArchiveError::Verification(message),
                _ => ArchiveError::Verification("the archived database cannot be opened".into()),
            })?;
    }
    let staging = Scratch::create(data_dir, ".picsou-staging")?;
    write_private(&staging.path().join(STAGED_ARCHIVE), zip)?;
    let target = data_dir.join(STAGING_DIR);
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(io_err("cannot replace the staged import"))?;
    }
    std::fs::rename(staging.path(), &target).map_err(io_err("cannot stage the import"))
}

/// Applies the import staged by the previous run, if any, to the target `config` names, before
/// the server opens its database. The setup was empty when it was staged; the target is checked
/// again, so an account created since then makes the import fail (`TARGET_NOT_EMPTY`) instead
/// of overwriting data. On SQLite the old, empty files go to `backups/`; on PostgreSQL the key
/// files do.
///
/// Done: the staging folder is retired (renamed out of `import-pending`, then removed) and the
/// key just placed is the one to use.
/// Failed: the rollback completed, so the previous data stays; the staging folder moves to
/// `backups/<unix-secs>-failed-import/` and the outcome carries a stable code.
/// An unreachable PostgreSQL, an unknown `COMMIT` result ([`ArchiveError::CommitUnknown`]) and a
/// rollback that could not finish ([`ArchiveError::RollbackIncomplete`]) are neither: the staging
/// and any key already placed are kept and the start fails with the error, which names the key
/// files. The next start tries again; after an unknown commit that already stored the rows it
/// reports `TARGET_NOT_EMPTY` and sets the staging aside, with the imported key in place.
pub async fn apply_pending(
    config: &crate::config::Config,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Option<ImportOutcome>, ArchiveError> {
    let Some(data_dir) = config.data_dir() else {
        return Ok(None);
    };
    let staging = data_dir.join(STAGING_DIR);
    if !staging.is_dir() {
        return Ok(None);
    }
    if staging.join(APPLIED_MARKER).exists() {
        tracing::warn!(
            "a staged import that was already applied is still in {}",
            staging.display()
        );
        retire_staging(&data_dir, &staging, now);
        return Ok(None);
    }
    let target = match &config.database {
        crate::config::DatabaseConfig::Sqlite(crate::config::SqliteTarget::File(path)) => {
            ImportTarget::Sqlite(path)
        }
        crate::config::DatabaseConfig::Postgres(datasource) => ImportTarget::Postgres(datasource),
        crate::config::DatabaseConfig::Sqlite(crate::config::SqliteTarget::InMemory) => {
            return Ok(None);
        }
    };
    let zip = match std::fs::read(staging.join(STAGED_ARCHIVE)) {
        Ok(zip) => Zeroizing::new(zip),
        Err(_) => {
            return Ok(Some(set_aside(
                &data_dir,
                &staging,
                now,
                corrupt("the staged import is unreadable").code(),
            )));
        }
    };
    let outcome = import_staged(&zip, target, config.archive_env.env()).await;
    drop(zip);
    settle_applied(&data_dir, &staging, now, outcome)
}

/// What the start does with the result of applying the staged import.
///
/// Done: the staging leaves the pending namespace first (a rename), then is deleted as far as it
/// can be, so a folder that cannot be deleted never makes the next start apply the import again
/// and report a false failure.
/// An unreachable PostgreSQL, an unknown `COMMIT` result and an incomplete rollback are errors:
/// the start stops, the staging and any key already placed stay where they are, and the error
/// names what to reconcile. Any other error is a confirmed rollback: the previous data is kept
/// and the staging is set aside.
fn settle_applied(
    data_dir: &Path,
    staging: &Path,
    now: chrono::DateTime<chrono::Utc>,
    outcome: Result<ImportReport, ArchiveError>,
) -> Result<Option<ImportOutcome>, ArchiveError> {
    match outcome {
        Ok(report) => {
            retire_staging(data_dir, staging, now);
            tracing::info!(
                "Applied the staged archive import: {} tables, {} rows",
                report.tables,
                report.rows
            );
            Ok(Some(ImportOutcome::Done {
                tables: report.tables,
                rows: report.rows,
            }))
        }
        Err(ArchiveError::Import { table, source }) if table == "<connection>" => {
            Err(ArchiveError::Import { table, source })
        }
        Err(
            error @ (ArchiveError::CommitUnknown { .. } | ArchiveError::RollbackIncomplete { .. }),
        ) => {
            tracing::error!(
                "The staged archive import left the database or the keys in an unknown state, the start is stopped: {error}"
            );
            Err(error)
        }
        Err(error) => {
            tracing::error!("The staged archive import failed, the previous data is kept: {error}");
            Ok(Some(set_aside(data_dir, staging, now, error.code())))
        }
    }
}

/// Takes an applied staging folder out of `import-pending` and deletes it. When the rename fails
/// the folder is deleted in place. When the folder stays in `import-pending` anyway, an
/// [`APPLIED_MARKER`] inside it makes the next start ignore it (the marker is written last, so
/// a partial delete cannot remove it); if even that fails the error says what to remove by hand.
fn retire_staging(data_dir: &Path, staging: &Path, now: chrono::DateTime<chrono::Utc>) {
    let mut retired = data_dir.join(format!("{RETIRED_PREFIX}{}", now.timestamp()));
    let mut attempt = 1;
    while retired.exists() {
        attempt += 1;
        retired = data_dir.join(format!("{RETIRED_PREFIX}{}-{attempt}", now.timestamp()));
    }
    let folder = match std::fs::rename(staging, &retired) {
        Ok(()) => retired,
        Err(_) => staging.to_path_buf(),
    };
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        let marked =
            folder == staging && std::fs::write(staging.join(APPLIED_MARKER), b"applied\n").is_ok();
        let note = if marked {
            ", the next start ignores it until then"
        } else {
            ""
        };
        tracing::error!(
            "the staged import was applied but its folder cannot be removed ({error}): remove {} by hand{note}",
            folder.display()
        );
    }
}

/// Moves a staging folder that cannot be applied to `backups/`, or deletes it when that fails:
/// it must never be applied twice.
fn set_aside(
    data_dir: &Path,
    staging: &Path,
    now: chrono::DateTime<chrono::Utc>,
    code: &'static str,
) -> ImportOutcome {
    let backups = data_dir.join("backups");
    let moved = ensure_dir(&backups).is_ok() && {
        let secs = now.timestamp();
        let mut dest = backups.join(format!("{secs}-failed-import"));
        let mut attempt = 1;
        while dest.exists() {
            attempt += 1;
            dest = backups.join(format!("{secs}-failed-import-{attempt}"));
        }
        std::fs::rename(staging, &dest).is_ok()
    };
    if !moved {
        let _ = std::fs::remove_dir_all(staging);
    }
    ImportOutcome::Failed { code }
}

/// Opens a plain zip staged by [`stage_import`] and places it into a target without users.
async fn import_staged(
    zip: &[u8],
    target: ImportTarget<'_>,
    env: &Env,
) -> Result<ImportReport, ArchiveError> {
    let prepared = Prepared::from_zip(zip, env)?;
    place(&prepared, target, false).await
}

async fn import_sqlite(
    prepared: &Prepared,
    db_path: &Path,
    replace: bool,
) -> Result<ImportReport, ArchiveError> {
    if !replace && holds_data(db_path) {
        return Err(ArchiveError::TargetNotEmpty(db_path.to_path_buf()));
    }

    let parent = parent_of(db_path);
    ensure_dir(parent)?;
    let staging = Scratch::create(parent, ".picsou-import")?;
    let staged_db = staging.0.join(DB_ENTRY);
    write_private(&staged_db, &prepared.contents.database)?;
    let rows = verify_staged(&staged_db, &prepared.contents.manifest).await?;

    // Hold the exclusive interlock from before target checks through placement and rollback so
    // startup (`SqliteDb::open`) and concurrent imports stay out until the target is consistent.
    let _db_lock = match super::sqlite::try_lock_db_exclusive(db_path) {
        Ok(lock) => lock,
        Err(SqliteError::Locked(_)) => return Err(ArchiveError::InUse(db_path.to_path_buf())),
        Err(e) => return Err(ArchiveError::Sqlite(e)),
    };
    if !replace && holds_data(db_path) {
        return Err(ArchiveError::TargetNotEmpty(db_path.to_path_buf()));
    }
    prepared.reject_symlinks()?;
    ensure_not_in_use(db_path)?;

    let mut placement = Placement::new(parent.join("backups"), SystemClock.now().timestamp());
    let outcome = (|| -> Result<(), ArchiveError> {
        for path in sidecars(db_path) {
            placement.move_aside(&path)?;
        }
        prepared.move_keys_aside(&mut placement)?;
        for (from, to) in sidecars(&staged_db).zip(sidecars(db_path)) {
            if from.exists() {
                placement.install(&from, &to)?;
            }
        }
        prepared.place_keys(&mut placement)
    })();
    match outcome {
        Ok(()) => Ok(prepared.report(rows, &placement)),
        Err(err) => Err(roll_back(&mut placement, err)),
    }
}

pub(super) fn pg_err(table: &str) -> impl FnOnce(sqlx::Error) -> ArchiveError {
    let table = table.to_owned();
    move |source| ArchiveError::Import { table, source }
}

async fn import_postgres(
    prepared: &Prepared,
    datasource: &Datasource,
    replace: bool,
) -> Result<ImportReport, ArchiveError> {
    // The key lives in `PICSOU_SECRETS_DIR`: staging and backups go beside that directory.
    let secrets = parent_of(&prepared.key_dest);
    let home = parent_of(secrets).to_path_buf();
    ensure_dir(&home)?;
    let staging = Scratch::create(&home, ".picsou-import")?;
    let staged = staging.0.join(DB_ENTRY);
    write_private(&staged, &prepared.contents.database)?;
    verify_staged(&staged, &prepared.contents.manifest).await?;

    let mut conn = PgConnection::connect_with(&connect_options(datasource))
        .await
        .map_err(pg_err("<connection>"))?;
    let outcome = load_postgres(prepared, &mut conn, &staged, &home, replace).await;
    let _ = conn.close().await;
    outcome
}

/// Serializes PostgreSQL imports, and keeps exports from reading the key mid-import. Imports take
/// it exclusively before the empty-target check and hold it until the load and the key
/// placement or rollback are done; exports take it shared before reading the keys and hold it
/// through the snapshot. It is a session lock, so a closed connection releases it.
///
/// The key files live on one host and the lock lives in one database: this covers the supported
/// setup (one host, one database). Two hosts sharing one database but not their secrets
/// directory are not protected.
pub const ARCHIVE_IMPORT_LOCK: i64 = 0x5049_4353_4152_4348; // "PICSARCH"

async fn load_postgres(
    prepared: &Prepared,
    conn: &mut PgConnection,
    staged: &Path,
    home: &Path,
    replace: bool,
) -> Result<ImportReport, ArchiveError> {
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(ARCHIVE_IMPORT_LOCK)
        .execute(&mut *conn)
        .await
        .map_err(pg_err("<lock>"))?;
    let outcome = load_postgres_locked(prepared, conn, staged, home, replace).await;
    // A failed unlock is harmless: the caller closes the connection, which drops the lock.
    let _ = sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(ARCHIVE_IMPORT_LOCK)
        .execute(&mut *conn)
        .await;
    outcome
}

async fn load_postgres_locked(
    prepared: &Prepared,
    conn: &mut PgConnection,
    staged: &Path,
    home: &Path,
    replace: bool,
) -> Result<ImportReport, ArchiveError> {
    if !replace && archive_pg::holds_data(conn).await? {
        return Err(ArchiveError::DatabaseNotEmpty);
    }
    flyway::migrate(conn).await?;
    schema::check(conn).await?;
    prepared.reject_symlinks()?;

    let mut placement = Placement::new(home.join("backups"), SystemClock.now().timestamp());
    // The keys change only once the rows are loaded and checked, right before `COMMIT`: a load or
    // constraint failure (or a kill during the long load) never touches them.
    let outcome = archive_pg::load(conn, staged, || {
        prepared.move_keys_aside(&mut placement)?;
        prepared.place_keys(&mut placement)
    })
    .await;
    match outcome {
        Ok(rows) => Ok(prepared.report(rows, &placement)),
        Err(err) => Err(settle_failed_load(&mut placement, err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSPHRASE: &str = "correct horse battery";
    /// base64 of 32 bytes.
    const KEY: &[u8] = b"MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

    fn manifest(version: u32, migration: &str) -> Manifest {
        Manifest {
            format_version: version,
            app_version: "test".into(),
            source_engine: SourceEngine::Sqlite,
            sqlite_migration: migration.into(),
            table_counts: BTreeMap::from([("app_user".to_owned(), 2)]),
            created_at: "2026-01-01T00:00:00+00:00".into(),
        }
    }

    fn contents(manifest: Manifest) -> Contents {
        Contents {
            manifest,
            database: b"SQLite format 3\0 pretend".to_vec(),
            crypto_key: Zeroizing::new(KEY.to_vec()),
            enablebanking_key: Some(Zeroizing::new(b"-----BEGIN PRIVATE KEY-----".to_vec())),
        }
    }

    fn latest() -> String {
        migrations().last().expect("a migration").version.to_owned()
    }

    fn manifest_json() -> Vec<u8> {
        serde_json::to_vec(&manifest(FORMAT_VERSION, &latest())).expect("json")
    }

    /// A zip with exactly these entries, whatever they are called.
    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .expect("entry");
            zip.write_all(bytes).expect("write");
        }
        zip.finish().expect("finish").into_inner()
    }

    fn valid_entries<'a>(manifest: &'a [u8], key: &'a [u8]) -> Vec<(&'a str, &'a [u8])> {
        vec![
            (MANIFEST_ENTRY, manifest),
            (DB_ENTRY, b"SQLite format 3\0 pretend"),
            (CRYPTO_KEY_ENTRY, key),
        ]
    }

    #[test]
    fn seal_then_open_returns_the_plaintext() {
        let sealed = seal(b"zip bytes", PASSPHRASE).expect("seal");
        assert_eq!(&sealed[..8], MAGIC);
        assert_eq!(*open(&sealed, PASSPHRASE).expect("open"), b"zip bytes");
    }

    #[test]
    fn open_owned_returns_what_open_returns_and_refuses_the_same_files() {
        let sealed = seal(b"zip bytes", PASSPHRASE).expect("seal");
        assert_eq!(
            *open_owned(sealed.clone(), PASSPHRASE).expect("open"),
            *open(&sealed, PASSPHRASE).expect("open")
        );
        assert!(matches!(
            open_owned(sealed.clone(), "another passphrase"),
            Err(ArchiveError::Decrypt)
        ));
        let mut tampered = sealed.clone();
        *tampered.last_mut().expect("a byte") ^= 1;
        assert!(matches!(
            open_owned(tampered, PASSPHRASE),
            Err(ArchiveError::Decrypt)
        ));
        assert!(matches!(
            open_owned(b"not an archive".to_vec(), PASSPHRASE),
            Err(ArchiveError::NotAnArchive)
        ));
    }

    #[test]
    fn a_database_over_the_given_limit_is_refused_before_it_is_read() {
        let manifest = manifest_json();
        let database = vec![0u8; 100_000];
        let entries = vec![
            (MANIFEST_ENTRY, manifest.as_slice()),
            (DB_ENTRY, database.as_slice()),
            (CRYPTO_KEY_ENTRY, KEY),
        ];
        let zip = zip_of(&entries);
        assert!(zip.len() < 10_000, "zeros compress");
        let err = unpack_bounded(&zip, 50_000).expect_err("over the limit");
        assert!(matches!(err, ArchiveError::TooLarge { .. }), "{err}");
        assert_eq!(err.code(), "ARCHIVE_TOO_LARGE");
        assert!(unpack_bounded(&zip, 100_000).is_ok());
    }

    fn staged(dir: &Path) -> PathBuf {
        let staging = dir.join(STAGING_DIR);
        std::fs::create_dir_all(&staging).expect("staging");
        std::fs::write(staging.join(STAGED_ARCHIVE), b"zip").expect("zip");
        staging
    }

    fn the_time() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_790_000_000, 0).expect("a time")
    }

    #[test]
    fn an_unknown_commit_or_an_incomplete_rollback_stops_the_start_and_keeps_the_staging() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-settle").expect("dir");
        let staging = staged(&dir.0);
        let unknown = ArchiveError::CommitUnknown {
            keys: " (keys)".into(),
        };
        let incomplete = ArchiveError::RollbackIncomplete {
            primary: Box::new(corrupt("x")),
            failures: vec!["a key".into()],
        };
        for (what, error) in [
            ("unknown commit", unknown),
            ("incomplete rollback", incomplete),
        ] {
            let outcome = settle_applied(&dir.0, &staging, the_time(), Err(error));
            assert!(outcome.is_err(), "{what}: the start must stop");
            assert!(
                staging.join(STAGED_ARCHIVE).is_file(),
                "{what}: staging kept"
            );
            assert!(!dir.0.join("backups").exists(), "{what}: nothing set aside");
        }
    }

    #[test]
    fn a_confirmed_rollback_sets_the_staging_aside_and_the_start_goes_on() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-aside").expect("dir");
        let staging = staged(&dir.0);
        let outcome = settle_applied(&dir.0, &staging, the_time(), Err(corrupt("x")));
        assert!(matches!(
            outcome,
            Ok(Some(ImportOutcome::Failed {
                code: "CORRUPT_ARCHIVE"
            }))
        ));
        assert!(!staging.exists());
        assert!(dir.0.join("backups/1790000000-failed-import").is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn an_applied_staging_that_cannot_be_deleted_is_not_applied_again() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-retire").expect("dir");
        let staging = staged(&dir.0);
        let stuck = staging.join("stuck");
        std::fs::create_dir(&stuck).expect("stuck");
        std::fs::write(stuck.join("file"), b"x").expect("file");
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o500)).expect("chmod");

        let report = ImportReport {
            tables: 1,
            rows: 2,
            backup_dir: None,
            enablebanking_key: false,
        };
        let outcome = settle_applied(&dir.0, &staging, the_time(), Ok(report));
        let left = dir
            .0
            .join(format!("{RETIRED_PREFIX}1790000000"))
            .join("stuck");
        // Undo the lock first so the scratch folder can be removed whatever the assertions say.
        let _ = std::fs::set_permissions(&left, std::fs::Permissions::from_mode(0o700));
        assert!(matches!(
            outcome,
            Ok(Some(ImportOutcome::Done { tables: 1, rows: 2 }))
        ));
        assert!(
            !staging.exists(),
            "the next start must not find a pending import"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_applied_staging_that_can_be_neither_moved_nor_deleted_is_marked_as_applied() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-marker").expect("dir");
        let staging = staged(&dir.0);
        // A data folder that cannot be written: the folder cannot be renamed, and its entries
        // can be deleted but the folder itself cannot.
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o500)).expect("chmod");

        let report = ImportReport {
            tables: 1,
            rows: 2,
            backup_dir: None,
            enablebanking_key: false,
        };
        let outcome = settle_applied(&dir.0, &staging, the_time(), Ok(report));
        let marked = staging.join(APPLIED_MARKER).is_file();
        std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o700)).expect("undo");
        assert!(matches!(
            outcome,
            Ok(Some(ImportOutcome::Done { tables: 1, rows: 2 }))
        ));
        assert!(marked, "the next start must be told to ignore the folder");
    }

    #[test]
    fn a_wrong_passphrase_is_rejected() {
        let sealed = seal(b"zip bytes", PASSPHRASE).expect("seal");
        assert!(matches!(
            open(&sealed, "another passphrase"),
            Err(ArchiveError::Decrypt)
        ));
    }

    #[test]
    fn a_tampered_byte_is_rejected_anywhere_after_the_magic() {
        let sealed = seal(b"zip bytes", PASSPHRASE).expect("seal");
        for index in [
            8,
            8 + SALT_BYTES,
            8 + SALT_BYTES + NONCE_BYTES,
            sealed.len() - 1,
        ] {
            let mut tampered = sealed.clone();
            tampered[index] ^= 1;
            assert!(
                matches!(open(&tampered, PASSPHRASE), Err(ArchiveError::Decrypt)),
                "byte {index}"
            );
        }
        let mut other = sealed;
        other[0] ^= 1;
        assert!(matches!(
            open(&other, PASSPHRASE),
            Err(ArchiveError::NotAnArchive)
        ));
    }

    #[test]
    fn the_passphrase_must_be_set_and_long_enough() {
        let with = |value: Option<&str>| {
            passphrase(&Env::from_map(value.map(|v| (PASSPHRASE_VARIABLE, v))))
        };
        assert!(matches!(with(None), Err(ArchiveError::PassphraseMissing)));
        assert!(matches!(
            with(Some("")),
            Err(ArchiveError::PassphraseMissing)
        ));
        assert!(matches!(
            with(Some("eleven char")),
            Err(ArchiveError::PassphraseTooShort)
        ));
        assert_eq!(
            *with(Some("twelve chars")).expect("accepted"),
            "twelve chars"
        );
    }

    #[test]
    fn the_zeroizing_cursor_writes_what_a_cursor_writes() {
        use std::io::SeekFrom;
        let mut plain = Cursor::new(Vec::new());
        let mut wiped = ZeroizingCursor::default();
        for sink in [&mut plain as &mut dyn WriteSeek, &mut wiped] {
            sink.write_all(&[7; 1000]).expect("write");
            sink.seek(SeekFrom::Start(10)).expect("seek");
            sink.write_all(b"header").expect("write");
            sink.seek(SeekFrom::End(0)).expect("seek");
            sink.write_all(&[9; 5000]).expect("write");
            sink.seek(SeekFrom::Current(-4)).expect("seek");
            sink.write_all(b"tail+").expect("write");
        }
        assert_eq!(wiped.buf.as_slice(), plain.get_ref().as_slice());
        assert_eq!(wiped.buf.len(), 6001);
    }

    trait WriteSeek: Write + std::io::Seek {}
    impl<T: Write + std::io::Seek> WriteSeek for T {}

    #[test]
    fn pack_then_unpack_keeps_every_entry() {
        let original = contents(manifest(FORMAT_VERSION, &latest()));
        let opened = unpack(&pack(&original).expect("pack")).expect("unpack");
        assert_eq!(opened.manifest, original.manifest);
        assert_eq!(opened.database, original.database);
        assert_eq!(opened.crypto_key, original.crypto_key);
        assert_eq!(opened.enablebanking_key, original.enablebanking_key);
    }

    #[test]
    fn a_newer_format_is_rejected() {
        let zip = pack(&contents(manifest(FORMAT_VERSION + 1, &latest()))).expect("pack");
        assert!(matches!(
            unpack(&zip),
            Err(ArchiveError::NewerFormat(v)) if v == FORMAT_VERSION + 1
        ));
    }

    #[test]
    fn a_migration_this_binary_does_not_know_is_rejected() {
        let zip = pack(&contents(manifest(FORMAT_VERSION, "999999"))).expect("pack");
        assert!(matches!(unpack(&zip), Err(ArchiveError::NewerSchema(v)) if v == "999999"));
    }

    #[test]
    fn an_archive_without_a_database_is_corrupt() {
        let bytes = zip_of(&[(MANIFEST_ENTRY, &manifest_json())]);
        assert!(matches!(unpack(&bytes), Err(ArchiveError::Corrupt(_))));
    }

    #[test]
    fn an_unexpected_entry_is_rejected() {
        let manifest = manifest_json();
        let mut entries = valid_entries(&manifest, KEY);
        entries.push(("secrets/jwt_secret", b"not part of an archive"));
        let err = unpack(&zip_of(&entries)).expect_err("unexpected entry");
        assert!(
            matches!(&err, ArchiveError::Corrupt(reason) if reason.contains("unexpected entry")),
            "{err}"
        );
    }

    #[test]
    fn a_duplicate_entry_name_is_rejected() {
        let manifest = manifest_json();
        let mut entries = valid_entries(&manifest, KEY);
        // Same length as the real name, patched back below: the writer refuses a repeated name.
        entries.push(("picsou.dc", b"a second database"));
        let mut bytes = zip_of(&entries);
        let from = b"picsou.dc";
        let to = b"picsou.db";
        let mut patched = 0;
        let mut at = 0;
        while let Some(found) = bytes[at..].windows(from.len()).position(|w| w == from) {
            bytes[at + found..at + found + from.len()].copy_from_slice(to);
            at += found + from.len();
            patched += 1;
        }
        assert_eq!(patched, 2, "local header and central directory");
        let err = unpack(&bytes).expect_err("duplicate entry");
        assert!(
            matches!(&err, ArchiveError::Corrupt(reason) if reason.contains("duplicate")),
            "{err}"
        );
    }

    #[test]
    fn a_key_entry_over_the_small_cap_is_rejected() {
        let manifest = manifest_json();
        let oversized = vec![b'a'; usize::try_from(MAX_KEY_BYTES).expect("fits") + 1];
        let err = unpack(&zip_of(&valid_entries(&manifest, &oversized))).expect_err("too large");
        assert!(
            matches!(&err, ArchiveError::Corrupt(reason) if reason.contains("too large")),
            "{err}"
        );
        let mut entries = valid_entries(&manifest, KEY);
        entries.push((ENABLEBANKING_ENTRY, &oversized));
        let err = unpack(&zip_of(&entries)).expect_err("too large");
        assert!(
            matches!(&err, ArchiveError::Corrupt(reason) if reason.contains("too large")),
            "{err}"
        );
    }

    #[test]
    fn pack_refuses_what_unpack_would_refuse() {
        let oversized = vec![b'a'; usize::try_from(MAX_KEY_BYTES).expect("fits") + 1];
        let mut too_big = contents(manifest(FORMAT_VERSION, &latest()));
        too_big.enablebanking_key = Some(Zeroizing::new(oversized));
        let err = pack(&too_big).expect_err("too large");
        assert!(
            matches!(&err, ArchiveError::Corrupt(reason) if reason.contains("too large")),
            "{err}"
        );

        let mut bad_key = contents(manifest(FORMAT_VERSION, &latest()));
        bad_key.crypto_key = Zeroizing::new(b"not base64 !".to_vec());
        let err = pack(&bad_key).expect_err("invalid key");
        assert!(
            matches!(&err, ArchiveError::Corrupt(reason) if reason == "secrets/crypto_key is not a valid encryption key"),
            "{err}"
        );
    }

    #[test]
    fn the_archived_encryption_key_must_parse() {
        for key in [&b"not base64 !"[..], b"", b"\n", b"c2hvcnQ="] {
            assert!(
                matches!(check_crypto_key(key), Err(ArchiveError::Corrupt(_))),
                "{key:?}"
            );
        }
        let manifest = manifest_json();
        let err = unpack(&zip_of(&valid_entries(&manifest, b"not base64 !"))).expect_err("key");
        assert!(
            matches!(&err, ArchiveError::Corrupt(reason) if reason == "secrets/crypto_key is not a valid encryption key"),
            "{err}"
        );
        check_crypto_key(KEY).expect("a valid key");
        let with_newline = [KEY, b"\n"].concat();
        check_crypto_key(&with_newline).expect("trailing newline is ignored");
        unpack(&zip_of(&valid_entries(&manifest, &with_newline))).expect("unpack");
    }

    #[test]
    fn debug_output_never_shows_key_material() {
        let shown = format!("{:?}", contents(manifest(FORMAT_VERSION, &latest())));
        assert!(shown.contains("app_user"), "{shown}");
        assert!(shown.contains("crypto_key_bytes: 44"), "{shown}");
        // A derived `Debug` prints the bytes of each field as a list.
        for field in ["database:", "crypto_key:", "enablebanking_key:"] {
            assert!(!shown.contains(field), "{field} {shown}");
        }
        assert!(!shown.contains("[77, 68"), "{shown}");
    }

    #[test]
    fn the_backup_directory_name_is_zero_padded_like_the_desktop_upgrade() {
        assert_eq!(
            backup_dir_name(1_790_000_000, 1),
            "001790000000-before-import"
        );
        assert_eq!(backup_dir_name(42, 1), "000000000042-before-import");
        assert_eq!(backup_dir_name(42, 2), "000000000042-before-import-2");
        assert_eq!(backup_dir_name(42, 3), "000000000042-before-import-3");
    }

    #[test]
    fn a_size_over_the_limit_is_refused() {
        assert!(check_size("the database", MAX_ENTRY_BYTES, MAX_ENTRY_BYTES).is_ok());
        let err = check_size("the database", MAX_ENTRY_BYTES + 1, MAX_ENTRY_BYTES)
            .expect_err("over the limit");
        assert!(matches!(err, ArchiveError::TooLarge { .. }), "{err}");
        assert_eq!(err.to_string(), "the database is larger than 1024 MiB");

        let key_err = check_size("the Enable Banking key", MAX_KEY_BYTES + 1, MAX_KEY_BYTES)
            .expect_err("over key limit");
        assert_eq!(
            key_err.to_string(),
            "the Enable Banking key is larger than 64 KiB"
        );
    }

    #[test]
    fn a_big_file_or_a_foreign_file_is_refused_before_it_is_read() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-unit").expect("dir");
        let foreign = dir.0.join("foreign");
        std::fs::write(&foreign, b"%PDF-1.7 not an archive").expect("write");
        assert!(matches!(
            read_sealed(&foreign),
            Err(ArchiveError::NotAnArchive)
        ));
        let short = dir.0.join("short");
        std::fs::write(&short, b"PIC").expect("write");
        assert!(matches!(
            read_sealed(&short),
            Err(ArchiveError::NotAnArchive)
        ));
        let sealed = dir.0.join("sealed");
        std::fs::write(&sealed, seal(b"zip bytes", PASSPHRASE).expect("seal")).expect("write");
        let bytes = read_sealed(&sealed).expect("a sealed archive");
        assert_eq!(*open(&bytes, PASSPHRASE).expect("open"), b"zip bytes");
    }

    #[test]
    fn write_private_never_replaces_a_file() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-wp").expect("dir");
        let target = dir.0.join("key");
        std::fs::write(&target, b"precious").expect("write");
        assert!(write_private(&target, b"other").is_err());
        assert_eq!(std::fs::read(&target).expect("read"), b"precious");
    }

    #[test]
    fn oversized_key_files_are_rejected_without_reading_past_the_cap() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-keycap").expect("dir");
        let secrets_dir = dir.0.join("secrets");
        std::fs::create_dir_all(&secrets_dir).expect("secrets");
        let big = vec![b'A'; usize::try_from(MAX_KEY_BYTES).expect("fits") + 1];
        std::fs::write(secrets_dir.join("crypto_key"), &big).expect("write crypto_key");
        let eb_path = dir.0.join("enablebanking.pem");
        std::fs::write(&eb_path, &big).expect("write pem");

        let env = Env::from_map([
            ("PICSOU_SECRETS_DIR", secrets_dir.display().to_string()),
            (
                "ENABLEBANKING_PRIVATE_KEY_PATH",
                eb_path.display().to_string(),
            ),
        ]);
        let crypto_err = crypto_key_for_export(&env).expect_err("oversized crypto_key");
        assert!(
            matches!(crypto_err, ArchiveError::TooLarge { limit, .. } if limit == MAX_KEY_BYTES),
            "{crypto_err}"
        );
        let eb_err = enablebanking_key_for_export(&env).expect_err("oversized enablebanking key");
        assert!(
            matches!(eb_err, ArchiveError::TooLarge { limit, .. } if limit == MAX_KEY_BYTES),
            "{eb_err}"
        );
    }

    #[test]
    fn enablebanking_key_path_matches_runtime_dev_and_default_rules() {
        let default_env = Env::default();
        assert_eq!(
            enablebanking_key_path(&default_env),
            Some(PathBuf::from("/data/keys/enablebanking-private.pem"))
        );
        let dev_env = Env::from_map([("SPRING_PROFILES_ACTIVE", "foo, dev")]);
        assert_eq!(
            enablebanking_key_path(&dev_env),
            Some(PathBuf::from(".local/keys/enablebanking-private.pem"))
        );
        let override_env = Env::from_map([
            ("SPRING_PROFILES_ACTIVE", "dev"),
            ("ENABLEBANKING_PRIVATE_KEY_PATH", "/custom/key.pem"),
        ]);
        assert_eq!(
            enablebanking_key_path(&override_env),
            Some(PathBuf::from("/custom/key.pem"))
        );

        // An explicitly empty path disables the file lookup rather than selecting the default PEM.
        let empty_env = Env::from_map([("ENABLEBANKING_PRIVATE_KEY_PATH", "")]);
        assert_eq!(enablebanking_key_path(&empty_env), None);
        let empty_dev_env = Env::from_map([
            ("SPRING_PROFILES_ACTIVE", "dev"),
            ("ENABLEBANKING_PRIVATE_KEY_PATH", ""),
        ]);
        assert_eq!(enablebanking_key_path(&empty_dev_env), None);
        assert_eq!(
            enablebanking_key_for_export(&empty_dev_env).expect("no inline key"),
            None
        );

        let empty_with_inline = Env::from_map([
            ("SPRING_PROFILES_ACTIVE", "dev"),
            ("ENABLEBANKING_PRIVATE_KEY_PATH", ""),
            (
                "ENABLEBANKING_PRIVATE_KEY",
                "-----BEGIN PRIVATE KEY-----\\nINLINE\\n-----END PRIVATE KEY-----",
            ),
        ]);
        assert_eq!(
            enablebanking_key_for_export(&empty_with_inline)
                .expect("inline key")
                .as_deref()
                .map(Vec::as_slice),
            Some(&b"-----BEGIN PRIVATE KEY-----\nINLINE\n-----END PRIVATE KEY-----"[..])
        );
    }

    #[cfg(unix)]
    #[test]
    fn move_aside_refuses_a_symlink_without_creating_a_backup() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-sym").expect("dir");
        let real_key = dir.0.join("real.pem");
        std::fs::write(&real_key, b"-----BEGIN PRIVATE KEY-----").expect("write real");
        let link = dir.0.join("enablebanking-private.pem");
        std::os::unix::fs::symlink("real.pem", &link).expect("symlink");

        let mut placement = Placement::new(dir.0.join("backups"), 1_790_000_000);
        let err = placement.move_aside(&link).expect_err("symlink refused");
        assert!(
            matches!(err, ArchiveError::SymlinkDestination(ref p) if p == &link),
            "{err}"
        );
        assert!(placement.backup_dir.is_none());
        assert!(!dir.0.join("backups").exists());
        assert!(
            link.symlink_metadata()
                .expect("link still there")
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            std::fs::read(&real_key).expect("real key untouched"),
            b"-----BEGIN PRIVATE KEY-----"
        );

        // A dangling symlink is also rejected cleanly.
        let dangling = dir.0.join("dangling.pem");
        std::os::unix::fs::symlink("missing.pem", &dangling).expect("dangling symlink");
        let err = reject_symlink(&dangling).expect_err("dangling symlink refused");
        assert!(
            matches!(err, ArchiveError::SymlinkDestination(ref p) if p == &dangling),
            "{err}"
        );
    }

    #[tokio::test]
    async fn sqlite_export_acquires_shared_lock_before_reading_keys() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-exp-lock").expect("dir");
        let db_path = dir.0.join("picsou.db");
        let db = SqliteDb::open(&db_path).expect("open");
        db.migrate().expect("migrate");
        db.close().await;
        drop(db);

        let exclusive =
            super::super::sqlite::try_lock_db_exclusive(&db_path).expect("exclusive lock");
        // Omit CRYPTO_ENCRYPTION_KEY and PICSOU_SECRETS_DIR on purpose: if export read keys before
        // taking the shared lock, it would fail with NoCryptoKey instead of Sqlite(Locked).
        let env = Env::from_map([(PASSPHRASE_VARIABLE, PASSPHRASE)]);
        let out = dir.0.join("out.picsou-archive");
        let err = export_archive(ExportSource::Sqlite(&db_path), &out, PASSPHRASE, &env)
            .await
            .expect_err("exclusive import lock must block export before key reads");
        assert!(
            matches!(err, ArchiveError::Sqlite(SqliteError::Locked(_))),
            "{err}"
        );
        assert!(!out.exists());
        drop(exclusive);

        // When the lock file cannot be opened for a non-WouldBlock reason (here: a directory at
        // `<db>.lock`), export continues without the lock instead of failing.
        let lock_path = super::super::sqlite::db_lock_path(&db_path);
        std::fs::remove_file(&lock_path).expect("remove lock file");
        std::fs::create_dir(&lock_path).expect("dir at lock path");
        let secrets_dir = dir.0.join("secrets");
        std::fs::create_dir_all(&secrets_dir).expect("secrets");
        std::fs::write(secrets_dir.join("crypto_key"), KEY).expect("crypto_key");
        let env_with_key = Env::from_map([
            (PASSPHRASE_VARIABLE, PASSPHRASE.to_owned()),
            ("PICSOU_SECRETS_DIR", secrets_dir.display().to_string()),
            ("ENABLEBANKING_PRIVATE_KEY_PATH", String::new()),
        ]);
        let report = export_archive(
            ExportSource::Sqlite(&db_path),
            &out,
            PASSPHRASE,
            &env_with_key,
        )
        .await
        .expect("export proceeds when lock file cannot be opened");
        assert_eq!(report.source_engine, SourceEngine::Sqlite);
        assert!(out.exists());
    }

    #[test]
    fn move_aside_allocates_distinct_backup_names_for_three_same_basenames() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-bak").expect("dir");
        let a = dir.0.join("a").join("same");
        let b = dir.0.join("b").join("same");
        let c = dir.0.join("c").join("same");
        for (p, content) in [
            (&a, &b"first"[..]),
            (&b, &b"second"[..]),
            (&c, &b"third"[..]),
        ] {
            std::fs::create_dir_all(p.parent().expect("parent")).expect("mkdir");
            std::fs::write(p, content).expect("write");
        }
        let mut placement = Placement::new(dir.0.join("backups"), 1_790_000_000);
        placement.move_aside(&a).expect("move a");
        placement.move_aside(&b).expect("move b");
        placement.move_aside(&c).expect("move c");

        let bak = placement.backup_dir.as_ref().expect("backup dir");
        assert_eq!(std::fs::read(bak.join("same")).expect("1"), b"first");
        assert_eq!(std::fs::read(bak.join("same.2")).expect("2"), b"second");
        assert_eq!(std::fs::read(bak.join("same.3")).expect("3"), b"third");
    }

    #[cfg(unix)]
    #[test]
    fn rollback_reports_retained_backup_paths_when_restoration_fails() {
        use std::os::unix::fs::PermissionsExt;
        struct RestoreMode(PathBuf);
        impl Drop for RestoreMode {
            fn drop(&mut self) {
                let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
            }
        }

        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-rb").expect("dir");
        let secrets_dir = dir.0.join("secrets");
        std::fs::create_dir_all(&secrets_dir).expect("secrets");
        let key_path = secrets_dir.join("crypto_key");
        std::fs::write(&key_path, KEY).expect("write key");

        let mut placement = Placement::new(dir.0.join("backups"), 1_790_000_000);
        placement.move_aside(&key_path).expect("move aside");
        let backup_file = placement
            .backup_dir
            .as_ref()
            .expect("backup dir")
            .join("crypto_key");

        let _restore = RestoreMode(secrets_dir.clone());
        std::fs::set_permissions(&secrets_dir, std::fs::Permissions::from_mode(0o500))
            .expect("chmod");
        if std::fs::write(secrets_dir.join("probe"), b"x").is_ok() {
            // Running as root: chmod 0500 does not block writes.
            return;
        }

        let failures = placement.rollback();
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].contains(&backup_file.display().to_string()),
            "{}",
            failures[0]
        );
        assert!(
            failures[0].contains(&key_path.display().to_string()),
            "{}",
            failures[0]
        );
        assert_eq!(
            std::fs::read(&backup_file).expect("backup preserved"),
            KEY,
            "retained backup must remain intact"
        );
    }

    #[test]
    fn rollback_never_replaces_a_file_it_did_not_place() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-noclobber").expect("dir");
        let key_path = dir.0.join("secrets").join("crypto_key");
        std::fs::create_dir_all(key_path.parent().expect("parent")).expect("secrets");
        std::fs::write(&key_path, b"old").expect("old key");

        let mut placement = Placement::new(dir.0.join("backups"), 1_790_000_000);
        placement.move_aside(&key_path).expect("move aside");
        let backup = placement.moved[0].1.clone();
        // Someone else put a key at the destination after the import moved the old one aside.
        std::fs::write(&key_path, b"theirs").expect("foreign key");

        let failures = placement.rollback();
        assert_eq!(failures.len(), 1, "{failures:?}");
        assert!(
            failures[0].contains(&backup.display().to_string()),
            "{}",
            failures[0]
        );
        assert!(
            failures[0].contains(&key_path.display().to_string()),
            "{}",
            failures[0]
        );
        assert_eq!(std::fs::read(&key_path).expect("foreign key"), b"theirs");
        assert_eq!(std::fs::read(&backup).expect("backup kept"), b"old");
    }

    #[test]
    fn rollback_leaves_a_key_another_import_put_over_the_one_it_placed() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-replaced").expect("dir");
        let key_path = dir.0.join("secrets").join("crypto_key");
        let other_backups = dir.0.join("other-backups");
        std::fs::create_dir_all(key_path.parent().expect("parent")).expect("secrets");
        std::fs::create_dir_all(&other_backups).expect("other backups");
        std::fs::write(&key_path, b"old").expect("old key");

        // Import A moves the old key aside and places its own.
        let mut placement = Placement::new(dir.0.join("backups"), 1_790_000_000);
        placement.move_aside(&key_path).expect("move aside");
        placement.place(&key_path, b"AAA").expect("place");
        let backup = placement.moved[0].1.clone();

        // Import B (A's advisory lock is gone) moves A's key aside, places its own and commits.
        std::fs::rename(&key_path, other_backups.join("crypto_key")).expect("B moves A's key");
        std::fs::write(&key_path, b"BBB").expect("B places its key");

        let failures = placement.rollback();

        assert_eq!(
            std::fs::read(&key_path).expect("B's key must stay"),
            b"BBB",
            "rollback removed or replaced a key it did not place"
        );
        assert_eq!(std::fs::read(&backup).expect("old key kept"), b"old");
        let message = failures.join("; ");
        assert!(
            message.contains(&key_path.display().to_string()),
            "{message}"
        );
        assert!(message.contains(&backup.display().to_string()), "{message}");
    }

    #[test]
    fn rollback_removes_the_key_it_placed_and_restores_the_old_one() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-ownrb").expect("dir");
        let key_path = dir.0.join("secrets").join("crypto_key");
        std::fs::create_dir_all(key_path.parent().expect("parent")).expect("secrets");
        std::fs::write(&key_path, b"old").expect("old key");

        let mut placement = Placement::new(dir.0.join("backups"), 1_790_000_000);
        placement.move_aside(&key_path).expect("move aside");
        placement.place(&key_path, b"new").expect("place");

        let failures = placement.rollback();
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(std::fs::read(&key_path).expect("old key back"), b"old");
    }

    #[test]
    fn move_file_no_clobber_moves_to_a_free_path_and_refuses_an_existing_one() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-nc").expect("dir");
        let (from, free, taken) = (dir.0.join("from"), dir.0.join("free"), dir.0.join("taken"));
        std::fs::write(&from, b"payload").expect("from");
        std::fs::write(&taken, b"other").expect("taken");

        let err = move_file_no_clobber(&from, &taken).expect_err("an existing destination");
        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&from).expect("source kept"), b"payload");
        assert_eq!(std::fs::read(&taken).expect("destination kept"), b"other");

        move_file_no_clobber(&from, &free).expect("a free destination");
        assert!(!from.exists());
        assert_eq!(std::fs::read(&free).expect("moved"), b"payload");
    }

    #[test]
    fn an_unknown_commit_keeps_both_keys_and_a_confirmed_failure_restores() {
        let dir = Scratch::create(&std::env::temp_dir(), "picsou-archive-commit").expect("dir");
        let key_path = dir.0.join("secrets").join("crypto_key");
        std::fs::create_dir_all(key_path.parent().expect("parent")).expect("secrets");
        std::fs::write(&key_path, b"old").expect("old key");

        let mut placement = Placement::new(dir.0.join("backups"), 1_790_000_000);
        placement.move_aside(&key_path).expect("move aside");
        placement.place(&key_path, b"new").expect("place");
        let backup = placement.moved[0].1.clone();

        let err = settle_failed_load(
            &mut placement,
            ArchiveError::CommitUnknown {
                keys: String::new(),
            },
        );
        let message = err.to_string();
        assert!(
            matches!(err, ArchiveError::CommitUnknown { .. }),
            "{message}"
        );
        assert!(message.contains("unknown"), "{message}");
        assert!(
            message.contains(&key_path.display().to_string()),
            "{message}"
        );
        assert!(message.contains(&backup.display().to_string()), "{message}");
        assert_eq!(std::fs::read(&key_path).expect("new key kept"), b"new");
        assert_eq!(std::fs::read(&backup).expect("old key kept"), b"old");

        let err = settle_failed_load(&mut placement, ArchiveError::DatabaseNotEmpty);
        assert!(matches!(err, ArchiveError::DatabaseNotEmpty), "{err}");
        assert_eq!(std::fs::read(&key_path).expect("old key restored"), b"old");
        assert!(!backup.exists());
    }
}
