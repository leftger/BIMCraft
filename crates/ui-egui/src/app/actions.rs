#[allow(unused_imports)]
use super::*;

impl BimApp {
    /// While placing a swinging door Space changes only its pending hand; while placing a window it changes the
    /// pending face. With one door selected, step through the four Opens tiles in order with the same instance edit
    /// as a tile click.
    pub(super) fn opening_space(&mut self) -> bool {
        match self.tool {
            Tool::Door if self.plan_level().is_some() => {
                if !self.picked_door_swings() {
                    return false;
                }
                self.door_flip_hand = !self.door_flip_hand;
            }
            Tool::Window if self.plan_level().is_some() => self.window_flip_facing = !self.window_flip_facing,
            Tool::Modify if self.sketch.is_none() => {
                let ids = self.flippable();
                if ids.is_empty() {
                    return false;
                }
                self.run("flip", json!({"ids": ids, "cycle": "auto"}));
            }
            _ => return false,
        }
        true
    }

    /// Whether the Door tool's picked type is a swing door, whose hinge Space can turn.
    pub(super) fn picked_door_swings(&self) -> bool {
        let (family, ty) = self.opening_pick("door");
        ty.as_deref().is_some_and(|t| self.session.model.door_flips(family.as_deref(), t).hand)
    }

    /// Whether every selected element is an opening that Space can turn, so the status can say what Space does.
    pub(super) fn selection_flips(&self) -> bool {
        let m = &self.session.model;
        !self.selection.is_empty()
            && self.selection.iter().all(|id| m.elements.get(*id).and_then(|e| m.opening_flips(e)).is_some_and(|flips| flips.any()))
    }

    /// Whether the selection is only doors with no Opens positions, so Space has no swing to turn.
    pub(super) fn selection_has_no_swing(&self) -> bool {
        let m = &self.session.model;
        !self.selection.is_empty()
            && self
                .selection
                .iter()
                .all(|id| matches!(m.elements.get(*id), Some(Element::Door(o)) if !m.door_flips(o.family.as_deref(), &o.type_name).any()))
    }

    /// The selected elements Space and Flip turn over: walls, stairs, and doors and windows whose type flips.
    pub(super) fn flippable(&self) -> Vec<Id> {
        let m = &self.session.model;
        self.selection
            .iter()
            .copied()
            .filter(|id| {
                m.wall(*id).is_some()
                    || matches!(m.elements.get(*id), Some(Element::Stair(_) | Element::Ramp(_)))
                    || m.elements.get(*id).and_then(|e| m.opening_flips(e)).is_some_and(|flips| flips.any())
            })
            .collect()
    }

