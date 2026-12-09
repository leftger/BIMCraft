// A test target of its own: the workspace's lints allow these in `#[cfg(test)]` modules, as `clippy.toml` says, but a test
// crate has no such module, so it says so here (`crates/core/tests/ui_labels.rs` does the same).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "model/bounds_cache.rs"]
mod bounds_cache;
#[path = "model/compound_corner.rs"]
mod compound_corner;
#[path = "model/family_overwrite.rs"]
mod family_overwrite;
#[path = "model/grid_types.rs"]
mod grid_types;
#[path = "model/primitive_fragments.rs"]
mod primitive_fragments;
#[path = "model/property.rs"]
mod property;
#[path = "model/property_boundaries.rs"]
mod property_boundaries;
#[path = "model/revision_metadata.rs"]
mod revision_metadata;
#[path = "model/select_instances.rs"]
mod select_instances;
#[path = "model/separator_wall_end.rs"]
mod separator_wall_end;
#[path = "model/spatial_cache.rs"]
mod spatial_cache;
#[path = "model/spatial_element_query.rs"]
mod spatial_element_query;
