//! BIMCraft core: the building model, the command engine every front end drives, plan views
//! rendered to SVG and PNG, sections, elevations, the 3D view, sheets printed to PDF, schedules
//! and IFC4 export. Nothing here knows about a UI.

pub mod adaptive;
pub mod align;
pub mod alignment;
pub mod assets;
pub mod autosave;
pub mod background_grid;
pub mod bath;
mod bcf;
pub mod bima;
pub mod bimc;
pub mod bounds;
pub mod bridge;
pub mod building_demand;
pub mod cad;
#[cfg(test)]
mod cad_tests;
mod carrier_fill;
mod clash;
pub mod classification;
pub mod clipboard;
pub mod cmd_helpers;
pub use bimcraft_cloud as cloud;
pub mod codes;
mod commands;
mod component_geometry;
pub mod conduit;
mod constraints;
pub mod coordinates;
pub mod cowork;
#[cfg(test)]
mod cowork_tests;
pub mod crosscheck;
pub use bimcraft_geo::crs;
mod csg;
pub mod curtain;
pub mod curves;
pub mod demand;
pub mod derived;
pub mod dims;
pub mod dims3d;
mod doors;
pub mod dps;
pub mod dr;
pub mod drainage;
pub mod draw;
pub mod drawing_plane;
pub use bimcraft_dxf as dxf;
#[cfg(test)]
mod eberick_tests;
pub mod electrical;
pub mod elevation;
pub mod elevation_types;
pub mod engine;
pub mod entrance;
pub mod export;
#[cfg(test)]
mod export_tests;
pub mod falls;
pub mod family;
#[cfg(test)]
mod family_options_tests;
#[cfg(test)]
mod family_sketch_tests;
pub mod favorites;
#[cfg(test)]
mod file_extension_tests;
pub mod files;
pub mod fills;
mod fixtures;
mod font;
pub mod framing;
#[cfg(test)]
mod framing_floor_output_tests;
#[cfg(test)]
mod framing_output_tests;
#[cfg(test)]
mod framing_roof_hunt2_tests;
#[cfg(test)]
mod framing_roof_output_tests;
#[cfg(test)]
mod framing_roof_tests;
pub use bimcraft_geom as geom;
pub mod gltf;
pub mod glue;
pub mod graphics;
pub mod grids;
pub mod groups;
pub mod handles;
pub mod headings;
pub mod hosting;
pub mod hydrant;
pub mod ids;
pub mod ifc;
#[cfg(test)]
mod ifc_colour_tests;
#[cfg(test)]
mod ifc_exact_tests;
#[cfg(test)]
mod ifc_member_tests;
pub mod import;
pub mod imported;
pub mod inquiry;
pub mod insert;
pub mod language;
pub mod lenient;
pub mod library;
pub mod lines;
pub mod link;
pub mod loads;
pub mod massing;
pub mod materials;
pub mod memory;
pub use bimcraft_mesh_in as mesh_in;
pub mod model;
pub mod nbr5410;
pub mod network;
pub mod ods;
#[cfg(test)]
mod oracle_tests;
pub mod paint;
pub mod panel_schedule;
pub mod parameters;
pub mod pat;
pub mod pdf;
pub use bimcraft_pdf_in as pdf_in;
pub mod pen;
pub mod phasing;
pub use bimcraft_geo::places;
pub mod plumbing;
pub mod printset;
pub mod progress;
pub mod project_info;
pub mod publish;
pub mod quantities;
pub mod railings;
pub mod ral;
pub mod ramps;
pub mod rebar;
pub mod rebar_detail;
#[cfg(test)]
mod rebar_detail_tests;
pub mod rehost;
pub mod reinforce;
pub mod relevel;
pub mod render;
pub mod reservoir;
pub mod rooms;
#[cfg(test)]
mod run_join_tests;
pub mod runs;
pub mod sample;
pub mod scale;
#[cfg(test)]
mod scale_tests;
pub mod schedule;
pub mod selection;
#[cfg(test)]
mod shape_tests;
pub mod shared;
pub mod shared_parameters;
pub mod sheet;
pub mod shortcuts;
pub mod site;
pub use bimcraft_geom::skeleton;
pub mod sketch;
pub mod snap;
pub mod spots;
pub mod stairs;
pub mod standards;
pub mod step;
pub mod storm;
pub mod styles;
pub mod symbol_set;
pub mod table;
#[cfg(test)]
mod table_tests;
pub mod takeoff;
pub mod text;
pub use bimcraft_texture as texture;
mod timber;
pub mod title_starters;
pub mod titleblock;
pub mod triad;
pub mod triangulation;
pub mod underlay;
// Units and the signs a length is written with, which every project keeps as it shows them (`crates/units`):
// a leaf, so the model, the commands and the desktop can share them without the rest of the core.
pub use bimcraft_units as units;
pub mod view3d;
pub mod view_range;
pub mod walls;
pub mod water;
pub mod workplane;
pub mod world;
pub use bimcraft_office::xlsx;

