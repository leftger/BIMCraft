#[allow(unused_imports)]
use super::*;

impl BimApp {
    pub fn new(mut session: Session) -> BimApp {
        bimcraft_capture::register(&mut session);
        let first = Sheet::Plan(session.model.levels().first().map_or(0, |(id, _)| *id));
        let units = session.model.units;
        let app = BimApp {
            project: session.model.uid,
            autosave: autosave::State::default(),
            session,
            os_events: None,
            own_title_bar: false,
            system_title_bar: false,
            classification: None,
            sheet: first,
            tool: Tool::Modify,
            selection: Vec::new(),
            status: Status::default(),
            views: vec![first],
            front: first,
            floating: Vec::new(),
            forwarded: Vec::new(),
            arrange: dock::Arrange::Tabs,
            views_rect: Rect::NOTHING,
            placements: Vec::new(),
            tab_pane: Rect::NOTHING,
            passive: false,
            pending_pick: None,
            schedule_rows: Vec::new(),
            docking: dock::Docking::default(),
            dragging: None,
            drop_headers: Vec::new(),
            tab_bar: Rect::NOTHING,
            tabs_foot: f32::NEG_INFINITY,
            tab_rects: Vec::new(),
            work: Rect::ZERO,
            pointer: Pos2::ZERO,
            grab: egui::Vec2::ZERO,
            ribbon_min: false,
            compact: false,
            profile: style::Profile::default(),
            scheme: style::Scheme::default(),
            accent: None,
            panel_colour: None,
            canvas_colour: None,
            text_colour: None,
            palette_filter: None,
            palette_json: RefCell::new(None),
            ribbon_peek: false,
            scan_contrast: footer::HIGH_CONTRAST,
            background_grid_dialog: None,
            underlay: Default::default(),
            underlay_dialog: None,
            underlay_edit: None,
            underlay_color: None,
            underlay_error: None,
            grid_snapping: false,
            guide_style: style::GuideStyle::default(),
            compressed_save: false,
            cut_fills_3d: true,
            select_by_face: true,
            drag_on_selection: false,
            orbit_modifier: crate::orbit::OrbitModifier::default(),
            show_origin: true,
            show_view_name: true,
            show_units: true,
            ribbon_bottom: Pos2::ZERO,
            settings_page: None,
            find: None,
            scale: presets::Scale::default(),
            tools_hidden: BTreeSet::new(),
            panels_hidden: BTreeSet::new(),
            panel_keys: BTreeSet::new(),
            editing_tools: false,
            presets: Vec::new(),
            active_preset: None,
            preset_editor: None,
            preset_name: String::new(),
            preset_note: None,
            settings_path: None,
            settings_kept: None,
            window: window::Tracker::default(),
            theme_wanted: None,
            light_canvas: false,
            tab: Tab::Architecture,
            back: Tab::Architecture,
            types: BTreeMap::new(),
            opening_families: BTreeMap::new(),
            wall_top: None,
            wall_height: units.length(3000.0),
            column_top: None,
            column_height: units.length(3000.0),
            floor_structural: false,
            pick_core: true,
            pick_offset: String::new(),
            pick_flip: false,
            outline_side: crate::sketch::OutlineSide::Interior,
            outline_core: true,
            outline_offset: String::new(),
            outline_flip: false,
            outline_pending: false,
            outline_walls: BTreeSet::new(),
            sketch_line_chain: None,
            run_justify: Justify::Top,
            beam_offset: units.length(0.0),
            run_kept: BTreeMap::new(),
            run_loaded: "beam",
            footing_thickness: units.length(400.0),
            footing_top: units.length(0.0),
            stair_width: units.length(STAIR_WIDTH),
            stair_winders: 0,
            stair_shape: StairShape::Straight,
            stair_landing: false,
            stair_kinds: Vec::new(),
            stair_clockwise: false,
            stair_top: None,
            stair_height: units.length(bimcraft_core::model::DEFAULT_HEIGHT),
            stair_multistorey: false,
            stair_lock_going: true,
            stair_from_top: false,
            stair_riser: String::new(),
            stair_tread: String::new(),
            stair_offer: std::cell::Cell::new(None),
            stair_line: Default::default(),
            stair_offset: units.length(0.0),
            roof_slope: "30".into(),
            scale_text: String::new(),
            roof_overhang: units.length(500.0),
            roof_gable: false,
            roof_shed: false,
            dormer_width: units.length(1600.0),
            dormer_height: units.length(1200.0),
            dormer_window: true,
            railings: true,
            ramp_top: Some(None),
            ramp_height: units.length(600.0),
            ramp_width: units.length(bimcraft_core::codes::library_rules::<bimcraft_core::codes::checks::RampRules>().width),
            ramp_slope: "8.33".into(),
            ramp_shape: RampShape::Straight,
            ramp_landing: false,
            ramp_kinds: Vec::new(),
            ramp_clockwise: false,
            ramp_line: Default::default(),
            slope_unit: SlopeUnit::Percent,
            ceiling_height: units.length(CEILING_HEIGHT),
            floor_slope: "5".into(),
            shape_z: String::new(),
            shape_base: crate::shape::Base::default(),
            shape_along: true,
            shape_offset: "0".into(),
            shape_grip: None,
            shape_preview: None,
            shape_label_edit: None,
            shape_picked: Vec::new(),
            shape_label_rects: Vec::new(),
            shaft_top: None,
            shaft_height: units.length(3000.0),
            mass_top: None,
            mass_height: units.length(3000.0),
            camera_eye_height: units.length(1600.0),
            camera_target_height: units.length(1200.0),
            camera_lens: "35".into(),
            chain: true,
            wall_location: Location::Centre,
            attach_base: false,
            thin: false,
            constrain: false,
            multiple: false,
            angle: String::new(),
            rotate_copy: false,
            mirror_copy: true,
            offset: units.length(1000.0),
            offset_copy: true,
            tag_leader: false,
            tag_label: String::new(),
            note_text: String::new(),
            note_leader: false,
            note_leader_kind: LeaderKind::Straight,
            note_arrow: None,
            note_edit: None,
            table_edit: None,
            text_type_dialog: None,
            dimension_type_dialog: None,
            spot_type_dialog: None,
            spot_elevation_type_dialog: None,
            level_type_dialog: None,
            section_type_dialog: None,
            elevation_type_dialog: None,
            spot_grip: None,
            image_grip: None,
            pdf_page_box: None,
            curtain_editor: None,
            railing_editor: None,
            railing_hosts: None,
            go_to_view: None,
            curtain_part: None,
            railing_part: None,
            curtain_more: Vec::new(),
            curtain_hover: None,
            curtain_aim: None,
            framing_member: None,
            framing_aim: None,
            curtain_segment_hover: None,
            curtain_laid: Default::default(),
            curtain_seen: None,
            curtain_known: Default::default(),
            curtain_asking: Default::default(),
            grid_type_dialog: None,
            dimension_text_dialog: None,
            line_style: String::new(),
            linework_style: String::new(),
            group_type: String::new(),
            model_group_type: String::new(),
            group_flexible: false,
            group_split: None,
            group_pick: None,
            group_conflict: None,
            repeat_spacing: "200".into(),
            line_chain: true,
            drawing: draw::Drawing::default(),
            units,
            lang: Lang::English,
            font_finder: lang::cjk_fonts,
            typed_length: String::new(),
            dim_edit: None,
            over_dimension_control: false,
            dim_edit_escaped: false,
            dimension_refs_edit: None,
            dimension_segment: None,
            dimension_segment_hover: None,
            dimension_reference_hover: None,
            temporary: HashMap::new(),
            shadow: None,
            linked_3d: None,
            link_dialog: false,
            cloud_dialog: false,
            cloud_box: None,
            cad_dialog: None,
            cad_box: None,
            link_box: None,
            tab_cycle: false,
            face_cycle: false,
            held: Vec::new(),
            show_shortcuts: false,
            shortcuts: shortcuts::Shortcuts::default(),
            shortcuts_dialog: shortcuts::ShortcutsDialog::default(),
            shortcut_presets: Vec::new(),
            active_shortcut_preset: None,
            angle_edit: None,
            snaps: Snaps::default(),
            show_snaps: false,
            snap_once: None,
            measured: None,
            options_rect: Rect::NOTHING,
            canvas: canvas::Canvas::default(),
            bench: None,
            frames: None,
            frame_limit: pacing::Limit::Auto,
            software_adapter: None,
            draw_on: software::Drawing::Auto,
            drawn_on_processor: None,
            orbit: orbit::Orbit::default(),
            active_3d: None,
            card: gpu::Card::default(),
            cut: section::Cut::default(),
            minimap: minimap::Minimap::default(),
            paper: paper::Papers::default(),
            capture_box: None,
            odm_box: None,
            deviation_box: None,
            capture_align_box: None,
            studio: studio::StudioState::default(),
            edit: None,
            new_level: (String::new(), String::new()),
            typed: String::new(),
            typed_at: 0.0,
            pending: None,
            roof_slope_dialog: None,
            roof_edge_edit: None,
            discard_open: false,
            deleting_rooms: None,
            type_dialog: None,
            materials_dialog: None,
            family_dialog: None,
            favorites_dialog: None,
            families: Vec::new(),
            next_doc: 1,
            doc_closing: None,
            after_documents: None,
            new_family_dialog: None,
            family_from_home: false,
            family_loading: None,
            family_decided: None,
            favorites_path: None,
            recent: recent::Recent::default(),
            recent_path: None,
            templates: project_templates::Templates::default(),
            templates_path: None,
            new_project_popup: false,
            new_project_focus: false,
            template_picked: None,
            home: start::Home::default(),
            paint_material: String::new(),
            parameter_manager: None,
            schedule_dialog: None,
            vg_dialog: None,
            filters_dialog: None,
            templates_dialog: None,
            phasing_dialog: None,
            display_dialog: None,
            background_dialog: None,
            view_range_dialog: None,
            halftone_dialog: None,
            project_info_dialog: None,
            project_units: None,
            reinforce_dialog: None,
            framing_dialog: None,
            steel_dialog: None,
            detail_dialog: None,
            reinforce_kept: BTreeMap::new(),
            panel_slot: None,
            line_weights_dialog: None,
            object_styles_dialog: None,
            line_styles_dialog: None,
            title_blocks_dialog: None,
            fill_patterns_dialog: None,
            sketch: None,
            mode_width: 0.0,
            standards_dialog: None,
            codes_dialog: None,
            code_findings: None,
            plugins: bimcraft_plugin::Plugins::empty(),
            plugin_tabs: Vec::new(),
            plugins_dialog: false,
            plugin_report: None,
            plugin_pick: None,
            plugin_panel_states: std::collections::BTreeMap::new(),
            plugin_forms: std::collections::BTreeMap::new(),
            plugin_form_open: None,
            plugins_job: None,
            coordinates_dialog: None,
            survey_moves: bimcraft_core::coordinates::Move::Point,
            options_dialog: None,
            purge_dialog: None,
            manage_links: None,
            coordination: None,
            asset_manager: None,
            select_by_id: None,
            curtain_location: None,
            run_script: None,
            work_plane: None,
            show_work_plane: false,
            ids_of_selection: None,
            selection_filter: None,
            copied: None,
            clip_text: None,
            pasting: None,
            paste_asked: None,
            clip_request: None,
            family_clip: None,
            paste_choose: None,
            paste_where: None,
            scaling: scale::Options { percent: "100".into(), ..Default::default() },
            active_option: None,
            drawn_as: None,
            new_schedule: None,
            new_takeoff: None,
            component: None,
            component_angle: 0.0,
            door_flip_hand: false,
            rehost: None,
            window_flip_facing: false,
            adaptive_clicks: Vec::new(),
            adaptive_grip: None,
            placement_plane: None,
            place_on_face: false,
            rotate_after: false,
            collapsed: BTreeSet::new(),
            sheet_custom: None,
            collapse_keys: Vec::new(),
            view_rect: Rect::ZERO,
            pane: Rect::ZERO,
            browser_tab: browser::Tab::All,
            browser_find: String::new(),
            closing: false,
            title: String::new(),
            styled: false,
            updates: None,
            assistant: assistant::State::default(),
            space_mouse: None,
            revit: None,
            control: None,
            agents: control::Agents::default(),
            cowork: None,
            cowork_prefs: cowork::Prefs::default(),
            cowork_dialog: None,
            cowork_seen: cowork::Seen::default(),
            cowork_ai: cowork::Ai::default(),
            cowork_quit: None,
            pyaddins: pyaddins::PyAddins::default(),
            revit_job: None,
            opening: None,
            swapping: swap::Swapping::default(),
            export_dialog: None,
            print_sets: None,
            publisher: None,
            name_set: None,
            browser_picked: Vec::new(),
            browser_sel: Vec::new(),
            browser_anchor: None,
            browser_focus: false,
            browser_rect: Rect::ZERO,
            browser_fold: None,
            browser_reveal: None,
            browser_scroll: false,
            export_job: None,
            export_format: None,
            export_last: Default::default(),
            spooler: std::sync::Arc::new(export::print::System),
            opens: Vec::new(),
            dialog: None,
            dialog_requests: Vec::new(),
            in_frame: false,
            revit_report: None,
        };
        shortcuts::publish(&app.shortcuts);
        // A new window has no plugin palettes until its plugins are read: the registry is the thread's, and a test may
        // have left one there.
        crate::dock::set_plugin_palettes(&[]);
        app
    }

