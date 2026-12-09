// A test target of its own: the workspace's lints allow these in `#[cfg(test)]` modules, as `clippy.toml` says, but a test
// crate has no such module, so it says so here (`crates/core/tests/ui_labels.rs` does the same).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "meta/agent_docs.rs"]
mod agent_docs;
#[path = "meta/script_references.rs"]
mod script_references;
#[path = "meta/solar_position.rs"]
mod solar_position;
#[path = "meta/ui_labels.rs"]
mod ui_labels;
