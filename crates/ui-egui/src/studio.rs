//! HomeMaker-inspired Easy Studio designer mode inside BIMCraft's egui frontend.
//! Provides a clean Sims-style bottom build dock, visual room/wall/door/window/furnish/roof
//! catalogs, a live synchronized Split 2D Plan + 3D Orbit/Walk viewport, a Rooms & Reality
//! Captures sidebar (with Move House, Rotate Site, Auto-Seat, and Deviation), and a compact
//! context inspector — all backed strictly by `BimApp::run` (`Session::execute`) so undo/redo,
//! Co-Work, and switching back to Pro BIMCraft (`BIMCraft` / `Rev`) stay 100% seamless.

use bimcraft_capture as capture;
use bimcraft_core::geom::P2;
use bimcraft_core::graphics::VisualStyle;
use bimcraft_core::ids::Id;
use bimcraft_core::model::Element;
use bimcraft_i18n::msg;
use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Key, Margin, Modifiers, Panel, Pos2, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2,
};
use serde_json::json;

use crate::lang::{t, tf};
use crate::style::{self, Profile, pal};
use crate::{BimApp, Sheet, Status, Tool};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StudioLayout {
    #[default]
    Split,
    Plan2D,
    View3D,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DockCategory {
    #[default]
    Select,
    Room,
    Wall,
    Door,
    Window,
    Furnish,
    Roof,
    Delete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StudioRoofStyle {
    #[default]
    Gable,
    Hip,
    Shed,
    Flat,
}

pub(crate) struct RoomPreset {
    pub(crate) name: &'static str,
    pub(crate) width_mm: f64,
    pub(crate) depth_mm: f64,
}

pub(crate) const ROOM_PRESETS: &[RoomPreset] = &[
    RoomPreset { name: msg!("Living Room"), width_mm: 5000.0, depth_mm: 4000.0 },
    RoomPreset { name: msg!("Bedroom"), width_mm: 4000.0, depth_mm: 3500.0 },
    RoomPreset { name: msg!("Kitchen"), width_mm: 4000.0, depth_mm: 3000.0 },
    RoomPreset { name: msg!("Bathroom"), width_mm: 2500.0, depth_mm: 2000.0 },
    RoomPreset { name: msg!("Office"), width_mm: 3500.0, depth_mm: 3000.0 },
    RoomPreset { name: msg!("Garage"), width_mm: 6000.0, depth_mm: 6000.0 },
    RoomPreset { name: msg!("Closet"), width_mm: 2000.0, depth_mm: 1500.0 },
];

pub(crate) struct StudioState {
    pub(crate) layout: StudioLayout,
    pub(crate) split_ratio: f32,
    pub(crate) left_open: bool,
    pub(crate) right_open: bool,
    pub(crate) dock: DockCategory,
    pub(crate) pending_room_stamp: Option<usize>,
    pub(crate) place_capture: Option<String>,
    pub(crate) selected_capture: Option<String>,
    pub(crate) roof_style: StudioRoofStyle,
    pub(crate) roof_slope_deg: f64,
    pub(crate) roof_overhang_mm: f64,
    pub(crate) last_plan_id: Option<Id>,
    pub(crate) room_name_draft: Option<(Id, String)>,
}

impl Default for StudioState {
    fn default() -> Self {
        Self {
            layout: StudioLayout::Split,
            split_ratio: 0.50,
            left_open: true,
            right_open: true,
            dock: DockCategory::Select,
            pending_room_stamp: None,
            place_capture: None,
            selected_capture: None,
            roof_style: StudioRoofStyle::Gable,
            roof_slope_deg: 30.0,
            roof_overhang_mm: 450.0,
            last_plan_id: None,
            room_name_draft: None,
        }
    }
}

impl BimApp {
    /// Ensures `studio.last_plan_id` points to a valid floor plan level in the current model.
    fn studio_plan_id(&mut self) -> Option<Id> {
        if let Sheet::Plan(id) = self.sheet
            && self.session.model.plan_level(id).is_some()
        {
            self.studio.last_plan_id = Some(id);
            return Some(id);
        }
        if let Some(id) = self.studio.last_plan_id
            && self.session.model.plan_level(id).is_some()
        {
            return Some(id);
        }
        let first = self.session.model.levels().first().map(|(id, _)| *id);
        self.studio.last_plan_id = first;
        first
    }

    /// Top Studio strip: view layout (Split 2D+3D / 2D / 3D / Walk), level pills, 3D visual style, and quick toggles.
    pub(crate) fn studio_top_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            && (self.studio.place_capture.is_some() || self.studio.pending_room_stamp.is_some())
        {
            self.studio.place_capture = None;
            self.studio.pending_room_stamp = None;
            self.status = Status::default();
        }
        let card = style::card([true, true, true, false]).inner_margin(Margin::symmetric(10, 5));
        Panel::top("studio-bar").frame(card).show_separator_line(false).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                // View Layout switcher
                let split_on = self.studio.layout == StudioLayout::Split;
                if ui.selectable_label(split_on, t("Split 2D + 3D")).clicked() {
                    self.studio.layout = StudioLayout::Split;
                }
                if ui.selectable_label(self.studio.layout == StudioLayout::Plan2D, t("2D Plan")).clicked() {
                    self.studio.layout = StudioLayout::Plan2D;
                    if let Some(id) = self.studio_plan_id() {
                        self.open_sheet(Sheet::Plan(id));
                    }
                }
                if ui.selectable_label(self.studio.layout == StudioLayout::View3D, t("3D View")).clicked() {
                    self.studio.layout = StudioLayout::View3D;
                    self.open_sheet(Sheet::View3D);
                }
                let flying = self.orbit.fly.is_some();
                if ui.selectable_label(flying, t("Walk / Fly")).clicked() {
                    if self.studio.layout == StudioLayout::Plan2D {
                        self.studio.layout = StudioLayout::Split;
                    }
                    self.open_sheet(Sheet::View3D);
                    self.toggle_fly();
                }

                ui.separator();

                // Level quick pills
                let active_plan = self.studio_plan_id();
                let levels: Vec<(Id, String)> = self.session.model.levels().into_iter().map(|(id, l)| (id, l.name.clone())).collect();
                for (id, name) in &levels {
                    let active = active_plan == Some(*id);
                    if ui.selectable_label(active, name).clicked() {
                        self.studio.last_plan_id = Some(*id);
                        self.open_sheet(Sheet::Plan(*id));
                    }
                }
                if ui.small_button(t("+ Floor")).on_hover_text(t("Add a new story 3.0 m above the highest level")).clicked() {
                    let next_z = self.session.model.levels().into_iter().map(|(_, l)| l.elevation).fold(0.0_f64, f64::max) + 3000.0;
                    let n = levels.len() + 1;
                    if let Some(v) = self.run("level", json!({"name": format!("Level {n}"), "elevation": next_z}))
                        && let Some(new_id) = v["id"].as_u64()
                    {
                        self.studio.last_plan_id = Some(new_id);
                        self.open_sheet(Sheet::Plan(new_id));
                    }
                }

                ui.separator();

                // 3D visual style chips
                let cur_style = self.graphics_shown().style;
                for v in VisualStyle::ALL {
                    if ui.selectable_label(cur_style == v, t(v.name())).clicked() {
                        self.set_visual_style(v);
                    }
                }

                ui.separator();

                // Quick sidebar & capture toggles
                if ui.selectable_label(self.studio.left_open, t("Rooms & Scans")).clicked() {
                    self.studio.left_open = !self.studio.left_open;
                }
                if ui.selectable_label(self.studio.right_open, t("Inspector")).clicked() {
                    self.studio.right_open = !self.studio.right_open;
                }
                if ui.button(t("Pro BIM")).on_hover_text(t("Switch back to full BIMCraft interface")).clicked() {
                    self.profile = Profile::BimCraft;
                }
            });
        });
    }

    /// Left Studio sidebar: Rooms in Plan quick list + Reality Captures & Site Alignment controls.
    pub(crate) fn studio_left_panel(&mut self, ui: &mut Ui) {
        if !self.studio.left_open {
            return;
        }
        let ctx = ui.ctx().clone();
        let card = style::card([true, true, true, true]).inner_margin(Margin::symmetric(10, 8));
        Panel::left("studio-left")
            .default_size(248.0)
            .min_size(200.0)
            .max_size(340.0)
            .resizable(true)
            .frame(card)
            .show_separator_line(false)
            .show(ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    // --- ROOMS IN PLAN ---
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("ROOMS IN PLAN")).strong().small().color(pal().muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button(t("+ Room")).clicked() {
                                self.studio.dock = DockCategory::Room;
                                self.studio.pending_room_stamp = Some(0);
                                self.ensure_plan_view_active();
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let active_level_guid = self
                        .studio_plan_id()
                        .and_then(|id| self.session.model.plan_level(id))
                        .and_then(|lid| self.session.model.elements.guid(lid));
                    let room_calc = bimcraft_core::rooms::Rooms::new(&self.session.model);
                    let rooms: Vec<(Id, String, String, Option<f64>)> = self
                        .session
                        .model
                        .elements
                        .iter()
                        .filter_map(|(&id, e)| match e {
                            Element::Room(r) if active_level_guid.is_none_or(|g| r.level == g) => {
                                let area = room_calc.region(r).map(|reg| bimcraft_core::geom::area(&reg.outer).abs() / 1e6);
                                Some((id, r.name.clone(), r.number.clone(), area))
                            }
                            _ => None,
                        })
                        .collect();
                    if rooms.is_empty() {
                        ui.label(
                            RichText::new(t("No rooms yet. Pick Room below to stamp a room box or draw walls.")).small().color(pal().muted),
                        );
                    } else {
                        for (id, name, number, area) in rooms {
                            let selected = self.selection.contains(&id);
                            let area_text = area.map(|a| format!("  ({a:.1} m²)")).unwrap_or_default();
                            let title =
                                if name.trim().is_empty() { format!("Room {number}{area_text}") } else { format!("{name}{area_text}") };
                            if ui.selectable_label(selected, title).clicked() {
                                self.selection = [id].into_iter().collect();
                                self.studio.right_open = true;
                            }
                        }
                    }

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);

                    // --- REALITY CAPTURES & SITE ---
                    ui.label(RichText::new(t("REALITY CAPTURES")).strong().small().color(pal().muted));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(t("Kinect Bundle…"))
                            .on_hover_text(t("Import a Kinect / HomeMaker capture.json bundle folder"))
                            .clicked()
                        {
                            self.import_capture_dialog(&ctx);
                        }
                        if ui
                            .button(t("ODM Folder…"))
                            .on_hover_text(t("Import an OpenDroneMap / WebODM photogrammetry output folder"))
                            .clicked()
                        {
                            self.import_odm_folder_dialog(&ctx);
                        }
                        if ui.button(t("ODM OBJ/ZIP…")).on_hover_text(t("Import an ODM .obj model or .zip archive")).clicked() {
                            self.import_odm_file_dialog(&ctx);
                        }
                    });
                    ui.add_space(6.0);

                    let groups = capture::list_captures(&self.session.model);
                    if groups.is_empty() {
                        ui.label(
                            RichText::new(t(
                                "Import a Kinect scan or ODM photogrammetry model to trace plans, seat terrain, and measure deviation.",
                            ))
                            .small()
                            .color(pal().muted),
                        );
                    } else {
                        if self.studio.selected_capture.as_ref().is_none_or(|n| !groups.iter().any(|g| &g.name == n)) {
                            self.studio.selected_capture = groups.first().map(|g| g.name.clone());
                        }
                        for g in &groups {
                            let is_sel = self.studio.selected_capture.as_deref() == Some(g.name.as_str());
                            let summary =
                                format!("{} ({} plan, {} cloud, {} mesh)", g.name, g.cad_ids.len(), g.cloud_ids.len(), g.mesh_ids.len());
                            if ui.selectable_label(is_sel, summary).clicked() {
                                self.studio.selected_capture = Some(g.name.clone());
                            }
                        }
                        if let Some(active_cap) = self.studio.selected_capture.clone() {
                            ui.add_space(6.0);
                            let placing = self.studio.place_capture.as_deref() == Some(active_cap.as_str());
                            if ui
                                .selectable_label(placing, t("Move House (Click Plan)"))
                                .on_hover_text(t("Click where the house should sit on the scan; auto-seats ground vertically"))
                                .clicked()
                            {
                                if placing {
                                    self.studio.place_capture = None;
                                } else {
                                    self.studio.place_capture = Some(active_cap.clone());
                                    self.studio.pending_room_stamp = None;
                                    self.ensure_plan_view_active();
                                    self.status = Status {
                                        text: t("Click on the scan in 2D Plan where the house should sit (Esc to cancel).").into(),
                                        error: false,
                                    };
                                }
                            }
                            ui.add_space(4.0);
                            ui.label(RichText::new(t("Rotate Site")).small().color(pal().muted));
                            ui.horizontal_wrapped(|ui| {
                                for (lbl, deg) in
                                    [("-90°", -90.0), ("-15°", -15.0), ("-5°", -5.0), ("+5°", 5.0), ("+15°", 15.0), ("+90°", 90.0)]
                                {
                                    if ui.small_button(lbl).clicked() {
                                        self.run("align_capture", json!({"capture": active_cap, "angle": deg, "seat": true}));
                                    }
                                }
                            });
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button(t("Auto-Seat Ground")).clicked() {
                                    let mut p = json!({"capture": active_cap});
                                    if let Some(level) = self.capture_target_level() {
                                        p["level"] = json!(level);
                                    }
                                    self.run("seat_capture", p);
                                }
                                if ui.button(t("Deviation…")).clicked() {
                                    self.open_deviation_box(Some(active_cap.clone()));
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button(t("More Align…")).clicked() {
                                    self.open_capture_align_box(Some(active_cap.clone()));
                                }
                                if ui.small_button(t("Remove")).clicked() {
                                    self.remove_capture_group(&active_cap);
                                    self.studio.selected_capture = None;
                                }
                            });
                        }
                    }
                });
            });
    }

    /// Right Studio compact context inspector (shown when an element is selected).
    pub(crate) fn studio_right_panel(&mut self, ui: &mut Ui) {
        if !self.studio.right_open || self.selection.is_empty() {
            return;
        }
        let ids: Vec<Id> = self.selection.to_vec();
        let card = style::card([true, true, true, true]).inner_margin(Margin::symmetric(10, 8));
        Panel::right("studio-right")
            .default_size(248.0)
            .min_size(200.0)
            .max_size(340.0)
            .resizable(true)
            .frame(card)
            .show_separator_line(false)
            .show(ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    if ids.len() > 1 {
                        ui.label(RichText::new(tf("{} Elements Selected", &[&ids.len().to_string()])).strong());
                        ui.add_space(8.0);
                        if ui.button(t("Delete Selected")).clicked() {
                            self.run("delete", json!({"ids": ids}));
                            self.selection.clear();
                        }
                        return;
                    }
                    let id = ids[0];
                    let Some(elem) = self.session.model.elements.get(id).cloned() else { return };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} #{id}", elem.category())).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button(t("Delete")).clicked() {
                                self.run("delete", json!({"ids": [id]}));
                                self.selection.clear();
                            }
                        });
                    });
                    ui.separator();
                    ui.add_space(6.0);

                    if let Some(cap) = capture::capture_name_of(&elem) {
                        let cap_name = cap.to_string();
                        ui.label(tf("Capture: {}", &[&cap_name]));
                        ui.add_space(4.0);
                        if ui.button(t("Move House (Click Plan)")).clicked() {
                            self.studio.place_capture = Some(cap_name.clone());
                            self.ensure_plan_view_active();
                        }
                        if ui.button(t("Auto-Seat Ground")).clicked() {
                            self.run("seat_capture", json!({"capture": cap_name}));
                        }
                        if ui.button(t("Deviation Heatmap…")).clicked() {
                            self.open_deviation_box(Some(cap_name));
                        }
                        return;
                    }

                    match elem {
                        Element::Wall(w) => {
                            let len = w.start.dist(w.end);
                            ui.label(tf("Length: {} mm", &[&format!("{len:.0}")]));
                            ui.label(tf("Height: {} mm", &[&format!("{:.0}", w.height)]));
                            ui.add_space(6.0);
                            ui.label(RichText::new(t("Quick Height")).small().color(pal().muted));
                            ui.horizontal_wrapped(|ui| {
                                for h in [2400.0, 2700.0, 3000.0, 3600.0] {
                                    let on = (w.height - h).abs() < 1.0;
                                    if ui.selectable_label(on, format!("{:.1} m", h / 1000.0)).clicked() {
                                        self.run("modify", json!({"id": id, "height": h}));
                                    }
                                }
                            });
                            ui.add_space(6.0);
                            ui.label(RichText::new(t("Wall Style")).small().color(pal().muted));
                            let wall_types: Vec<String> = self.session.model.types.wall.keys().cloned().collect();
                            for wt in wall_types {
                                if ui.selectable_label(w.type_name == wt, &wt).clicked() {
                                    self.run("modify", json!({"id": id, "type": wt}));
                                }
                            }
                        }
                        Element::Room(r) => {
                            if self.studio.room_name_draft.as_ref().is_none_or(|(rid, _)| *rid != id) {
                                self.studio.room_name_draft = Some((id, r.name.clone()));
                            }
                            ui.label(t("Room Name"));
                            if let Some((_, draft)) = self.studio.room_name_draft.as_mut() {
                                let resp = ui.add(TextEdit::singleline(draft));
                                if (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) || ui.button(t("Rename")).clicked() {
                                    let new_name = draft.trim().to_string();
                                    self.run("modify", json!({"id": id, "name": new_name}));
                                }
                            }
                            let room_area = bimcraft_core::rooms::Rooms::new(&self.session.model)
                                .region(&r)
                                .map(|reg| bimcraft_core::geom::area(&reg.outer).abs() / 1e6);
                            if let Some(area) = room_area {
                                ui.add_space(6.0);
                                ui.label(tf("Area: {} m²", &[&format!("{area:.2}")]));
                            }
                        }
                        Element::Door(o) => {
                            ui.label(tf("Style: {}", &[&o.type_name]));
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui.button(t("Flip Swing")).clicked() {
                                    self.run("modify", json!({"id": id, "flip_facing": !o.flip_facing}));
                                }
                                if ui.button(t("Flip Hand")).clicked() {
                                    self.run("modify", json!({"id": id, "flip_hand": !o.flip_hand}));
                                }
                            });
                            ui.add_space(6.0);
                            let door_types: Vec<String> = self.session.model.types.door.keys().cloned().collect();
                            for dt in door_types {
                                if ui.selectable_label(o.type_name == dt, &dt).clicked() {
                                    self.run("modify", json!({"id": id, "type": dt}));
                                }
                            }
                        }
                        Element::Window(o) => {
                            ui.label(tf("Style: {}", &[&o.type_name]));
                            ui.label(tf("Sill: {} mm", &[&format!("{:.0}", o.sill)]));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for s in [600.0, 900.0, 1100.0, 1400.0] {
                                    if ui.selectable_label((o.sill - s).abs() < 1.0, format!("{s:.0}")).clicked() {
                                        self.run("modify", json!({"id": id, "sill": s}));
                                    }
                                }
                            });
                            ui.add_space(6.0);
                            let win_types: Vec<String> = self.session.model.types.window.keys().cloned().collect();
                            for wt in win_types {
                                if ui.selectable_label(o.type_name == wt, &wt).clicked() {
                                    self.run("modify", json!({"id": id, "type": wt}));
                                }
                            }
                        }
                        Element::Component(c) => {
                            ui.label(tf("Item: {}", &[&c.family]));
                            ui.label(tf("Size: {}", &[&c.type_name]));
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui.button(t("Rotate 90°")).clicked() {
                                    let next = (c.angle + 90.0) % 360.0;
                                    self.run("modify", json!({"id": id, "angle": next}));
                                }
                                if ui.button(t("Rotate 45°")).clicked() {
                                    let next = (c.angle + 45.0) % 360.0;
                                    self.run("modify", json!({"id": id, "angle": next}));
                                }
                            });
                        }
                        Element::Roof(r) => {
                            ui.label(tf("Slope: {}°", &[&format!("{:.1}", r.slope)]));
                            ui.label(tf("Overhang: {} mm", &[&format!("{:.0}", r.overhang)]));
                            ui.add_space(6.0);
                            ui.label(RichText::new(t("Quick Pitch")).small().color(pal().muted));
                            ui.horizontal_wrapped(|ui| {
                                for deg in [0.0, 15.0, 25.0, 30.0, 35.0, 45.0] {
                                    if ui.selectable_label((r.slope - deg).abs() < 0.5, format!("{deg:.0}°")).clicked() {
                                        self.run("modify", json!({"id": id, "slope": deg}));
                                    }
                                }
                            });
                        }
                        _ => {
                            ui.label(RichText::new(t("Switch to Pro BIM for full parametric properties.")).small().color(pal().muted));
                        }
                    }
                });
            });
    }

    /// Bottom Sims-style build dock with contextual visual catalog strip + 8 main tools.
    pub(crate) fn studio_bottom_dock(&mut self, ui: &mut Ui) {
        let card = style::card([true, true, false, true]).inner_margin(Margin::symmetric(12, 8));
        Panel::bottom("studio-dock").frame(card).show_separator_line(false).show(ui, |ui| {
            // Contextual catalog strip for the active dock category
            match self.studio.dock {
                DockCategory::Select => {}
                DockCategory::Room => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(t("Stamp Room:")).small().color(pal().muted));
                        for (idx, preset) in ROOM_PRESETS.iter().enumerate() {
                            let label = format!("{} ({:.1}×{:.1}m)", t(preset.name), preset.width_mm / 1000.0, preset.depth_mm / 1000.0);
                            let armed = self.studio.pending_room_stamp == Some(idx);
                            if ui.selectable_label(armed, label).clicked() {
                                self.studio.pending_room_stamp = Some(idx);
                                self.studio.place_capture = None;
                                self.tool = Tool::Modify;
                                self.ensure_plan_view_active();
                                self.status =
                                    Status { text: t("Click on 2D Plan to stamp this room box (Esc to cancel).").into(), error: false };
                            }
                        }
                        ui.separator();
                        if ui.selectable_label(matches!(self.tool, Tool::Room), t("Label Enclosed Room")).clicked() {
                            self.studio.pending_room_stamp = None;
                            self.tool = Tool::Room;
                            self.ensure_plan_view_active();
                        }
                    });
                    ui.add_space(4.0);
                }
                DockCategory::Wall => {
                    let wall_types: Vec<String> = self.session.model.types.wall.keys().cloned().collect();
                    let current = self
                        .types
                        .get("wall")
                        .cloned()
                        .or_else(|| self.session.model.default_type("wall").map(str::to_string))
                        .unwrap_or_default();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(t("Wall Type:")).small().color(pal().muted));
                        for wt in wall_types {
                            if ui.selectable_label(current == wt, &wt).clicked() {
                                self.types.insert("wall", wt);
                                self.tool = Tool::Wall(Vec::new());
                            }
                        }
                        ui.separator();
                        ui.checkbox(&mut self.chain, t("Chain Walls"));
                    });
                    ui.add_space(4.0);
                }
                DockCategory::Door => {
                    let door_types: Vec<String> = self.session.model.types.door.keys().cloned().collect();
                    let current = self
                        .types
                        .get("door")
                        .cloned()
                        .or_else(|| self.session.model.default_type("door").map(str::to_string))
                        .unwrap_or_default();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(t("Door Style:")).small().color(pal().muted));
                        for dt in door_types {
                            if ui.selectable_label(current == dt, &dt).clicked() {
                                self.types.insert("door", dt);
                                self.tool = Tool::Door;
                            }
                        }
                    });
                    ui.add_space(4.0);
                }
                DockCategory::Window => {
                    let win_types: Vec<String> = self.session.model.types.window.keys().cloned().collect();
                    let current = self
                        .types
                        .get("window")
                        .cloned()
                        .or_else(|| self.session.model.default_type("window").map(str::to_string))
                        .unwrap_or_default();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(t("Window Style:")).small().color(pal().muted));
                        for wt in win_types {
                            if ui.selectable_label(current == wt, &wt).clicked() {
                                self.types.insert("window", wt);
                                self.tool = Tool::Window;
                            }
                        }
                    });
                    ui.add_space(4.0);
                }
                DockCategory::Furnish => {
                    let items: Vec<(String, String)> = self
                        .session
                        .model
                        .families
                        .iter()
                        .filter(|(name, fam)| !name.starts_with(capture::CAPTURE_PREFIX) && fam.source.is_none() && !fam.types.is_empty())
                        .filter_map(|(name, fam)| {
                            let first_ty = fam.types.keys().next()?.clone();
                            Some((name.clone(), first_ty))
                        })
                        .collect();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(t("Furniture & Fixtures (Space rotates 90°):")).small().color(pal().muted));
                        for (fam, ty) in items {
                            let active = self.component.as_ref().is_some_and(|(f, _)| f == &fam) && matches!(self.tool, Tool::Component);
                            if ui.selectable_label(active, &fam).clicked() {
                                self.component = Some((fam, ty));
                                self.tool = Tool::Component;
                            }
                        }
                    });
                    ui.add_space(4.0);
                }
                DockCategory::Roof => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(t("Roof Style:")).small().color(pal().muted));
                        for (st, lbl) in [
                            (StudioRoofStyle::Gable, t("Gable")),
                            (StudioRoofStyle::Hip, t("Hip")),
                            (StudioRoofStyle::Shed, t("Shed")),
                            (StudioRoofStyle::Flat, t("Flat")),
                        ] {
                            if ui.selectable_label(self.studio.roof_style == st, lbl).clicked() {
                                self.studio.roof_style = st;
                            }
                        }
                        ui.separator();
                        ui.label(RichText::new(t("Pitch:")).small().color(pal().muted));
                        for deg in [15.0, 25.0, 30.0, 35.0, 45.0] {
                            if ui.selectable_label((self.studio.roof_slope_deg - deg).abs() < 0.5, format!("{deg:.0}°")).clicked() {
                                self.studio.roof_slope_deg = deg;
                            }
                        }
                        ui.separator();
                        if ui
                            .button(t("Auto-Roof over Walls"))
                            .on_hover_text(t("Generates a parametric roof over your building's wall footprint"))
                            .clicked()
                        {
                            self.studio_auto_roof();
                        }
                        if ui.button(t("Draw Footprint")).clicked() {
                            self.tool = Tool::Roof;
                            self.ensure_plan_view_active();
                        }
                    });
                    ui.add_space(4.0);
                }
                DockCategory::Delete => {
                    ui.horizontal_wrapped(|ui| {
                        if !self.selection.is_empty() {
                            let count = self.selection.len();
                            if ui.button(tf("Delete {} Selected", &[&count.to_string()])).clicked() {
                                let ids: Vec<Id> = self.selection.to_vec();
                                self.run("delete", json!({"ids": ids}));
                                self.selection.clear();
                            }
                        } else {
                            ui.label(RichText::new(t("Select any element in 2D or 3D, then press Delete.")).small().color(pal().muted));
                        }
                    });
                    ui.add_space(4.0);
                }
            }

            // Main 8 Sims-style build buttons
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let tools = [
                    (DockCategory::Select, t("Select"), t("Select, drag, and edit walls, rooms, openings, and furniture")),
                    (DockCategory::Room, t("Room"), t("Stamp complete rooms (4 walls + floor + label) in one click")),
                    (DockCategory::Wall, t("Wall"), t("Draw exterior, interior, or timber-framed walls")),
                    (DockCategory::Door, t("Door"), t("Place doors onto walls")),
                    (DockCategory::Window, t("Window"), t("Place windows onto walls")),
                    (DockCategory::Furnish, t("Furnish"), t("Place furniture, cabinets, and plumbing fixtures")),
                    (DockCategory::Roof, t("Roof"), t("Auto-build gable, hip, shed, or flat roofs over walls")),
                    (DockCategory::Delete, t("Delete"), t("Delete selected elements")),
                ];
                for (cat, label, tip) in tools {
                    let active = self.studio.dock == cat;
                    let fill = if active { pal().accent } else { pal().surface };
                    let text_col = if active { Color32::WHITE } else { pal().text };
                    let btn = egui::Button::new(RichText::new(label).color(text_col).strong())
                        .fill(fill)
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(76.0, 32.0));
                    if ui.add(btn).on_hover_text(tip).clicked() {
                        self.activate_studio_dock(cat);
                    }
                }
            });
        });
    }

    fn activate_studio_dock(&mut self, cat: DockCategory) {
        self.studio.dock = cat;
        self.studio.place_capture = None;
        if cat != DockCategory::Room {
            self.studio.pending_room_stamp = None;
        }
        match cat {
            DockCategory::Select => {
                self.tool = Tool::Modify;
            }
            DockCategory::Room => {
                self.studio.pending_room_stamp = Some(0);
                self.tool = Tool::Modify;
                self.ensure_plan_view_active();
            }
            DockCategory::Wall => {
                self.tool = Tool::Wall(Vec::new());
                self.ensure_plan_view_active();
            }
            DockCategory::Door => {
                self.tool = Tool::Door;
                self.ensure_plan_view_active();
            }
            DockCategory::Window => {
                self.tool = Tool::Window;
                self.ensure_plan_view_active();
            }
            DockCategory::Furnish => {
                if self.component.is_none() {
                    let first = self
                        .session
                        .model
                        .families
                        .iter()
                        .find(|(n, f)| !n.starts_with(capture::CAPTURE_PREFIX) && f.source.is_none() && !f.types.is_empty())
                        .and_then(|(n, f)| Some((n.clone(), f.types.keys().next()?.clone())));
                    self.component = first;
                }
                self.tool = Tool::Component;
            }
            DockCategory::Roof => {
                self.tool = Tool::Modify;
            }
            DockCategory::Delete => {
                if !self.selection.is_empty() {
                    let ids: Vec<Id> = self.selection.to_vec();
                    self.run("delete", json!({"ids": ids}));
                    self.selection.clear();
                }
                self.tool = Tool::Modify;
            }
        }
    }

    /// Central Studio viewport: Split 2D Plan + 3D Orbit/Walk, or full 2D / full 3D.
    pub(crate) fn studio_central(&mut self, ui: &mut Ui) {
        let pane = ui.available_rect_before_wrap();
        self.views_rect = pane;
        self.tabs_foot = f32::NEG_INFINITY;
        let plan_id = self.studio_plan_id();
        let plan_sheet = plan_id.map(Sheet::Plan);

        match (self.studio.layout, plan_sheet) {
            (StudioLayout::Split, Some(ps)) => {
                let divider_w = 6.0;
                let total_w = (pane.width() - divider_w).max(200.0);
                let left_w = (total_w * self.studio.split_ratio).clamp(160.0, (total_w - 160.0).max(160.0));
                let left_rect = Rect::from_min_size(pane.min, vec2(left_w, pane.height()));
                let div_rect = Rect::from_min_size(pos2(left_rect.right(), pane.top()), vec2(divider_w, pane.height()));
                let right_rect = Rect::from_min_max(pos2(div_rect.right(), pane.top()), pane.max);

                // Seamless hover/press activation between 2D Plan and 3D Orbit panes
                let want_activate = ui.input(|i| {
                    i.pointer.primary_pressed()
                        || i.pointer.secondary_pressed()
                        || i.pointer.button_pressed(egui::PointerButton::Middle)
                        || i.smooth_scroll_delta.length_sq() > 0.0
                });
                if want_activate
                    && !ui.ctx().egui_is_using_pointer()
                    && let Some(pos) = ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()))
                {
                    if left_rect.contains(pos) && self.sheet != ps {
                        self.open_sheet(ps);
                        self.canvas.wake(ui);
                    } else if right_rect.contains(pos) && self.sheet != Sheet::View3D {
                        self.open_sheet(Sheet::View3D);
                    }
                }

                // Draw 2D Plan on left
                let mut left_ui = ui.new_child(UiBuilder::new().id_salt("studio-plan-pane").max_rect(left_rect));
                self.view_pane(&mut left_ui, ps);
                if let Some(pid) = plan_id {
                    self.studio_plan_overlay(&mut left_ui, left_rect, pid);
                }

                // Draggable split divider
                let div_resp = ui.interact(div_rect, egui::Id::new("studio-split-divider"), Sense::drag());
                if div_resp.hovered() || div_resp.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                }
                if div_resp.dragged() && pane.width() > 100.0 {
                    let next = (self.studio.split_ratio + div_resp.drag_delta().x / pane.width()).clamp(0.25, 0.75);
                    self.studio.split_ratio = next;
                }
                let div_color = if div_resp.hovered() || div_resp.dragged() { pal().accent } else { pal().border };
                ui.painter().rect_filled(div_rect, 0.0, pal().panel);
                ui.painter().line_segment(
                    [pos2(div_rect.center().x, div_rect.top() + 8.0), pos2(div_rect.center().x, div_rect.bottom() - 8.0)],
                    Stroke::new(2.0, div_color),
                );

                // Draw 3D View on right
                let mut right_ui = ui.new_child(UiBuilder::new().id_salt("studio-3d-pane").max_rect(right_rect));
                self.view_pane(&mut right_ui, Sheet::View3D);

                self.work = if self.sheet == Sheet::View3D { right_rect } else { left_rect };
                self.view_rect = self.work;
            }
            (StudioLayout::Plan2D, Some(ps)) => {
                if self.sheet != ps {
                    self.open_sheet(ps);
                }
                ui.scope_builder(UiBuilder::new().max_rect(pane), |ui| {
                    self.view_pane(ui, ps);
                    if let Some(pid) = plan_id {
                        self.studio_plan_overlay(ui, pane, pid);
                    }
                });
                self.work = pane;
                self.view_rect = pane;
            }
            _ => {
                if self.sheet != Sheet::View3D {
                    self.open_sheet(Sheet::View3D);
                }
                ui.scope_builder(UiBuilder::new().max_rect(pane), |ui| self.view_pane(ui, Sheet::View3D));
                self.work = pane;
                self.view_rect = pane;
            }
        }
    }

    /// Handles interactive Move House (`place_capture`) and Stamp Room (`pending_room_stamp`) overlays on the 2D Plan.
    pub(crate) fn studio_plan_overlay(&mut self, ui: &mut Ui, rect: Rect, plan_id: Id) {
        let placing_cap = self.studio.place_capture.clone();
        let stamping_room = self.studio.pending_room_stamp;
        if placing_cap.is_none() && stamping_room.is_none() {
            return;
        }
        let banner_text = if let Some(ref cap) = placing_cap {
            tf("Move House: Click on scan `{}` where the house should sit (Esc to cancel)", &[cap])
        } else if let Some(idx) = stamping_room
            && let Some(preset) = ROOM_PRESETS.get(idx)
        {
            tf(
                "Stamp {}: Click on Plan to place ({} × {} m) — Esc to cancel",
                &[t(preset.name), &format!("{:.1}", preset.width_mm / 1000.0), &format!("{:.1}", preset.depth_mm / 1000.0)],
            )
        } else {
            return;
        };

        // Top floating banner inside the 2D plan pane
        let banner = Rect::from_min_size(pos2(rect.left() + 12.0, rect.top() + 10.0), vec2((rect.width() - 24.0).min(520.0), 28.0));
        ui.painter().rect(banner, CornerRadius::same(6), pal().accent.gamma_multiply(0.92), Stroke::NONE, StrokeKind::Inside);
        ui.painter().text(banner.center(), Align2::CENTER_CENTER, banner_text, FontId::proportional(12.5), Color32::WHITE);

        let Some(view) = self.canvas.view(plan_id) else { return };
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p));
        if let Some(pos) = hover {
            let local = (pos.x - self.canvas.rect.left(), pos.y - self.canvas.rect.top());
            let world = view.mm(local);
            // Draw live footprint preview box for Room Stamp or Move House
            if let Some(idx) = stamping_room
                && let Some(preset) = ROOM_PRESETS.get(idx)
            {
                let hw = preset.width_mm * 0.5;
                let hd = preset.depth_mm * 0.5;
                let corners = [
                    P2(world.0 - hw, world.1 - hd),
                    P2(world.0 + hw, world.1 - hd),
                    P2(world.0 + hw, world.1 + hd),
                    P2(world.0 - hw, world.1 + hd),
                ];
                let pts: Vec<Pos2> = corners
                    .iter()
                    .map(|&p| {
                        let (px, py) = view.px(p);
                        pos2(self.canvas.rect.left() + px, self.canvas.rect.top() + py)
                    })
                    .collect();
                ui.painter().add(egui::Shape::convex_polygon(pts, pal().accent.gamma_multiply(0.22), Stroke::new(2.0, pal().accent)));
            } else if placing_cap.is_some() {
                let (w, d) = capture::building_footprint(&self.session.model, None, 0.0)
                    .map(|(lo, hi)| ((hi[0] - lo[0]).max(3000.0), (hi[1] - lo[1]).max(3000.0)))
                    .unwrap_or((6000.0, 5000.0));
                let hw = w * 0.5;
                let hd = d * 0.5;
                let corners = [
                    P2(world.0 - hw, world.1 - hd),
                    P2(world.0 + hw, world.1 - hd),
                    P2(world.0 + hw, world.1 + hd),
                    P2(world.0 - hw, world.1 + hd),
                ];
                let pts: Vec<Pos2> = corners
                    .iter()
                    .map(|&p| {
                        let (px, py) = view.px(p);
                        pos2(self.canvas.rect.left() + px, self.canvas.rect.top() + py)
                    })
                    .collect();
                ui.painter().add(egui::Shape::convex_polygon(
                    pts,
                    Color32::from_rgba_unmultiplied(40, 200, 220, 48),
                    Stroke::new(2.0, Color32::from_rgb(40, 200, 220)),
                ));
            }

            // Trigger on primary click inside the plan (clear of the top banner)
            let clicked = ui.input(|i| i.pointer.primary_clicked()) && !banner.contains(pos);
            if clicked {
                if let Some(cap) = placing_cap {
                    let mut p = json!({
                        "capture": cap,
                        "place_at": [world.0, world.1],
                        "seat": true,
                    });
                    if let Some(level) = self.capture_target_level() {
                        p["level"] = json!(level);
                    }
                    self.run("align_capture", p);
                    self.studio.place_capture = None;
                } else if let Some(idx) = stamping_room {
                    self.stamp_room_at(world, idx);
                    self.studio.pending_room_stamp = None;
                    self.studio.dock = DockCategory::Select;
                }
            }
        }
    }

    /// Stamps a complete 4-wall + floor + named Room box centered at `center` on the active plan's level.
    fn stamp_room_at(&mut self, center: P2, preset_idx: usize) {
        let Some(preset) = ROOM_PRESETS.get(preset_idx) else { return };
        let Some(level) = self.capture_target_level() else { return };
        // Snap center to 100 mm grid for crisp alignment.
        let cx = (center.0 / 100.0).round() * 100.0;
        let cy = (center.1 / 100.0).round() * 100.0;
        let hw = preset.width_mm * 0.5;
        let hd = preset.depth_mm * 0.5;
        let c0 = [cx - hw, cy - hd];
        let c1 = [cx + hw, cy - hd];
        let c2 = [cx + hw, cy + hd];
        let c3 = [cx - hw, cy + hd];
        let wall_type = self
            .types
            .get("wall")
            .cloned()
            .or_else(|| self.session.model.default_type("wall").map(str::to_string))
            .unwrap_or_else(|| "Generic - 200mm".into());

        self.run("wall", json!({"points": [c0, c1, c2, c3], "closed": true, "level": level, "type": wall_type}));
        self.run("floor", json!({"boundary": [c0, c1, c2, c3], "level": level}));
        if let Some(v) = self.run("room", json!({"point": [cx, cy], "level": level, "name": t(preset.name)}))
            && let Some(rid) = v["id"].as_u64()
        {
            self.selection = [rid].into_iter().collect();
        }
    }

    /// Generates a parametric roof over the authored building's wall footprint on the top story.
    fn studio_auto_roof(&mut self) {
        let Some((lo, hi)) = capture::building_footprint(&self.session.model, None, 0.0) else {
            self.status = Status { text: t("Draw or stamp walls first before generating a roof.").into(), error: true };
            return;
        };
        let levels = self.session.model.levels();
        let top_level = levels.last().map(|(id, _)| *id).or_else(|| self.capture_target_level());
        let Some(level) = top_level else { return };
        let boundary = vec![[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]];
        let mut p = json!({
            "boundary": boundary,
            "level": level,
            "overhang": self.studio.roof_overhang_mm,
        });
        match self.studio.roof_style {
            StudioRoofStyle::Flat => {
                p["slope"] = json!(0.0);
            }
            StudioRoofStyle::Hip => {
                p["slope"] = json!(self.studio.roof_slope_deg);
            }
            StudioRoofStyle::Gable => {
                p["slope"] = json!(self.studio.roof_slope_deg);
                p["gables"] = json!([1, 3]);
            }
            StudioRoofStyle::Shed => {
                p["slope"] = json!(self.studio.roof_slope_deg);
                p["gables"] = json!([1, 2, 3]);
            }
        }
        if let Some(v) = self.run("roof", p)
            && let Some(id) = v["id"].as_u64()
        {
            self.selection = [id].into_iter().collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bimcraft_core::engine::Session;
    use egui_kittest::Harness;

    #[test]
    fn studio_mode_renders_stamps_room_and_builds_roof() {
        let mut app = BimApp::new(Session::new());
        app.profile = Profile::Studio;
        app.stamp_room_at(P2(0.0, 0.0), 0);
        let walls = app.session.model.elements.values().filter(|e| matches!(e, Element::Wall(_))).count();
        let rooms = app.session.model.elements.values().filter(|e| matches!(e, Element::Room(_))).count();
        assert_eq!(walls, 4);
        assert_eq!(rooms, 1);

        app.studio_auto_roof();
        let roofs = app.session.model.elements.values().filter(|e| matches!(e, Element::Roof(_))).count();
        assert_eq!(roofs, 1);

        let mut h = Harness::builder().with_size([1280.0, 800.0]).build_ui_state(|ui, app| app.show_with_parent(ui, None), app);
        h.step();
        h.state_mut().open_deviation_box(None);
        h.step();
        h.state_mut().open_capture_align_box(None);
        h.step();
    }
}