    /// Whether the model changed since it was last opened or saved: the session's own answer, so the window and MCP agree.
    pub fn dirty(&self) -> bool {
        self.session.dirty()
    }

    /// Where model point `p` shows on screen, on the plan drawn last.
    pub fn screen(&self, p: P2) -> Pos2 {
        self.canvas.screen(p)
    }

    /// What comes from outside the window, done once a pass: agents' requests, the Co-Work session's, the assistant's replies.
    /// `logic` calls it, which runs while the window is minimised too, so a host keeps answering its guests; `show` calls it as
    /// well, for the tests that drive `show` alone (in the window it finds nothing left by then).
    pub(crate) fn pump(&mut self, ctx: &Context) {
        // What agents asked of the project comes before the tidying, which puts right what a command left stale.
        self.answer_agents(ctx);
        self.poll_pyaddins(ctx);
        self.pump_cowork(ctx);
        // A project put in the session's place under the window (the control port turns an agent's New and Open away, but a
        // script or an embedder may do them, and joining a Co-Work session puts the host's there) starts it over, as File > New
        // does: its sketch and dialogs were of the old one, and it gets a recovery copy of its own. (The old one's stays until
        // that is written: nobody was asked about its changes.)
        if self.session.model.uid != self.project {
            self.reopened();
            self.autosave_document();
        }
        // After that check: a reply that came as the project was replaced is not for the new one (`State::project_replaced`).
        self.poll_assistant(ctx);
        self.keep_rehost();
    }

    /// Run a command; when it fails, say why.
    pub(super) fn run(&mut self, id: &str, params: Value) -> Option<Value> {
        if self.roof_edge_edit.is_some() && matches!(id, "undo" | "redo") {
            self.status =
                Status { text: t("Apply or cancel the pending roof pitch edits before using Undo or Redo.").into(), error: false };
            return None;
        }
        match self.exec(id, &params) {
            Ok(v) => {
                self.status = Status::default();
                Some(v)
            }
            // A group conflict is asked about in its own dialog (`group_conflict_window`), not said again in the corner.
            Err(e) if self.group_conflict.is_some() && bimcraft_core::groups::is_conflict(&e) => None,
            Err(e) => {
                self.status = Status { text: e, error: true };
                None
            }
        }
    }