    /// Space in Modify on a selection with nothing to flip: a quarter turn counter-clockwise, as Revit's Space gives a component
    /// taken up again. While the selection is dragged it turns as it goes, about the one element's own point (a component's or
    /// a column's), else about the point it was taken by, and the drag goes on with it turned. Not dragged, one component or
    /// column selected turns about its own point. Whether it turned: else Space is left to the flips.
    pub(super) fn space_turn(&mut self) -> bool {
        if self.tool != Tool::Modify
            || self.selection.is_empty()
            || self.sketch.is_some()
            || !matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_))
            || !self.flippable().is_empty()
        {
            return false;
        }
        let m = &self.session.model;
        let own = match self.selection.as_slice() {
            &[id] => match m.elements.get(id) {
                Some(Element::Component(c)) if c.adaptive.is_none() => Some(c.at),
                Some(Element::Column(c)) => Some(c.at),
                _ => None,
            },
            _ => None,
        };
        let Some(about) = own.or_else(|| self.canvas.moving_from()) else { return false };
        let ids = self.selection.clone();
        self.run("rotate", json!({"ids": ids, "about": [about.0, about.1], "angle": 90.0})).is_some()
    }

    /// The selected walls, stairs and openings turned over, in one Undo step: Revit's flip arrows, or Space. Stairs selected climb
    /// the other way.
    pub(super) fn flip(&mut self) {
        let ids = self.flippable();
        if !ids.is_empty() {
            self.run("flip", json!({"ids": ids, "cycle": "auto"}));
        }
    }

    /// The stairs in the selection.
    pub(super) fn selected_stairs(&self) -> Vec<Id> {
        let m = &self.session.model;
        self.selection.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::Stair(_)))).collect()
    }

    /// Code Check (CK) of stair `id`: the rules it breaks in a window, or that it meets them all.
    pub(super) fn code_check(&mut self, id: Id) {
        let m = &self.session.model;
        let outside = matches!(m.elements.get(id), Some(Element::Stair(st)) if !bimcraft_core::codes::stair_findings(m, st).is_empty());
        if outside {
            self.code_findings = Some(id);
        } else {
            self.status = Status { text: t("This stair meets every rule of the project's building code.").to_string(), error: false };
        }
    }

    /// The middle of what's selected: where Rotate turns it about until told otherwise.
    pub(super) fn middle(&self) -> Option<P2> {
        let m = &self.session.model;
        let mut pts = Vec::new();
        for id in &self.selection {
            match m.elements.get(id) {
                Some(Element::Wall(w)) => pts.extend([w.start, w.end]),
                Some(Element::Grid(g)) => pts.extend([g.start, g.end]),
                Some(Element::Floor(f)) => pts.extend(&f.boundary),
                Some(Element::Room(r)) => pts.push(r.point),
                Some(Element::Door(_) | Element::Window(_)) => pts.extend(m.anchor(*id)),
                Some(Element::Dimension(d)) => pts.push(d.at),
                Some(Element::Section(v) | Element::Elevation(v)) => pts.extend([v.start, v.end]),
                Some(Element::Tag(t)) => pts.extend(m.anchor(t.host).map(|a| a + t.offset)),
                Some(Element::Column(c)) => pts.push(c.at),
                Some(Element::Component(c)) => pts.push(c.at),
                Some(e @ (Element::Stair(_) | Element::Ramp(_))) => {
                    pts.extend(stairs::layout(m, e).into_iter().flat_map(|l| l.walk.into_iter().map(|(p, _)| p)));
                }
                Some(Element::Railing(rl)) => pts.extend(stairs::railing(m, rl).into_iter().map(|(p, _)| p)),
                Some(Element::Roof(r)) => pts.extend(&r.boundary),
                // A camera stands on the plan at its eye: turning it turns it about that point unless Place Centre says otherwise.
                Some(Element::View3D(v)) => pts.extend(v.camera.map(|c| P2(c.eye[0], c.eye[1]))),
                // On a sheet, a viewport and a note turn about their own places, in paper mm.
                Some(Element::Viewport(v)) if matches!(self.sheet, Sheet::Paper(s) if m.same(v.sheet, s)) => pts.push(v.at),
                Some(Element::Text(n)) if matches!(self.sheet, Sheet::Paper(s) if m.same(n.view, s)) => pts.push(n.at),
                _ => {}
            }
        }
        let first = *pts.first()?;
        let (lo, hi) = pts.iter().fold((first, first), |(lo, hi), p| (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1))));
        Some(P2((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0))
    }

    /// The point the tool measures its next one from, while it has one.
    /// Rotate or Rotate Project North waiting for its angle (not its centre): digits typed over the view are the angle.
    pub(crate) fn rotating(&self) -> bool {
        matches!(self.tool, Tool::Rotate { place: false, .. } | Tool::RotateNorth { place: false, .. })
    }

    /// The angle typed over the view while rotating, degrees counter-clockwise, if it reads as one.
    pub(crate) fn typed_angle(&self) -> Option<f64> {
        let t = self.typed_length.trim().trim_end_matches('°');
        self.rotating().then(|| t.parse::<f64>().ok()).flatten().filter(|a| a.is_finite() && a.abs() <= 360.0)
    }

    pub(super) fn base(&self) -> Option<P2> {
        match &self.tool {
            Tool::Wall(chain) => chain.last().copied(),
            Tool::Run(_, start) => *start,
            Tool::Member(pl) => pl.start,
            Tool::Grid(start)
            | Tool::ReferencePlane(start)
            | Tool::RoomSeparator(start)
            | Tool::Move(start)
            | Tool::Copy(start)
            | Tool::Section(start)
            | Tool::SlopeArrow(start)
            | Tool::AddSplitLine(start) => *start,
            Tool::Scale(scale::Step::Second(a)) => Some(*a),
            Tool::Stair(pts) | Tool::Ramp(pts) | Tool::Railing(pts) | Tool::Mass(pts) | Tool::DetailLine(pts) | Tool::SketchLine(pts) => {
                pts.last().copied()
            }
            _ => None,
        }
    }

    /// A wall or detail line chain with a point already placed.
    pub(super) fn chain_active(&self) -> bool {
        matches!(self.tool, Tool::Wall(_) | Tool::DetailLine(_)) && self.base().is_some()
    }

    /// The level of the plan on screen, a floor plan or a ceiling plan (of a plan view, its level's).
    pub(crate) fn plan_level(&self) -> Option<Id> {
        self.plan_key().and_then(|key| self.session.model.plan_level(key))
    }

    /// The view on screen that annotation drawn now goes in: a plan's key, or a section, an elevation or a detail of one.
    pub(crate) fn annotation_view(&self) -> Option<Id> {
        match self.sheet {
            Sheet::Plan(key) | Sheet::Ceiling(key) | Sheet::Section(key) => Some(key),
            _ => None,
        }
    }

    /// The key of the plan on screen: its level's, or a plan view's.
    pub(crate) fn plan_key(&self) -> Option<Id> {
        match self.sheet {
            Sheet::Plan(key) | Sheet::Ceiling(key) => Some(key),
            _ => None,
        }
    }

    /// Escape: dismiss the error, drop the chain being drawn, else leave the tool, else clear the
    /// selection.
    pub(super) fn escape(&mut self) {
        if self.cancel_roof_edge_edit() {
            return;
        }
        if self.tool == Tool::PickNewHost {
            self.set_tool(Tool::Modify);
            self.status = Status::default();
            return;
        }
        // A number being typed, or a field armed with Tab, goes first, and the field back to Length: the point it is for
        // is still wanted, and a stale locked length must not linger. The next Esc drops the chain.
        if !self.typed_length.trim().is_empty() || !self.drawing.other.trim().is_empty() || self.drawing.armed {
            self.clear_typed();
            return;
        }
        // Esc drops the drawing's marked references with the points they were marked for.
        self.canvas.guides_reset();
        // Walls' Outline's Options Bar clears its walls first: the mode itself stays on.
        if self.outline_pending {
            self.outline_walls.clear();
            self.selection.clear();
            self.status = Status::default();
            return;
        }
        // A note's leader point clicked goes first, the Text tool staying on.
        if self.note_arrow.take().is_some() {
            self.status = Status::default();
            return;
        }
        // A form selected in a family document goes first.
        if let Some(ed) = self.active_family_mut()
            && ed.let_form_go()
        {
            return;
        }
        // Edit Dimension References goes next: the dimension stays as it was.
        if self.dimension_refs_edit.take().is_some() {
            return;
        }
        // Edit Group's Add or Remove picking stops, the edit going on.
        if self.group_pick.take().is_some() {
            return;
        }
        // A dimension segment picked goes, leaving its dimension as it was.
        if self.dimension_segment.take().is_some() || self.dimension_segment_hover.take().is_some() {
            return;
        }
        self.dimension_reference_hover = None;
        // A number field left by Esc keeps the selection it was typed for.
        if std::mem::take(&mut self.dim_edit_escaped) || self.dim_edit.take().is_some() {
            return;
        }
        // Pick in View goes back to its dialog, and so does Specify Coordinates' pick.
        if self.stop_work_plane_pick() || self.stop_specify_pick() {
            return;
        }
        self.typed.clear();
        self.ribbon_peek = false;
        self.sketch_line_chain = None;
        // A snap override waiting for its point goes first, leaving what's being drawn.
        if self.snap_once.take().is_some() {
            return;
        }
        // An adaptive instance's points clicked go next, leaving the tool.
        if !self.adaptive_clicks.is_empty() {
            self.adaptive_clicks.clear();
            self.status = Status::default();
            return;
        }
        self.clear_typed();
        self.status = Status::default();
        self.tool = match std::mem::replace(&mut self.tool, Tool::Modify) {
            Tool::Wall(chain) if !chain.is_empty() => Tool::Wall(Vec::new()),
            Tool::Grid(Some(_)) => Tool::Grid(None),
            Tool::ReferencePlane(Some(_)) => Tool::ReferencePlane(None),
            Tool::RoomSeparator(Some(_)) => Tool::RoomSeparator(None),
            Tool::Run(c, Some(_)) => Tool::Run(c, None),
            Tool::Member(mut pl) if pl.start.is_some() => {
                pl.start = None;
                Tool::Member(pl)
            }
            Tool::Mirror { draw, start: Some(_) } => Tool::Mirror { draw, start: None },
            Tool::Align(Some(_)) => {
                self.drawing.align_reference = None;
                Tool::Align(None)
            }
            Tool::Trim(Some(_)) => Tool::Trim(None),
            Tool::TrimTo { boundary: Some(_), many } => Tool::TrimTo { boundary: None, many },
            Tool::Dimension(mode, refs) if !refs.is_empty() => Tool::Dimension(mode, Vec::new()),
            Tool::Angular(refs) if !refs.is_empty() => Tool::Angular(Vec::new()),
            Tool::Round(k, picked) if !picked.is_empty() => Tool::Round(k, Vec::new()),
            Tool::Section(Some(_)) => Tool::Section(None),
            Tool::DetailView(Some(_)) => Tool::DetailView(None),
            Tool::Measure(Some(_)) => Tool::Measure(None),
            // The ruler begun or laid goes first, then the tool, in a plan and in the 3D view alike.
            Tool::Measure(None) if !std::mem::take(&mut self.orbit.chain).is_empty() => {
                self.orbit.chain_done = None;
                Tool::Measure(None)
            }
            Tool::Measure(None) if self.measured.take().is_some() => Tool::Measure(None),
            Tool::Stair(pts) if !pts.is_empty() => Tool::Stair(Vec::new()),
            Tool::Ramp(pts) if !pts.is_empty() => {
                self.ramp_kinds.clear();
                Tool::Ramp(Vec::new())
            }
            Tool::Railing(pts) if !pts.is_empty() => Tool::Railing(Vec::new()),
            Tool::Mass(pts) if !pts.is_empty() => Tool::Mass(Vec::new()),
            Tool::DetailLine(pts) if !pts.is_empty() => Tool::DetailLine(Vec::new()),
            Tool::Shaft(Some(_)) => Tool::Shaft(None),
            Tool::SlopeArrow(Some(_)) => Tool::SlopeArrow(None),
            Tool::AddSplitLine(Some(_)) => Tool::AddSplitLine(None),
            Tool::ExtrusionRoof(pts) if !pts.is_empty() => Tool::ExtrusionRoof(Vec::new()),
            Tool::SketchLine(pts) if !pts.is_empty() => Tool::SketchLine(Vec::new()),
            // Fillet Arc's lines picked so far go first, then the tool.
            Tool::DetailLine(pts) if !self.drawing.fillet.is_empty() => {
                self.drawing.fillet.clear();
                Tool::DetailLine(pts)
            }
            Tool::SketchLine(pts) if !self.drawing.fillet.is_empty() => {
                self.drawing.fillet.clear();
                Tool::SketchLine(pts)
            }
            // While sketching, Trim/Extend's first pick likewise.
            tool @ (Tool::Trim(_) | Tool::TrimTo { .. }) if self.drawing.trim.is_some() => {
                self.drawing.trim = None;
                tool
            }
            Tool::Modify => {
                match &mut self.sketch {
                    Some(sk) => sk.picked.clear(),
                    None => self.selection.clear(),
                }
                Tool::Modify
            }
            _ => Tool::Modify,
        };
    }

    pub(super) fn delete(&mut self) {
        // A dimension segment picked out of a chain goes, not the whole dimension.
        if let Some((id, segment)) = self.dimension_segment.take() {
            self.dimension_segment_hover = None;
            if self.run("dimension_segment", json!({"id": id, "segment": segment})).is_some() {
                self.selection = if self.session.model.elements.get(id).is_some() { vec![id] } else { Vec::new() };
            }
            return;
        }
        // With one part of a curtain wall picked, that part, and never the wall.
        if let Some((id, at)) = self.curtain_part {
            self.delete_curtain_part(id, at);
            return;
        }
        // With one framing member picked, it's left out, and never the wall.
        if self.framing_member.is_some() {
            self.exclude_framing_member();
            return;
        }
        // With one part of a railing picked, that part left out of its pattern, and never the railing.
        if self.delete_railing_part() {
            return;
        }
        // Under Modify Sub Elements, what of the shape is selected.
        if self.shape_delete() {
            return;
        }
        if self.sketch.is_some() {
            self.delete_sketch_lines();
            return;
        }
        self.delete_elements(self.selection.clone());
    }

    /// Zoom the view on screen by `factor` about its middle.
    pub(super) fn zoom_view(&mut self, factor: f64) {
        match self.sheet {
            Sheet::Plan(id) | Sheet::Ceiling(id) | Sheet::Section(id) | Sheet::Paper(id) => self.canvas.zoom(id, factor),
            Sheet::View3D => {
                if let Some(c) = self.orbit.camera {
                    self.orbit.camera = Some(c.zoom(factor, (f64::from(c.width) / 2.0, f64::from(c.height) / 2.0)));
                }
            }
            Sheet::Family(_, None) => {
                if let Some(o) = self.active_family_mut().map(|ed| &mut ed.orbit)
                    && let Some(c) = o.camera
                {
                    o.camera = Some(c.zoom(factor, (f64::from(c.width) / 2.0, f64::from(c.height) / 2.0)));
                }
            }
            Sheet::Schedule(_) | Sheet::Table(_) | Sheet::Family(..) => {}
        }
    }

    pub(super) fn fit(&mut self) {
        match self.sheet {
            Sheet::Plan(id) | Sheet::Ceiling(id) | Sheet::Section(id) | Sheet::Paper(id) => self.canvas.fit(id),
            Sheet::View3D => self.fit3d(),
            // A family's view, whichever is shown (`editor/zoom.rs`).
            Sheet::Family(..) => {
                if let Some(ed) = self.active_family_mut() {
                    ed.zoom_to_fit();
                }
            }
            Sheet::Schedule(_) | Sheet::Table(_) => {}
        }
    }

    /// The 3D view the 3D tab shows: one opened on it (a camera view, or `{3D}` itself), else the default `{3D}` — none
    /// while the project has neither.
    pub(crate) fn active_3d(&self) -> Option<Id> {
        let m = &self.session.model;
        self.active_3d.filter(|id| matches!(m.elements.get(id), Some(Element::View3D(_)))).or_else(|| m.default_3d())
    }

    /// Whether nothing is being made for what the window shows: no plan or 3D scene on a worker, nothing waited for.
    pub(crate) fn settled(&self) -> bool {
        !self.canvas.drawing.busy()
            && self.orbit.waiting.is_none()
            && !self.orbit.busy()
            && !self.opening_busy()
            && !(matches!(self.sheet, Sheet::Section(_)) && self.cut.busy())
            // The 3D view's picture is of the model as it is now, with what its links build: its scene made, on the card and drawn.
            && (self.sheet != Sheet::View3D || self.orbit.shows(&self.session.model) || self.orbit.shows(&self.session.seen()))
    }

    /// The first plan in a tab, as the Project Browser opens it.
    pub(crate) fn open_first_plan(&mut self) {
        if let Some((id, _)) = self.session.model.levels().first() {
            self.open_sheet(Sheet::Plan(*id));
        }
    }

    /// The plan of the level named `name` in a tab: whether there is one.
    pub(crate) fn open_level_plan(&mut self, name: &str) -> bool {
        let found = self.session.model.levels().into_iter().find(|(_, l)| l.name == name).map(|(id, _)| id);
        found.inspect(|id| self.open_sheet(Sheet::Plan(*id))).is_some()
    }

    /// The first section (or elevation) in id order in a tab: whether there is one.
    pub(crate) fn open_first_section(&mut self, elevation: bool) -> bool {
        let found = self.session.model.rare(if elevation { "elevation" } else { "section" }).first().copied();
        found.inspect(|id| self.open_sheet(Sheet::Section(*id))).is_some()
    }

    /// Open a 3D view in the 3D tab: the default `{3D}` (none), or a camera view by id. Its camera stands the view where
    /// it looks from the next time it is drawn.
    pub(crate) fn open_3d(&mut self, id: Option<Id>) {
        self.active_3d = id;
        self.orbit.camera = None;
        self.orbit.built = None;
        self.open_sheet(Sheet::View3D);
    }

    /// Open a view in a tab, or bring its tab forward.
    pub(crate) fn open_sheet(&mut self, sheet: Sheet) {
        if sheet != self.sheet && self.tool == Tool::PickNewHost {
            self.set_tool(Tool::Modify);
        }
        let changed_vertical_plane = self.sheet != sheet && (matches!(self.sheet, Sheet::Section(_)) || matches!(sheet, Sheet::Section(_)));
        // A family document's view: its tab after the document's others (after the project's and the documents' before it),
        // and the document showing it. The project's tool, selection and views are left as they are.
        if let Sheet::Family(id, view) = sheet {
            if !self.views.contains(&sheet) {
                let at = self.views.iter().position(|s| matches!(s, Sheet::Family(d, _) if *d > id)).unwrap_or(self.views.len());
                self.views.insert(at, sheet);
            }
            (self.sheet, self.front) = (sheet, sheet);
            if let Some(ed) = self.family_of_mut(id) {
                ed.views.shown = view;
                // What changed while another tab was in front goes from its selection.
                ed.prune_selection();
            }
            return;
        }
        if !matches!(sheet, Sheet::Section(_)) {
            self.cut.suspend();
        }
        if !matches!(sheet, Sheet::View3D) {
            self.orbit.suspend();
            if let Some(gpu) = &mut self.card.gpu {
                gpu.suspend_upload();
            }
        }
        self.canvas.drawing.suspend();
        if self.sheet != sheet {
            self.underlay.suspend();
            // Move or Rotate was picking in the view left.
            self.underlay_edit = None;
        }
        if !self.views.contains(&sheet) && !self.floats(sheet) {
            self.views.push(sheet);
        }
        self.sheet = sheet;
        if !self.floats(sheet) {
            self.front = sheet;
        }
        // The selection is the model's, not the view's: it stays, whatever view comes up.
        self.clear_typed();
        if changed_vertical_plane
            && matches!(self.tool, Tool::Dimension(..) | Tool::Move(_) | Tool::DetailLine(_) | Tool::Trim(_) | Tool::TrimTo { .. })
        {
            self.tool = Tool::Modify;
            self.dimension_reference_hover = None;
        }
        self.snap_once = None;
        // A ruler belongs to the view it was laid in.
        self.measured = None;
        // The tools that pick points work in plans (Text in sections and on sheets too, Spot
        // Elevation in sections, Demolish in sections and 3D); any other view takes clicks to select.
        let works = match sheet {
            Sheet::Plan(_) | Sheet::Ceiling(_) => true,
            Sheet::Section(_) => {
                matches!(self.tool, Tool::Text | Tool::Spot | Tool::Demolish | Tool::CurtainGrid { .. } | Tool::CurtainSegment { .. })
            }
            Sheet::View3D => matches!(
                self.tool,
                Tool::Demolish
                    | Tool::Paint
                    | Tool::Unpaint
                    | Tool::CurtainGrid { .. }
                    | Tool::CurtainSegment { .. }
                    | Tool::Door
                    | Tool::Window
                    | Tool::Move(_)
                    | Tool::Copy(_)
                    | Tool::Rotate { .. }
                    | Tool::Mirror { .. }
            ),
            Sheet::Paper(_) => self.tool == Tool::Text,
            _ => false,
        };
        // (A sketch is held in its plan: it takes the window back, with its tool, [`BimApp::track_sketch`].)
        if !works && self.tool != Tool::Level && self.sketch_plan().is_none() {
            self.tool = Tool::Modify;
        }
        match &mut self.tool {
            Tool::Wall(chain) => chain.clear(),
            Tool::Grid(start) | Tool::ReferencePlane(start) | Tool::RoomSeparator(start) | Tool::Run(_, start) => *start = None,
            Tool::Member(pl) => pl.start = None,
            Tool::Dimension(_, refs) | Tool::Angular(refs) => refs.clear(),
            Tool::Round(_, picked) => picked.clear(),
            Tool::Section(start) | Tool::Shaft(start) | Tool::Measure(start) | Tool::Camera(start) => *start = None,
            Tool::Stair(pts)
            | Tool::Ramp(pts)
            | Tool::Railing(pts)
            | Tool::ExtrusionRoof(pts)
            | Tool::Mass(pts)
            | Tool::DetailLine(pts) => pts.clear(),
            Tool::Move(_)
            | Tool::Copy(_)
            | Tool::Scale(_)
            | Tool::SlopeArrow(_)
            | Tool::ModifySubElements
            | Tool::AddPoint
            | Tool::AddSplitLine(_)
            | Tool::GableEdge => self.tool = Tool::Modify,
            _ => {}
        }
    }

    /// The views on no sheet yet, as Place View lists them: plans, sections and elevations, the
    /// 3D view and the schedules; each as `place` takes it, by id, or by name while it isn't an
    /// element yet.
    pub(super) fn unplaced_views(&self) -> Vec<(Value, String)> {
        let m = &self.session.model;
        let placed: BTreeSet<&str> = m
            .elements
            .values()
            .filter_map(|e| match e {
                Element::Viewport(v) => m.view_name(v.view),
                _ => None,
            })
            .collect();
        let plans = m.levels().into_iter().flat_map(|(id, l)| {
            let own = std::iter::once((json!(id), tf("Floor Plan: {}", &[&l.name]), l.name.as_str()));
            own.chain(m.plan_views(id).into_iter().map(|(v, pv)| (json!(v), tf("Floor Plan: {}", &[&pv.name]), pv.name.as_str())))
        });
        let cuts = m.elements.iter().filter_map(|(id, e)| match e {
            Element::Section(v) => Some((json!(id), tf("Section: {}", &[&v.name]), v.name.as_str())),
            Element::Elevation(v) => Some((json!(id), tf("Elevation: {}", &[&v.name]), v.name.as_str())),
            _ => None,
        });
        // The schedules every project has, by their English names, then the project's others.
        let builtin = SCHEDULES.iter().map(|(cat, name)| match schedule::standard(m, cat) {
            (Some(id), sc) => (json!(id), tf("Schedule: {}", &[&sc.name]), m.view_name(id).unwrap_or(name)),
            (None, _) => (json!(name), tf("Schedule: {}", &[t(name)]), *name),
        });
        let made = self.schedules().into_iter().map(|(id, name)| (json!(id), tf("Schedule: {}", &[name]), name));
        let boards = self.panel_schedules().into_iter().map(|(id, name)| (json!(id), tf("Panel Schedule: {}", &[name]), name));
        let others = std::iter::once((json!("{3D}"), t("3D View: {3D}").to_string(), "{3D}")).chain(builtin).chain(made).chain(boards);
        plans.chain(cuts).chain(others).filter(|(_, _, name)| !placed.contains(name)).map(|(v, label, _)| (v, label)).collect()
    }

    /// The project's schedules other than those every project has: their ids and names, by name.
    pub(crate) fn schedules(&self) -> Vec<(Id, &str)> {
        let m = &self.session.model;
        let mut out: Vec<(Id, &str)> = m
            .rare("schedule")
            .into_iter()
            .filter_map(|id| match m.elements.get(id) {
                Some(Element::Schedule(sc)) if schedule::builtin(Some(&sc.name), None).is_none() => Some((id, sc.name.as_str())),
                _ => None,
            })
            .collect();
        out.sort_by_key(|(_, name)| name.to_lowercase());
        out
    }

    /// Close a view's tab; the last one stays open.
    pub(super) fn close_view(&mut self, sheet: Sheet) {
        if matches!(sheet, Sheet::Family(..)) {
            self.close_family_tab(sheet);
            return;
        }
        if self.floats(sheet) {
            self.floating.retain(|f| f.sheet != sheet);
            if self.sheet == sheet {
                self.open_sheet(self.front);
            }
            self.settle_arrange();
            return;
        }
        // The project keeps a tab of its own.
        if self.views.iter().filter(|v| !matches!(v, Sheet::Family(..))).count() < 2 {
            return;
        }
        self.views.retain(|v| *v != sheet);
        if self.sheet == sheet
            && let Some(&last) = self.views.last()
        {
            self.open_sheet(last);
        }
        self.settle_arrange();
    }

    // ---------- files ----------

    /// Save the project (`.bimc`, or any other name) or export by extension: `.ifc`, the 3D scene as `.glb`, or the
    /// view on screen as `.png` (a plan or the 3D view) or `.svg` (a plan). Whether it worked; the
    /// warning box says why not.
    pub fn save_to(&mut self, path: &Path) -> bool {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let file = path.to_string_lossy();
        if matches!(ext.as_str(), "png" | "svg") {
            let mut p = json!({"path": file, "width": 1600, "height": 1000});
            match (self.sheet, self.orbit.camera) {
                (Sheet::Plan(id) | Sheet::Section(id) | Sheet::Paper(id), _) => p["view"] = json!(id),
                (Sheet::Ceiling(id), _) => (p["view"], p["ceiling"]) = (json!(id), json!(true)),
                (Sheet::View3D, camera) => {
                    p["view"] = json!("{3D}");
                    if let Some(c) = camera {
                        (p["azimuth"], p["elevation"]) = (json!(c.azimuth), json!(c.elevation));
                    }
                }
                (Sheet::Schedule(_) | Sheet::Table(_) | Sheet::Family(..), _) => {}
            }
            return self.run("render", p).is_some();
        }
        // A project as the user keeps them (Settings > Files): zipped, or plain JSON; an export takes no such choice.
        let mut p = json!({"path": file});
        if files::is_project(path) {
            p["compress"] = json!(self.compressed_save);
        }
        let saved = self.run("save", p).is_some();
        // A template saved is listed for New, and the project's own file is still the one it saves to.
        if saved && ext == files::TEMPLATE {
            self.note_template(path);
            let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            self.status = Status { text: tf("Saved the template {}; New lists it.", &[&name]), error: false };
            return true;
        }
        // Exports (IFC, glTF, the sheets' PDF) leave the project unsaved.
        if saved && !matches!(ext.as_str(), "ifc" | "glb" | "pdf") {
            self.note_recent(path);
            self.autosave_saved();
        }
        saved
    }

    /// Saves to the project's file, or asks where first. `then` is done once it is saved.
    pub(super) fn save(&mut self, ctx: &Context, then: Option<Pending>) {
        match self.session.path.clone() {
            Some(p) => {
                if self.save_to(&p)
                    && let Some(then) = then
                {
                    self.proceed(then, ctx);
                }
            }
            None => self.save_as(ctx, then),
        }
    }

    pub(super) fn save_as(&mut self, ctx: &Context, then: Option<Pending>) {
        let later = ctx.clone();
        self.ask_path(ctx, msg!("BIMCraft project"), &files::SAVED, move |app, p| {
            // A template saved leaves the project unsaved, so what waited on the save waits on.
            if app.save_to(&p)
                && !app.dirty()
                && let Some(then) = then
            {
                app.proceed(then, &later);
            }
        });
    }

    /// Asks, in the system's file dialog, where to save, and calls `then` with the path in a later frame: the first of `exts` is
    /// what it offers and what a path with none of them gets.
    pub(crate) fn ask_path(&mut self, ctx: &Context, what: &str, exts: &[&str], then: impl FnOnce(&mut BimApp, PathBuf) + 'static) {
        let name = files::file_name(&self.session.model.name, exts.first().copied().unwrap_or_default());
        let exts: Vec<String> = exts.iter().map(|e| e.to_string()).collect();
        let dialog = rfd::AsyncFileDialog::new().add_filter(t(what), &exts).set_file_name(name);
        self.ask_file(ctx, dialog, true, move |app, p| then(app, files::named(p, &exts)));
    }

    /// Open a project, or import an IFC file and say what came in and what was left out.
    pub(crate) fn open_path(&mut self, path: &Path) -> bool {
        if revit::is_revit(path) {
            return self.open_revit(path);
        }
        // A family opens in its own document, the project left as it is.
        if files::is_family(path) {
            self.open_family_file(path);
            if self.home.shown {
                self.family_from_start_page();
            }
            return self.active_family().is_some();
        }
        self.open_project_file(path, false)
    }

    /// Open a project or an IFC file, or with `template` start a new project from one: its content with no file.
    pub(crate) fn open_project_file(&mut self, path: &Path, template: bool) -> bool {
        // A big file is read on a thread of its own, the window drawing meanwhile, with a box and Cancel (`opening.rs`). A Co-Work
        // guest's commands go to the host, so it opens as it always did.
        if opening::big(path) && !matches!(self.cowork, Some(cowork::Live::Guest(_))) {
            return self.open_in_background(path, template);
        }
        // The window has already asked about unsaved changes (Save, Don't Save or Cancel): an open from its menu or the system
        // replaces what is left, so the command must not auto-save it first.
        let mut p = json!({"path": path.to_string_lossy(), "discard_current": true});
        if template {
            p["as_template"] = json!(true);
        }
        // The window asked about the unsaved changes itself: Don't Save tells `open` to replace them, not auto-save them.
        p["discard_current"] = json!(std::mem::take(&mut self.discard_open));
        let Some(reply) = self.run("open", p) else {
            self.open_failed(path);
            return false;
        };
        self.opened(path, &reply);
        true
    }

    /// What a failed open leaves: the file forgotten from the recent ones if it's gone, and its recovery copy looked at.
    pub(crate) fn open_failed(&mut self, path: &Path) {
        self.forget_recent_if_gone(path);
        // Even a damaged original can have a healthy recovery copy.
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ifc")) {
            self.inspect_recovery(path.to_path_buf());
        }
    }

    /// The window on a project just opened from `path`, `reply` being what `open` said.
    pub(crate) fn opened(&mut self, path: &Path, reply: &Value) {
        self.retire_autosave();
        self.reopened();
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        // A template is let go once read: it is listed among the templates, not the recent projects, and the project is new.
        if reply["template"] == json!(true) {
            self.note_template(path);
            self.status = Status { text: tf("A new project from the template {}: Save asks where to put it.", &[&name]), error: false };
        } else {
            self.note_recent(path);
        }
        self.autosave_document();
        // What the open had to mend: a line pattern a file names but doesn't hold (issue 566), or a formula saying a name
        // its family lacks.
        let warnings: Vec<&str> = reply["warnings"].as_array().map_or_else(Vec::new, |a| a.iter().filter_map(Value::as_str).collect());
        if !warnings.is_empty() {
            let text = tf("{} opened with warnings:\n{}", &[&name, &warnings.join("\n")]);
            self.status = Status { text, error: false };
        } else if reply["format"].is_string() {
            self.status = Status { text: import_note(&name, reply), error: false };
        } else if let Some(left_out) = reply["left_out"].as_array() {
            let count = reply["left_out_count"].as_u64().map_or(left_out.len(), |n| n as usize);
            // A newer BIMCraft's fields: what this one doesn't know, it can't keep.
            let text =
                tf("{} opened without {} fields this version doesn't know; saving it leaves them out.", &[&name, &count.to_string()]);
            self.status = Status { text, error: false };
        }
    }

    /// The sample house, the model `bimcraft --sample` builds, as a project with no file: Save asks where to put it. Built
    /// all or nothing (a line that fails leaves the project as it was), and its steps are not undo steps, as with `--sample`.
    pub(super) fn open_sample(&mut self) {
        match self.session.script_atomic(bimcraft_core::sample::SAMPLE) {
            Ok(_) => {
                let model = (*self.session.model).clone();
                self.session.reset(model, None);
                self.retire_autosave();
                self.reopened();
                self.autosave_document();
            }
            Err(e) => self.status = Status { text: e, error: true },
        }
    }

    /// Start over on the model the session holds now (after New and Open), keeping how the
    /// window is set up.
    pub(super) fn reopened(&mut self) {
        self.coordination = None;
        let mut fresh = BimApp::new(std::mem::take(&mut self.session));
        fresh.status = std::mem::take(&mut self.status);
        fresh.os_events = self.os_events.take();
        (fresh.own_title_bar, fresh.system_title_bar) = (self.own_title_bar, self.system_title_bar);
        (fresh.thin, fresh.lang, fresh.snaps, fresh.ribbon_min) = (self.thin, self.lang, self.snaps, self.ribbon_min);
        (fresh.compact, fresh.profile, fresh.scale) = (self.compact, self.profile, self.scale);
        (fresh.tools_hidden, fresh.presets) = (std::mem::take(&mut self.tools_hidden), std::mem::take(&mut self.presets));
        fresh.active_preset = self.active_preset.take();
        (fresh.panels_hidden, fresh.panel_keys) = (std::mem::take(&mut self.panels_hidden), std::mem::take(&mut self.panel_keys));
        fresh.font_finder = self.font_finder;
        fresh.scan_contrast = self.scan_contrast;
        fresh.grid_snapping = self.grid_snapping;
        fresh.guide_style = self.guide_style;
        fresh.compressed_save = self.compressed_save;
        fresh.cut_fills_3d = self.cut_fills_3d;
        (fresh.select_by_face, fresh.drag_on_selection) = (self.select_by_face, self.drag_on_selection);
        (fresh.show_origin, fresh.show_view_name) = (self.show_origin, self.show_view_name);
        fresh.show_units = self.show_units;
        fresh.shortcuts = std::mem::take(&mut self.shortcuts);
        crate::shortcuts::publish(&fresh.shortcuts);
        (fresh.light_canvas, fresh.scheme, fresh.accent) = (self.light_canvas, self.scheme, self.accent);
        (fresh.panel_colour, fresh.canvas_colour, fresh.text_colour) = (self.panel_colour, self.canvas_colour, self.text_colour);
        fresh.styled = self.styled;
        fresh.theme_wanted = self.theme_wanted.take();
        fresh.docking = std::mem::take(&mut self.docking);
        (fresh.settings_path, fresh.settings_kept) = (self.settings_path.take(), self.settings_kept.take());
        fresh.window = std::mem::take(&mut self.window);
        (fresh.updates, fresh.revit) = (self.updates.take(), self.revit.take());
        // The assistant's network and the user's choices are the window's, not the project's: its conversation ends with the project.
        fresh.assistant = std::mem::take(&mut self.assistant);
        fresh.assistant.project_replaced();
        // The 3D mouse's reader runs for the window, not the project: without it the cap would move nothing once a project is open.
        fresh.space_mouse = self.space_mouse.take();
        fresh.control = self.control.take();
        fresh.agents = std::mem::take(&mut self.agents);
        fresh.cowork_prefs = std::mem::take(&mut self.cowork_prefs);
        fresh.cowork = fresh.cowork_kept(self.cowork.take());
        fresh.cowork_ai = std::mem::take(&mut self.cowork_ai);
        fresh.opens = std::mem::take(&mut self.opens);
        (fresh.bench, fresh.opening) = (self.bench.take(), self.opening.take());
        fresh.swapping = std::mem::take(&mut self.swapping);
        (fresh.recent, fresh.recent_path) = (std::mem::take(&mut self.recent), self.recent_path.take());
        (fresh.templates, fresh.templates_path) = (std::mem::take(&mut self.templates), self.templates_path.take());
        fresh.autosave = std::mem::take(&mut self.autosave);
        fresh.card = std::mem::take(&mut self.card);
        fresh.pyaddins = self.pyaddins.carried();
        fresh.home = self.home.put_away();
        // A new or opened project keeps the plugins and their tabs: they are the user's folder, not the project's, and the
        // session's external commands were already registered. Re-registering puts them back if the project replaced them.
        (fresh.plugins, fresh.plugin_tabs) = (std::mem::take(&mut self.plugins), std::mem::take(&mut self.plugin_tabs));
        fresh.plugins_job = self.plugins_job.take();
        fresh.plugins_dialog = self.plugins_dialog;
        fresh.plugin_panel_states = std::mem::take(&mut self.plugin_panel_states);
        fresh.plugin_forms = std::mem::take(&mut self.plugin_forms);
        fresh.plugin_form_open = self.plugin_form_open.take();
        fresh.plugins.register(&mut fresh.session);
        fresh.plugin_tabs = fresh.plugins.tabs();
        // A new window starts with no plugin palettes, but this one keeps them: they are the user's folder, as the tabs are.
        crate::dock::set_plugin_palettes(&fresh.plugins.panels());
        *self = fresh;
    }

    /// What the system asked for, as File > Open and closing the window do it: a file opened in turn
    /// (the last one wins), and Quit, each asking first about unsaved changes.
    pub(super) fn os_requests(&mut self, ctx: &Context) {
        // An update being put in place holds the window, so what the system asks waits in its inbox until that has gone through
        // (the window closes) or failed.
        if self.installing() {
            return;
        }
        let events = self.os_events.as_mut().map(|poll| poll()).unwrap_or_default();
        for event in events {
            match event {
                OsEvent::Open(path) => self.opens.push(path),
                OsEvent::Quit => self.guard(Pending::Close, ctx),
            }
        }
        // A file dropped on the window opens as one the system asked for.
        let mut dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        // Over the Assistant palette, a file is for the message.
        self.drop_on_assistant(ctx, &mut dropped);
        self.opens.extend(dropped);
        // A Revit file being read holds the files that come meanwhile, which are opened in turn once it is over: the last one wins.
        if !self.importing()
            && let Some(path) = self.opens.pop()
        {
            self.opens.clear();
            // A family replaces nothing, so there is nothing to ask about first.
            if files::is_family(&path) {
                self.open_path(&path);
            } else {
                self.guard(Pending::OpenPath(path), ctx);
            }
        }
    }

    /// Do `p` now, or first ask about unsaved changes.
    pub(super) fn guard(&mut self, p: Pending, ctx: &Context) {
        // The family documents first, each asked about while it has unsaved changes; then the project.
        if !self.families.is_empty() {
            self.pending_after_documents(p);
            return;
        }
        if self.dirty() { self.pending = Some(p) } else { self.proceed(p, ctx) }
    }

    pub(super) fn proceed(&mut self, p: Pending, ctx: &Context) {
        match p {
            Pending::Recover(backup) => self.recover_backup(backup),
            Pending::New => {
                // In the interface's language: its levels named in it.
                if self.run("new", json!({"language": self.lang.project().code()})).is_some() {
                    self.retire_autosave();
                    self.reopened();
                    self.autosave_document();
                }
            }
            Pending::Template(path) => {
                self.open_template(&path);
            }
            Pending::Sample => self.open_sample(),
            Pending::OpenPath(path) => {
                self.open_path(&path);
            }
            Pending::Open => {
                let revit = self.revit.is_some();
                let name = t(if revit { msg!("BIMCraft project, IFC or Revit") } else { "BIMCraft project or IFC" });
                let dialog = rfd::AsyncFileDialog::new().add_filter(name, &revit::open_extensions(revit));
                self.ask_file(ctx, dialog, false, |app, path| {
                    app.open_path(&path);
                });
            }
            Pending::Close => {
                self.retire_autosave();
                self.closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Pending::Update => {
                self.retire_autosave();
                self.install_update();
            }
        }
    }

    // ---------- the top: Quick Access Toolbar, ribbon, Options Bar ----------

    pub(super) fn quick_access(&mut self, ui: &mut Ui, view: &str) {
        let ctx = ui.ctx().clone();
        let row = ui
            .horizontal(|ui| {
                if icon_button(ui, Icon::Home, "Home").clicked() {
                    self.toggle_home();
                }
                let file = egui::Button::new(RichText::new(t("File")).color(pal().app_bar_text)).frame(false).min_size(vec2(44.0, 24.0));
                MenuButton::from_button(file).ui(ui, |ui| self.file_menu(ui, &ctx));
                if icon_button(ui, Icon::Open, "Open").clicked() {
                    self.guard(Pending::Open, &ctx);
                }
                // On a family tab, the family document's Save, as Revit saves the active document: never the project.
                if icon_button(ui, Icon::Save, "Save").clicked() {
                    if self.active_family().is_some() {
                        self.family_save(false);
                    } else {
                        self.save(&ctx, None);
                    }
                }
                ui.separator();
                ui.spacing_mut().item_spacing.x = 0.0;
                // A family document's Undo and Redo are its own: the project's steps are not offered while it is open.
                let family = self.family_doc();
                // While sketching, Undo takes back the sketch's last change, as Ctrl+Z does; the model's waits for Finish.
                if icon_button(ui, Icon::Undo, "Undo").clicked() {
                    if family {
                        self.family_undo();
                    } else if self.sketch.is_some() {
                        self.unsketch();
                    } else {
                        self.run("undo", json!({}));
                    }
                }
                if !family {
                    self.steps_list(ui, false);
                }
                ui.add_space(4.0);
                if icon_button(ui, Icon::Redo, "Redo").clicked() {
                    if family {
                        self.family_redo();
                    } else {
                        self.run("redo", json!({}));
                    }
                }
                if !family {
                    self.steps_list(ui, true);
                }
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.separator();
                if icon_button(ui, Icon::View3D, "Default 3D View").clicked() {
                    self.open_3d(None);
                }
                ui.separator();
                if icon_button(ui, Icon::Settings, "Settings").clicked() {
                    self.settings_page = Some(settings::Page::Interface);
                }
                // Close beside the gear, and the Find field narrower for it: the title's room stays as it was.
                ui.add_space(-6.0);
                self.agents_toggle(ui);
                // Find and the project's scale, in both profiles: BIMCraft's Find a field's width, Rev's an icon among the others.
                ui.separator();
                let find = if style::rev() { icon_button(ui, Icon::Search, "Find") } else { find::button(ui) };
                if find.clicked() {
                    self.find = Some(String::new());
                }
                self.scale_chip(ui);
                ui.separator();
                let is_studio = self.profile == style::Profile::Studio;
                let studio_btn =
                    egui::Button::new(RichText::new(if is_studio { t("Studio") } else { t("Easy Studio") }).color(if is_studio {
                        Color32::WHITE
                    } else {
                        pal().app_bar_text
                    }))
                    .fill(if is_studio { pal().accent } else { Color32::TRANSPARENT })
                    .frame(is_studio)
                    .min_size(vec2(64.0, 22.0));
                if ui.add(studio_btn).on_hover_text(t("Toggle HomeMaker-style Easy Studio split 2D/3D designer")).clicked() {
                    self.profile = if is_studio { style::Profile::BimCraft } else { style::Profile::Studio };
                }
            })
            .response
            .rect;
        // The project and the view, centred where Revit's title bar has them: in the window's middle when they fit between the
        // buttons on the left and, where the window draws its own title bar, the caption buttons on the right; else as near it
        // as that room allows, and cut short where even it is too little.
        let gap = 12.0;
        // Which palettes show, in both profiles, at the bar's right end where an editor keeps its layout's buttons: a closed
        // palette comes back from here, the Tools palette too, which has no shortcut. The title's middle stays the window's.
        let end = ui.max_rect().right() + if self.own_bar() { 8.0 - 3.0 * titlebar::BUTTON_WIDTH } else { 0.0 } - 4.0;
        let at = Rect::from_min_size(pos2(end - 26.0, row.center().y - 12.0), vec2(26.0, 24.0));
        let palettes = ui.put(at, |ui: &mut Ui| icon_button(ui, Icon::Interface, msg!("Palettes")));
        egui::Popup::menu(&palettes).show(|ui| self.palette_switches(ui));
        let right = at.left() - gap;
        let left = row.right() + gap;
        let mut title = egui::text::LayoutJob::simple_singleline(
            self.family_title().unwrap_or_else(|| self.bar_title(view, (right - left).max(0.0), ui.ctx())),
            FontId::proportional(12.5),
            pal().app_bar_muted,
        );
        title.wrap = egui::text::TextWrapping::truncate_at_width((right - left).max(0.0));
        let galley = ui.painter().layout_job(title);
        let width = galley.size().x;
        let x = ui.max_rect().center().x.clamp(left + width / 2.0, (right - width / 2.0).max(left + width / 2.0));
        ui.painter().galley(pos2(x - width / 2.0, row.center().y - galley.size().y / 2.0), galley, pal().app_bar_muted);
    }

    /// The arrow beside Undo (or with `redo`, Redo): a list of the steps, the next first, as Revit's. Hovering one marks it
    /// and every step before it, and a click undoes (or redoes) them all.
    pub(super) fn steps_list(&mut self, ui: &mut Ui, redo: bool) {
        let what = if redo { "Redo" } else { "Undo" };
        // In a Co-Work session, what this person's undo takes back: their own steps (a guest has them from the host).
        let names: Vec<String> = match &self.cowork {
            Some(cowork::Live::Guest(j)) => j.history(redo).iter().map(|s| named(&s.label, &s.made, &s.removed)).collect(),
            Some(cowork::Live::Host(h)) => self.session.own_steps(h.name(), redo).into_iter().map(step_name).collect(),
            None => self.session.steps(redo).into_iter().map(step_name).collect(),
        };
        let (rect, arrow) = ui.allocate_exact_size(vec2(12.0, 22.0), Sense::click());
        let label = t(if redo { msg!("Redo History") } else { msg!("Undo History") });
        arrow.widget_info(|| WidgetInfo::labeled(WidgetType::Button, !names.is_empty(), label));
        let (icon, hover) = style::icon_inks();
        if arrow.hovered() && !names.is_empty() {
            ui.painter().rect_filled(rect, 3.0, hover);
        }
        let ink = if names.is_empty() { icon.gamma_multiply(0.4) } else { icon };
        let c = rect.center();
        ui.painter().add(egui::Shape::convex_polygon(
            vec![c + vec2(-3.0, -1.5), c + vec2(3.0, -1.5), c + vec2(0.0, 2.0)],
            ink,
            Stroke::NONE,
        ));
        if names.is_empty() {
            return;
        }
        let arrow = arrow.on_hover_text(label);
        let mut chosen = None;
        egui::Popup::menu(&arrow).width(240.0).show(|ui| {
            ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let rows: Vec<Response> = names
                    .iter()
                    .map(|name| {
                        let (_, row) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                        row.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
                        row
                    })
                    .collect();
                let reach = rows.iter().position(Response::hovered);
                for (i, (row, name)) in rows.iter().zip(&names).enumerate() {
                    if reach.is_some_and(|h| i <= h) {
                        ui.painter().rect_filled(row.rect, 0.0, pal().select_fill);
                    }
                    ui.painter().text(
                        row.rect.left_center() + vec2(8.0, 0.0),
                        Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(13.0),
                        pal().text,
                    );
                    if row.clicked() {
                        chosen = Some(i + 1);
                    }
                }
                ui.separator();
                let n = reach.map_or(1, |h| h + 1);
                let foot = tf(if redo { msg!("Redo {} steps") } else { msg!("Undo {} steps") }, &[&n.to_string()]);
                let foot = if n == 1 { tf(if redo { msg!("Redo {}") } else { msg!("Undo {}") }, &[&names[0]]) } else { foot };
                ui.label(RichText::new(foot).color(pal().muted));
            });
        });
        if let Some(count) = chosen {
            self.run(&what.to_lowercase(), json!({"count": count}));
        }
    }

    pub(super) fn ribbon(&mut self, ui: &mut Ui) {
        Frame::new().inner_margin(Margin::symmetric(6, 5)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // The tabs, scrolling sideways (with the wheel) in a window too narrow for them; the fold button at the end.
                let room = ui.available_width() - 32.0;
                // The tab that has just been picked (or a contextual tab that has just come) is brought into view: the row
                // scrolls in a window too narrow for it, and its last tabs are out of sight.
                let seen = UiId::new("ribbon-tab-seen");
                let now = tab_key(self.tab);
                let changed = ui.ctx().data(|d| d.get_temp::<u64>(seen)) != Some(now);
                ui.ctx().data_mut(|d| d.insert_temp(seen, now));
                let plugin_tabs: Vec<String> = self.plugin_tabs.iter().map(|p| self.plugin_tab_name(p)).collect();
                ScrollArea::horizontal()
                    .id_salt("ribbon-tabs")
                    .max_width(room)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (tab, label, _) in TABS {
                                let r = tab_button(ui, label, self.tab == tab, false);
                                if changed && self.tab == tab {
                                    r.scroll_to_me(None);
                                }
                                self.ribbon_tab(&r, tab);
                            }
                            // The plugins' tabs come after BIMCraft's, each as its manifest declared it.
                            for (i, label) in plugin_tabs.iter().enumerate() {
                                let tab = Tab::Plugin(i);
                                let r = tab_button(ui, label, self.tab == tab, false);
                                if changed && self.tab == tab {
                                    r.scroll_to_me(None);
                                }
                                self.ribbon_tab(&r, tab);
                            }
                            if let Some(name) = self.context() {
                                let r = tab_button(ui, &name, self.tab == Tab::Context, true);
                                if changed && self.tab == Tab::Context {
                                    r.scroll_to_me(None);
                                }
                                self.ribbon_tab(&r, Tab::Context);
                            }
                        });
                    });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (icon, label) = if self.ribbon_min {
                        (Icon::Expand, msg!("Expand the Ribbon"))
                    } else {
                        (Icon::Minimize, msg!("Minimize the Ribbon"))
                    };
                    if icon_button(ui, icon, label).clicked() {
                        self.fold_ribbon(!self.ribbon_min);
                    }
                    // Edit Tools on: the ribbon's buttons are boxes to tick until this, which keeps the layout in the selected preset.
                    if self.editing_tools
                        && ui.button(t("Done")).on_hover_text(t("Done keeps the tools, panels and layout in the selected preset")).clicked()
                    {
                        self.edit_tools(false);
                    }
                });
            });
        });
        let base = ui.min_rect();
        if !self.ribbon_min {
            ui.painter().hline(base.x_range(), base.bottom(), Stroke::new(1.0, pal().border));
        }
        self.ribbon_bottom = ui.min_rect().left_bottom();
        if !self.ribbon_min {
            self.ribbon_panels(ui);
        }
    }

    /// A ribbon tab's clicks: one picks it (and, while the ribbon is folded, shows its tools under the tabs, or hides
    /// them again), two fold the ribbon to its tabs or open it again, as Revit's do.
    pub(super) fn ribbon_tab(&mut self, r: &Response, tab: Tab) {
        if r.double_clicked() {
            self.fold_ribbon(!self.ribbon_min);
        } else if r.clicked() {
            self.ribbon_peek = self.ribbon_min && !(self.ribbon_peek && self.tab == tab);
            self.tab = tab;
        }
    }

    pub(super) fn fold_ribbon(&mut self, folded: bool) {
        self.ribbon_min = folded;
        self.ribbon_peek = false;
    }

    /// The folded ribbon's tools, under its tabs over everything else, until one is picked or a click lands elsewhere.
    pub(super) fn ribbon_peek(&mut self, ctx: &Context) {
        let tool = self.tool.clone();
        let frame = Frame::popup(&ctx.global_style()).fill(pal().surface).inner_margin(0.0);
        let shown = Area::new(UiId::new("ribbon-peek"))
            .order(Order::Foreground)
            .fixed_pos(self.ribbon_bottom)
            .show(ctx, |ui| frame.show(ui, |ui| self.ribbon_panels(ui)).response.rect);
        let rect = shown.inner;
        let (released, at) = ctx.input(|i| (i.pointer.primary_released(), i.pointer.interact_pos()));
        let inside = at.is_some_and(|p| rect.contains(p));
        let on_tabs = at.is_some_and(|p| p.y < rect.top());
        // A tool picked, a button done (one that opens a menu keeps it open), or a click elsewhere.
        if self.tool != tool || (released && !Popup::is_any_open(ctx) && (inside || !on_tabs)) {
            self.ribbon_peek = false;
        }
    }

    /// The panels of `tab`: on the ribbon side by side, in the Tools palette as rows.
    pub(super) fn tab_content(&mut self, ui: &mut Ui, tab: Tab) {
        // The panels' keys: `tab:<tab>/<panel>`, a plugin's `tab:plugin:<name>/<panel>`, a contextual tab's `tab:Modify/…`.
        let name = self.tab_name(tab);
        ribbon::set_tab(&name);
        ribbon::begin_tab();
        match tab {
            Tab::Architecture => self.architecture_tab(ui),
            Tab::Structure => self.structure_tab(ui),
            Tab::Plumbing => self.plumbing_tab(ui),
            Tab::Electrical => self.electrical_tab(ui),
            Tab::Lightning => self.lightning_tab(ui),
            Tab::Data => self.data_tab(ui),
            Tab::Insert => self.insert_tab(ui),
            Tab::Annotate => self.annotate_tab(ui),
            Tab::Massing => self.massing_tab(ui),
            Tab::View => self.view_tab(ui),
            Tab::Collaborate => self.collaborate_tab(ui),
            Tab::Manage => self.manage_tab(ui),
            Tab::PyAddins => self.pyaddins_tab(ui),
            Tab::Modify | Tab::Context => self.modify_tab(ui),
            Tab::Plugin(i) => self.plugin_tab(ui, i),
        }
        if ribbon::drawn_panels() == 0 && ribbon::hidden_panels() > 0 {
            self.empty_tab_notice(ui, &name);
        }
    }

    /// The name a tab's panels' keys carry: its English name, `plugin:<name>` for a plugin's tab, `Modify` for the contextual
    /// tab, which the same panels draw.
    pub(super) fn tab_name(&self, tab: Tab) -> String {
        match tab {
            // The manifest's name, never translated: a key must read the same in every language.
            Tab::Plugin(i) => {
                let name = self.plugin_tabs.get(i).and_then(|t| t.name.clone()).unwrap_or_else(|| "Plugins".to_string());
                format!("plugin:{name}")
            }
            Tab::Modify | Tab::Context => "Modify".to_string(),
            tab => TABS.iter().find(|(t, ..)| *t == tab).map_or("", |(_, label, _)| *label).to_string(),
        }
    }

    /// Every tab the window can show and its panels, in the order they are drawn: the built-in tabs of `PANELS`, then the plugins'
    /// tabs in the order they loaded, then any tab or panel the window has drawn that those don't name (a family document's, a tool's
    /// own). The panels menu and the preset editor both read this one list (ТЗ-019.2 R10).
    pub(crate) fn panel_groups(&self) -> Vec<(String, Vec<String>)> {
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (tab, panels) in PANELS {
            let name = self.tab_name(tab);
            for panel in panels {
                add_panel(&mut groups, &mut seen, &name, panel);
            }
        }
        for tab in &self.plugin_tabs {
            // The manifest's name, never translated: a key reads the same in every language.
            let name = format!("plugin:{}", tab.name.clone().unwrap_or_else(|| "Plugins".to_string()));
            for panel in &tab.panels {
                add_panel(&mut groups, &mut seen, &name, &panel.name);
            }
        }
        for key in &self.panel_keys {
            let Some((tab, panel)) = key.strip_prefix("tab:").and_then(|k| k.split_once('/')) else { continue };
            add_panel(&mut groups, &mut seen, tab, panel);
        }
        groups
    }

    /// The panel keys in one flat set, as the preset editor lists them: [`Self::panel_groups`] read across, never `PANELS` again.
    pub(crate) fn known_panel_keys(&self) -> BTreeSet<String> {
        let mut keys = BTreeSet::new();
        for (tab, panels) in self.panel_groups() {
            for panel in panels {
                keys.insert(format!("tab:{tab}/{panel}"));
            }
        }
        keys
    }

    /// BIMCraft's Tools palette, in place of the ribbon: a rail of the ribbon's tabs down its left, and beside it, as rows under their
    /// panels' names, the Select panel, the tool in hand's or the selection's (the contextual tab's, named for it) and the open tab's.
    pub(crate) fn tool_column(&mut self, ui: &mut Ui) {
        let open = if self.tab == Tab::Context { self.back } else { self.tab };
        // The Select panel belongs to the open tab: its key, and the tab's panels' keys, follow it.
        ribbon::set_tab(&self.tab_name(open));
        // The rail and the rows side by side, each in a rect of its own: what is wider than the rows' is cut, never widens the column.
        let all = ui.available_rect_before_wrap();
        let rail = all.with_max_x(all.left() + 36.0).shrink2(vec2(2.0, 4.0));
        let rows = all.with_min_x(all.left() + 40.0);
        ui.painter().vline(rows.left() - 2.0, all.y_range().shrink(6.0), Stroke::new(1.0, pal().border));
        ui.scope_builder(UiBuilder::new().max_rect(rail), |ui| {
            // A palette too short for every tab scrolls them, as the rows beside them scroll theirs.
            ScrollArea::vertical().id_salt("tool-rail").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (tab, label, icon) in TABS {
                    if rail_button(ui, icon, label, tab == open).clicked() {
                        self.tab = tab;
                    }
                }
                // The plugins' tabs come after BIMCraft's, scrolling with them.
                let plugin_tabs: Vec<String> = self.plugin_tabs.iter().map(|p| self.plugin_tab_name(p)).collect();
                for (i, label) in plugin_tabs.iter().enumerate() {
                    if rail_button(ui, Icon::Code, label, Tab::Plugin(i) == open).clicked() {
                        self.tab = Tab::Plugin(i);
                    }
                }
            });
        });
        ui.scope_builder(UiBuilder::new().max_rect(rows), |ui| {
            // Edit Profile can be reached near the bottom of this column. Its draft opens with the editing tools visible.
            let scroll = if self.editing_roof_profile() { "roof-profile-tools" } else { "tool-column" };
            ScrollArea::both().id_salt(scroll).auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(rows.width() - 12.0);
                let edit = if self.editing_tools { msg!("Done") } else { msg!("Edit Tools") };
                let tip = msg!(
                    "Tick the tools and panels this window shows; Done keeps them, and the palette layout, in the selected preset; Find still has the others"
                );
                if ui.button(t(edit)).on_hover_text(t(tip)).clicked() {
                    self.edit_tools(!self.editing_tools);
                }
                ribbon::rows(ui, |ui| self.select_panel(ui));
                ribbon::skip_select(true);
                let context = self.context();
                if let Some(name) = &context {
                    ui.add_space(8.0);
                    ui.label(RichText::new(name).color(pal().context).strong());
                    ribbon::set_tab("Modify");
                    ribbon::rows(ui, |ui| self.modify_tab(ui));
                }
                // The Modify tab is what the contextual rows already are.
                if open != Tab::Modify || context.is_none() {
                    ui.add_space(8.0);
                    // Painted: the rail's button already names it for screen readers.
                    let (label, plugin) = match open {
                        Tab::Plugin(i) => (self.plugin_tabs.get(i).map(|t| self.plugin_tab_name(t)).unwrap_or_default(), true),
                        tab => (TABS.iter().find(|(t, ..)| *t == tab).map_or("", |(_, label, _)| *label).to_string(), false),
                    };
                    let label = if plugin { label } else { t(&label).to_string() };
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, style::semibold(13.0), pal().text);
                    ribbon::rows(ui, |ui| self.tab_content(ui, open));
                }
                ribbon::skip_select(false);
            });
        });
    }

    /// The ribbon tab's panels of tools.
    pub(super) fn ribbon_panels(&mut self, ui: &mut Ui) {
        Frame::new().inner_margin(Margin::symmetric(6, 4)).show(ui, |ui| {
            // A tab wider than the window folds its last panels; one still too wide scrolls sideways, each tab where it was
            // left.
            let key = UiId::new(("ribbon-widths", tab_key(self.tab)));
            let room = ui.available_width();
            egui::ScrollArea::horizontal().id_salt(tab_key(self.tab)).auto_shrink([false, true]).show(ui, |ui| {
                ribbon::tab(ui, key, room, |ui| {
                    ui.horizontal(|ui| self.tab_content(ui, self.tab));
                });
            });
        });
    }

    /// The application menu, under the File tab.
    pub(super) fn file_menu(&mut self, ui: &mut Ui, ctx: &Context) {
        let item = |ui: &mut Ui, label: &str, keys: Option<KeyboardShortcut>| {
            let b = egui::Button::new(t(label));
            ui.add(match keys {
                Some(k) => b.shortcut_text(ctx.format_shortcut(&k)),
                None => b,
            })
            .clicked()
        };
        let cmd = |k: Key| Some(KeyboardShortcut::new(Modifiers::COMMAND, k));
        // As Revit's: New and Open, each of a project or a family.
        SubMenuButton::new(t("New")).ui(ui, |ui| {
            if item(ui, msg!("Project"), cmd(Key::N)) {
                self.new_project();
            }
            if item(ui, msg!("Family…"), None) {
                self.new_family_dialog = Some(bimcraft_core::family::Category::Generic);
            }
        });
        SubMenuButton::new(t("Open")).ui(ui, |ui| {
            if item(ui, msg!("Project…"), cmd(Key::O)) {
                self.guard(Pending::Open, ctx);
            }
            if item(ui, msg!("Family…"), None) {
                self.open_family(ctx);
            }
        });
        self.recent_menu(ui, ctx);
        // On a family tab, Save and Save As are the family document's, and say so: the project is never saved from there.
        let save_as = Some(KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S));
        if self.active_family().is_some() {
            if item(ui, msg!("Save Family"), cmd(Key::S)) {
                self.family_save(false);
            }
            if item(ui, msg!("Save Family As…"), save_as) {
                self.family_save(true);
            }
        } else {
            if item(ui, "Save", cmd(Key::S)) {
                self.save(ctx, None);
            }
            // As Revit's: Save As a project, or as a template New starts projects from.
            SubMenuButton::new(t("Save As")).ui(ui, |ui| {
                if item(ui, msg!("Project…"), save_as) {
                    self.save_as(ctx, None);
                }
                if item(ui, msg!("Template…"), None) {
                    self.save_as_template(ctx);
                }
            });
            // As in Settings > Files: kept for every save after.
            ui.checkbox(&mut self.compressed_save, t("Compressed save"))
                .on_hover_text(t("⚠ A compressed project is much smaller, but saving and opening it take longer."));
        }
        if !self.autosave.candidates.is_empty() && item(ui, msg!("Recover Autosave…"), None) {
            self.autosave.show_recovery = true;
        }
        SubMenuButton::new(t("Export")).ui(ui, |ui| {
            let shortcut = ctx.format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::P));
            if ui.add(egui::Button::new(t("Export…")).shortcut_text(shortcut)).clicked() {
                self.open_export(None);
            }
            if ui.button(t("Publisher…")).clicked() {
                self.open_publisher();
            }
            if ui.button(t("Print Set…")).clicked() {
                self.open_print_sets(None);
            }
        });
        self.report_menu(ui);
        self.update_menu(ui);
        ui.separator();
        if item(ui, msg!("Settings…"), Some(KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma))) {
            self.settings_page = Some(settings::Page::Interface);
        }
        ui.separator();
        if item(ui, msg!("Exit"), None) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// Ribbon buttons that pick tools, under the panel's name.
    /// The Select panel each tab starts with: Modify, and Revit's Filter while something is selected, to keep some of it by
    /// category or by the values of a parameter they all have.
    pub(super) fn select_panel(&mut self, ui: &mut Ui) {
        // The Tools palette draws it once, over the tabs it shows.
        if ribbon::skipping_select() {
            return;
        }
        panel(ui, msg!("Select"), |ui| {
            if big_button(ui, Icon::Modify, "Modify", structure::same_tool(&self.tool, &Tool::Modify), msg!("Modify (MD): select elements"))
                .clicked()
            {
                self.set_tool(Tool::Modify);
            }
            if !self.selection.is_empty() {
                let tip = msg!("Filter: keep some of the selection, by category or by the values of a parameter they all have");
                if big_button(ui, Icon::Filter, "Filter", self.selection_filter.is_some(), tip).clicked() {
                    self.open_filter();
                }
            }
        });
        // Edit Group's Add, Remove, Finish and Cancel, beside Select on every tab while a group is edited.
        self.edit_group_panel(ui);
    }

    pub(super) fn tools(&mut self, ui: &mut Ui, name: &str, tools: Tools) {
        panel(ui, name, |ui| {
            for (icon, label, tip, tool) in tools {
                // In the panel's list and the palette only: the ribbon has no width to spare for it, and the Wall tool's Type
                // Selector offers the same types.
                if *label == CURTAIN_TOOL && !ribbon::listing() {
                    continue;
                }
                // Wall and Curtain Wall are one tool, told apart by the type it draws.
                let curtain_type =
                    self.types.get("wall").is_some_and(|n| self.session.model.types.wall.get(n).is_some_and(|t| t.curtain.is_some()));
                let wall = matches!(tool, Tool::Wall(_));
                let active = structure::same_tool(&self.tool, tool) && (!wall || curtain_type == (*label == CURTAIN_TOOL));
                if big_button(ui, *icon, label, active, tip).clicked() {
                    if wall && curtain_type != (*label == CURTAIN_TOOL) {
                        let m = &self.session.model;
                        let name = if *label == CURTAIN_TOOL {
                            m.types.wall.iter().find(|(_, t)| t.curtain.is_some()).map(|(n, _)| n.clone())
                        } else {
                            m.default_type("wall").map(String::from)
                        };
                        if let Some(name) = name {
                            self.types.insert("wall", name);
                        }
                    }
                    self.set_tool(tool.clone());
                }
            }
        });
    }

    pub(super) fn massing_tab(&mut self, ui: &mut Ui) {
        let tip = msg!("Mass (MS): click the corners of the footprint; Enter, or the first corner again, finishes; Esc cancels");
        let shown = !self.graphics_now().resolved(&self.session.model).categories.get("mass").is_some_and(|o| o.hidden);
        panel(ui, msg!("Conceptual Mass"), |ui| {
            if big_button(ui, Icon::Mass, "Mass", structure::same_tool(&self.tool, &Tool::Mass(Vec::new())), tip).clicked() {
                self.set_tool(Tool::Mass(Vec::new()));
            }
            let tip = msg!("Show Mass (MH): hides the masses in this view, or shows them again");
            if big_button(ui, Icon::Visibility, "Show Mass", shown, tip).clicked() {
                self.show_mass();
            }
        });
        let selected = !self.selected_masses().is_empty();
        panel(ui, msg!("Model by Face"), |ui| {
            ui.add_enabled_ui(selected, |ui| {
                for (icon, label, tip, command) in [
                    (Icon::Floor, "Mass Floors", msg!("Mass Floors (MF): a floor at each level the selected masses cross"), "mass_floors"),
                    (
                        Icon::Wall,
                        "Wall by Face",
                        msg!("Wall by Face (WB): a wall on each edge of the selected masses' footprints"),
                        "wall_by_face",
                    ),
                    (Icon::Floor, "Floor by Face", msg!("Floor by Face (FB): a floor on the selected masses' top faces"), "floor_by_face"),
                    (Icon::Roof, "Roof by Face", msg!("Roof by Face (RB): a roof on the selected masses' top faces"), "roof_by_face"),
                    (
                        Icon::Align,
                        "Update to Face",
                        msg!("Update to Face (UF): the walls, floors and roofs made by face from the selected masses follow them again"),
                        "update_by_face",
                    ),
                ] {
                    if big_button(ui, icon, label, false, tip).clicked() {
                        self.by_mass(command);
                    }
                }
            });
        });
        panel(ui, msg!("Modify Site"), |ui| {
            let on = matches!(self.sketch.as_ref().map(|s| s.of), Some(crate::sketch::Of::PropertyLine(_)));
            let tip = msg!("Property Line: sketch the site's boundary; plans draw it dash-dot with its name and area");
            if big_button(ui, Icon::Line, "Property Line", on, tip).clicked() {
                match self.plan_level() {
                    Some(level) => self.start_sketch(crate::sketch::Of::PropertyLine(level), Vec::new()),
                    None => self.status = Status { text: t("Open a plan to sketch a property line in.").into(), error: true },
                }
            }
        });
    }

    /// Show Mass (MH): the masses in the view on screen, hidden if they show and shown if they're hidden.
    pub(super) fn show_mass(&mut self) {
        match self.graphic_view() {
            Some(view) => {
                self.run("show_mass", json!({"view": view}));
            }
            None => self.status = Status { text: t("This view has no graphics to override.").to_string(), error: true },
        }
    }

    /// The masses selected.
    pub(super) fn selected_masses(&self) -> Vec<Id> {
        self.selection.iter().copied().filter(|id| matches!(self.session.model.elements.get(id), Some(Element::Mass(_)))).collect()
    }

    /// A Model by Face button or shortcut: `command` for each mass selected.
    pub(super) fn by_mass(&mut self, command: &str) {
        let masses = self.selected_masses();
        if masses.is_empty() {
            self.status = Status { text: t("Select a mass first.").into(), error: true };
        }
        for id in masses {
            self.run(command, json!({"mass": id}));
        }
    }

    pub(super) fn architecture_tab(&mut self, ui: &mut Ui) {
        self.select_panel(ui);
        self.tools(
            ui,
            msg!("Build"),
            &[
                (Icon::Wall, "Wall", msg!("Wall (WA): each click builds a wall; Enter or Esc ends the chain"), Tool::Wall(Vec::new())),
                (
                    Icon::Wall,
                    CURTAIN_TOOL,
                    msg!("Curtain Wall: a wall divided by its type's pattern into panels and mullions"),
                    Tool::Wall(Vec::new()),
                ),
                (Icon::Door, "Door", msg!("Door (DR): click a wall"), Tool::Door),
                (Icon::Window, "Window", msg!("Window (WN): click a wall"), Tool::Window),
                (Icon::Column, "Column", msg!("Column (CL): click where it stands"), Tool::Column),
                (Icon::Component, "Component", msg!("Component (CM): a family's type, where you click; Space turns it"), Tool::Component),
                (Icon::Roof, "Roof", msg!("Roof by Footprint: click inside the walls to roof them, on the level above"), Tool::Roof),
                (
                    Icon::ExtrusionRoof,
                    msg!("Roof by Extrusion"),
                    msg!(
                        "Roof by Extrusion: click a line's start and end, then how far across it's swept; its profile rises from the line"
                    ),
                    Tool::ExtrusionRoof(Vec::new()),
                ),
                (Icon::Floor, "Floor", msg!("Floor: click inside the walls to floor them"), Tool::Floor),
                (Icon::Ceiling, "Ceiling", msg!("Ceiling: click inside a room for a ceiling out to its walls"), Tool::Ceiling),
            ],
        );
        self.tools(
            ui,
            msg!("Circulation"),
            &[
                (
                    Icon::Stair,
                    "Stair",
                    msg!("Stair: click where the stair starts, then where each flight or landing ends"),
                    Tool::Stair(Vec::new()),
                ),
                (
                    Icon::Ramp,
                    "Ramp",
                    msg!("Ramp: click where it starts, then where its run ends; a landing turns it"),
                    Tool::Ramp(Vec::new()),
                ),
                (
                    Icon::Railing,
                    "Railing",
                    msg!("Railing: click a stair or a ramp for one down each side, or click a path and press Enter"),
                    Tool::Railing(Vec::new()),
                ),
            ],
        );
        self.tools(
            ui,
            msg!("Room & Area"),
            &[
                (Icon::Room, "Room", msg!("Room (RM): click inside walls"), Tool::Room),
                (
                    Icon::RoomSeparator,
                    msg!("Room Separator"),
                    msg!("Room Separator: lines that bound rooms as walls do, to split an open space; click from point to point"),
                    Tool::RoomSeparator(None),
                ),
            ],
        );
        self.tools(
            ui,
            msg!("Opening"),
            &[
                (
                    Icon::Shaft,
                    msg!("Shaft"),
                    msg!("Shaft Opening: click two opposite corners; it cuts the floors, ceilings and roofs it passes through"),
                    Tool::Shaft(None),
                ),
                (
                    Icon::Dormer,
                    "Dormer",
                    msg!("Dormer: click a roof's slope where its front wall goes; the roof opens under it"),
                    Tool::Dormer,
                ),
            ],
        );
        // Datum, and the Work Plane's Set and Ref Plane beside its levels and grids, as Revit's Work Plane panel has them.
        let datum: Tools = &[
            (Icon::Level, "Level", msg!("Level (LL): a new level at an elevation"), Tool::Level),
            (Icon::Grid, "Grid", msg!("Grid (GR): click its two ends"), Tool::Grid(None)),
        ];
        panel(ui, msg!("Datum"), |ui| {
            for (icon, label, tip, tool) in datum {
                let active = structure::same_tool(&self.tool, tool);
                if big_button(ui, *icon, label, active, tip).clicked() {
                    self.set_tool(tool.clone());
                }
            }
            self.work_plane_set(ui);
            let plane = Tool::ReferencePlane(None);
            let tip = msg!("Reference Plane (RP): click its two ends; work plane-based components are placed on it and move with it");
            if big_button(ui, Icon::RefPlane, msg!("Ref Plane"), structure::same_tool(&self.tool, &plane), tip).clicked() {
                self.set_tool(plane);
            }
        });
    }

    /// Annotate > Dimension, as Revit's: Aligned and Linear big, the others small beside them, in two rows.
    pub(super) fn dimension_panel(&mut self, ui: &mut Ui) {
        let big: [(Icon, &str, &str, Tool); 2] = [
            (
                Icon::Dimension,
                msg!("Aligned"),
                msg!(
                    "Aligned Dimension (DI): pick parallel wall faces, wall ends, doors, windows or grids, or endpoints, then click \
                     where the dimension line goes"
                ),
                Tool::Dimension(DimMode::Aligned, Vec::new()),
            ),
            (
                Icon::Linear,
                msg!("Linear"),
                msg!(
                    "Linear Dimension: pick endpoints (wall ends and corners, line ends, grid ends), then click where it goes: \
                     horizontal or vertical as the cursor lies"
                ),
                Tool::Dimension(DimMode::Auto, Vec::new()),
            ),
        ];
        let small: [(Icon, &str, &str, Tool); 7] = [
            (
                Icon::Angular,
                msg!("Angular"),
                msg!("Angular Dimension: pick two lines that meet, then click where the arc goes"),
                Tool::Angular(Vec::new()),
            ),
            (
                Icon::Radial,
                msg!("Radial"),
                msg!("Radial Dimension: pick a round column, a curved wall, a circle or an arc, then click where the radius goes"),
                Tool::Round(DimKind::Radial, Vec::new()),
            ),
            (
                Icon::Diameter,
                msg!("Diameter"),
                msg!("Diameter Dimension: pick a round column, a curved wall, a circle or an arc, then click where it goes"),
                Tool::Round(DimKind::Diameter, Vec::new()),
            ),
            (
                Icon::ArcLength,
                msg!("Arc Length"),
                msg!("Arc Length Dimension: pick a curved wall or an arc, then click where the dimension's arc goes"),
                Tool::Round(DimKind::ArcLength, Vec::new()),
            ),
            (
                Icon::Spot,
                "Spot Elevation",
                msg!("Spot Elevation (EL): click a floor, a roof or a stair; in a section, a point"),
                Tool::Spot,
            ),
            (
                Icon::SpotSlope,
                msg!("Spot Slope"),
                msg!("Spot Slope: click a floor or a roof in a plan; an arrow points downhill with how steeply its top falls"),
                Tool::SpotSlope,
            ),
            (
                Icon::SpotCoordinate,
                "Spot Coordinate",
                msg!(
                    "Spot Coordinate (PC): click a point in a plan, then where its leader ends; it reads north, east and the elevation as its type says"
                ),
                Tool::SpotCoordinate(None),
            ),
        ];
        panel(ui, "Dimension", |ui| {
            for (icon, label, tip, tool) in &big {
                if big_button(ui, *icon, label, structure::same_tool(&self.tool, tool), tip).clicked() {
                    self.set_tool(tool.clone());
                }
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for row in small.chunks(4) {
                    clipboard::row(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 1.0;
                        for (icon, label, tip, tool) in row {
                            if small_button(ui, *icon, label, structure::same_tool(&self.tool, tool), tip).clicked() {
                                self.set_tool(tool.clone());
                            }
                        }
                    });
                }
            });
        });
    }

    pub(super) fn annotate_tab(&mut self, ui: &mut Ui) {
        self.select_panel(ui);
        self.dimension_panel(ui);
        self.detail_panel(ui);
        self.region_panel(ui);
        self.tools(
            ui,
            "Text",
            &[
                (Icon::Text, "Text", msg!("Text (TX): type the note in the Options Bar, then click where it goes"), Tool::Text),
                (Icon::Schedule, "TextTable", msg!("TextTable: click a sheet, then edit its Markdown table"), Tool::Table),
                (Icon::Legend, "Legend", msg!("Legend: click a sheet to list a category's types with a sample beside each"), Tool::Legend),
                (Icon::Text, "Note Block", msg!("Note Block: click a sheet to write a numbered list of notes"), Tool::NoteBlock),
            ],
        );
        self.tools(
            ui,
            "Measure",
            &[(
                Icon::Measure,
                "Measure",
                msg!("Measure (ME): click two points; their length and angle read beside the ruler between them. In the 3D view, any two points of the model, whatever the work plane"),
                Tool::Measure(None),
            )],
        );
        panel(ui, "Tag", |ui| {
            let tip =
                msg!("Tag by Category (TG): click an element to tag it with its type, a door's or window's mark, or the field in Label");
            if big_button(ui, Icon::Tag, "Tag by Category", self.tool == Tool::Tag, tip).clicked() {
                self.set_tool(Tool::Tag);
            }
            if big_button(ui, Icon::TagAll, "Tag All", false, "Tag every door and window in this view that has no tag").clicked() {
                self.tag_all();
            }
        });
        // Revit's Symbol panel is the tab's last, so it gives way before Tag when the ribbon is narrow.
        ui.add_enabled_ui(self.plan_key().is_some(), |ui| {
            self.tools(
                ui,
                "Symbols",
                &[(
                    Icon::NorthArrow,
                    msg!("North Arrow"),
                    msg!("North Arrow: click in a plan to place an arrow pointing to true north"),
                    Tool::NorthArrow,
                )],
            );
        });
    }

    /// A Callout of the fragment from `a` to `b` on `parent`: its view, and the boundary and mark on the parent.
    pub(crate) fn make_callout(&mut self, parent: Id, a: P2, b: P2) -> bool {
        let Some(scale) = self.drawing.detail_scale.trim().parse::<f64>().ok().filter(|n| (1.0..=50.0).contains(n)) else {
            self.status =
                Status { text: tf("callout: `{}` is not a scale from 1 to 50", &[self.drawing.detail_scale.trim()]), error: true };
            return false;
        };
        let (lo, hi) = (P2(a.0.min(b.0), a.1.min(b.1)), P2(a.0.max(b.0), a.1.max(b.1)));
        let mut p = json!({"parent": parent, "region": [[lo.0, lo.1], [hi.0, hi.1]], "scale": scale});
        if !self.drawing.detail_name.trim().is_empty() {
            p["name"] = json!(self.drawing.detail_name.trim());
        }
        if !self.drawing.detail_number.trim().is_empty() {
            p["number"] = json!(self.drawing.detail_number.trim());
        }
        match self.run("detail_view", p) {
            Some(made) => {
                let name = made["name"].as_str().unwrap_or_default().to_string();
                self.status = Status {
                    text: tf("Callout `{}` made: open it from the Project Browser, or double-click its mark", &[&name]),
                    error: false,
                };
                true
            }
            None => false,
        }
    }

    /// Duplicate View (DP): a new plan view of the plan on screen (`mode` as the command says), opened as the kind of plan it
    /// was made from.
    pub(crate) fn duplicate_plan(&mut self, mode: &'static str) {
        match self.plan_key() {
            Some(key) => self.duplicate_view_of(key, mode),
            None => self.status = Status { text: t("Duplicate View: open a plan first").into(), error: true },
        }
    }

    /// A duplicate of view `key`: sections open as sections, elevations keep their type, plans the kind of plan (floor or
    /// ceiling) on screen.
    pub(crate) fn duplicate_view_of(&mut self, key: Id, mode: &'static str) {
        if let Some(id) = self.run("duplicate_view", json!({"view": key, "mode": mode})).and_then(|r| r["id"].as_u64()) {
            self.open_sheet(if matches!(self.session.model.elements.get(id), Some(Element::Section(_) | Element::Elevation(_))) {
                Sheet::Section(id)
            } else if matches!(self.sheet, Sheet::Ceiling(_)) {
                Sheet::Ceiling(id)
            } else {
                Sheet::Plan(id)
            });
        }
    }

    /// Tag All: the doors and windows of the plan's level that have no tag yet.
    pub(super) fn tag_all(&mut self) {
        if let Sheet::Plan(level) | Sheet::Ceiling(level) = self.sheet {
            self.run("tag", json!({"level": level, "leader": self.tag_leader}));
        }
    }

    pub(super) fn view_tab(&mut self, ui: &mut Ui) {
        panel(ui, "Graphics", |ui| {
            let tip = msg!("Visibility/Graphics (VV): what this view hides, and how it draws the rest, by category, filter and element");
            let on = self.graphic_view().is_some();
            if ui
                .add_enabled_ui(on, |ui| big_button(ui, Icon::Visibility, "Visibility/Graphics", self.vg_dialog.is_some(), tip))
                .inner
                .clicked()
            {
                self.open_graphics(0);
            }
            let tip = msg!("Filters (FT): rules that pick out elements for a view to hide or draw another way");
            if big_button(ui, Icon::Filter, "Filters", self.filters_dialog.is_some(), tip).clicked() {
                self.filters_dialog = Some(graphics::FiltersDialog::default());
            }
            let tip = msg!("View Templates (VT): a view's settings under a name, for other views to follow");
            if big_button(ui, Icon::Template, "View Templates", self.templates_dialog.is_some(), tip).clicked() {
                self.open_templates();
            }
            if small_button(ui, Icon::ThinLines, "Thin Lines", self.thin, "Thin Lines (TL): every line one pixel wide").clicked() {
                self.thin = !self.thin;
            }
            let dark = style::dark();
            let tip = msg!("Choose a theme, including a dark interface with a light canvas");
            let r = small_button(ui, Icon::Theme, "Dark Mode", dark, tip);
            let at = r.rect.right_top() + vec2(-8.0, 9.0);
            ui.painter().add(egui::Shape::convex_polygon(
                vec![at + vec2(-3.0, -2.0), at + vec2(3.0, -2.0), at + vec2(0.0, 2.0)],
                pal().icon,
                Stroke::NONE,
            ));
            ribbon::choices(ui, &r, false, |ui| self.theme_choices(ui, true));
            // A plan's or a section's crop region: on to what it shows, or off.
            let view = match self.sheet {
                Sheet::Plan(id) | Sheet::Section(id) => Some(id),
                _ => None,
            };
            let cropped = view.is_some_and(|id| match self.session.model.elements.get(id) {
                Some(Element::Level(_) | Element::PlanView(_)) => self.session.model.crop_of(id).is_some(),
                Some(Element::Section(v) | Element::Elevation(v)) => v.crop.is_some(),
                _ => false,
            });
            let tip = msg!("Crop View: show only the crop region; drag its edges by their grips");
            if ui.add_enabled_ui(view.is_some(), |ui| big_button(ui, Icon::Crop, "Crop View", cropped, tip)).inner.clicked()
                && let Some(id) = view
            {
                self.run("crop", if cropped { json!({"view": id, "region": null}) } else { json!({"view": id}) });
            }
        });
        panel(ui, "Create", |ui| {
            if big_button(ui, Icon::View3D, "3D View", self.sheet == Sheet::View3D, "Open the default 3D view").clicked() {
                self.open_3d(None);
            }
            let tip = msg!(
                "Duplicate View (DP): a new plan of this level with its own annotation; with detailing, it starts with this plan's; as a dependent, it follows this plan's range and graphics"
            );
            let r = ui.add_enabled_ui(self.plan_key().is_some(), |ui| big_button(ui, Icon::Copy, "Duplicate View", false, tip)).inner;
            ribbon::choices(ui, &r, false, |ui| {
                for (label, mode) in
                    [("Duplicate", "duplicate"), ("Duplicate with Detailing", "detailing"), ("Duplicate as Dependent", "dependent")]
                {
                    if ui.button(t(label)).clicked() {
                        self.duplicate_plan(mode);
                    }
                }
            });
            let tip = msg!(
                "Callout: click two opposite corners of a fragment on a plan, a section or an elevation; a larger view of it is made at the Options Bar's scale, and its callout and boundary stay on this view"
            );
            let can_callout = match self.sheet {
                Sheet::Plan(id) | Sheet::Section(id) => !matches!(self.session.model.elements.get(id), Some(Element::DetailView(_))),
                _ => false,
            };
            if ui
                .add_enabled_ui(can_callout, |ui| {
                    big_button(ui, Icon::DetailView, "Callout", matches!(self.tool, Tool::DetailView(_)), tip)
                })
                .inner
                .clicked()
            {
                self.set_tool(Tool::DetailView(None));
            }
            let tip = msg!("Section (CR): click its start, then its end; it looks to the left of the line");
            if big_button(ui, Icon::Section, "Section", matches!(self.tool, Tool::Section(_)), tip).clicked() {
                self.set_tool(Tool::Section(None));
            }
            let tip = msg!("Elevation: click a wall, a line or a slab's edge to look at, the project's or a link's");
            if big_button(ui, Icon::Elevation, "Elevation", self.tool == Tool::Elevation, tip).clicked() {
                self.set_tool(Tool::Elevation);
            }
            let tip = msg!("Camera: click where its eye stands, then what it looks at: a 3D view in perspective from there");
            if big_button(ui, Icon::Camera, "Camera", matches!(self.tool, Tool::Camera(_)), tip).clicked() {
                self.set_tool(Tool::Camera(None));
            }
            let r = big_button(ui, Icon::Schedule, "Schedules", false, "Make a schedule, or open one");
            ribbon::choices(ui, &r, false, |ui| {
                if ui.button(t("Schedule/Quantities…")).clicked() {
                    self.new_schedule = Some(properties::NewSchedule::default());
                }
                if ui.button(t("Material Takeoff…")).clicked() {
                    self.new_takeoff = Some(takeoff::NewTakeoff::new(&self.session.model));
                }
                ui.separator();
                for (cat, name) in SCHEDULES {
                    if ui.button(t(name)).clicked() {
                        self.open_sheet(Sheet::Schedule(cat));
                    }
                }
                let made: Vec<(Id, String)> =
                    self.schedules().into_iter().chain(self.panel_schedules()).map(|(id, n)| (id, n.to_string())).collect();
                for (id, name) in made {
                    if ui.button(name).clicked() {
                        self.open_sheet(Sheet::Table(id));
                    }
                }
            });
        });
        panel(ui, msg!("Sheet Composition"), |ui| {
            if big_button(ui, Icon::Sheet, "Sheet", false, "A new sheet, with a title block").clicked()
                && let Some(id) = self.run("sheet", json!({})).and_then(|made| made["id"].as_u64())
            {
                self.open_sheet(Sheet::Paper(id));
            }
            let tip = msg!("Title Blocks (TB): your own, read from a DXF or typed, with fields each sheet or the whole project fills in");
            if big_button(ui, Icon::Sheet, "Title Blocks", self.title_blocks_dialog.is_some(), tip).clicked() {
                self.open_title_blocks(None);
            }
            let sheet = match self.sheet {
                Sheet::Paper(id) => Some(id),
                _ => None,
            };
            let tip = msg!("Put a view on this sheet: one not on a sheet yet");
            let r = ui.add_enabled_ui(sheet.is_some(), |ui| big_button(ui, Icon::PlaceView, "Place View", false, tip)).inner;
            if let Some(sheet) = sheet {
                let views = self.unplaced_views();
                ribbon::choices(ui, &r, false, |ui| {
                    if views.is_empty() {
                        ui.label(t("Every view is on a sheet."));
                    }
                    for (view, label) in views {
                        if ui.button(label).clicked() {
                            let mut p = json!({"sheet": sheet, "view": view});
                            // The 3D view as it's turned on screen.
                            if let (Some("{3D}"), Some(c)) = (p["view"].as_str(), self.orbit.camera) {
                                (p["azimuth"], p["elevation"]) = (json!(c.azimuth), json!(c.elevation));
                            }
                            self.run("place", p);
                        }
                    }
                });
            }
        });
        panel(ui, "Windows", |ui| {
            if big_button(ui, Icon::CloseInactive, "Close Inactive", false, "Close every view but this one").clicked() {
                let active = self.sheet;
                self.views.retain(|v| *v == active);
                self.floating.retain(|f| f.sheet == active);
                self.arrange = dock::Arrange::Tabs;
            }
            let tiled = self.arrange == dock::Arrange::Tile;
            let tip = msg!("Tile Views: every open view in an equal cell, four of them in the four corners");
            let tile = ui.add_enabled_ui(self.project_views() >= 2, |ui| big_button(ui, Icon::Tile, "Tile Views", tiled, tip));
            if tile.inner.clicked() {
                self.tile_views();
            }
            let float_or_split = !self.floating.is_empty() || self.arrange != dock::Arrange::Tabs;
            let tip = msg!("Dock All Views: every floating view back onto the tab bar, in one view under the tabs");
            let dock = ui.add_enabled_ui(float_or_split, |ui| big_button(ui, Icon::DockAll, "Dock All Views", false, tip));
            if dock.inner.clicked() {
                self.dock_all_views();
            }
            let tip = msg!("Show or hide the palettes, and pick the interface's language");
            let r = big_button(ui, Icon::Interface, "User Interface", false, tip);
            ribbon::choices(ui, &r, false, |ui| {
                for p in dock::Palette::switchable() {
                    let mut on = self.docking.shown(p);
                    if ui.checkbox(&mut on, p.title()).changed() {
                        self.show_palette(p, on);
                    }
                }
                ui.separator();
                ui.label(RichText::new(t("Language")).color(pal().muted));
                for l in Lang::ALL {
                    if ui.selectable_label(self.lang == l, l.label()).clicked() {
                        self.set_lang(ui.ctx(), l);
                    }
                }
            });
            // Last, so a narrow window hands it to the panel's list before User Interface (File > Export has it too).
            if big_button(ui, Icon::Sheet, "Publisher", self.publisher.is_some(), "Open publishing sets and export their print sets")
                .clicked()
            {
                self.open_publisher();
            }
        });
    }

    /// Manage: the project's settings, as Revit's tab has them.
    /// Insert: what comes into the project from other files, as Revit's tab. Link: other projects, and laser scans.
    pub(super) fn insert_tab(&mut self, ui: &mut Ui) {
        panel(ui, msg!("Link"), |ui| {
            let tip = msg!(
                "Link Model (LK): another project, a BIMCraft file or an IFC, shown in this one as a reference that can't be edited: halftone in the plans, the sections and the 3D view, and snapped to"
            );
            if big_button(ui, Icon::Link, "Link Model", false, tip).clicked() {
                self.link_dialog = true;
            }
            let tip = msg!(
                "Point Cloud: laser scans (PTS, XYZ, PLY, LAS or E57) brought into the project, one file or a survey's stations as one scan, drawn in the 3D view, plans and sections and snapped to"
            );
            if big_button(ui, Icon::PointCloud, "Point Cloud", self.cloud_box.is_some(), tip).clicked() {
                self.cloud_dialog = true;
            }
            let tip = msg!(
                "Link CAD: a DWG or DXF drawing shown in the plans of a level, read again from its file on Reload and when the project opens"
            );
            if big_button(ui, Icon::LinkCad, "Link CAD", self.cad_box.as_ref().is_some_and(|b| b.linked()), tip).clicked() {
                self.cad_dialog = Some(true);
            }
            let tip = msg!(
                "Manage Links: every linked model, IFC, CAD drawing, point cloud and 3D model, its path and status and how many instances place it; Reload, Reload From and Unload"
            );
            if big_button(ui, Icon::Link, "Manage Links", self.manage_links.is_some(), tip).clicked() {
                self.open_manage_links();
            }
        });
        panel(ui, msg!("Import"), |ui| {
            let tip = msg!(
                "Import CAD: a DWG or DXF drawing brought into the project, drawn under the model in the plans of a level, its layers, colours and linetypes kept, and snapped to"
            );
            if big_button(ui, Icon::ImportCad, "Import CAD", self.cad_box.as_ref().is_some_and(|b| !b.linked()), tip).clicked() {
                self.cad_dialog = Some(false);
            }
            let tip = msg!(
                "Import 3D Model: an OBJ or glTF file's objects brought into the project as Generic Model families, each placed where the file has it on this plan's level, with its materials' colours"
            );
            if big_button(ui, Icon::Component, "Import 3D Model", false, tip).clicked() {
                self.import_mesh_dialog(ui.ctx());
            }
            let tip = msg!(
                "Import IFC: an IFC file's elements brought into this project as its own, to be edited, on its levels where they have the same name; Link Model shows one without bringing it in"
            );
            if big_button(ui, Icon::ImportCad, "Import IFC", self.opening_busy(), tip).clicked() {
                self.import_ifc_dialog(ui.ctx());
            }
            let tip = msg!(
                "Image: a PNG or JPEG picture placed under the model in the plans of this plan's level, moved and sized as an element"
            );
            let r = big_button(ui, Icon::Component, "Image", false, tip);
            ribbon::choices(ui, &r, false, |ui| {
                if ui.button(t("Import Image…")).clicked() {
                    self.image_dialog(ui.ctx(), false, false);
                }
                if ui.button(t("Link Image…")).clicked() {
                    self.image_dialog(ui.ctx(), true, false);
                }
            });
            let tip = msg!(
                "PDF: a PDF's first page placed under the model in the plans of this plan's level, at its paper's size at the plan's scale, so a drawing printed at that scale lies true"
            );
            let r = big_button(ui, Icon::Sheet, "PDF", false, tip);
            ribbon::choices(ui, &r, false, |ui| {
                if ui.button(t("Import PDF…")).clicked() {
                    self.image_dialog(ui.ctx(), false, true);
                }
                if ui.button(t("Link PDF…")).clicked() {
                    self.image_dialog(ui.ctx(), true, true);
                }
            });
        });
        panel(ui, msg!("Reality Capture"), |ui| {
            let tip = msg!(
                "Kinect Capture: import a Kinect / HomeMaker capture.json bundle (plan DXF, point cloud, 3D mesh, and Toposolid terrain)"
            );
            if big_button(ui, Icon::PointCloud, "Kinect Capture", self.capture_box.is_some(), tip).clicked() {
                self.import_capture_dialog(ui.ctx());
            }
            let tip = msg!(
                "ODM Scan: import an OpenDroneMap / WebODM photogrammetry folder, .obj, or .zip archive (wall slice, colored cloud, mesh, and terrain)"
            );
            let r = big_button(ui, Icon::ImportCad, "ODM Scan", self.odm_box.is_some(), tip);
            ribbon::choices(ui, &r, false, |ui| {
                if ui.button(t("Import ODM Folder…")).clicked() {
                    self.import_odm_folder_dialog(ui.ctx());
                }
                if ui.button(t("Import ODM OBJ / ZIP…")).clicked() {
                    self.import_odm_file_dialog(ui.ctx());
                }
            });
            let tip = msg!(
                "Align & Seat: move, rotate, Move House on plan, and vertically auto-seat imported reality captures under the building footprint"
            );
            if big_button(ui, Icon::Align, "Align & Seat", self.capture_align_box.is_some(), tip).clicked() {
                self.open_capture_align_box(None);
            }
            let tip = msg!(
                "Deviation Heatmap: measure as-built distance from a Kinect or ODM capture to the BIM model and display a color-coded 3D heatmap"
            );
            if big_button(ui, Icon::View3D, "Deviation", self.deviation_box.is_some(), tip).clicked() {
                self.open_deviation_box(None);
            }
        });
    }
}
