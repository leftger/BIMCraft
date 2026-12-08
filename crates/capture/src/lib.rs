//! Reality capture interoperability for BIMCraft: Kinect site-capture bundles
//! (`homemaker.capture` schema 1), OpenDroneMap / WebODM photogrammetry OBJs (with MTL &
//! texture color sampling), horizontal plan slicing (`plan.dxf`), ground-band `Toposolid`
//! terrain extraction, vertical auto-seating, and parallel BVH as-built deviation analysis.
//!
//! Coordinate conventions:
//! - BIMCraft internal frame: right-handed Z-up in **millimetres** (`+X` east, `+Y` north, `+Z` up).
//! - HomeMaker / Kinect `homemaker.capture` bundle frame: right-handed Y-up in **metres**
//!   (`+X` east, `+Y` up, `+Z` south). Conversion to BIMCraft mm is `(x * 1000, -z * 1000, y * 1000)`,
//!   which matches `plan.dxf` (`$INSUNITS = 4`, mm) and `mesh_in::y_up`.
//! - OpenDroneMap / WebODM OBJ frame: right-handed Z-up in **metres** (`+X` east, `+Y` north, `+Z` up).

pub mod commands;
pub use commands::register;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Component as PathComponent, Path, PathBuf};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use bimcraft_cloud::{self as cloud, MAX_CLOUD_POINTS, Scan};
use bimcraft_core::family::MAX_TRIANGLES;
use bimcraft_core::graphics::Look;
use bimcraft_core::ids::{Guid, Id};
use bimcraft_core::model::{Element, MAX_SHAPE_POINTS, Model};
use bimcraft_core::view3d::Scene;
use bimcraft_dxf::{Dxf, Shape as DxfShape};
use bimcraft_geom::P2;
use bimcraft_mesh_in::{Material as MeshMaterial, Object as MeshObject, Part as MeshPart};

pub const CAPTURE_KIND: &str = "homemaker.capture";
pub const CAPTURE_SCHEMA: u32 = 1;
pub const MANIFEST_NAME: &str = "capture.json";
pub const CAPTURE_PREFIX: &str = "capture:";
pub const DEVIATION_PREFIX: &str = "deviation:";

const MAX_MANIFEST_BYTES: usize = 4 << 20;
const MAX_OBJ_BYTES: usize = 256 << 20;
const MAX_TEXTURE_BYTES: usize = 64 << 20;
const MAX_TEXTURE_DIM: u32 = 8192;
const MAX_SLICE_SEGMENTS: usize = 100_000;
const MAX_ODM_VERTICES: usize = 8_000_000;
const MAX_ODM_TRIANGLES: usize = 2_000_000;
const MAX_ODM_MESH_TRIS: usize = 400_000;
const DEFAULT_MAX_TERRAIN_POINTS: usize = 1_500;
const MAX_TERRAIN_POINTS_HARD: usize = MAX_SHAPE_POINTS - 100;
const MIN_TERRAIN_CELL_MM: f64 = 25.0;
const TERRAIN_PAD_MM: f64 = 250.0;
const MIN_TERRAIN_SPAN_MM: f64 = 1000.0;

