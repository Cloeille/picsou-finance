//! `picsou export-archive` / `import-archive`: the encrypted portable archive of issue #865.

use std::path::{Path, PathBuf};

use picsou::config::{Datasource, Env};
use picsou::crypto::secrets;
use picsou::db::archive::{
    self, ArchiveError, ExportSource, ImportTarget, SourceEngine, import_archive,
    import_archive_into,
};
use picsou::db::sqlite::SqliteDb;
use picsou::testing::{DB_HOST, DB_PORT, DB_USER, TestApp, TestDatabase, fresh_database};
use sqlx::PgPool;
use uuid::Uuid;

pub(super) const PASSPHRASE: &str = "a long enough passphrase";
/// base64 of 32 bytes.
pub(super) const CRYPTO_KEY: &[u8] = b"MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";
/// The target's own key before an import (not parsed by anything that reads it back).
pub(super) const TARGET_KEY: &[u8] = b"the-target-own-crypto-key-0123456";

/// One instance's files: `picsou.db`, `secrets/` and the Enable Banking key path, in a unique
/// directory removed on drop.
pub(super) struct Instance {
    pub(super) root: PathBuf,
}

impl Instance {
    pub(super) fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "picsou_archive_{tag}_{}_{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&root).expect("create the instance directory");
        Self { root }
    }

    pub(super) fn db(&self) -> PathBuf {
        self.root.join("picsou.db")
    }

    pub(super) fn secrets(&self) -> PathBuf {
        self.root.join("secrets")
    }

    pub(super) fn crypto_key(&self) -> PathBuf {
        self.secrets().join("crypto_key")
    }

    fn jwt_secret(&self) -> PathBuf {
        self.secrets().join("jwt_secret")
    }

    pub(super) fn banking_key(&self) -> PathBuf {
        self.root.join("keys").join("enablebanking-private.pem")
    }

    pub(super) fn env(&self) -> Env {
        Env::from_map([
            ("PICSOU_ARCHIVE_PASSPHRASE", PASSPHRASE.to_owned()),
            ("PICSOU_SECRETS_DIR", self.secrets().display().to_string()),
            (
                "ENABLEBANKING_PRIVATE_KEY_PATH",
                self.banking_key().display().to_string(),
            ),
        ])
    }

    pub(super) fn write_secrets(&self, crypto_key: &[u8]) {
        std::fs::create_dir_all(self.secrets()).expect("create secrets");
        std::fs::write(self.crypto_key(), crypto_key).expect("write crypto_key");
        std::fs::write(self.jwt_secret(), b"jwt-of-this-instance").expect("write jwt_secret");
    }

    /// A migrated SQLite database holding one member and one user per name.
    pub(super) fn seed_sqlite(&self, users: &[&str]) {
        let db = SqliteDb::open(&self.db()).expect("open the database");
        db.migrate().expect("migrate");
        db.with_conn(|conn| {
            for (i, name) in users.iter().enumerate() {
                let id = i64::try_from(i).expect("small index") + 1;
                conn.execute(
                    "INSERT INTO family_member (id, display_name) VALUES (?1, ?2)",
                    rusqlite::params![id, name],
                )?;
                conn.execute(
                    "INSERT INTO app_user (username, password_hash, member_id) VALUES (?1, 'hash', ?2)",
                    rusqlite::params![name, id],
                )?;
            }
            Ok(())
        })
        .expect("seed rows");
    }

    pub(super) fn usernames(&self) -> Vec<String> {
        let conn = rusqlite::Connection::open_with_flags(
            self.db(),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .expect("open read-only");
        let mut stmt = conn
            .prepare("SELECT username FROM app_user ORDER BY username")
            .expect("prepare");
        stmt.query_map([], |r| r.get::<_, String>(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows")
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn backups(instance: &Instance) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(instance.root.join("backups")) else {
        return Vec::new();
    };
    entries.map(|e| e.expect("entry").path()).collect()
}

pub(super) async fn export_sqlite(source: &Instance, out: &Path) -> archive::ExportReport {
    archive::export_archive(
        ExportSource::Sqlite(&source.db()),
        out,
        PASSPHRASE,
        &source.env(),
    )
    .await
    .expect("export the archive")
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

#[tokio::test]
async fn a_sqlite_instance_round_trips_into_a_fresh_one() {
    let source = Instance::new("src");
    source.write_secrets(CRYPTO_KEY);
    std::fs::create_dir_all(source.banking_key().parent().expect("parent")).expect("keys dir");
    std::fs::write(source.banking_key(), b"-----BEGIN PRIVATE KEY-----").expect("pem");
    source.seed_sqlite(&["alice", "bob"]);
    let out = source.root.join("out.picsou-archive");

    let exported = export_sqlite(&source, &out).await;
    assert_eq!(exported.source_engine, SourceEngine::Sqlite);
    assert!(exported.enablebanking_key);
    #[cfg(unix)]
    assert_eq!(mode(&out), 0o600);
    let sealed = std::fs::read(&out).expect("read the archive");
    assert_eq!(&sealed[..8], b"PICSOUA1");
    assert!(
        !sealed.windows(5).any(|w| w == b"alice"),
        "the database is not in the clear"
    );

    let target = Instance::new("dst");
    std::fs::create_dir_all(target.secrets()).expect("target secrets");
    std::fs::write(target.jwt_secret(), b"jwt-of-the-target").expect("target jwt");
    let imported = import_archive(&out, &target.db(), PASSPHRASE, false, &target.env())
        .await
        .expect("import the archive");

    assert_eq!(imported.backup_dir, None);
    assert_eq!(target.usernames(), ["alice", "bob"]);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), CRYPTO_KEY);
    #[cfg(unix)]
    assert_eq!(mode(&target.crypto_key()), 0o600);
    assert_eq!(
        std::fs::read(target.banking_key()).expect("pem"),
        b"-----BEGIN PRIVATE KEY-----"
    );
    assert_eq!(
        std::fs::read(target.jwt_secret()).expect("jwt"),
        b"jwt-of-the-target",
        "the target keeps its own jwt_secret"
    );
}

#[tokio::test]
async fn export_refuses_an_existing_output_and_a_weak_passphrase() {
    let source = Instance::new("refuse");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    std::fs::write(&out, b"precious").expect("existing file");

    let err = archive::export_archive(
        ExportSource::Sqlite(&source.db()),
        &out,
        PASSPHRASE,
        &source.env(),
    )
    .await
    .expect_err("existing output");
    assert!(matches!(err, ArchiveError::OutputExists(_)));
    assert_eq!(std::fs::read(&out).expect("untouched"), b"precious");

    std::fs::remove_file(&out).expect("remove");
    let err = archive::export_archive(
        ExportSource::Sqlite(&source.db()),
        &out,
        "short",
        &source.env(),
    )
    .await
    .expect_err("short passphrase");
    assert!(matches!(err, ArchiveError::PassphraseTooShort));
    assert!(!out.exists());
    let leftovers: Vec<_> = std::fs::read_dir(&source.root)
        .expect("read dir")
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".picsou-archive-")
        })
        .collect();
    assert!(leftovers.is_empty(), "scratch files are removed");
}

