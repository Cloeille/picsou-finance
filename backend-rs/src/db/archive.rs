//! Encrypted portable archive of a Picsou instance, the format only (issue #865, slice 1): the way
//! to move data between the Docker and the desktop install. Export, import and the CLI come in the
//! next slice.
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

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::sqlite::migrate::migrations;
use crate::config::Env;
use crate::crypto::encryption::CryptoEncryption;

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

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("{PASSPHRASE_VARIABLE} is required")]
    PassphraseMissing,
    #[error("{PASSPHRASE_VARIABLE} must have at least {MIN_PASSPHRASE_CHARS} characters")]
    PassphraseTooShort,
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
    #[error("{context}: {source}")]
    Io {
        context: &'static str,
        source: std::io::Error,
    },
}

fn io_err(context: &'static str) -> impl FnOnce(std::io::Error) -> ArchiveError {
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

/// Reads the passphrase from `PICSOU_ARCHIVE_PASSPHRASE`: required, at least 12 characters.
pub fn passphrase(env: &Env) -> Result<Zeroizing<String>, ArchiveError> {
    let value = env
        .raw(PASSPHRASE_VARIABLE)
        .filter(|v| !v.is_empty())
        .ok_or(ArchiveError::PassphraseMissing)?;
    if value.chars().count() < MIN_PASSPHRASE_CHARS {
        return Err(ArchiveError::PassphraseTooShort);
    }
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
    let mut database = read_entry(&mut zip, DB_ENTRY, MAX_ENTRY_BYTES)?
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
}
