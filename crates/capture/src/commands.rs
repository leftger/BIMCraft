use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bimcraft_cloud::{self as cloud, Cloud, MAX_CLOUD_POINTS, MAX_CLOUDS};
use bimcraft_core::cad::{Cad, Colors, MAX_CADS, MAX_HELD};
use bimcraft_core::cmd_helpers::{
    Motion, bad, flag_or, id_opt, level_param, lift, mesh_colours, mesh_forms, mesh_origin, micron, num, only, point_opt, relocate, string,
    type_param,
};
use bimcraft_core::engine::{ExternalCommand, Session};
use bimcraft_core::family::{Category, Family, MAX_FORMS};
use bimcraft_core::model::{CadImport, Component, Element, Guid, Id, MAX_TEXT, Model, PointCloud, Shape, ShapePoint, Toposolid};
use bimcraft_geom::P2;
use bimcraft_i18n::ui_msg;
use bimcraft_mesh_in as mesh_in;
use serde_json::{Value, json};

use crate::{self as capture, CAPTURE_PREFIX, CaptureGroup, CaptureManifest, DEVIATION_PREFIX, DeviationOptions, OdmOptions};

type R = Result<Value, String>;

const DEFAULT_MAX_TERRAIN: usize = 1_500;
const DEFAULT_MAX_SAMPLES: usize = 200_000;

#[derive(Clone, Copy)]
struct Placement {
    level: Guid,
    at: P2,
    offset: f64,
    angle: f64,
}

#[derive(Clone, Copy)]
struct SeatParams {
    level: Guid,
    percentile: f64,
    margin: f64,
    cell: f64,
    keep_terrain: bool,
}

/// Helper: inserts a `Cad` and places it as a `CadImport` aligned at `(place.at, place.angle)` with `origin = (0, 0)`.
fn insert_capture_cad(
    c: &str,
    m: &mut Model,
    cad_name: String,
    source: &str,
    dxf_bytes: Vec<u8>,
    place: Placement,
) -> Result<(Id, Vec<[f64; 3]>), String> {
    if !m.cads.contains_key(&cad_name) && m.cads.len() >= MAX_CADS {
        return Err(bad(c, format!("the project already holds {MAX_CADS} CAD drawings")));
    }
    let held: usize = m.cads.values().map(Cad::len).sum();
    if held.saturating_add(dxf_bytes.len()) > MAX_HELD {
        return Err(bad(c, "importing this plan DXF would pass the project's CAD byte limit"));
    }
    let cad = Cad::new(source, None, dxf_bytes).map_err(|e| bad(c, e))?;
    let elevs = capture::extract_dxf_elevations(cad.dxf(), 1.0, place.at, place.angle, DEFAULT_MAX_TERRAIN);
    m.cads.insert(cad_name.clone(), cad);
    let id = m.insert(Element::CadImport(CadImport {
        cad: cad_name,
        level: place.level,
        at: place.at,
        origin: P2(0.0, 0.0),
        scale: 1.0,
        angle: place.angle,
        view: None,
        hidden: BTreeSet::new(),
        colors: Colors::Preserve,
    }));
    Ok((id, elevs))
}

/// Helper: inserts a `Cloud` and places it as a `PointCloud` at `place` preserving its world coordinates.
fn insert_capture_cloud(
    c: &str,
    m: &mut Model,
    cloud_name: String,
    source: &str,
    scan: cloud::Scan,
    place: Placement,
) -> Result<Id, String> {
    let existing_pts = m.clouds.get(&cloud_name).map_or(0, Cloud::len);
    let held_pts: usize = m.clouds.values().map(Cloud::len).sum::<usize>().saturating_sub(existing_pts);
    if !m.clouds.contains_key(&cloud_name) && m.clouds.len() >= MAX_CLOUDS {
        return Err(bad(c, format!("the project already holds {MAX_CLOUDS} point clouds")));
    }
    if held_pts.saturating_add(scan.points.len()) > MAX_CLOUD_POINTS {
        return Err(bad(c, format!("importing this point cloud would pass the {MAX_CLOUD_POINTS} point limit")));
    }
    let origin = scan.origin;
    let cloud = Cloud::new(source, scan).map_err(|e| bad(c, e))?;
    m.clouds.insert(cloud_name.clone(), cloud);
    let (sin, cos) = place.angle.to_radians().sin_cos();
    let placed_at = P2(place.at.0 + origin[0] * cos - origin[1] * sin, place.at.1 + origin[0] * sin + origin[1] * cos);
    let placed_offset = origin[2] - m.elevation(place.level) + place.offset;
    let id = m.insert(Element::PointCloud(PointCloud {
        cloud: cloud_name,
        level: place.level,
        at: placed_at,
        offset: placed_offset,
        angle: place.angle,
    }));
    Ok(id)
}

/// Helper: inserts a `Toposolid` from world-mm terrain points.
fn insert_capture_toposolid(
    m: &mut Model,
    name: String,
    type_name: String,
    level: Guid,
    offset: f64,
    terrain_points: &[[f64; 3]],
) -> Option<Id> {
    let boundary = capture::terrain_boundary(terrain_points, 250.0)?;
    let base = m.elevation(level) + offset;
    let points: Vec<ShapePoint> =
        terrain_points.iter().map(|&[x, y, z]| ShapePoint { at: P2(x, y), z: z - base, ..Default::default() }).collect();
    let solid = Toposolid {
        type_name,
        level,
        boundary,
        offset,
        shape: Shape { points, lines: Vec::new() },
        interval: 1000.0,
        pattern_origin: P2(0.0, 0.0),
        pattern_angle: 0.0,
        name,
        params: BTreeMap::new(),
    };
    Some(m.insert(Element::Toposolid(solid)))
}