#[tokio::test]
async fn import_refuses_a_target_with_users_unless_replace() {
    let source = Instance::new("src2");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let target = Instance::new("dst2");
    target.write_secrets(TARGET_KEY);
    target.seed_sqlite(&["carol"]);
    let before = std::fs::read(target.db()).expect("db bytes");

    let err = import_archive(&out, &target.db(), PASSPHRASE, false, &target.env())
        .await
        .expect_err("a target with users");
    assert!(matches!(err, ArchiveError::TargetNotEmpty(_)));
    assert_eq!(std::fs::read(target.db()).expect("db bytes"), before);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), TARGET_KEY);
    assert!(backups(&target).is_empty());
    assert_eq!(target.usernames(), ["carol"]);
}

#[tokio::test]
async fn replace_moves_the_old_data_into_backups() {
    let source = Instance::new("src3");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let target = Instance::new("dst3");
    target.write_secrets(TARGET_KEY);
    target.seed_sqlite(&["carol"]);

    let imported = import_archive(&out, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect("import with --replace");

    assert_eq!(target.usernames(), ["alice"]);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), CRYPTO_KEY);
    let dir = imported.backup_dir.expect("a backup directory");
    assert_eq!(backups(&target), std::slice::from_ref(&dir));
    let name = dir
        .file_name()
        .expect("name")
        .to_string_lossy()
        .into_owned();
    let (secs, suffix) = name.split_once('-').expect("<secs>-before-import");
    assert_eq!(
        secs.len(),
        12,
        "zero-padded like the desktop upgrade backups: {name}"
    );
    assert!(secs.bytes().all(|b| b.is_ascii_digit()), "{name}");
    assert_eq!(suffix, "before-import");
    #[cfg(unix)]
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(
        std::fs::read(dir.join("crypto_key")).expect("old key"),
        TARGET_KEY
    );
    #[cfg(unix)]
    assert_eq!(mode(&dir.join("crypto_key")), 0o600);
    let old = rusqlite::Connection::open_with_flags(
        dir.join("picsou.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("open the moved database");
    let name: String = old
        .query_row("SELECT username FROM app_user", [], |r| r.get(0))
        .expect("old user");
    assert_eq!(name, "carol");
    assert!(target.jwt_secret().exists());
}

#[tokio::test]
async fn a_wrong_passphrase_writes_nothing() {
    let source = Instance::new("src4");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let target = Instance::new("dst4");
    let err = import_archive(
        &out,
        &target.db(),
        "another long passphrase",
        true,
        &target.env(),
    )
    .await
    .expect_err("wrong passphrase");
    assert!(matches!(err, ArchiveError::Decrypt));
    assert!(!target.db().exists());
    assert!(!target.secrets().exists());
}

#[tokio::test]
async fn a_different_key_in_the_target_environment_is_refused() {
    let source = Instance::new("src7");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let target = Instance::new("dst7");
    let mut env = target.env();
    env.set("CRYPTO_ENCRYPTION_KEY", "ffffffffffffffffffffffffffffffff");
    let err = import_archive(&out, &target.db(), PASSPHRASE, true, &env)
        .await
        .expect_err("the server would ignore the imported key");
    assert!(matches!(err, ArchiveError::KeyOverridden));
    assert!(!target.db().exists());

    env.set(
        "CRYPTO_ENCRYPTION_KEY",
        String::from_utf8(CRYPTO_KEY.to_vec()).expect("ascii key"),
    );
    import_archive(&out, &target.db(), PASSPHRASE, false, &env)
        .await
        .expect("the same key is accepted");
}

#[tokio::test]
async fn a_failed_verification_leaves_the_target_untouched() {
    let source = Instance::new("src5");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let good = source.root.join("good.picsou-archive");
    export_sqlite(&source, &good).await;

    // The same archive, its manifest claiming a row that the database does not have.
    let sealed = std::fs::read(&good).expect("read the archive");
    let zip = archive::open(&sealed, PASSPHRASE).expect("open");
    let mut contents = archive::unpack(&zip).expect("unpack");
    contents
        .manifest
        .table_counts
        .insert("app_user".to_owned(), 99);
    let bad = source.root.join("bad.picsou-archive");
    std::fs::write(
        &bad,
        archive::seal(&archive::pack(&contents).expect("pack"), PASSPHRASE).expect("seal"),
    )
    .expect("write");

    let target = Instance::new("dst5");
    target.write_secrets(TARGET_KEY);
    target.seed_sqlite(&["carol"]);

    let err = import_archive(&bad, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect_err("a count mismatch");
    assert!(matches!(err, ArchiveError::Verification(_)), "{err}");
    assert_eq!(target.usernames(), ["carol"]);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), TARGET_KEY);
    assert!(backups(&target).is_empty());
}

#[tokio::test]
async fn a_postgres_instance_round_trips_into_sqlite() {
    let app = TestApp::builder().postgres().with_admin().spawn().await;
    let pg = app.state.db.expect_pg();
    let (_user_id, _member_id) = app.create_member("claire", "strong-pass-123").await;

    let source = Instance::new("pg");
    source.write_secrets(CRYPTO_KEY);
    let out = source.root.join("out.picsou-archive");
    let exported =
        archive::export_archive(ExportSource::Postgres(pg), &out, PASSPHRASE, &source.env())
            .await
            .expect("export from PostgreSQL");
    assert_eq!(exported.source_engine, SourceEngine::Postgres);
    assert!(exported.rows > 0);

    let pg_users: Vec<String> =
        sqlx::query_scalar("SELECT username FROM app_user ORDER BY username")
            .fetch_all(pg)
            .await
            .expect("PostgreSQL users");
    assert_eq!(pg_users, ["admin", "claire"]);

    let target = Instance::new("pg-dst");
    let imported = import_archive(&out, &target.db(), PASSPHRASE, false, &target.env())
        .await
        .expect("import into SQLite");
    assert_eq!(imported.rows, exported.rows);
    assert_eq!(target.usernames(), pg_users);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), CRYPTO_KEY);
}

