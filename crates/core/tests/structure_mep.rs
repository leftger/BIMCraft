// A test target of its own: the workspace's lints allow these in `#[cfg(test)]` modules, as `clippy.toml` says, but a test
// crate has no such module, so it says so here (`crates/core/tests/ui_labels.rs` does the same).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "structure_mep/component_preparation.rs"]
mod component_preparation;
#[path = "structure_mep/electrical_tests.rs"]
mod electrical_tests;
#[path = "structure_mep/industrial_doors.rs"]
mod industrial_doors;
#[path = "structure_mep/reinforce_tests.rs"]
mod reinforce_tests;
#[path = "structure_mep/roof_overhang.rs"]
mod roof_overhang;
#[path = "structure_mep/scan_framing.rs"]
mod scan_framing;
#[path = "structure_mep/steel_profiles.rs"]
mod steel_profiles;
#[path = "structure_mep/timber_framing.rs"]
mod timber_framing;
