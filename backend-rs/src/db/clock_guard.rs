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

/// Where a scan sits relative to Rust string literals and block comments (nesting depth); carried from one
/// physical line to the next.
#[derive(Clone, Copy, PartialEq)]
enum Lit {
    Code,
    Str,
    Raw(usize),
    Block(usize),
}

/// Walks one physical line from `state`. Returns, per byte, whether it is inside a string literal,
/// plus the state at the end of the line (a literal can continue onto the next line).
fn scan_line(line: &str, mut state: Lit) -> (Vec<bool>, Lit) {
    let b = line.as_bytes();
    let mut inside = vec![false; b.len()];
    let mut i = 0;
    while i < b.len() {
        match state {
            Lit::Code => {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
                    break;
                } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    state = Lit::Block(1);
                    i += 1;
                } else if b[i] == b'"' {
                    state = Lit::Str;
                } else if b[i] == b'\''
                    && b.get(i + 1) == Some(&b'"')
                    && b.get(i + 2) == Some(&b'\'')
                {
                    i += 2;
                } else if b[i] == b'\''
                    && b.get(i + 1) == Some(&b'\\')
                    && b.get(i + 2) == Some(&b'"')
                    && b.get(i + 3) == Some(&b'\'')
                {
                    i += 3;
                } else if b[i] == b'r'
                    && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
                {
                    let hashes = b[i + 1..].iter().take_while(|&&c| c == b'#').count();
                    if b.get(i + 1 + hashes) == Some(&b'"') {
                        state = Lit::Raw(hashes);
                        i += 1 + hashes;
                    }
                }
            }
            Lit::Str => {
                inside[i] = true;
                if b[i] == b'\\' {
                    i += 1;
                    if i < b.len() {
                        inside[i] = true;
                    }
                } else if b[i] == b'"' {
                    inside[i] = false;
                    state = Lit::Code;
                }
            }
            Lit::Raw(hashes) => {
                inside[i] = true;
                if b[i] == b'"' && b[i + 1..].iter().take_while(|&&c| c == b'#').count() >= hashes {
                    inside[i] = false;
                    state = Lit::Code;
                    i += hashes;
                }
            }
            Lit::Block(depth) => {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    state = Lit::Block(depth + 1);
                    i += 1;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    state = if depth == 1 {
                        Lit::Code
                    } else {
                        Lit::Block(depth - 1)
                    };
                    i += 1;
                }
            }
        }
        i += 1;
    }
    (inside, state)
}

/// A bare `now()` in any letter case (not `.now()`, `Utc::now()` or `fn now()`) that reads as SQL: it sits
/// inside a string literal (possibly opened on an earlier line), or its line holds a SQL keyword or a string
/// quote, or it follows an `=` as in `updated_at = now()`.
fn is_sql_now(line: &str, inside: &[bool]) -> bool {
    line.to_ascii_lowercase()
        .match_indices(NEEDLE)
        .any(|(at, _)| {
            let before = line[..at].trim_end();
            let bare = !line[..at]
                .ends_with(|c: char| c == '.' || c == ':' || c == '_' || c.is_alphanumeric());
            bare && (inside[at]
                || has_sql_word(line)
                || line.contains('"')
                || before.ends_with('='))
        })
}

/// The 1-based line numbers and text of every line of `text` that holds a database-side clock call.
fn sql_now_lines(text: &str) -> Vec<(usize, &str)> {
    let mut state = Lit::Code;
    let mut hits = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let (inside, next) = scan_line(line, state);
        state = next;
        if is_sql_now(line, &inside) {
            hits.push((i + 1, line));
        }
    }
    hits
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
        for (line_no, line) in sql_now_lines(&text) {
            offenders.push(format!("{rel}:{line_no}: {}", line.trim()));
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
    let flagged = |text: &str| !sql_now_lines(text).is_empty();
    let sql = ["UPDATE t SET updated_at = ", NEEDLE, " WHERE id = $1"].concat();
    let continuation = [
        "         last_used_step = NULL, updated_at = ",
        NEEDLE,
        " \\",
    ]
    .concat();
    let quoted_tail = ["    enrolled_at = NULL, updated_at = ", NEEDLE, "\","].concat();
    assert!(flagged(&sql));
    assert!(flagged(&continuation));
    assert!(flagged(&quoted_tail));
    let upper = [
        "UPDATE t SET updated_at = ",
        &NEEDLE.to_ascii_uppercase(),
        " WHERE id = $1",
    ]
    .concat();
    let mixed = ["VALUES ($1, ", &NEEDLE.replace('n', "N"), ", $2)"].concat();
    assert!(flagged(&upper));
    assert!(flagged(&mixed));
    for rust in [
        ["let at = state.clock.", NEEDLE, ";"].concat(),
        ["let at = chrono::Utc::", NEEDLE, ";"].concat(),
        ["fn ", NEEDLE, " -> u8 {"].concat(),
        ["assert_eq!(f(", NEEDLE, ", max), 1);"].concat(),
        ["let at = state.clock.", &NEEDLE.to_ascii_uppercase(), ";"].concat(),
    ] {
        assert!(!flagged(&rust), "{rust}");
    }
}

#[test]
fn the_detector_keeps_sql_context_across_continuation_lines() {
    let insert = [
        "sqlx::query(\"INSERT INTO t (id, created_at, label) \\\n",
        "               VALUES ($1, \\\n",
        "                       ",
        NEEDLE,
        ", \\\n",
        "                       $2)\")\n",
    ]
    .concat();
    assert_eq!(
        sql_now_lines(&insert),
        [(3, insert.lines().nth(2).unwrap())]
    );

    let raw = ["let q = r#\"\n  INSERT INTO t\n  ", NEEDLE, "\n\"#;\n"].concat();
    assert_eq!(sql_now_lines(&raw).len(), 1);

    let after_literal = [
        "let q = \"SELECT 1 \\\n  FROM t\";\n",
        "let c = '\"';\n",
        "f(",
        NEEDLE,
        ", max);\n",
    ]
    .concat();
    assert_eq!(sql_now_lines(&after_literal), []);

    let after_comment = [
        "/* A \" character /* nested \" */ is allowed here.\n",
        "   still a comment \" */\n",
        "f(",
        NEEDLE,
        ", max);\n",
    ]
    .concat();
    assert_eq!(sql_now_lines(&after_comment), []);

    let sql_after_comment = [
        "/* \" */ let q = \"UPDATE t SET at = \\\n  ",
        NEEDLE,
        "\";\n",
    ]
    .concat();
    assert_eq!(sql_now_lines(&sql_after_comment).len(), 1);
}
