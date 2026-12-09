// A test target of its own: the workspace's lints allow these in `#[cfg(test)]` modules, as `clippy.toml` says, but a test
// crate has no such module, so it says so here (`crates/core/tests/ui_labels.rs` does the same).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "views_io/align_tests.rs"]
mod align_tests;
#[path = "views_io/assets_tests.rs"]
mod assets_tests;
#[path = "views_io/autosave_tests.rs"]
mod autosave_tests;
#[path = "views_io/background_tests.rs"]
mod background_tests;
#[path = "views_io/ceiling_plan_tests.rs"]
mod ceiling_plan_tests;
#[path = "views_io/connector_tests.rs"]
mod connector_tests;
#[path = "views_io/coordinates_tests.rs"]
mod coordinates_tests;
#[path = "views_io/dry_run_tests.rs"]
mod dry_run_tests;
#[path = "views_io/flip_tests.rs"]
mod flip_tests;
#[path = "views_io/georef_tests.rs"]
mod georef_tests;
#[path = "views_io/ifc_generic_tests.rs"]
mod ifc_generic_tests;
#[path = "views_io/image_tests.rs"]
mod image_tests;
#[path = "views_io/lifecycle_tests.rs"]
mod lifecycle_tests;
#[path = "views_io/link_dims_tests.rs"]
mod link_dims_tests;
#[path = "views_io/links_tests.rs"]
mod links_tests;
#[path = "views_io/mesh_in_tests.rs"]
mod mesh_in_tests;
#[path = "views_io/network_tests.rs"]
mod network_tests;
#[path = "views_io/panel_tests.rs"]
mod panel_tests;
#[path = "views_io/project_info_tests.rs"]
mod project_info_tests;
#[path = "views_io/pset_tests.rs"]
mod pset_tests;
#[path = "views_io/publish_tests.rs"]
mod publish_tests;
#[path = "views_io/purge_tests.rs"]
mod purge_tests;
#[path = "views_io/relevel_tests.rs"]
mod relevel_tests;
#[path = "views_io/scene_memory_tests.rs"]
mod scene_memory_tests;
#[path = "views_io/section_box_tests.rs"]
mod section_box_tests;
#[path = "views_io/section_dimension_tests.rs"]
mod section_dimension_tests;
#[path = "views_io/takeoff_tests.rs"]
mod takeoff_tests;
#[path = "views_io/text_tests.rs"]
mod text_tests;
#[path = "views_io/title_favorites_tests.rs"]
mod title_favorites_tests;
#[path = "views_io/titleblock_logos_tests.rs"]
mod titleblock_logos_tests;
#[path = "views_io/titleblock_tests.rs"]
mod titleblock_tests;
#[path = "views_io/underlay_tests.rs"]
mod underlay_tests;
#[path = "views_io/vertical_tools_tests.rs"]
mod vertical_tools_tests;
#[path = "views_io/work_plane_dialog_tests.rs"]
mod work_plane_dialog_tests;
#[path = "views_io/workplane_tests.rs"]
mod workplane_tests;
