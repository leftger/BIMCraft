//! Reality capture modals and dialogs: Kinect capture bundle import (`import_capture`),
//! OpenDroneMap / WebODM photogrammetry import (`import_odm`), capture site alignment &
//! vertical seating (`align_capture` / `seat_capture`), and as-built deviation analysis
//! with 3D RGB heatmap (`capture_deviation`).

use std::path::PathBuf;

use bimcraft_capture::{self as capture, CaptureManifest};
use bimcraft_core::ids::Id;
use egui::{Align, Button, Color32, ComboBox, Context, Grid, Id as UiId, Layout, RichText, ScrollArea, TextEdit, vec2};
use serde_json::{Value, json};

use crate::BimApp;
use crate::lang::{t, tf};
use crate::popup::Modal;
use crate::properties::number;
use crate::style::pal;

const ODM_UNITS: [&str; 5] = ["m", "cm", "mm", "in", "ft"];

/// Kinect / HomeMaker `capture.json` bundle import dialog state.
pub(crate) struct CaptureBox {
    path: PathBuf,
    name: String,
    manifest: Result<CaptureManifest, String>,
    offset_x: String,
    offset_y: String,
    offset_z: String,
    rotation: String,
    terrain: bool,
    cloud: bool,
    mesh: bool,
    seat: bool,
    error: Option<String>,
}

/// OpenDroneMap / WebODM photogrammetry import dialog state.
pub(crate) struct OdmBox {
    path: PathBuf,
    name: String,
    units: &'static str,
    up_is_y: bool,
    slice_height: String,
    ground_band: String,
    terrain_step: String,
    rotation: String,
    ground_zero: bool,
    terrain: bool,
    cloud: bool,
    mesh: bool,
    seat: bool,
    error: Option<String>,
}

/// Parsed result of `capture_deviation`, shown in the Deviation modal.
pub(crate) struct DeviationView {
    label: String,
    sample_count: usize,
    model_triangles: usize,
    mean_mm: f64,
    p50_mm: f64,
    p95_mm: f64,
    max_mm: f64,
    within_pct: f64,
    max_distance_mm: f64,
    heatmap_id: Option<Id>,
    histogram: Vec<(f64, f64, usize)>,
    worst: Vec<(Id, String, usize, f64, f64, f64)>,
}

/// As-built deviation analysis & 3D heatmap dialog state.
pub(crate) struct DeviationBox {
    capture_name: String,
    tolerance: String,
    max_distance: String,
    heatmap: bool,
    include_toposolid: bool,
    result: Option<DeviationView>,
    error: Option<String>,
}

/// Site alignment & capture manager modal (accessible from Insert tab and Studio).
pub(crate) struct CaptureAlignBox {
    selected: String,
    dx: String,
    dy: String,
    dz: String,
    angle: String,
    percentile: String,
    keep_terrain: bool,
    error: Option<String>,
}

impl BimApp {
    /// Opens a native folder dialog to pick a Kinect / HomeMaker capture bundle directory.
    pub(crate) fn import_capture_dialog(&mut self, ctx: &Context) {
        let dialog = rfd::AsyncFileDialog::new().set_title(t("Select Capture Bundle Folder"));
        self.ask_folder(ctx, dialog, |app, path| app.open_capture_box(path));
    }

    pub(crate) fn open_capture_box(&mut self, path: PathBuf) {
        let name = path.file_name().and_then(|n| n.to_str()).filter(|s| !s.trim().is_empty()).unwrap_or("kinect").to_string();
        let manifest = CaptureManifest::load(&path).map(|(_, m)| m);
        self.capture_box = Some(CaptureBox {
            path,
            name,
            manifest,
            offset_x: "0".into(),
            offset_y: "0".into(),
            offset_z: "0".into(),
            rotation: "0".into(),
            terrain: true,
            cloud: true,
            mesh: true,
            seat: false,
            error: None,
        });
    }

    /// Opens a native folder dialog to pick an OpenDroneMap / WebODM output folder.
    pub(crate) fn import_odm_folder_dialog(&mut self, ctx: &Context) {
        let dialog = rfd::AsyncFileDialog::new().set_title(t("Select ODM Photogrammetry Folder"));
        self.ask_folder(ctx, dialog, |app, path| app.open_odm_box(path));
    }

