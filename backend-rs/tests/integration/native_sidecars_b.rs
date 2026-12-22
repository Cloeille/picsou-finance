//! Integration tests for Phase 3B native sidecars (Natixis Interépargne, BoursoBank, Linxea).

mod bourso;
mod linxea;
mod natixis;

/// Report where a synthetic fixture leaked without copying other captured values into CI.
#[track_caller]
fn assert_log_excludes(log: &str, fixture: &str) {
    if let Some(offset) = log.find(fixture) {
        let line = log[..offset].split('\n').count();
        panic!("captured line {line} contains forbidden fixture {fixture:?}");
    }
}