/// Helper: inserts `mesh_in::Object`s as `GenericModel` families + components tagged `capture:<name>:mesh...`.
fn insert_capture_meshes(
    c: &str,
    m: &mut Model,
    capture_name: &str,
    source_path: &str,
    objects: Vec<mesh_in::Object>,
    place: Placement,
) -> Result<Vec<Id>, String> {
    let known: HashSet<String> = m.materials.keys().cloned().collect();
    let mut colours: BTreeMap<String, [u8; 4]> = BTreeMap::new();
    let (sin, cos) = place.angle.to_radians().sin_cos();
    let mut components = Vec::new();
    for (idx, o) in objects.into_iter().enumerate() {
        if o.parts.is_empty() || o.parts.len() > MAX_FORMS {
            continue;
        }
        let origin = mesh_origin(&o);
        let forms = mesh_forms(&o, origin, &mut colours);
        let stem = if idx == 0 {
            format!("{CAPTURE_PREFIX}{capture_name}:mesh")
        } else {
            format!("{CAPTURE_PREFIX}{capture_name}:mesh_{}", idx + 1)
        };
        let fam_name = (1..=1000)
            .map(|n| if n == 1 { stem.clone() } else { format!("{} ({n})", stem.chars().take(MAX_TEXT - 8).collect::<String>()) })
            .find(|n| !m.families.contains_key(n))
            .ok_or_else(|| bad(c, format!("too many capture families named `{stem}`")))?;
        let source = mesh_in::Source {
            path: source_path.to_string(),
            object: o.name.clone(),
            origin,
            units: Some("m".into()),
            up: Some("y".into()),
        };
        let mut family = Family { category: Category::Generic, forms, source: Some(source), ..Family::default() };
        family.types.insert("Imported".into(), BTreeMap::new());
        if family.check(&|_| true).is_err() {
            continue;
        }
        m.families.insert(fam_name.clone(), family);
        let rx = origin[0] * cos - origin[1] * sin;
        let ry = origin[0] * sin + origin[1] * cos;
        let id = m.insert(Element::Component(Component {
            tilt: None,
            adaptive: None,
            family: fam_name,
            type_name: "Imported".into(),
            level: place.level,
            at: P2(place.at.0 + rx, place.at.1 + ry),
            angle: place.angle,
            offset: origin[2] - m.elevation(place.level) + place.offset,
            mirrored: false,
            params: BTreeMap::new(),
            host: None,
            panel: None,
        }));
        components.push(id);
    }
    if !colours.is_empty() {
        mesh_colours(m, &known, colours);
    }
    Ok(components)
}

fn find_capture_group(c: &str, m: &Model, requested: Option<&str>) -> Result<CaptureGroup, String> {
    let groups = capture::list_captures(m);
    if groups.is_empty() {
        return Err(bad(c, "no reality captures are imported in this project"));
    }
    if let Some(name) = requested {
        groups.into_iter().find(|g| g.name == name).ok_or_else(|| bad(c, format!("no capture named `{name}`")))
    } else if groups.len() == 1 {
        Ok(groups.into_iter().next().unwrap_or_default())
    } else {
        let names: Vec<&str> = groups.iter().map(|g| g.name.as_str()).collect();
        Err(bad(c, format!("specify `capture`: found multiple captures ({})", names.join(", "))))
    }
}

fn seat_group_now(c: &str, s: &mut Session, capture_name: &str, sp: SeatParams) -> Result<(f64, f64, usize), String> {
    let group = find_capture_group(c, &s.model, Some(capture_name))?;
    let footprint = capture::building_footprint(&s.model, Some(sp.level), sp.margin)
        .or_else(|| capture::building_footprint(&s.model, None, sp.margin))
        .or_else(|| capture::capture_bounds_xy(&s.model, &group))
        .ok_or_else(|| bad(c, "could not determine footprint to seat capture"))?;
    let (ground_z, cells) = capture::sample_capture_ground_z(&s.model, &group, footprint, sp.cell, sp.percentile)
        .ok_or_else(|| bad(c, "no capture elevation samples found under the building footprint"))?;
    let target_z = s.model.elevation(sp.level);
    let dz = target_z - ground_z;
    if !dz.is_finite() {
        return Err(bad(c, "computed vertical seating shift is not finite"));
    }
    let mut to_lift = Vec::new();
    to_lift.extend_from_slice(&group.cloud_ids);
    to_lift.extend_from_slice(&group.mesh_ids);
    if !sp.keep_terrain {
        to_lift.extend_from_slice(&group.toposolid_ids);
    }
    if !to_lift.is_empty() && dz.abs() > 1e-6 {
        lift(c, s, &to_lift, dz)?;
    }
    Ok((ground_z, dz, cells))
}

