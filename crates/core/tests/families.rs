// A test target of its own: the workspace's lints allow these in `#[cfg(test)]` modules, as `clippy.toml` says, but a test
// crate has no such module, so it says so here (`crates/core/tests/ui_labels.rs` does the same).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "families/classification_tests.rs"]
mod classification_tests;
#[path = "families/family_clipboard_tests.rs"]
mod family_clipboard_tests;
#[path = "families/family_constraint_tests.rs"]
mod family_constraint_tests;
#[path = "families/family_nested_tests.rs"]
mod family_nested_tests;
#[path = "families/family_parameter_tests.rs"]
mod family_parameter_tests;
#[path = "families/family_purge_tests.rs"]
mod family_purge_tests;
#[path = "families/family_section_tests.rs"]
mod family_section_tests;
#[path = "families/family_transform_tests.rs"]
mod family_transform_tests;
#[path = "families/family_visibility_tests.rs"]
mod family_visibility_tests;
#[path = "families/parameter_tests.rs"]
mod parameter_tests;