/// A sealed archive of `source` whose manifest is edited by `edit`.
fn archive_with_manifest(
    source: &Instance,
    tag: &str,
    edit: impl FnOnce(&mut archive::Manifest),
) -> PathBuf {
    let sealed = std::fs::read(source.root.join("out.picsou-archive")).expect("read the archive");
    let zip = archive::open(&sealed, PASSPHRASE).expect("open");
    let mut contents = archive::unpack(&zip).expect("unpack");
    edit(&mut contents.manifest);
    let path = source.root.join(format!("{tag}.picsou-archive"));
    std::fs::write(
        &path,
        archive::seal(&archive::pack(&contents).expect("pack"), PASSPHRASE).expect("seal"),
    )
    .expect("write");
    path
}

#[tokio::test]
async fn a_manifest_that_omits_a_table_is_refused_before_anything_moves() {
    let source = Instance::new("src8");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    export_sqlite(&source, &source.root.join("out.picsou-archive")).await;
    let bad = archive_with_manifest(&source, "omits", |m| {
        m.table_counts.remove("family_member");
    });

    let target = Instance::new("dst8");
    target.write_secrets(TARGET_KEY);
    target.seed_sqlite(&["carol"]);
    let err = import_archive(&bad, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect_err("a manifest that omits a table");
    assert!(
        matches!(&err, ArchiveError::Verification(m) if m.contains("family_member")),
        "{err}"
    );
    assert_eq!(target.usernames(), ["carol"]);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), TARGET_KEY);
    assert!(backups(&target).is_empty());
}

#[tokio::test]
async fn the_key_is_written_where_startup_reads_it() {
    let source = Instance::new("src9");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    export_sqlite(&source, &source.root.join("out.picsou-archive")).await;

    let target = Instance::new("dst9");
    let elsewhere = target.root.join("elsewhere").join("crypto_key");
    let mut env = target.env();
    env.set("APP_CRYPTO_KEY_PATH", elsewhere.display().to_string());
    import_archive(
        &source.root.join("out.picsou-archive"),
        &target.db(),
        PASSPHRASE,
        false,
        &env,
    )
    .await
    .expect("import");

    let resolved = secrets::bootstrap(&env).expect("bootstrap, as the server starts");
    assert_eq!(
        resolved.crypto_key.as_deref().map(str::as_bytes),
        Some(CRYPTO_KEY)
    );
    assert!(
        !elsewhere.exists(),
        "APP_CRYPTO_KEY_PATH is not an archive concern"
    );
}

#[tokio::test]
async fn an_import_needs_a_secrets_directory_for_the_key() {
    let source = Instance::new("src10");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let target = Instance::new("dst10");
    let mut env = target.env();
    env.set("PICSOU_SECRETS_DIR", "");
    let err = import_archive(&out, &target.db(), PASSPHRASE, false, &env)
        .await
        .expect_err("no key destination");
    assert!(matches!(err, ArchiveError::NoKeyDestination));
    assert!(!target.db().exists());
}

#[tokio::test]
async fn the_exported_key_is_trimmed_and_must_parse() {
    let source = Instance::new("src11");
    source.write_secrets(&[CRYPTO_KEY, b"\n"].concat());
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;
    let target = Instance::new("dst11");
    import_archive(&out, &target.db(), PASSPHRASE, false, &target.env())
        .await
        .expect("import");
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), CRYPTO_KEY);

    let broken = Instance::new("src12");
    broken.write_secrets(b"not a key !");
    broken.seed_sqlite(&["alice"]);
    let err = archive::export_archive(
        ExportSource::Sqlite(&broken.db()),
        &broken.root.join("out.picsou-archive"),
        PASSPHRASE,
        &broken.env(),
    )
    .await
    .expect_err("an unparseable key");
    assert!(matches!(err, ArchiveError::Corrupt(_)), "{err}");
    assert!(!broken.root.join("out.picsou-archive").exists());
}

#[tokio::test]
async fn an_inline_enable_banking_key_is_archived_and_placed() {
    let source = Instance::new("src13");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let mut env = source.env();
    env.set(
        "ENABLEBANKING_PRIVATE_KEY",
        "-----BEGIN PRIVATE KEY-----\\nMIIB\\n-----END PRIVATE KEY-----",
    );
    let out = source.root.join("out.picsou-archive");
    let exported =
        archive::export_archive(ExportSource::Sqlite(&source.db()), &out, PASSPHRASE, &env)
            .await
            .expect("export");
    assert!(exported.enablebanking_key);

    let target = Instance::new("dst13");
    let imported = import_archive(&out, &target.db(), PASSPHRASE, false, &target.env())
        .await
        .expect("import");
    assert!(imported.enablebanking_key);
    assert_eq!(
        std::fs::read(target.banking_key()).expect("pem"),
        b"-----BEGIN PRIVATE KEY-----\nMIIB\n-----END PRIVATE KEY-----"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn an_unreadable_enable_banking_key_fails_the_export() {
    let source = Instance::new("src14");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    std::fs::create_dir_all(source.banking_key().parent().expect("parent")).expect("keys dir");
    std::fs::write(source.banking_key(), b"-----BEGIN PRIVATE KEY-----").expect("pem");
    set_mode(&source.banking_key(), 0o000);
    if std::fs::read(source.banking_key()).is_ok() {
        eprintln!("skipped: a file with mode 000 is still readable here (running as root)");
        return;
    }
    let out = source.root.join("out.picsou-archive");
    let err = archive::export_archive(
        ExportSource::Sqlite(&source.db()),
        &out,
        PASSPHRASE,
        &source.env(),
    )
    .await
    .expect_err("an unreadable key is not 'no key'");
    assert!(matches!(err, ArchiveError::Io { .. }), "{err}");
    assert!(!out.exists());
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
}

/// Restores a directory's mode so that the instance can be removed even if an assertion fails.
#[cfg(unix)]
struct Unlock(PathBuf);

#[cfg(unix)]
impl Drop for Unlock {
    fn drop(&mut self) {
        set_mode(&self.0, 0o700);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_backups_directory_that_cannot_be_written_loses_nothing() {
    let source = Instance::new("src15");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let target = Instance::new("dst15");
    target.write_secrets(TARGET_KEY);
    target.seed_sqlite(&["carol"]);
    let backups_dir = target.root.join("backups");
    std::fs::create_dir_all(&backups_dir).expect("backups");
    let _unlock = Unlock(backups_dir.clone());
    set_mode(&backups_dir, 0o500);
    if std::fs::write(backups_dir.join("probe"), b"x").is_ok() {
        eprintln!("skipped: a read-only directory is still writable here (running as root)");
        return;
    }

    let err = import_archive(&out, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect_err("backups cannot be written");
    assert!(matches!(err, ArchiveError::Io { .. }), "{err}");
    assert!(target.db().exists(), "the original database is still there");
    assert_eq!(target.usernames(), ["carol"]);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), TARGET_KEY);
    let leftovers: Vec<_> = std::fs::read_dir(&target.root)
        .expect("read dir")
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".picsou-import-")
        })
        .collect();
    assert!(leftovers.is_empty(), "the staging directory is removed");
}