    /// Run a command on the project, in the view's phase and option: the one way the interface changes it, so that a Co-Work
    /// guest's commands can go to the host (COWORK-PLAN.md). A test reads the sources for any other.
    /// The dialog open that changes the whole project, by its name, which a Co-Work session's others see while it has the
    /// project for a moment.
    pub(crate) fn project_wide_dialog(&self) -> Option<&'static str> {
        [
            (self.object_styles_dialog.is_some(), "Object Styles"),
            (self.line_weights_dialog.is_some(), "Line Weights"),
            (self.line_styles_dialog.is_some(), "Line Styles"),
            (self.fill_patterns_dialog.is_some(), "Fill Patterns"),
            (self.materials_dialog.is_some(), "Materials"),
            (self.parameter_manager.is_some(), "Project Parameters"),
            (self.phasing_dialog.is_some(), "Phasing"),
            (self.options_dialog.is_some(), "Design Options"),
            (self.project_info_dialog.is_some(), "Project Information"),
            (self.purge_dialog.is_some(), "Purge Unused"),
            (self.standards_dialog.is_some(), "Technical Standards"),
            (self.codes_dialog.is_some(), "Building Codes"),
        ]
        .into_iter()
        .find_map(|(open, name)| open.then_some(name))
    }

    pub(crate) fn exec(&mut self, id: &str, params: &Value) -> Result<Value, String> {
        self.made_in();
        let params = &self.in_ceiling(id, params);
        let result = match &mut self.cowork {
            Some(cowork::Live::Guest(joined)) => joined.exec(&mut self.session, id, params),
            _ => self.session.execute(id, params),
        };
        if let (Err(e), true) = (&result, matches!(id, "undo" | "redo")) {
            self.light_refused(e);
        }
        // A mark names what stood when it was made: undo or redo can take that away or move it.
        if matches!(id, "undo" | "redo") && result.is_ok() {
            self.canvas.guides_reset();
        }
        // A change that would break a group from inside: the window asks what to do (Ungroup, Create New Type, Cancel).
        if let Err(e) = &result {
            self.conflict_refused(id, params, e);
        }
        // The core renames and drops the option with its set.
        self.active_option = self.session.option.clone();
        self.renovation_ran(id, params, &result);
        result
    }

    /// Command `id`'s `params` as the view on screen makes them: one that makes annotation, run in a ceiling plan, makes it in
    /// the ceiling plan rather than its floor plan (`ceiling`), unless it changes an element (`id`).
    pub(super) fn in_ceiling<'a>(&self, id: &str, params: &'a Value) -> std::borrow::Cow<'a, Value> {
        if !matches!(self.sheet, Sheet::Ceiling(_)) || !CEILING_ANNOTATION.contains(&id) || params.get("id").is_some() {
            return std::borrow::Cow::Borrowed(params);
        }
        let mut p = params.clone();
        if let Some(o) = p.as_object_mut() {
            o.insert("ceiling".into(), Value::Bool(true));
        }
        std::borrow::Cow::Owned(p)
    }

    /// Several commands as one undo step named `label`, all or nothing: what each gave, or the error.
    pub(crate) fn exec_batch(&mut self, label: &str, commands: &[(&str, Value)]) -> Result<Vec<Value>, String> {
        self.made_in();
        let commands: Vec<(&str, Value)> = commands.iter().map(|(c, p)| (*c, self.in_ceiling(c, p).into_owned())).collect();
        let commands = commands.as_slice();
        let result = match &mut self.cowork {
            Some(cowork::Live::Guest(joined)) => joined.batch(&mut self.session, label, commands),
            _ => self.session.transaction(label, |s| commands.iter().map(|(c, p)| s.execute(c, p)).collect()),
        };
        self.active_option = self.session.option.clone();
        result
    }

    /// A script as one undo step, `Script`: on a guest's window the host runs it.
    pub(crate) fn exec_script(&mut self, text: &str) -> Result<Vec<Value>, String> {
        self.made_in();
        let result = match &mut self.cowork {
            Some(cowork::Live::Guest(joined)) => joined.script(&mut self.session, text),
            _ => self.session.script_atomic(text),
        };
        self.active_option = self.session.option.clone();
        result
    }

    /// The contextual tab's name while a tool is on or something is selected.
    pub(super) fn context(&self) -> Option<String> {
        if let Some(sk) = &self.sketch {
            return Some(format!("{} | {}", t("Modify"), t(sk.title())));
        }
        let place = match self.tool {
            Tool::Modify
            | Tool::Move(_)
            | Tool::Copy(_)
            | Tool::Rotate { .. }
            | Tool::RotateNorth { .. }
            | Tool::Scale(_)
            | Tool::Mirror { .. }
            | Tool::Align(_)
            | Tool::Trim(_)
            | Tool::TrimTo { .. }
            | Tool::Vertex { .. }
            | Tool::Split
            | Tool::Offset
            | Tool::Demolish
            | Tool::Linework
            | Tool::Attach
            | Tool::GableEdge
            | Tool::SlopeArrow(_)
            | Tool::ModifySubElements
            | Tool::AddPoint
            | Tool::AddSplitLine(_)
            | Tool::SketchLine(_)
            | Tool::SketchPick
            | Tool::PatternCorner(_)
            | Tool::SpecifyPoint
            | Tool::ExportRegion(_)
            | Tool::Paste
            | Tool::PickLevel
            | Tool::Acquire => None,
            Tool::CurtainGrid { .. } => Some(msg!("Place Curtain Grid")),
            Tool::CurtainSegment { .. } => Some(msg!("Add/Remove Segments")),
            Tool::Wall(_) => Some(msg!("Place Wall")),
            Tool::Paint => Some("Paint"),
            Tool::Unpaint => Some("Remove Paint"),
            Tool::PickNewHost => Some(msg!("Pick New Host")),
            Tool::Door => Some(msg!("Place Door")),
            Tool::Window => Some(msg!("Place Window")),
            Tool::Room => Some(msg!("Place Room")),
            Tool::RoomSeparator(_) => Some(msg!("Place Room Separation")),
            Tool::Level => Some(msg!("Place Level")),
            Tool::Grid(_) => Some(msg!("Place Grid")),
            Tool::ReferencePlane(_) => Some(msg!("Place Reference Plane")),
            Tool::Dimension(..) | Tool::Angular(_) | Tool::Round(..) => Some(msg!("Place Dimensions")),
            Tool::Text => Some(msg!("Place Text")),
            Tool::Table => Some(msg!("Place TextTable")),
            Tool::Legend => Some(msg!("Place Legend")),
            Tool::NoteBlock => Some(msg!("Place Note Block")),
            Tool::DetailGroup => Some(msg!("Place Detail Group")),
            Tool::ModelGroup => Some(msg!("Place Model Group")),
            Tool::RepeatingDetail(_) => Some(msg!("Place Repeating Detail")),
            Tool::DetailLine(_) if self.drawing.insulation.is_some() => Some(msg!("Place Insulation")),
            Tool::DetailLine(_) if self.drawing.cloud.is_some() => Some(msg!("Place Revision Cloud")),
            Tool::DetailLine(_) => Some(msg!("Place Detail Lines")),
            Tool::Spot => Some("Spot Elevation"),
            Tool::SpotSlope => Some(msg!("Spot Slope")),
            Tool::SpotCoordinate(_) => Some("Spot Coordinate"),
            Tool::NorthArrow => Some(msg!("North Arrow")),
            Tool::Measure(_) => Some("Measure"),
            Tool::Tag => Some("Tag"),
            Tool::Section(_) => Some("Section"),
            Tool::DetailView(_) => Some(msg!("Callout")),
            Tool::Elevation => Some("Elevation"),
            Tool::Camera(_) => Some("Camera"),
            Tool::Column => Some(msg!("Place Column")),
            Tool::Run(..) | Tool::Stand(_) | Tool::Member(_) => structure::title(&self.tool),
            Tool::Component => Some(msg!("Place Component")),
            Tool::Fixture(key) => mep::fixture(key).map(|f| f.title),
            Tool::Stair(_) => Some(msg!("Create Stair")),
            Tool::Ramp(_) => Some(msg!("Create Ramp")),
            Tool::Railing(_) => Some(msg!("Create Railing Path")),
            Tool::Roof => Some(msg!("Create Roof Footprint")),
            Tool::ExtrusionRoof(_) => Some(msg!("Create Extrusion Roof")),
            Tool::Dormer => Some("Dormer"),
            Tool::Floor => Some(msg!("Create Floor")),
            Tool::Ceiling => Some(msg!("Place Ceiling")),
            Tool::Shaft(_) => Some(msg!("Create Shaft Opening")),
            Tool::Mass(_) => Some(msg!("Create Mass")),
        };
        if let Some(what) = place {
            return Some(format!("{} | {}", t("Modify"), t(what)));
        }
        let m = &self.session.model;
        // A component goes by its family's category, as Revit's Modify | Furniture.
        let categories: BTreeSet<String> = self
            .selection
            .iter()
            .filter_map(|id| m.elements.get(id))
            .map(|e| {
                match e {
                    Element::Component(c) => m.families.get(&c.family).map(|f| editor::category_label(f.category)),
                    _ => None,
                }
                .unwrap_or_else(|| lang::category(e.category(), true))
            })
            .collect();
        match categories.len() {
            0 => None,
            1 => categories.first().map(|c| format!("{} | {}", t("Modify"), c)),
            _ => Some(format!("{} | {}", t("Modify"), t("Multi-Select"))),
        }
    }

    /// Bring the contextual tab up, as Revit does for a tool or a selection.
    pub(super) fn raise_context(&mut self) {
        if self.tab != Tab::Context {
            self.back = self.tab;
            self.tab = Tab::Context;
        }
    }

    pub(super) fn view_name(&self, sheet: Sheet) -> String {
        match sheet {
            Sheet::Plan(key) | Sheet::Ceiling(key) => self.session.model.view_name(key).map_or_else(|| "Floor Plan".into(), String::from),
            Sheet::View3D => {
                self.active_3d().and_then(|id| self.session.model.view_name(id).map(String::from)).unwrap_or_else(|| "{3D}".into())
            }
            Sheet::Section(id) => self.session.model.view_name(id).map_or_else(|| "Section".into(), String::from),
            Sheet::Paper(id) => self.session.model.sheet(id).map_or_else(|| "Sheet".into(), |s| format!("{} - {}", s.number, s.name)),
            Sheet::Schedule(cat) => match schedule::standard(&self.session.model, cat) {
                (Some(_), sc) => sc.name,
                (None, _) => t(SCHEDULES.iter().find(|(c, _)| *c == cat).map_or(cat, |(_, name)| name)).to_string(),
            },
            Sheet::Table(id) => match self.session.model.elements.get(id) {
                Some(Element::Schedule(sc)) => sc.name.clone(),
                Some(Element::PanelSchedule(ps)) => ps.name.clone(),
                Some(Element::RebarDetail(rd)) => rd.name.clone(),
                _ => "Schedule".into(),
            },
            Sheet::Family(..) => self.family_tab_name(sheet),
        }
    }

    /// The view as the title bar names it: `Floor Plan: Level 1`.
    pub(super) fn view_title(&self, sheet: Sheet) -> String {
        let kind = match sheet {
            Sheet::Plan(id) if matches!(self.session.model.elements.get(id), Some(Element::DetailView(_))) => msg!("Callout"),
            Sheet::Plan(_) => "Floor Plan",
            Sheet::Ceiling(_) => "Ceiling Plan",
            Sheet::View3D => "3D View",
            Sheet::Section(id) if matches!(self.session.model.elements.get(id), Some(Element::Elevation(_))) => "Elevation",
            Sheet::Section(id) if matches!(self.session.model.elements.get(id), Some(Element::DetailView(_))) => msg!("Callout"),
            Sheet::Section(_) => "Section",
            Sheet::Paper(_) => "Sheet",
            Sheet::Table(id) if matches!(self.session.model.elements.get(id), Some(Element::PanelSchedule(_))) => "Panel Schedule",
            Sheet::Table(id) if matches!(self.session.model.elements.get(id), Some(Element::RebarDetail(_))) => "Reinforcement Detail",
            Sheet::Schedule(_) | Sheet::Table(_) => "Schedule",
            Sheet::Family(id, view) => {
                return self.family_of(id).map(|ed| format!("{} - {}", ed.title(), editor::views::view_title(view))).unwrap_or_default();
            }
        };
        format!("{}: {}", t(kind), self.view_name(sheet))
    }

    /// The project file's name without its extension, as the title bars show it: `House`. A project never saved has none.
    pub(crate) fn project_file_stem(&self) -> Option<String> {
        let name = self.session.path.as_deref()?.file_stem()?;
        Some(name.to_string_lossy().into_owned())
    }

    /// The whole window, as the system's title bar and the task switcher say it.
    pub(crate) fn window_title(&self, view: &str) -> String {
        let file = self.project_file_stem().map(|f| format!("{f} · ")).unwrap_or_default();
        let star = if self.dirty() { "*" } else { "" };
        format!("{file}{}{star} · {view} · {}BIMCraft", self.session.model.name, self.cowork_title())
    }

    /// What the window's own title bar says: the file, the project and the view, or the project and the view when the file's name
    /// would take the room of either.
    pub(crate) fn bar_title(&self, view: &str, room: f32, ctx: &Context) -> String {
        let with_file = match self.project_file_stem() {
            Some(file) => format!("{file} · {} · {view}", self.session.model.name),
            None => return format!("{} · {view}", self.session.model.name),
        };
        let width = ctx.fonts_mut(|f| f.layout_no_wrap(with_file.clone(), FontId::proportional(12.5), Color32::WHITE)).size().x;
        if width <= room { with_file } else { format!("{} · {view}", self.session.model.name) }
    }

    /// The whole window.
    pub fn show(&mut self, ui: &mut Ui) {
        // No frame to parent a dialog to: a test drives the window this way.
        self.show_with_parent(ui, None);
    }

    /// The whole window, parented to the frame it is drawn in: a file dialog is opened over it.
    pub(super) fn show_with_parent(&mut self, ui: &mut Ui, frame: Option<&eframe::Frame>) {
        let ctx = ui.ctx().clone();
        self.in_frame = true;
        // What `pace` held is for the next frame, which a window with nothing new to say won't run.
        if !self.held.is_empty() {
            ctx.request_repaint();
        }
        if !self.styled {
            style::apply(&ctx);
            self.styled = true;
        }
        if let Some(theme) = self.theme_wanted.take() {
            ctx.set_theme(theme);
        }
        let look = style::Look {
            light_canvas: self.light_canvas,
            compact: self.compact,
            profile: self.profile,
            scheme: self.scheme,
            accent: self.accent,
            panel_colour: self.panel_colour,
            canvas_colour: self.canvas_colour,
            text_colour: self.text_colour,
        };
        style::follow(&ctx, look);
        ribbon::tool_rules(self.tools_hidden.clone(), self.scale, self.editing_tools);
        ribbon::panel_rules(self.panels_hidden.clone(), self.panel_groups());
        // The fonts with the hanzi and the Hangul go behind the window's own whatever language it speaks: content — a floor's
        // name from a Korean file — is not the interface's. Chinese needs its glyphs, which the system may not have: then the
        // window stays in English and says why.
        let hanzi = lang::use_cjk_font(&ctx, self.font_finder);
        if self.lang.is_chinese() && !hanzi {
            self.lang = Lang::English;
            self.status = updates::failed(t(lang::NO_CHINESE_FONT).to_string());
        }
        lang::set(self.lang);
        self.pump(&ctx);
        self.tidy();
        // The schedule rows of the last frame; this frame's drawings fill them again.
        self.schedule_rows.clear();
        self.poll_updates(&ctx);
        self.poll_revit(&ctx);
        self.poll_opening(&ctx);
        self.poll_swap(&ctx);
        self.poll_export(&ctx);
        self.poll_plugins(&ctx);
        self.poll_autosave(&ctx);
        self.fly_frame(&ctx);
        // Technical Standards closes on Escape before any field or list can take the key: the panel never saves on it.
        if self.standards_dialog.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.standards_dialog = None;
        }
        self.keys(&ctx);
        self.family_keys(&ctx);
        self.os_requests(&ctx);
        self.dialog_answered(&ctx);
        self.watch_window(&ctx);
        let view = self.view_title(self.sheet);
        let title = match self.family_title() {
            Some(family) => format!("{family} · BIMCraft"),
            None => self.window_title(&view),
        };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        let documents = self.families.iter().any(|d| d.ed.as_ref().is_some_and(editor::FamilyEditor::unsaved));
        // A host whose guests are in is asked first: closing ends the session for them.
        let others_in = matches!(&self.cowork, Some(cowork::Live::Host(h)) if !h.people().is_empty());
        let held = others_in && self.cowork_quit != Some(true);
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing && held {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.cowork_quit = Some(false);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing && !held && (self.installing() || self.dirty() || documents) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // An update being put in place holds the window: it closes it when it's in. The family documents are asked about
            // first.
            if !self.installing() {
                if documents {
                    self.pending_after_documents(Pending::Close);
                } else {
                    self.pending = Some(Pending::Close);
                }
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && !held && !self.dirty() && !self.installing() && !documents {
            self.retire_autosave();
        }
        if self.home.shown {
            if self.own_bar() {
                self.start_title_bar(ui);
            }
            self.start_page(ui);
            self.drag_and_drop(&ctx);
            self.warning(&ctx);
            self.dialogs(&ctx);
            self.find_window(&ctx);
            self.keep_settings(&ctx);
            if self.own_bar() {
                titlebar::frame(ui);
            }
            self.start_dialogs(&ctx, frame);
            self.in_frame = false;
            return;
        }
        // The view's ground under the cards: what shows in the gaps round them is the view going on beneath.
        ui.painter().rect_filled(ui.max_rect(), 0.0, self.backdrop());
        let app_bar = Frame::new().fill(pal().app_bar).inner_margin(Margin::symmetric(8, 5));
        Panel::top("quick-access").frame(app_bar).show_separator_line(false).show(ui, |ui| {
            // Where the window draws its own title bar, this is it: its ground moves the window, its corner closes it.
            let bar = ui.max_rect().expand2(vec2(8.0, 5.0));
            let own = self.own_bar();
            if own {
                titlebar::drag_area(ui, bar);
            }
            style::on_app_bar(|| self.quick_access(ui, &view));
            if own {
                titlebar::caption_buttons(ui, bar);
            }
        });
        // The ribbon is Rev's: BIMCraft's tools are a palette (`Palette::Tools`), which Rev never shows. A family document (an
        // adaptive family open) has a ribbon, palettes and a view of its own, as Revit's family editor, in either profile.
        let family = self.family_doc();
        let studio = self.profile == style::Profile::Studio && !family;
        if style::rev() || family {
            let card = style::card([true, true, true, false]);
            Panel::top("ribbon")
                .frame(card)
                .show_separator_line(false)
                .show(ui, |ui| if family { self.family_ribbon(ui) } else { self.ribbon(ui) });
        }
        if studio {
            self.studio_top_bar(ui);
        }
        if self.has_update_banner() {
            Panel::top("update").frame(Frame::NONE).show_separator_line(false).show(ui, |ui| self.update_banner(ui));
        }
        if self.has_swap_banner() {
            Panel::top("swap").frame(Frame::NONE).show_separator_line(false).show(ui, |ui| self.swap_banner(ui));
        }
        let status = style::card([true, true, false, true]).inner_margin(Margin::symmetric(10, 2));
        Panel::bottom("status").frame(status).show_separator_line(false).show(ui, |ui| self.status_bar(ui));
        if studio {
            self.studio_bottom_dock(ui);
            self.studio_left_panel(ui);
            self.studio_right_panel(ui);
            CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
                self.studio_central(ui);
            });
        } else {
            self.docks(ui);
            CentralPanel::default().frame(Frame::NONE).show(ui, |ui| {
                if family {
                    self.family_central(ui);
                    return;
                }
                let g = style::gap().max(4);
                let front = self.front;
                // A schedule's table keeps its rows clear of the tabs.
                let table = matches!(self.sheet, Sheet::Schedule(_) | Sheet::Table(_));
                let arranged = self.arrange != dock::Arrange::Tabs;
                if arranged {
                    // Every part is a window of its own with a header: the snapped columns and rows beside, and the tabbed pane in
                    // the middle whose header is the tabs. They are all drawn below, over the views' area.
                    self.tabs_foot = f32::NEG_INFINITY;
                    self.views_rect = ui.available_rect_before_wrap();
                    self.arrange_views();
                } else if style::compact() || table {
                    Panel::top("view-tabs")
                        .frame(Frame::new().inner_margin(Margin { left: g, right: g, top: g, bottom: 4 }))
                        .show_separator_line(false)
                        .show(ui, |ui| {
                            self.view_tabs(ui);
                        });
                    self.tabs_foot = f32::NEG_INFINITY;
                    // The views' area is what the tab bar leaves; columns and cells are counted inside it.
                    self.views_rect = ui.available_rect_before_wrap();
                    self.arrange_views();
                    self.view_pane(ui, front);
                } else {
                    // A drawn view fills the pane, and its tabs float over its top left corner on a card of their own: drawn after
                    // it, so they are over it for the hand too.
                    let pane = ui.available_rect_before_wrap();
                    self.views_rect = pane;
                    ui.scope_builder(UiBuilder::new().max_rect(pane), |ui| self.view_pane(ui, front));
                    let card = style::card([true, false, true, false]).inner_margin(Margin::same(2));
                    // A child that takes no room of the pane's: over the view, not after it.
                    let mut over = ui.new_child(UiBuilder::new().id_salt("view-tabs").max_rect(pane));
                    self.tabs_foot = card.show(&mut over, |ui| self.view_tabs(ui)).response.rect.bottom();
                    self.arrange_views();
                }
                // The palettes dock round the active view: its cell, column or row, or the pane its tab shows.
                self.work = if arranged { self.active_rect() } else { self.pane.with_min_y(self.pane.top().max(self.tabs_foot)) };
                if arranged {
                    // The Options Bar and the navigation bar follow the active cell, not the pane behind it.
                    self.view_rect = self.work;
                }
            });
            self.options_bar(&ctx);
            self.edge_palette(&ctx);
            if self.ribbon_min && self.ribbon_peek {
                self.ribbon_peek(&ctx);
            }
            self.view_windows(&ctx);
        }
        // A row picked in any view is applied once, after every view has drawn: no view keeps the old selection.
        self.apply_pending_pick(&ctx);
        self.palette_windows(&ctx);
        self.drag_and_drop(&ctx);
        self.warning(&ctx);
        self.dialogs(&ctx);
        self.find_window(&ctx);
        // What Edit Tools ticked or cleared, on the ribbon or in the Tools palette.
        for name in ribbon::take_toggled() {
            if !self.tools_hidden.remove(&name) {
                self.tools_hidden.insert(name);
            }
        }
        for key in ribbon::take_toggled_panels() {
            if !self.panels_hidden.remove(&key) {
                self.panels_hidden.insert(key);
            }
        }
        // The panels drawn since the last frame: what the preset editor lists.
        self.panel_keys.extend(ribbon::take_seen_panels());
        self.keep_settings(&ctx);
        self.track_sketch();
        if self.own_bar() {
            titlebar::frame(ui);
        }
        self.start_dialogs(&ctx, frame);
        self.in_frame = false;
    }

    /// The start page's title bar, where the window draws its own: the app bar's colour, the app's name, and the caption buttons.
    pub(super) fn start_title_bar(&mut self, ui: &mut Ui) {
        Panel::top("start-title-bar").frame(Frame::new().fill(pal().app_bar)).exact_size(34.0).show_separator_line(false).show(ui, |ui| {
            let bar = ui.max_rect();
            titlebar::drag_area(ui, bar);
            ui.painter().text(
                bar.left_center() + vec2(14.0, 0.0),
                Align2::LEFT_CENTER,
                "BIMCraft",
                FontId::proportional(12.5),
                pal().app_bar_muted,
            );
            titlebar::caption_buttons(ui, bar);
        });
    }

    /// What the active view is drawn on: paper for a drawing, the desk round a sheet, a schedule's ground.
    pub(super) fn backdrop(&self) -> Color32 {
        match self.sheet {
            Sheet::Paper(_) => pal().desk,
            Sheet::Schedule(_) | Sheet::Table(_) => pal().surface,
            _ => canvas::color(render::PAPER),
        }
    }

    /// Hands the user's orbit key (Settings > Graphics) to every 3D view about to be drawn: a hand with no middle button turns
    /// the view with it and the primary button.
    pub(super) fn give_orbit_modifier(&mut self) {
        let modifier = self.orbit_modifier;
        self.orbit.modifier = modifier;
        if let Some(ed) = self.active_family_mut() {
            ed.orbit.modifier = modifier;
            ed.modeller.nav.modifier = modifier;
        }
    }

    /// A view and its view control bar, as the active view draws it: the bar floating over its foot, or (Compact) under it.
    pub(super) fn view_body(&mut self, ui: &mut Ui) {
        self.give_orbit_modifier();
        let floating = !style::compact();
        if !floating {
            self.view_control_bar(ui);
        }
        // What the floating tabs and view control bar take of the view's height: a tab and a bar each, and a gap round each;
        // in Split and Tile the tabs stand above the views' area, so only the bar floats.
        let cards = if self.arrange == dock::Arrange::Tabs { 2.0 } else { 1.0 };
        self.canvas.room = if floating { cards * (FLOATING_CARD + f32::from(style::gap())) } else { 0.0 };
        self.view_rect = ui.available_rect_before_wrap();
        self.pane = self.view_rect;
        // The plan sets the cursor each frame it shows.
        self.canvas.cursor = None;
        match self.sheet {
            Sheet::Plan(key) | Sheet::Ceiling(key) if self.session.model.plan_level(key).is_some() => self.canvas(ui, key),
            Sheet::Plan(_) | Sheet::Ceiling(_) => {
                ui.centered_and_justified(|ui| ui.label(t("This project has no levels. Add one with the Level tool.")));
            }
            Sheet::View3D => self.view3d(ui),
            Sheet::Section(id) => self.section_view(ui, id),
            Sheet::Paper(id) => self.paper_view(ui, id),
            Sheet::Schedule(_) | Sheet::Table(_) => self.schedule(ui),
            // A family document's views are its own (`family_central`).
            Sheet::Family(..) => {}
        }
        // A schedule let go anywhere while no sheet is open has nowhere to go.
        if ui.input(|i| i.pointer.any_released())
            && egui::DragAndDrop::payload::<crate::browser::DragSchedule>(ui.ctx()).is_some()
            && !self.views.iter().any(|s| matches!(s, Sheet::Paper(_)))
        {
            self.status = Status { text: t("open a sheet to drop a schedule on it").into(), error: true };
        }
        if floating {
            self.view_control_bar(ui);
        }
        self.temp_frame(ui);
        self.edit_group_frame(ui);
    }

    /// Properties (PP): shown, or hidden.
    pub(super) fn toggle_properties(&mut self) {
        let p = dock::Palette::Properties;
        self.show_palette(p, !self.docking.shown(p));
    }

    /// Toggle temporary alignment guides (smart snapping) on or off.
    pub(crate) fn toggle_alignment_guides(&mut self) {
        self.snaps.alignment_guides = !self.snaps.alignment_guides;
        let text = if self.snaps.alignment_guides { t("Alignment guides on") } else { t("Alignment guides off") };
        self.status = Status { text: text.to_string(), error: false };
    }

    /// Follow what the last command removed: the selection, views of levels that are gone, and
    /// the contextual tab once its tool or selection is.
    pub(super) fn tidy(&mut self) {
        // The Options Bar's lengths, rewritten in the project's units when they change.
        let (from, to) = (self.units, self.session.model.units);
        if from != to {
            let fields = [
                &mut self.wall_height,
                &mut self.column_height,
                &mut self.stair_width,
                &mut self.stair_offset,
                &mut self.stair_height,
                &mut self.roof_overhang,
                &mut self.offset,
                &mut self.ceiling_height,
                &mut self.ramp_height,
                &mut self.ramp_width,
                &mut self.shaft_height,
                &mut self.mass_height,
            ];
            for field in fields {
                if let Some(mm) = from.parse(field) {
                    *field = to.field(mm);
                }
            }
            self.units = to;
        }
        let m = &self.session.model;
        // What's selected is the model's elements, and Site's points (by their library ids).
        self.selection.retain(|id| m.elements.contains_key(id) || bimcraft_core::coordinates::Point::of(m, *id).is_some());
        let selected = self.selection.as_slice();
        self.curtain_part = self.curtain_part.filter(|(id, at)| selected == [*id] && self.curtain_laid.of(m, *id).has(*at));
        self.railing_part = self.railing_part.take().filter(|(id, at)| {
            selected == [*id]
                && matches!(m.elements.get(*id), Some(Element::Railing(rl)) if bimcraft_core::railings::parts(m, rl).iter().any(|p| p.at == *at))
        });
        if self.curtain_part.is_none() {
            self.curtain_more.clear();
        }
        // A framing member picked stays while its wall is alone selected and the member is still there.
        self.framing_member =
            self.framing_member.take().filter(|(id, key)| selected == [*id] && framing_members::member(m, *id, key).is_some());
        if matches!(self.tool, Tool::CurtainGrid { wall, .. } | Tool::CurtainSegment { wall } if !m.wall(wall).is_some_and(|w| bimcraft_core::curtain::pattern(m, w).is_some()))
        {
            self.tool = Tool::Modify;
        }
        self.active_option = self.active_option.take().filter(|o| bimcraft_core::phasing::option_exists(m, o));
        let docs: Vec<editor::tabs::DocId> = self.families.iter().map(|d| d.id).collect();
        let exists = |s: &Sheet| match s {
            Sheet::Family(id, _) => docs.contains(id),
            Sheet::Plan(key) | Sheet::Ceiling(key) => m.plan_level(*key).is_some(),
            Sheet::Section(id) => m.section_geometry(*id).is_some(),
            Sheet::Paper(id) => m.sheet(*id).is_some(),
            Sheet::View3D | Sheet::Schedule(_) => true,
            Sheet::Table(id) => {
                matches!(m.elements.get(id), Some(Element::Schedule(_) | Element::PanelSchedule(_) | Element::RebarDetail(_)))
            }
        };
        self.views.retain(exists);
        self.floating.retain(|f| exists(&f.sheet));
        if !exists(&self.sheet) {
            let floated = self.floating.last().map(|f| f.sheet);
            self.sheet = self.views.last().copied().or(floated).unwrap_or(Sheet::Plan(m.levels().first().map_or(0, |(id, _)| *id)));
        }
        let floats = self.floating.iter().any(|f| f.sheet == self.sheet);
        // The tab bar is never empty: the last view floating comes back to it.
        if floats && self.views.is_empty() {
            let sheet = self.sheet;
            self.floating.retain(|f| f.sheet != sheet);
        } else if !floats && !self.views.contains(&self.sheet) {
            self.views.push(self.sheet);
        }
        if !self.floating.iter().any(|f| f.sheet == self.sheet) {
            self.front = self.sheet;
        }
        if !self.views.contains(&self.front) {
            self.front = self.views.last().copied().unwrap_or(self.sheet);
        }
        // A split without a window on an edge, or fewer than two views, is the tabbed view again.
        self.settle_arrange();
        if self.tab == Tab::Context && self.context().is_none() {
            self.tab = self.back;
        }
    }

    /// Whether a dialog, Find or a menu has the keys: the window's shortcuts wait.
    pub(crate) fn keys_taken(&self, ctx: &Context) -> bool {
        self.type_dialog.is_some()
            || self.text_type_dialog.is_some()
            || self.dimension_type_dialog.is_some()
            || self.spot_type_dialog.is_some()
            || self.spot_elevation_type_dialog.is_some()
            || self.level_type_dialog.is_some()
            || self.section_type_dialog.is_some()
            || self.elevation_type_dialog.is_some()
            || self.curtain_editor.is_some()
            || self.railing_editor.is_some()
            || self.go_to_view.is_some()
            || !self.curtain_asking.is_empty()
            || self.grid_type_dialog.is_some()
            || self.dimension_text_dialog.is_some()
            || self.materials_dialog.is_some()
            || self.family_dialog.is_some()
            || self.favorites_dialog.is_some()
            || self.parameter_manager.is_some()
            || self.classification.is_some()
            || self.schedule_dialog.is_some()
            || self.vg_dialog.is_some()
            || self.filters_dialog.is_some()
            || self.templates_dialog.is_some()
            || self.phasing_dialog.is_some()
            || self.display_dialog.is_some()
            || self.background_dialog.is_some()
            || self.view_range_dialog.is_some()
            || self.halftone_dialog.is_some()
            || self.project_info_dialog.is_some()
            || self.project_units.is_some()
            || self.reinforce_dialog.is_some()
            || self.steel_dialog.is_some()
            || self.detail_dialog.is_some()
            || self.line_weights_dialog.is_some()
            || self.coordinates_dialog.as_ref().is_some_and(|d| !d.picking())
            || self.object_styles_dialog.is_some()
            || self.line_styles_dialog.is_some()
            || self.fill_patterns_dialog.as_ref().is_some_and(|d| d.picking.is_none())
            || self.options_dialog.is_some()
            || self.purge_dialog.is_some()
            || self.manage_links.is_some()
            || self.coordination.as_ref().is_some_and(|d| d.visible)
            || self.asset_manager.is_some()
            || self.pdf_page_box.is_some()
            || self.select_by_id.is_some()
            || self.run_script.is_some()
            || self.table_edit.is_some()
            || self.work_plane.as_ref().is_some_and(|d| d.picking.is_none())
            || self.ids_of_selection.is_some()
            || self.selection_filter.is_some()
            || self.settings_page.is_some()
            // New Project's popup takes the keys while it's up: Enter is its default button (Empty Project), and Esc
            // closes it rather than the tool behind it.
            || self.new_project_popup
            || self.plugins_dialog
            || self.plugin_form_open.is_some()
            || self.find.is_some()
            || self.new_schedule.is_some()
            || self.show_shortcuts
            || self.show_snaps
            || self.pending.is_some()
            || self.roof_slope_dialog.is_some()
            || self.autosave.show_recovery
            || self.installing()
            || self.importing()
            || self.report_open()
            || self.export_dialog.as_ref().is_some_and(|d| !d.picking)
            // An open menu takes the keys: Esc closes it, not the tool.
            || egui::Popup::is_any_open(ctx)
    }

    pub(super) fn keys(&mut self, ctx: &Context) {
        // A note being written takes the keys, but for a field's that has them; another tool finishes it.
        if self.note_edit.is_some() {
            if !matches!(self.tool, Tool::Text | Tool::Modify) {
                self.finish_note();
            } else if !ctx.egui_wants_keyboard_input() && self.text_type_dialog.is_none() {
                self.note_keys(ctx);
                return;
            }
        }
        // The Project Browser takes Delete while it is the one last clicked, and its rows are picked; a dialog or a field
        // takes the key first. A palette hidden or behind another tab keeps no focus.
        let browser_visible = !self.family_doc()
            && self.docking.stack_of(crate::dock::Palette::Browser).and_then(|s| s.shown()) == Some(crate::dock::Palette::Browser);
        if !browser_visible || ctx.memory(|m| m.top_modal_layer()).is_some() {
            self.browser_focus = false;
        }
        if ctx.input(|i| i.pointer.any_click()) {
            let inside = ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| self.browser_rect.contains(p));
            self.browser_focus = inside && browser_visible;
        }
        // A dialog takes the keys while it's open, and a family document's tab has its own (`family_keys`).
        if self.keys_taken(ctx) || self.active_family().is_some() {
            return;
        }
        let pressed = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        // Delete reaches the Project Browser before the shortcut cycle: Del is also a shortcut (`cmd.delete`), and a focused
        // widget (a browser row is one) would otherwise keep it from the picked rows. A text field keeps the key first.
        if self.browser_focus
            && !ctx.text_edit_focused()
            && (pressed(Modifiers::NONE, Key::Delete) || pressed(Modifiers::NONE, Key::Backspace))
        {
            self.typed.clear();
            self.browser_delete();
            return;
        }
        // Space in Walls' Outline's Offset field turns a centre-line offset from the inside to the outside, instead of
        // typing a space.
        if self.outline_pending
            && self.outline_side == crate::sketch::OutlineSide::Axis
            && ctx.memory(|m| m.has_focus(egui::Id::new("outline-offset")))
            && pressed(Modifiers::NONE, Key::Space)
        {
            self.outline_flip = !self.outline_flip;
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Text(t) if t.trim().is_empty())));
            return;
        }
        // Space in Pick Walls' Offset field flips the line to the other face of its wall.
        if matches!(self.tool, Tool::SketchPick)
            && ctx.memory(|m| m.has_focus(egui::Id::new("pick-offset")))
            && pressed(Modifiers::NONE, Key::Space)
        {
            self.pick_flip = !self.pick_flip;
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Text(t) if t.trim().is_empty())));
            return;
        }
        // Space in the Offset field flips the side the offset is drawn on, instead of typing a space: the preview and
        // the line the last click makes follow it.
        if self.target().is_some()
            && self.shape().takes_offset()
            && ctx.memory(|m| m.has_focus(egui::Id::new("draw-offset")))
            && pressed(Modifiers::NONE, Key::Space)
        {
            self.drawing.offset_flip = !self.drawing.offset_flip;
            ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Text(t) if t.trim().is_empty())));
            return;
        }
        if ctx.input(|i| i.pointer.any_click()) {
            self.typed.clear();
        }
        let events: Vec<Event> = ctx.input(|i| i.events.clone());
        // A text field keeps its letters, but Save, Save As, Open, New, Find and Settings may be
        // pressed there: they do not take text away.
        if ctx.egui_wants_keyboard_input() {
            self.typed.clear();
            self.global_shortcuts(ctx, &events);
            return;
        }
        // Chords first: an exact match, on the physical key, so Ctrl+D and Ctrl+Shift+D are two
        // different bindings and a Russian layout still gives Ctrl+D. Ctrl is never part of a sequence:
        // a combination runs only when Keyboard Shortcuts assigned it.
        let mut handled: Vec<(Key, Option<Key>, Modifiers)> = Vec::new();
        for event in &events {
            let Event::Key { key, physical_key, pressed: true, repeat: false, modifiers, .. } = event else { continue };
            let physical = physical_key.unwrap_or(*key);
            // While sketching, Ctrl+Z takes back a line; the model's Undo waits for Finish.
            if self.sketch.is_some() && modifiers.command && !modifiers.shift && !modifiers.alt && physical == Key::Z {
                handled.push((*key, *physical_key, *modifiers));
                self.typed.clear();
                self.unsketch();
                continue;
            }
            let chord = shortcuts::KeyChord::from_event(physical, *modifiers);
            if let Some(action) = self.shortcuts.action_for_chord(&chord).cloned() {
                handled.push((*key, *physical_key, *modifiers));
                self.typed.clear();
                // Mid-chain, undo is the chain's: a typed number goes first, as in a field; then the point and the segment
                // built to it, never a step of the model behind it. A chain has no redo.
                if action.as_ref() == "cmd.undo" && self.chain_active() {
                    if self.typed_length.is_empty() && self.drawing.other.is_empty() {
                        self.undo_chain_point();
                    } else {
                        self.clear_typed();
                    }
                    continue;
                }
                if action.as_ref() == "cmd.redo" && self.chain_active() {
                    continue;
                }
                // A whole-selected field in hand takes Delete first: the number goes, not the selection
                // behind it. The field is cleared here, as the contextual keys would, and the event is
                // consumed so no second handler deletes an element.
                if action.as_ref() == "cmd.delete" && self.drawing.selected && modifiers.is_none() && physical == Key::Delete {
                    self.typed_length.clear();
                    self.drawing.selected = false;
                    handled.push((*key, *physical_key, *modifiers));
                    continue;
                }
                self.run_shortcut(ctx, &action);
            }
        }
        consume_key_events(ctx, &handled);

        // Ctrl+A with a reading field in hand selects that field for overwrite, as a text field does: it is taken before
        // the two-letter shortcuts, so it neither waits for a second letter nor reaches the canvas's Select All.
        if self.drawing.armed && self.line_angle_field() && pressed(Modifiers::COMMAND, Key::A) {
            self.drawing.selected = true;
            self.typed.clear();
        }
        // Ctrl+C, Ctrl+X and Ctrl+V: the selection to the clipboard, and back.
        if self.sketch.is_none() {
            self.clipboard_events(ctx);
        }
        if self.orbit.placement_drag_active() && (pressed(Modifiers::SHIFT, Key::Escape) || pressed(Modifiers::NONE, Key::Escape)) {
            self.orbit.cancel_placement_drag();
            self.status = Status::default();
            return;
        }
        // Contextual keys of a tool: Esc, Enter, Tab, Backspace, Space and the arrows are reserved.
        if pressed(Modifiers::NONE, Key::Escape) {
            self.typed.clear();
            // A custom fill pattern picked is brought back, as Underlay Settings' Move or Rotate is stopped.
            if !self.cancel_pattern_pick() && !self.cancel_underlay_edit() {
                self.escape();
            }
        }
        // Enter ends the 3D view's measured chain where it is.
        if self.sheet == Sheet::View3D
            && matches!(self.tool, Tool::Measure(_))
            && self.orbit.chain.len() >= 2
            && self.orbit.chain_done.is_none()
            && pressed(Modifiers::NONE, Key::Enter)
        {
            self.orbit.chain_done = Some(false);
        }
        // Enter confirms Edit Dimension References; else it places a typed length, else builds the wall chain.
        let mut enter = pressed(Modifiers::NONE, Key::Enter);
        // Scale's length is typed in its own popup, which takes its Enter.
        if matches!(self.tool, Tool::Scale(_)) {
            enter = false;
        }
        if enter && let Sheet::Section(view) = self.sheet {
            self.vertical_enter(view);
            enter = false;
        }
        if enter && self.dimension_refs_edit.is_some() {
            self.commit_dimension_refs();
            enter = false;
        }
        if enter && let Some(level) = self.plan_level() {
            match (&self.tool, self.typed_length.is_empty() && self.drawing.other.is_empty()) {
                (&Tool::Rotate { centre, .. }, false) if let Some(angle) = self.typed_angle() => {
                    self.typed_length.clear();
                    self.turn(centre, angle);
                }
                (&Tool::RotateNorth { centre, .. }, false) if let Some(angle) = self.typed_angle() => {
                    self.typed_length.clear();
                    self.rotate_project_north(Some(angle), Some(centre));
                }
                _ if self.picking_pattern_lines() => self.finish_pattern_lines(),
                (Tool::Railing(_), true) => self.finish_railing(level),
                (Tool::Ramp(_), true) => self.finish_ramp_path(level),
                (Tool::Stair(_), true) if self.stair_shape == StairShape::Risers => self.finish_stair_sketch(level),
                (Tool::Stair(_), true) if self.stair_shape != StairShape::Spiral => self.finish_stair_path(level),
                (Tool::Mass(_), true) => self.finish_mass(level),
                (Tool::DetailLine(_), true) => self.finish_detail_line(self.plan_key().unwrap_or(level)),
                (Tool::SketchLine(_), true) if self.shape().open_ended() => self.finish_open_shape(),
                (_, true) => self.finish_wall(),
                (_, false) => self.place_typed(level),
            }
            // A snap override typed was for that point.
            self.snap_once = None;
        }
        // Backspace, read once, goes to the first of these that wants it; with none, it deletes the selection as Delete
        // does, since a Mac's keyboard has no Delete key (its "delete" is Backspace).
        let mut backspace = pressed(Modifiers::NONE, Key::Backspace);
        if backspace && self.drawing.selected {
            // A whole-selected field is cleared by Backspace, not clipped a digit at a time: the number goes and the field
            // catches up with the pointer again.
            self.typed_length.clear();
            self.drawing.selected = false;
            backspace = false;
        } else if backspace && !self.typed_length.is_empty() {
            self.typed_length.pop();
            backspace = false;
        }
        // Backspace in a wall or detail line chain takes its last point back, and the segment built to it, so the model and
        // the chain stay one drawing.
        if backspace && self.typed_length.is_empty() && self.drawing.other.is_empty() && self.chain_active() {
            self.undo_chain_point();
            backspace = false;
        }
        // Backspace while a dimension is being picked takes its last reference out.
        if backspace
            && self.typed_length.is_empty()
            && self.dim_edit.is_none()
            && self.dimension_refs_edit.is_none()
            && let Tool::Dimension(_, refs) = &mut self.tool
        {
            refs.pop();
            backspace = false;
        }
        // A dimension being picked or edited keeps Backspace, as it always has, whatever it did.
        if matches!(self.tool, Tool::Dimension(..)) || self.dim_edit.is_some() || self.dimension_refs_edit.is_some() {
            backspace = false;
        }
        if pressed(Modifiers::NONE, Key::Delete) || backspace {
            // While a field is whole-selected, Delete empties that field rather than deleting the selection.
            if self.drawing.selected {
                self.typed_length.clear();
                self.drawing.selected = false;
            } else if self.browser_focus {
                // With the browser focused, Del takes its picked rows and never the view's selection behind them: on an
                // empty picking it does nothing.
                self.browser_delete();
            } else {
                self.delete();
            }
        }
        // The arrow keys nudge the selection, as Revit's do.
        self.nudge_keys(ctx);
        // consume_key also matches Alt/Shift and key repeats. Only an unmodified downstroke turns a wall,
        // a door or a window, so holding Shift or Space cannot fill the Undo history.
        let plain_space =
            |e: &Event| matches!(e, Event::Key { key: Key::Space, pressed: true, repeat: false, modifiers: Modifiers::NONE, .. });
        // Space on a component or a column taken up again, dragged or alone in the selection: a quarter turn, as Revit's.
        if ctx.input(|i| i.events.iter().any(plain_space)) && self.space_turn() {
            pressed(Modifiers::NONE, Key::Space);
        }
        if matches!(self.tool, Tool::Door | Tool::Window | Tool::Modify)
            && ctx.input(|i| i.events.iter().any(plain_space))
            && self.opening_space()
        {
            pressed(Modifiers::NONE, Key::Space);
        }
        // Space while rotating: on a sheet a quarter turn of the viewport, and the tool stays; elsewhere the next click
        // places the centre, as Revit's Space does.
        let on_sheet = matches!(self.sheet, Sheet::Paper(_));
        let mut turn = None;
        if let Tool::Rotate { place, start, centre } = &mut self.tool {
            if on_sheet {
                if pressed(Modifiers::NONE, Key::Space) {
                    turn = Some((*centre, 90.0));
                } else if pressed(Modifiers::SHIFT, Key::Space) {
                    turn = Some((*centre, -90.0));
                }
            } else if pressed(Modifiers::NONE, Key::Space) {
                *place = true;
                *start = None;
            }
        } else if let Tool::RotateNorth { place, start, .. } = &mut self.tool
            && pressed(Modifiers::NONE, Key::Space)
        {
            *place = true;
            *start = None;
        }
        if let Some((centre, angle)) = turn {
            self.turn_keep(centre, angle);
            // The quarter turn moves the frame: the next click starts its ray afresh.
            if let Tool::Rotate { start, .. } = &mut self.tool {
                *start = None;
            }
        }
        // Space while Walls' Outline follows a centre line: its offset goes from the loop's inside to its outside.
        if self.outline_pending && self.outline_side == crate::sketch::OutlineSide::Axis && pressed(Modifiers::NONE, Key::Space) {
            self.outline_flip = !self.outline_flip;
        }
        // Space while Pick Walls is on: its line goes to the other face of the wall.
        if matches!(self.tool, Tool::SketchPick) && pressed(Modifiers::NONE, Key::Space) {
            self.pick_flip = !self.pick_flip;
        }
        // Space while a Draw tool is on: its Offset goes to the other side, in the preview and in what the click makes.
        if self.target().is_some() && self.shape().takes_offset() && pressed(Modifiers::NONE, Key::Space) {
            self.drawing.offset_flip = !self.drawing.offset_flip;
        }
        // Space steps the Dimension tool's lay: Auto, Aligned, Horizontal, Vertical.
        if let Tool::Dimension(mode, _) = &mut self.tool
            && pressed(Modifiers::NONE, Key::Space)
        {
            *mode = mode.next();
        }
        if matches!(self.tool, Tool::Component | Tool::Fixture(_)) && pressed(Modifiers::NONE, Key::Space) {
            self.component_angle = (self.component_angle + 90.0) % 360.0;
        }
        // F8 is the one function key for the guides. F11 is free: the system may use it for full screen.
        if pressed(Modifiers::NONE, Key::F8) {
            self.toggle_alignment_guides();
        }
        // Q marks the point or edge under the pointer as a temporary snap reference, before the first point too.
        // Q also starts the Quantities sequence (QT): it joins the sequence buffer, so the pin and the
        // shortcut can share the key.
        if pressed(Modifiers::NONE, Key::Q) && matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_)) {
            self.pin_under_cursor();
            self.sequence_letter(ctx, 'Q');
            ctx.request_repaint();
        }
        let typed: String = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    Event::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect()
        });
        // A digit starts a length while a tool is picking its next point, and everything typed
        // after it (feet, inches, fractions, a unit) is the length's until Enter. Letters typed
        // without Ctrl are no shortcut.
        for ch in typed.chars() {
            let listening = self.base().is_some() || self.filleting() || self.rotating();
            // A bearing west of east is negative, so the angle field takes its sign; Rotate always has.
            let negative_angle = self.drawing.field == 1 && self.line_angle_field();
            let sign = ch == '-' && (self.rotating() || negative_angle) && self.typed_length.is_empty();
            if listening && (ch.is_ascii_digit() || ch == '.' || sign || !self.typed_length.is_empty()) {
                // The field `Tab` armed holds what is selected, so the first digit replaces it instead of appending.
                if self.drawing.selected {
                    self.typed_length.clear();
                    self.drawing.selected = false;
                }
                self.drawing.armed = true;
                self.typed_length.push(ch);
            }
        }

        // A sequence is typed on the keyboard's row without Ctrl (W and A for Wall), as Revit's are; a tool taking a
        // typed length keeps the digits and the letters after them, so a length never becomes a sequence.
        let listening = self.base().is_some() || self.filleting() || self.rotating();
        self.sequences(ctx, listening);
        self.sequence_waited(ctx);
    }

    /// The sequence keys typed this frame: one that starts a two- or three-key binding waits for the next, and one that
    /// starts none is dropped. Only Ctrl-free keys come here, so a combination runs solely as Keyboard Shortcuts
    /// assigned it; `listening` is true while a tool takes a typed length, when a digit is the length's and no sequence's.
    pub(super) fn sequences(&mut self, ctx: &Context, listening: bool) {
        let taking = !self.typed_length.is_empty();
        let letters = ctx.input_mut(|i| {
            let events = std::mem::take(&mut i.events);
            let mut out = Vec::new();
            let mut kept = Vec::with_capacity(events.len());
            for event in events {
                let letter = match &event {
                    Event::Key { key, physical_key, pressed: true, repeat: false, modifiers, .. }
                        if !modifiers.ctrl && !modifiers.alt && !modifiers.mac_cmd && !modifiers.command =>
                    {
                        let physical = physical_key.unwrap_or(*key);
                        crate::shortcuts::is_sequence_key(physical).then_some(physical)
                    }
                    _ => None,
                };
                let Some(physical) = letter else {
                    kept.push(event);
                    continue;
                };
                // A digit is a typed length while a tool takes one, and a letter after one is the length's too.
                let digit = physical.name().chars().next().is_some_and(|c| c.is_ascii_digit());
                if taking || (listening && digit) {
                    kept.push(event);
                    continue;
                }
                out.push(physical);
            }
            i.events = kept;
            out
        });
        for physical in letters {
            let Some(letter) = physical.name().chars().next() else { continue };
            self.sequence_letter(ctx, letter);
        }
    }

    /// A sequence key typed: with the one before it, a shortcut; if the two are no binding, the first is dropped and the
    /// second waits in its place. A plain letter that no sequence names does nothing at all.
    pub(super) fn sequence_letter(&mut self, ctx: &Context, letter: char) {
        self.typed.push(letter);
        self.typed_at = ctx.input(|i| i.time);
        loop {
            // A letter that begins no binding is no part of a sequence, and is dropped at once.
            let first_started = self.typed.chars().next().and_then(crate::shortcuts::key_of_char);
            if first_started.is_some_and(|k| !self.shortcuts.sequence_starts_with(k)) {
                self.typed.remove(0);
                continue;
            }
            if self.typed.len() < 2 {
                return;
            }
            if let Some(action) = self.shortcuts.action_for_text(&self.typed) {
                self.typed.clear();
                self.run_shortcut(ctx, &action);
                return;
            }
            // A pair that starts a three-key binding waits for its third letter.
            if self.typed.len() == 2 && self.shortcuts.text_starts_three(&self.typed) {
                return;
            }
            // The first letter began no binding: it is dropped, and the one after it waits in its place.
            self.typed.remove(0);
        }
    }

    /// A letter left waiting for its second is forgotten after [`SEQUENCE_WAIT`], so a stray key never completes a pair
    /// much later.
    pub(super) fn sequence_waited(&mut self, ctx: &Context) {
        if self.typed.is_empty() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let left = SEQUENCE_WAIT - (now - self.typed_at);
        if left > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
            return;
        }
        self.typed.clear();
    }

    /// Runs the action a shortcut names, saying so in the status bar when it has nothing to do here.
    pub(super) fn run_shortcut(&mut self, ctx: &Context, action: &shortcuts::ActionId) {
        if !self.execute_action(ctx, action) {
            self.status = Status { text: t("That shortcut has nothing to do here").to_string(), error: true };
        }
    }

    /// The arrow keys move what Modify has selected a step across the view, as Revit's nudge does: right, left, up or down on
    /// screen in a plan however it is turned, along its line or up in a section or an elevation. A step is [`NUDGE_PX`] pixels
    /// at the view's zoom ([`nudge_step`]), and Shift makes it ten. Each press is one Move, so Undo takes them back one by one,
    /// and Move's rules hold: doors and windows slide along their walls, joined walls stretch, pinned elements stay.
    pub(super) fn nudge_keys(&mut self, ctx: &Context) {
        if !matches!(self.tool, Tool::Modify) || self.selection.is_empty() || self.sketch.is_some() {
            return;
        }
        let key = match self.sheet {
            Sheet::Plan(k) | Sheet::Ceiling(k) | Sheet::Section(k) => k,
            _ => return,
        };
        let Some(view) = self.canvas.view(key) else { return };
        // Steps right and up on screen. Shift's first: a plain arrow's pattern matches one pressed with Shift too.
        let mut steps = P2(0.0, 0.0);
        for (k, dir) in [
            (Key::ArrowRight, P2(1.0, 0.0)),
            (Key::ArrowLeft, P2(-1.0, 0.0)),
            (Key::ArrowUp, P2(0.0, 1.0)),
            (Key::ArrowDown, P2(0.0, -1.0)),
        ] {
            for (m, n) in [(Modifiers::SHIFT, 10.0), (Modifiers::NONE, 1.0)] {
                let count = ctx.input_mut(|i| i.count_and_consume_key(m, k));
                steps = steps + dir * (n * count as f64);
            }
        }
        if steps.length() == 0.0 {
            return;
        }
        // Screen right and up as the model's directions: a plan oriented to true north is turned on screen.
        let o = view.mm((0.0, 0.0));
        let (right, up) = ((view.mm((1.0, 0.0)) - o).unit(), (view.mm((0.0, -1.0)) - o).unit());
        let by = (right * steps.0 + up * steps.1) * nudge_step(view.scale);
        if !by.is_finite() {
            return;
        }
        let by = [(by.0 * 1e3).round() / 1e3 + 0.0, (by.1 * 1e3).round() / 1e3 + 0.0];
        let ids = self.selection.clone();
        match self.sheet {
            Sheet::Section(view) => self.run("move", json!({"view": view, "ids": ids, "by": by})),
            _ => self.run("move", json!({"ids": ids, "by": by})),
        };
    }

    /// The shortcuts a text field leaves alone: Save, Save As, Open, New, Find, Settings, Export PDF and Properties.
    pub(super) fn global_shortcuts(&mut self, ctx: &Context, events: &[Event]) {
        const ALLOWED: &[&str] = &[
            "cmd.save",
            "ui.file.save_as",
            "cmd.open",
            "cmd.new",
            "ui.find",
            "ui.settings",
            "ui.settings.shortcuts",
            "ui.file.export_pdf",
            "ui.palette.properties",
        ];
        let mut handled: Vec<(Key, Option<Key>, Modifiers)> = Vec::new();
        for event in events {
            let Event::Key { key, physical_key, pressed: true, repeat: false, modifiers, .. } = event else { continue };
            let physical = physical_key.unwrap_or(*key);
            let chord = shortcuts::KeyChord::from_event(physical, *modifiers);
            let Some(action) = self.shortcuts.action_for_chord(&chord).cloned() else { continue };
            if !ALLOWED.contains(&action.as_ref()) {
                continue;
            }
            handled.push((*key, *physical_key, *modifiers));
            self.typed.clear();
            self.execute_action(ctx, &action);
        }
        consume_key_events(ctx, &handled);
    }

    /// Revit's two-key shortcuts, kept for the family document and for tests. The window's own
    /// input path reads physical keys in [`BimApp::keys`].
    #[cfg(test)]
    pub(super) fn shortcut(&mut self) -> bool {
        let Some(action) = self.shortcuts.action_for_text(&self.typed) else { return false };
        let ctx = Context::default();
        self.execute_action(&ctx, &action)
    }

    /// The snaps in force for the next point picked: Manage > Snaps, unless a shortcut (SE, SM, SI,
    /// SC, SP, SN, SO) has overridden them for it.
    pub(crate) fn snaps_now(&self) -> Snaps {
        match self.snap_once {
            Some(Once::Only(kind)) => Snaps::only(kind),
            Some(Once::Off) => Snaps::none(),
            None => self.snaps,
        }
    }

    /// What the status bar says of a snap override waiting for the next point.
    pub(super) fn snap_note(&self) -> Option<String> {
        match self.snap_once? {
            Once::Only(kind) => Some(tf("Snap: {} (next point)", &[t(kind.name())])),
            Once::Off => Some(t("Snaps off (next point)").to_string()),
        }
    }

    /// Create Similar (CS): the tool that makes what's selected, one element, with its type picked.
    pub(super) fn create_similar(&mut self) {
        let m = Arc::clone(&self.session.model);
        let picked = match self.selection.as_slice() {
            &[id] => m.elements.get(id).map(|e| (id, e)),
            _ => None,
        };
        let tool = match picked.map(|(_, e)| e) {
            Some(Element::Wall(_)) => Tool::Wall(Vec::new()),
            Some(Element::Door(_)) => Tool::Door,
            Some(Element::Window(_)) => Tool::Window,
            Some(Element::Floor(_)) => Tool::Floor,
            Some(Element::Ceiling(_)) => Tool::Ceiling,
            Some(Element::Shaft(_)) => Tool::Shaft(None),
            Some(Element::Mass(_)) => Tool::Mass(Vec::new()),
            Some(Element::Roof(r)) if r.extrusion.is_some() => Tool::ExtrusionRoof(Vec::new()),
            Some(Element::Roof(_)) => Tool::Roof,
            Some(Element::Column(_)) => Tool::Column,
            Some(Element::StructuralColumn(_)) => Tool::Stand("structuralcolumn"),
            Some(Element::Footing(_)) => Tool::Stand("footing"),
            Some(e) if e.run().is_some() => Tool::Run(e.category(), None),
            Some(Element::Component(c)) => {
                self.component = Some((c.family.clone(), c.type_name.clone()));
                Tool::Component
            }
            Some(Element::Stair(_)) => Tool::Stair(Vec::new()),
            Some(Element::Ramp(_)) => Tool::Ramp(Vec::new()),
            Some(Element::Railing(_)) => Tool::Railing(Vec::new()),
            Some(Element::Room(_)) => Tool::Room,
            Some(Element::RoomSeparator(_)) => Tool::RoomSeparator(None),
            Some(Element::Level(_)) => Tool::Level,
            Some(Element::Grid(_)) => Tool::Grid(None),
            Some(Element::RefPlane(_)) => Tool::ReferencePlane(None),
            Some(Element::Dimension(d)) => match d.kind {
                DimKind::Aligned => Tool::Dimension(DimMode::Aligned, Vec::new()),
                DimKind::Linear if d.orient == Some(bimcraft_core::model::Orient::Vertical) => {
                    Tool::Dimension(DimMode::Vertical, Vec::new())
                }
                DimKind::Linear => Tool::Dimension(DimMode::Horizontal, Vec::new()),
                DimKind::Angular => Tool::Angular(Vec::new()),
                k @ (DimKind::Radial | DimKind::Diameter | DimKind::ArcLength) => Tool::Round(k, Vec::new()),
            },
            Some(Element::Text(_)) => Tool::Text,
            Some(Element::DetailLine(l)) => {
                self.line_style.clone_from(&l.style);
                Tool::DetailLine(Vec::new())
            }
            Some(Element::Spot(sp)) if sp.slope => Tool::SpotSlope,
            Some(Element::Spot(sp)) if sp.coordinate => Tool::SpotCoordinate(None),
            Some(Element::Spot(_)) => Tool::Spot,
            Some(Element::NorthArrow(_)) => Tool::NorthArrow,
            Some(Element::Tag(_)) => Tool::Tag,
            Some(Element::Section(_)) => Tool::Section(None),
            Some(Element::Elevation(_)) => Tool::Elevation,
            // Nothing, several, or a sheet's viewport: nothing to place one like.
            _ => {
                self.status = Status { text: t("select one element to create one like it first").into(), error: true };
                return;
            }
        };
        if let Some((id, e)) = picked
            && let Some(name) = element_json(&m, id)["type"].as_str()
        {
            self.types.insert(e.category(), name.to_string());
        }
        self.set_tool(tool);
        // A structural floor's likeness is structural.
        self.floor_structural = matches!(picked.map(|(_, e)| e), Some(Element::Floor(f)) if f.structural);
    }

    /// SA retains the visible-in-view scope; the menus also offer the entire project.
    pub(super) fn select_all_instances(&mut self) {
        if !self
            .selection
            .iter()
            .filter_map(|id| self.session.model.elements.get(*id))
            .any(|e| bimcraft_core::selection::instance_type(e).is_some())
        {
            self.status = Status { text: t("select an element that has a type first").into(), error: true };
            return;
        }
        self.select_instances(json!({"ids": self.selection}), context::InstanceScope::View);
    }

    /// Both menus query the same core matching logic. View candidates come from the
    /// active view, including temporary visibility; the project scope omits that limit.
    pub(super) fn select_instances(&mut self, mut params: Value, scope: context::InstanceScope) {
        if scope == context::InstanceScope::View {
            // The linked view model may draw linked ids; project selection contains only local instances.
            params["within"] =
                json!(self.shown().into_iter().filter(|id| self.session.model.elements.contains_key(id)).collect::<Vec<_>>());
        }
        if let Some(reply) = self.run("select_instances", params) {
            let found = reply["ids"].as_array().map(|ids| ids.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
            self.pick_up(found, Modifiers::NONE);
        }
    }

    /// Match Properties (MA): with one element selected, its type is the one the next element drawn
    /// of its category takes; with several, the `match_properties` command gives the first one's type
    /// to the others of its category.
    pub(crate) fn match_properties(&mut self) {
        let Some(&first) = self.selection.first() else {
            self.status = Status { text: t("Select an element first to match its properties").into(), error: true };
            return;
        };
        let src = element_json(&self.session.model, first);
        let Some(typ) = src["type"].as_str().filter(|t| !t.is_empty()) else {
            self.status = Status { text: t("The selected element has no type to match").into(), error: true };
            return;
        };
        if self.selection.len() == 1 {
            if let Some(el) = self.session.model.elements.get(first) {
                self.types.insert(el.category(), typ.to_string());
            }
            if let Some(f) = src["family"].as_str() {
                self.component = Some((f.to_string(), typ.to_string()));
            }
            self.status = Status {
                text: tf("Match Properties: source type '{}' selected. Select target elements and press MA again.", &[typ]),
                error: false,
            };
        } else if let Some(r) = self.run("match_properties", json!({"from": first, "ids": &self.selection[1..]})) {
            let n = r["modified"].as_array().map_or(0, Vec::len);
            self.status =
                Status { text: tf("Matched properties: applied type '{}' to {} element(s)", &[typ, &n.to_string()]), error: false };
        }
    }

    /// What the open view shows: what a plan draws, in its view range and crop region; what a
    /// section or an elevation cuts and what its picture shows past its line; in 3D, the whole
    /// model but for what is hidden. Nothing on a sheet or in a schedule has a type to select.
    pub(super) fn shown(&mut self) -> BTreeSet<Id> {
        let m = self.view_model();
        let owners = |d: render::Drawing| d.owners.into_iter().flatten().collect::<BTreeSet<Id>>();
        // Fitted at any size: what a view shows doesn't depend on it.
        let (w, h) = (1600, 1000);
        match self.sheet {
            Sheet::Plan(level) => owners(render::plan(&m, level, w, h)),
            Sheet::Ceiling(level) => owners(render::ceiling_plan(&m, level, w, h)),
            Sheet::Section(id) => {
                let view = render::section_fit(&m, id, w, h);
                // ponytail: the picture leaves out what's hidden behind something nearer; test the
                // solids against the view's extent if SA should find those too.
                let seen = render::section_picture(&m, id, view, &[]).map(|i| i.shows()).unwrap_or_default();
                owners(render::section(&m, id, view)).into_iter().chain(seen).collect()
            }
            // The whole model, but for what the 3D view open hides.
            Sheet::View3D => {
                let look = bimcraft_core::graphics::Look::of_3d_view(&m, self.active_3d());
                m.elements.keys().copied().filter(|id| look.shows(*id)).collect()
            }
            Sheet::Paper(_) | Sheet::Schedule(_) | Sheet::Table(_) | Sheet::Family(..) => BTreeSet::new(),
        }
    }

    /// The material the Paint tool lays: the one picked while the library has it, else the library's first.
    pub(crate) fn painting(&self) -> Option<String> {
        let m = &self.session.model;
        Some(self.paint_material.clone()).filter(|n| m.materials.contains_key(n)).or_else(|| m.materials.keys().next().cloned())
    }

    pub(crate) fn set_tool(&mut self, mut tool: Tool) {
        if tool == Tool::NorthArrow && self.plan_key().is_none() {
            self.status = Status { text: t("Open a plan to place a north arrow").into(), error: true };
            return;
        }
        if tool != Tool::Modify {
            self.cancel_roof_edge_edit();
        }
        self.rehost = None;
        self.adaptive_clicks.clear();
        if !matches!(tool, Tool::Paste | Tool::PickLevel) {
            self.pasting = None;
        }
        self.note_arrow = None;
        // Another tool takes the Options Bar: Walls' Outline's own closes, putting no outline in the sketch. The Modify
        // arrow is the one Walls' Outline itself uses, so choosing it leaves the mode on.
        self.sketch_line_chain = None;
        if tool != Tool::Modify {
            self.leave_walls_outline();
        }
        // Trim/Extend to Corner with two lines or walls selected (or picked, sketching) joins them at once, keeping the
        // parts toward their middles; with any other selection it asks for the picks.
        if tool == Tool::Trim(None) && self.corner_selected() {
            return;
        }
        // Paint works in the 3D view: open it, as the tool asks.
        if matches!(tool, Tool::Paint | Tool::Unpaint) && self.sheet != Sheet::View3D {
            self.open_sheet(Sheet::View3D);
        }
        // Scale asks first whether there's anything here it takes, and then how.
        if let Tool::Scale(_) = tool {
            if let Some(why) = self.scale_refused() {
                self.status = Status { text: why, error: true };
                return;
            }
            tool = Tool::Scale(scale::Step::Choose);
            (self.scaling.error, self.scaling.focused) = (None, false);
        }
        // Move, Copy, Rotate, Scale and Mirror take the selection; Align, Trim, Split and Offset pick walls, Demolish anything.
        let edits =
            matches!(tool, Tool::PickNewHost | Tool::Move(_) | Tool::Copy(_) | Tool::Rotate { .. } | Tool::Scale(_) | Tool::Mirror { .. });
        let picks = matches!(
            tool,
            Tool::Align(_)
                | Tool::Trim(_)
                | Tool::TrimTo { .. }
                | Tool::Vertex { .. }
                | Tool::Split
                | Tool::Offset
                | Tool::Demolish
                | Tool::Linework
        );
        if edits && self.selection.is_empty() {
            self.status = Status { text: t("select what to move, copy, rotate or mirror first").into(), error: true };
            return;
        }
        // On a sheet, Rotate turns its viewports and notes, not the model behind it.
        if matches!(tool, Tool::Rotate { .. })
            && let Sheet::Paper(sheet) = self.sheet
        {
            // A viewport is never copied: a Copy left on from a plan has nothing to do here.
            self.rotate_copy = false;
            let m = &self.session.model;
            let ok = self.selection.iter().all(|id| match m.elements.get(*id) {
                Some(Element::Viewport(v)) => m.same(v.sheet, sheet),
                Some(Element::Text(n)) => m.same(n.view, sheet),
                _ => false,
            });
            if !ok {
                self.status = Status { text: t("select what to move, copy, rotate or mirror first").into(), error: true };
                return;
            }
        }
        if tool == Tool::Attach && self.selected_attachable().is_empty() {
            self.status = Status { text: t("select the walls or columns to attach first").into(), error: true };
            return;
        }
        if matches!(tool, Tool::SlopeArrow(_)) && self.selected_floor().is_none() {
            self.status = Status { text: t("select the floor to slope first").into(), error: true };
            return;
        }
        if matches!(tool, Tool::ModifySubElements | Tool::AddPoint | Tool::AddSplitLine(_)) && self.selected_shapeable().is_none() {
            self.status = Status { text: t("select the floor or flat roof to shape first").into(), error: true };
            return;
        }
        // Modify Sub Elements starts with nothing of the shape picked, its Elevation blank until something is.
        if tool == Tool::ModifySubElements && self.tool != Tool::ModifySubElements {
            self.shape_picked.clear();
            self.shape_z.clear();
        }
        if let Tool::Rotate { centre, .. } = &mut tool
            && let Some(middle) = self.middle()
        {
            *centre = middle;
        }
        if let Tool::RotateNorth { centre, .. } = &mut tool {
            let b = self.session.model.coordinates.base;
            *centre = P2(b[0], b[1]);
        }
        if tool == Tool::Level {
            let top = self.session.model.levels().last().map_or(0.0, |(_, l)| l.elevation);
            self.new_level = (self.session.model.field(top + 3000.0), String::new());
        }
        let shaping = matches!(tool, Tool::SlopeArrow(_) | Tool::ModifySubElements | Tool::AddPoint | Tool::AddSplitLine(_));
        let placing_grid = matches!(tool, Tool::CurtainGrid { .. } | Tool::CurtainSegment { .. });
        if tool != Tool::Modify && tool != Tool::Attach && tool != Tool::GableEdge && !shaping && !edits && !placing_grid {
            self.selection.clear();
        }
        if tool != Tool::Modify && !picks {
            self.raise_context();
        }
        self.typed.clear();
        self.clear_typed();
        // Insulation and Revision Cloud are the Detail Line tool's; the lines Fillet Arc and Trim/Extend have picked were
        // picked for them, and are not for the tool that comes next. A tool picked anew (Detail Line itself included)
        // leaves its cloud/insulation behind; its own button sets them again after this.
        (self.drawing.insulation, self.drawing.cloud) = (None, None);
        self.forget_picks();
        // The Floor tool makes structural floors only when the Structure tab asks (`structural_floor`).
        self.floor_structural = false;
        if let Tool::Run(category, _) = &tool {
            self.keep_run_options(category);
        }
        if !matches!(tool, Tool::Measure(_)) {
            self.measured = None;
            (self.orbit.chain, self.orbit.chain_done) = (Vec::new(), None);
        }
        self.snap_once = None;
        self.door_flip_hand = false;
        self.window_flip_facing = false;
        self.tool = tool;
        // Floor, Ceiling, Roof and Shaft sketch their outline at once, as Revit's do (Walls' Outline puts the walls' in a
        // floor's sketch); Properties does not take the place of the contour.
        if matches!(self.tool, Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Shaft(_))
            && self.sketch.is_none()
            && matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_))
            && let Some(level) = self.plan_level()
        {
            let target = match &self.tool {
                Tool::Floor => crate::contour::ContourTarget::Floor { level },
                Tool::Ceiling => crate::contour::ContourTarget::Ceiling { level },
                Tool::Roof => crate::contour::ContourTarget::Roof { level },
                _ => crate::contour::ContourTarget::Shaft { level },
            };
            self.begin_contour(target);
            return;
        }
        // In the 3D view the tools that sketch an outline sketch it on the work plane at once.
        if self.sheet == Sheet::View3D
            && self.sketch.is_none()
            && matches!(self.tool, Tool::Floor | Tool::Ceiling | Tool::Roof | Tool::Shaft(_))
        {
            self.sketch_on_work_plane();
        }
    }

    /// The walls among the selection.
    pub(super) fn selected_walls(&self) -> Vec<Id> {
        self.selection.iter().copied().filter(|id| self.session.model.wall(*id).is_some()).collect()
    }

    /// A click of Trim/Extend to Corner or Trim/Extend Single or Multiple Elements on `hovered`, at plan point `at` (the side kept),
    /// in a plan or the 3D view alike.
    pub(crate) fn trim_click(&mut self, hovered: Option<Id>, at: P2) {
        match (self.tool.clone(), hovered) {
            (Tool::Trim(None), Some(a)) => self.tool = Tool::Trim(Some((a, at))),
            (Tool::Trim(Some((a, keep))), Some(b)) if b != a => {
                self.run("corner", json!({"ids": [a, b], "keep": [[keep.0, keep.1], [at.0, at.1]]}));
                self.tool = Tool::Trim(None);
            }
            (Tool::TrimTo { boundary: None, many }, Some(b)) => self.tool = Tool::TrimTo { boundary: Some(b), many },
            (Tool::TrimTo { boundary: Some(b), many }, Some(id)) if id != b => {
                self.run("trim_extend", json!({"boundary": b, "ids": [id], "keep": [[at.0, at.1]]}));
                if !many {
                    self.tool = Tool::TrimTo { boundary: None, many };
                }
            }
            _ => {}
        }
    }

    /// What's selected that Attach Top/Base takes: the walls and columns.
    pub(crate) fn selected_attachable(&self) -> Vec<Id> {
        let m = &self.session.model;
        let can = |id: &Id| matches!(m.elements.get(*id), Some(Element::Wall(_) | Element::Column(_) | Element::StructuralColumn(_)));
        self.selection.iter().copied().filter(can).collect()
    }

    /// Attach Top/Base's pick, in a plan or the 3D view: the selected walls and columns onto roof or floor `id`, then Modify, them
    /// still selected.
    pub(crate) fn attach_to(&mut self, id: Id) {
        let field = if self.attach_base { "attach_base" } else { "attach_top" };
        let mut p = json!({"ids": self.selected_attachable()});
        p[field] = json!(id);
        if self.run("modify", p).is_some() {
            self.tool = Tool::Modify;
        }
    }

    /// The roof selected, when one roof is all that is.
    pub(crate) fn selected_roof(&self) -> Option<Id> {
        match self.selection.as_slice() {
            &[id] if matches!(self.session.model.elements.get(id), Some(Element::Roof(_))) => Some(id),
            _ => None,
        }
    }

    /// Shape Editing's own tools for floor or flat roof `id`: small, two by two as the Modify panel's are, so the panels
    /// after them keep their room.
    pub(super) fn shape_tools(&mut self, ui: &mut egui::Ui, id: Id) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                let tip =
                    msg!("Modify Sub Elements: select a point, a corner or an edge of the top, then type its height on the Options Bar or its label");
                let active = self.tool == Tool::ModifySubElements;
                if small_button(ui, Icon::ModifySubElements, "Modify Sub Elements", active, tip).clicked() {
                    self.set_tool(Tool::ModifySubElements);
                }
                let tip = msg!("Add Point: click on the top to raise or lower it there to the Options Bar's elevation");
                if small_button(ui, Icon::AddPoint, "Add Point", self.tool == Tool::AddPoint, tip).clicked() {
                    self.set_tool(Tool::AddPoint);
                }
                // Convert Lines, as Revit's: on while Modify Sub Elements has folding lines selected.
                let tip = msg!("Convert Lines: make the selected folding lines split lines, so the top keeps folding along them");
                let can = self.tool == Tool::ModifySubElements && !self.shape_picked_folds().is_empty();
                if ui.add_enabled_ui(can, |ui| small_button(ui, Icon::ConvertLines, msg!("Convert Lines"), false, tip)).inner.clicked() {
                    self.shape_convert_lines();
                }
            });
            ui.horizontal(|ui| {
                let tip = msg!("Add Split Line: click two points; the top folds along the line between them");
                let active = matches!(self.tool, Tool::AddSplitLine(_));
                if small_button(ui, Icon::AddSplitLine, "Add Split Line", active, tip).clicked() {
                    self.set_tool(Tool::AddSplitLine(None));
                }
                let tip = msg!("Reset Shape: take the points and split lines off, the top flat again");
                if small_button(ui, Icon::ResetShape, "Reset Shape", false, tip).clicked() {
                    self.run("reset_shape", serde_json::json!({"id": id}));
                    self.tool = Tool::Modify;
                }
            });
        });
    }

    /// Shape Editing's Elevation Base on the Options Bar, as Revit's: what its elevations count from.
    pub(super) fn elevation_base(&mut self, ui: &mut Ui) {
        let l = ui.label(t("Elevation Base:"));
        let now = self.shape_base;
        egui::ComboBox::from_id_salt("shape-elevation-base")
            .selected_text(t(now.name()))
            .show_ui(ui, |ui| {
                for b in crate::shape::Base::ALL {
                    ui.selectable_value(&mut self.shape_base, b, t(b.name()));
                }
            })
            .response
            .labelled_by(l.id);
        if self.shape_base != now {
            self.shape_refresh();
        }
    }

    /// What Shape Editing works on, when it's all that's selected: a floor, or a flat roof by footprint.
    pub(crate) fn selected_shapeable(&self) -> Option<Id> {
        match self.selection.as_slice() {
            &[id] if self.session.model.shapeable(id).is_ok() => Some(id),
            _ => None,
        }
    }

    /// The floor selected, when one floor is all that is.
    pub(crate) fn selected_floor(&self) -> Option<Id> {
        match self.selection.as_slice() {
            &[id] if matches!(self.session.model.elements.get(id), Some(Element::Floor(_))) => Some(id),
            _ => None,
        }
    }
}