/// `import_capture`: imports a `homemaker.capture` schema-1 bundle (Kinect or ODM bundle directory).
pub fn import_capture(s: &mut Session, p: &Value) -> R {
    const C: &str = "import_capture";
    only(C, p, &["path", "name", "level", "at", "offset", "angle", "terrain", "cloud", "mesh", "spacing", "max_terrain_points", "seat"])?;
    let raw_path = string(C, p, "path")?.ok_or_else(|| bad(C, "`path` is required: a capture bundle directory or capture.json"))?;
    let level = level_param(C, &s.model, p, "level")?;
    let topo_type = type_param(C, p, &s.model, "toposolid")?;
    let at = point_opt(C, p, "at")?.unwrap_or(P2(0.0, 0.0));
    let offset = num(C, p, "offset")?.unwrap_or(0.0);
    let angle = num(C, p, "angle")?.unwrap_or(0.0);
    let want_terrain = flag_or(C, p, "terrain", true)?;
    let want_cloud = flag_or(C, p, "cloud", true)?;
    let want_mesh = flag_or(C, p, "mesh", true)?;
    let want_seat = flag_or(C, p, "seat", false)?;
    let spacing = num(C, p, "spacing")?.unwrap_or(0.0).max(0.0);
    let max_terrain = num(C, p, "max_terrain_points")?.map(|v| (v.max(1.0) as usize).min(1_800)).unwrap_or(DEFAULT_MAX_TERRAIN);

    let (bundle_dir, manifest) = CaptureManifest::load(Path::new(&raw_path)).map_err(|e| bad(C, e))?;
    let default_name = bundle_dir.file_name().and_then(|n| n.to_str()).filter(|s| !s.trim().is_empty()).unwrap_or("kinect");
    let requested = string(C, p, "name")?;
    let cap_name = capture::unique_capture_name(&s.model, requested.as_deref().unwrap_or(default_name));

    // Read all artifacts before mutating `s.model` so partial failures never touch the model.
    let plan_bytes = if let Some(rel) = manifest.artifacts.plan_dxf.as_deref() {
        let plan_path = capture::resolve_artifact(&bundle_dir, rel).map_err(|e| bad(C, e))?;
        if plan_path.is_file() {
            let bytes =
                capture::read_capped(&plan_path, bimcraft_dxf::MAX_BYTES).map_err(|e| bad(C, format!("{}: {e}", plan_path.display())))?;
            Some((plan_path, bytes))
        } else {
            None
        }
    } else {
        None
    };

    let cloud_loaded = if want_cloud && let Some(rel) = manifest.artifacts.cloud_ply.as_deref() {
        let ply_path = capture::resolve_artifact(&bundle_dir, rel).map_err(|e| bad(C, e))?;
        if ply_path.is_file() {
            let scan = capture::read_kinect_cloud_ply(&ply_path, spacing, MAX_CLOUD_POINTS).map_err(|e| bad(C, e))?;
            Some((ply_path, scan))
        } else {
            None
        }
    } else {
        None
    };

    let mesh_loaded = if want_mesh && let Some(rel) = manifest.artifacts.mesh_glb.as_deref() {
        let glb_path = capture::resolve_artifact(&bundle_dir, rel).map_err(|e| bad(C, e))?;
        if glb_path.is_file() {
            let bytes = capture::read_capped(&glb_path, mesh_in::MAX_BYTES).map_err(|e| bad(C, format!("{}: {e}", glb_path.display())))?;
            let read = mesh_in::gltf(&bytes, |_| None).map_err(|e| bad(C, format!("{}: {e}", glb_path.display())))?;
            Some((glb_path, read.objects))
        } else {
            None
        }
    } else {
        None
    };

    if plan_bytes.is_none() && cloud_loaded.is_none() && mesh_loaded.is_none() {
        return Err(bad(C, "capture bundle has no importable plan.dxf, cloud.ply, or mesh.glb artifacts"));
    }

    let m = Arc::make_mut(&mut s.model);
    let place = Placement { level, at, offset, angle };
    let mut cad_id: Option<Id> = None;
    let mut toposolid_id: Option<Id> = None;
    let mut elevation_points = 0usize;

    if let Some((plan_path, bytes)) = plan_bytes {
        let source = plan_path.display().to_string();
        let (cid, mut elevs) = insert_capture_cad(C, m, format!("{CAPTURE_PREFIX}{cap_name}:plan"), &source, bytes, place)?;
        cad_id = Some(cid);
        if want_terrain && !elevs.is_empty() {
            if elevs.len() > max_terrain {
                elevs = capture::dedup_and_cap_terrain(&elevs, 25.0, max_terrain);
            }
            elevation_points = elevs.len();
            toposolid_id = insert_capture_toposolid(m, format!("{CAPTURE_PREFIX}{cap_name}:terrain"), topo_type, level, offset, &elevs);
        }
    }

    let cloud_id = if let Some((ply_path, scan)) = cloud_loaded {
        let source = ply_path.display().to_string();
        Some(insert_capture_cloud(C, m, format!("{CAPTURE_PREFIX}{cap_name}:cloud"), &source, scan, place)?)
    } else {
        None
    };

    let mesh_ids = if let Some((glb_path, objects)) = mesh_loaded {
        let kept = std::path::absolute(&glb_path).unwrap_or(glb_path).to_string_lossy().into_owned();
        insert_capture_meshes(C, m, &cap_name, &kept, objects, place)?
    } else {
        Vec::new()
    };

    let seated_dz = if want_seat {
        let sp = SeatParams { level, percentile: 50.0, margin: 1000.0, cell: 500.0, keep_terrain: false };
        seat_group_now(C, s, &cap_name, sp).ok().map(|(_, dz, _)| dz)
    } else {
        None
    };

    Ok(json!({
        "capture": cap_name,
        "cad_id": cad_id,
        "cloud_id": cloud_id,
        "mesh_ids": mesh_ids,
        "toposolid_id": toposolid_id,
        "elevation_points": elevation_points,
        "seated_dz": seated_dz,
        "quality": manifest.quality,
        "warnings": manifest.quality.warnings,
    }))
}

