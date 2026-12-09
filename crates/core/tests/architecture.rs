// A test target of its own: the workspace's lints allow these in `#[cfg(test)]` modules, as `clippy.toml` says, but a test
// crate has no such module, so it says so here (`crates/core/tests/ui_labels.rs` does the same).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "architecture/imported_shape_tests.rs"]
mod imported_shape_tests;
#[path = "architecture/opening_subcategory_tests.rs"]
mod opening_subcategory_tests;
#[path = "architecture/raised_wall_room_tests.rs"]
mod raised_wall_room_tests;
#[path = "architecture/room_area_tests.rs"]
mod room_area_tests;
#[path = "architecture/room_bounds_tests.rs"]
mod room_bounds_tests;
#[path = "architecture/room_finish_tests.rs"]
mod room_finish_tests;
#[path = "architecture/room_freeze_tests.rs"]
mod room_freeze_tests;
#[path = "architecture/room_height_tests.rs"]
mod room_height_tests;
#[path = "architecture/room_of_tests.rs"]
mod room_of_tests;
#[path = "architecture/wall_mitre_tests.rs"]
mod wall_mitre_tests;