#[tokio::test]
async fn a_target_open_by_a_running_picsou_is_refused_until_it_closes() {
    let source = Instance::new("src16");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let target = Instance::new("dst16");
    target.write_secrets(TARGET_KEY);
    target.seed_sqlite(&["carol"]);
    let running = SqliteDb::open(&target.db()).expect("the running server's connection");

    let err = import_archive(&out, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect_err("the database is open");
    assert!(matches!(err, ArchiveError::InUse(_)), "{err}");
    assert_eq!(target.usernames(), ["carol"]);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), TARGET_KEY);
    assert!(backups(&target).is_empty());

    running.close().await;
    drop(running);
    import_archive(&out, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect("the same import once the app is stopped");
    assert_eq!(target.usernames(), ["alice"]);
}

#[tokio::test]
async fn export_from_postgres_refuses_a_history_ahead_of_this_binary() {
    let app = TestApp::builder().postgres().with_admin().spawn().await;
    let pg = app.state.db.expect_pg();
    sqlx::query(
        "INSERT INTO flyway_schema_history (installed_rank, version, description, type, script, \
         checksum, installed_by, execution_time, success) \
         SELECT MAX(installed_rank) + 1, '99999', 'from a newer binary', 'SQL', \
         'V99999__from_a_newer_binary.sql', 1, 'test', 1, true FROM flyway_schema_history",
    )
    .execute(pg)
    .await
    .expect("insert a future migration");

    let source = Instance::new("pg-future");
    source.write_secrets(CRYPTO_KEY);
    let out = source.root.join("out.picsou-archive");
    let err = archive::export_archive(ExportSource::Postgres(pg), &out, PASSPHRASE, &source.env())
        .await
        .expect_err("the history is ahead of this binary");
    assert!(matches!(err, ArchiveError::SchemaMismatch(_)), "{err}");
    assert!(!out.exists());
}