/// `import_odm`: imports an OpenDroneMap / WebODM photogrammetry OBJ (file, directory, or zip).
pub fn import_odm(s: &mut Session, p: &Value) -> R {
    const C: &str = "import_odm";
    only(
        C,
        p,
        &[
            "path",
            "name",
            "level",
            "at",
            "offset",
            "angle",
            "scale",
            "units",
            "up",
            "slice_height",
            "floor_height",
            "ground_band",
            "terrain_step",
            "ground_percentile",
            "ground_zero",
            "terrain",
            "cloud",
            "mesh",
            "max_cloud_points",
            "max_terrain_points",
            "seat",
            "save",
        ],
    )?;
    let raw_path = string(C, p, "path")?.ok_or_else(|| bad(C, "`path` is required: an ODM folder, .obj, or .zip archive"))?;
    let level = level_param(C, &s.model, p, "level")?;
    let topo_type = type_param(C, p, &s.model, "toposolid")?;
    let at = point_opt(C, p, "at")?.unwrap_or(P2(0.0, 0.0));
    let offset = num(C, p, "offset")?.unwrap_or(0.0);
    let angle = num(C, p, "angle")?.unwrap_or(0.0);
    let unit_mm = match string(C, p, "units")?.as_deref() {
        None | Some("m") => 1000.0,
        Some("cm") => 10.0,
        Some("mm") => 1.0,
        Some("in") => 25.4,
        Some("ft") => 304.8,
        Some(other) => return Err(bad(C, format!("unknown `units` `{other}` (use mm, cm, m, in, or ft)"))),
    };
    let scale_factor = num(C, p, "scale")?.unwrap_or(1.0);
    if scale_factor <= 0.0 {
        return Err(bad(C, "`scale` must be positive"));
    }
    let up_is_y = match string(C, p, "up")?.as_deref() {
        None | Some("z") | Some("Z") => false,
        Some("y") | Some("Y") => true,
        Some(other) => return Err(bad(C, format!("`up` must be `z` or `y`, not `{other}`"))),
    };

    let mut opts = OdmOptions {
        slice_height_mm: num(C, p, "slice_height")?.unwrap_or(1500.0),
        floor_height_mm: num(C, p, "floor_height")?.unwrap_or(50.0),
        ground_band_mm: num(C, p, "ground_band")?.unwrap_or(4000.0).max(100.0),
        terrain_step_mm: num(C, p, "terrain_step")?.unwrap_or(2000.0).max(25.0),
        ground_percentile: num(C, p, "ground_percentile")?.unwrap_or(1.0).clamp(0.0, 50.0),
        ground_zero: flag_or(C, p, "ground_zero", true)?,
        up_is_y,
        scale_mm: unit_mm * scale_factor,
        rotation_deg: angle,
        at,
        include_mesh: flag_or(C, p, "mesh", true)?,
        include_cloud: flag_or(C, p, "cloud", true)?,
        include_terrain: flag_or(C, p, "terrain", true)?,
        max_cloud_points: num(C, p, "max_cloud_points")?
            .map(|v| (v.max(100.0) as usize).min(MAX_CLOUD_POINTS))
            .unwrap_or(DEFAULT_MAX_SAMPLES),
        max_terrain_points: num(C, p, "max_terrain_points")?.map(|v| (v.max(1.0) as usize).min(1_800)).unwrap_or(DEFAULT_MAX_TERRAIN),
    };
    if !opts.include_mesh && !opts.include_cloud && !opts.include_terrain {
        opts.include_cloud = true;
    }
    let want_seat = flag_or(C, p, "seat", false)?;
    let save_dir = string(C, p, "save")?;
    if save_dir.is_some()
        && let Some(how) = s.read_only
    {
        return Err(bad(C, format!("cannot write a capture bundle from a read-only session: {how}")));
    }

    let loaded = capture::load_odm(Path::new(&raw_path), &opts).map_err(|e| bad(C, e))?;
    let requested = string(C, p, "name")?;
    let cap_name = capture::unique_capture_name(&s.model, requested.as_deref().unwrap_or(&loaded.label));

    if let Some(ref out) = save_dir {
        capture::write_capture_bundle(Path::new(out), &loaded.obj_source, &loaded.plan_dxf, loaded.cloud_scan.as_ref(), &loaded.warnings)
            .map_err(|e| bad(C, e))?;
    }

    let m = Arc::make_mut(&mut s.model);
    // Plan DXF was already rotated and positioned at `at` during ODM slicing, so place at (0, 0), angle 0.
    let place = Placement { level, at: P2(0.0, 0.0), offset, angle: 0.0 };
    let (cad_id, _) = insert_capture_cad(C, m, format!("{CAPTURE_PREFIX}{cap_name}:plan"), &loaded.obj_source, loaded.plan_dxf, place)?;

    let toposolid_id = if opts.include_terrain && !loaded.terrain_points.is_empty() {
        insert_capture_toposolid(m, format!("{CAPTURE_PREFIX}{cap_name}:terrain"), topo_type, level, offset, &loaded.terrain_points)
    } else {
        None
    };

    let cloud_id = if let Some(scan) = loaded.cloud_scan {
        Some(insert_capture_cloud(C, m, format!("{CAPTURE_PREFIX}{cap_name}:cloud"), &loaded.obj_source, scan, place)?)
    } else {
        None
    };

    let mesh_ids = if !loaded.objects.is_empty() {
        insert_capture_meshes(C, m, &cap_name, &loaded.obj_source, loaded.objects, place)?
    } else {
        Vec::new()
    };

    let seated_dz = if want_seat {
        let sp = SeatParams { level, percentile: 50.0, margin: 1000.0, cell: 500.0, keep_terrain: false };
        seat_group_now(C, s, &cap_name, sp).ok().map(|(_, dz, _)| dz)
    } else {
        None
    };

    Ok(json!({
        "capture": cap_name,
        "source": loaded.obj_source,
        "cad_id": cad_id,
        "cloud_id": cloud_id,
        "mesh_ids": mesh_ids,
        "toposolid_id": toposolid_id,
        "triangles": loaded.triangle_count,
        "wall_segments": loaded.wall_segments,
        "elevation_points": loaded.terrain_points.len(),
        "ground_datum_mm": (loaded.ground_datum_mm * 10.0).round() / 10.0,
        "seated_dz": seated_dz,
        "bundle_saved": save_dir,
        "warnings": loaded.warnings,
    }))
}