    /// Opens a native file dialog to pick an ODM `.obj` model or `.zip` archive.
    pub(crate) fn import_odm_file_dialog(&mut self, ctx: &Context) {
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(t("Select ODM Photogrammetry Model"))
            .add_filter(t("ODM Photogrammetry (OBJ, ZIP)"), &["obj", "zip"]);
        self.ask_file(ctx, dialog, false, |app, path| app.open_odm_box(path));
    }

    pub(crate) fn open_odm_box(&mut self, path: PathBuf) {
        let name = path
            .file_stem()
            .or_else(|| path.file_name())
            .and_then(|n| n.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("odm")
            .to_string();
        self.odm_box = Some(OdmBox {
            path,
            name,
            units: "m",
            up_is_y: false,
            slice_height: "1500".into(),
            ground_band: "4000".into(),
            terrain_step: "2000".into(),
            rotation: "0".into(),
            ground_zero: true,
            terrain: true,
            cloud: true,
            mesh: true,
            seat: false,
            error: None,
        });
    }

    /// Opens the As-Built Deviation & Heatmap dialog, preselecting `capture` if provided.
    pub(crate) fn open_deviation_box(&mut self, capture: Option<String>) {
        let groups = capture::list_captures(&self.session.model);
        let name = capture.or_else(|| groups.first().map(|g| g.name.clone())).unwrap_or_default();
        self.deviation_box = Some(DeviationBox {
            capture_name: name,
            tolerance: "12.7".into(),
            max_distance: "600".into(),
            heatmap: true,
            include_toposolid: false,
            result: None,
            error: None,
        });
    }

    /// Opens the Capture Site Alignment & Auto-Seating dialog.
    pub(crate) fn open_capture_align_box(&mut self, capture: Option<String>) {
        let groups = capture::list_captures(&self.session.model);
        let selected = capture.or_else(|| groups.first().map(|g| g.name.clone())).unwrap_or_default();
        self.capture_align_box = Some(CaptureAlignBox {
            selected,
            dx: "0".into(),
            dy: "0".into(),
            dz: "0".into(),
            angle: "0".into(),
            percentile: "50".into(),
            keep_terrain: false,
            error: None,
        });
    }

    pub(crate) fn capture_window(&mut self, ctx: &Context) {
        let Some(b) = self.capture_box.as_mut() else { return };
        let (mut ok, mut close) = (false, false);
        let r = Modal::new(UiId::new("import-capture"), t("Import Kinect Capture")).width(460.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new(b.path.display().to_string()).small().color(pal().muted));
                ui.add_space(6.0);
                match &b.manifest {
                    Ok(m) => {
                        let mut parts = Vec::new();
                        if m.artifacts.plan_dxf.is_some() {
                            parts.push("plan.dxf");
                        }
                        if m.artifacts.cloud_ply.is_some() {
                            parts.push("cloud.ply");
                        }
                        if m.artifacts.mesh_glb.is_some() {
                            parts.push("mesh.glb");
                        }
                        ui.label(tf("Artifacts: {}", &[&parts.join(", ")]));
                        if m.quality.frames > 0 {
                            ui.label(
                                RichText::new(tf("Frames: {} ({} fused)", &[&m.quality.frames.to_string(), &m.quality.fused.to_string()]))
                                    .small()
                                    .color(pal().muted),
                            );
                        }
                        for w in &m.quality.warnings {
                            ui.label(RichText::new(w).small().color(Color32::from_rgb(210, 145, 30)));
                        }
                    }
                    Err(err) => {
                        ui.label(RichText::new(err).color(pal().error));
                    }
                }
                ui.add_space(8.0);
                Grid::new("capture-import-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    let l = ui.label(t("Capture Name"));
                    ui.add_sized([240.0, 20.0], TextEdit::singleline(&mut b.name)).labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(t("Offset X, Y (mm)"));
                    ui.horizontal(|ui| {
                        ui.add_sized([114.0, 20.0], TextEdit::singleline(&mut b.offset_x)).labelled_by(l.id);
                        ui.add_sized([114.0, 20.0], TextEdit::singleline(&mut b.offset_y));
                    });
                    ui.end_row();
                    let l = ui.label(t("Offset Z (mm)"));
                    ui.add_sized([114.0, 20.0], TextEdit::singleline(&mut b.offset_z)).labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(t("Rotation (deg)"));
                    ui.add_sized([114.0, 20.0], TextEdit::singleline(&mut b.rotation)).labelled_by(l.id);
                    ui.end_row();
                });
                ui.add_space(8.0);
                ui.checkbox(&mut b.cloud, t("Import 3D point cloud (cloud.ply)"));
                ui.checkbox(&mut b.mesh, t("Import 3D surface mesh (mesh.glb)"));
                ui.checkbox(&mut b.terrain, t("Create Toposolid terrain from ELEV layer"));
                ui.checkbox(&mut b.seat, t("Auto-seat ground beneath building footprint"));
                if let Some(e) = &b.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).color(pal().error));
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    close = ui.button(t("Cancel")).clicked();
                    let valid = b.manifest.is_ok() && !b.name.trim().is_empty();
                    ok = ui.add_enabled(valid, Button::new(t("Import"))).clicked();
                });
            });
        });
        if ok {
            self.bring_in_capture();
        } else if close || r.should_close() {
            self.capture_box = None;
        }
    }

    fn bring_in_capture(&mut self) {
        let Some(b) = self.capture_box.as_ref() else { return };
        let ox = number(&b.offset_x).unwrap_or(0.0);
        let oy = number(&b.offset_y).unwrap_or(0.0);
        let oz = number(&b.offset_z).unwrap_or(0.0);
        let rot = number(&b.rotation).unwrap_or(0.0);
        let mut p = json!({
            "path": b.path.to_string_lossy(),
            "name": b.name.trim(),
            "at": [ox, oy],
            "offset": oz,
            "angle": rot,
            "terrain": b.terrain,
            "cloud": b.cloud,
            "mesh": b.mesh,
            "seat": b.seat,
        });
        if let Some(level) = self.capture_target_level() {
            p["level"] = json!(level);
        }
        match self.run("import_capture", p) {
            Some(v) => {
                let cap = v["capture"].as_str().unwrap_or("").to_string();
                self.capture_box = None;
                self.home.shown = false;
                if !cap.is_empty() {
                    self.studio.selected_capture = Some(cap);
                }
                self.status = crate::Status { text: t("Kinect capture imported.").into(), error: false };
            }
            None => {
                let e = std::mem::take(&mut self.status).text;
                if let Some(b) = self.capture_box.as_mut() {
                    b.error = Some(e);
                }
            }
        }
    }

    pub(crate) fn odm_window(&mut self, ctx: &Context) {
        let Some(b) = self.odm_box.as_mut() else { return };
        let (mut ok, mut close) = (false, false);
        let r = Modal::new(UiId::new("import-odm"), t("Import ODM Photogrammetry Scan")).width(470.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new(b.path.display().to_string()).small().color(pal().muted));
                ui.add_space(8.0);
                Grid::new("odm-import-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    let l = ui.label(t("Capture Name"));
                    ui.add_sized([230.0, 20.0], TextEdit::singleline(&mut b.name)).labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(t("Model Units"));
                    ComboBox::from_id_salt("odm-units")
                        .selected_text(b.units)
                        .show_ui(ui, |ui| {
                            for u in ODM_UNITS {
                                ui.selectable_value(&mut b.units, u, u);
                            }
                        })
                        .response
                        .labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(t("Up Axis"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut b.up_is_y, false, t("Z-up (ODM)")).labelled_by(l.id);
                        ui.radio_value(&mut b.up_is_y, true, t("Y-up"));
                    });
                    ui.end_row();
                    let l = ui.label(t("Wall Slice Height (mm)"));
                    ui.add_sized([120.0, 20.0], TextEdit::singleline(&mut b.slice_height)).labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(t("Ground Band (mm)"));
                    ui.add_sized([120.0, 20.0], TextEdit::singleline(&mut b.ground_band)).labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(t("Terrain Grid Step (mm)"));
                    ui.add_sized([120.0, 20.0], TextEdit::singleline(&mut b.terrain_step)).labelled_by(l.id);
                    ui.end_row();
                    let l = ui.label(t("Rotation (deg)"));
                    ui.add_sized([120.0, 20.0], TextEdit::singleline(&mut b.rotation)).labelled_by(l.id);
                    ui.end_row();
                });
                ui.add_space(8.0);
                ui.checkbox(&mut b.cloud, t("Sample texture-colored 3D point cloud"));
                ui.checkbox(&mut b.mesh, t("Import 3D surface mesh"));
                ui.checkbox(&mut b.terrain, t("Create Toposolid site terrain"));
                ui.checkbox(&mut b.ground_zero, t("Zero ground datum (1st percentile)"));
                ui.checkbox(&mut b.seat, t("Auto-seat ground beneath building footprint"));
                if let Some(e) = &b.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).color(pal().error));
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    close = ui.button(t("Cancel")).clicked();
                    ok = ui.add_enabled(!b.name.trim().is_empty(), Button::new(t("Import"))).clicked();
                });
            });
        });
        if ok {
            self.bring_in_odm();
        } else if close || r.should_close() {
            self.odm_box = None;
        }
    }

    fn bring_in_odm(&mut self) {
        let Some(b) = self.odm_box.as_ref() else { return };
        let slice_h = number(&b.slice_height).unwrap_or(1500.0);
        let band = number(&b.ground_band).unwrap_or(4000.0);
        let step = number(&b.terrain_step).unwrap_or(2000.0);
        let rot = number(&b.rotation).unwrap_or(0.0);
        let mut p = json!({
            "path": b.path.to_string_lossy(),
            "name": b.name.trim(),
            "units": b.units,
            "up": if b.up_is_y { "y" } else { "z" },
            "slice_height": slice_h,
            "ground_band": band,
            "terrain_step": step,
            "angle": rot,
            "ground_zero": b.ground_zero,
            "terrain": b.terrain,
            "cloud": b.cloud,
            "mesh": b.mesh,
            "seat": b.seat,
        });
        if let Some(level) = self.capture_target_level() {
            p["level"] = json!(level);
        }
        match self.run("import_odm", p) {
            Some(v) => {
                let cap = v["capture"].as_str().unwrap_or("").to_string();
                self.odm_box = None;
                self.home.shown = false;
                if !cap.is_empty() {
                    self.studio.selected_capture = Some(cap);
                }
                self.status = crate::Status { text: t("ODM photogrammetry scan imported.").into(), error: false };
            }
            None => {
                let e = std::mem::take(&mut self.status).text;
                if let Some(b) = self.odm_box.as_mut() {
                    b.error = Some(e);
                }
            }
        }
    }

    pub(crate) fn deviation_window(&mut self, ctx: &Context) {
        let groups = capture::list_captures(&self.session.model);
        let Some(b) = self.deviation_box.as_mut() else { return };
        if b.capture_name.is_empty()
            && let Some(first) = groups.first()
        {
            b.capture_name = first.name.clone();
        }
        let (mut run_now, mut export_dir, mut close, mut select_id) = (false, false, false, None::<Id>);
        let r = Modal::new(UiId::new("capture-deviation"), t("As-Built Deviation & 3D Heatmap")).width(540.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.add_space(6.0);
                if groups.is_empty() {
                    ui.label(RichText::new(t("No Kinect or ODM captures imported yet.")).color(pal().muted));
                } else {
                    Grid::new("deviation-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        let l = ui.label(t("Capture"));
                        ComboBox::from_id_salt("dev-capture")
                            .selected_text(&b.capture_name)
                            .show_ui(ui, |ui| {
                                for g in &groups {
                                    ui.selectable_value(&mut b.capture_name, g.name.clone(), &g.name);
                                }
                            })
                            .response
                            .labelled_by(l.id);
                        ui.end_row();
                        let l = ui.label(t("Tolerance (mm)"));
                        ui.add_sized([120.0, 20.0], TextEdit::singleline(&mut b.tolerance)).labelled_by(l.id);
                        ui.end_row();
                        let l = ui.label(t("Heatmap Max (mm)"));
                        ui.add_sized([120.0, 20.0], TextEdit::singleline(&mut b.max_distance)).labelled_by(l.id);
                        ui.end_row();
                    });
                    ui.add_space(6.0);
                    ui.checkbox(&mut b.heatmap, t("Show 3D RGB deviation heatmap in viewport"));
                    ui.checkbox(&mut b.include_toposolid, t("Include Toposolid in comparison"));
                }

                if let Some(res) = &b.result {
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(tf(
                            "Results for {} ({} scan points vs {} model triangles)",
                            &[&res.label, &res.sample_count.to_string(), &res.model_triangles.to_string()],
                        ))
                        .strong(),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tf("Within tol: {}%", &[&format!("{:.1}", res.within_pct)]));
                        ui.separator();
                        ui.label(tf("Mean: {} mm", &[&format!("{:.1}", res.mean_mm)]));
                        ui.separator();
                        ui.label(tf("P50: {} mm", &[&format!("{:.1}", res.p50_mm)]));
                        ui.separator();
                        ui.label(tf("P95: {} mm", &[&format!("{:.1}", res.p95_mm)]));
                        ui.separator();
                        ui.label(tf("Max: {} mm", &[&format!("{:.1}", res.max_mm)]));
                    });
                    // Blue -> Green -> Red legend bar.
                    ui.add_space(6.0);
                    let (bar_rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(480.0), 12.0), egui::Sense::hover());
                    let steps = 24usize;
                    let step_w = bar_rect.width() / (steps as f32);
                    for i in 0..steps {
                        let [cr, cg, cb] = capture::heatmap_rgb((i as f64 + 0.5) / (steps as f64));
                        let cell = egui::Rect::from_min_size(
                            egui::pos2(bar_rect.left() + i as f32 * step_w, bar_rect.top()),
                            vec2(step_w + 0.5, bar_rect.height()),
                        );
                        ui.painter().rect_filled(cell, 0.0, Color32::from_rgb(cr, cg, cb));
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("0 mm").small().color(pal().muted));
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            ui.label(RichText::new(format!("≥ {:.0} mm", res.max_distance_mm)).small().color(pal().muted));
                        });
                    });

                    if !res.histogram.is_empty() {
                        let peak = res.histogram.iter().map(|(_, _, c)| *c).max().unwrap_or(1).max(1);
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            for (idx, (lo, hi, count)) in res.histogram.iter().enumerate() {
                                let frac = (*count as f32) / (peak as f32);
                                let [cr, cg, cb] = capture::heatmap_rgb((idx as f64 + 0.5) / (res.histogram.len() as f64));
                                let (r_bar, resp) = ui.allocate_exact_size(vec2(38.0, 28.0), egui::Sense::hover());
                                let h = (r_bar.height() * frac).max(2.0);
                                let fill_rect = egui::Rect::from_min_max(egui::pos2(r_bar.left(), r_bar.bottom() - h), r_bar.max);
                                ui.painter().rect_filled(fill_rect, 2.0, Color32::from_rgb(cr, cg, cb));
                                resp.on_hover_text(format!("{lo:.0}–{hi:.0} mm: {count}"));
                            }
                        });
                    }

                    if !res.worst.is_empty() {
                        ui.add_space(8.0);
                        ui.label(RichText::new(t("Worst Elements (click to select)")).strong());
                        ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                            for (id, cat, samples, mean, p95, max) in &res.worst {
                                let label = format!("#{id} {cat}  —  P95: {p95:.1} mm | Mean: {mean:.1} mm | Max: {max:.1} mm ({samples})");
                                if ui.selectable_label(self.selection.contains(id), label).clicked() {
                                    select_id = Some(*id);
                                }
                            }
                        });
                    }
                    if let Some(hid) = res.heatmap_id {
                        ui.add_space(4.0);
                        ui.label(RichText::new(tf("3D Heatmap Point Cloud: #{}", &[&hid.to_string()])).small().color(pal().muted));
                    }
                }

                if let Some(e) = &b.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).color(pal().error));
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    close = ui.button(t("Close")).clicked();
                    let can_run = !b.capture_name.trim().is_empty();
                    run_now = ui.add_enabled(can_run, Button::new(t("Run Analysis"))).clicked();
                    export_dir = ui.add_enabled(can_run, Button::new(t("Export Report…"))).clicked();
                });
            });
        });
        if let Some(id) = select_id {
            self.selection = [id].into_iter().collect();
        }
        if run_now {
            self.run_deviation_analysis(None);
        } else if export_dir {
            let dialog = rfd::AsyncFileDialog::new().set_title(t("Choose Folder for Deviation Report"));
            self.ask_folder(ctx, dialog, |app, dir| app.run_deviation_analysis(Some(dir)));
        } else if close || r.should_close() {
            self.deviation_box = None;
        }
    }

    fn run_deviation_analysis(&mut self, save_dir: Option<PathBuf>) {
        let Some(b) = self.deviation_box.as_ref() else { return };
        let tol = number(&b.tolerance).unwrap_or(12.7).max(0.1);
        let max_d = number(&b.max_distance).unwrap_or(600.0).max(tol);
        let mut p = json!({
            "capture": b.capture_name.trim(),
            "tolerance": tol,
            "max_distance": max_d,
            "heatmap": b.heatmap,
            "include_toposolid": b.include_toposolid,
        });
        if let Some(level) = self.capture_target_level() {
            p["level"] = json!(level);
        }
        if let Some(dir) = save_dir {
            p["save"] = json!(dir.to_string_lossy());
        }
        match self.run("capture_deviation", p) {
            Some(v) => {
                let parsed = parse_deviation_view(&v);
                if let Some(b) = self.deviation_box.as_mut() {
                    b.error = None;
                    b.result = parsed;
                }
            }
            None => {
                let e = std::mem::take(&mut self.status).text;
                if let Some(b) = self.deviation_box.as_mut() {
                    b.error = Some(e);
                }
            }
        }
    }

    pub(crate) fn capture_align_window(&mut self, ctx: &Context) {
        let groups = capture::list_captures(&self.session.model);
        let Some(b) = self.capture_align_box.as_mut() else { return };
        if b.selected.is_empty()
            && let Some(first) = groups.first()
        {
            b.selected = first.name.clone();
        }
        let (mut apply_align, mut do_seat, mut arm_move_house, mut delete_cap, mut close) = (false, false, false, false, false);
        let r = Modal::new(UiId::new("capture-align"), t("Reality Capture Alignment & Seating")).width(440.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.add_space(6.0);
                if groups.is_empty() {
                    ui.label(RichText::new(t("No Kinect or ODM captures imported yet.")).color(pal().muted));
                } else {
                    Grid::new("cap-align-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        let l = ui.label(t("Capture"));
                        ComboBox::from_id_salt("align-capture")
                            .selected_text(&b.selected)
                            .show_ui(ui, |ui| {
                                for g in &groups {
                                    ui.selectable_value(&mut b.selected, g.name.clone(), &g.name);
                                }
                            })
                            .response
                            .labelled_by(l.id);
                        ui.end_row();
                        let l = ui.label(t("Shift dX, dY, dZ (mm)"));
                        ui.horizontal(|ui| {
                            ui.add_sized([70.0, 20.0], TextEdit::singleline(&mut b.dx)).labelled_by(l.id);
                            ui.add_sized([70.0, 20.0], TextEdit::singleline(&mut b.dy));
                            ui.add_sized([70.0, 20.0], TextEdit::singleline(&mut b.dz));
                        });
                        ui.end_row();
                        let l = ui.label(t("Rotate (deg CCW)"));
                        ui.add_sized([90.0, 20.0], TextEdit::singleline(&mut b.angle)).labelled_by(l.id);
                        ui.end_row();
                        let l = ui.label(t("Ground Percentile (%)"));
                        ui.add_sized([90.0, 20.0], TextEdit::singleline(&mut b.percentile)).labelled_by(l.id);
                        ui.end_row();
                    });
                    ui.add_space(6.0);
                    ui.checkbox(&mut b.keep_terrain, t("Keep Toposolid fixed when seating"));
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(t("Move House (Click Plan)")).clicked() {
                            arm_move_house = true;
                        }
                        if ui.button(t("Auto-Seat Ground")).clicked() {
                            do_seat = true;
                        }
                        if ui.button(t("Remove Capture")).clicked() {
                            delete_cap = true;
                        }
                    });
                }
                if let Some(e) = &b.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).color(pal().error));
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    close = ui.button(t("Close")).clicked();
                    let valid = !b.selected.trim().is_empty();
                    apply_align = ui.add_enabled(valid, Button::new(t("Apply Shift / Rotate"))).clicked();
                });
            });
        });
        if arm_move_house {
            if let Some(b) = self.capture_align_box.as_ref() {
                self.studio.place_capture = Some(b.selected.clone());
            }
            self.capture_align_box = None;
            self.ensure_plan_view_active();
            self.status = crate::Status {
                text: t("Click on the scan in Plan view where the house should sit (Esc to cancel).").into(),
                error: false,
            };
        } else if apply_align {
            if let Some(b) = self.capture_align_box.as_ref() {
                let p = json!({
                    "capture": b.selected.trim(),
                    "dx": number(&b.dx).unwrap_or(0.0),
                    "dy": number(&b.dy).unwrap_or(0.0),
                    "dz": number(&b.dz).unwrap_or(0.0),
                    "angle": number(&b.angle).unwrap_or(0.0),
                });
                if self.run("align_capture", p).is_none() {
                    let e = std::mem::take(&mut self.status).text;
                    if let Some(b) = self.capture_align_box.as_mut() {
                        b.error = Some(e);
                    }
                } else if let Some(b) = self.capture_align_box.as_mut() {
                    b.dx = "0".into();
                    b.dy = "0".into();
                    b.dz = "0".into();
                    b.angle = "0".into();
                    b.error = None;
                }
            }
        } else if do_seat {
            if let Some(b) = self.capture_align_box.as_ref() {
                let mut p = json!({
                    "capture": b.selected.trim(),
                    "percentile": number(&b.percentile).unwrap_or(50.0).clamp(0.0, 100.0),
                    "keep_terrain": b.keep_terrain,
                });
                if let Some(level) = self.capture_target_level() {
                    p["level"] = json!(level);
                }
                if self.run("seat_capture", p).is_none() {
                    let e = std::mem::take(&mut self.status).text;
                    if let Some(b) = self.capture_align_box.as_mut() {
                        b.error = Some(e);
                    }
                } else if let Some(b) = self.capture_align_box.as_mut() {
                    b.error = None;
                }
            }
        } else if delete_cap {
            if let Some(name) = self.capture_align_box.as_ref().map(|b| b.selected.clone()) {
                self.remove_capture_group(&name);
                if let Some(b) = self.capture_align_box.as_mut() {
                    b.selected.clear();
                    b.error = None;
                }
            }
        } else if close || r.should_close() {
            self.capture_align_box = None;
        }
    }

    pub(crate) fn remove_capture_group(&mut self, name: &str) {
        let groups = capture::list_captures(&self.session.model);
        let Some(g) = groups.into_iter().find(|g| g.name == name) else { return };
        let mut ids = g.all_ids();
        ids.extend_from_slice(&g.deviation_ids);
        if !ids.is_empty() {
            self.run("delete", json!({ "ids": ids }));
        }
    }

    pub(crate) fn capture_target_level(&self) -> Option<Id> {
        if let crate::Sheet::Plan(key) | crate::Sheet::Ceiling(key) = self.sheet
            && let Some(level) = self.session.model.plan_level(key)
        {
            return Some(level);
        }
        if let Some(key) = self.studio.last_plan_id
            && let Some(level) = self.session.model.plan_level(key)
        {
            return Some(level);
        }
        self.session.model.levels().first().map(|(id, _)| *id)
    }

    pub(crate) fn ensure_plan_view_active(&mut self) {
        if matches!(self.sheet, crate::Sheet::Plan(_)) {
            return;
        }
        let target = self
            .studio
            .last_plan_id
            .filter(|id| self.session.model.plan_level(*id).is_some())
            .or_else(|| self.session.model.levels().first().map(|(id, _)| *id));
        if let Some(id) = target {
            self.open_sheet(crate::Sheet::Plan(id));
        }
    }
}