#[tokio::test]
async fn an_external_sqlite_connection_without_lockfile_is_still_refused() {
    let source = Instance::new("src17");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let target = Instance::new("dst17");
    target.write_secrets(TARGET_KEY);
    target.seed_sqlite(&["carol"]);
    // Open directly via rusqlite without SqliteDb so `<db>.lock` is not held, simulating an
    // external SQLite client or older Picsou binary.
    let external = rusqlite::Connection::open(target.db()).expect("external open");
    external
        .query_row("SELECT COUNT(*) FROM app_user", [], |r| r.get::<_, i64>(0))
        .expect("touch WAL");

    let err = import_archive(&out, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect_err("external WAL connection must block import");
    assert!(matches!(err, ArchiveError::InUse(_)), "{err}");
    assert_eq!(target.usernames(), ["carol"]);
    assert!(backups(&target).is_empty());

    drop(external);
    import_archive(&out, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect("import succeeds once external connection closes");
    assert_eq!(target.usernames(), ["alice"]);
}

#[tokio::test]
async fn a_failed_verification_leaves_an_uncheckpointed_target_wal_untouched() {
    let source = Instance::new("src18");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    export_sqlite(&source, &source.root.join("out.picsou-archive")).await;
    let bad = archive_with_manifest(&source, "bad-wal", |m| {
        m.table_counts.insert("app_user".to_owned(), 99);
    });

    // Build a stopped target database that has an uncheckpointed WAL file (for instance after an
    // unclean shutdown), by copying `picsou.db` and `picsou.db-wal` while a writer holds WAL pages
    // with autocheckpoint disabled.
    let writer_dir = Instance::new("wal-maker");
    writer_dir.seed_sqlite(&["carol"]);
    let conn = rusqlite::Connection::open(writer_dir.db()).expect("open wal maker");
    conn.pragma_update(None, "wal_autocheckpoint", 0)
        .expect("disable autocheckpoint");
    conn.execute(
        "INSERT INTO family_member (id, display_name) VALUES (2, 'dave')",
        [],
    )
    .expect("insert member");
    let wal_src = PathBuf::from(format!("{}-wal", writer_dir.db().display()));
    assert!(
        std::fs::metadata(&wal_src).expect("wal exists").len() > 0,
        "expected uncheckpointed WAL pages"
    );

    let target = Instance::new("dst18");
    target.write_secrets(TARGET_KEY);
    std::fs::copy(writer_dir.db(), target.db()).expect("copy db");
    let target_wal = PathBuf::from(format!("{}-wal", target.db().display()));
    std::fs::copy(&wal_src, &target_wal).expect("copy wal");
    drop(conn);

    let wal_before = std::fs::read(&target_wal).expect("read wal before");
    let db_before = std::fs::read(target.db()).expect("read db before");

    let err = import_archive(&bad, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect_err("count mismatch must fail in staging");
    assert!(matches!(err, ArchiveError::Verification(_)), "{err}");
    assert_eq!(
        std::fs::read(&target_wal).expect("wal still present"),
        wal_before,
        "failed verification must not checkpoint or remove the target WAL"
    );
    assert_eq!(std::fs::read(target.db()).expect("db unchanged"), db_before);
    assert!(backups(&target).is_empty());
}

#[tokio::test]
async fn a_stale_rollback_journal_is_moved_aside_on_replace() {
    let source = Instance::new("src19");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let target = Instance::new("dst19");
    target.write_secrets(TARGET_KEY);
    target.seed_sqlite(&["carol"]);
    let journal = PathBuf::from(format!("{}-journal", target.db().display()));
    std::fs::write(&journal, b"stale-rollback-journal").expect("write stale journal");

    let imported = import_archive(&out, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect("import with --replace");
    assert!(
        !journal.exists(),
        "stale rollback journal must not remain beside the imported database"
    );
    let bak = imported.backup_dir.expect("backup dir");
    assert_eq!(
        std::fs::read(bak.join("picsou.db-journal")).expect("backed up journal"),
        b"stale-rollback-journal"
    );
    assert_eq!(target.usernames(), ["alice"]);
}

#[tokio::test]
async fn sqlite_export_succeeds_while_picsou_holds_shared_lock() {
    let source = Instance::new("src20");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let running = SqliteDb::open(&source.db()).expect("running server holds shared lock");
    let out = source.root.join("out.picsou-archive");

    let exported = export_sqlite(&source, &out).await;
    assert_eq!(exported.source_engine, SourceEngine::Sqlite);
    assert!(out.exists());

    running.close().await;
}

#[tokio::test]
async fn empty_enablebanking_key_path_uses_inline_key_and_refuses_import_when_empty() {
    let source = Instance::new("src21");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let mut env = source.env();
    env.set("ENABLEBANKING_PRIVATE_KEY_PATH", "");
    env.set(
        "ENABLEBANKING_PRIVATE_KEY",
        "-----BEGIN PRIVATE KEY-----\\nINLINE\\n-----END PRIVATE KEY-----",
    );
    let out = source.root.join("out.picsou-archive");
    let exported =
        archive::export_archive(ExportSource::Sqlite(&source.db()), &out, PASSPHRASE, &env)
            .await
            .expect("export with empty key path and inline key");
    assert!(exported.enablebanking_key);

    let target = Instance::new("dst21");
    target.write_secrets(TARGET_KEY);
    target.seed_sqlite(&["carol"]);
    let mut target_env = target.env();
    target_env.set("ENABLEBANKING_PRIVATE_KEY_PATH", "");
    let err = import_archive(&out, &target.db(), PASSPHRASE, true, &target_env)
        .await
        .expect_err("empty key destination refused when archive has Enable Banking key");
    assert!(
        matches!(err, ArchiveError::NoEnableBankingKeyDestination),
        "{err}"
    );
    assert_eq!(target.usernames(), ["carol"]);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), TARGET_KEY);
    assert!(backups(&target).is_empty());

    // An archive without an Enable Banking key leaves an existing target key file untouched.
    let no_eb_source = Instance::new("src21b");
    no_eb_source.write_secrets(CRYPTO_KEY);
    no_eb_source.seed_sqlite(&["bob"]);
    let no_eb_out = no_eb_source.root.join("no-eb.picsou-archive");
    let exported = export_sqlite(&no_eb_source, &no_eb_out).await;
    assert!(!exported.enablebanking_key);

    std::fs::create_dir_all(target.banking_key().parent().expect("parent")).expect("keys dir");
    std::fs::write(target.banking_key(), b"-----BEGIN EXISTING KEY-----").expect("existing pem");
    let imported = import_archive(&no_eb_out, &target.db(), PASSPHRASE, true, &target.env())
        .await
        .expect("import archive without Enable Banking key");
    assert!(!imported.enablebanking_key);
    assert_eq!(
        std::fs::read(target.banking_key()).expect("existing pem kept"),
        b"-----BEGIN EXISTING KEY-----"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn import_refuses_symlinked_key_destinations_before_moving_anything() {
    let source = Instance::new("src22");
    source.write_secrets(CRYPTO_KEY);
    std::fs::create_dir_all(source.banking_key().parent().expect("parent")).expect("keys dir");
    std::fs::write(source.banking_key(), b"-----BEGIN ARCHIVED KEY-----").expect("pem");
    source.seed_sqlite(&["alice"]);
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    // 1. Symlinked Enable Banking key destination.
    let target_eb = Instance::new("dst22-eb");
    target_eb.write_secrets(TARGET_KEY);
    target_eb.seed_sqlite(&["carol"]);
    let keys_dir = target_eb
        .banking_key()
        .parent()
        .expect("parent")
        .to_path_buf();
    std::fs::create_dir_all(&keys_dir).expect("keys dir");
    let real_pem = keys_dir.join("real-eb.pem");
    std::fs::write(&real_pem, b"-----BEGIN REAL TARGET KEY-----").expect("write real pem");
    std::os::unix::fs::symlink("real-eb.pem", target_eb.banking_key()).expect("symlink eb key");

    let err = import_archive(&out, &target_eb.db(), PASSPHRASE, true, &target_eb.env())
        .await
        .expect_err("symlinked Enable Banking key destination must be refused");
    assert!(
        matches!(&err, ArchiveError::SymlinkDestination(p) if p == &target_eb.banking_key()),
        "{err}"
    );
    assert_eq!(target_eb.usernames(), ["carol"]);
    assert_eq!(
        std::fs::read(target_eb.crypto_key()).expect("crypto_key untouched"),
        TARGET_KEY
    );
    assert!(backups(&target_eb).is_empty(), "nothing moved to backups");
    assert!(
        target_eb
            .banking_key()
            .symlink_metadata()
            .expect("symlink kept")
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read(&real_pem).expect("symlink target untouched"),
        b"-----BEGIN REAL TARGET KEY-----"
    );

    // 2. Symlinked crypto_key destination.
    let target_ck = Instance::new("dst22-ck");
    std::fs::create_dir_all(target_ck.secrets()).expect("secrets");
    let real_ck = target_ck.secrets().join("real-crypto-key");
    std::fs::write(&real_ck, TARGET_KEY).expect("write real crypto key");
    std::os::unix::fs::symlink("real-crypto-key", target_ck.crypto_key())
        .expect("symlink crypto_key");
    target_ck.seed_sqlite(&["carol"]);

    let err = import_archive(&out, &target_ck.db(), PASSPHRASE, true, &target_ck.env())
        .await
        .expect_err("symlinked crypto_key destination must be refused");
    assert!(
        matches!(&err, ArchiveError::SymlinkDestination(p) if p == &target_ck.crypto_key()),
        "{err}"
    );
    assert_eq!(target_ck.usernames(), ["carol"]);
    assert!(backups(&target_ck).is_empty(), "nothing moved to backups");
    assert!(
        target_ck
            .crypto_key()
            .symlink_metadata()
            .expect("symlink kept")
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read(&real_ck).expect("symlink target untouched"),
        TARGET_KEY
    );
}

fn datasource(db: &TestDatabase) -> Datasource {
    Datasource::parse_jdbc(
        &format!("jdbc:postgresql://{DB_HOST}:{DB_PORT}/{}", db.name()),
        DB_USER,
        "",
    )
    .expect("datasource")
}

async fn connect(db: &TestDatabase) -> PgPool {
    picsou::db::connect(&datasource(db))
        .await
        .expect("connect to the test database")
}

async fn pg_usernames(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT username FROM app_user ORDER BY username")
        .fetch_all(pool)
        .await
        .expect("PostgreSQL users")
}

async fn import_pg(
    archive: &Path,
    db: &TestDatabase,
    replace: bool,
    target: &Instance,
) -> Result<archive::ImportReport, ArchiveError> {
    import_archive_into(
        archive,
        ImportTarget::Postgres(&datasource(db)),
        PASSPHRASE,
        replace,
        &target.env(),
    )
    .await
}

/// A migrated PostgreSQL database holding one member and one user.
async fn seed_pg_user(pool: &PgPool, name: &str) {
    let member: i64 =
        sqlx::query_scalar("INSERT INTO family_member (display_name) VALUES ($1) RETURNING id")
            .bind(name)
            .fetch_one(pool)
            .await
            .expect("member");
    sqlx::query(
        "INSERT INTO app_user (username, password_hash, member_id) VALUES ($1, 'hash', $2)",
    )
    .bind(name)
    .bind(member)
    .execute(pool)
    .await
    .expect("user");
}

fn no_scratch_left(instance: &Instance) -> bool {
    std::fs::read_dir(&instance.root)
        .expect("read dir")
        .filter_map(Result::ok)
        .all(|e| {
            !e.file_name()
                .to_string_lossy()
                .starts_with(".picsou-import-")
        })
}

#[tokio::test]
async fn a_sqlite_instance_round_trips_into_an_empty_postgres() {
    let source = Instance::new("sq-pg");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice", "bob"]);
    SqliteDb::open(&source.db())
        .expect("open")
        .with_conn(|conn| {
            // Row 1 references row 2: it is read first, so the self reference is set after the load.
            conn.execute_batch(
                "INSERT INTO account (id, name, member_id, current_balance, is_manual, created_at)
                   VALUES (2, 'parent', 1, '1234.56780000', 1, '2026-01-02T03:04:05.000000Z');
                 INSERT INTO account (id, name, member_id, current_balance, is_manual, created_at, parent_account_id)
                   VALUES (1, 'child', 1, '10.50000000', 0, '2026-03-04T05:06:07.123456Z', 2);
                 INSERT INTO instrument_logo (ticker, status, image, content_type, attempted_at, fetched_at)
                   VALUES ('CW8', 'STORED', x'89504e470d0a1a0a00ff', 'image/png',
                           '2026-02-03T04:05:06.000000Z', '2026-02-03T04:05:06.000000Z');",
            )?;
            Ok(())
        })
        .expect("seed accounts and a logo");
    let out = source.root.join("out.picsou-archive");
    let exported = export_sqlite(&source, &out).await;

    let db = fresh_database().await;
    let pool = connect(&db).await;
    let target = Instance::new("pg-dst");
    let imported = import_pg(&out, &db, false, &target)
        .await
        .expect("import into an empty PostgreSQL");

    assert_eq!(imported.rows, exported.rows);
    assert_eq!(imported.backup_dir, None);
    assert_eq!(pg_usernames(&pool).await, ["alice", "bob"]);
    let accounts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM account")
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(accounts, 2);
    let (balance, manual): (String, bool) =
        sqlx::query_as("SELECT current_balance::text, is_manual FROM account WHERE id = 2")
            .fetch_one(&pool)
            .await
            .expect("parent account");
    assert_eq!((balance.as_str(), manual), ("1234.56780000", true));
    let (parent, created): (Option<i64>, chrono::DateTime<chrono::Utc>) =
        sqlx::query_as("SELECT parent_account_id, created_at FROM account WHERE id = 1")
            .fetch_one(&pool)
            .await
            .expect("child account");
    assert_eq!(parent, Some(2));
    assert_eq!(
        created.to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        "2026-03-04T05:06:07.123456Z"
    );
    let logo: Vec<u8> =
        sqlx::query_scalar("SELECT image FROM instrument_logo WHERE ticker = 'CW8'")
            .fetch_one(&pool)
            .await
            .expect("logo");
    assert_eq!(
        logo,
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0xff]
    );

    let next_member: i64 =
        sqlx::query_scalar("INSERT INTO family_member (display_name) VALUES ('new') RETURNING id")
            .fetch_one(&pool)
            .await
            .expect("a new member");
    let next_account: i64 =
        sqlx::query_scalar("INSERT INTO account (name, member_id) VALUES ('new', $1) RETURNING id")
            .bind(next_member)
            .fetch_one(&pool)
            .await
            .expect("a new account");
    assert_eq!(
        next_member, 3,
        "the member sequence follows the imported ids"
    );
    assert_eq!(
        next_account, 3,
        "the account sequence follows the imported ids"
    );

    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), CRYPTO_KEY);
    #[cfg(unix)]
    assert_eq!(mode(&target.crypto_key()), 0o600);
    assert!(no_scratch_left(&target));
}

#[tokio::test]
async fn a_postgres_instance_replaces_another_one_only_with_replace() {
    let app = TestApp::builder().postgres().with_admin().spawn().await;
    let pg = app.state.db.expect_pg();
    app.create_member("claire", "strong-pass-123").await;
    let source = Instance::new("pg-pg-src");
    source.write_secrets(CRYPTO_KEY);
    let out = source.root.join("out.picsou-archive");
    let exported =
        archive::export_archive(ExportSource::Postgres(pg), &out, PASSPHRASE, &source.env())
            .await
            .expect("export from PostgreSQL");
    let source_users = pg_usernames(pg).await;

    let db = fresh_database().await;
    let pool = connect(&db).await;
    seed_pg_user(&pool, "carol").await;
    let target = Instance::new("pg-pg-dst");
    target.write_secrets(b"the-target-own-crypto-key-0123456");

    let err = import_pg(&out, &db, false, &target)
        .await
        .expect_err("a target with users");
    assert!(matches!(err, ArchiveError::DatabaseNotEmpty), "{err}");
    assert_eq!(pg_usernames(&pool).await, ["carol"]);
    assert_eq!(
        std::fs::read(target.crypto_key()).expect("key"),
        b"the-target-own-crypto-key-0123456"
    );
    assert!(backups(&target).is_empty());

    let imported = import_pg(&out, &db, true, &target)
        .await
        .expect("import with --replace");
    assert_eq!(imported.rows, exported.rows);
    assert_eq!(pg_usernames(&pool).await, source_users);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), CRYPTO_KEY);
    let dir = imported.backup_dir.expect("a backup directory");
    assert_eq!(
        std::fs::read(dir.join("crypto_key")).expect("old key"),
        b"the-target-own-crypto-key-0123456"
    );
    let history: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM flyway_schema_history")
        .fetch_one(&pool)
        .await
        .expect("history");
    assert!(history > 0, "the migration history is not touched");
    assert!(no_scratch_left(&target));
}