/// `captures`: lists all imported reality captures and the authored building footprint.
pub fn captures(s: &mut Session, p: &Value) -> R {
    const C: &str = "captures";
    only(C, p, &[])?;
    let groups = capture::list_captures(&s.model);
    let footprint = capture::building_footprint(&s.model, None, 0.0);
    let items: Vec<Value> = groups
        .iter()
        .map(|g| {
            let bounds = capture::capture_bounds_xy(&s.model, g);
            json!({
                "name": g.name,
                "cad_ids": g.cad_ids,
                "cloud_ids": g.cloud_ids,
                "mesh_ids": g.mesh_ids,
                "toposolid_ids": g.toposolid_ids,
                "deviation_ids": g.deviation_ids,
                "bounds_xy": bounds.map(|(lo, hi)| json!({"min": lo, "max": hi})),
            })
        })
        .collect();
    Ok(json!({
        "captures": items,
        "building_footprint": footprint.map(|(lo, hi)| json!({
            "min": lo,
            "max": hi,
            "center": [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])],
        })),
    }))
}

/// `align_capture`: translates, rotates, and/or places a capture under the building footprint (Move House).
pub fn align_capture(s: &mut Session, p: &Value) -> R {
    const C: &str = "align_capture";
    only(C, p, &["capture", "dx", "dy", "dz", "angle", "about", "place_at", "seat", "percentile", "keep_terrain", "level"])?;
    let req_name = string(C, p, "capture")?;
    let group = find_capture_group(C, &s.model, req_name.as_deref())?;
    let ids = group.all_ids();
    if ids.is_empty() {
        return Err(bad(C, format!("capture `{}` has no alignable elements", group.name)));
    }
    let level = level_param(C, &s.model, p, "level")?;
    let bldg_center = capture::building_footprint(&s.model, None, 0.0)
        .map(|(lo, hi)| P2(0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])))
        .unwrap_or(P2(0.0, 0.0));

    let mut dx = num(C, p, "dx")?.unwrap_or(0.0);
    let mut dy = num(C, p, "dy")?.unwrap_or(0.0);
    if let Some(target) = point_opt(C, p, "place_at")? {
        // Shift capture so `target` on the scan lands directly beneath the building footprint center.
        dx += bldg_center.0 - target.0;
        dy += bldg_center.1 - target.1;
    }
    let dz = num(C, p, "dz")?.unwrap_or(0.0);
    let angle = num(C, p, "angle")?.unwrap_or(0.0);

    if dx.abs() > 1e-6 || dy.abs() > 1e-6 {
        let by = P2(dx, dy);
        let map = |q: P2| micron(q + by);
        relocate(C, s, &ids, &Motion { map: &map, slide: Some(by), mirror: false }, None)?;
    }

    if angle.abs() > 1e-6 {
        let pivot = point_opt(C, p, "about")?.unwrap_or(bldg_center);
        let (sin, cos) = angle.to_radians().sin_cos();
        let turn = |q: P2| {
            let d = q - pivot;
            micron(P2(pivot.0 + d.0 * cos - d.1 * sin, pivot.1 + d.0 * sin + d.1 * cos))
        };
        relocate(C, s, &ids, &Motion { map: &turn, slide: None, mirror: false }, None)?;
    }

    if dz.abs() > 1e-6 {
        let mut to_lift = Vec::new();
        to_lift.extend_from_slice(&group.cloud_ids);
        to_lift.extend_from_slice(&group.mesh_ids);
        to_lift.extend_from_slice(&group.toposolid_ids);
        if !to_lift.is_empty() {
            lift(C, s, &to_lift, dz)?;
        }
    }

    let seated_dz = if flag_or(C, p, "seat", false)? {
        let sp = SeatParams {
            level,
            percentile: num(C, p, "percentile")?.unwrap_or(50.0).clamp(0.0, 100.0),
            margin: 1000.0,
            cell: 500.0,
            keep_terrain: flag_or(C, p, "keep_terrain", false)?,
        };
        let (_, sdz, _) = seat_group_now(C, s, &group.name, sp)?;
        Some(sdz)
    } else {
        None
    };

    Ok(json!({
        "capture": group.name,
        "moved": [dx, dy, dz],
        "rotated_deg": angle,
        "seated_dz": seated_dz,
        "elements": ids.len(),
    }))
}

