use std::path::Path;

/// Files allowed to read the system clock, with the reason. Everything else takes "now" from the
/// injected `Clock` (`state.clock`), so a test can fix the date and none depends on today.
const ALLOWED: &[&str] = &[
    // The one SystemClock implementation.
    "src/clock.rs",
    // The test harness builds the clocks.
    "src/testing/",
    // reqwest's CookieStore::set_cookies takes no clock: cookie expiry of the Boursorama session.
    "src/native_sidecars/bourso/cookies.rs",
    // Last-resort "today" when neither the caller nor the config passes one.
    "src/native_sidecars/bourso/mod.rs",
    // Drops a Set-Cookie whose Expires is already past, in the native sidecars' HTTP session.
    "src/native_sidecars/common.rs",
    // HTTP Expires header of the static assets: a caching hint, not app data.
    "src/http/spa.rs",
    // Seeds a FixedClock in its own tests.
    "src/http/rate_limit.rs",
    // SQLite's now() SQL function, which PostgreSQL provides natively.
    "src/db/sqlite/mod.rs",
];

fn scan(dir: &Path, hits: &mut Vec<String>) {
    let now = regex::Regex::new(r"\b(Utc|Local)::now\(\)|\bSystemTime::now\(\)").unwrap();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(&path, hits);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let relative = path
                .strip_prefix(env!("CARGO_MANIFEST_DIR"))
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if ALLOWED
                .iter()
                .any(|allowed| relative == *allowed || (allowed.ends_with('/') && relative.starts_with(allowed)))
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (n, line) in text.lines().enumerate() {
                if now.is_match(line) && !line.trim_start().starts_with("//") {
                    hits.push(format!("{relative}:{}: {}", n + 1, line.trim()));
                }
            }
        }
    }
}

#[test]
fn the_system_clock_is_read_only_through_the_clock() {
    let mut hits = Vec::new();
    scan(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut hits);
    assert!(
        hits.is_empty(),
        "system clock read outside the allow-list (take state.clock instead):\n{}",
        hits.join("\n")
    );
}