/// Whether a session is queued for the advisory lock `key` in the current database.
async fn waiting_for_advisory_lock(pool: &PgPool, key: i64) -> bool {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE locktype = 'advisory' AND NOT granted \
           AND database = (SELECT oid FROM pg_database WHERE datname = current_database()) \
           AND ((classid::bigint << 32) | objid::bigint) = $1)",
    )
    .bind(key)
    .fetch_one(pool)
    .await
    .expect("read pg_locks")
}

async fn wait_for_advisory_waiter(pool: &PgPool, key: i64) {
    for _ in 0..200 {
        if waiting_for_advisory_lock(pool, key).await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("nobody queued for the advisory lock {key}");
}

/// The key a test trigger waits on, so a test can look at the world while the load is mid-flight.
const PAUSE_KEY: i64 = 868_001;

/// A trigger on `app_user` that waits for `PAUSE_KEY` (held by the test) and then runs `action`
/// for the rows it names.
async fn install_app_user_trigger(pool: &PgPool, username: &str, action: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE FUNCTION pause_app_user() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN PERFORM pg_advisory_xact_lock({PAUSE_KEY}); \
            IF NEW.username = '{username}' THEN {action} END IF; RETURN NEW; END $$; \
         CREATE TRIGGER pause_app_user BEFORE INSERT ON app_user \
         FOR EACH ROW EXECUTE FUNCTION pause_app_user()"
    )))
    .execute(pool)
    .await
    .expect("install the trigger");
}

