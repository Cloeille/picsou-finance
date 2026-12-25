//! The snapshot contract, version 1: what a source outside Picsou read of a member's accounts,
//! in one JSON document, its checks, and who may send it.
//!
//! A snapshot here is the whole reading of a source, not a `balance_snapshot` row
//! (`ledger::snapshots`). A script, an external connector or a connector written in the backend
//! all send the same document through the same [`validate`], which gives back the only value
//! a write accepts.

pub mod model;
pub mod source;
pub mod validate;

pub use model::{Amount, Snapshot, SnapshotAccount, SnapshotHolding};
pub use source::{ExternalSource, Target};
pub use validate::{Checked, CheckedAccount, Refusal, validate};

/// The version a snapshot must name. A change that breaks a sender raises it.
pub const CONTRACT_VERSION: u32 = 1;
/// Raised by each field or value added within the version: a sender that has seen it in an
/// answer knows which fields this Picsou reads, since an unknown one is refused.
pub const REVISION: u32 = 1;
/// Version 1 is experimental: while this is true the contract may change between two releases
/// with no transition period, and `contractVersion` stays 1
/// (docs/features/snapshot-contract.md, "Experimental").
pub const EXPERIMENTAL: bool = true;
