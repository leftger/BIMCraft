// A test target of its own: the workspace's lints allow these in `#[cfg(test)]` modules, as `clippy.toml` says, but a test
// crate has no such module, so it says so here (`crates/core/tests/ui_labels.rs` does the same).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "sheets/sheet_custom_paper.rs"]
mod sheet_custom_paper;
#[path = "sheets/sheet_fit.rs"]
mod sheet_fit;
#[path = "sheets/sheet_orientation.rs"]
mod sheet_orientation;
#[path = "sheets/sheet_paper.rs"]
mod sheet_paper;
#[path = "sheets/sheet_title_block.rs"]
mod sheet_title_block;
#[path = "sheets/sheet_title_fitting.rs"]
mod sheet_title_fitting;