async fn next_member_id(pool: &PgPool) -> i64 {
    sqlx::query_scalar("INSERT INTO family_member (display_name) VALUES ('probe') RETURNING id")
        .fetch_one(pool)
        .await
        .expect("a new member")
}

#[tokio::test]
async fn a_failed_load_leaves_the_keys_alone_and_rolls_back_rows_and_sequences() {
    let source = Instance::new("pg-bad-src");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let good = source.root.join("good.picsou-archive");
    export_sqlite(&source, &good).await;

    let db = fresh_database().await;
    let pool = connect(&db).await;
    seed_pg_user(&pool, "carol").await;
    // The archive stays valid (it passes staged SQLite verification); PostgreSQL itself rejects
    // the imported row, after the target was truncated. The trigger first waits for a lock the
    // test holds, so the test can look at the key files while the load is in flight.
    install_app_user_trigger(&pool, "alice", "RAISE EXCEPTION 'rejected';").await;
    let target = Instance::new("pg-bad-dst");
    target.write_secrets(TARGET_KEY);

    let mut holder = pool.acquire().await.expect("a connection");
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(PAUSE_KEY)
        .execute(&mut *holder)
        .await
        .expect("hold the pause lock");
    let inspect = async {
        wait_for_advisory_waiter(&pool, PAUSE_KEY).await;
        assert_eq!(
            std::fs::read(target.crypto_key()).expect("key"),
            TARGET_KEY,
            "the key must not change while the rows are loading"
        );
        assert!(
            backups(&target).is_empty(),
            "nothing is moved before the load succeeded"
        );
        sqlx::query("SELECT pg_advisory_unlock($1)")
            .bind(PAUSE_KEY)
            .execute(&mut *holder)
            .await
            .expect("release the pause lock");
    };
    let (outcome, ()) = tokio::join!(import_pg(&good, &db, true, &target), inspect);

    let err = outcome.expect_err("PostgreSQL rejects the row");
    assert!(
        matches!(&err, ArchiveError::Import { table, .. } if table == "app_user"),
        "{err}"
    );
    assert_eq!(pg_usernames(&pool).await, ["carol"]);
    assert_eq!(
        std::fs::read(target.crypto_key()).expect("the key is unchanged"),
        TARGET_KEY
    );
    assert!(backups(&target).is_empty());
    assert!(no_scratch_left(&target));
    assert_eq!(
        next_member_id(&pool).await,
        2,
        "the sequences went back with the rows"
    );
}

#[tokio::test]
async fn a_row_count_that_differs_from_the_source_rolls_back_before_the_keys_move() {
    let source = Instance::new("pg-count-src");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice", "bob"]);
    let good = source.root.join("good.picsou-archive");
    export_sqlite(&source, &good).await;

    let db = fresh_database().await;
    let pool = connect(&db).await;
    seed_pg_user(&pool, "carol").await;
    // PostgreSQL silently drops bob's row: it has one `app_user` row, the source has two.
    sqlx::raw_sql(
        "CREATE FUNCTION drop_bob() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN IF NEW.username = 'bob' THEN RETURN NULL; END IF; RETURN NEW; END $$; \
         CREATE TRIGGER drop_bob BEFORE INSERT ON app_user \
         FOR EACH ROW EXECUTE FUNCTION drop_bob()",
    )
    .execute(&pool)
    .await
    .expect("install the dropping trigger");
    let target = Instance::new("pg-count-dst");
    target.write_secrets(TARGET_KEY);

    let err = import_pg(&good, &db, true, &target)
        .await
        .expect_err("a count mismatch");
    assert!(
        matches!(&err, ArchiveError::Verification(m) if m.contains("app_user")),
        "{err}"
    );
    assert_eq!(pg_usernames(&pool).await, ["carol"]);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), TARGET_KEY);
    assert!(backups(&target).is_empty());
    assert_eq!(next_member_id(&pool).await, 2);
}

#[tokio::test]
async fn a_key_that_cannot_be_placed_rolls_back_rows_and_sequences() {
    let source = Instance::new("pg-place-src");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice", "bob", "dave"]);
    let good = source.root.join("good.picsou-archive");
    export_sqlite(&source, &good).await;

    let db = fresh_database().await;
    let pool = connect(&db).await;
    seed_pg_user(&pool, "carol").await;
    let target = Instance::new("pg-place-dst");
    target.write_secrets(TARGET_KEY);
    // A file where the backup directory must go: the old key cannot be moved aside, which
    // happens after every row was loaded, checked, and the sequences were moved.
    std::fs::write(target.root.join("backups"), b"in the way").expect("block backups");

    let err = import_pg(&good, &db, true, &target)
        .await
        .expect_err("the key cannot be moved aside");
    assert!(
        matches!(
            &err,
            ArchiveError::Io { context, .. } if *context == "cannot create the backup directory"
        ),
        "{err}"
    );
    assert_eq!(pg_usernames(&pool).await, ["carol"]);
    assert_eq!(std::fs::read(target.crypto_key()).expect("key"), TARGET_KEY);
    assert_eq!(
        next_member_id(&pool).await,
        2,
        "the sequences went back with the rows"
    );
}

