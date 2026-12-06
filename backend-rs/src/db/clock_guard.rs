//! Guard: application SQL must bind the injectable clock, never the database's own `now()`.
//!
//! A database-side `now()` ignores `FixedClock`, so timestamps written that way cannot be
//! tested and drift from every other clock-derived value.

use std::fs;
use std::path::{Path, PathBuf};

/// The function name searched for; built with `concat!` so this file never matches itself.
const NEEDLE: &str = concat!("no", "w()");
const SQL_WORDS: [&str; 5] = ["UPDATE", "INSERT", "SET", "VALUES", "WHERE"];

/// Paths (relative to `src/`) that legitimately talk to the database clock.
const ALLOWED: [&str; 3] = ["db/flyway.rs", "db/sqlite/", "db/clock_guard.rs"];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read src dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn has_sql_word(line: &str) -> bool {
    line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|word| SQL_WORDS.contains(&word))
}

/// A bare `now()` in any letter case (not `.now()`, `Utc::now()` or `fn now()`) on a line that reads as SQL: it
/// holds a SQL keyword or a string quote, or follows an `=` as in `updated_at = now()`.
fn is_sql_now(line: &str) -> bool {
    line.to_ascii_lowercase()
        .match_indices(NEEDLE)
        .any(|(at, _)| {
            let before = line[..at].trim_end();
            let bare = !line[..at]
                .ends_with(|c: char| c == '.' || c == ':' || c == '_' || c.is_alphanumeric());
            bare && (has_sql_word(line) || line.contains('"') || before.ends_with('='))
        })
}

#[test]
fn application_sql_binds_the_app_clock_instead_of_database_now() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(files.len() > 50, "walked too few files: {}", files.len());

    let mut offenders = Vec::new();
    for file in files {
        let rel = file
            .strip_prefix(&src)
            .expect("under src")
            .to_string_lossy()
            .replace('\\', "/");
        if ALLOWED.iter().any(|allowed| rel.starts_with(allowed)) {
            continue;
        }
        let text = fs::read_to_string(&file).expect("read source");
        for (i, line) in text.lines().enumerate() {
            if is_sql_now(line) {
                offenders.push(format!("{rel}:{}: {}", i + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "SQL must bind state.clock.now() instead of the database clock:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_detector_flags_sql_and_ignores_rust_calls() {
    let sql = ["UPDATE t SET updated_at = ", NEEDLE, " WHERE id = $1"].concat();
    let continuation = [
        "         last_used_step = NULL, updated_at = ",
        NEEDLE,
        " \\",
    ]
    .concat();
    let quoted_tail = ["    enrolled_at = NULL, updated_at = ", NEEDLE, "\","].concat();
    assert!(is_sql_now(&sql));
    assert!(is_sql_now(&continuation));
    assert!(is_sql_now(&quoted_tail));
    let upper = [
        "UPDATE t SET updated_at = ",
        &NEEDLE.to_ascii_uppercase(),
        " WHERE id = $1",
    ]
    .concat();
    let mixed = ["VALUES ($1, ", &NEEDLE.replace('n', "N"), ", $2)"].concat();
    assert!(is_sql_now(&upper));
    assert!(is_sql_now(&mixed));
    for rust in [
        ["let at = state.clock.", NEEDLE, ";"].concat(),
        ["let at = chrono::Utc::", NEEDLE, ";"].concat(),
        ["fn ", NEEDLE, " -> u8 {"].concat(),
        ["assert_eq!(f(", NEEDLE, ", max), 1);"].concat(),
        ["let at = state.clock.", &NEEDLE.to_ascii_uppercase(), ";"].concat(),
    ] {
        assert!(!is_sql_now(&rust), "{rust}");
    }
}