/// `seat_capture`: seats a capture vertically so local ground under the building footprint meets the level.
pub fn seat_capture(s: &mut Session, p: &Value) -> R {
    const C: &str = "seat_capture";
    only(C, p, &["capture", "level", "percentile", "margin", "cell", "keep_terrain"])?;
    let req_name = string(C, p, "capture")?;
    let group = find_capture_group(C, &s.model, req_name.as_deref())?;
    let level = level_param(C, &s.model, p, "level")?;
    let percentile = num(C, p, "percentile")?.unwrap_or(50.0).clamp(0.0, 100.0);
    let margin = num(C, p, "margin")?.unwrap_or(1000.0).max(0.0);
    let cell = num(C, p, "cell")?.unwrap_or(500.0).max(50.0);
    let keep_terrain = flag_or(C, p, "keep_terrain", false)?;

    let sp = SeatParams { level, percentile, margin, cell, keep_terrain };
    let (ground_z, dz, cells) = seat_group_now(C, s, &group.name, sp)?;
    Ok(json!({
        "capture": group.name,
        "ground_z_mm": (ground_z * 10.0).round() / 10.0,
        "shift_z_mm": (dz * 10.0).round() / 10.0,
        "cells_sampled": cells,
        "percentile": percentile,
    }))
}

/// `capture_deviation`: compares a capture or point cloud against authored BIM geometry and optionally
/// inserts a 3D RGB deviation heatmap `PointCloud` + exports `deviation.json` / `deviation-heatmap.ply`.
pub fn capture_deviation(s: &mut Session, p: &Value) -> R {
    const C: &str = "capture_deviation";
    only(
        C,
        p,
        &["capture", "cloud_id", "path", "tolerance", "max_distance", "max_samples", "heatmap", "include_toposolid", "level", "save"],
    )?;
    let level = level_param(C, &s.model, p, "level")?;
    let tolerance_mm = num(C, p, "tolerance")?.unwrap_or(12.7).max(0.1);
    let max_distance_mm = num(C, p, "max_distance")?.unwrap_or(600.0).max(tolerance_mm);
    let max_samples = num(C, p, "max_samples")?.map(|v| (v.max(100.0) as usize).min(MAX_CLOUD_POINTS)).unwrap_or(DEFAULT_MAX_SAMPLES);
    let want_heatmap = flag_or(C, p, "heatmap", true)?;
    let include_toposolid = flag_or(C, p, "include_toposolid", false)?;
    let save_dir = string(C, p, "save")?;
    if save_dir.is_some()
        && let Some(how) = s.read_only
    {
        return Err(bad(C, format!("cannot export deviation files from a read-only session: {how}")));
    }

    let mut exclude = BTreeSet::new();
    let (label, points) = if let Some(ext_path) = string(C, p, "path")? {
        let path = PathBuf::from(&ext_path);
        let lbl = path.file_stem().and_then(|n| n.to_str()).unwrap_or("scan").to_string();
        let pts = load_external_deviation_points(C, &path, max_samples)?;
        (capture::clean_capture_name(&lbl), pts)
    } else if let Some(key) = id_opt(C, p, "cloud_id")? {
        let id = s.model.elements.id(key).ok_or_else(|| bad(C, format!("no element {key}")))?;
        exclude.insert(id);
        let pts = capture::collect_point_cloud_points(&s.model, id, max_samples)
            .ok_or_else(|| bad(C, format!("element {id} is not a point cloud")))?;
        (format!("cloud_{id}"), pts)
    } else {
        let req_name = string(C, p, "capture")?;
        let group = find_capture_group(C, &s.model, req_name.as_deref())?;
        for id in group.all_ids() {
            exclude.insert(id);
        }
        let pts = capture::collect_capture_points(&s.model, &group, max_samples);
        if pts.is_empty() {
            return Err(bad(C, format!("capture `{}` has no 3D point cloud or mesh samples to compare", group.name)));
        }
        (group.name, pts)
    };

    let opts = DeviationOptions { tolerance_mm, max_distance_mm, include_toposolid };
    let (report, colors) = capture::compute_deviation(&s.model, &points, &exclude, &opts).map_err(|e| bad(C, e))?;

    if let Some(ref out_str) = save_dir {
        let out_dir = Path::new(out_str);
        fs::create_dir_all(out_dir).map_err(|e| bad(C, format!("could not create {}: {e}", out_dir.display())))?;
        let report_json = serde_json::to_string_pretty(&report).map_err(|e| bad(C, e.to_string()))?;
        fs::write(out_dir.join("deviation.json"), report_json).map_err(|e| bad(C, format!("could not write deviation.json: {e}")))?;
        let pts_m: Vec<[f64; 3]> = points.iter().map(|p| [p[0] / 1000.0, p[1] / 1000.0, p[2] / 1000.0]).collect();
        capture::write_colored_ply_raw(&out_dir.join("deviation-heatmap.ply"), &pts_m, &colors).map_err(|e| bad(C, e))?;
    }

    let heatmap_id = if want_heatmap {
        let cloud_name = format!("{DEVIATION_PREFIX}{label}:heatmap");
        let scan = capture::build_scan_from_world_mm(&points, Some(&colors)).map_err(|e| bad(C, e))?;
        let m = Arc::make_mut(&mut s.model);
        // Replace any previous heatmap for the same capture cleanly.
        let old_ids: Vec<Id> = m
            .elements
            .iter()
            .filter_map(|(&id, e)| match e {
                Element::PointCloud(pc) if pc.cloud == cloud_name => Some(id),
                _ => None,
            })
            .collect();
        for old in old_ids {
            m.elements.remove(old);
        }
        let place = Placement { level, at: P2(0.0, 0.0), offset: 0.0, angle: 0.0 };
        Some(insert_capture_cloud(C, m, cloud_name, "deviation-heatmap", scan, place)?)
    } else {
        None
    };

    Ok(json!({
        "label": label,
        "heatmap_id": heatmap_id,
        "report": report,
        "saved": save_dir,
    }))
}