#[tokio::test]
async fn a_commit_the_server_rejects_is_a_known_rollback_that_restores_the_keys() {
    let source = Instance::new("pg-commit-src");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let good = source.root.join("good.picsou-archive");
    export_sqlite(&source, &good).await;

    let db = fresh_database().await;
    let pool = connect(&db).await;
    seed_pg_user(&pool, "carol").await;
    // A deferred constraint trigger fires at COMMIT, after the keys were placed.
    sqlx::raw_sql(
        "CREATE FUNCTION reject_at_commit() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN RAISE EXCEPTION 'rejected at commit'; END $$; \
         CREATE CONSTRAINT TRIGGER reject_at_commit AFTER INSERT ON app_user \
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION reject_at_commit()",
    )
    .execute(&pool)
    .await
    .expect("install the deferred trigger");
    let target = Instance::new("pg-commit-dst");
    target.write_secrets(TARGET_KEY);

    let err = import_pg(&good, &db, true, &target)
        .await
        .expect_err("the server rejects the commit");
    assert!(
        matches!(&err, ArchiveError::Import { table, .. } if table == "<commit>"),
        "{err}"
    );
    assert_eq!(pg_usernames(&pool).await, ["carol"]);
    assert_eq!(
        std::fs::read(target.crypto_key()).expect("the old key is back"),
        TARGET_KEY
    );
    assert!(backups(&target).is_empty());
    assert_eq!(next_member_id(&pool).await, 2);
}

#[tokio::test]
async fn a_table_outside_the_archive_that_inherits_from_one_keeps_its_rows() {
    let source = Instance::new("pg-inherit-src");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let good = source.root.join("good.picsou-archive");
    export_sqlite(&source, &good).await;

    let db = fresh_database().await;
    let pool = connect(&db).await;
    seed_pg_user(&pool, "carol").await;
    sqlx::raw_sql(
        "CREATE SCHEMA extra; \
         CREATE TABLE extra.member_audit () INHERITS (public.family_member); \
         INSERT INTO extra.member_audit (display_name) VALUES ('kept')",
    )
    .execute(&pool)
    .await
    .expect("a child table outside public");
    let target = Instance::new("pg-inherit-dst");
    target.write_secrets(TARGET_KEY);

    import_pg(&good, &db, true, &target)
        .await
        .expect("the import succeeds");
    assert_eq!(pg_usernames(&pool).await, ["alice"]);
    let kept: Vec<String> =
        sqlx::query_scalar("SELECT display_name FROM extra.member_audit ORDER BY 1")
            .fetch_all(&pool)
            .await
            .expect("the child rows");
    assert_eq!(kept, ["kept"]);
    let members: Vec<String> =
        sqlx::query_scalar("SELECT display_name FROM ONLY public.family_member ORDER BY 1")
            .fetch_all(&pool)
            .await
            .expect("the parent rows");
    assert_eq!(members, ["alice"]);
}

#[tokio::test]
async fn a_look_alike_schema_on_the_search_path_does_not_capture_the_load() {
    let source = Instance::new("pg-path-src");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    SqliteDb::open(&source.db())
        .expect("open")
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO account (name, member_id, is_manual, created_at) \
                 VALUES ('main', 1, 1, '2026-01-02T03:04:05.000000Z')",
                [],
            )?;
            Ok(())
        })
        .expect("seed an account");
    let out = source.root.join("out.picsou-archive");
    export_sqlite(&source, &out).await;

    let db = fresh_database().await;
    let pool = connect(&db).await;
    // The default `search_path` is `"$user", public` and the user is `picsou`: this schema comes
    // first, with an enum of the same name as the column's type of `account.type`.
    sqlx::raw_sql("CREATE SCHEMA picsou; CREATE TYPE picsou.account_type AS ENUM ('LOOK_ALIKE')")
        .execute(&pool)
        .await
        .expect("create the look-alike");
    let target = Instance::new("pg-path-dst");

    import_pg(&out, &db, false, &target)
        .await
        .expect("the load casts to the public enum");
    let kind: String = sqlx::query_scalar("SELECT type::text FROM account")
        .fetch_one(&pool)
        .await
        .expect("account type");
    assert_ne!(kind, "LOOK_ALIKE");
}

#[tokio::test]
async fn a_postgres_import_waits_for_the_import_lock_and_releases_it() {
    let source = Instance::new("pg-lock-src");
    source.write_secrets(CRYPTO_KEY);
    source.seed_sqlite(&["alice"]);
    let good = source.root.join("good.picsou-archive");
    export_sqlite(&source, &good).await;

    let db = fresh_database().await;
    let pool = connect(&db).await;
    let target = Instance::new("pg-lock-dst");
    target.write_secrets(TARGET_KEY);

    let mut holder = pool.acquire().await.expect("a connection");
    sqlx::query("SELECT pg_advisory_lock($1)")
        .bind(archive::ARCHIVE_IMPORT_LOCK)
        .execute(&mut *holder)
        .await
        .expect("hold the import lock");

    let import = import_pg(&good, &db, false, &target);
    tokio::pin!(import);
    let queued = async {
        wait_for_advisory_waiter(&pool, archive::ARCHIVE_IMPORT_LOCK).await;
        assert_eq!(pg_usernames(&pool).await, Vec::<String>::new());
    };
    tokio::select! {
        done = &mut import => panic!("the import must wait for the held lock: {done:?}"),
        () = queued => {}
    }

    sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(archive::ARCHIVE_IMPORT_LOCK)
        .execute(&mut *holder)
        .await
        .expect("release the import lock");
    import.await.expect("the import goes on once released");
    assert_eq!(pg_usernames(&pool).await, ["alice"]);

    let free: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
        .bind(archive::ARCHIVE_IMPORT_LOCK)
        .fetch_one(&mut *holder)
        .await
        .expect("try the lock");
    assert!(free, "a finished import leaves no lock behind");
}