// ---------------------------------------------------------------------------
// Capture manifest (homemaker.capture schema 1)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CaptureAxes {
    pub up: String,
    pub forward: String,
    pub handedness: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct CaptureQuality {
    #[serde(default)]
    pub frames: u64,
    #[serde(default)]
    pub fused: u64,
    #[serde(default)]
    pub rejected: u64,
    #[serde(default)]
    pub submaps: u64,
    #[serde(default)]
    pub loop_edges: u64,
    #[serde(default)]
    pub final_distance_m: f64,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct CaptureArtifacts {
    #[serde(default)]
    pub plan_dxf: Option<String>,
    #[serde(default)]
    pub mesh_glb: Option<String>,
    #[serde(default)]
    pub cloud_ply: Option<String>,
    #[serde(default)]
    pub trajectory_ply: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct CaptureGeo {
    #[serde(default)]
    pub crs: Option<String>,
    #[serde(default)]
    pub origin_m: Option<[f64; 3]>,
    #[serde(default)]
    pub north_angle_deg: Option<f64>,
    #[serde(default)]
    pub vertical_datum: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CaptureManifest {
    pub kind: String,
    pub schema: u32,
    pub units: String,
    pub axes: CaptureAxes,
    #[serde(default)]
    pub transform: Option<[f64; 16]>,
    #[serde(default)]
    pub level_applied: bool,
    #[serde(default)]
    pub unmirrored: bool,
    #[serde(default)]
    pub captured_unix: u64,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub quality: CaptureQuality,
    #[serde(default)]
    pub artifacts: CaptureArtifacts,
    #[serde(default)]
    pub geo: Option<CaptureGeo>,
}

impl CaptureManifest {
    /// Reads and validates `<bundle>/capture.json` (or accepts a direct path to `capture.json`).
    pub fn load(path: &Path) -> Result<(PathBuf, Self), String> {
        let (bundle_dir, manifest_path) = if path.is_file() {
            let parent = path.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
            (parent, path.to_path_buf())
        } else {
            (path.to_path_buf(), path.join(MANIFEST_NAME))
        };
        let bytes =
            read_capped(&manifest_path, MAX_MANIFEST_BYTES).map_err(|e| format!("could not read {}: {e}", manifest_path.display()))?;
        let manifest: Self = serde_json::from_slice(&bytes).map_err(|e| format!("invalid {}: {e}", manifest_path.display()))?;
        manifest.validate()?;
        Ok((bundle_dir, manifest))
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.kind != CAPTURE_KIND {
            return Err(format!("expected capture kind `{CAPTURE_KIND}`, got `{}`", self.kind));
        }
        if self.schema == 0 || self.schema > CAPTURE_SCHEMA {
            return Err(format!("unsupported capture schema {} (this BIMCraft supports schema 1..={CAPTURE_SCHEMA})", self.schema));
        }
        if self.units != "m" {
            return Err(format!("expected capture units `m`, got `{}`", self.units));
        }
        if self.axes.up != "+Y" || self.axes.forward != "+Z" || self.axes.handedness != "right" {
            return Err(format!(
                "expected right-handed +Y up / +Z forward axes, got up=`{}`, forward=`{}`, handedness=`{}`",
                self.axes.up, self.axes.forward, self.axes.handedness
            ));
        }
        if let Some(t) = self.transform
            && !t.iter().all(|v| v.is_finite())
        {
            return Err("capture transform contains non-finite numbers".into());
        }
        Ok(())
    }
}

/// Resolves a relative artifact path inside `bundle_dir`, refusing absolute paths and `..` traversal.
pub fn resolve_artifact(bundle_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let trimmed = rel.trim();
    if trimmed.is_empty() {
        return Err("artifact path is empty".into());
    }
    let rel_path = Path::new(trimmed);
    if rel_path.is_absolute() {
        return Err(format!("artifact path `{trimmed}` must be relative to the bundle directory"));
    }
    for comp in rel_path.components() {
        match comp {
            PathComponent::Normal(_) | PathComponent::CurDir => {}
            _ => return Err(format!("artifact path `{trimmed}` escapes the bundle directory")),
        }
    }
    Ok(bundle_dir.join(rel_path))
}

/// Converts HomeMaker/Kinect Y-up site metres `(+X east, +Y up, +Z south)` to
/// BIMCraft Z-up millimetres `(+X east, +Y north, +Z up)`.
#[inline]
pub fn y_up_metres_to_bim_mm(p: [f64; 3]) -> [f64; 3] {
    [p[0] * 1000.0, -p[2] * 1000.0, p[1] * 1000.0]
}

/// Reads a bounded file into memory without allocating unbounded buffers.
pub fn read_capped(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
    if len > max_bytes {
        return Err(format!("file is {} bytes, over the {} byte limit", meta.len(), max_bytes));
    }
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(len.min(1 << 20));
    let mut limited = Read::by_ref(&mut file).take((max_bytes as u64).saturating_add(1));
    limited.read_to_end(&mut out).map_err(|e| e.to_string())?;
    if out.len() > max_bytes {
        return Err(format!("file grew past the {max_bytes} byte limit while reading"));
    }
    Ok(out)
}

/// Reads a Kinect capture `cloud.ply` (Y-up metres) and converts it into a BIMCraft Z-up mm `Scan`.
pub fn read_kinect_cloud_ply(path: &Path, spacing: f64, cap: usize) -> Result<Scan, String> {
    let bytes = read_capped(path, cloud::MAX_BYTES).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut scan = cloud::read(
        &bytes,
        cloud::Format::Ply,
        &cloud::Options { scale: 1000.0, spacing: spacing.max(0.0), cap: cap.clamp(1, MAX_CLOUD_POINTS) },
    )?;
    // `cloud::read` scaled metres -> mm preserving raw (x, y, z) axes.
    // Kinect capture bundles store Y-up (+X east, +Y up, +Z south); convert to BIMCraft Z-up (+X, -Z, +Y).
    scan.origin = [scan.origin[0], -scan.origin[2], scan.origin[1]];
    for p in &mut scan.points {
        *p = [p[0], -p[2], p[1]];
    }
    Ok(scan)
}

// ---------------------------------------------------------------------------
// DXF elevation extraction & Toposolid terrain boundary helpers
// ---------------------------------------------------------------------------

/// Extracts 3D elevation samples from a capture `plan.dxf` (`ELEV` layer preferred, fallback to all
/// 3D entities if no `ELEV` layer exists), transforms them by `(scale, angle_deg, at)`, deduplicates
/// onto a horizontal grid (`>= MIN_TERRAIN_CELL_MM`), and caps to `<= max_points`.
pub fn extract_dxf_elevations(dxf: &Dxf, scale: f64, at: P2, angle_deg: f64, max_points: usize) -> Vec<[f64; 3]> {
    let has_elev_layer = dxf.entities.iter().any(|e| e.layer.eq_ignore_ascii_case("ELEV") && e.z.is_some());
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    let place = |p: P2, z: f64| -> Option<[f64; 3]> {
        let sx = p.0 * scale;
        let sy = p.1 * scale;
        let sz = z * scale;
        let wx = at.0 + sx * cos - sy * sin;
        let wy = at.1 + sx * sin + sy * cos;
        if wx.is_finite() && wy.is_finite() && sz.is_finite() { Some([wx, wy, sz]) } else { None }
    };

    let mut raw = Vec::new();
    for entity in &dxf.entities {
        if has_elev_layer && !entity.layer.eq_ignore_ascii_case("ELEV") {
            continue;
        }
        if entity.z.is_none() {
            continue;
        }
        match &entity.shape {
            DxfShape::Point(p) => {
                if let Some(z) = entity.z_at(0)
                    && let Some(w) = place(*p, z)
                {
                    raw.push(w);
                }
            }
            DxfShape::Line(a, b) => {
                if let Some(z0) = entity.z_at(0)
                    && let Some(w) = place(*a, z0)
                {
                    raw.push(w);
                }
                if let Some(z1) = entity.z_at(1)
                    && let Some(w) = place(*b, z1)
                {
                    raw.push(w);
                }
            }
            DxfShape::Polyline { pts, .. } => {
                for (i, p) in pts.iter().enumerate() {
                    if let Some(z) = entity.z_at(i)
                        && let Some(w) = place(*p, z)
                    {
                        raw.push(w);
                    }
                }
            }
            _ => {}
        }
    }
    dedup_and_cap_terrain(&raw, MIN_TERRAIN_CELL_MM, max_points.clamp(1, MAX_TERRAIN_POINTS_HARD))
}

/// Deduplicates terrain samples by horizontal grid cell (keeping minimum Z per cell), then
/// deterministically strides if the result still exceeds `max_points`.
pub fn dedup_and_cap_terrain(raw: &[[f64; 3]], min_cell_mm: f64, max_points: usize) -> Vec<[f64; 3]> {
    if raw.is_empty() || max_points == 0 {
        return Vec::new();
    }
    let cell = min_cell_mm.max(MIN_TERRAIN_CELL_MM);
    let mut cells: BTreeMap<(i64, i64), [f64; 3]> = BTreeMap::new();
    for &p in raw {
        if !p.iter().all(|v| v.is_finite()) {
            continue;
        }
        let gx = (p[0] / cell).floor() as i64;
        let gy = (p[1] / cell).floor() as i64;
        cells
            .entry((gx, gy))
            .and_modify(|cur| {
                if p[2] < cur[2] {
                    *cur = p;
                }
            })
            .or_insert(p);
    }
    let mut pts: Vec<[f64; 3]> = cells.into_values().collect();
    if pts.len() > max_points {
        let n = pts.len();
        let mut thinned = Vec::with_capacity(max_points);
        for i in 0..max_points {
            let idx = i * n / max_points;
            if let Some(&p) = pts.get(idx) {
                thinned.push(p);
            }
        }
        pts = thinned;
    }
    // Final guarantee: no two points within 2 mm of each other (satisfies `shape_ok`'s TOL = 1 mm).
    let mut safe: Vec<[f64; 3]> = Vec::with_capacity(pts.len());
    let mut fine: BTreeSet<(i64, i64)> = BTreeSet::new();
    for p in pts {
        let key = ((p[0] / 5.0).round() as i64, (p[1] / 5.0).round() as i64);
        if fine.insert(key) {
            safe.push(p);
        }
    }
    safe
}

/// Builds a padded counter-clockwise rectangular boundary strictly enclosing all `points`.
pub fn terrain_boundary(points: &[[f64; 3]], pad_mm: f64) -> Option<Vec<P2>> {
    if points.is_empty() {
        return None;
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in points {
        if !p[0].is_finite() || !p[1].is_finite() {
            continue;
        }
        min_x = min_x.min(p[0]);
        min_y = min_y.min(p[1]);
        max_x = max_x.max(p[0]);
        max_y = max_y.max(p[1]);
    }
    if !min_x.is_finite() || !max_x.is_finite() {
        return None;
    }
    let pad = pad_mm.max(TERRAIN_PAD_MM);
    let mut x0 = min_x - pad;
    let mut x1 = max_x + pad;
    let mut y0 = min_y - pad;
    let mut y1 = max_y + pad;
    if x1 - x0 < MIN_TERRAIN_SPAN_MM {
        let mid = 0.5 * (x0 + x1);
        x0 = mid - 0.5 * MIN_TERRAIN_SPAN_MM;
        x1 = mid + 0.5 * MIN_TERRAIN_SPAN_MM;
    }
    if y1 - y0 < MIN_TERRAIN_SPAN_MM {
        let mid = 0.5 * (y0 + y1);
        y0 = mid - 0.5 * MIN_TERRAIN_SPAN_MM;
        y1 = mid + 0.5 * MIN_TERRAIN_SPAN_MM;
    }
    // Counter-clockwise rectangle.
    Some(vec![P2(x0, y0), P2(x1, y0), P2(x1, y1), P2(x0, y1)])
}

// ---------------------------------------------------------------------------
// OpenDroneMap / WebODM photogrammetry import (OBJ + MTL + textures + ZIP)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct OdmOptions {
    pub slice_height_mm: f64,
    pub floor_height_mm: f64,
    pub ground_band_mm: f64,
    pub terrain_step_mm: f64,
    pub ground_percentile: f64,
    pub ground_zero: bool,
    pub up_is_y: bool,
    pub scale_mm: f64,
    pub rotation_deg: f64,
    pub at: P2,
    pub include_mesh: bool,
    pub include_cloud: bool,
    pub include_terrain: bool,
    pub max_cloud_points: usize,
    pub max_terrain_points: usize,
}

impl Default for OdmOptions {
    fn default() -> Self {
        Self {
            slice_height_mm: 1500.0,
            floor_height_mm: 50.0,
            ground_band_mm: 4000.0,
            terrain_step_mm: 2000.0,
            ground_percentile: 1.0,
            ground_zero: true,
            up_is_y: false,
            scale_mm: 1000.0,
            rotation_deg: 0.0,
            at: P2(0.0, 0.0),
            include_mesh: true,
            include_cloud: true,
            include_terrain: true,
            max_cloud_points: 200_000,
            max_terrain_points: DEFAULT_MAX_TERRAIN_POINTS,
        }
    }
}

pub struct OdmLoaded {
    pub label: String,
    pub obj_source: String,
    pub objects: Vec<MeshObject>,
    pub plan_dxf: Vec<u8>,
    pub terrain_points: Vec<[f64; 3]>,
    pub cloud_scan: Option<Scan>,
    pub triangle_count: usize,
    pub ground_datum_mm: f64,
    pub wall_segments: usize,
    pub warnings: Vec<String>,
}

struct DecodedImage {
    width: u32,
    height: u32,
    rgb: Vec<[u8; 3]>,
}

impl DecodedImage {
    fn sample(&self, u: f64, v: f64) -> [u8; 3] {
        if self.width == 0 || self.height == 0 || self.rgb.is_empty() {
            return [180, 180, 180];
        }
        let uu = u.rem_euclid(1.0);
        // OBJ V=0 is bottom, image row 0 is top.
        let vv = (1.0 - v).rem_euclid(1.0);
        let x = ((uu * f64::from(self.width)) as u32).min(self.width - 1);
        let y = ((vv * f64::from(self.height)) as u32).min(self.height - 1);
        let idx = (y as usize).saturating_mul(self.width as usize).saturating_add(x as usize);
        self.rgb.get(idx).copied().unwrap_or([180, 180, 180])
    }
}

struct MtlEntry {
    rgba: [u8; 4],
    texture: Option<DecodedImage>,
}

struct ObjTri {
    pos: [usize; 3],
    uv: Option<[usize; 3]>,
    mat: String,
}

enum ResourceStore {
    Dir(PathBuf),
    Zip(BTreeMap<String, Vec<u8>>),
}

impl ResourceStore {
    fn load_bytes(&self, rel: &str, max_bytes: usize) -> Option<Vec<u8>> {
        let clean = rel.trim().replace('\\', "/");
        if clean.is_empty() {
            return None;
        }
        match self {
            ResourceStore::Dir(dir) => {
                let path = resolve_artifact(dir, &clean).ok()?;
                read_capped(&path, max_bytes).ok()
            }
            ResourceStore::Zip(map) => {
                if let Some(b) = map.get(&clean) {
                    return (b.len() <= max_bytes).then(|| b.clone());
                }
                let file_name = Path::new(&clean).file_name()?.to_str()?;
                map.iter()
                    .find(|(k, v)| v.len() <= max_bytes && Path::new(k).file_name().and_then(|n| n.to_str()) == Some(file_name))
                    .map(|(_, v)| v.clone())
            }
        }
    }
}

fn decode_image_bytes(bytes: &[u8]) -> Option<DecodedImage> {
    if bytes.is_empty() || bytes.len() > MAX_TEXTURE_BYTES {
        return None;
    }
    // PNG signature.
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        let pm = tiny_skia::Pixmap::decode_png(bytes).ok()?;
        let (w, h) = (pm.width(), pm.height());
        if w == 0 || h == 0 || w > MAX_TEXTURE_DIM || h > MAX_TEXTURE_DIM {
            return None;
        }
        let rgb = pm.pixels().iter().map(|px| [px.red(), px.green(), px.blue()]).collect();
        return Some(DecodedImage { width: w, height: h, rgb });
    }
    // JPEG signature.
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut decoder = zune_jpeg::JpegDecoder::new(std::io::Cursor::new(bytes));
        let pixels = decoder.decode().ok()?;
        let info = decoder.info()?;
        let (w, h) = (u32::from(info.width), u32::from(info.height));
        if w == 0 || h == 0 || w > MAX_TEXTURE_DIM || h > MAX_TEXTURE_DIM {
            return None;
        }
        let n = (w as usize).saturating_mul(h as usize);
        let comps = pixels.len().checked_div(n).unwrap_or(0);
        let mut rgb = Vec::with_capacity(n);
        if comps >= 3 {
            for chunk in pixels.chunks_exact(comps).take(n) {
                rgb.push([chunk[0], chunk[1], chunk[2]]);
            }
        } else if comps == 1 {
            for &g in pixels.iter().take(n) {
                rgb.push([g, g, g]);
            }
        } else {
            return None;
        }
        return Some(DecodedImage { width: w, height: h, rgb });
    }
    None
}

fn find_obj_in_dir(dir: &Path) -> Option<PathBuf> {
    const PREFERRED: &[&str] = &["odm_textured_model_geo.obj", "odm_textured_model.obj", "model.obj"];
    for name in PREFERRED {
        let direct = dir.join(name);
        if direct.is_file() {
            return Some(direct);
        }
        let nested = dir.join("odm_texturing").join(name);
        if nested.is_file() {
            return Some(nested);
        }
    }
    // Bounded walk up to depth 3 and at most 512 entries so hostile root paths never scan the whole disk.
    let mut queue = vec![(dir.to_path_buf(), 0usize)];
    let mut visited = 0usize;
    let mut fallback: Option<PathBuf> = None;
    while let Some((cur, depth)) = queue.pop() {
        let Ok(entries) = fs::read_dir(&cur) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries.take(512).filter_map(Result::ok).map(|e| e.path()).collect();
        children.sort();
        for p in children {
            visited += 1;
            if visited > 512 {
                return fallback;
            }
            if p.is_file() {
                if let Some(ext) = p.extension().and_then(|e| e.to_str())
                    && ext.eq_ignore_ascii_case("obj")
                {
                    if let Some(fname) = p.file_name().and_then(|n| n.to_str())
                        && PREFERRED.iter().any(|pref| fname.eq_ignore_ascii_case(pref))
                    {
                        return Some(p);
                    }
                    if fallback.is_none() {
                        fallback = Some(p);
                    }
                }
            } else if p.is_dir() && depth < 3 {
                queue.push((p, depth + 1));
            }
        }
    }
    fallback
}

fn open_odm_source(path: &Path) -> Result<(String, String, String, ResourceStore), String> {
    if path.is_dir() {
        let obj_path = find_obj_in_dir(path).ok_or_else(|| format!("no .obj photogrammetry model found inside {}", path.display()))?;
        let label = path.file_name().and_then(|n| n.to_str()).filter(|s| !s.trim().is_empty()).unwrap_or("odm").to_string();
        let bytes = read_capped(&obj_path, MAX_OBJ_BYTES).map_err(|e| format!("{}: {e}", obj_path.display()))?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let parent = obj_path.parent().map(Path::to_path_buf).unwrap_or_else(|| path.to_path_buf());
        return Ok((label, obj_path.display().to_string(), text, ResourceStore::Dir(parent)));
    }
    if !path.is_file() {
        return Err(format!("ODM path does not exist: {}", path.display()));
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let label = path.file_stem().and_then(|n| n.to_str()).filter(|s| !s.trim().is_empty()).unwrap_or("odm").to_string();
    if ext == "zip" {
        let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("invalid zip {}: {e}", path.display()))?;
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let mut total: usize = 0;
        let mut obj_key: Option<String> = None;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().map_err(|e| e.to_string())?.replace('\\', "/");
            let lower = name.to_ascii_lowercase();
            let keep = lower.ends_with(".obj")
                || lower.ends_with(".mtl")
                || lower.ends_with(".png")
                || lower.ends_with(".jpg")
                || lower.ends_with(".jpeg");
            if !keep {
                continue;
            }
            let remaining = MAX_OBJ_BYTES.saturating_sub(total);
            let mut buf = Vec::new();
            let mut limited = entry.by_ref().take((remaining as u64).saturating_add(1));
            limited.read_to_end(&mut buf).map_err(|e| e.to_string())?;
            if buf.len() > remaining {
                return Err(format!("zip {} exceeds the {MAX_OBJ_BYTES} byte unpack limit", path.display()));
            }
            total = total.saturating_add(buf.len());
            if lower.ends_with(".obj")
                && (obj_key.is_none() || lower.ends_with("odm_textured_model_geo.obj") || lower.ends_with("odm_textured_model.obj"))
            {
                obj_key = Some(name.clone());
            }
            files.insert(name, buf);
        }
        let chosen = obj_key.ok_or_else(|| format!("zip {} contains no .obj file", path.display()))?;
        let obj_bytes = files.remove(&chosen).ok_or_else(|| "missing chosen obj in zip".to_string())?;
        let text = String::from_utf8_lossy(&obj_bytes).into_owned();
        return Ok((label, format!("{}!{chosen}", path.display()), text, ResourceStore::Zip(files)));
    }
    if ext == "obj" {
        let bytes = read_capped(path, MAX_OBJ_BYTES).map_err(|e| format!("{}: {e}", path.display()))?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let parent = path.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
        return Ok((label, path.display().to_string(), text, ResourceStore::Dir(parent)));
    }
    Err(format!("expected an ODM directory, .obj, or .zip archive, got `{}`", path.display()))
}

