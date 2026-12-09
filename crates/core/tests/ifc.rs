// A test target of its own: the workspace's lints allow these in `#[cfg(test)]` modules, as `clippy.toml` says, but a test
// crate has no such module, so it says so here (`crates/core/tests/ui_labels.rs` does the same).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "ifc/ifc_grids.rs"]
mod ifc_grids;
#[path = "ifc/ifc_supplementary_quantities.rs"]
mod ifc_supplementary_quantities;
#[path = "ifc/ifc_wall_authoring.rs"]
mod ifc_wall_authoring;