fn parse_deviation_view(v: &Value) -> Option<DeviationView> {
    let rep = v.get("report")?;
    let label = v["label"].as_str().unwrap_or("scan").to_string();
    let histogram = rep["histogram"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|b| {
                    (b["from_mm"].as_f64().unwrap_or(0.0), b["to_mm"].as_f64().unwrap_or(0.0), b["count"].as_u64().unwrap_or(0) as usize)
                })
                .collect()
        })
        .unwrap_or_default();
    let worst = rep["worst_elements"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|w| {
                    Some((
                        w["id"].as_u64()?,
                        w["category"].as_str().unwrap_or("element").to_string(),
                        w["samples"].as_u64().unwrap_or(0) as usize,
                        w["mean_mm"].as_f64().unwrap_or(0.0),
                        w["p95_mm"].as_f64().unwrap_or(0.0),
                        w["max_mm"].as_f64().unwrap_or(0.0),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    Some(DeviationView {
        label,
        sample_count: rep["sample_count"].as_u64().unwrap_or(0) as usize,
        model_triangles: rep["model_triangles"].as_u64().unwrap_or(0) as usize,
        mean_mm: rep["mean_mm"].as_f64().unwrap_or(0.0),
        p50_mm: rep["p50_mm"].as_f64().unwrap_or(0.0),
        p95_mm: rep["p95_mm"].as_f64().unwrap_or(0.0),
        max_mm: rep["max_mm"].as_f64().unwrap_or(0.0),
        within_pct: rep["within_tolerance_pct"].as_f64().unwrap_or(0.0),
        max_distance_mm: rep["max_distance_mm"].as_f64().unwrap_or(600.0),
        heatmap_id: v["heatmap_id"].as_u64(),
        histogram,
        worst,
    })
}
