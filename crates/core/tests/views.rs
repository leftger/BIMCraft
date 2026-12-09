// A test target of its own: the workspace's lints allow these in `#[cfg(test)]` modules, as `clippy.toml` says, but a test
// crate has no such module, so it says so here (`crates/core/tests/ui_labels.rs` does the same).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "views/drawing_lettering.rs"]
mod drawing_lettering;
#[path = "views/duplicate_elevation_view.rs"]
mod duplicate_elevation_view;
#[path = "views/duplicate_section_view.rs"]
mod duplicate_section_view;
#[path = "views/north_arrow.rs"]
mod north_arrow;
#[path = "views/opening_elevation.rs"]
mod opening_elevation;
#[path = "views/opening_level.rs"]
mod opening_level;
#[path = "views/section_depth.rs"]
mod section_depth;
#[path = "views/view_references.rs"]
mod view_references;
#[path = "views/viewport_placement.rs"]
mod viewport_placement;
