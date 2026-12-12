//! Backend Linxea connector.
//!
//! Contract validation and persistence (`write`) lands first; routes, sync orchestration, and
//! unattended re-login follow in the next PR.

pub mod write;
