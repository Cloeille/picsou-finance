//! Connectors that live outside this repository (#1264): declared by the operator, described by
//! a manifest their sidecar serves, and speaking the snapshot contract (`connectors::snapshot`).
//! No third-party code runs here: a manifest is data, and a connector is an HTTP service Picsou
//! calls with a key of its own.

pub mod connection;
pub mod manifest;
pub mod registry;
mod shown;
pub mod sync;

pub use manifest::Manifest;
pub use registry::{ManifestState, Registry};

use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    routes
        .get("/api/admin/external-connectors", registry::admin_list)
        .delete(
            "/api/admin/external-connectors/{id}/sessions",
            registry::admin_forget,
        );
    connection::register(routes);
    sync::register(routes);
}