pub use commands::{
    command_of, element_json, element_json_with, floor_outline, floor_outline_faces, floor_outline_faces_of, floor_outline_only,
    opening_of, roof_footprint, run_category_of, runs_of, stood_of,
};

#[cfg(test)]
mod dimension_edit_tests;
#[cfg(test)]
mod dimension_tests;
#[cfg(test)]
mod line_tests;
#[cfg(test)]
mod panel_schedule_tests;
pub mod steel;
pub mod survey;
#[cfg(test)]
mod tests;

pub mod profiles;

#[cfg(test)]
mod camera_view_tests;
#[cfg(test)]
mod circuit_tests;
#[cfg(test)]
mod clash_tests;
#[cfg(test)]
mod clipboard_tests;
#[cfg(test)]
mod cloud_tests;
#[cfg(test)]
mod component_dims_tests;
#[cfg(test)]
mod coordinates_io_tests;
#[cfg(test)]
mod curtain_grid_tests;
#[cfg(test)]
mod curtain_shape_tests;
#[cfg(test)]
mod curtain_tests;
#[cfg(test)]
mod detail_tests;
#[cfg(test)]
mod face_host_tests;
#[cfg(test)]
mod face_void_tests;
#[cfg(test)]
mod family_angle_tests;
#[cfg(test)]
mod family_blend_tests;
#[cfg(test)]
mod family_pivot_tests;
#[cfg(test)]
mod family_plane_tests;
#[cfg(test)]
mod family_sketch_lock_tests;
#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod formula_visibility_tests;
#[cfg(test)]
mod framing_edit_tests;
#[cfg(test)]
mod framing_floor_hunt_tests;
#[cfg(test)]
mod framing_floor_tests;
#[cfg(test)]
mod framing_roof_hunt_tests;
#[cfg(test)]
mod framing_tests;
#[cfg(test)]
mod glue_tests;
#[cfg(test)]
mod host_void_tests;
#[cfg(test)]
mod ifc_geometry_tests;
#[cfg(test)]
mod macro_files_tests;
#[cfg(test)]
mod material_tests;
#[cfg(test)]
mod mep_tests;
#[cfg(test)]
mod ods_catalogue_tests;
pub use bimcraft_office::odt;
#[cfg(test)]
mod odt_tests;
#[cfg(test)]
mod openings_past_top_tests;
#[cfg(test)]
mod origin_tests;
#[cfg(test)]
mod plan_view_tests;
#[cfg(test)]
mod profile_tests;
#[cfg(test)]
mod quantities_tests;
#[cfg(test)]
mod read_only_tests;
#[cfg(test)]
mod rebar_tests;
#[cfg(test)]
mod rehost_tests;
#[cfg(test)]
mod renovation_tests;
#[cfg(test)]
mod roof_slopes_tests;
#[cfg(test)]
mod shared_parameter_tests;
#[cfg(test)]
mod spot_coordinate_tests;
pub mod standard_colors;
#[cfg(test)]
mod steel_tests;
#[cfg(test)]
mod structure_tests;
mod sun;
#[cfg(test)]
mod survey_tests;
#[cfg(test)]
mod units_tests;
#[cfg(test)]
mod view_range_tests;
#[cfg(test)]
mod wall_top_offset_tests;
#[cfg(test)]
mod work_plane_tests;