fn parse_mtl_entries(text: &str, store: &ResourceStore, load_textures: bool, out: &mut BTreeMap<String, MtlEntry>) {
    let mut current: Option<String> = None;
    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(tag) = parts.next() else {
            continue;
        };
        match tag {
            "newmtl" => {
                let name = line.strip_prefix("newmtl").unwrap_or("").trim().to_string();
                if !name.is_empty() {
                    out.entry(name.clone()).or_insert(MtlEntry { rgba: [190, 190, 190, 255], texture: None });
                    current = Some(name);
                }
            }
            "Kd" => {
                if let Some(cur) = &current
                    && let (Some(r), Some(g), Some(b)) = (
                        parts.next().and_then(|s| s.parse::<f64>().ok()),
                        parts.next().and_then(|s| s.parse::<f64>().ok()),
                        parts.next().and_then(|s| s.parse::<f64>().ok()),
                    )
                    && let Some(entry) = out.get_mut(cur)
                {
                    let to_u8 = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                    entry.rgba[0] = to_u8(r);
                    entry.rgba[1] = to_u8(g);
                    entry.rgba[2] = to_u8(b);
                }
            }
            "d" => {
                if let Some(cur) = &current
                    && let Some(a) = parts.next().and_then(|s| s.parse::<f64>().ok())
                    && let Some(entry) = out.get_mut(cur)
                {
                    entry.rgba[3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
            "Tr" => {
                if let Some(cur) = &current
                    && let Some(tr) = parts.next().and_then(|s| s.parse::<f64>().ok())
                    && let Some(entry) = out.get_mut(cur)
                {
                    entry.rgba[3] = ((1.0 - tr).clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
            "map_Kd" if load_textures => {
                if let Some(cur) = &current {
                    let rest = line.strip_prefix("map_Kd").unwrap_or("").trim();
                    // Handle optional flags like `-s 1 1 1 tex.png` by taking the last token if spaces exist,
                    // falling back to full trimmed remainder for filenames containing spaces.
                    let candidate =
                        if store.load_bytes(rest, MAX_TEXTURE_BYTES).is_some() { Some(rest) } else { rest.split_whitespace().last() };
                    if let Some(tex_rel) = candidate
                        && let Some(bytes) = store.load_bytes(tex_rel, MAX_TEXTURE_BYTES)
                        && let Some(img) = decode_image_bytes(&bytes)
                        && let Some(entry) = out.get_mut(cur)
                    {
                        entry.texture = Some(img);
                    }
                }
            }
            _ => {}
        }
    }
}

fn resolve_obj_index(raw: isize, len: usize) -> Option<usize> {
    if raw > 0 {
        let idx = (raw as usize).checked_sub(1)?;
        (idx < len).then_some(idx)
    } else if raw < 0 {
        let back = raw.unsigned_abs();
        len.checked_sub(back)
    } else {
        None
    }
}

/// Loads an OpenDroneMap / WebODM photogrammetry OBJ (from file, folder, or zip), drops unreferenced
/// vertices, normalizes coordinates & percentile ground datum, slices a millimetre `plan.dxf`
/// (`WALL`, `FLOOR`, `ELEV`), samples ground terrain points, builds BIMCraft mesh objects, and
/// optionally samples a texture-colored RGB `PointCloud` scan.
pub fn load_odm(path: &Path, opts: &OdmOptions) -> Result<OdmLoaded, String> {
    let (label, obj_source, obj_text, store) = open_odm_source(path)?;
    let mut raw_verts: Vec<[f64; 3]> = Vec::new();
    let mut raw_uvs: Vec<[f64; 2]> = Vec::new();
    let mut tris: Vec<ObjTri> = Vec::new();
    let mut mtl_libs: Vec<String> = Vec::new();
    let mut active_mat = "Default".to_string();
    let mut warnings = Vec::new();

    for raw_line in obj_text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(tag) = parts.next() else {
            continue;
        };
        match tag {
            "v" => {
                if raw_verts.len() >= MAX_ODM_VERTICES {
                    return Err(format!("OBJ exceeds {MAX_ODM_VERTICES} vertices"));
                }
                if let (Some(x), Some(y), Some(z)) = (
                    parts.next().and_then(|s| s.parse::<f64>().ok()),
                    parts.next().and_then(|s| s.parse::<f64>().ok()),
                    parts.next().and_then(|s| s.parse::<f64>().ok()),
                ) && x.is_finite()
                    && y.is_finite()
                    && z.is_finite()
                {
                    raw_verts.push([x, y, z]);
                }
            }
            "vt" => {
                if let (Some(u), Some(v)) =
                    (parts.next().and_then(|s| s.parse::<f64>().ok()), parts.next().and_then(|s| s.parse::<f64>().ok()))
                    && u.is_finite()
                    && v.is_finite()
                {
                    raw_uvs.push([u, v]);
                }
            }
            "mtllib" => {
                let lib = line.strip_prefix("mtllib").unwrap_or("").trim();
                if !lib.is_empty() {
                    mtl_libs.push(lib.to_string());
                }
            }
            "usemtl" => {
                let name = line.strip_prefix("usemtl").unwrap_or("").trim();
                active_mat = if name.is_empty() { "Default".to_string() } else { name.to_string() };
            }
            "f" => {
                let mut face_pos = Vec::new();
                let mut face_uv = Vec::new();
                let mut all_uv = true;
                for tok in parts {
                    let mut segs = tok.split('/');
                    let Some(v_raw) = segs.next().and_then(|s| s.parse::<isize>().ok()) else {
                        face_pos.clear();
                        break;
                    };
                    let Some(vi) = resolve_obj_index(v_raw, raw_verts.len()) else {
                        face_pos.clear();
                        break;
                    };
                    face_pos.push(vi);
                    if let Some(vt_str) = segs.next()
                        && !vt_str.is_empty()
                        && let Ok(vt_raw) = vt_str.parse::<isize>()
                        && let Some(ti) = resolve_obj_index(vt_raw, raw_uvs.len())
                    {
                        face_uv.push(ti);
                    } else {
                        all_uv = false;
                    }
                }
                if face_pos.len() >= 3 {
                    for k in 1..(face_pos.len() - 1) {
                        if tris.len() >= MAX_ODM_TRIANGLES {
                            warnings.push(format!("truncated OBJ at {MAX_ODM_TRIANGLES} triangles"));
                            break;
                        }
                        let uv =
                            if all_uv && face_uv.len() == face_pos.len() { Some([face_uv[0], face_uv[k], face_uv[k + 1]]) } else { None };
                        tris.push(ObjTri { pos: [face_pos[0], face_pos[k], face_pos[k + 1]], uv, mat: active_mat.clone() });
                    }
                }
            }
            _ => {}
        }
    }

    if tris.is_empty() {
        return Err(format!("OBJ `{obj_source}` contains no valid triangles"));
    }

    // Retain only vertices referenced by triangles (drops loose photogrammetry outlier points).
    let mut used = vec![false; raw_verts.len()];
    for t in &tris {
        for &vi in &t.pos {
            if let Some(slot) = used.get_mut(vi) {
                *slot = true;
            }
        }
    }
    let scale = if opts.scale_mm.is_finite() && opts.scale_mm > 0.0 { opts.scale_mm } else { 1000.0 };
    let (sin, cos) = opts.rotation_deg.to_radians().sin_cos();

    // First pass: scale, orient to Z-up, and compute XY centroid & percentile ground datum.
    let mut transformed: Vec<[f64; 3]> = Vec::with_capacity(raw_verts.len());
    let mut zs: Vec<f64> = Vec::with_capacity(raw_verts.len());
    for (i, v) in raw_verts.iter().enumerate() {
        let p = if opts.up_is_y { [v[0] * scale, -v[2] * scale, v[1] * scale] } else { [v[0] * scale, v[1] * scale, v[2] * scale] };
        if used.get(i).copied().unwrap_or(false) {
            zs.push(p[2]);
        }
        transformed.push(p);
    }
    let ground_datum_mm =
        if opts.ground_zero && !zs.is_empty() { percentile_value(&mut zs, opts.ground_percentile.clamp(0.0, 50.0)) } else { 0.0 };
    // Center very large UTM coordinates around local origin before placing at `opts.at`,
    // matching BIMCraft's precision limits when ODM writes georeferenced UTM coordinates.
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for (i, p) in transformed.iter().enumerate() {
        if used.get(i).copied().unwrap_or(false) {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
    }
    let mid_x = if min_x.is_finite() && max_x.is_finite() && min_x.abs().max(max_x.abs()) > 1e7 {
        warnings.push("centred large georeferenced XY coordinates onto local site origin".into());
        0.5 * (min_x + max_x)
    } else {
        0.0
    };
    let mid_y = if min_y.is_finite() && max_y.is_finite() && min_y.abs().max(max_y.abs()) > 1e7 { 0.5 * (min_y + max_y) } else { 0.0 };
    for p in &mut transformed {
        let lx = p[0] - mid_x;
        let ly = p[1] - mid_y;
        p[0] = opts.at.0 + lx * cos - ly * sin;
        p[1] = opts.at.1 + lx * sin + ly * cos;
        p[2] -= ground_datum_mm;
    }

    // Load MTL materials & textures.
    let mut materials: BTreeMap<String, MtlEntry> = BTreeMap::new();
    for lib in &mtl_libs {
        if let Some(bytes) = store.load_bytes(lib, MAX_MANIFEST_BYTES) {
            let text = String::from_utf8_lossy(&bytes);
            parse_mtl_entries(&text, &store, opts.include_cloud, &mut materials);
        }
    }

    // Slice horizontal wall & floor plan lines and sample ground-band terrain points.
    let wall_segs = slice_triangles_z(&transformed, &tris, opts.slice_height_mm, MAX_SLICE_SEGMENTS);
    let floor_segs = slice_triangles_z(&transformed, &tris, opts.floor_height_mm, MAX_SLICE_SEGMENTS / 2);
    let ground_pts = sample_ground_band(
        &transformed,
        &used,
        opts.ground_band_mm,
        opts.terrain_step_mm,
        opts.max_terrain_points.clamp(1, MAX_TERRAIN_POINTS_HARD),
    );
    let plan_dxf = write_plan_dxf_mm(&wall_segs, &floor_segs, &ground_pts, opts.slice_height_mm, opts.floor_height_mm);

    // Build BIMCraft mesh objects (grouped by material, split into chunks <= MAX_TRIANGLES).
    let mut objects = Vec::new();
    if opts.include_mesh {
        let stride = if tris.len() > MAX_ODM_MESH_TRIS {
            let s = tris.len().div_ceil(MAX_ODM_MESH_TRIS);
            warnings.push(format!("strided ODM solid mesh by {s}x to stay responsive ({} source triangles)", tris.len()));
            s
        } else {
            1
        };
        let mut by_mat: BTreeMap<String, Vec<[[f64; 3]; 3]>> = BTreeMap::new();
        for t in tris.iter().step_by(stride) {
            if let (Some(&a), Some(&b), Some(&c)) = (transformed.get(t.pos[0]), transformed.get(t.pos[1]), transformed.get(t.pos[2])) {
                by_mat.entry(t.mat.clone()).or_default().push([a, b, c]);
            }
        }
        let mut part_idx = 1usize;
        for (mat_name, mat_tris) in by_mat {
            let rgba = materials.get(&mat_name).map(|m| m.rgba);
            for chunk in mat_tris.chunks(MAX_TRIANGLES.saturating_sub(1).max(1)) {
                let obj_name = if part_idx == 1 { label.clone() } else { format!("{label}_{part_idx}") };
                objects.push(MeshObject {
                    name: obj_name,
                    parts: vec![MeshPart { material: MeshMaterial { name: mat_name.clone(), rgba }, tris: chunk.to_vec() }],
                });
                part_idx += 1;
            }
        }
    }

    // Build texture-colored RGB PointCloud scan from triangle centroids.
    let cloud_scan = if opts.include_cloud {
        let cap = opts.max_cloud_points.clamp(1, MAX_CLOUD_POINTS);
        let stride = tris.len().div_ceil(cap).max(1);
        let mut pts = Vec::with_capacity(tris.len().min(cap));
        let mut cols = Vec::with_capacity(tris.len().min(cap));
        for t in tris.iter().step_by(stride) {
            if let (Some(&a), Some(&b), Some(&c)) = (transformed.get(t.pos[0]), transformed.get(t.pos[1]), transformed.get(t.pos[2])) {
                let centroid = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0];
                let rgb = sample_tri_color(&materials, &raw_uvs, t);
                pts.push(centroid);
                cols.push(rgb);
            }
        }
        build_scan_from_world_mm(&pts, Some(&cols)).ok()
    } else {
        None
    };

    Ok(OdmLoaded {
        label,
        obj_source,
        objects,
        plan_dxf,
        terrain_points: if opts.include_terrain { ground_pts } else { Vec::new() },
        cloud_scan,
        triangle_count: tris.len(),
        ground_datum_mm,
        wall_segments: wall_segs.len(),
        warnings,
    })
}

fn sample_tri_color(materials: &BTreeMap<String, MtlEntry>, uvs: &[[f64; 2]], t: &ObjTri) -> [u8; 3] {
    if let Some(mat) = materials.get(&t.mat) {
        if let (Some(tex), Some([u0, u1, u2])) = (&mat.texture, t.uv)
            && let (Some(&a), Some(&b), Some(&c)) = (uvs.get(u0), uvs.get(u1), uvs.get(u2))
        {
            let u = (a[0] + b[0] + c[0]) / 3.0;
            let v = (a[1] + b[1] + c[1]) / 3.0;
            return tex.sample(u, v);
        }
        return [mat.rgba[0], mat.rgba[1], mat.rgba[2]];
    }
    [180, 180, 180]
}

fn slice_triangles_z(verts: &[[f64; 3]], tris: &[ObjTri], z_cut: f64, max_segments: usize) -> Vec<([f64; 2], [f64; 2])> {
    let mut segs = Vec::new();
    for t in tris {
        if segs.len() >= max_segments {
            break;
        }
        let (Some(&a), Some(&b), Some(&c)) = (verts.get(t.pos[0]), verts.get(t.pos[1]), verts.get(t.pos[2])) else {
            continue;
        };
        let corners = [a, b, c];
        let mut hits: [[f64; 2]; 2] = [[0.0, 0.0]; 2];
        let mut count = 0usize;
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let p0 = corners[i];
            let p1 = corners[j];
            let d0 = p0[2] - z_cut;
            let d1 = p1[2] - z_cut;
            if (d0 >= 0.0 && d1 < 0.0) || (d0 < 0.0 && d1 >= 0.0) {
                let denom = d0 - d1;
                if denom.abs() > 1e-9 {
                    let frac = d0 / denom;
                    let x = p0[0] + frac * (p1[0] - p0[0]);
                    let y = p0[1] + frac * (p1[1] - p0[1]);
                    if count < 2 && x.is_finite() && y.is_finite() {
                        hits[count] = [x, y];
                        count += 1;
                    }
                }
            }
        }
        if count == 2 {
            let dx = hits[1][0] - hits[0][0];
            let dy = hits[1][1] - hits[0][1];
            if dx * dx + dy * dy > 1.0 {
                segs.push((hits[0], hits[1]));
            }
        }
    }
    segs
}

fn sample_ground_band(verts: &[[f64; 3]], used: &[bool], ground_band_mm: f64, step_mm: f64, max_points: usize) -> Vec<[f64; 3]> {
    let band = ground_band_mm.max(100.0);
    let cell = step_mm.max(MIN_TERRAIN_CELL_MM);
    let mut raw = Vec::new();
    for (i, &p) in verts.iter().enumerate() {
        if used.get(i).copied().unwrap_or(false) && p[2].is_finite() && p[2] >= -band && p[2] <= band {
            raw.push(p);
        }
    }
    dedup_and_cap_terrain(&raw, cell, max_points)
}

/// Emits a clean ASCII AutoCAD R12 (`AC1009`) DXF in millimetres (`$INSUNITS = 4`)
/// with `WALL`, `FLOOR`, and `ELEV` layers matching the `homemaker.capture` contract.
pub fn write_plan_dxf_mm(
    walls: &[([f64; 2], [f64; 2])],
    floors: &[([f64; 2], [f64; 2])],
    elevs: &[[f64; 3]],
    wall_z: f64,
    floor_z: f64,
) -> Vec<u8> {
    let mut out = String::with_capacity(4096 + (walls.len() + floors.len() + elevs.len()) * 96);
    out.push_str(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
         0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n70\n3\n\
         0\nLAYER\n2\nWALL\n70\n0\n62\n7\n6\nCONTINUOUS\n\
         0\nLAYER\n2\nFLOOR\n70\n0\n62\n8\n6\nCONTINUOUS\n\
         0\nLAYER\n2\nELEV\n70\n0\n62\n3\n6\nCONTINUOUS\n\
         0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    for &(a, b) in walls {
        out.push_str(&format!(
            "0\nLINE\n8\nWALL\n10\n{:.2}\n20\n{:.2}\n30\n{:.2}\n11\n{:.2}\n21\n{:.2}\n31\n{:.2}\n",
            a[0], a[1], wall_z, b[0], b[1], wall_z
        ));
    }
    for &(a, b) in floors {
        out.push_str(&format!(
            "0\nLINE\n8\nFLOOR\n10\n{:.2}\n20\n{:.2}\n30\n{:.2}\n11\n{:.2}\n21\n{:.2}\n31\n{:.2}\n",
            a[0], a[1], floor_z, b[0], b[1], floor_z
        ));
    }
    for &p in elevs {
        out.push_str(&format!("0\nPOINT\n8\nELEV\n10\n{:.2}\n20\n{:.2}\n30\n{:.2}\n", p[0], p[1], p[2]));
    }
    out.push_str("0\nENDSEC\n0\nEOF\n");
    out.into_bytes()
}

/// Builds an in-memory BIMCraft `Scan` from world-mm points and optional RGB colors.
pub fn build_scan_from_world_mm(points: &[[f64; 3]], colours: Option<&[[u8; 3]]>) -> Result<Scan, String> {
    if points.is_empty() {
        return Err("cannot create an empty point cloud".into());
    }
    if points.len() > MAX_CLOUD_POINTS {
        return Err(format!("point cloud has {} points, over the {MAX_CLOUD_POINTS} limit", points.len()));
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in points {
        for k in 0..3 {
            if !p[k].is_finite() {
                return Err("point cloud contains non-finite coordinates".into());
            }
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let origin = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1]), 0.5 * (lo[2] + hi[2])];
    let mut rel = Vec::with_capacity(points.len());
    for p in points {
        rel.push([(p[0] - origin[0]) as f32, (p[1] - origin[1]) as f32, (p[2] - origin[2]) as f32]);
    }
    let cols = colours.map(|c| c.to_vec());
    Ok(Scan { origin, points: rel, colours: cols, read: points.len() })
}

/// Writes a HomeMaker-compatible `homemaker.capture` schema-1 bundle directory (`capture.json`,
/// `plan.dxf`, and optional Y-up `cloud.ply` in metres).
pub fn write_capture_bundle(
    out_dir: &Path,
    source_label: &str,
    plan_dxf: &[u8],
    cloud_scan: Option<&Scan>,
    warnings: &[String],
) -> Result<(), String> {
    fs::create_dir_all(out_dir).map_err(|e| format!("could not create {}: {e}", out_dir.display()))?;
    fs::write(out_dir.join("plan.dxf"), plan_dxf).map_err(|e| format!("could not write plan.dxf: {e}"))?;
    let cloud_ply = if let Some(scan) = cloud_scan {
        let mut pts = Vec::with_capacity(scan.points.len());
        let mut cols = Vec::with_capacity(scan.points.len());
        for (i, p) in scan.points.iter().enumerate() {
            let wx = scan.origin[0] + f64::from(p[0]);
            let wy = scan.origin[1] + f64::from(p[1]);
            let wz = scan.origin[2] + f64::from(p[2]);
            // Convert BIMCraft Z-up mm -> HomeMaker Y-up metres: (x/1000, z/1000, -y/1000).
            pts.push([wx / 1000.0, wz / 1000.0, -wy / 1000.0]);
            let c = scan.colours.as_ref().and_then(|v| v.get(i).copied()).unwrap_or([180, 180, 180]);
            cols.push(c);
        }
        write_colored_ply_raw(&out_dir.join("cloud.ply"), &pts, &cols)?;
        Some("cloud.ply".to_string())
    } else {
        None
    };
    let manifest = CaptureManifest {
        kind: CAPTURE_KIND.to_string(),
        schema: CAPTURE_SCHEMA,
        units: "m".to_string(),
        axes: CaptureAxes { up: "+Y".into(), forward: "+Z".into(), handedness: "right".into() },
        transform: Some([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
        level_applied: true,
        unmirrored: true,
        captured_unix: 0,
        source: Some(source_label.to_string()),
        quality: CaptureQuality { warnings: warnings.to_vec(), ..CaptureQuality::default() },
        artifacts: CaptureArtifacts { plan_dxf: Some("plan.dxf".into()), mesh_glb: None, cloud_ply, trajectory_ply: None },
        geo: None,
    };
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(out_dir.join(MANIFEST_NAME), json).map_err(|e| format!("could not write {MANIFEST_NAME}: {e}"))?;
    Ok(())
}

/// Writes a binary little-endian PLY point cloud with RGB colors (coordinates written as-is).
pub fn write_colored_ply_raw(path: &Path, points: &[[f64; 3]], colors: &[[u8; 3]]) -> Result<(), String> {
    let mut file = fs::File::create(path).map_err(|e| format!("could not create {}: {e}", path.display()))?;
    let header = format!(
        "ply\nformat binary_little_endian 1.0\nelement vertex {}\n\
         property float x\nproperty float y\nproperty float z\n\
         property uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n",
        points.len()
    );
    file.write_all(header.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(points.len().min(65536) * 15);
    for (i, p) in points.iter().enumerate() {
        buf.extend_from_slice(&(p[0] as f32).to_le_bytes());
        buf.extend_from_slice(&(p[1] as f32).to_le_bytes());
        buf.extend_from_slice(&(p[2] as f32).to_le_bytes());
        let c = colors.get(i).copied().unwrap_or([180, 180, 180]);
        buf.extend_from_slice(&c);
        if buf.len() >= 65536 * 15 {
            file.write_all(&buf).map_err(|e| e.to_string())?;
            buf.clear();
        }
    }
    if !buf.is_empty() {
        file.write_all(&buf).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Capture discovery, building footprint, and vertical auto-seating
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize)]
pub struct CaptureGroup {
    pub name: String,
    pub cad_ids: Vec<Id>,
    pub cloud_ids: Vec<Id>,
    pub mesh_ids: Vec<Id>,
    pub toposolid_ids: Vec<Id>,
    pub deviation_ids: Vec<Id>,
}

impl CaptureGroup {
    pub fn all_ids(&self) -> Vec<Id> {
        let mut out = Vec::with_capacity(self.cad_ids.len() + self.cloud_ids.len() + self.mesh_ids.len() + self.toposolid_ids.len());
        out.extend_from_slice(&self.cad_ids);
        out.extend_from_slice(&self.cloud_ids);
        out.extend_from_slice(&self.mesh_ids);
        out.extend_from_slice(&self.toposolid_ids);
        out
    }
}

/// Parses the `<name>` segment from a `capture:<name>:<role>` identifier.
pub fn parse_tagged_name<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(prefix)?;
    let name = rest.split(':').next()?;
    (!name.is_empty()).then_some(name)
}

/// Returns the capture group name if `e` was imported as part of a reality capture.
pub fn capture_name_of(e: &Element) -> Option<&str> {
    match e {
        Element::CadImport(ci) => parse_tagged_name(&ci.cad, CAPTURE_PREFIX),
        Element::PointCloud(pc) => parse_tagged_name(&pc.cloud, CAPTURE_PREFIX),
        Element::Component(cp) => parse_tagged_name(&cp.family, CAPTURE_PREFIX),
        Element::Toposolid(t) => parse_tagged_name(&t.name, CAPTURE_PREFIX),
        _ => None,
    }
}

/// Returns the deviation heatmap group name if `e` is a generated deviation heatmap cloud.
pub fn deviation_name_of(e: &Element) -> Option<&str> {
    match e {
        Element::PointCloud(pc) => parse_tagged_name(&pc.cloud, DEVIATION_PREFIX),
        _ => None,
    }
}

pub fn is_capture_or_deviation(e: &Element) -> bool {
    capture_name_of(e).is_some() || deviation_name_of(e).is_some()
}

/// Lists all capture groups present in `m`, sorted by capture name.
pub fn list_captures(m: &Model) -> Vec<CaptureGroup> {
    let mut groups: BTreeMap<String, CaptureGroup> = BTreeMap::new();
    for (&id, e) in m.elements.iter() {
        if let Some(name) = capture_name_of(e) {
            let entry =
                groups.entry(name.to_string()).or_insert_with(|| CaptureGroup { name: name.to_string(), ..CaptureGroup::default() });
            match e {
                Element::CadImport(_) => entry.cad_ids.push(id),
                Element::PointCloud(_) => entry.cloud_ids.push(id),
                Element::Component(_) => entry.mesh_ids.push(id),
                Element::Toposolid(_) => entry.toposolid_ids.push(id),
                _ => {}
            }
        } else if let Some(name) = deviation_name_of(e) {
            let entry =
                groups.entry(name.to_string()).or_insert_with(|| CaptureGroup { name: name.to_string(), ..CaptureGroup::default() });
            entry.deviation_ids.push(id);
        }
    }
    groups.into_values().collect()
}

/// Computes the padded XY footprint AABB of authored floor-level building elements (never captures).
pub fn building_footprint(m: &Model, level: Option<Guid>, margin_mm: f64) -> Option<([f64; 2], [f64; 2])> {
    let mut lo = [f64::INFINITY, f64::INFINITY];
    let mut hi = [f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut extend = |p: P2| {
        if p.0.is_finite() && p.1.is_finite() {
            lo[0] = lo[0].min(p.0);
            lo[1] = lo[1].min(p.1);
            hi[0] = hi[0].max(p.0);
            hi[1] = hi[1].max(p.1);
        }
    };
    for (_, e) in m.elements.iter() {
        if is_capture_or_deviation(e) {
            continue;
        }
        match e {
            Element::Wall(w) if level.is_none_or(|l| w.level == l) => {
                extend(w.start);
                extend(w.end);
            }
            Element::Floor(f) if level.is_none_or(|l| f.level == l) => {
                for &p in &f.boundary {
                    extend(p);
                }
            }
            Element::Column(c) if level.is_none_or(|l| c.level == l) => extend(c.at),
            Element::StructuralColumn(c) if level.is_none_or(|l| c.level == l) => extend(c.at),
            Element::Footing(f) if level.is_none_or(|l| f.level == l) => extend(f.at),
            _ => {}
        }
    }
    if !lo[0].is_finite() || !hi[0].is_finite() {
        return None;
    }
    let pad = margin_mm.max(0.0);
    Some(([lo[0] - pad, lo[1] - pad], [hi[0] + pad, hi[1] + pad]))
}

/// Computes the XY bounds of a capture group from its `Toposolid`, `PointCloud`, `CadImport`, and `Component` elements.
pub fn capture_bounds_xy(m: &Model, group: &CaptureGroup) -> Option<([f64; 2], [f64; 2])> {
    let mut lo = [f64::INFINITY, f64::INFINITY];
    let mut hi = [f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut extend = |x: f64, y: f64| {
        if x.is_finite() && y.is_finite() {
            lo[0] = lo[0].min(x);
            lo[1] = lo[1].min(y);
            hi[0] = hi[0].max(x);
            hi[1] = hi[1].max(y);
        }
    };
    for &id in &group.toposolid_ids {
        if let Some(Element::Toposolid(t)) = m.elements.get(id) {
            for p in &t.boundary {
                extend(p.0, p.1);
            }
        }
    }
    for &id in &group.cloud_ids {
        if let Some(Element::PointCloud(pc)) = m.elements.get(id)
            && let Some(cloud) = m.clouds.get(&pc.cloud)
        {
            let (clo, chi) = cloud.bounds();
            let (sin, cos) = pc.angle.to_radians().sin_cos();
            for x in [clo[0], chi[0]] {
                for y in [clo[1], chi[1]] {
                    let wx = pc.at.0 + x * cos - y * sin;
                    let wy = pc.at.1 + x * sin + y * cos;
                    extend(wx, wy);
                }
            }
        }
    }
    for &id in &group.cad_ids {
        if let Some(Element::CadImport(ci)) = m.elements.get(id)
            && let Some(cad) = m.cads.get(&ci.cad)
            && let Some([a, b]) = cad.bulk()
        {
            let place = bimcraft_core::model::cad_place(ci);
            for p in [a, b, P2(a.0, b.1), P2(b.0, a.1)] {
                let w = place(p);
                extend(w.0, w.1);
            }
        }
    }
    for &id in &group.mesh_ids {
        if let Some(Element::Component(cp)) = m.elements.get(id) {
            extend(cp.at.0, cp.at.1);
        }
    }
    (lo[0].is_finite() && hi[0].is_finite()).then_some((lo, hi))
}

/// Samples capture ground elevations inside `footprint`, binned into `cell_mm` horizontal cells
/// (minimum Z per cell), returning `(percentile_z_mm, cell_count)`.
pub fn sample_capture_ground_z(
    m: &Model,
    group: &CaptureGroup,
    footprint: ([f64; 2], [f64; 2]),
    cell_mm: f64,
    percentile: f64,
) -> Option<(f64, usize)> {
    let cell = cell_mm.max(50.0);
    let (lo, hi) = footprint;
    let mut cells: BTreeMap<(i64, i64), f64> = BTreeMap::new();
    let record = |cells: &mut BTreeMap<(i64, i64), f64>, x: f64, y: f64, z: f64| {
        if x >= lo[0] && x <= hi[0] && y >= lo[1] && y <= hi[1] && z.is_finite() {
            let key = ((x / cell).floor() as i64, (y / cell).floor() as i64);
            cells.entry(key).and_modify(|cur| *cur = cur.min(z)).or_insert(z);
        }
    };

    // Prefer PointCloud and Mesh vertices when present, plus Toposolid survey points.
    for &id in &group.cloud_ids {
        if let Some(Element::PointCloud(pc)) = m.elements.get(id)
            && let Some(cloud) = m.clouds.get(&pc.cloud)
        {
            let base_z = m.elevation(pc.level) + pc.offset;
            let (sin, cos) = pc.angle.to_radians().sin_cos();
            for p in cloud.points() {
                let lx = f64::from(p[0]);
                let ly = f64::from(p[1]);
                let wx = pc.at.0 + lx * cos - ly * sin;
                let wy = pc.at.1 + lx * sin + ly * cos;
                let wz = base_z + f64::from(p[2]);
                record(&mut cells, wx, wy, wz);
            }
        }
    }
    for &id in &group.mesh_ids {
        if let Some(Element::Component(cp)) = m.elements.get(id)
            && let Some(fam) = m.families.get(&cp.family)
        {
            let base_z = m.elevation(cp.level) + cp.offset;
            let (sin, cos) = cp.angle.to_radians().sin_cos();
            for form in &fam.forms {
                for tri in form.mesh.iter() {
                    for v in tri {
                        let wx = cp.at.0 + v[0] * cos - v[1] * sin;
                        let wy = cp.at.1 + v[0] * sin + v[1] * cos;
                        let wz = base_z + v[2];
                        record(&mut cells, wx, wy, wz);
                    }
                }
            }
        }
    }
    if cells.is_empty() {
        for &id in &group.toposolid_ids {
            if let Some(Element::Toposolid(t)) = m.elements.get(id) {
                let base_z = m.elevation(t.level) + t.offset;
                for sp in &t.shape.points {
                    record(&mut cells, sp.at.0, sp.at.1, base_z + sp.z);
                }
            }
        }
    }
    if cells.is_empty() {
        return None;
    }
    let mut zs: Vec<f64> = cells.into_values().collect();
    let count = zs.len();
    let val = percentile_value(&mut zs, percentile.clamp(0.0, 100.0));
    Some((val, count))
}

/// Collects world-mm sample points from a capture group's `PointCloud`s and/or `Component` meshes.
pub fn collect_capture_points(m: &Model, group: &CaptureGroup, max_samples: usize) -> Vec<[f64; 3]> {
    let mut raw = Vec::new();
    for &id in &group.cloud_ids {
        if let Some(Element::PointCloud(pc)) = m.elements.get(id)
            && let Some(cloud) = m.clouds.get(&pc.cloud)
        {
            let base_z = m.elevation(pc.level) + pc.offset;
            let (sin, cos) = pc.angle.to_radians().sin_cos();
            for p in cloud.points() {
                let lx = f64::from(p[0]);
                let ly = f64::from(p[1]);
                raw.push([pc.at.0 + lx * cos - ly * sin, pc.at.1 + lx * sin + ly * cos, base_z + f64::from(p[2])]);
            }
        }
    }
    if raw.is_empty() {
        for &id in &group.mesh_ids {
            if let Some(Element::Component(cp)) = m.elements.get(id)
                && let Some(fam) = m.families.get(&cp.family)
            {
                let base_z = m.elevation(cp.level) + cp.offset;
                let (sin, cos) = cp.angle.to_radians().sin_cos();
                for form in &fam.forms {
                    for tri in form.mesh.iter() {
                        let c = [
                            (tri[0][0] + tri[1][0] + tri[2][0]) / 3.0,
                            (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0,
                            (tri[0][2] + tri[1][2] + tri[2][2]) / 3.0,
                        ];
                        raw.push([cp.at.0 + c[0] * cos - c[1] * sin, cp.at.1 + c[0] * sin + c[1] * cos, base_z + c[2]]);
                    }
                }
            }
        }
    }
    stride_points(raw, max_samples)
}

/// Collects world-mm sample points from an arbitrary `PointCloud` element in `m`.
pub fn collect_point_cloud_points(m: &Model, id: Id, max_samples: usize) -> Option<Vec<[f64; 3]>> {
    let Element::PointCloud(pc) = m.elements.get(id)? else {
        return None;
    };
    let cloud = m.clouds.get(&pc.cloud)?;
    let base_z = m.elevation(pc.level) + pc.offset;
    let (sin, cos) = pc.angle.to_radians().sin_cos();
    let mut raw = Vec::with_capacity(cloud.len());
    for p in cloud.points() {
        let lx = f64::from(p[0]);
        let ly = f64::from(p[1]);
        raw.push([pc.at.0 + lx * cos - ly * sin, pc.at.1 + lx * sin + ly * cos, base_z + f64::from(p[2])]);
    }
    Some(stride_points(raw, max_samples))
}

fn stride_points(raw: Vec<[f64; 3]>, max_samples: usize) -> Vec<[f64; 3]> {
    let cap = max_samples.max(1);
    if raw.len() <= cap {
        return raw;
    }
    let n = raw.len();
    (0..cap).filter_map(|i| raw.get(i * n / cap).copied()).collect()
}

// ---------------------------------------------------------------------------
// As-built deviation analysis & parallel BVH point-to-triangle distance
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct DeviationOptions {
    pub tolerance_mm: f64,
    pub max_distance_mm: f64,
    pub include_toposolid: bool,
}

impl Default for DeviationOptions {
    fn default() -> Self {
        Self { tolerance_mm: 12.7, max_distance_mm: 600.0, include_toposolid: false }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct HistogramBin {
    pub from_mm: f64,
    pub to_mm: f64,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorstElement {
    pub id: Id,
    pub category: String,
    pub samples: usize,
    pub mean_mm: f64,
    pub p95_mm: f64,
    pub max_mm: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct DeviationReport {
    pub sample_count: usize,
    pub model_triangles: usize,
    pub tolerance_mm: f64,
    pub max_distance_mm: f64,
    pub mean_mm: f64,
    pub p50_mm: f64,
    pub p95_mm: f64,
    pub max_mm: f64,
    pub within_tolerance_pct: f64,
    pub histogram: Vec<HistogramBin>,
    pub worst_elements: Vec<WorstElement>,
}

#[derive(Clone, Copy)]
struct ModelTri {
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
    owner: Id,
    lo: [f64; 3],
    hi: [f64; 3],
    center: [f64; 3],
}

impl ModelTri {
    fn new(p: [[f64; 3]; 3], owner: Id) -> Self {
        let [a, b, c] = p;
        let lo = [a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1]), a[2].min(b[2]).min(c[2])];
        let hi = [a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1]), a[2].max(b[2]).max(c[2])];
        let center = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1]), 0.5 * (lo[2] + hi[2])];
        Self { a, b, c, owner, lo, hi, center }
    }
}

struct BvhNode {
    lo: [f64; 3],
    hi: [f64; 3],
    start: usize,
    count: usize,
    children: Option<[usize; 2]>,
}

struct TriBvh {
    tris: Vec<ModelTri>,
    nodes: Vec<BvhNode>,
}

impl TriBvh {
    fn build(mut tris: Vec<ModelTri>) -> Self {
        let mut nodes = Vec::with_capacity(tris.len() / 2 + 1);
        if !tris.is_empty() {
            let total = tris.len();
            Self::build_node(&mut tris, &mut nodes, 0, total, 0);
        }
        Self { tris, nodes }
    }

    fn build_node(tris: &mut [ModelTri], nodes: &mut Vec<BvhNode>, start: usize, count: usize, depth: usize) -> usize {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut clo = [f64::INFINITY; 3];
        let mut chi = [f64::NEG_INFINITY; 3];
        for t in &tris[start..start + count] {
            for k in 0..3 {
                lo[k] = lo[k].min(t.lo[k]);
                hi[k] = hi[k].max(t.hi[k]);
                clo[k] = clo[k].min(t.center[k]);
                chi[k] = chi[k].max(t.center[k]);
            }
        }
        let idx = nodes.len();
        nodes.push(BvhNode { lo, hi, start, count, children: None });
        if count <= 8 || depth >= 48 {
            return idx;
        }
        let ext = [chi[0] - clo[0], chi[1] - clo[1], chi[2] - clo[2]];
        let axis = if ext[1] > ext[0] && ext[1] >= ext[2] {
            1
        } else if ext[2] > ext[0] {
            2
        } else {
            0
        };
        if ext[axis] <= 1e-6 {
            return idx;
        }
        let mid = count / 2;
        tris[start..start + count].select_nth_unstable_by(mid, |x, y| x.center[axis].total_cmp(&y.center[axis]));
        let left = Self::build_node(tris, nodes, start, mid, depth + 1);
        let right = Self::build_node(tris, nodes, start + mid, count - mid, depth + 1);
        if let Some(node) = nodes.get_mut(idx) {
            node.children = Some([left, right]);
        }
        idx
    }

    /// Returns `(distance_mm, closest_owner_id)` for query point `p`.
    fn nearest(&self, p: [f64; 3]) -> (f64, Id) {
        if self.nodes.is_empty() {
            return (f64::INFINITY, 0);
        }
        let mut best_sq = f64::INFINITY;
        let mut best_owner: Id = 0;
        let mut stack = [0usize; 64];
        let mut sp = 1usize;
        stack[0] = 0;

        while sp > 0 {
            sp -= 1;
            let node_idx = stack[sp];
            let Some(node) = self.nodes.get(node_idx) else {
                continue;
            };
            if aabb_dist_sq(p, node.lo, node.hi) >= best_sq {
                continue;
            }
            if let Some([l, r]) = node.children {
                let dl = self.nodes.get(l).map_or(f64::INFINITY, |n| aabb_dist_sq(p, n.lo, n.hi));
                let dr = self.nodes.get(r).map_or(f64::INFINITY, |n| aabb_dist_sq(p, n.lo, n.hi));
                // Push farther child first so nearer child is popped next.
                if dl <= dr {
                    if dr < best_sq && sp < stack.len() {
                        stack[sp] = r;
                        sp += 1;
                    }
                    if dl < best_sq && sp < stack.len() {
                        stack[sp] = l;
                        sp += 1;
                    }
                } else {
                    if dl < best_sq && sp < stack.len() {
                        stack[sp] = l;
                        sp += 1;
                    }
                    if dr < best_sq && sp < stack.len() {
                        stack[sp] = r;
                        sp += 1;
                    }
                }
            } else {
                for t in &self.tris[node.start..node.start + node.count] {
                    let d2 = point_tri_dist_sq(p, t.a, t.b, t.c);
                    if d2 < best_sq {
                        best_sq = d2;
                        best_owner = t.owner;
                    }
                }
            }
        }
        (best_sq.sqrt(), best_owner)
    }
}

#[inline]
fn aabb_dist_sq(p: [f64; 3], lo: [f64; 3], hi: [f64; 3]) -> f64 {
    let mut sum = 0.0;
    for k in 0..3 {
        let d = if p[k] < lo[k] {
            lo[k] - p[k]
        } else if p[k] > hi[k] {
            p[k] - hi[k]
        } else {
            0.0
        };
        sum += d * d;
    }
    sum
}

#[inline]
fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Exact squared Euclidean distance from point `p` to triangle `(a, b, c)` (Ericson, RTCD §5.1.5).
#[inline]
fn point_tri_dist_sq(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return dot3(ap, ap);
    }

    let bp = sub3(p, b);
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return dot3(bp, bp);
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]];
        let d = sub3(p, q);
        return dot3(d, d);
    }

    let cp = sub3(p, c);
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return dot3(cp, cp);
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]];
        let d = sub3(p, q);
        return dot3(d, d);
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub3(c, b);
        let q = [b[0] + w * bc[0], b[1] + w * bc[1], b[2] + w * bc[2]];
        let d = sub3(p, q);
        return dot3(d, d);
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = [a[0] + ab[0] * v + ac[0] * w, a[1] + ab[1] * v + ac[1] * w, a[2] + ab[2] * v + ac[2] * w];
    let d = sub3(p, q);
    dot3(d, d)
}