fn load_external_deviation_points(c: &str, path: &Path, max_samples: usize) -> Result<Vec<[f64; 3]>, String> {
    if path.is_dir() || path.file_name().and_then(|n| n.to_str()) == Some(capture::MANIFEST_NAME) {
        let (dir, manifest) = CaptureManifest::load(path).map_err(|e| bad(c, e))?;
        if let Some(rel) = manifest.artifacts.cloud_ply.as_deref() {
            let ply = capture::resolve_artifact(&dir, rel).map_err(|e| bad(c, e))?;
            if ply.is_file() {
                let scan = capture::read_kinect_cloud_ply(&ply, 0.0, max_samples).map_err(|e| bad(c, e))?;
                return Ok(scan
                    .points
                    .iter()
                    .map(|p| [scan.origin[0] + f64::from(p[0]), scan.origin[1] + f64::from(p[1]), scan.origin[2] + f64::from(p[2])])
                    .collect());
            }
        }
        if let Some(rel) = manifest.artifacts.mesh_glb.as_deref() {
            let glb = capture::resolve_artifact(&dir, rel).map_err(|e| bad(c, e))?;
            if glb.is_file() {
                let bytes = capture::read_capped(&glb, mesh_in::MAX_BYTES).map_err(|e| bad(c, e))?;
                let read = mesh_in::gltf(&bytes, |_| None).map_err(|e| bad(c, e))?;
                return Ok(sample_mesh_objects(&read.objects, max_samples));
            }
        }
        return Err(bad(c, "capture bundle has no cloud.ply or mesh.glb for deviation comparison"));
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "ply" | "pts" | "xyz" | "txt" | "las" | "e57" => {
            let fmt = cloud::Format::from_extension(&ext).map_err(|e| bad(c, e))?;
            let bytes = capture::read_capped(path, cloud::MAX_BYTES).map_err(|e| bad(c, e))?;
            let scan =
                cloud::read(&bytes, fmt, &cloud::Options { scale: 1000.0, spacing: 0.0, cap: max_samples }).map_err(|e| bad(c, e))?;
            Ok(scan
                .points
                .iter()
                .map(|p| [scan.origin[0] + f64::from(p[0]), scan.origin[1] + f64::from(p[1]), scan.origin[2] + f64::from(p[2])])
                .collect())
        }
        "glb" | "gltf" => {
            let bytes = capture::read_capped(path, mesh_in::MAX_BYTES).map_err(|e| bad(c, e))?;
            let read = mesh_in::gltf(&bytes, |_| None).map_err(|e| bad(c, e))?;
            Ok(sample_mesh_objects(&read.objects, max_samples))
        }
        "obj" => {
            let loaded = capture::load_odm(
                path,
                &OdmOptions {
                    include_mesh: true,
                    include_cloud: false,
                    include_terrain: false,
                    ground_zero: false,
                    ..OdmOptions::default()
                },
            )
            .map_err(|e| bad(c, e))?;
            Ok(sample_mesh_objects(&loaded.objects, max_samples))
        }
        _ => Err(bad(c, format!("unsupported scan file `{}` for deviation comparison", path.display()))),
    }
}

fn sample_mesh_objects(objects: &[mesh_in::Object], max_samples: usize) -> Vec<[f64; 3]> {
    let total: usize = objects.iter().map(mesh_in::Object::triangles).sum();
    if total == 0 {
        return Vec::new();
    }
    let stride = total.div_ceil(max_samples.max(1)).max(1);
    let mut out = Vec::with_capacity(total.min(max_samples));
    let mut idx = 0usize;
    for o in objects {
        for part in &o.parts {
            for t in &part.tris {
                if idx.is_multiple_of(stride) {
                    out.push([
                        (t[0][0] + t[1][0] + t[2][0]) / 3.0,
                        (t[0][1] + t[1][1] + t[2][1]) / 3.0,
                        (t[0][2] + t[1][2] + t[2][2]) / 3.0,
                    ]);
                }
                idx += 1;
            }
        }
    }
    out
}

