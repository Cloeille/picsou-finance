//! The snapshot contract, version 1: what a source outside Picsou read of a member's accounts,
//! in one JSON document, and the one path that writes it.
//!
//! A snapshot here is the whole reading of a source, not a `balance_snapshot` row
//! (`ledger::snapshots`): the write turns it into accounts, their lines and the day's balance
//! point, through `sidecar::portfolio` as the built-in connectors do. The push hook
//! (`mcp::snapshot_hook`) is its first sender; a connector, in a sidecar or in the backend, sends
//! the same document through the same [`validate`] and [`write`].

pub mod classification;
pub mod history;
pub mod logo;
pub mod model;
pub mod operations;
pub mod source;
pub mod validate;
pub mod write;

pub use classification::LinesClassified;
pub use history::PointsWritten;
pub use logo::LogosWritten;
pub use model::{
    Amount, OperationType, Snapshot, SnapshotAccount, SnapshotHolding, SnapshotPoint,
    SnapshotTransaction, SnapshotWeight,
};
pub use operations::OperationsWritten;
pub use source::{ExternalSource, Target, source_of};
pub use validate::{Checked, CheckedAccount, CheckedSnapshot, Refusal, validate};
pub use write::{Outcome, Written, rate_needs, write};

/// The version a snapshot must name. A change that breaks a sender raises it.
pub const CONTRACT_VERSION: u32 = 1;
/// Raised by each field or value added within the version: a sender that has seen it in an
/// answer knows which fields this Picsou reads, since an unknown one is refused.
pub const REVISION: u32 = 5;
/// Version 1 is experimental: while this is true the contract may change between two releases
/// with no transition period, and `contractVersion` stays 1
/// (docs/features/snapshot-contract.md, "Experimental"). An answer says so to its sender.
pub const EXPERIMENTAL: bool = true;