/// Maps normalized deviation `t` in `[0, 1]` onto a blue -> cyan -> green -> yellow -> red ramp.
pub fn heatmap_rgb(t: f64) -> [u8; 3] {
    let x = t.clamp(0.0, 1.0);
    let (r, g, b) = if x < 0.25 {
        let f = x / 0.25;
        (0.10, 0.25 + 0.65 * f, 0.95)
    } else if x < 0.50 {
        let f = (x - 0.25) / 0.25;
        (0.10 + 0.15 * f, 0.90, 0.95 - 0.70 * f)
    } else if x < 0.75 {
        let f = (x - 0.50) / 0.25;
        (0.25 + 0.72 * f, 0.90, 0.25 - 0.15 * f)
    } else {
        let f = (x - 0.75) / 0.25;
        (0.97, 0.90 - 0.75 * f, 0.10)
    };
    [(r * 255.0).round() as u8, (g * 255.0).round() as u8, (b * 255.0).round() as u8]
}

/// Computes as-built deviation from `points` (world mm) against authored BIM geometry in `m`.
pub fn compute_deviation(
    m: &Model,
    points: &[[f64; 3]],
    exclude_ids: &BTreeSet<Id>,
    opts: &DeviationOptions,
) -> Result<(DeviationReport, Vec<[u8; 3]>), String> {
    if points.is_empty() {
        return Err("no scan points to compare against the BIM model".into());
    }
    let authored: BTreeSet<Id> = m
        .elements
        .iter()
        .filter(|(id, e)| {
            if exclude_ids.contains(id) || is_capture_or_deviation(e) {
                return false;
            }
            if !opts.include_toposolid && matches!(e, Element::Toposolid(_)) {
                return false;
            }
            !matches!(e, Element::PointCloud(_) | Element::CadImport(_) | Element::Image(_))
        })
        .map(|(&id, _)| id)
        .collect();
    if authored.is_empty() {
        return Err("the model has no authored BIM geometry to compare against".into());
    }
    let scene = Scene::new_among_cancellable(m, Some(&authored), &|| false)
        .ok_or_else(|| "could not build 3D scene for deviation comparison".to_string())?;
    let look = Look::default();
    let tris: Vec<ModelTri> = scene.facets(&look).map(|f| ModelTri::new(f.corners, f.owner)).collect();
    if tris.is_empty() {
        return Err("the authored BIM elements produced no 3D triangles to compare against".into());
    }
    let model_triangles = tris.len();
    let bvh = TriBvh::build(tris);

    let tol = opts.tolerance_mm.max(0.1);
    let max_dist = opts.max_distance_mm.max(tol);
    let results: Vec<(f64, Id)> = points.par_iter().map(|&p| bvh.nearest(p)).collect();

    let mut dists: Vec<f64> = Vec::with_capacity(results.len());
    let mut colors: Vec<[u8; 3]> = Vec::with_capacity(results.len());
    let mut sum = 0.0;
    let mut within = 0usize;
    let bins = 10usize;
    let mut hist = vec![0usize; bins];
    let mut per_owner: BTreeMap<Id, Vec<f64>> = BTreeMap::new();

    for &(d, owner) in &results {
        dists.push(d);
        colors.push(heatmap_rgb(d / max_dist));
        sum += d;
        if d <= tol {
            within += 1;
        }
        let bin = (((d / max_dist) * (bins as f64)).floor() as usize).min(bins - 1);
        hist[bin] += 1;
        if owner != 0 {
            per_owner.entry(owner).or_default().push(d);
        }
    }

    let sample_count = dists.len();
    let mean_mm = sum / (sample_count as f64);
    let p50_mm = percentile_value(&mut dists, 50.0);
    let p95_mm = percentile_value(&mut dists, 95.0);
    let max_mm = dists.iter().copied().fold(0.0, f64::max);
    let within_tolerance_pct = (within as f64) * 100.0 / (sample_count as f64);

    let step = max_dist / (bins as f64);
    let histogram = hist
        .into_iter()
        .enumerate()
        .map(|(i, count)| HistogramBin {
            from_mm: (i as f64 * step * 10.0).round() / 10.0,
            to_mm: ((i + 1) as f64 * step * 10.0).round() / 10.0,
            count,
        })
        .collect();

    let mut worst_elements: Vec<WorstElement> = per_owner
        .into_iter()
        .map(|(id, mut vals)| {
            let samples = vals.len();
            let mean = vals.iter().sum::<f64>() / (samples as f64);
            let p95 = percentile_value(&mut vals, 95.0);
            let max = vals.iter().copied().fold(0.0, f64::max);
            let category = m.elements.get(id).map_or("element", Element::category).to_string();
            WorstElement { id, category, samples, mean_mm: round1(mean), p95_mm: round1(p95), max_mm: round1(max) }
        })
        .collect();
    worst_elements.sort_by(|a, b| b.p95_mm.total_cmp(&a.p95_mm).then_with(|| b.max_mm.total_cmp(&a.max_mm)));
    worst_elements.truncate(20);

    Ok((
        DeviationReport {
            sample_count,
            model_triangles,
            tolerance_mm: round1(tol),
            max_distance_mm: round1(max_dist),
            mean_mm: round1(mean_mm),
            p50_mm: round1(p50_mm),
            p95_mm: round1(p95_mm),
            max_mm: round1(max_mm),
            within_tolerance_pct: round1(within_tolerance_pct),
            histogram,
            worst_elements,
        },
        colors,
    ))
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub fn percentile_value(vals: &mut [f64], pct: f64) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(f64::total_cmp);
    let idx = (((pct.clamp(0.0, 100.0) / 100.0) * ((vals.len() - 1) as f64)).round() as usize).min(vals.len() - 1);
    vals[idx]
}

