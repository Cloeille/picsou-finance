//! The single integration-test binary. Each module has its own file; a track adds tests to its
//! file only.

/// Held by every test that captures logs: two scoped `tracing` subscribers at once race the
/// global callsite cache, and a capture can then come back empty.
pub static LOG_CAPTURE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

mod accounts;
mod admin;
mod ai;
mod archive;
mod archive_api;
mod budget;
mod connectors;
mod db_dual_engine;
mod family;
mod foundation;
mod identity;
mod jobs;
mod ledger;
mod market;
mod mcp;
mod native_sidecars_a;
mod native_sidecars_b;
mod sqlite_foundation;
mod sync;
mod transfer;
mod wealth;
mod writer_free;