fn run_undoable(label: &'static str, f: fn(&mut Session, &Value) -> R) -> bimcraft_core::engine::ExternalRun {
    Arc::new(move |s: &mut Session, p: &Value| {
        let before = Arc::clone(&s.model);
        let res = f(s, p)?;
        s.record_undo(label, before);
        Ok(res)
    })
}

/// Registers the six reality-capture commands (`import_capture`, `import_odm`, `captures`,
/// `align_capture`, `seat_capture`, `capture_deviation`) on `session`. Safe to call more than once.
pub fn register(session: &mut Session) {
    let cmds = [
        ExternalCommand {
            id: "import_capture".into(),
            label: ui_msg!("Import Kinect Capture").into(),
            aliases: Vec::new(),
            params: "{path, name?, level?, at?: [x, y], offset?, angle?, terrain?, cloud?, mesh?, spacing?, max_terrain_points?, seat?}              brings in a Kinect / HomeMaker site-capture bundle (`capture.json` schema 1): `plan.dxf` as a snappable CAD              underlay, `ELEV` layer elevations as a Toposolid terrain (unless `terrain: false`), `cloud.ply` (converted from              Y-up metres to Z-up mm) as a PointCloud, and `mesh.glb` as a Generic Model mesh. `seat: true` seats local ground              to the level elevation"
                .into(),
            menu: None,
            plugin: String::new(),
            run: run_undoable(ui_msg!("Import Kinect Capture"), import_capture),
        },
        ExternalCommand {
            id: "import_odm".into(),
            label: ui_msg!("Import ODM Scan").into(),
            aliases: Vec::new(),
            params: "{path, name?, level?, at?: [x, y], offset?, angle?, scale?, units?, up?, slice_height?, floor_height?,              ground_band?, terrain_step?, ground_percentile?, ground_zero?, terrain?, cloud?, mesh?, max_cloud_points?,              max_terrain_points?, seat?, save?} brings in an OpenDroneMap / WebODM photogrammetry model (directory, `.obj`, or              `.zip` archive): drops unreferenced vertices, normalizes ground elevation at `ground_percentile` (default 1%),              slices horizontal `WALL`/`FLOOR` plan lines into a snappable CAD underlay, samples ground-band `Toposolid`              terrain, imports the 3D surface mesh, and samples texture-colored RGB points into a PointCloud. Optional `save`              writes a HomeMaker-compatible capture bundle directory"
                .into(),
            menu: None,
            plugin: String::new(),
            run: run_undoable(ui_msg!("Import ODM Scan"), import_odm),
        },
        ExternalCommand {
            id: "captures".into(),
            label: ui_msg!("List Captures").into(),
            aliases: Vec::new(),
            params: "{} lists imported Kinect / ODM reality capture groups (plan CAD, point cloud, mesh, terrain, and deviation              heatmap IDs), their XY bounds, and the authored building footprint"
                .into(),
            menu: None,
            plugin: String::new(),
            run: Arc::new(captures),
        },
        ExternalCommand {
            id: "align_capture".into(),
            label: ui_msg!("Align Capture").into(),
            aliases: Vec::new(),
            params: "{capture?, dx?, dy?, dz?, angle?, about?: [x, y], place_at?: [x, y], seat?, percentile?, keep_terrain?, level?}              moves and/or rotates all elements of an imported reality capture together (CAD plan, point cloud, mesh, and              terrain) without moving the authored building. `place_at` shifts the capture so that scan point lands under the              building footprint center (Move House); `seat: true` auto-seats ground vertically"
                .into(),
            menu: None,
            plugin: String::new(),
            run: run_undoable(ui_msg!("Align Capture"), align_capture),
        },
        ExternalCommand {
            id: "seat_capture".into(),
            label: ui_msg!("Seat Capture").into(),
            aliases: Vec::new(),
            params: "{capture?, level?, percentile?, margin?, cell?, keep_terrain?} samples imported capture ground elevation beneath              the authored building footprint and shifts the capture vertically so local ground sits at the level elevation              without moving the building"
                .into(),
            menu: None,
            plugin: String::new(),
            run: run_undoable(ui_msg!("Seat Capture"), seat_capture),
        },
        ExternalCommand {
            id: "capture_deviation".into(),
            label: ui_msg!("Capture Deviation").into(),
            aliases: Vec::new(),
            params: "{capture?, cloud_id?, path?, tolerance?, max_distance?, max_samples?, heatmap?, include_toposolid?, level?, save?}              computes as-built deviation distances from a capture, point cloud, or external scan file against the authored BIM              model (mean, p50, p95, max, % within tolerance, histogram, and top 20 worst elements). With `heatmap: true`              (default), inserts a color-coded 3D RGB deviation heatmap PointCloud; optional `save` directory writes              `deviation.json` and `deviation-heatmap.ply`"
                .into(),
            menu: None,
            plugin: String::new(),
            run: run_undoable(ui_msg!("Capture Deviation"), capture_deviation),
        },
    ];
    for cmd in cmds {
        let _ = session.register(cmd);
    }
}