/// Sanitizes a user-supplied capture name so it never contains `:` or empty whitespace.
pub fn clean_capture_name(raw: &str) -> String {
    let cleaned: String = raw.trim().chars().map(|c| if c == ':' || c.is_control() { '_' } else { c }).take(64).collect();
    let trimmed = cleaned.trim().to_string();
    if trimmed.is_empty() { "scan".to_string() } else { trimmed }
}

/// Ensures a unique capture name in `m` if `base` already exists.
pub fn unique_capture_name(m: &Model, base: &str) -> String {
    let clean = clean_capture_name(base);
    let existing: BTreeSet<String> = list_captures(m).into_iter().map(|g| g.name).collect();
    if !existing.contains(&clean) {
        return clean;
    }
    (2..=1000).map(|k| format!("{clean}_{k}")).find(|cand| !existing.contains(cand)).unwrap_or(clean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bimcraft_core::engine::Session;
    use serde_json::json;

    #[test]
    fn manifest_validation_rejects_bad_kind_and_traversal() {
        let mut m = CaptureManifest {
            kind: CAPTURE_KIND.into(),
            schema: 1,
            units: "m".into(),
            axes: CaptureAxes { up: "+Y".into(), forward: "+Z".into(), handedness: "right".into() },
            transform: None,
            level_applied: true,
            unmirrored: true,
            captured_unix: 0,
            source: None,
            quality: CaptureQuality::default(),
            artifacts: CaptureArtifacts::default(),
            geo: None,
        };
        assert!(m.validate().is_ok());
        m.schema = 99;
        assert!(m.validate().is_err());
        m.schema = 1;
        m.kind = "wrong".into();
        assert!(m.validate().is_err());
        assert!(resolve_artifact(Path::new("/tmp/cap"), "../escape.dxf").is_err());
        assert!(resolve_artifact(Path::new("/tmp/cap"), "/etc/passwd").is_err());
        assert!(resolve_artifact(Path::new("/tmp/cap"), "plan.dxf").is_ok());
    }

    #[test]
    fn y_up_conversion_matches_dxf_sign_flip() {
        let bim = y_up_metres_to_bim_mm([2.0, 1.5, 3.0]);
        assert!((bim[0] - 2000.0).abs() < 1e-6);
        assert!((bim[1] - (-3000.0)).abs() < 1e-6);
        assert!((bim[2] - 1500.0).abs() < 1e-6);
    }

    #[test]
    fn odm_obj_slicing_terrain_and_cloud() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        // A 4m x 4m x 3m open-topped box in Z-up metres, plus one loose outlier at z=-50m.
        let obj = "\
            mtllib test.mtl\n\
            v 0 0 0\n\
            v 4 0 0\n\
            v 4 4 0\n\
            v 0 4 0\n\
            v 0 0 3\n\
            v 4 0 3\n\
            v 4 4 3\n\
            v 0 4 3\n\
            v 0 0 -50\n\
            usemtl wall\n\
            f 1 2 6 5\n\
            f 2 3 7 6\n\
            f 3 4 8 7\n\
            f 4 1 5 8\n\
            usemtl floor\n\
            f 1 2 3 4\n";
        let mtl = "newmtl wall\nKd 0.8 0.2 0.1\nnewmtl floor\nKd 0.2 0.6 0.3\n";
        fs::write(dir.path().join("odm_textured_model_geo.obj"), obj).map_err(|e| e.to_string())?;
        fs::write(dir.path().join("test.mtl"), mtl).map_err(|e| e.to_string())?;

        let loaded = load_odm(dir.path(), &OdmOptions::default())?;
        // Unreferenced outlier at -50m must be ignored so ground datum is 0.0.
        assert!(loaded.ground_datum_mm.abs() < 1e-3, "got {}", loaded.ground_datum_mm);
        assert!(loaded.wall_segments >= 4, "expected sliced walls, got {}", loaded.wall_segments);
        assert!(!loaded.terrain_points.is_empty());
        assert!(!loaded.objects.is_empty());
        assert!(loaded.cloud_scan.is_some());
        let dxf = bimcraft_dxf::read(&loaded.plan_dxf)?;
        assert!(dxf.entities.iter().any(|e| e.layer == "WALL"));
        assert!(dxf.entities.iter().any(|e| e.layer == "ELEV"));
        Ok(())
    }

    #[test]
    fn deviation_measures_exact_wall_offset() -> Result<(), String> {
        let mut s = Session::new();
        crate::register(&mut s);
        s.execute("wall", &json!({"points": [[0, 0], [4000, 0]], "height": 3000}))?;
        // Generic - 200mm wall spans y in [-100, +100].
        // Points at y = +100 (on face -> 0 mm) and y = +300 (200 mm off face).
        let pts = vec![[1000.0, 100.0, 1500.0], [2000.0, 100.0, 1500.0], [3000.0, 300.0, 1500.0]];
        let (rep, cols) = compute_deviation(&s.model, &pts, &BTreeSet::new(), &DeviationOptions::default())?;
        assert_eq!(rep.sample_count, 3);
        assert_eq!(cols.len(), 3);
        assert!((rep.p50_mm - 0.0).abs() < 0.2, "p50 = {}", rep.p50_mm);
        assert!((rep.max_mm - 200.0).abs() < 0.2, "max = {}", rep.max_mm);
        assert!(!rep.worst_elements.is_empty());
        Ok(())
    }

    #[test]
    fn end_to_end_odm_kinect_bundle_align_seat_and_deviation() -> Result<(), String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let odm_dir = dir.path().join("site_odm");
        fs::create_dir_all(&odm_dir).map_err(|e| e.to_string())?;
        let obj = "\
            v 0 0 2\n\
            v 4 0 2\n\
            v 4 4 2\n\
            v 0 4 2\n\
            v 0 0 5\n\
            v 4 0 5\n\
            v 4 4 5\n\
            v 0 4 5\n\
            f 1 2 6 5\n\
            f 2 3 7 6\n\
            f 3 4 8 7\n\
            f 4 1 5 8\n\
            f 1 2 3 4\n";
        fs::write(odm_dir.join("odm_textured_model_geo.obj"), obj).map_err(|e| e.to_string())?;

        let bundle_dir = dir.path().join("kinect_bundle");
        let mut s = Session::new();
        crate::register(&mut s);
        // Build a simple room matching the 4m x 4m box.
        s.execute("wall", &json!({"points": [[0, 0], [4000, 0], [4000, 4000], [0, 4000]], "closed": true, "height": 3000}))?;

        // 1. Import ODM & export a HomeMaker-compatible capture bundle.
        let r = s.execute(
            "import_odm",
            &json!({
                "path": odm_dir.to_string_lossy(),
                "name": "drone",
                "offset": 500.0,
                "save": bundle_dir.to_string_lossy(),
            }),
        )?;
        assert_eq!(r["capture"], "drone");
        assert!(r["cad_id"].is_u64());
        assert!(r["cloud_id"].is_u64());
        assert!(r["toposolid_id"].is_u64());
        assert!(s.model.check().is_ok());

        // 2. Seat capture back onto Level 1 (z = 0) without moving walls.
        let seated = s.execute("seat_capture", &json!({"capture": "drone"}))?;
        let shift_z = seated["shift_z_mm"].as_f64().unwrap_or(0.0);
        assert!(shift_z < -400.0, "expected downward shift, got {shift_z}");
        assert!(s.model.check().is_ok());

        // 3. Align (Move House + Rotate).
        let aligned = s.execute("align_capture", &json!({"capture": "drone", "dx": 100.0, "angle": 5.0}))?;
        assert_eq!(aligned["capture"], "drone");
        assert!(s.model.check().is_ok());

        // 4. Deviation analysis + 3D heatmap + disk export.
        let dev_out = dir.path().join("dev_out");
        let dev = s.execute("capture_deviation", &json!({"capture": "drone", "save": dev_out.to_string_lossy()}))?;
        assert!(dev["heatmap_id"].is_u64());
        assert!(dev_out.join("deviation.json").is_file());
        assert!(dev_out.join("deviation-heatmap.ply").is_file());
        assert!(s.model.check().is_ok());

        // 5. Re-import the exported Kinect/HomeMaker bundle into a clean session.
        let mut s2 = Session::new();
        crate::register(&mut s2);
        let r2 = s2.execute("import_capture", &json!({"path": bundle_dir.to_string_lossy(), "name": "kinect1"}))?;
        assert_eq!(r2["capture"], "kinect1");
        assert!(r2["cad_id"].is_u64());
        assert!(r2["cloud_id"].is_u64());
        assert!(r2["toposolid_id"].is_u64());
        let caps = s2.execute("captures", &json!({}))?;
        assert_eq!(caps["captures"].as_array().map_or(0, Vec::len), 1);
        assert!(s2.model.check().is_ok());
        Ok(())
    }
}
