#[allow(unused_imports)]
use super::*;

impl BimApp {
    /// Collaborate: Co-Work, others working on this project live.
    pub(super) fn collaborate_tab(&mut self, ui: &mut Ui) {
        panel(ui, msg!("Work Together"), |ui| {
            let tip =
                msg!("Co-Work (CW): host this project for others on BIMCraft, or join someone's session, and see each other's edits live");
            if big_button(ui, Icon::Cowork, "Co-Work", self.cowork_dialog.is_some(), tip).clicked() {
                self.open_cowork();
            }
        });
    }

    pub(super) fn manage_tab(&mut self, ui: &mut Ui) {
        panel(ui, "Settings", |ui| {
            let tip = msg!("Materials: the project's library, each material's colour in 3D and the patterns its cut and its surfaces show");
            if big_button(ui, Icon::Materials, "Materials", self.materials_dialog.is_some(), tip).clicked() {
                self.materials_dialog = Some(materials::MaterialsDialog::new(&self.session.model, self.favorites_path.as_ref()));
            }
            let tip = msg!("Favorites: the materials and families you keep for every project; add one to this project with a click");
            if big_button(ui, Icon::Favorite, "Favorites", self.favorites_dialog.is_some(), tip).clicked() {
                self.open_favorites();
            }
            let tip =
                msg!("Plugins: the WASM extensions in your plugin folder, what became of each, their log, and switching them on and off");
            if big_button(ui, Icon::Code, "Plugins", self.plugins_dialog, tip).clicked() {
                self.plugins_dialog = true;
            }
            // The project's information, its parameters and Purge Unused, stacked, as Revit's Settings panel has them.
            stacked(ui, |ui| {
                let tip =
                    msg!("Project Information: the project's name, number, client, address, status and issue date, and its parameters");
                if stacked_button(ui, Icon::ProjectInfo, "Project Information", self.project_info_dialog.is_some(), tip).clicked() {
                    self.open_project_info();
                }
                let tip = msg!(
                    "Project Parameters: project and shared parameters in one place, their categories, dictionaries, import and export"
                );
                if stacked_button(ui, Icon::Parameters, "Project Parameters", self.parameter_manager.is_some(), tip).clicked() {
                    self.parameter_manager = Some(parameters::ParameterManager::new(&self.session.model));
                }
                let tip = msg!(
                    "Purge Unused (PU): take out the types, families and the rest nothing in the project uses; each category keeps a type"
                );
                if stacked_button(ui, Icon::Delete, "Purge Unused", self.purge_dialog.is_some(), tip).clicked() {
                    self.open_purge();
                }
            });
            // What annotation draws with: pens, line styles and patterns, fill patterns; one button that lists them.
            let open = self.line_weights_dialog.is_some()
                || self.line_styles_dialog.is_some()
                || self.fill_patterns_dialog.is_some()
                || self.asset_manager.is_some()
                || self.halftone_dialog.is_some();
            let tip =
                msg!("Annotation Settings: line weights, line styles, line patterns and fill patterns, halftone, and the Asset Manager");
            let r = big_button(ui, Icon::AnnotationSettings, "Annotation Settings", open, tip);
            ribbon::choices(ui, &r, false, |ui| {
                // As wide as its longest name, not the window.
                ui.set_width(200.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                let tip = msg!("Line Weights: what each pen draws on paper, the model's at each scale and the annotation's at any");
                if list_row(ui, Icon::LineWeights, "Line Weights", false, tip).clicked() {
                    self.line_weights_dialog = Some(lineweights::LineWeightsDialog::new(&self.session.model));
                }
                let tip = msg!("Line Styles: the pen, colour and line pattern detail lines draw in");
                if list_row(ui, Icon::ThinLines, "Line Styles", false, tip).clicked() {
                    self.line_styles_dialog = Some(linestyles::LineStylesDialog::new(&self.session.model));
                }
                let tip = msg!("Line Patterns: the dashes, dots, spaces and shapes lines are drawn with");
                if list_row(ui, Icon::LinePatterns, "Line Patterns", false, tip).clicked() {
                    self.line_styles_dialog = Some(linestyles::LineStylesDialog::patterns(&self.session.model));
                }
                let tip = msg!("Fill Patterns: the patterns filled regions and materials fill with, simple or made from lines drawn");
                if list_row(ui, Icon::FillPatterns, "Fill Patterns", false, tip).clicked() {
                    self.fill_patterns_dialog = Some(fillpatterns::FillPatternsDialog::new(&self.session.model));
                }
                let tip = msg!(
                    "Halftone/Underlay: how far toward the paper halftone draws, and so a plan's underlay between its bottom and its view depth"
                );
                if list_row(ui, Icon::Halftone, "Halftone/Underlay", false, tip).clicked() {
                    self.open_halftone();
                }
                let tip = msg!(
                    "Asset Manager: the project's materials, fill types and patterns, line patterns and styles and pictures, where each is used, and their import and export as a .bima file"
                );
                if list_row(ui, Icon::Materials, "Asset Manager", false, tip).clicked() {
                    self.open_asset_manager();
                }
            });
            let now_std = self.session.model.standard();
            let tip = tf("Technical Standards: configure drawing standards (NBR, ISO, ANSI, EU); now {}", &[t(now_std.short_name())]);
            if big_button(ui, Icon::Settings, "Technical Standards", self.standards_dialog.is_some(), &tip).clicked() {
                self.standards_dialog = Some(standards::StandardsDialog::new(&self.session.model));
            }
            let tip = tf(
                "Building Codes: the rules stairs and railings are held to (NBR, IBC, DIN, JIS), which the project may change; now {}",
                &[t(&self.session.model.building_code().name)],
            );
            if big_button(ui, Icon::Stair, "Building Codes", self.codes_dialog.is_some(), &tip).clicked() {
                self.codes_dialog = Some(codes::CodesDialog::new(&self.session.model));
            }
            let tip = msg!(
                "Electrical Settings: the voltages, distribution systems and wire types circuits and panels refer to; sections in mm²"
            );
            // The settings are the first sections of the Building Codes' Electrical tab.
            let open = self.codes_dialog.as_ref().is_some_and(codes::CodesDialog::on_electrical_settings);
            if big_button(ui, Icon::Wire, "Electrical Settings", open, tip).clicked() {
                self.codes_dialog = Some(codes::CodesDialog::electrical_settings(&self.session.model));
            }
            // Object styles, snaps and units, stacked.
            stacked(ui, |ui| {
                let tip = msg!("Object Styles: the pen each category draws in, seen and cut, in every view");
                if stacked_button(ui, Icon::ObjectStyles, "Object Styles", self.object_styles_dialog.is_some(), tip).clicked() {
                    self.object_styles_dialog = Some(objectstyles::ObjectStylesDialog::new(&self.session.model));
                }
                let tip = msg!(
                    "Snaps: what a picked point sticks to (ends, middles, crossings, centres, perpendiculars), and the angles it steps by; SE, SM, SI, SC, SP and SN take one alone for the next point, SO none"
                );
                if stacked_button(ui, Icon::Snaps, "Snaps", self.show_snaps, tip).clicked() {
                    self.show_snaps = true;
                }
                let tip = msg!(
                    "Project Units (UN): the units, rounding and places each kind of value is shown in: lengths, areas, volumes, angles, slopes, mass density, time and speed"
                );
                if stacked_button(ui, Icon::Units, msg!("Project Units"), self.project_units.is_some(), tip).clicked() {
                    self.open_project_units();
                }
            });
            let tip = msg!("Keyboard Shortcuts (KS): customize, edit, and load shortcut keys");
            if big_button(ui, Icon::Keyboard, "Shortcuts", self.show_shortcuts, tip).clicked() {
                self.open_shortcuts();
            }
            // Where a room's area is measured, as Revit's Room Area Computation.
            let now = self.session.model.room_area;
            let tip = tf("Room Area Computation: where room areas are measured; now {}", &[&t(now.label()).to_lowercase()]);
            let r = big_button(ui, Icon::Settings, "Room Area Computation", false, &tip);
            ribbon::choices(ui, &r, false, |ui| {
                for a in RoomArea::ALL {
                    if ui.selectable_label(a == now, t(a.label())).clicked() {
                        self.run("room_area", json!({"at": a.name()}));
                    }
                }
            });
            // What the drawings say, and how new things are named.
            let now = self.session.model.language;
            let tip = tf("Project Language: what the drawings say and how new things are named; now {}", &[now.label()]);
            let r = big_button(ui, Icon::Text, "Project Language", false, &tip);
            ribbon::choices(ui, &r, false, |ui| {
                for l in Language::ALL {
                    if ui.selectable_label(l == now, l.label()).clicked() {
                        self.run("language", json!({"code": l.code()}));
                    }
                }
            });
            // New and seldom wanted: the first of Settings' tools handed over when the window is narrow.
            let tip = msg!(
                "Classification Manager (CI): a classification system's tables and parameters, codes picked by hand for the selection, or proposed by the AI assistant"
            );
            if big_button(ui, Icon::Classify, "Classification Manager", self.classification.is_some(), tip).clicked() {
                self.open_classification();
            }
        });
        // Revit's Project Location: where the project stands (a model is linked from Insert > Link).
        panel(ui, msg!("Project Location"), |ui| {
            let tip = msg!(
                "Location (LO): where the project stands in the world: its locations, the Project Base Point and the Survey Point, the map system, managing them, and conversions"
            );
            if big_button(ui, Icon::Coordinates, "Location", self.coordinates_dialog.is_some(), tip).clicked() {
                self.open_location();
            }
        });
        panel(ui, msg!("Inquiry"), |ui| {
            let tip = msg!("Select by ID: select elements by their IDs, GUIDs or IFC GlobalIds, as many as you paste, and show them");
            if big_button(ui, Icon::SelectById, "Select by ID", self.select_by_id.is_some(), tip).clicked() {
                self.open_select_by_id();
            }
            let tip = self.selection_ids_tip();
            let some = !self.selection.is_empty();
            if ui
                .add_enabled_ui(some, |ui| big_button(ui, Icon::IdsOfSelection, "IDs of Selection", self.ids_of_selection.is_some(), &tip))
                .inner
                .clicked()
            {
                self.open_ids_of_selection();
            }
            let tip = msg!("Check for clashes or open viewpoints from a BCF file");
            let open = self.coordination.as_ref().is_some_and(|d| d.visible);
            if big_button(ui, Icon::Check, "Coordination", open, tip).clicked() {
                self.coordination.get_or_insert_with(coordination::Coordination::default).visible = true;
            }
        });
        panel(ui, "Phasing", |ui| {
            let tip = msg!("Phasing (PH): the project's phases in order, the phase filters that show them, and how a filter draws each");
            if big_button(ui, Icon::Phasing, "Phasing", self.phasing_dialog.is_some(), tip).clicked() {
                self.phasing_dialog = Some(phasing::PhasingDialog::default());
            }
        });
        panel(ui, "Design Options", |ui| {
            let tip = msg!("Design Options (DO): sets of options for a part of the design, and the one new elements are made in");
            if big_button(ui, Icon::Options, "Design Options", self.options_dialog.is_some(), tip).clicked() {
                self.options_dialog = Some(phasing::OptionsDialog::default());
            }
        });
        panel(ui, msg!("Macros"), |ui| {
            let tip =
                msg!("Run Script: commands, one a line as agents and the command line write them, tried first and run as one undo step");
            if big_button(ui, Icon::Code, "Run Script", self.run_script.is_some(), tip).clicked() {
                self.open_run_script();
            }
        });
    }

    /// Whether the selection is images and PDFs placed in plans, and nothing else.
    pub(crate) fn images_selected(&self) -> bool {
        let m = &self.session.model;
        !self.selection.is_empty() && self.selection.iter().all(|id| matches!(m.elements.get(*id), Some(Element::Image(_))))
    }

    pub(super) fn modify_tab(&mut self, ui: &mut Ui) {
        self.select_panel(ui);
        if self.sketch.is_some() {
            self.sketch_draw(ui);
            self.ramp_sketch_panel(ui);
            self.walls_outline_panel(ui);
            self.sketch_modify_panel(ui);
            self.mode_panel(ui);
            return;
        }
        self.sketch_starters(ui);
        if self.rehost_selected() {
            panel(ui, msg!("Host"), |ui| {
                let tip = msg!(
                    "Pick New Host: move this opening to another straight wall on the same level and base, keeping its sill and interior/exterior orientation. In plans only; no grouped or curtain hosts."
                );
                if ui
                    .add_enabled_ui(self.rehost_available(), |ui| {
                        big_button(ui, Icon::Wall, "Pick New Host", self.tool == Tool::PickNewHost, tip)
                    })
                    .inner
                    .clicked()
                {
                    self.start_rehost();
                }
            });
        }
        panel(ui, "Properties", |ui| {
            let shown = self.docking.shown(dock::Palette::Properties);
            if big_button(ui, Icon::Properties, "Properties", shown, "Properties (PP): show or hide the palette").clicked() {
                self.toggle_properties();
            }
            let typed = self.type_subject().is_some();
            if ui
                .add_enabled_ui(typed, |ui| big_button(ui, Icon::TypeProperties, "Type Properties", false, "Edit the type"))
                .inner
                .clicked()
            {
                self.edit_type();
            }
        });
        self.clipboard_panel(ui);
        // Create Group, and with a group or a member selected, Revit's Group panel.
        self.group_panels(ui);
        // A railing selected: Edit Hosts, and while it's on, Add, Remove and Finish.
        self.railing_panel(ui);
        // A dimension selected: its references are picked again from the Modify tab, as from its right-click menu.
        let dimension = matches!(self.selection.as_slice(), [id]
            if matches!(self.session.model.elements.get(*id), Some(Element::Dimension(d)) if !d.alignment));
        if dimension {
            panel(ui, msg!("Dimension"), |ui| {
                let active = self.dimension_refs_edit.is_some();
                let tip = msg!(
                    "Edit Dimension References: click a picked reference to take it out, another element to add it; click away places the line. Enter confirms, Esc cancels"
                );
                if big_button(ui, Icon::Dimension, "Edit Dimension References", active, tip).clicked() {
                    if active {
                        self.commit_dimension_refs();
                    } else {
                        self.start_dimension_refs_edit();
                    }
                }
            });
        }
        // Hide in View, and Override Graphics: what the selection does in the view on screen.
        // Kept whole while the ribbon makes room: what it offers depends on the selection (Unhide only for what's hidden).
        if !self.selection.is_empty() && self.graphic_view().is_some() {
            ribbon::kept(ui, "View", |ui| {
                let tip = msg!("Hide Element (EH): leave the selected elements out of this view");
                if big_button(ui, Icon::Visibility, "Hide Element", false, tip).clicked() {
                    self.hide_selection(false);
                }
                let tip = msg!("Hide Category (VH): leave every category the selection is of out of this view");
                if big_button(ui, Icon::Visibility, "Hide Category", false, tip).clicked() {
                    self.hide_selection(true);
                }
                let tip = msg!("Override Graphics by Element (EO): draw the selected elements their own way in this view");
                if big_button(ui, Icon::Visibility, "Override Graphics", false, tip).clicked() {
                    self.override_selection();
                }
                // What can be picked while hidden is what Reveal Hidden Elements draws: its selection can be brought back.
                let (elements, categories) = self.hidden_selection();
                if !elements.is_empty() {
                    let tip = msg!("Unhide Element (EU): bring back the selected elements this view hides");
                    if big_button(ui, Icon::Visibility, "Unhide Element", false, tip).clicked() {
                        self.unhide_selection(false);
                    }
                }
                if !categories.is_empty() {
                    let tip = msg!("Unhide Category (VU): bring back every category the selection is of that this view hides");
                    if big_button(ui, Icon::Visibility, "Unhide Category", false, tip).clicked() {
                        self.unhide_selection(true);
                    }
                }
            });
        }
        // Revit's Modify panel: small buttons in rows. Those taking the selection need one.
        let some = !self.selection.is_empty();
        // Images and PDFs alone: what they take, moving, copying, mirroring and deleting, and nothing that trims or paints.
        let images = some && self.images_selected();
        // The button lit while its tool is on (the two Mirrors told apart by how they take the axis).
        let on = |t: &Tool, other: &Tool| match (t, other) {
            (Tool::Mirror { draw: a, .. }, Tool::Mirror { draw: b, .. }) => a == b,
            _ => std::mem::discriminant(t) == std::mem::discriminant(other),
        };
        let rows: [Buttons; 2] = [
            &[
                (
                    Icon::Align,
                    "Align",
                    msg!("Align (AL): pick a reference line, then what to line up with it"),
                    Some(Tool::Align(None)),
                    true,
                ),
                (
                    Icon::Offset,
                    "Offset",
                    msg!("Offset (OF): pick a wall or a line; a copy goes to the cursor's side"),
                    Some(Tool::Offset),
                    true,
                ),
                (
                    Icon::MirrorPick,
                    "Mirror Pick Axis",
                    msg!("Mirror, Pick Axis (MM): pick a wall or grid to mirror across"),
                    Some(Tool::Mirror { draw: false, start: None }),
                    some,
                ),
                (
                    Icon::MirrorDraw,
                    "Mirror Draw Axis",
                    msg!("Mirror, Draw Axis (DM): click the axis's two ends"),
                    Some(Tool::Mirror { draw: true, start: None }),
                    some,
                ),
                (
                    Icon::Split,
                    msg!("Split Element"),
                    msg!("Split Element (SL): click a wall or a line where to split it"),
                    Some(Tool::Split),
                    true,
                ),
                (
                    Icon::Linework,
                    msg!("Linework"),
                    msg!("Linework (LW): click an edge to draw it in another line style, or hide it, in this view only"),
                    Some(Tool::Linework),
                    true,
                ),
                (
                    Icon::TrimSingle,
                    msg!("Trim/Extend Single Element"),
                    msg!("Trim/Extend Single Element: pick the line to trim or extend to, then the line to change, on the part to keep"),
                    Some(Tool::TrimTo { boundary: None, many: false }),
                    true,
                ),
            ],
            &[
                (Icon::Move, "Move", msg!("Move (MV): click a base point, then where it goes"), Some(Tool::Move(None)), some),
                (Icon::Copy, "Copy", msg!("Copy (CO): click a base point, then where the copy goes"), Some(Tool::Copy(None)), some),
                (
                    Icon::Rotate,
                    "Rotate",
                    msg!("Rotate (RO): click the angle's start, then its end"),
                    Some(Tool::Rotate { centre: P2(0.0, 0.0), start: None, place: false }),
                    some,
                ),
                (
                    Icon::Scale,
                    "Scale",
                    msg!("Scale (RE): annotation, CAD drawings, images and PDFs, by a percentage or by a length between two points"),
                    Some(Tool::Scale(scale::Step::Choose)),
                    some,
                ),
                (
                    Icon::Trim,
                    "Trim/Extend to Corner",
                    msg!("Trim/Extend to Corner (TR): pick two walls or two lines, on the parts to keep"),
                    Some(Tool::Trim(None)),
                    true,
                ),
                (
                    Icon::TrimMultiple,
                    msg!("Trim/Extend Multiple Elements"),
                    msg!(
                        "Trim/Extend Multiple Elements: pick the line to trim or extend to, then each line to change, on the part to keep"
                    ),
                    Some(Tool::TrimTo { boundary: None, many: true }),
                    true,
                ),
                (Icon::Delete, "Delete", msg!("Delete (DE) the selection"), None, some),
            ],
        ];
        // The Wall tool's and the Detail Line tool's Draw panels: lines, rectangles, polygons, circles, arcs and the rest.
        match self.tool {
            Tool::Wall(_) => self.draw_panel(ui, draw::Target::Wall),
            Tool::DetailLine(_) => self.draw_panel(ui, draw::Target::Detail),
            _ => {}
        }
        // Detail lines selected, or sketch lines picked: Join into Polyline and Explode Polyline.
        let picked = self.sketch.as_ref().map(|sk| sk.picked.len());
        if (self.lines_selected() && self.tool == Tool::Modify) || (picked.is_some() && self.tool == Tool::Modify) {
            panel(ui, msg!("Modify Lines"), |ui| {
                let two = picked.unwrap_or(self.selection.len()) >= 2;
                let tip = msg!("Join into Polyline (PJ): the lines selected, meeting end to end, become one polyline");
                if ui.add_enabled_ui(two, |ui| big_button(ui, Icon::JoinPolyline, "Join into Polyline", false, tip)).inner.clicked() {
                    self.join_polyline();
                }
                let tip = msg!("Explode Polyline (EX): a polyline taken apart into a line or an arc for each segment");
                if big_button(ui, Icon::ExplodePolyline, "Explode Polyline", false, tip).clicked() {
                    self.explode_polyline();
                }
                self.vertex_buttons(ui);
            });
        }
        // The Stair tool: how its line is drawn, and whether the next stretch of it is steps or a landing.
        if matches!(self.tool, Tool::Stair(_)) {
            panel(ui, msg!("Draw"), |ui| {
                let shapes = [
                    (StairShape::Straight, Icon::Line, "Straight", msg!("Straight: the next stretch of the stair runs in a straight line")),
                    (
                        StairShape::Arc,
                        Icon::TangentArc,
                        "Arc",
                        msg!("Arc: the next stretch curves, carrying on smoothly from the one before it"),
                    ),
                    (
                        StairShape::Spiral,
                        Icon::Circle,
                        "Spiral",
                        msg!("Spiral: click the centre first, then where the stair starts. It winds round the centre."),
                    ),
                    (
                        StairShape::Risers,
                        Icon::Stair,
                        "By Risers",
                        msg!("By Risers: draw each riser yourself with two clicks, left end first. Press Enter when you are done."),
                    ),
                ];
                for (shape, icon, label, tip) in shapes {
                    if big_button(ui, icon, label, self.stair_shape == shape, tip).clicked() && self.stair_shape != shape {
                        // A line goes on from straight to arc; a spiral or a stair by risers starts again.
                        let line = |s: StairShape| matches!(s, StairShape::Straight | StairShape::Arc);
                        if !(line(shape) && line(self.stair_shape)) {
                            self.tool = Tool::Stair(Vec::new());
                            self.stair_kinds.clear();
                        }
                        self.stair_shape = shape;
                    }
                }
            });
            if matches!(self.stair_shape, StairShape::Straight | StairShape::Arc) {
                panel(ui, msg!("Segment"), |ui| {
                    let tip = msg!("Steps: the next stretch you draw is a flight of steps");
                    if big_button(ui, Icon::Stair, "Steps", !self.stair_landing, tip).clicked() {
                        self.stair_landing = false;
                    }
                    let tip = msg!("Landing: the next stretch you draw is a landing, as long as you draw it");
                    if big_button(ui, Icon::Landing, "Landing", self.stair_landing, tip).clicked() {
                        self.stair_landing = true;
                    }
                    let tip = msg!(
                        "Lock Tread Depth: keep every tread the same depth. Turn it off to let each flight stretch or squeeze its treads, within the rules, so it ends exactly where you click."
                    );
                    if big_button(ui, Icon::TreadLock, "Lock Tread Depth", self.stair_lock_going, tip).clicked() {
                        self.stair_lock_going = !self.stair_lock_going;
                    }
                    let tip = msg!(
                        "Draw from Top: start where the stair arrives upstairs and draw it down. Useful when the top landing has to sit in an exact spot."
                    );
                    if big_button(ui, Icon::StairFromTop, "Draw from Top", self.stair_from_top, tip).clicked() {
                        self.stair_from_top = !self.stair_from_top;
                    }
                });
            }
        }
        // The Ramp tool: how its line is drawn, or a sketch; and whether the next stretch is a flight or a landing.
        if matches!(self.tool, Tool::Ramp(_)) {
            panel(ui, msg!("Draw"), |ui| {
                let shapes = [
                    (RampShape::Straight, Icon::Line, "Straight", msg!("Straight: the next stretch of the ramp runs in a straight line")),
                    (
                        RampShape::Arc,
                        Icon::TangentArc,
                        "Arc",
                        msg!("Arc: the next stretch curves, carrying on smoothly from the one before it"),
                    ),
                    (
                        RampShape::Circular,
                        Icon::Circle,
                        "Circular",
                        msg!("Circular: click the centre first, then the middle of the ramp's foot. It winds round the centre to its top."),
                    ),
                ];
                for (shape, icon, label, tip) in shapes {
                    if big_button(ui, icon, label, self.ramp_shape == shape, tip).clicked() && self.ramp_shape != shape {
                        let line = |s: RampShape| matches!(s, RampShape::Straight | RampShape::Arc);
                        if !(line(shape) && line(self.ramp_shape)) {
                            self.tool = Tool::Ramp(Vec::new());
                            self.ramp_kinds.clear();
                        }
                        self.ramp_shape = shape;
                    }
                }
                let tip = msg!(
                    "Sketch: draw the ramp's two sides as Boundary lines, then its start line, its end line and two lines round each landing as Run lines"
                );
                if big_button(ui, Icon::Line, "Sketch", false, tip).clicked()
                    && let Some(level) = self.plan_level()
                {
                    self.ramp_kinds.clear();
                    self.start_sketch(crate::sketch::Of::Ramp(level), Vec::new());
                }
            });
            if self.ramp_shape != RampShape::Circular {
                panel(ui, msg!("Segment"), |ui| {
                    let tip = msg!("Flight: the next stretch you draw slopes, at the Options Bar's slope");
                    if big_button(ui, Icon::Ramp, "Flight", !self.ramp_landing, tip).clicked() {
                        self.ramp_landing = false;
                    }
                    let tip = msg!("Landing: the next stretch you draw is a flat landing, as long as you draw it");
                    if big_button(ui, Icon::Landing, "Landing", self.ramp_landing, tip).clicked() {
                        self.ramp_landing = true;
                    }
                });
            }
        }
        // Ramps selected: Flip, and a sketched one's Edit Sketch.
        let ramps: Vec<Id> =
            (self.selection.iter().copied()).filter(|id| matches!(self.session.model.elements.get(*id), Some(Element::Ramp(_)))).collect();
        if !ramps.is_empty() && self.tool == Tool::Modify {
            panel(ui, msg!("Modify Ramp"), |ui| {
                let tip = msg!("Flip (Space): make the ramp climb the other way, so its top becomes its foot");
                if big_button(ui, Icon::Flip, "Flip", false, tip).clicked() {
                    self.flip();
                }
                if let [id] = ramps.as_slice()
                    && let Some(Element::Ramp(r)) = self.session.model.elements.get(*id)
                    && !r.sketch.is_empty()
                {
                    let lines = r.sketch.clone();
                    let tip = msg!("Edit Sketch: change the ramp's sides, its start and end lines and its landings' lines");
                    if big_button(ui, Icon::Line, "Edit Sketch", false, tip).clicked() {
                        let id = *id;
                        self.start_sketch(crate::sketch::Of::RampEdit(id), lines);
                    }
                }
            });
        }
        // Stairs selected: which way they climb, and what their building code says of them.
        let stairs = self.selected_stairs();
        if !stairs.is_empty() && self.tool == Tool::Modify {
            panel(ui, msg!("Modify Stair"), |ui| {
                let tip = msg!("Flip (Space): make the stair climb the other way, so its top becomes its foot");
                if big_button(ui, Icon::Flip, "Flip", false, tip).clicked() {
                    self.flip();
                }
                let tip = msg!("Convert to Sketch: turn every riser into a line you can drag by its ends, to match an odd shape");
                if let [id] = stairs.as_slice()
                    && matches!(self.session.model.elements.get(*id), Some(Element::Stair(st)) if st.sketch.is_empty())
                    && big_button(ui, Icon::StairSketch, "Convert to Sketch", false, tip).clicked()
                {
                    self.run("stair_sketch", json!({"id": id}));
                }
                let tip = msg!("Convert Back: make this sketched stair the stair it was before it was converted");
                if let [id] = stairs.as_slice()
                    && matches!(self.session.model.elements.get(*id), Some(Element::Stair(st)) if st.unsketched.is_some())
                    && big_button(ui, Icon::Stair, "Convert Back", false, tip).clicked()
                {
                    self.run("stair_sketch", json!({"id": id, "back": true}));
                }
                // Connect Levels: the stair climbs on to a level picked, standing again on each level on the way.
                if let [id] = stairs.as_slice()
                    && let Some(Element::Stair(st)) = self.session.model.elements.get(*id)
                {
                    let m = &self.session.model;
                    let base = m.elevation(st.level);
                    let above: Vec<(String, bimcraft_core::model::Guid)> = (m.levels().into_iter())
                        .filter(|(_, l)| l.elevation > base + 1e-6)
                        .filter_map(|(lid, l)| Some((l.name.clone(), m.elements.guid(lid)?)))
                        .collect();
                    let (multi, top) = (st.multistorey, st.top_level);
                    let tip = msg!("Connect Levels: carry the stair on up to a level you pick, repeating it on every level on the way");
                    let r = big_button(ui, Icon::StairLevels, "Connect Levels", multi, tip);
                    let mut pick: Option<Value> = None;
                    egui::Popup::menu(&r).show(|ui| {
                        ui.set_min_width(160.0);
                        for (name, guid) in &above {
                            if ui.selectable_label(multi && top == Some(*guid), name).clicked() {
                                pick = Some(json!({"ids": [id], "top_level": name, "multistorey": true}));
                            }
                        }
                        if multi {
                            ui.separator();
                            if ui.button(t("Disconnect Levels")).clicked() {
                                let next = above.first().map(|(n, _)| n.clone());
                                pick = Some(json!({"ids": [id], "multistorey": false, "top_level": next}));
                            }
                        }
                    });
                    if let Some(p) = pick {
                        self.run("modify", p);
                    }
                    let tip = msg!("Separate Storeys: make each storey its own stair, so you can change one without the others");
                    if multi && big_button(ui, Icon::StairLevels, "Separate Storeys", false, tip).clicked() {
                        self.run("stair_storeys", json!({"id": id}));
                    }
                }
                let tip = msg!("Code Check: see which building code rules this stair breaks, and what to change");
                if let [id] = stairs.as_slice()
                    && big_button(ui, Icon::StairCheck, "Code Check", self.code_findings.is_some(), tip).clicked()
                {
                    self.code_check(*id);
                }
            });
        }
        self.curtain_grid_panel(ui);
        // Walls selected: Revit's Modify Wall panel.
        let walls = self.selected_walls();
        let attachable = self.selected_attachable();
        if !attachable.is_empty() && matches!(self.tool, Tool::Modify | Tool::Attach) {
            let title = if walls.is_empty() { msg!("Modify Column") } else { msg!("Modify Wall") };
            // With one wall's Mode panel beside it, it makes room first, keeping Flip: a narrow ribbon lists Attach and Detach
            // before it takes the Modify panel's tools, as the Mode panel would otherwise make it.
            let mode = matches!(walls.as_slice(), [id] if profile::profile_editable(&self.session.model, *id));
            let body = |ui: &mut Ui| {
                if !walls.is_empty() {
                    let tip = msg!("Flip (Space): the walls' exterior sides go to the other side of their location lines");
                    if big_button(ui, Icon::Flip, "Flip", false, tip).clicked() {
                        self.flip();
                    }
                }
                let tip = msg!("Attach Top/Base: pick a roof or a floor for the tops, or bases, of the walls and columns to follow");
                if big_button(ui, Icon::Attach, "Attach Top/Base", self.tool == Tool::Attach, tip).clicked() {
                    self.set_tool(Tool::Attach);
                }
                let tip = msg!("Detach Top/Base: the tops and bases of the walls and columns their own again");
                if big_button(ui, Icon::Detach, "Detach Top/Base", false, tip).clicked() {
                    self.run("modify", json!({"ids": attachable, "attach_top": null, "attach_base": null}));
                }
            };
            if mode { ribbon::yielding(ui, title, body) } else { panel(ui, title, body) }
        }
        // One straight, upright wall: Revit's Mode panel of Modify | Walls, its shape in elevation sketched again.
        if let [id] = self.selected_walls().as_slice()
            && self.tool == Tool::Modify
            && profile::profile_editable(&self.session.model, *id)
        {
            let id = *id;
            panel(ui, msg!("Mode"), |ui| {
                let tip =
                    msg!("Edit Profile: sketch the wall's outline, and any holes, on its face in an elevation, a section or the 3D view");
                let on = self.go_to_view.is_some() || matches!(self.sketch.as_ref().map(|sk| sk.of), Some(sketch::Of::Profile(_)));
                if big_button(ui, Icon::EditProfile, msg!("Edit Profile"), on, tip).clicked() {
                    self.edit_profile(id);
                }
                let shaped = self.session.model.wall(id).is_some_and(|w| !w.profile.is_empty());
                let tip = msg!("Reset Profile: the wall's rectangle back, from its base to its top");
                if shaped && big_button(ui, Icon::ResetProfile, msg!("Reset Profile"), false, tip).clicked() {
                    self.run("modify", json!({"id": id, "profile": []}));
                }
            });
        }
        // Work plane-based components selected: Revit's Work Plane panel, Edit Work Plane (T12).
        let hosted = self.work_plane_components();
        if !hosted.is_empty() && self.tool == Tool::Modify {
            panel(ui, msg!("Work Plane"), |ui| {
                let tip = msg!(
                    "Edit Work Plane: the components onto a level, a reference plane or a face picked (the Work Plane dialog), keeping their Offset from Host"
                );
                if big_button(ui, Icon::WorkPlane, msg!("Edit Work Plane"), self.work_plane.is_some(), tip).clicked() {
                    self.open_component_work_plane(hosted.clone());
                }
            });
        }
        // A roof selected: which of its edges stand upright; a flat one's shape too.
        let shaping = matches!(self.tool, Tool::ModifySubElements | Tool::AddPoint | Tool::AddSplitLine(_));
        if let Some(roof) = self.selected_roof()
            && (matches!(self.tool, Tool::Modify | Tool::GableEdge) || shaping)
        {
            panel(ui, msg!("Shape Editing"), |ui| {
                let tip = msg!("Gable Edge: click an edge of a roof's footprint to stand it upright, a gable end; click again to slope it");
                if big_button(ui, Icon::GableEdge, "Gable Edge", self.tool == Tool::GableEdge, tip).clicked() {
                    self.set_tool(Tool::GableEdge);
                }
                if self.selected_shapeable().is_some() {
                    self.shape_tools(ui, roof);
                }
            });
        }
        // A floor selected: its slope arrow, or its shape's points and split lines.
        if let Some(floor) = self.selected_floor()
            && matches!(self.tool, Tool::Modify | Tool::SlopeArrow(_) | Tool::ModifySubElements | Tool::AddPoint | Tool::AddSplitLine(_))
        {
            panel(ui, "Shape Editing", |ui| {
                let tip = msg!("Slope Arrow: click its tail, then its head; the floor rises toward the head at the Options Bar's slope");
                if big_button(ui, Icon::SlopeArrow, "Slope Arrow", matches!(self.tool, Tool::SlopeArrow(_)), tip).clicked() {
                    self.set_tool(Tool::SlopeArrow(None));
                }
                self.shape_tools(ui, floor);
            });
        }
        panel(ui, "Modify", |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for row in rows {
                    ui.horizontal(|ui| {
                        let taken = |tool: &Option<Tool>| {
                            !images || matches!(tool, None | Some(Tool::Move(_) | Tool::Copy(_) | Tool::Scale(_) | Tool::Mirror { .. }))
                        };
                        for (icon, label, tip, tool, enabled) in row.iter().filter(|b| taken(&b.3)) {
                            let active = tool.as_ref().is_some_and(|t| on(t, &self.tool) && *t != Tool::Modify);
                            if ui.add_enabled_ui(*enabled, |ui| small_button(ui, *icon, label, active, tip)).inner.clicked() {
                                match tool {
                                    Some(t) => self.set_tool(t.clone()),
                                    None => self.delete(),
                                }
                            }
                        }
                    });
                }
            });
        });
        if images {
            self.mode_panel(ui);
            return;
        }
        panel(ui, "Phasing", |ui| {
            let tip = msg!("Demolish (DW): click an element to take it down in the view's phase; click it again to take it back");
            let on = self.graphic_view().is_some();
            if ui.add_enabled_ui(on, |ui| big_button(ui, Icon::Demolish, "Demolish", self.tool == Tool::Demolish, tip)).inner.clicked() {
                self.set_tool(Tool::Demolish);
            }
            let tip = msg!("Renovation Palette: the status new elements are drawn in, the selection's, and what the view shows");
            let shown = self.docking.shown(dock::Palette::Renovation);
            if big_button(ui, Icon::Phasing, "Renovation Palette", shown, tip).clicked() {
                self.show_palette(dock::Palette::Renovation, !shown);
            }
        });
        panel(ui, msg!("Geometry"), |ui| {
            let tip = msg!("Paint (PT): lay a material, and its texture, over the face you click in the 3D view");
            if big_button(ui, Icon::Paint, "Paint", self.tool == Tool::Paint, tip).clicked() {
                self.set_tool(Tool::Paint);
            }
            let tip = msg!("Remove Paint: take the paint off the face you click in the 3D view");
            if big_button(ui, Icon::Unpaint, "Remove Paint", self.tool == Tool::Unpaint, tip).clicked() {
                self.set_tool(Tool::Unpaint);
            }
        });
        self.mode_panel(ui);
    }

    /// The Options Bar: the contextual tab's name, then the tool's options.
    /// The Options Bar, while there's something on it (a contextual tab's name, a tool's options): a card floating over the
    /// view's top left, so the view never moves when it comes and goes, and taking the clicks that land on it.
    pub(super) fn options_bar(&mut self, ctx: &Context) {
        if self.family_doc() {
            if !self.family_has_options() {
                self.options_rect = Rect::NOTHING;
                return;
            }
            let g = f32::from(style::gap());
            let view = self.view_rect;
            let top = view.top().max(self.tabs_foot - g + 4.0);
            let frame = style::card([false; 4]).inner_margin(Margin::symmetric(10, 3));
            let shown = Area::new(UiId::new("family-options-bar"))
                .order(Order::Middle)
                .fixed_pos(pos2(view.left() + g, top + g))
                .show(ctx, |ui| frame.show(ui, |ui| self.family_options(ui)).inner);
            self.options_rect = if shown.inner { shown.response.rect } else { Rect::NOTHING };
            return;
        }
        // Nothing to set: Modify, and a paste being placed.
        if self.context().is_none() && matches!(self.tool, Tool::Modify | Tool::Paste | Tool::PickLevel) && self.note_edit.is_none() {
            self.options_rect = Rect::NOTHING;
            return;
        }
        let g = f32::from(style::gap());
        let view = self.view_rect;
        let frame = style::card([false; 4]).inner_margin(Margin::symmetric(10, 3));
        // Below the tabs where they float over the view.
        let top = view.top().max(self.tabs_foot - g + 4.0);
        let shown = Area::new(UiId::new("options-bar")).order(Order::Middle).fixed_pos(pos2(view.left() + g, top + g)).show(ctx, |ui| {
            // Kept short of the view's zoom buttons on the right, as far as its fields wrap (a drop-down doesn't).
            ui.set_max_width((view.width() - 2.0 * g - 60.0).max(200.0));
            frame.show(ui, |ui| self.options(ui));
        });
        self.options_rect = shown.response.rect;
    }

    /// Where a view's navigation bar starts: at its top right, or under the Options Bar when that reaches over it.
    pub(crate) fn nav_corner(&self, view: Rect) -> Pos2 {
        let at = view.right_top() + vec2(-46.0, 14.0);
        let o = self.options_rect;
        if view.contains(o.left_top()) && o.right() > at.x - 6.0 && o.bottom() + 6.0 > at.y {
            return pos2(at.x, o.bottom() + 6.0);
        }
        at
    }

    pub(super) fn options(&mut self, ui: &mut Ui) {
        // Wrapped: in a narrow view (the window's least) the bar takes a second line rather than run over the zoom buttons.
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(24.0);
            if let Some(name) = self.context() {
                // Painted: the tab already names it for screen readers.
                let font = FontId::proportional(13.0);
                let size = ui.painter().layout_no_wrap(name.clone(), font.clone(), pal().text).size();
                let (r, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, name, font, pal().text);
                ui.separator();
            }
            if self.note_edit.is_some() {
                self.note_options(ui);
                return;
            }
            if self.sketch.is_some() {
                let pending = self.outline_pending;
                self.sketch_options(ui);
                // Walls' Outline's own Options Bar stands alone until its DRAW.
                if !pending {
                    match self.tool {
                        Tool::SketchLine(_) => self.shape_options(ui),
                        Tool::Offset => self.offset_options(ui),
                        _ => {}
                    }
                }
                return;
            }
            match self.tool {
                Tool::Wall(_) => self.wall_options(ui),
                Tool::Linework => self.linework_options(ui),
                Tool::DetailGroup => self.group_options(ui),
                Tool::ModelGroup => self.model_group_options(ui),
                Tool::RepeatingDetail(_) => {
                    self.group_options(ui);
                    let l = ui.label(t("Spacing:"));
                    ui.add(egui::TextEdit::singleline(&mut self.repeat_spacing).desired_width(70.0)).labelled_by(l.id);
                }
                Tool::Paint => {
                    let label = ui.label(t("Material:"));
                    let names: Vec<String> = self.session.model.materials.keys().cloned().collect();
                    let now = self.painting().unwrap_or_default();
                    if let Some(n) = properties::combo(ui, (0, "paint-material"), label.id, &now, &names) {
                        self.paint_material = n;
                    }
                }
                Tool::Column => {
                    if let Some(level) = self.plan_level() {
                        height_options(ui, &self.session.model, level, &mut self.column_top, &mut self.column_height, "column-top");
                    }
                }
                Tool::Run(category, _) => self.run_options(ui, category),
                Tool::Member(_) => self.member_options(ui),
                Tool::Stand(category) => self.stand_options(ui, category),
                Tool::Shaft(_) => {
                    if let Some(level) = self.plan_level() {
                        height_options(ui, &self.session.model, level, &mut self.shaft_top, &mut self.shaft_height, "shaft-top");
                    }
                }
                Tool::Mass(_) => {
                    if let Some(level) = self.plan_level() {
                        height_options(ui, &self.session.model, level, &mut self.mass_top, &mut self.mass_height, "mass-top");
                    }
                }
                Tool::Ceiling => {
                    let l = ui.label(t("Height Offset:"));
                    let hint = self.session.model.units.name();
                    ui.add(TextEdit::singleline(&mut self.ceiling_height).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                }
                Tool::Camera(_) => {
                    let hint = self.session.model.units.name();
                    let l = ui.label(t("Eye Height:"));
                    ui.add(TextEdit::singleline(&mut self.camera_eye_height).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                    let l = ui.label(t("Target Height:"));
                    ui.add(TextEdit::singleline(&mut self.camera_target_height).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                    let l = ui.label(t("Lens:"));
                    ui.add(TextEdit::singleline(&mut self.camera_lens).desired_width(48.0).hint_text("mm")).labelled_by(l.id);
                }
                Tool::SlopeArrow(_) => {
                    let l = ui.label(t("Slope:"));
                    ui.add(TextEdit::singleline(&mut self.floor_slope).desired_width(48.0).hint_text("°")).labelled_by(l.id);
                }
                // Add Point along the surface as it is, an offset over it; or Absolute, an elevation above the level.
                Tool::AddPoint => {
                    ui.radio_value(&mut self.shape_along, true, t("Along Surface"));
                    ui.radio_value(&mut self.shape_along, false, t("Absolute"));
                    let hint = self.session.model.units.name();
                    if self.shape_along {
                        let l = ui.label(t("Offset from Surface:"));
                        ui.add(TextEdit::singleline(&mut self.shape_offset).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                    } else {
                        let l = ui.label(t("Elevation:"));
                        ui.add(TextEdit::singleline(&mut self.shape_z).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                        self.elevation_base(ui);
                    }
                }
                Tool::ModifySubElements => {
                    let l = ui.label(t("Elevation:"));
                    let hint = self.session.model.units.name();
                    let field = ui.add(TextEdit::singleline(&mut self.shape_z).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                    // Under Modify Sub Elements, Enter sets the selection to it.
                    if self.tool == Tool::ModifySubElements && field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        self.shape_apply();
                    }
                    self.elevation_base(ui);
                }
                Tool::Stair(_) => {
                    use bimcraft_core::model::StairLine;
                    if let Some(level) = self.plan_level() {
                        height_options(ui, &self.session.model, level, &mut self.stair_top, &mut self.stair_height, "stair-top");
                        // Up past the level above, it can stand on each level on the way.
                        let m = &self.session.model;
                        let top = self.stair_top.unwrap_or(None).map(|t| m.elevation(t));
                        let above = m.level_above(level).map(|g| m.elevation(g));
                        if let (Some(top), Some(above)) = (top, above)
                            && top > above + 1.0
                        {
                            ui.checkbox(&mut self.stair_multistorey, t("Multistorey")).on_hover_text(t(
                                "Repeat the stair on every level on the way up, each storey with as many risers as its height needs",
                            ));
                        }
                    }
                    let lines = [(StairLine::Left, "Run: Left"), (StairLine::Centre, "Run: Center"), (StairLine::Right, "Run: Right")];
                    let l = ui.label(t("Location Line:"));
                    let now = lines.iter().find(|(k, _)| *k == self.stair_line).map_or("", |(_, s)| s);
                    ComboBox::from_id_salt("stair-location-line")
                        .selected_text(t(now))
                        .show_ui(ui, |ui| {
                            for (k, s) in lines {
                                ui.selectable_value(&mut self.stair_line, k, t(s));
                            }
                        })
                        .response
                        .labelled_by(l.id)
                        .on_hover_text(t("The line of the stair your clicks follow. It stays put when you change the width."));
                    let l = ui.label(t("Offset:"));
                    let hint = self.session.model.units.name();
                    ui.add(TextEdit::singleline(&mut self.stair_offset).desired_width(56.0).hint_text(hint)).labelled_by(l.id);
                    let l = ui.label(t("Width:"));
                    let hint = self.session.model.units.name();
                    ui.add(TextEdit::singleline(&mut self.stair_width).desired_width(64.0).hint_text(hint))
                        .labelled_by(l.id)
                        .on_hover_text(t("How wide the stair is. Change it between clicks to give the next flight or landing its own width."));
                    // The riser and the tread: as typed, to match a drawing exactly; empty, as the rules say.
                    let m = &self.session.model;
                    let kind = self.types.get("stair").cloned().or_else(|| m.default_type("stair").map(String::from)).unwrap_or_default();
                    let rules = bimcraft_core::codes::limits_of(m, &kind).rules;
                    let l = ui.label(t("Riser:"));
                    ui.add(TextEdit::singleline(&mut self.stair_riser).desired_width(56.0).hint_text(m.length(rules.riser)))
                        .labelled_by(l.id)
                        .on_hover_text(t("The most a riser may be: the stair takes as many risers as it needs to stay under it. Leave it empty to follow the rules."));
                    let l = ui.label(t("Tread:"));
                    ui.add(TextEdit::singleline(&mut self.stair_tread).desired_width(56.0).hint_text(m.length(rules.going)))
                        .labelled_by(l.id)
                        .on_hover_text(t("How deep each tread is. Leave it empty to follow the rules."));
                    let l = ui.label(t("Winders:"));
                    let tip = t("How many winder treads turn a corner where two flights meet without a landing. 0 puts a landing there.");
                    ui.add(egui::DragValue::new(&mut self.stair_winders).range(0..=30)).labelled_by(l.id).on_hover_text(tip);
                    if self.stair_winders > 0 && !self.session.model.stair_rules().winders {
                        let code = t(&self.session.model.building_code().name).to_string();
                        ui.label(RichText::new(tf("Against {}", &[&code])).color(codes::OUTSIDE)).on_hover_text(t(
                            "This building code does not allow winders. The stair is still built, and marked outside the rules.",
                        ));
                    }
                    if self.stair_shape == StairShape::Spiral {
                        ui.checkbox(&mut self.stair_clockwise, t("Clockwise"));
                    }
                    ui.checkbox(&mut self.railings, t("Railings"));
                }
                Tool::Ramp(_) => {
                    if let Some(level) = self.plan_level() {
                        height_options(ui, &self.session.model, level, &mut self.ramp_top, &mut self.ramp_height, "ramp-top");
                    }
                    let hint = self.session.model.units.name();
                    let l = ui.label(t("Width:"));
                    ui.add(TextEdit::singleline(&mut self.ramp_width).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                    let l = ui.label(t("Slope:"));
                    ui.add(TextEdit::singleline(&mut self.ramp_slope).desired_width(56.0)).labelled_by(l.id).on_hover_text(t(
                        "The slope of the flight being drawn: change it between clicks for each flight its own",
                    ));
                    let was = self.slope_unit;
                    egui::ComboBox::from_id_salt("ramp-slope-unit").selected_text(t(self.slope_unit.label())).show_ui(ui, |ui| {
                        for u in SlopeUnit::ALL {
                            ui.selectable_value(&mut self.slope_unit, u, t(u.label()));
                        }
                    });
                    // The slope typed, written again in the unit picked.
                    if self.slope_unit != was
                        && let Some(p) = was.read(&self.ramp_slope)
                    {
                        self.ramp_slope = self.slope_unit.show(p);
                    }
                    if self.ramp_shape != RampShape::Circular {
                        let l = ui.label(t("Location Line:"));
                        use bimcraft_core::model::StairLine;
                        let lines = [(StairLine::Left, "Run: Left"), (StairLine::Centre, "Run: Center"), (StairLine::Right, "Run: Right")];
                        let now = lines.iter().find(|(x, _)| *x == self.ramp_line).map_or("", |(_, n)| n);
                        egui::ComboBox::from_id_salt("ramp-line")
                            .selected_text(t(now))
                            .show_ui(ui, |ui| {
                                for (x, n) in lines {
                                    ui.selectable_value(&mut self.ramp_line, x, t(n));
                                }
                            })
                            .response
                            .labelled_by(l.id);
                    }
                    if self.ramp_shape == RampShape::Circular {
                        ui.checkbox(&mut self.ramp_clockwise, t("Clockwise"));
                    }
                    ui.checkbox(&mut self.railings, t("Railings"));
                }
                Tool::Roof => {
                    let l = ui.label(t("Slope:"));
                    ui.add(TextEdit::singleline(&mut self.roof_slope).desired_width(48.0).hint_text("°")).labelled_by(l.id);
                    let l = ui.label(t("Overhang:"));
                    let hint = self.session.model.units.name();
                    ui.add(TextEdit::singleline(&mut self.roof_overhang).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                    ui.checkbox(&mut self.roof_gable, t("Gable"));
                }
                Tool::ExtrusionRoof(_) => {
                    let l = ui.label(t("Slope:"));
                    ui.add(TextEdit::singleline(&mut self.roof_slope).desired_width(48.0).hint_text("°")).labelled_by(l.id);
                    ui.checkbox(&mut self.roof_shed, t("Shed"));
                }
                Tool::Dormer => {
                    let hint = self.session.model.units.name();
                    let l = ui.label(t("Width:"));
                    ui.add(TextEdit::singleline(&mut self.dormer_width).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                    let l = ui.label(t("Height:"));
                    ui.add(TextEdit::singleline(&mut self.dormer_height).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
                    let l = ui.label(t("Slope:"));
                    ui.add(TextEdit::singleline(&mut self.roof_slope).desired_width(48.0).hint_text("°")).labelled_by(l.id);
                    ui.checkbox(&mut self.dormer_window, t("Window"));
                }
                Tool::Level => self.level_options(ui),
                Tool::Move(_) => {
                    ui.checkbox(&mut self.constrain, t("Constrain"));
                }
                Tool::Copy(_) => {
                    ui.checkbox(&mut self.constrain, t("Constrain"));
                    ui.checkbox(&mut self.multiple, t("Multiple"));
                }
                Tool::Rotate { .. } => self.rotate_options(ui),
                Tool::RotateNorth { .. } => self.rotate_north_options(ui),
                Tool::SpecifyPoint => {
                    if ui.button(t("Back to Coordinates")).clicked() {
                        self.stop_specify_pick();
                    }
                }
                Tool::ExportRegion(_) => {
                    if ui.button(t("Back to Export")).clicked() {
                        self.set_tool(Tool::Modify);
                    }
                }
                Tool::Mirror { .. } => {
                    ui.checkbox(&mut self.mirror_copy, t("Copy"));
                }
                Tool::Tag => {
                    ui.checkbox(&mut self.tag_leader, t("Leader"));
                    let l = ui.label(t("Label:"));
                    ui.add(TextEdit::singleline(&mut self.tag_label).desired_width(160.0).hint_text(t("a field, such as Type or Height")))
                        .labelled_by(l.id);
                }
                Tool::DetailView(_) => {
                    let l = ui.label(t("Scale 1:"));
                    ui.add(egui::TextEdit::singleline(&mut self.drawing.detail_scale).desired_width(48.0)).labelled_by(l.id);
                    let l = ui.label(t("Name:"));
                    ui.add(egui::TextEdit::singleline(&mut self.drawing.detail_name).desired_width(180.0)).labelled_by(l.id);
                    let l = ui.label(t("Number:"));
                    ui.add(egui::TextEdit::singleline(&mut self.drawing.detail_number).desired_width(70.0)).labelled_by(l.id);
                }
                Tool::DetailLine(_) => self.line_style_options(ui),
                // Between endpoints: as the cursor lies, aligned, horizontal or vertical (Space steps them).
                Tool::Dimension(mode, _) => {
                    ui.label(t("Place:"));
                    for (m, label) in [
                        (DimMode::Auto, msg!("Auto")),
                        (DimMode::Aligned, msg!("Aligned")),
                        (DimMode::Horizontal, msg!("Horizontal")),
                        (DimMode::Vertical, msg!("Vertical")),
                    ] {
                        if ui.selectable_label(mode == m, t(label)).clicked()
                            && let Tool::Dimension(now, _) = &mut self.tool
                        {
                            *now = m;
                        }
                    }
                }
                Tool::Text => {
                    let l = ui.label(t("Text:"));
                    ui.add(TextEdit::singleline(&mut self.note_text).desired_width(240.0).hint_text(t("what the note says")))
                        .labelled_by(l.id);
                    if ui.checkbox(&mut self.note_leader, t("Leader")).changed() {
                        self.note_arrow = None;
                    }
                    if self.note_leader {
                        notes::leader_type(ui, &mut self.note_leader_kind);
                    }
                }
                Tool::Attach => {
                    ui.label(t("Attach Wall:"));
                    if ui.selectable_label(!self.attach_base, t("Top")).clicked() {
                        self.attach_base = false;
                    }
                    if ui.selectable_label(self.attach_base, t("Base")).clicked() {
                        self.attach_base = true;
                    }
                }
                Tool::Offset => self.offset_options(ui),
                Tool::Component => self.component_options(ui),
                _ => {}
            }
        });
    }

    /// The reference planes of the project a work plane-based family may be placed on, by name (unnamed ones by id).
    pub(super) fn placement_planes(&self) -> Vec<(bimcraft_core::ids::Guid, String)> {
        let m = &self.session.model;
        m.rare("refplane")
            .into_iter()
            .filter_map(|id| match m.elements.get(id) {
                Some(bimcraft_core::model::Element::RefPlane(p)) => {
                    let name = if p.name.is_empty() { id.to_string() } else { p.name.clone() };
                    Some((m.guid(id), format!("{} : {name}", t("Reference Plane"))))
                }
                _ => None,
            })
            .collect()
    }

    /// Whether the family the Component tool places is work plane-based.
    pub(super) fn placing_on_work_plane(&self) -> bool {
        self.placing().is_some_and(|(f, _)| self.session.model.families.get(&f).is_some_and(|f| f.work_plane_based))
    }

    /// The Component tool's Options Bar, for a work plane-based family: Place on Work Plane, its Placement Plane (the view's
    /// level or a reference plane of the project) and Rotate after placement.
    pub(super) fn component_options(&mut self, ui: &mut Ui) {
        if !self.placing_on_work_plane() {
            ui.checkbox(&mut self.rotate_after, t("Rotate after placement"));
            return;
        }
        if ui.selectable_label(!self.place_on_face, t("Place on Work Plane")).clicked() {
            self.place_on_face = false;
        }
        if ui.selectable_label(self.place_on_face, t("Place on Face")).clicked() {
            self.place_on_face = true;
        }
        if self.place_on_face {
            ui.checkbox(&mut self.rotate_after, t("Rotate after placement"));
            return;
        }
        let level = self.plan_level().and_then(|l| self.session.model.level(l).map(|l| l.name.clone())).unwrap_or_default();
        let on_level = format!("{} : {level}", t("Level"));
        let planes = self.placement_planes();
        let now = self.placement_plane.and_then(|g| planes.iter().find(|(p, _)| *p == g)).map_or(on_level.clone(), |(_, n)| n.clone());
        let names: Vec<String> = std::iter::once(on_level).chain(planes.iter().map(|(_, n)| n.clone())).collect();
        let l = ui.label(t("Placement Plane:"));
        if let Some(n) = properties::combo(ui, (0, "placement-plane"), l.id, &now, &names) {
            self.placement_plane = planes.iter().find(|(_, name)| *name == n).map(|(g, _)| *g);
        }
        ui.checkbox(&mut self.rotate_after, t("Rotate after placement"));
    }

    /// A component placed with `params` (and its Placement Plane, for a work plane-based family placed in plan at height
    /// `z`): with Rotate after placement, it is selected and Rotate starts about its point.
    pub(crate) fn place_component(&mut self, mut params: Value, z: f64) {
        if self.placing_on_work_plane() && self.place_on_face {
            // On the face under the point: a ceiling plan's ceiling, a plan's floor or roof.
            let at = params["at"].as_array().and_then(|a| Some(P2(a.first()?.as_f64()?, a.get(1)?.as_f64()?)));
            let ceiling = matches!(self.sheet, Sheet::Ceiling(_));
            let found = self.plan_level().zip(at).and_then(|(l, q)| self.session.model.face_in_plan(l, q, ceiling));
            let Some((id, face)) = found else {
                let text =
                    if ceiling { t("There's no ceiling here to place it on.") } else { t("There's no floor or roof here to place it on.") };
                self.status = Status { text: text.into(), error: true };
                return;
            };
            params["host"] = json!({"face": {"element": id, "face": face.name()}});
            if let Some(o) = params.as_object_mut() {
                o.remove("offset");
                o.remove("level");
            }
            self.place_made(params);
            return;
        }
        if self.placing_on_work_plane()
            && let Some(g) = self.placement_plane.filter(|g| self.placement_planes().iter().any(|(p, _)| p == g))
        {
            // On the plane: a plan point taken straight onto it; an upright plane's, along its normal from the view's height.
            let upright = matches!(self.session.model.elements.get(g), Some(bimcraft_core::model::Element::RefPlane(p)) if p.upright());
            if upright && let Some([x, y]) = params["at"].as_array().map(|a| [a[0].clone(), a[1].clone()]) {
                params["at"] = json!([x, y, z]);
            }
            params["host"] = json!({"plane": g});
            if let Some(o) = params.as_object_mut() {
                o.remove("offset");
            }
        }
        self.place_made(params);
    }

    /// Place on Face in the 3D view: the component on face `face` of element `id`, at point `at` there.
    pub(crate) fn place_component_on_face(&mut self, id: Id, face: bimcraft_core::model::FaceRole, at: [f64; 3]) {
        let Some((family, ty)) = self.placing() else { return };
        let params = json!({"family": family, "type": ty, "at": at.map(|v| (v * 1e3).round() / 1e3 + 0.0),
                            "angle": self.component_angle, "host": {"face": {"element": id, "face": face.name()}}});
        self.place_made(params);
    }

    /// `component` run with `params`; with Rotate after placement, what it made is selected and Rotate starts about it.
    pub(super) fn place_made(&mut self, params: Value) {
        let at = params["at"].as_array().and_then(|a| Some(P2(a.first()?.as_f64()?, a.get(1)?.as_f64()?)));
        let Some(made) = self.run("component", params) else { return };
        if self.rotate_after
            && let (Some(id), Some(at)) = (made["id"].as_u64(), at)
        {
            self.selection = vec![id];
            self.set_tool(Tool::Rotate { centre: at, start: None, place: false });
            if let Tool::Rotate { centre, .. } = &mut self.tool {
                *centre = at;
            }
        }
    }

    /// Offset's Options Bar: the distance, and Copy.
    pub(super) fn offset_options(&mut self, ui: &mut Ui) {
        let l = ui.label(t("Offset:"));
        let hint = self.session.model.units.name();
        ui.add(TextEdit::singleline(&mut self.offset).desired_width(70.0).hint_text(hint)).labelled_by(l.id);
        ui.checkbox(&mut self.offset_copy, t("Copy"));
    }

    pub(super) fn wall_options(&mut self, ui: &mut Ui) {
        let Some(level) = self.plan_level() else { return };
        height_options(ui, &self.session.model, level, &mut self.wall_top, &mut self.wall_height, "wall-top");
        let l = ui.label(t("Location Line:"));
        let now = self.wall_location;
        let c = ComboBox::from_id_salt("wall-location").selected_text(t(now.label())).width(150.0).show_ui(ui, |ui| {
            for loc in Location::ALL {
                if ui.selectable_label(loc == now, t(loc.label())).clicked() {
                    self.wall_location = loc;
                }
            }
        });
        c.response.labelled_by(l.id);
        if self.shape().chains() {
            ui.checkbox(&mut self.chain, t("Chain"));
        }
        self.shape_options(ui);
    }

    /// Rotate's Options Bar: an angle to type (Enter turns by it), Place Centre, and Copy.
    pub(super) fn rotate_options(&mut self, ui: &mut Ui) {
        let l = ui.label(t("Angle:"));
        let r = ui.add(TextEdit::singleline(&mut self.angle).desired_width(60.0).hint_text("°")).labelled_by(l.id);
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            match (self.angle.trim().parse::<f64>(), &self.tool) {
                (Ok(a), &Tool::Rotate { centre, .. }) if a.is_finite() => self.turn(centre, a),
                _ => self.status = Status { text: tf("rotate: `{}` is not an angle in degrees", &[&self.angle]), error: true },
            }
        }
        if ui.button(t("Place Centre")).clicked()
            && let Tool::Rotate { place, .. } = &mut self.tool
        {
            *place = true;
        }
        // A viewport is never copied: on a sheet the box has nothing to do.
        let on_sheet = matches!(self.sheet, Sheet::Paper(_));
        ui.add_enabled_ui(!on_sheet, |ui| {
            ui.checkbox(&mut self.rotate_copy, t("Copy"));
        });
    }

    /// Rotate Project North's Options Bar: an angle to type (Enter turns by it), Align with True North (by the active
    /// location's angle), and Place Centre.
    pub(super) fn rotate_north_options(&mut self, ui: &mut Ui) {
        let l = ui.label(t("Angle:"));
        let r = ui.add(TextEdit::singleline(&mut self.angle).desired_width(60.0).hint_text("°")).labelled_by(l.id);
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            match (self.angle.trim().parse::<f64>(), &self.tool) {
                (Ok(a), &Tool::RotateNorth { centre, .. }) if a.is_finite() => self.rotate_project_north(Some(a), Some(centre)),
                _ => self.status = Status { text: tf("rotate: `{}` is not an angle in degrees", &[&self.angle]), error: true },
            }
        }
        let angle = self.session.model.site().rotation;
        let align = tf("Align with True North ({}°)", &[&format!("{angle:.3}")]);
        if ui.add_enabled(angle.abs() > 1e-9, egui::Button::new(align)).clicked()
            && let &Tool::RotateNorth { centre, .. } = &self.tool
        {
            self.rotate_project_north(None, Some(centre));
        }
        if ui.button(t("Place Centre")).clicked()
            && let Tool::RotateNorth { place, .. } = &mut self.tool
        {
            *place = true;
        }
    }

    pub(super) fn level_options(&mut self, ui: &mut Ui) {
        let l = ui.label(t("Elevation"));
        ui.add(TextEdit::singleline(&mut self.new_level.0).desired_width(80.0)).labelled_by(l.id);
        let l = ui.label(t("Name"));
        ui.add(TextEdit::singleline(&mut self.new_level.1).hint_text(t("the next free name")).desired_width(140.0)).labelled_by(l.id);
        if ui.button(t("Create")).clicked() {
            match self.session.model.units.parse(&self.new_level.0) {
                Some(elevation) => {
                    let mut p = json!({"elevation": elevation});
                    if !self.new_level.1.trim().is_empty() {
                        p["name"] = json!(self.new_level.1.trim());
                    }
                    if self.run("level", p).is_some() {
                        self.tool = Tool::Modify;
                    }
                }
                None => self.status = Status { text: tf("level: `{}` is not an elevation", &[&self.new_level.0]), error: true },
            }
        }
    }

    // ---------- the bottom: status bar, warnings ----------

    /// What the tool wants next, in the status bar as Revit puts it.
    pub(super) fn prompt(&self) -> &'static str {
        if self.roof_edge_edit.is_some() {
            return msg!("Edit roof pitches: click an eave; Ctrl/Command-click toggles edges. Apply pitches commits; Escape cancels.");
        }
        if let Some(hint) = self.family_prompt() {
            return hint;
        }
        if let Some(hint) = self.sketch_prompt() {
            return hint;
        }
        if let Some(hint) = self.railing_hosts_prompt() {
            return hint;
        }
        match self.group_pick() {
            Some(groups::GroupPick::Add) if self.tool == Tool::Modify => {
                return msg!("Add to Group: click a greyed element, or drag a box, to add it to the group. Esc or Add again stops.");
            }
            Some(groups::GroupPick::Remove) if self.tool == Tool::Modify => {
                return msg!("Remove from Group: click a member, or drag a box, to take it out of the group. Esc or Remove again stops.");
            }
            _ if self.editing_group().is_some() && self.tool == Tool::Modify => {
                return msg!(
                    "Edit Group: only the group's members can be picked and changed; the rest is greyed. Finish Edit Group keeps it."
                );
            }
            _ => {}
        }
        if self.picking_pattern_lines() {
            return msg!("Select fill pattern lines then press Enter");
        }
        match self.tool {
            Tool::PatternCorner(None) => return msg!("Click on Bottom Left Corner"),
            Tool::PatternCorner(Some(_)) => return msg!("Click on Top Right Corner"),
            _ => {}
        }
        match (self.sheet, &self.tool) {
            (Sheet::View3D, Tool::Modify) => {
                return msg!(
                    "Click to select, drag a box to select several. Shift and the middle button orbit, the middle button pans, the wheel zooms. Alt (Option on a Mac) and the left button stand in for the middle one."
                );
            }
            (Sheet::Paper(_), Tool::Modify) => {
                return msg!("Click a view on the sheet to select it, drag it to move it, double-click it to open it.");
            }
            (Sheet::Section(_), Tool::Modify) => {
                return msg!("Click to select what the view cuts or sees; the middle button pans, the wheel zooms.");
            }
            (Sheet::Section(_), Tool::Level) => {
                return msg!("Click where the new level goes, or type its elevation in the Options Bar, then Create.");
            }
            (Sheet::Paper(_), Tool::Level) => {
                return msg!("Type the new level's elevation in the Options Bar, then Create.");
            }
            (Sheet::Section(_) | Sheet::Paper(_), Tool::Text) => {
                return msg!("Type the note in the Options Bar, then click where it goes.");
            }
            (Sheet::Section(_) | Sheet::Paper(_), Tool::Component) if self.placing_annotation().is_some() => {
                return msg!("Click where the annotation symbol goes.");
            }
            (Sheet::Section(_), Tool::Spot) => return msg!("Click a point to mark its height."),
            (Sheet::Section(_), Tool::Dimension(..)) => {
                return msg!("Pick levels, perpendicular grids or detail lines in this view, then click to place the dimension.");
            }
            (Sheet::Section(_), Tool::Move(_)) => {
                return msg!(
                    "Pick a base and destination in this view. Move supports its annotations, straight-wall openings and unhosted components."
                );
            }
            (Sheet::Section(_), Tool::DetailLine(_) | Tool::Trim(_) | Tool::TrimTo { .. }) => {}
            // Demolish picks in these views as it does in a plan; Paint in the 3D view alone.
            (Sheet::View3D | Sheet::Section(_), Tool::Demolish) | (Sheet::View3D, Tool::Paint | Tool::Unpaint) => {}
            // Shape Editing works on the floor's top in the 3D view too.
            (Sheet::View3D, Tool::ModifySubElements) => {
                return msg!(
                    "Click a point, a corner or an edge to select it (Shift adds), then type its height or drag its arrows; Delete removes it."
                );
            }
            (Sheet::View3D, Tool::Measure(_)) => {
                return msg!(
                    "Click points along what to measure: each length and the total read beside them. Click the first point again to close it and read its area; Enter ends the chain, Esc clears it."
                );
            }
            (Sheet::View3D, Tool::AddPoint | Tool::AddSplitLine(_) | Tool::Attach | Tool::Trim(_) | Tool::TrimTo { .. }) => {}
            (Sheet::View3D, Tool::Paste) => return msg!("Click on the work plane where the pasted elements go. Esc cancels."),
            (Sheet::View3D, Tool::Door | Tool::Window) => {
                return msg!("Point at a wall: the opening shows where a click puts it. Space flips it; Esc stops.");
            }
            (Sheet::View3D, Tool::Move(None) | Tool::Copy(None)) => {
                return msg!("Click the base point on the model. Turned to a side with the triad, points go up and down as well as along.");
            }
            (Sheet::View3D, Tool::Move(Some(_)) | Tool::Copy(Some(_))) => {
                return msg!("Click where the base point goes: the selection shows where it would stand.");
            }
            (Sheet::View3D, Tool::Rotate { start: None, .. }) => {
                return msg!("Click the start of the angle on the model, about the centre shown.");
            }
            (Sheet::View3D, Tool::Rotate { .. }) => return msg!("Click the end of the angle: the selection shows how it would turn."),
            (Sheet::View3D, Tool::Mirror { draw: false, .. }) => return msg!("Click a wall, a line or a grid to mirror about."),
            (Sheet::View3D, Tool::Mirror { start: None, .. }) => return msg!("Click the mirror axis's first point on the model."),
            (Sheet::View3D, Tool::Mirror { .. }) => return msg!("Click its second point: the selection shows how it would mirror."),
            (Sheet::View3D, Tool::Level) => {
                return msg!(
                    "Click where the new level goes: at the height of what is under the cursor, or, turned to a side with the triad, anywhere."
                );
            }
            // A paste follows the cursor in these views as in a plan; a section's level lines are picked.
            (Sheet::Section(_) | Sheet::Paper(_), Tool::Paste) | (Sheet::Section(_), Tool::PickLevel) => {}
            (Sheet::View3D | Sheet::Section(_) | Sheet::Paper(_), _) => {
                return msg!("This tool works in plan views: open one from the Project Browser.");
            }
            _ => {}
        }
        if matches!(self.target(), Some(draw::Target::Detail | draw::Target::Wall))
            && let Some(prompt) = self.shape_prompt()
        {
            return prompt;
        }
        if self.dimension_refs_edit.is_some() {
            return msg!(
                "Click a face, an axis or a corner to add it, the same one again to take it out; Tab steps over the references of the element under the cursor. Enter or the button confirms, Esc cancels."
            );
        }
        match &self.tool {
            Tool::Table => msg!("Click a sheet to place a TextTable, then edit its Markdown table."),
            Tool::Legend => msg!("Click a sheet to place a legend of a category's types."),
            Tool::NoteBlock => msg!("Click a sheet to place a numbered note block."),
            Tool::Modify if self.selection_flips() => {
                msg!("Space flips the hand or facing; the flip controls on the plan do the same.")
            }
            Tool::Modify if self.selection_has_no_swing() => msg!("This door has no swing to flip."),
            Tool::Modify => msg!("Click to select, Tab for what's underneath, Ctrl adds, Shift takes away; drag to box or to move."),
            Tool::Wall(chain) if chain.is_empty() => msg!("Click to enter the wall's start point; Q pins a guide there."),
            Tool::Wall(_) => msg!(
                "Click the next point; Enter or Esc ends the chain, Shift keeps it square. Tab steps length and angle, or the wall's lines; Backspace or Ctrl+Z takes back the last point and wall; Q pins a guide."
            ),
            Tool::Attach if self.attach_base => msg!("Pick a roof or a floor: the bases of what's selected stand on it."),
            Tool::Attach => msg!("Pick a roof or a floor: the tops of what's selected follow its underside."),
            Tool::PickNewHost => msg!("Pick another straight wall on the same level and base. Click to place; Esc cancels."),
            Tool::Door if !self.picked_door_swings() => msg!("This door has no swing to flip. Click a wall to place it."),
            Tool::Door => {
                msg!("Click a wall to place the door. Space flips the hinge; the pointer's side of the wall sets the swing.")
            }
            Tool::Window => {
                msg!("Click a wall to place the window. Space flips its face; the pointer's side sets which face is out.")
            }
            Tool::Room => msg!("Click inside walls to place a room; the outline shows the room you'd get."),
            Tool::RoomSeparator(None) => msg!("Click the separation line's start."),
            Tool::RoomSeparator(Some(_)) => msg!("Click the line's next point; each click places a line. Esc ends the chain."),
            Tool::Level => "Type the new level's elevation in the Options Bar, then Create.",
            Tool::Grid(None) => msg!("Click to enter the grid's start point."),
            Tool::Grid(Some(_)) => msg!("Click to enter the grid's end point."),
            Tool::ReferencePlane(None) => msg!("Click to enter the reference plane's start point."),
            Tool::ReferencePlane(Some(_)) => msg!("Click to enter the reference plane's end point."),
            Tool::CurtainGrid { way: bimcraft_core::curtain::GridWay::Vertical, .. } => {
                msg!("Click on the curtain wall to place a vertical grid. Esc ends.")
            }
            Tool::CurtainGrid { .. } => {
                msg!("Click on the curtain wall in a section, an elevation or the 3D view to place a horizontal grid. Esc ends.")
            }
            Tool::CurtainSegment { .. } => {
                msg!("Click a stretch of a grid line in a section, an elevation or the 3D view to take it off or put it back. Esc ends.")
            }
            Tool::Move(None) | Tool::Copy(None) => msg!("Click a base point to measure from."),
            Tool::Paste => msg!("Click where the pasted elements go. Esc cancels."),
            Tool::PickLevel => msg!("Click a level line in this section or elevation: the pasted elements go onto it. Esc cancels."),
            Tool::Move(Some(_)) => msg!("Click where the base point goes, or type a distance and press Enter. Esc cancels."),
            Tool::Copy(Some(_)) => msg!("Click where the copy's base point goes, or type a distance and press Enter. Esc cancels."),
            Tool::Rotate { place: true, .. } => msg!("Click the centre of rotation."),
            Tool::Rotate { start: None, .. } => msg!("Click the start of the angle, or type an angle and press Enter."),
            Tool::Rotate { start: Some(_), .. } => msg!("Click the end of the angle. Esc cancels."),
            Tool::RotateNorth { place: true, .. } => msg!("Click the centre the model turns about."),
            Tool::Acquire => msg!("Click a linked model or a CAD drawing: this project takes its shared coordinates. Esc cancels."),
            Tool::SpotCoordinate(None) => msg!("Click the point the spot coordinate reads; it snaps."),
            Tool::SpotCoordinate(Some(_)) => msg!("Click where its leader ends. Esc cancels."),
            Tool::NorthArrow => msg!("Click where the north arrow goes. Esc cancels."),
            Tool::ExportRegion(None) => msg!("Click a corner of the region to export. Esc goes back to Export."),
            Tool::ExportRegion(Some(_)) => msg!("Click the region's opposite corner. Esc goes back to Export."),
            Tool::SpecifyPoint => {
                msg!(
                    "Click the point the shared coordinates typed are at: it snaps, and a wall's corner is its bottom, a slab's its top. Esc goes back."
                )
            }
            Tool::RotateNorth { start: None, .. } => {
                msg!("Rotate Project North: click the start of the angle, or type an angle and press Enter. It turns the whole model.")
            }
            Tool::RotateNorth { start: Some(_), .. } => {
                msg!("Click the end of the angle: the model turns, and true north with it, so nothing moves in the world. Esc cancels.")
            }
            Tool::Scale(scale::Step::Choose) => msg!("Scale: choose by a percentage or by a length between two points, then OK."),
            Tool::Scale(scale::Step::Base(_)) => msg!("Click the point that stays: the selection grows or shrinks about it. Esc cancels."),
            Tool::Scale(scale::Step::First) => msg!("Click the first point, the one that stays. Esc cancels."),
            Tool::Scale(scale::Step::Second(_)) => msg!("Click the second point: then type the length between them. Esc cancels."),
            Tool::Scale(scale::Step::Length(..)) => msg!("Type the new length between the two points and press Enter. Esc cancels."),
            Tool::Mirror { draw: false, .. } => msg!("Pick a wall or grid to mirror across."),
            Tool::Mirror { draw: true, start: None } => msg!("Click the start of the mirror axis."),
            Tool::Mirror { draw: true, start: Some(_) } => msg!("Click the end of the mirror axis."),
            Tool::Align(None) => msg!("Pick a reference edge or centre line; the line under the cursor is highlighted."),
            Tool::Align(Some(_)) => msg!("Pick the element's highlighted edge to move and turn onto the reference."),
            Tool::Trim(None) => msg!("Pick the first wall or line, on the part to keep."),
            Tool::Trim(Some(_)) => msg!("Pick the second wall or line, on the part to keep."),
            Tool::TrimTo { boundary: None, .. } => msg!("Pick the line to trim or extend to: a line, a wall or a grid."),
            Tool::TrimTo { many: false, .. } => msg!("Click the line to trim or extend to it, on the part to keep."),
            Tool::TrimTo { many: true, .. } => {
                msg!("Click each line to trim or extend to it, on the part to keep; Esc picks another boundary.")
            }
            Tool::Vertex { delete: false } => msg!("Click a polyline or a spline where a vertex goes."),
            Tool::Vertex { delete: true } => msg!("Click a polyline's corner or a spline's point to take it out."),
            Tool::Split => msg!("Click a wall or a line where to split it."),
            Tool::Offset => msg!("Point to a wall or a line: the offset goes to the cursor's side. Click to place it."),
            Tool::Demolish => msg!("Click an element to take it down in the view's phase; click it again to take it back."),
            Tool::Linework => msg!("Click an edge to draw it in the line style in the Options Bar; <By Category> puts it back."),
            Tool::DetailGroup | Tool::ModelGroup => msg!("Click where the group's origin goes."),
            Tool::RepeatingDetail(None) => msg!("Click where the repeating detail starts."),
            Tool::RepeatingDetail(Some(_)) => msg!("Click where it ends: the group repeats along the line every spacing."),
            Tool::Paint => msg!("Click a face to paint it with the material in the Options Bar; the 3D view orbits as ever."),
            Tool::Unpaint => msg!("Click a painted face to take its paint off."),
            Tool::Dimension(_, refs) if refs.is_empty() => {
                msg!("Pick a wall face, centre line or end, a door, a window, a grid, or an endpoint to measure from.")
            }
            Tool::Dimension(_, refs) if refs.len() == 1 => msg!("Pick the next reference or endpoint."),
            Tool::Dimension(..) => msg!(
                "Pick more references, or click away from them where the dimension line goes; Tab steps over the faces, axes and \
                 corners of the element under the cursor. A picked reference clicked again is taken out, Backspace takes out the \
                 last, Esc starts over. Space steps Auto, Aligned, Horizontal, Vertical."
            ),
            Tool::Measure(None) => msg!("Click the ruler's start: points snap as they do drawing."),
            Tool::Measure(Some(_)) => msg!("Click its end: its length and angle read beside it. Esc cancels."),
            Tool::Tag => msg!("Click an element to tag it with its type, a door's or window's with its mark, or with the field in Label."),
            Tool::Angular(refs) if refs.len() < 2 => msg!("Pick a wall, a grid or another line; then one that meets it."),
            Tool::Angular(_) => msg!("Click where the arc goes: the angle on that side. Esc cancels."),
            Tool::Round(DimKind::ArcLength, picked) if picked.is_empty() => msg!("Pick a curved wall or an arc."),
            Tool::Round(_, picked) if picked.is_empty() => msg!("Pick a round column, a curved wall, a circle or an arc."),
            Tool::Round(DimKind::ArcLength, picked) if picked.len() == 2 => msg!("Pick the second point on the arc. Esc cancels."),
            Tool::Round(DimKind::ArcLength, _) => {
                msg!("Click where the dimension's arc goes, or pick two points on the arc to measure between. Esc cancels.")
            }
            Tool::Round(DimKind::Diameter, _) => msg!("Click where the diameter goes. Esc cancels."),
            Tool::Round(..) => msg!("Click where the radius goes. Esc cancels."),
            Tool::Text => msg!("Type the note in the Options Bar, then click where it goes: its top left corner."),
            Tool::Spot => msg!("Click a floor, a roof, a stair or a wall: the spot elevation reads the height of its top there."),
            Tool::SpotSlope => msg!("Click a floor or a roof: the spot slope reads how steeply its top falls there, and which way."),
            Tool::Section(None) => msg!("Click the section's start: it looks to the left of the line you draw."),
            Tool::Section(Some(_)) => msg!("Click the section's end."),
            Tool::Elevation => msg!("Click a straight wall, a line or a slab's edge for the elevation to look at."),
            Tool::Camera(None) => msg!("Click where the camera's eye stands: it looks at the point you click next."),
            Tool::Camera(Some(_)) => msg!("Click what the camera looks at; its eye and target heights are the Options Bar's."),
            Tool::Column => msg!("Click to place a column, as high as the Options Bar says."),
            Tool::Run(..) | Tool::Stand(_) | Tool::Member(_) => structure::hint(&self.tool).unwrap_or_default(),
            Tool::Component | Tool::Fixture(_) => msg!("Click where the component goes; Space turns it a quarter turn."),
            Tool::Stair(pts) if self.stair_shape == StairShape::Risers && pts.len() % 2 == 0 => {
                msg!("Click the left end of the next riser, going up. Enter makes the stair of the risers drawn; Esc cancels.")
            }
            Tool::Stair(_) if self.stair_shape == StairShape::Risers => msg!("Click the right end of this riser."),
            Tool::Stair(pts) if pts.is_empty() && self.stair_shape == StairShape::Spiral => {
                msg!("Click the centre the spiral stair winds about.")
            }
            Tool::Stair(_) if self.stair_shape == StairShape::Spiral => {
                msg!("Click where it starts: the middle of its first riser. Esc cancels.")
            }
            Tool::Stair(pts) if pts.is_empty() => {
                msg!("Click where the stair starts. It is drawn along the line you click, a flight or a landing at a time.")
            }
            Tool::Stair(_) if self.stair_landing => {
                msg!(
                    "Click where this landing ends. Steps, in the ribbon, goes on with a flight; a double click or Enter finishes the stair."
                )
            }
            Tool::Stair(_) => {
                msg!(
                    "Click where this flight ends: past the top, the stair is done. Landing, in the ribbon, draws a landing next; a double click or Enter finishes the stair as drawn, its top under its top level by what is not drawn."
                )
            }
            Tool::Ramp(pts) if pts.is_empty() && self.ramp_shape == RampShape::Circular => {
                msg!("Click the centre the ramp winds round.")
            }
            Tool::Ramp(_) if self.ramp_shape == RampShape::Circular => {
                msg!("Click the middle of its foot: it winds round the centre from there until it reaches its top.")
            }
            Tool::Ramp(pts) if pts.is_empty() => msg!("Click where the ramp starts: the middle of its foot."),
            Tool::Ramp(_) if self.ramp_landing => {
                msg!(
                    "Click where this landing ends. Flight, in the ribbon, goes on with a flight; a double click or Enter finishes the ramp."
                )
            }
            Tool::Ramp(_) => {
                msg!(
                    "Click where this flight ends, at the Options Bar's slope: past the top, the ramp is done. Landing, in the ribbon, draws a landing next; a double click or Enter finishes the ramp as drawn."
                )
            }
            Tool::Railing(pts) if pts.is_empty() => msg!("Click a stair or a ramp for a railing down each side, or the start of a path."),
            Tool::Railing(_) => msg!("Click the path's next point. Enter finishes, Esc cancels."),
            Tool::Roof => msg!("Click inside the walls to roof them, on the level above: the overhang runs past their faces."),
            Tool::ExtrusionRoof(pts) if pts.is_empty() => msg!("Click the start of the line the roof's profile runs along."),
            Tool::ExtrusionRoof(pts) if pts.len() == 1 => {
                msg!("Click the line's end: the profile rises from it at the Options Bar's slope.")
            }
            Tool::ExtrusionRoof(_) => msg!("Click how far across the roof is swept, to either side of the line. Esc cancels."),
            Tool::Dormer => msg!("Click a roof's slope where the dormer's front wall goes, across the slope."),
            Tool::GableEdge => msg!("Click an edge of a roof's footprint: it stands upright, a gable end; click it again to slope it."),
            Tool::Floor => msg!("Click inside the walls to floor them: the slab runs under their outline, its top at the level."),
            Tool::Ceiling => msg!("Click inside a room: a ceiling out to its walls' faces, as high as the Options Bar says."),
            Tool::DetailView(None) => msg!("Click one corner of the fragment to call out."),
            Tool::DetailView(Some(_)) => msg!("Click the fragment's opposite corner; the callout is made at the Options Bar's scale."),
            Tool::Shaft(None) => msg!("Click a corner of the shaft opening."),
            Tool::Shaft(Some(_)) => {
                msg!("Click the opposite corner: the shaft cuts the floors, ceilings and roofs up to its top. Esc cancels.")
            }
            Tool::Mass(pts) if pts.is_empty() => msg!("Click the first corner of the mass's footprint."),
            Tool::Mass(pts) if pts.len() < 3 => msg!("Click the footprint's next corner. Esc cancels."),
            Tool::Mass(_) => msg!("Click the next corner; Enter, or the first corner again, finishes the mass. Esc cancels."),
            Tool::DetailLine(pts) if pts.is_empty() => msg!("Click where the detail line starts; Q pins a guide there."),
            Tool::DetailLine(_) => msg!(
                "Click its next point; Enter finishes it, the first point again closes it; Tab steps length and angle; Backspace or Ctrl+Z takes back the last point and line; Q pins a guide. Esc cancels."
            ),
            Tool::SlopeArrow(None) => msg!("Click the slope arrow's tail: where the floor's top stays at its height offset."),
            Tool::SlopeArrow(Some(_)) => msg!("Click its head: the floor rises toward it at the Options Bar's slope. Esc cancels."),
            Tool::ModifySubElements => {
                msg!(
                    "Click a point, a corner or an edge to select it (Shift adds), then type its height; drag a point to move it; Delete removes it."
                )
            }
            Tool::AddPoint => {
                msg!("Click on the top: a point there, the Options Bar's offset over the surface, or at its Absolute elevation.")
            }
            Tool::AddSplitLine(None) => msg!("Click where the split line starts: a point, a corner or an edge of the top."),
            Tool::AddSplitLine(Some(_)) => msg!("Click where it ends: the top folds along it. Esc cancels."),
            Tool::SketchLine(_) | Tool::SketchPick => msg!("Click where the line starts."),
            Tool::PatternCorner(_) => msg!("Click on Bottom Left Corner"),
        }
    }

    pub(super) fn status_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            // The indicators at the right first, then the prompt in what is left, cut short with an ellipsis rather than
            // run under them.
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // How many elements are selected, by the selection filter: on a family's tab, of the
                // family document's own selection. A click on it filters the selection.
                let selected = self.active_family().map_or(self.selection.len(), |ed| ed.selected_count());
                ui.label(format!(":{selected}"));
                self.export_progress(ui);
                let (r, funnel) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                icons::paint(ui.painter(), Icon::Filter, r, pal().icon);
                funnel.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t("Filter Selection")));
                if funnel.on_hover_text(t("Filter Selection")).clicked() {
                    // The family document's Filter on its tab (FE-20), never the project's from there.
                    match self.active_family_mut() {
                        Some(ed) => ed.open_filter(),
                        None => self.open_filter(),
                    }
                }
                // Drag Elements on Selection and Select Elements by Face, left of it: a family
                // document's that isn't adaptive, greyed where they change nothing ({3D}, a sketch).
                if let Some(usable) = self.active_family().filter(|ed| ed.adaptive.is_none()).map(|ed| ed.picks_by_face()) {
                    let on = self.drag_on_selection;
                    if ui.add_enabled_ui(usable, |ui| editor::selection::drag_toggle(ui, on)).inner.clicked() {
                        self.drag_on_selection = !on;
                    }
                    let on = self.select_by_face;
                    if ui.add_enabled_ui(usable, |ui| editor::selection::face_toggle(ui, on)).inner.clicked() {
                        self.select_by_face = !on;
                    }
                }
                if let Some(p) = self.canvas.cursor {
                    let u = self.session.model.units;
                    // Where the cursor is in the world too, once the project's shared coordinates aren't its own.
                    if let Some(shared) = self.shared_readout(p) {
                        ui.monospace(RichText::new(shared).color(pal().accent_ink)).on_hover_text(t(
                            "The cursor in shared coordinates: the active location's east and north, in the map system's unit",
                        ));
                    }
                    ui.monospace(format!("x {}  y {}", u.with_unit(p.0), u.with_unit(p.1)));
                }
                if let Some(note) = self.snap_note() {
                    ui.label(RichText::new(note).color(pal().accent_ink));
                }
                // The active document's: an open family's draft, else the project.
                let unsaved = self.active_family().map_or_else(|| self.dirty(), |ed| ed.unsaved());
                if unsaved {
                    ui.label(RichText::new(t("Unsaved changes")).color(pal().muted));
                }
                self.option_selector(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(t(self.prompt())).color(pal().muted)).truncate());
                });
            });
        });
    }

    /// Why the last command failed, in a box over the views' bottom right corner until the next one works. Its text can be
    /// copied, so a bug report can quote it (issue 566). It is a layer of the views' own order, so it is raised to the top of it
    /// every frame: the windows a split lays out are layers of that order too, and one of them clicked or dragged after the
    /// note came up would otherwise hide it. Modal dialogs and menus stand above it in orders of their own.
    pub(super) fn warning(&mut self, ctx: &Context) {
        if self.status.text.is_empty() {
            return;
        }
        let (title, color) = if self.status.error { (t("Error"), pal().error) } else { (t("Note"), pal().accent_ink) };
        // The whole views' area in Split and Tile, not the one window drawn last; the view under the tabs otherwise.
        let view =
            if !self.home.shown && !self.family_doc() && self.arrange != dock::Arrange::Tabs { self.views_rect } else { self.view_rect };
        let at = view.right_bottom() - vec2(16.0, 16.0);
        let copied = egui::Id::new("warning copied");
        let mut was: Option<String> = ctx.data_mut(|d| d.get_temp::<String>(copied));
        Area::new(UiId::new("warning")).order(Order::Middle).fixed_pos(at).pivot(Align2::RIGHT_BOTTOM).show(ctx, |ui| {
            Frame::popup(ui.style()).fill(pal().surface).stroke(Stroke::new(1.0, color)).show(ui, |ui| {
                ui.set_max_width(380.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).strong().color(color));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Icon::Close, "Dismiss").clicked() {
                            self.status = Status::default();
                        }
                        let said = was.as_deref() == Some(self.status.text.as_str());
                        if icon_button(ui, Icon::Copy, if said { "Copied" } else { "Copy" }).clicked() {
                            ctx.copy_text(self.status.text.clone());
                            was = Some(self.status.text.clone());
                            ctx.request_repaint();
                        }
                    });
                });
                ui.add(egui::Label::new(RichText::new(&self.status.text)).selectable(true));
            });
        });
        // A new message hasn't been copied: the button says Copy again.
        ctx.data_mut(|d| {
            if self.status.text.is_empty() {
                d.remove::<String>(copied);
            } else {
                d.insert_temp(copied, was.unwrap_or_default());
            }
        });
        ctx.move_to_top(egui::LayerId::new(Order::Middle, UiId::new("warning")));
    }

    // ---------- the palettes: Properties, Project Browser (`dock.rs` docks them) ----------

    /// The family and type the Component tool places: the one picked, while its family has it, else
    /// the first there is. A fixture tool's are of its kinds only.
    pub(crate) fn placing(&self) -> Option<(String, String)> {
        let m = &self.session.model;
        let fits = |f: &bimcraft_core::family::Family| match self.tool {
            Tool::Fixture(key) => mep::kinds(key).contains(&f.category),
            _ => true,
        };
        self.component
            .clone()
            .filter(|(f, t)| m.families.get(f).is_some_and(|f| fits(f) && f.types.contains_key(t)))
            .or_else(|| m.families.iter().filter(|(_, f)| fits(f)).find_map(|(n, f)| f.types.keys().next().map(|t| (n.clone(), t.clone()))))
    }

    /// The annotation family and type the Symbol tool places, when what it picked is one.
    pub(crate) fn placing_annotation(&self) -> Option<(String, String)> {
        self.placing().filter(|(f, _)| self.session.model.families.get(f).is_some_and(bimcraft_core::family::Family::is_annotation))
    }

    // ---------- the middle: view tabs, schedules ----------

    /// The docked views' tabs: a click opens one, a drag moves it along the bar or, let go off it, floats it.
    pub(super) fn view_tabs(&mut self, ui: &mut Ui) {
        self.tab_rects.clear();
        let mut closed = None;
        // A family opened from the start page with no project behind it: the blank project's tabs aren't shown, until something
        // is loaded into it.
        let alone = self.family_from_home && !self.families.is_empty() && !self.dirty();
        let bar = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for sheet in self.views.clone().into_iter().filter(|s| !alone || matches!(s, Sheet::Family(..))) {
                // A ceiling plan's tab says so: its level's plan has the level's name too.
                let name = if matches!(sheet, Sheet::Ceiling(_)) { self.view_title(sheet) } else { self.view_name(sheet) };
                // A family document's tabs: the family's icon, the document named over it; they neither float nor tile, and the
                // last of a document closes it.
                let family = match sheet {
                    Sheet::Family(id, _) => Some(self.family_of(id).map(|ed| ed.title().to_string()).unwrap_or_default()),
                    _ => None,
                };
                let many = self.views.len() > 1;
                let sense = if family.is_some() { Sense::click() } else { Sense::click_and_drag() };
                let lead = if family.is_some() { 18.0 } else { 0.0 };
                let r = tab_button_with(ui, &name, sheet == self.front, false, sense, (lead, if many { 18.0 } else { 0.0 }));
                let r = match &family {
                    Some(doc) => {
                        let icon = Rect::from_center_size(pos2(r.rect.left() + 14.0, r.rect.center().y), vec2(14.0, 14.0));
                        icons::paint(
                            ui.painter(),
                            Icon::FamilyEditor,
                            icon,
                            if sheet == self.front { pal().accent_ink } else { pal().icon },
                        );
                        r.on_hover_text(tf("Family document: {}", &[doc]))
                    }
                    None => r,
                };
                self.tab_rects.push((sheet, r.rect));
                // The × is part of the tab, at its right end.
                if many {
                    let x = Rect::from_center_size(pos2(r.rect.right() - 16.0, r.rect.center().y), vec2(16.0, 16.0));
                    // A family document's last tab closes the document: Close Family, as its × said before it had tabs.
                    let last = matches!(sheet, Sheet::Family(id, _) if self.doc_tabs(id).len() == 1);
                    let label = if last { t(msg!("Close Family")).to_string() } else { tf("Close {}", &[&name]) };
                    let c = ui.interact(x, ui.id().with(("close view", sheet)), Sense::click());
                    c.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
                    if c.hovered() {
                        ui.painter().rect_filled(x, 3.0, pal().hover_fill);
                    }
                    let ink = if c.hovered() || sheet == self.front { pal().text } else { pal().muted };
                    let d = 3.5;
                    for (a, b) in [(vec2(-d, -d), vec2(d, d)), (vec2(-d, d), vec2(d, -d))] {
                        ui.painter().line_segment([x.center() + a, x.center() + b], Stroke::new(1.2, ink));
                    }
                    if c.clicked() {
                        closed = Some(sheet);
                    }
                }
                if r.clicked() {
                    self.open_sheet(sheet);
                }
                if r.drag_started() {
                    self.dragging = Some(dock::Drag::View(sheet));
                }
                r.context_menu(|ui| {
                    if ui.add_enabled(many && family.is_none(), egui::Button::new(t("Float"))).clicked() {
                        let at = self.view_rect.left_top() + vec2(60.0, 60.0);
                        self.float_view(sheet, at);
                    }
                    if ui.add_enabled(many, egui::Button::new(t("Close"))).clicked() {
                        self.close_view(sheet);
                    }
                });
                ui.add_space(2.0);
            }
        });
        if let Some(sheet) = closed {
            self.close_view(sheet);
        }
        self.tab_bar = bar.response.rect.with_max_x(ui.max_rect().right());
    }

    /// The schedule on screen: the project's, by id, and as it is (one every project has may be
    /// none of the project's yet).
    pub(crate) fn shown_schedule(&self) -> Option<(Option<Id>, bimcraft_core::model::Schedule)> {
        let m = &self.session.model;
        match self.sheet {
            Sheet::Schedule(cat) => Some(schedule::standard(m, cat)),
            Sheet::Table(id) => match m.elements.get(id) {
                Some(Element::Schedule(sc)) => Some((Some(id), sc.clone())),
                _ => None,
            },
            _ => None,
        }
    }

    /// The schedule on screen as a table: its headings, its rows, its totals under a rule.
    pub(super) fn schedule(&mut self, ui: &mut Ui) {
        if let Some(id) = self.showing_panel_schedule() {
            return self.panel_schedule_view(ui, id);
        }
        if let Some(id) = self.showing_rebar_detail() {
            return self.rebar_detail_view(ui, id);
        }
        let Some((id, sc)) = self.shown_schedule() else { return };
        // The right-click menu, on the schedule and on each of its cells.
        let groups = self.context_items();
        let levels = self.level_choices();
        let mut chosen = None;
        Frame::new().fill(pal().surface).inner_margin(16.0).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            let ground = ui.interact(ui.max_rect(), ui.id().with("schedule menu"), egui::Sense::click());
            context::menu(&ground, &groups, &levels, &mut chosen);
            let name = self.view_name(self.sheet);
            ui.label(RichText::new(&name).heading());
            ui.add_space(8.0);
            match schedule::table_kept(&self.session.model, id, &sc) {
                Err(e) => {
                    ui.label(e);
                }
                Ok(t) if t.rows.is_empty() => {
                    ui.label(RichText::new(tf("No rows yet: the {} is empty.", &[&name.to_lowercase()])).color(pal().muted));
                }
                Ok(table) => {
                    let (units, decimals, signs) =
                        (self.session.model.units, self.session.model.decimals, self.session.model.signs.clone());
                    let show_units = self.show_units;
                    let said = |c: &schedule::Column, v: &Value| {
                        let text = schedule::shown_style(
                            schedule::Show {
                                units,
                                display: &self.session.model.display,
                                decimals,
                                show_units,
                                signs: signs.clone(),
                                rounding: self.session.model.rounding,
                            },
                            c.kind,
                            v,
                        );
                        if v.is_boolean() { t(&text).to_string() } else { text }
                    };
                    // A row is highlighted while what it lists is selected; a click on it picks that.
                    let selected: Vec<bool> = table.ids.iter().map(|ids| ids.iter().any(|id| self.selection.contains(id))).collect();
                    // Striped, as a grid is; the heading is row 0.
                    let shaded = selected.clone();
                    let row_color = move |row: usize, style: &egui::Style| match row.checked_sub(1).and_then(|r| shaded.get(r)) {
                        Some(true) => Some(style.visuals.selection.bg_fill.gamma_multiply(0.5)),
                        _ => (row % 2 == 1).then_some(style.visuals.faint_bg_color),
                    };
                    // One click target for a whole visible row, laid over its cells once the table's width is known:
                    // text, a blank cell, a gap between columns and the strip past the last column all pick the row.
                    let mut rows: Vec<(Rect, Vec<Id>)> = Vec::new();
                    let mut table_rect = Rect::NOTHING;
                    ScrollArea::both().show(ui, |ui| {
                        let grid = Grid::new(("schedule", &sc.name)).with_row_color(row_color).spacing(vec2(28.0, 6.0)).show(ui, |ui| {
                            for c in &table.columns {
                                let heading = schedule::Column { heading: t(&c.heading).to_string(), kind: c.kind };
                                ui.label(
                                    RichText::new(schedule::heading_shown(units, &self.session.model.display, show_units, &heading))
                                        .strong(),
                                );
                            }
                            ui.end_row();
                            for ((row, ids), &selected) in table.rows.iter().zip(&table.ids).zip(&selected) {
                                let mut cells = Rect::NOTHING;
                                for (v, c) in row.iter().zip(&table.columns) {
                                    let said = said(c, v);
                                    let text = RichText::new(&said);
                                    let text = if v.is_number() { text.monospace() } else { text };
                                    let r = ui.add(egui::Label::new(text));
                                    // Selected or not, for screen readers, as a selectable label says.
                                    r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, &said));
                                    cells = cells.union(r.rect);
                                }
                                ui.end_row();
                                // A row's empty list is no target: a click there does nothing, as it did before.
                                rows.push((cells, ids.clone()));
                            }
                            if let Some(totals) = &table.totals {
                                for (i, (v, c)) in totals.iter().zip(&table.columns).enumerate() {
                                    match v {
                                        Value::Null if i == 0 => ui.label(RichText::new(t("Total")).strong()),
                                        v => ui.monospace(RichText::new(said(c, v)).strong()),
                                    };
                                }
                                ui.end_row();
                            }
                        });
                        table_rect = grid.response.rect;
                        let table_right = table_rect.right();
                        for (index, (cells, ids)) in rows.into_iter().enumerate() {
                            if ids.is_empty() || !cells.is_finite() {
                                continue;
                            }
                            let rect = Rect::from_min_max(
                                pos2(cells.left(), cells.top() - 3.0),
                                pos2(table_right.max(cells.right() + 14.0), cells.bottom() + 3.0),
                            );
                            let row = ui.interact(rect, ui.id().with(("schedule row", index)), Sense::click());
                            if row.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                ui.painter().rect_filled(rect, 2.0, pal().accent.gamma_multiply(0.12));
                            }
                            if row.clicked() {
                                self.pending_pick = Some((ids.clone(), canvas::click_modifiers(ui)));
                            }
                            context::menu(&row, &groups, &levels, &mut chosen);
                            self.schedule_rows.push((self.sheet, rect, ids));
                        }
                    });
                    // A click on the schedule's empty ground drops the pick, as Escape does: Properties shows the schedule
                    // again. The heading and the totals are the table's, not empty ground.
                    if ground.clicked()
                        && self.pending_pick.is_none()
                        && let Some(at) = ground.interact_pointer_pos()
                        && !table_rect.contains(at)
                    {
                        self.pending_pick = Some((Vec::new(), Modifiers::NONE));
                    }
                }
            }
        });
        if let Some(action) = chosen {
            self.act(action);
        }
    }

    /// Apply a pick made on a schedule row: after every view has drawn, so the frame shows one selection everywhere.
    pub(super) fn apply_pending_pick(&mut self, ctx: &Context) {
        if let Some((ids, mods)) = self.pending_pick.take() {
            self.pick_up(ids, mods);
            ctx.request_repaint();
        }
    }

    pub(super) fn dialogs(&mut self, ctx: &Context) {
        self.roof_slope_window(ctx);
        self.check_roof_edge_edit();
        self.type_properties(ctx);
        self.curtain_location_window(ctx);
        self.delete_rooms_window(ctx);
        self.group_conflict_window(ctx);
        self.group_split_window(ctx);
        self.keep_to_group();
        self.family_type_properties(ctx);
        self.materials_window(ctx);
        self.favorites_window(ctx);
        self.family_editor_window(ctx);
        self.sync_family_tab();
        self.closing_window(ctx);
        if let Some(p) = self.after_documents.take() {
            self.guard(p, ctx);
        }
        self.new_family_window(ctx);
        self.family_load_dialog(ctx);
        self.family_closed_from_home();
        self.snaps_window(ctx);
        self.parameters_window(ctx);
        self.classification_window(ctx);
        self.new_schedule_window(ctx);
        self.new_takeoff_window(ctx);
        self.schedule_window(ctx);
        self.graphics_window(ctx);
        self.filters_window(ctx);
        self.templates_window(ctx);
        self.phasing_window(ctx);
        self.display_window(ctx);
        self.background_window(ctx);
        self.view_range_window(ctx);
        self.halftone_window(ctx);
        self.project_info_window(ctx);
        self.reinforce_window(ctx);
        self.framing_window(ctx);
        self.steel_window(ctx);
        self.rebar_detail_window(ctx);
        self.line_weights_window(ctx);
        self.object_styles_window(ctx);
        self.line_styles_window(ctx);
        self.title_blocks_window(ctx);
        self.fill_patterns_window(ctx);
        self.text_type_window(ctx);
        self.table_editor_window(ctx);
        self.dimension_type_window(ctx);
        self.spot_type_window(ctx);
        self.spot_elevation_type_window(ctx);
        self.level_type_window(ctx);
        self.section_type_window(ctx);
        self.elevation_type_window(ctx);
        self.curtain_editor_window(ctx);
        self.railing_editor_window(ctx);
        self.go_to_view_window(ctx);
        self.curtain_message(ctx);
        self.grid_type_window(ctx);
        self.dimension_text_window(ctx);
        self.standards_window(ctx);
        self.codes_window(ctx);
        self.findings_window(ctx);
        self.coordinates_window(ctx);
        self.options_window(ctx);
        self.manage_links_window(ctx);
        self.coordination_window(ctx);
        self.asset_manager_window(ctx);
        self.pdf_page_window(ctx);
        self.purge_window(ctx);
        self.cowork_window(ctx);
        self.lend_window(ctx);
        self.quit_window(ctx);
        self.knock_window(ctx);
        self.pyaddins_windows(ctx);
        if std::mem::take(&mut self.link_dialog) {
            self.link_model_dialog(ctx);
        }
        if std::mem::take(&mut self.cloud_dialog) {
            self.point_cloud_dialog(ctx);
        }
        self.point_cloud_window(ctx);
        self.capture_window(ctx);
        self.odm_window(ctx);
        self.deviation_window(ctx);
        self.capture_align_window(ctx);
        if let Some(link) = self.cad_dialog.take() {
            self.import_cad_dialog(ctx, link);
        }
        self.import_cad_window(ctx);
        self.link_window(ctx);
        self.select_by_id_window(ctx);
        self.run_script_window(ctx);
        self.work_plane_window(ctx);
        self.ids_of_selection_window(ctx);
        self.paste_window(ctx);
        self.scale_window(ctx);
        self.selection_filter_window(ctx);
        self.shortcuts_window(ctx);
        // The preset editor is the dialog on top: Escape closes it alone, leaving the Settings window behind it open.
        if self.preset_editor.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.preset_editor = None;
        }
        self.settings_window(ctx);
        self.project_units_window(ctx);
        self.preset_editor_window(ctx);
        self.new_project_window(ctx);
        self.plugins_window(ctx);
        self.plugin_report_window(ctx);
        self.plugin_form_window(ctx);
        self.background_grid_window(ctx);
        self.underlay_window(ctx);
        self.installing_box(ctx);
        self.importing_box(ctx);
        self.opening_box(ctx);
        self.report_window(ctx);
        self.export_window(ctx);
        self.publisher_window(ctx);
        self.print_sets_window(ctx);
        self.name_set_window(ctx);
        if self.pending.is_none() {
            self.recovery_window(ctx);
        }
        let Some(pending) = self.pending.clone() else { return };
        #[derive(PartialEq)]
        enum Choice {
            Save,
            Discard,
            Cancel,
        }
        let mut choice = None;
        let name = self.session.model.name.clone();
        let r = Modal::new(UiId::new("unsaved"), tf("Save changes to {}?", &[&name])).width(580.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.label(t("If you don't, the changes since it was last saved are lost."));
            });
            crate::popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    for (label, c) in [("Save", Choice::Save), (msg!("Don't Save"), Choice::Discard), ("Cancel", Choice::Cancel)] {
                        if ui.button(t(label)).clicked() {
                            choice = Some(c);
                        }
                    }
                });
            });
        });
        if choice.is_some() || r.should_close() {
            self.pending = None;
        }
        match choice {
            Some(Choice::Save) => self.save(ctx, Some(pending)),
            Some(Choice::Discard) => {
                self.discard_open = matches!(&pending, Pending::OpenPath(_) | Pending::Open);
                self.proceed(pending, ctx);
            }
            _ => {}
        }
    }
}
