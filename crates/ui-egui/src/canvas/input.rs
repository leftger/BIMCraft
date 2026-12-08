#[allow(unused_imports)]
use super::*;

impl BimApp {
    /// Where `response` was clicked this frame: a press and release a few points apart, as egui has
    /// it. A press that travels further before the button comes up is no click to egui (a drag if
    /// the frames let it be, which Modify moves or boxes with); it is a click where it began for
    /// every other tool, since fast drawing clicks on the move and no tool has a use for a drag,
    /// and for Modify when the button came up quickly ([`QUICK`]).
    pub(crate) fn clicked_at(&self, response: &Response) -> Option<Pos2> {
        // A view drawn as it is takes no clicks: the first makes it the active view.
        if self.passive {
            return None;
        }
        if response.clicked() {
            return response.interact_pointer_pos();
        }
        self.canvas.lifted.filter(|(_, quick)| *quick || self.tool != Tool::Modify || self.sketch.is_some()).map(|(at, _)| at)
    }

    /// A drag has begun on `id`: it is selected, and the selection it replaces is kept for
    /// [`BimApp::finish_drag`].
    pub(crate) fn grab(&mut self, id: Id) {
        self.canvas.prior = None;
        if !self.selection.contains(&id) {
            self.canvas.prior = Some(std::mem::replace(&mut self.selection, vec![id]));
            self.raise_context();
        }
    }

    /// A drag has stopped: whether it is to be finished (moved, boxed). It isn't if the hand was
    /// clicking on the move, and then the selection the drag's start replaced comes back, for the
    /// click to pick from.
    pub(crate) fn finish_drag(&mut self) -> bool {
        let prior = self.canvas.prior.take();
        let quick = self.canvas.quick();
        if let (true, Some(prior)) = (quick, prior) {
            self.selection = prior;
        }
        !quick
    }

    /// Where a point picked at pixel `at` lands, with the points `from` already picked: on what
    /// the plan has there, a guide at an angle from the last of them, a wall's own line — the face `Tab` chose, else the
    /// nearest of its exterior face, its centre line and its interior face — or the nearest 10 mm, as Manage > Snaps
    /// says. `square` keeps the step from the last horizontal or vertical.
    pub(crate) fn snap(&self, m: &Model, level: Id, v: &View, at: (f32, f32), from: &[P2], square: bool) -> Found {
        let reach = Reach { point: SNAP / v.scale, line: f64::from(PICK) / v.scale };
        // Drafting a stair, the stairs there offer only their location lines' corners; Tab's wall face holds while the pointer is on it.
        let snaps = Snaps { stair_corners: matches!(self.tool, Tool::Stair(_)), preferred_face: self.canvas.wall_face, ..self.snaps_now() };
        // A camera's mark is a symbol, not a set of snap points: anywhere on it lands on its eye.
        if snaps.endpoint
            && let Some((id, eye)) = render::camera_at(m, level, v, at)
        {
            return Found { at: eye, kind: Kind::Endpoint, guide: None, source: Some(id), face: None };
        }
        let view = self.plan_key().unwrap_or(level);
        let found = match &self.sketch {
            Some(sk) => {
                let editing = match sk.of {
                    crate::sketch::Of::Edit(id) => Some(id),
                    _ => None,
                };
                snap::in_sketch(m, snap::Sketch { view, lines: &sk.lines, editing }, v.mm(at), reach, from, square, &snaps)
            }
            None => snap::snap_with(m, view, v.mm(at), reach, from, square, &snaps, self.underlay.segments(view)),
        };
        if matches!(found.kind, Kind::Free | Kind::Angle)
            && !square
            && self.snap_once.is_none()
            && self.grid_snapping
            // A wall of a Fixed Grid has its pattern's lengths: a background grid would fight them.
            && self.drawing_fixed_curtain().is_none()
            && let Some(at) = self.background_grid().nearest(v.mm(at))
        {
            // The lattice is a place for a free point, not a crossing of two model lines: a guide may still take it.
            return Found { at, kind: Kind::Free, guide: None, source: None, face: None };
        }
        found
    }

    /// [`snap`](Self::snap), but what `avoid` names lends nothing: the end of a drag snaps to the rest of the plan, never to
    /// the element it is moving, which still stands where it began.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn snap_without(&self, m: &Model, level: Id, v: &View, at: (f32, f32), from: &[P2], square: bool, avoid: &[Id]) -> Found {
        let reach = Reach { point: SNAP / v.scale, line: f64::from(PICK) / v.scale };
        let snaps = Snaps { stair_corners: matches!(self.tool, Tool::Stair(_)), preferred_face: self.canvas.wall_face, ..self.snaps_now() };
        if snaps.endpoint
            && let Some((id, eye)) = render::camera_at(m, level, v, at)
            && !avoid.contains(&id)
        {
            return Found { at: eye, kind: Kind::Endpoint, guide: None, source: Some(id), face: None };
        }
        let view = self.plan_key().unwrap_or(level);
        let avoid: std::collections::BTreeSet<Id> = avoid.iter().copied().collect();
        let found = match &self.sketch {
            Some(sk) => {
                let editing = match sk.of {
                    crate::sketch::Of::Edit(id) => Some(id),
                    _ => None,
                };
                snap::in_sketch(m, snap::Sketch { view, lines: &sk.lines, editing }, v.mm(at), reach, from, square, &snaps)
            }
            None => snap::snap_without(m, view, v.mm(at), reach, from, square, &snaps, self.underlay.segments(view), &avoid),
        };
        if matches!(found.kind, Kind::Free | Kind::Angle)
            && !square
            && self.snap_once.is_none()
            && self.grid_snapping
            && self.drawing_fixed_curtain().is_none()
            && let Some(at) = self.background_grid().nearest(v.mm(at))
        {
            return Found { at, kind: Kind::Free, guide: None, source: None, face: None };
        }
        found
    }

    /// Where a point picked at pixel `at` lands with temporary alignment guides, but what `avoid` names lending nothing.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn snap_point_without(&self, m: &Model, level: Id, v: &View, at: (f32, f32), from: &[P2], square: bool, avoid: &[Id]) -> P2 {
        let f = self.snap_without(m, level, v, at, from, square, avoid);
        let alignments = self.alignments_for(m, level, v, &f, from, GuideAt { at: v.mm(at), square });
        Self::on_guide(f, &alignments)
    }

    /// Finds alignment guides (smart snapping) for the point at `cursor`: in the drawing's own context (the chain, the
    /// wall it started on, the grids near the cursor and the marked references) unless `Guides from the whole model`
    /// is on. `from` are the points placed so far: its last is the point being drawn from, its pairs the segments.
    pub(crate) fn alignments(
        &self,
        m: &Model,
        level: Id,
        v: &View,
        cursor: P2,
        from: &[P2],
    ) -> Vec<bimcraft_core::alignment::AlignmentResult> {
        use bimcraft_core::alignment::{AlignmentConfig, AlignmentGuideService};
        let snaps = self.snaps_now();
        if !snaps.alignment_guides {
            return Vec::new();
        }
        let tol = f64::from(snaps.alignment_tolerance) / v.scale;
        let config = AlignmentConfig {
            enabled: true,
            endpoints: snaps.endpoint,
            midpoints: snaps.midpoint,
            faces: true,
            intersections: snaps.intersection,
        };
        let start = from.last().copied();
        let key = self.plan_key().unwrap_or(level);
        // How far out a guide still holds the point it had last frame: 12 px to leave, 8 to enter.
        let wider = |service: &AlignmentGuideService, held: Option<AlignmentAxis>| {
            let Some(held) = held else { return Vec::new() };
            service.find_alignments(cursor, start, tol * 1.5).into_iter().filter(|a| a.axis == held).collect()
        };
        if !snaps.guides_from_whole_model {
            let drawing = crate::guide_refs::Drawing { key, cursor, from, start_edge: self.canvas.start_edge };
            let ctx = crate::guide_refs::context(m, v, drawing, &self.canvas.pins.borrow(), snaps.guides_from_grids);
            let service = AlignmentGuideService::from_context(&ctx, config);
            let mut found = service.find_alignments(cursor, start, tol);
            if found.is_empty() {
                found = wider(&service, self.canvas.last_align.get());
            }
            self.canvas.last_align.set(found.first().map(|a| a.axis));
            return found;
        }
        let mut cache = self.canvas.alignment_cache.borrow_mut();
        let at = std::ptr::from_ref(m) as usize;
        let reuse = cache.as_ref().is_some_and(|c| {
            c.level == level && c.next_id == m.next_id && c.len == m.elements.len() && c.at == at && c.service.config() == &config
        });
        if !reuse {
            let s = AlignmentGuideService::from_model(m, level, config);
            *cache = Some(AlignmentCache { level, next_id: m.next_id, len: m.elements.len(), at, service: s });
        }
        let Some(service) = cache.as_ref().map(|c| &c.service) else { return Vec::new() };
        let mut found = service.find_alignments(cursor, start, tol);
        if found.is_empty() {
            found = wider(service, self.canvas.last_align.get());
        }
        self.canvas.last_align.set(found.first().map(|a| a.axis));
        found
    }

    /// Whether guides and the live drawing's aids are drawn in the refined look (Manage > Snaps).
    pub(crate) fn refined_guides(&self) -> bool {
        self.guide_style == GuideStyle::Refined
    }

    /// Renders visual alignment guide lines, reference markers, and alignment tags: what holds the point, for the cursor's own
    /// glyph to say. `from` is the point being drawn from, whose segment the badge keeps off as it keeps off the rays.
    pub(super) fn show_alignments(&self, sc: &Scene, alignments: &[AlignmentResult], from: Option<P2>) -> Lock {
        self.canvas.badge.set(None);
        // A temporary guide fades out 100 px past the cursor; the plan is never crossed edge to edge by a snap ray.
        let look = GuideLook::of(sc.p, self.refined_guides());
        let along = |d: P2| {
            let (x, y) = sc.v.along(d);
            vec2(x as f32, y as f32)
        };
        sc.p.extend(alignment_shapes(alignments, |p| sc.screen(p), along, look));
        let lock = match alignments {
            [] => Lock::Free,
            [one] => Lock::One(along(one.axis.direction()).normalized()),
            _ => Lock::Cross,
        };
        if let Some(first) = alignments.first() {
            let at = sc.screen(first.snapped_point);
            let text = alignment_tag(alignments);
            if look.refined {
                // What runs through the glyph: the rays, and the segment being drawn, so the pill sits in a clear corner.
                let mut lines: Vec<f32> = alignments.iter().map(|r| along(r.axis.direction()).angle()).collect();
                if let Some(a) = from {
                    lines.push((at - sc.screen(a)).angle());
                }
                self.canvas.badge.set(Some(badge(sc.p, at, text, look.ink, &lines)));
            } else {
                tag(sc.p, at + vec2(12.0, 14.0), Align2::LEFT_TOP, text);
            }
        }
        lock
    }

    /// The alignment guides a pick that landed at `f` takes: a free point any, a point on an angle guide one that keeps it on
    /// that guide (a wall drawn east whose end lines up with another wall's end). A crossing of two guides may take a point
    /// off a wall's face or a line; one guide alone may not, the face under the pointer being the more exact reference then.
    /// `pointer` is where the pointer is, not where the snap rounded it: a point on the 10 mm grid must not decide whether
    /// a guide is near. While `pointer.square` holds a step (Shift), the angle's own point is the one to measure from.
    pub(super) fn alignments_for(&self, m: &Model, level: Id, v: &View, f: &Found, from: &[P2], pointer: GuideAt) -> Vec<AlignmentResult> {
        if !self.snaps_now().alignment_guides {
            return Vec::new();
        }
        let crossing_only = matches!(f.kind, Kind::Nearest);
        if !matches!(f.kind, Kind::Free | Kind::Angle) && !crossing_only {
            return Vec::new();
        }
        let on_guide = |p: P2| {
            f.guide.is_none_or(|g| {
                let (u, d) = (P2(g.angle.to_radians().cos(), g.angle.to_radians().sin()), p - g.from);
                (u.0 * d.1 - u.1 * d.0).abs() <= 0.5
            })
        };
        // A rounded free point is up to 7 mm from the pointer, which is more than a guide's reach when zoomed in; and a
        // single guide's own point must be the pointer's, not the 10 mm one. Shift's line and an angle step are already
        // the point that was asked for.
        let at = if pointer.square || matches!(f.kind, Kind::Angle) { f.at } else { pointer.at };
        let found: Vec<AlignmentResult> =
            self.alignments(m, level, v, at, from).into_iter().filter(|a| on_guide(a.snapped_point)).collect();
        let found = if crossing_only && found.len() < 2 { Vec::new() } else { found };
        // The held guide is one that was drawn, not one the filter took away: the next frame's 12-px leave reads this.
        self.canvas.last_align.set(found.first().map(|a| a.axis));
        found
    }

    /// Where a point picked at pixel `at` lands, including temporary alignment guides.
    pub(crate) fn snap_point(&self, m: &Model, level: Id, v: &View, at: (f32, f32), from: &[P2], square: bool) -> P2 {
        let (f, alignments) = self.landed(m, level, v, at, from, square);
        Self::on_guide(f, &alignments)
    }

    /// The snap at `q`, and the guides it follows: the one landing the preview and the commit both read, so a guide
    /// cannot be drawn and then ignored.
    pub(super) fn landed(&self, m: &Model, level: Id, v: &View, q: (f32, f32), from: &[P2], square: bool) -> (Found, Vec<AlignmentResult>) {
        let f = self.snap(m, level, v, q, from, square);
        let alignments = self.alignments_for(m, level, v, &f, from, GuideAt { at: v.mm(q), square });
        (f, alignments)
    }

    /// A point on the first guide `f` follows, else the snap's own.
    pub(super) fn on_guide(f: Found, alignments: &[AlignmentResult]) -> P2 {
        alignments.first().map_or(f.at, |a| a.snapped_point)
    }

    /// What a pick at pixel `q` would land on, shown: its marker and what it is, and the guide it
    /// follows. The point.
    /// Where Add Point or Add Split Line lands at `q` on the selected floor or roof: a point or corner of its shape within
    /// reach, else the nearest point on an edge within reach (`shape_snap_plan`), else where the ordinary snaps put it.
    pub(crate) fn shape_landing(&self, m: &Model, level: Id, v: &View, q: (f32, f32), from: &[P2], square: bool) -> (P2, Option<(P2, P2)>) {
        let shaped = self.floor_selected().and_then(|(_, f)| shape_snap_plan(m, &f, v.mm(q), f64::from(PICK) / v.scale));
        shaped.map_or_else(|| (self.snap(m, level, v, q, from, square).at, None), |(p, edge, _)| (p, edge))
    }

    /// [`shape_landing`](Self::shape_landing) as a tool's preview shows it: the edge it snaps to lit, and its marker.
    pub(super) fn shape_found(&self, sc: &Scene, q: (f32, f32), from: &[P2], square: bool) -> P2 {
        let shaped = self.floor_selected().and_then(|(_, f)| shape_snap_plan(sc.m, &f, sc.v.mm(q), f64::from(PICK) / sc.v.scale));
        let Some((p, edge, kind)) = shaped else { return self.found(sc, q, from, square) };
        if let Some((a, b)) = edge {
            sc.p.line_segment([sc.screen(a), sc.screen(b)], Stroke::new(3.0, pal().accent));
        }
        crate::shape::snap_marker(sc.p, sc.screen(p), kind);
        p
    }

    pub(super) fn found(&self, sc: &Scene, q: (f32, f32), from: &[P2], square: bool) -> P2 {
        let (mut f, alignments) = self.landed(sc.m, sc.level, sc.v, q, from, square);
        let target = self.mark_target(sc, q, &f);
        f.at = Self::on_guide(f, &alignments);
        let lock = self.show_alignments(sc, &alignments, from.last().copied());
        self.show_target_line(sc, &f);
        // With the reading's numbers in hand the point is not the pointer's: a dot where the click lands, and no marker or
        // snap guide left behind at the pointer.
        let points = self.points().cloned().unwrap_or_default();
        let tip = self.typed_end(&points, f.at);
        if (tip - f.at).length() > 0.01 {
            sc.p.circle_filled(sc.screen(tip), 3.0, canvas_pal().accent);
        } else {
            self.show_snap(sc, &f, lock);
        }
        match target {
            Some(target) => {
                self.dwell_tick(sc, q, target);
                self.show_dwell(sc, q, target);
            }
            None => {
                // Off every reference: no ring, and the next rest starts its own fill.
                self.canvas.dwell.set(None);
                self.canvas.dwell_view.set(None);
            }
        }
        self.canvas.found.set(Some(f));
        f.at
    }

    /// A snap's guide, dashed through the point it runs from and on past the snapped one; its
    /// marker, by what it snapped to; and its name.
    pub(super) fn show_snap(&self, sc: &Scene, f: &Found, lock: Lock) {
        let name = snap_name(sc.m, f);
        snap_mark(
            sc.p,
            sc.screen(f.at),
            f.guide.map(|g| sc.screen(g.from)),
            f.kind,
            lock,
            GuideLook::of(sc.p, self.refined_guides()),
            name,
        );
    }

    /// The wall line a pick would take, along the wall's own stretch, in the canvas's hover ink: before a click or a rest,
    /// the exact face or centre line is seen, not guessed from a diamond a pixel off it. A line already marked is left to
    /// its pin, which says the same thing.
    pub(super) fn show_target_line(&self, sc: &Scene, f: &Found) {
        let (Some(id), Some(face)) = (f.source, f.face) else { return };
        let Ok((a, b)) = sc.m.reference_line(&Reference::line(sc.m.guid(id), face)) else { return };
        let key = self.plan_key().unwrap_or(sc.level);
        let marked = crate::guide_refs::PinTarget::Edge { a, b, id: Some(id), face, near: None };
        if self.canvas.pins.borrow().is_marked(key, marked) {
            return;
        }
        sc.p.line_segment([sc.screen(a), sc.screen(b)], Stroke::new(1.5, canvas_pal().hover));
    }

    /// The reference under the pointer this frame: a snapped point, else the nearest wall face or centre line, detail
    /// line or grid within 8 px.
    /// What the pointer may mark: the snap's element or the plan's picking, and the reference nearest the pointer.
    /// The ring and `Q` both read this, so a section plugs its own space in here rather than copying either.
    pub(super) fn pin_target(
        &self,
        m: &Model,
        level: Id,
        key: Id,
        v: &View,
        at: (f32, f32),
        f: &Found,
    ) -> Option<crate::guide_refs::PinTarget> {
        let mut under = self.canvas.under_cursor.clone();
        // The snap knows the wall even on a frame the retained plan's picking comes back empty.
        if let Some(id) = f.source
            && !under.contains(&id)
        {
            under.push(id);
        }
        crate::guide_refs::target_at(m, level, key, v, at, f, &under)
    }

    pub(super) fn mark_target(&self, sc: &Scene, q: (f32, f32), f: &Found) -> Option<crate::guide_refs::PinTarget> {
        let key = self.plan_key().unwrap_or(sc.level);
        self.pin_target(sc.m, sc.level, key, sc.v, q, f)
    }

    /// Fills the ring on the reference under the pointer, and marks it when the ring closes. It is the target's key and
    /// the pointer's stillness that keep the ring alive, not the snapped point: a `Nearest` point slides along its face.
    pub(super) fn dwell_tick(&self, sc: &Scene, q: (f32, f32), target: crate::guide_refs::PinTarget) {
        if !self.snaps_now().mark_on_hover {
            self.canvas.dwell.set(None);
            return;
        }
        let now = self.canvas.now.get();
        let here = pos(sc.p.clip_rect().min, q);
        let key = target.key();
        // A mark made on this element a moment ago is not taken back while the hand stays on it: sweeping across one wall,
        // whose three lines are a few pixels apart on a fitted plan, can mark it once and no more.
        if let Some((marked, at)) = self.canvas.dwell_quiet.get() {
            let same = match (marked, target.id()) {
                (Some(q), Some(t)) => q == t,
                _ => here.distance(at) <= crate::guide_refs::STILL,
            };
            if same {
                self.canvas.dwell.set(None);
                return;
            }
            self.canvas.dwell_quiet.set(None);
        }
        let held = self
            .canvas
            .dwell
            .get()
            .filter(|d| d.key == key && vec2(here.x - d.from.0, here.y - d.from.1).length() <= crate::guide_refs::STILL);
        let mut dwell = held.unwrap_or(crate::guide_refs::Dwell { key, from: (here.x, here.y), start: now, marked: false });
        if dwell.progress(now) >= 1.0 && !dwell.marked {
            dwell.marked = true;
            let view = self.plan_key().unwrap_or(sc.level);
            let lines = target.lines(sc.m, sc.level, sc.m.guid(view));
            self.canvas.pins.borrow_mut().toggle(view, target, lines);
            self.canvas.dwell_quiet.set(Some((target.id(), here)));
        }
        self.canvas.dwell.set(Some(dwell));
    }

    /// The ring filling on `target`: a faint circle, then its arc, at the point or under the pointer on the edge. The
    /// plan is painted over this pass, so the ring itself is drawn after it (`dwell_view`).
    pub(super) fn show_dwell(&self, sc: &Scene, q: (f32, f32), target: crate::guide_refs::PinTarget) {
        let Some(dwell) = self.canvas.dwell.get() else {
            self.canvas.dwell_view.set(None);
            return;
        };
        let now = self.canvas.now.get();
        if !dwell.filling(now) {
            self.canvas.dwell_view.set(None);
            return;
        }
        let center = match target {
            crate::guide_refs::PinTarget::Point { at, .. } => sc.screen(at),
            crate::guide_refs::PinTarget::Edge { .. } => pos(sc.p.clip_rect().min, q),
        };
        self.canvas.dwell_view.set(Some((center, dwell.progress(now))));
    }

    /// The marked references themselves: a point's halo, an edge's finite face, so a reference is seen before its ray.
    pub(super) fn show_pins(&self, sc: &Scene) {
        let pins = self.canvas.pins.borrow();
        let hair = 1.0 / sc.p.pixels_per_point();
        sc.p.extend(pin_shapes(pins.at(sc.key), |q| sc.screen(q), hair));
    }

    /// The plan `key` names, filling `ui`: a level's own, or a plan view of one. What is built is on the plan's level; what is
    /// dimensioned, tagged and noted is in the plan itself.
    pub(crate) fn canvas(&mut self, ui: &mut Ui, key: Id) {
        // Clicks and drags; never the keyboard, which the shortcuts need.
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::CLICK | Sense::DRAG);
        let model = self.view_model();
        let level = model.plan_level(key).unwrap_or(key);
        let up = matches!(self.sheet, Sheet::Ceiling(_));
        // Only where the view stands: drawing the whole plan to read its view cost a tower's storey a drawing more.
        let fit = |w, h| render::plan_fit(&model, key, w, h, up);
        // Oriented to true north, the plan turns on screen.
        self.canvas.turn(key, render::view_angle(&model, key));
        let Some((view, local)) = self.canvas.navigate(ui, &response, rect, key, fit) else { return };
        // The marked references belong to this view and to the tool that was drawing when they were made.
        self.canvas.now.set(ui.input(|i| i.time));
        let tool = std::mem::discriminant(&self.tool);
        if self.canvas.pin_tool != Some(tool) || self.canvas.pin_view != Some(key) {
            self.canvas.guides_reset();
            // A new tool or view may mark again under a pointer that did not move; a finish keeps the guard.
            self.canvas.dwell_quiet.set(None);
            self.canvas.pin_tool = Some(tool);
            self.canvas.pin_view = Some(key);
        }
        // Where the pointer is, for the others in a Co-Work session.
        self.cowork_seen.pointer = local.map(|q| (key, view.mm(q)));
        // Clicks carry their modifiers even when no key event came with them, as a test's or a synthesized event's do.
        let mods = click_modifiers(ui);
        let shape = self.shape();
        let pipeline = self.card.canvas();
        // The window drawn on the processor moves the last drawing too, while a worker makes the next: making one each frame cost
        // a pan most of its frame.
        let processor = self.drawn_on_processor.is_some();
        let look = crate::retained::Look::now(ui.ctx(), &ui.painter_at(rect), rect.min, self.writing(), self.thin);
        let c = &mut self.canvas;
        c.cursor = local.map(|q| view.mm(q));
        // Screen points, not the view's own: a panel opening moves the view, and a pointer that has not moved with it
        // must not read as swept.
        c.pointer.set(local.map(|q| rect.min + vec2(q.0, q.1)));
        let d = match &pipeline {
            Some(pipeline) => c.drawing.moving(ui.ctx(), &model, key, view, up, Some(pipeline), look),
            None if processor => c.drawing.moving(ui.ctx(), &model, key, view, up, None, look),
            None => c.drawing.drawing(&model, key, view, up),
        };
        let d = Shown::new(d, view, rect.min);
        // What the pointer is over, for a snap reference to mark: the plan's picking, whichever tool is drawing.
        let picked = local.map(|q| d.pick_all(q, PICK)).unwrap_or_default();
        c.under_cursor = picked.clone();

        // What's under the cursor; Tab steps through it. (Without the app's input hook, as in
        // tests, egui moved the keyboard to a widget on that Tab: give it back.)
        let sketching = self.sketch.is_some();
        // A member of a group is picked as its group first; Tab steps on to the member (Revit's groups).
        // In Edit Group only the group's own pick (and with Add, only what may join it).
        let scope = self.session.group_scope();
        let pick_mode = self.group_pick.filter(|_| scope.is_some());
        let picks = |ids: &[Id], boxed: bool| crate::groups::picks(&model, ids, scope.as_ref(), pick_mode, boxed);
        let under = match (&self.tool, local) {
            (Tool::Modify, Some(q)) if !sketching => picks(&d.pick_all(q, PICK), false),
            _ => Vec::new(),
        };
        // A dimension under the cursor: Tab steps through its segments before its element.
        let dim_under = under.iter().copied().find(|id| {
            matches!(model.elements.get(*id), Some(Element::Dimension(d))
                if matches!(d.kind, DimKind::Aligned | DimKind::Linear) && !d.alignment)
        });
        if under != c.under {
            (c.under, c.cycle) = (under, 0);
        }
        // Without the app's input hook, as in a test, this frame's events still hold the Tab, so round it up here too.
        let (tab, face) = ui.input(|i| {
            let mut found = (false, false);
            if local.is_none() {
                return found;
            }
            for e in &i.events {
                if let Event::Key { key: Key::Tab, pressed: true, modifiers, .. } = e {
                    if modifiers.shift {
                        found.1 = true;
                    } else {
                        found.0 = true;
                    }
                }
            }
            found
        });
        if tab || face {
            ui.ctx().memory_mut(|m| {
                if let Some(f) = m.focused() {
                    m.surrender_focus(f);
                }
            });
        }
        // The tools whose chain Shift+Tab steps a wall's three lines for; for any other, Shift+Tab is Tab.
        let chain = matches!(
            self.tool,
            Tool::Wall(_)
                | Tool::DetailLine(_)
                | Tool::SketchLine(_)
                | Tool::Railing(_)
                | Tool::Mass(_)
                | Tool::Move(_)
                | Tool::Copy(_)
                | Tool::Column
                | Tool::Run(..)
        );
        let face = std::mem::take(&mut self.face_cycle) || face;
        let tabbed = std::mem::take(&mut self.tab_cycle) || tab || (face && !chain);
        // Drawing a stair outside the rules, Tab takes the nearest stair that fits: its riser, tread and width. That Tab is the
        // stair's, not a wall face's.
        let mut stair_tabbed = false;
        if tabbed
            && matches!(self.tool, Tool::Stair(_))
            && let Some((riser, tread, width)) = self.stair_offer.take()
        {
            let units = self.session.model.units;
            (self.stair_riser, self.stair_tread, self.stair_width) = (units.length(riser), units.length(tread), units.length(width));
            stair_tabbed = true;
        }
        // A dimension being picked or edited: Tab steps through the references of the element under the cursor, so the one a
        // click takes is seen first: its corners and ends, and its faces and centre lines.
        let reference_refs: Option<Vec<Reference>> = match (&self.dimension_refs_edit, &self.tool) {
            (Some(edit), _) => Some(edit.refs.clone()),
            (None, Tool::Dimension(_, refs)) => Some(refs.clone()),
            _ => None,
        };
        let element_under =
            local.and_then(|q| d.pick_all(q, PICK).into_iter().find(|id| !matches!(model.elements.get(*id), Some(Element::Dimension(_)))));
        let reference_context: Option<(Id, Vec<Reference>)> = match (local, reference_refs, element_under) {
            (Some(q), Some(refs), Some(id)) => {
                let candidates = dimension_references(&model, &refs, id, view.mm(q), 2.0 * f64::from(PICK) / view.scale);
                (!candidates.is_empty()).then_some((id, candidates))
            }
            _ => None,
        };
        if self
            .dimension_reference_hover
            .as_ref()
            .is_some_and(|(id, r)| !reference_context.as_ref().is_some_and(|(held, cands)| held == id && cands.contains(r)))
        {
            self.dimension_reference_hover = None;
        }
        let mut reference_tabbed = false;
        if tabbed && let Some((id, candidates)) = &reference_context {
            let next = match &self.dimension_reference_hover {
                Some((held, r)) if held == id => {
                    let i = candidates.iter().position(|x| x == r).unwrap_or(0);
                    candidates[(i + 1) % candidates.len()]
                }
                _ => candidates[0],
            };
            self.dimension_reference_hover = Some((*id, next));
            reference_tabbed = true;
        }
        if self.dimension_segment_hover.is_some_and(|(id, _)| Some(id) != dim_under) {
            self.dimension_segment_hover = None;
        }
        let mut segment_tabbed = false;
        if !reference_tabbed
            && tabbed
            && let Some(id) = dim_under
            && let Some(Element::Dimension(d)) = model.elements.get(id)
        {
            let (_, st) = model.stations(d);
            let count = st.len().saturating_sub(1);
            if count > 0 {
                let at = local.map(|q| model.dimension_segment_at(d, view.mm(q))).unwrap_or(0).min(count - 1);
                let next = match self.dimension_segment_hover {
                    Some((held, i)) if held == id => (i + 1) % count,
                    _ => at,
                };
                self.dimension_segment_hover = Some((id, next));
                segment_tabbed = true;
            }
        }
        // A ramp selected alone: Tab steps through its flights and landings, each picked on its own for Properties.
        if tabbed
            && !reference_tabbed
            && !segment_tabbed
            && self.tool == Tool::Modify
            && let [id] = self.selection.as_slice()
            && let Some(Element::Ramp(r)) = model.elements.get(*id)
        {
            let n = bimcraft_core::ramps::pieces(&model, r).len();
            if n > 1 {
                let next = match c.ramp_part {
                    Some((held, i)) if held == *id => (i + 1) % n,
                    _ => 0,
                };
                c.ramp_part = Some((*id, next));
                segment_tabbed = true;
            }
        }
        // On a curtain wall that's selected and under the cursor, Tab goes through its parts there; else through what's under it.
        let free = self.tool == Tool::Modify;
        let on_cursor = c.under.get(c.cycle % c.under.len().max(1)).copied();
        let parts = local.filter(|_| tabbed && !reference_tabbed && !segment_tabbed).and_then(|q| {
            let id = crate::curtain::tab_wall(&model, &self.selection, &c.under, on_cursor, free)?;
            crate::curtain::parts_under(&model, &self.curtain_laid.of(&model, id), key, id, view.mm(q), view.scale)
        });
        // On a framed wall, Tab goes through its members the cut plane crosses there, nearest first.
        let members = local.filter(|_| parts.is_none() && tabbed && !reference_tabbed && !segment_tabbed).and_then(|q| {
            let id = crate::framing_members::tab_wall(&model, &self.selection, on_cursor, free)?;
            let reach = f64::from(PICK) / view.scale;
            let list = crate::framing_members::in_plan(&model, id, view.mm(q), model.plan_range(key).cut, reach);
            (!list.is_empty()).then_some((id, list))
        });
        // On the railing that's selected and under the cursor, Tab goes through its rails, posts, balusters and panels there.
        let railing_parts = local.filter(|_| tabbed && !reference_tabbed && !segment_tabbed).and_then(|q| {
            let id = crate::railingtype::railing_alone(&model, &self.selection).filter(|id| c.under.contains(id))?;
            let Some(Element::Railing(rl)) = model.elements.get(id) else { return None };
            let list = bimcraft_core::railings::parts_near(&model, rl, view.mm(q), f64::from(PICK) / view.scale);
            (!list.is_empty()).then_some((id, list))
        });
        if let Some((id, list)) = railing_parts {
            self.railing_tab(id, &list);
        } else if let Some((id, list)) = parts {
            self.curtain_part = crate::curtain::next_part(self.curtain_part, id, &list);
            self.curtain_more.clear();
            if self.curtain_part.is_some() {
                self.selection = vec![id];
            }
        } else if let Some((id, list)) = members {
            self.framing_member = crate::framing_members::next_member(self.framing_member.as_ref(), id, &list);
            if self.framing_member.is_some() {
                self.selection = vec![id];
            }
        } else if tabbed && !reference_tabbed && !segment_tabbed && !c.under.is_empty() {
            c.cycle = (c.cycle + 1) % c.under.len();
        }
        // Tab steps the reading's fields; before the first point there are none, so it steps the wall's three references
        // under the pointer — its exterior face, its centre line and its interior face. Shift+Tab steps those three
        // anytime, mid-chain and while a number is typed too, so a wall face is never lost to the fields' key.
        let typing = !self.typed_length.trim().is_empty() || !self.drawing.other.trim().is_empty();
        let faces = face || (tabbed && self.base().is_none());
        let mut wall_tabbed = false;
        if faces
            && !stair_tabbed
            && !reference_tabbed
            && !segment_tabbed
            && (!typing || face)
            && !ui.ctx().egui_wants_keyboard_input()
            && chain
            && self.typed_fields() == 0
            && let Some(id) =
                self.canvas.under_cursor.iter().copied().find(|id| model.wall(*id).is_some_and(|w| model.straight_at(w, level)))
        {
            // The face the cycle starts from: the one it holds, else the wall's line nearest the pointer. Shift is also
            // the square modifier, so the pick shown while the key is down is squared off the wall; the nearest line is
            // asked again without it, or the first press would start from the middle instead of moving.
            let nearest = local.and_then(|q| {
                let f = self.snap(&model, level, &view, q, &[], false);
                (f.source == Some(id)).then(|| f.face.unwrap_or(Face::Centre))
            });
            let now = match self.canvas.wall_face {
                Some((held, face)) if held == id => face,
                _ => nearest.unwrap_or(Face::Centre),
            };
            let next = match now {
                Face::Left => Face::Centre,
                Face::Centre => Face::Right,
                _ => Face::Left,
            };
            self.canvas.wall_face = Some((id, next));
            wall_tabbed = true;
        }
        // While a rectangle is drawn, Tab moves between its width and its height; a line's or a wall's, its length and its angle.
        // From Idle the first Tab arms the length (nothing is typed yet, so there is nothing to move away from); after
        // that it swaps, and the field it moves onto is selected, so the first digit replaces rather than appends.
        if tabbed && !wall_tabbed && !stair_tabbed && (self.typed_fields() == 2 || self.line_angle_field()) {
            if self.drawing.armed {
                std::mem::swap(&mut self.typed_length, &mut self.drawing.other);
                self.drawing.field = 1 - self.drawing.field.min(1);
            }
            self.drawing.armed = true;
            self.drawing.selected = true;
        }
        let c = &mut self.canvas;
        // How near the cursor a dimension's reference line must be, mm.
        let near = 2.0 * f64::from(PICK) / view.scale;
        // What the tool in hand would take at pixel `q`: under the cursor for the highlight, under
        // the press for a click, which the hand may have left by the time the button came up.
        // (Modify, here, is what is drawn nearest; Tab cycles through what is under the cursor.)
        let tool = self.tool.clone();
        // Walls' Outline open: with Ctrl the wall under the pointer is what a click picks for it; without it the
        // sketch's lines are picked as Modify picks them.
        let outline_walls = self.outline_pending && (mods.ctrl || mods.command);
        let under_at = |q: (f32, f32)| {
            if outline_walls {
                return d.pick_all(q, PICK).into_iter().find(|id| model.wall(*id).is_some());
            }
            match &tool {
                Tool::Modify if sketching => None,
                Tool::Modify => picks(&d.pick_all(q, PICK), false).first().copied(),
                Tool::SketchPick => d.pick(q, PICK).filter(|id| model.wall(*id).is_some()),
                // A line to draw along, or to round.
                Tool::DetailLine(_) | Tool::Wall(_) | Tool::SketchLine(_) if shape == draw::Shape::PickLines => {
                    d.pick_all(q, PICK).into_iter().find(|id| draw::element_curve(&model, *id).is_some())
                }
                Tool::Wall(_) if shape == draw::Shape::Fillet => {
                    d.pick_all(q, PICK).into_iter().find(|id| model.wall(*id).is_some_and(|w| w.arc == 0.0))
                }
                Tool::DetailLine(_) if shape == draw::Shape::Fillet => {
                    d.pick_all(q, PICK).into_iter().find(|id| matches!(model.elements.get(id), Some(Element::DetailLine(_))))
                }
                Tool::Split => d
                    .pick_all(q, PICK)
                    .into_iter()
                    .find(|id| matches!(model.elements.get(id), Some(Element::Wall(_) | Element::DetailLine(_)))),
                Tool::Trim(_) | Tool::Offset => d
                    .pick_all(q, PICK)
                    .into_iter()
                    .find(|id| matches!(model.elements.get(id), Some(Element::Wall(_) | Element::DetailLine(_)))),
                Tool::Vertex { .. } => {
                    d.pick_all(q, PICK).into_iter().find(|id| matches!(model.elements.get(id), Some(Element::DetailLine(_))))
                }
                Tool::TrimTo { boundary: None, .. } => {
                    d.pick_all(q, PICK).into_iter().find(|id| draw::element_curve(&model, *id).is_some())
                }
                Tool::TrimTo { .. } => {
                    d.pick_all(q, PICK).into_iter().find(|id| matches!(model.elements.get(id), Some(Element::DetailLine(_))))
                }
                Tool::PickNewHost => d.pick_all(q, PICK).into_iter().find(|id| model.wall(*id).is_some()),
                Tool::Door | Tool::Window => d.pick(q, PICK).filter(|id| model.wall(*id).is_some()),
                Tool::Demolish | Tool::Linework => d.pick(q, PICK),
                // Search all candidates: a non-alignable annotation must not hide a model edge.
                Tool::Align(Some(_)) if sketching => None,
                Tool::Align(reference) => d.pick_all(q, PICK).into_iter().find(|id| {
                    (reference.is_none() || !bimcraft_core::link::is_linked(*id))
                        && alignment_line(&model, key, *id, view.mm(q), near, reference.is_some()).is_some()
                }),
                Tool::Mirror { draw: false, .. } => d.pick(q, PICK).filter(|id| !model.reference_lines(*id).is_empty()),
                // Something to measure to: with a line parallel to the first one picked, or for an angle,
                // one across it.
                // A link's walls too, as Revit measures into a link: the command keeps the link and the wall's GUID there.
                Tool::Dimension(_, refs) => {
                    d.pick_all_measured(q, PICK).into_iter().find(|id| dimension_pick(&model, refs, *id, view.mm(q), near).is_some())
                }
                Tool::Angular(refs) if refs.len() < 2 => d
                    .pick_all(q, PICK)
                    .into_iter()
                    .find(|id| reference_for(&model, DimKind::Angular, refs.first(), *id, view.mm(q), near).is_some()),
                Tool::Round(kind, picked) if picked.is_empty() => {
                    d.pick_all(q, PICK).into_iter().find(|id| bimcraft_core::dims::round_at(&model, *id, view.mm(q), *kind).is_some())
                }
                // An arc length's points, on its arc.
                Tool::Round(DimKind::ArcLength, picked) => picked.first().and_then(|arc| {
                    d.pick_all(q, PICK).into_iter().find(|id| bimcraft_core::dims::arc_point(&model, arc, *id, view.mm(q), near).is_some())
                }),
                // What an elevation would look at: a straight wall, a line, a slab's edge, the project's or a link's.
                Tool::Elevation => {
                    d.pick_all(q, PICK).into_iter().find(|id| bimcraft_core::elevation::reference(&model, *id, view.mm(q)).is_some())
                }
                // What a spot elevation would read.
                Tool::Spot => model.spot_host(level, view.mm(q)),
                // The floor or roof a spot slope would read.
                Tool::SpotSlope => model
                    .spot_host(level, view.mm(q))
                    .filter(|id| matches!(model.elements.get(*id), Some(Element::Floor(_) | Element::Roof(_)))),
                Tool::Tag => d.pick(q, PICK).filter(|id| model.anchor(*id).is_some()),
                // A linked model's element (its link gives the coordinates) or a CAD drawing.
                Tool::Acquire => d
                    .pick_all(q, PICK)
                    .into_iter()
                    .find(|id| bimcraft_core::link::is_linked(*id) || matches!(model.elements.get(id), Some(Element::CadImport(_)))),
                // What a spot coordinate's elevation would read.
                Tool::SpotCoordinate(None) => model.spot_host(level, view.mm(q)),
                Tool::Attach => {
                    d.pick_all(q, PICK).into_iter().find(|id| matches!(model.elements.get(id), Some(Element::Roof(_) | Element::Floor(_))))
                }
                Tool::Dormer => model.roof_at(level, view.mm(q)),
                Tool::GableEdge => model.roof_edge(level, view.mm(q), f64::from(PICK) / view.scale).map(|(id, _)| id),
                Tool::Railing(path) if path.is_empty() => {
                    d.pick_all(q, PICK).into_iter().find(|id| matches!(model.elements.get(id), Some(Element::Stair(_) | Element::Ramp(_))))
                }
                _ => None,
            }
        };
        let hovered = match (&tool, local) {
            (Tool::Modify, Some(_)) if !self.outline_pending => c.under.get(c.cycle).copied(),
            (_, Some(q)) => under_at(q),
            _ => None,
        }
        .filter(|_| self.roof_edge_edit.is_none());

        // While a note is written here, the pointer is its editor's.
        let writing = self.writing_in(key);
        let crop = self.crop_grips(ui, &response, rect, &view, key);
        let callout = self.callout_grips(ui, &response, rect, &view, key);
        let dragged = self.sketch_drag(ui, &response, rect, &view, level);
        self.canvas.found.set(None);
        self.grip_drag(ui, &response, rect, &view, level);
        self.stair_grip_drag(ui, &response, rect, &view, level);
        self.line_grip_drag(ui, &response, rect, &view, level);
        self.adaptive_grip_drag(ui, &response, rect, &view, level);
        self.view_grip_drag(ui, &response, rect, &view);
        self.spot_grip_drag(ui, &response, rect, &view, level);
        self.image_grip_drag(ui, &response, rect, &view);
        let dragged = self.framing_grip_drag(ui, &response, rect, &view) || dragged;
        let dragged = self.shape_grip_drag(ui, &response, rect, &view, level) || dragged;
        // A drag from an element moves the selection; from empty floor, it draws a selection box. Walls' Outline's open
        // panel takes every drag as a box over the walls it picks.
        // Underlay Settings' Move or Rotate is picking here: the view's own clicks and drags wait.
        let picking = self.underlay_edit.is_some();
        if response.drag_started_by(PointerButton::Primary)
            && self.tool == Tool::Modify
            && self.canvas.framing_grip.is_none()
            && self.roof_edge_edit.is_none()
            && (!sketching || outline_walls)
            && !writing
            && !picking
            && self.canvas.crop_drag.is_none()
            && self.canvas.callout_drag.is_none()
            && self.canvas.callout_mark_drag.is_none()
            && self.canvas.grip.is_none()
            && self.canvas.view_grip.is_none()
            && self.canvas.stair_grip.is_none()
            && self.drawing.grip.is_none()
            && self.adaptive_grip.is_none()
            && self.spot_grip.is_none()
            && self.image_grip.is_none()
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
        {
            let o = (o.x - rect.min.x, o.y - rect.min.y);
            self.canvas.prior = None;
            self.canvas.drag = Some(if outline_walls {
                Drag::Box(o)
            } else {
                match d.pick(o, PICK) {
                    Some(id) => {
                        self.grab(id);
                        let base = self.snap_point(&model, level, &view, o, &[], false);
                        Drag::Move { base }
                    }
                    None => Drag::Box(o),
                }
            });
        }
        let at = ui.input(|i| i.pointer.latest_pos()).map(|p| (p.x - rect.min.x, p.y - rect.min.y));
        // True on the frame a Walls' Outline box is let go: the lifted press must not be taken for a click as well.
        let mut outline_boxed = false;
        if response.drag_stopped()
            && let (Some(drag), Some(q)) = (self.canvas.drag.take(), at)
        {
            if self.outline_pending && (mods.ctrl || mods.command) {
                if let Drag::Box(from) = drag {
                    // A press and release that never moved is a click, not a box: the click below picks the wall.
                    if from != q {
                        outline_boxed = true;
                        let found = self.outline_walls_in_box(&model, &view, rect, from, q);
                        let mods = click_modifiers(ui);
                        if mods.shift {
                            for id in found {
                                self.outline_walls.remove(&id);
                            }
                        } else if mods.command {
                            self.outline_walls.extend(found);
                        } else {
                            self.outline_walls = found.into_iter().collect();
                        }
                        self.sync_outline_selection();
                    }
                }
            } else if self.finish_drag() {
                match drag {
                    Drag::Move { base, .. } => {
                        let by = self.dragged(&model, level, &view, base, q, &self.selection, mods.shift || self.constrain);
                        if by.length() > 0.0 && !self.move_point(by) {
                            // An elevation taken alone is taken by its mark, which goes apart from its line.
                            match self.selection.as_slice() {
                                &[id] if matches!(model.elements.get(id), Some(Element::Elevation(_))) => {
                                    self.run("move", json!({"ids": [id], "by": point(by), "end": "mark"}))
                                }
                                _ => self.run("move", json!({"ids": self.selection, "by": point(by)})),
                            };
                        }
                    }
                    Drag::Box(from) => {
                        let found = picks(&d.in_box(from, q, q.0 < from.0), true);
                        self.pick_up(found, click_modifiers(ui))
                    }
                }
            }
        }
        // A double click on a section's or an elevation's mark opens its view, as in Revit; on a note, writes in it.
        if response.double_clicked()
            && let Some(id) = hovered.filter(|id| model.section(*id).is_some())
        {
            self.open_sheet(Sheet::Section(id));
            return;
        }
        // A double click on a detail's callout opens the detail.
        if response.double_clicked()
            && let Some(id) = hovered.filter(|id| matches!(model.elements.get(*id), Some(Element::DetailView(_))))
        {
            self.open_sheet(if model.plan_level(id).is_some() { Sheet::Plan(id) } else { Sheet::Section(id) });
            return;
        }
        // A double click on a camera's mark opens its 3D view.
        if response.double_clicked()
            && let Some(id) = hovered.filter(|id| matches!(model.elements.get(*id), Some(Element::View3D(_))))
        {
            self.open_3d(Some(id));
            return;
        }
        if response.double_clicked()
            && !writing
            && let Some(id) = hovered.filter(|id| crate::notes::is_note(&model, *id))
        {
            self.edit_note(id);
            return;
        }
        // On a dimension, its text: the number under the cursor's, as Revit's Dimension Text.
        if response.double_clicked()
            && !writing
            && let (Some(q), Some(Element::Dimension(dim))) = (local, hovered.and_then(|id| model.elements.get(id)))
            && let Some(id) = hovered
        {
            let segment = model.dimension_segment_at(dim, view.mm(q));
            self.dimension_text_dialog = Some(crate::dimtypes::DimensionTextDialog::new(&model, id, segment));
            return;
        }
        // A double click on a boundary line Pick Walls placed flips it to the other side of its wall.
        if response.double_clicked()
            && !writing
            && matches!(self.tool, Tool::Modify)
            && let Some(q) = local
            && let Some(i) = self
                .sketch
                .as_ref()
                .and_then(|sk| sk.line_at(view.mm(q), f64::from(PICK) / view.scale))
                .filter(|i| self.sketch.as_ref().is_some_and(|sk| sk.picks.contains_key(i)))
        {
            self.flip_pick(i);
            return;
        }
        // A click on a shape point's height label is the label's.
        let on_label = |at: &Pos2| self.shape_label_rects.iter().any(|r| r.contains(*at));
        if let Some(at) = self.clicked_at(&response).filter(|at| !dragged && !writing && !picking && !on_label(at)) {
            let q = (at.x - rect.min.x, at.y - rect.min.y);
            // What lay under the press, which the hand may have left by the time the button came up. Walls' Outline's
            // Ctrl click always looks again: its hover was taken without Ctrl, when a wall was not what it sought.
            let found = if Some(q) == local && !outline_walls { hovered } else { under_at(q) };
            if self.roof_edge_edit.is_some() {
                let hit = self.roof_edge_edit.as_ref().and_then(|edit| edit.hit(at, |q| pos(rect.min, view.px(P2(q[0], q[1])))));
                self.roof_edge_pick(hit, click_modifiers(ui));
            } else if self.outline_pending && (mods.ctrl || mods.command) {
                if !outline_boxed {
                    match found.filter(|id| model.wall(*id).is_some()) {
                        Some(id) => {
                            if !self.outline_walls.remove(&id) {
                                self.outline_walls.insert(id);
                            }
                        }
                        None => self.outline_walls.clear(),
                    }
                    self.sync_outline_selection();
                }
                self.snap_once = None;
            } else {
                // Without Ctrl a click works on the contour's lines, as Modify does: the walls picked for it are let go.
                if self.outline_pending {
                    self.outline_walls.clear();
                    self.selection.clear();
                }
                // A dimension's control keeps a click over it (its number, EQ, padlock or text button), but a mark that
                // opens a view or a note, or is written in, is the click's: a double click there must not be held back.
                let opens = found.is_some_and(|id| {
                    model.section(id).is_some()
                        || matches!(model.elements.get(id), Some(Element::View3D(_)))
                        || crate::notes::is_note(&model, id)
                });
                if self.over_dimension_control && !opens {
                    self.snap_once = None;
                } else {
                    // Tab has picked a segment of the dimension under the cursor: a click selects that segment.
                    if let Some((dim, segment)) = self.dimension_segment_hover
                        && (found == Some(dim) || d.pick_all(q, PICK).contains(&dim))
                    {
                        self.selection = vec![dim];
                        self.dimension_segment = Some((dim, segment));
                        self.dimension_segment_hover = None;
                    } else {
                        self.dimension_segment = None;
                        self.dimension_segment_hover = None;
                        self.click(&model, (level, key), &view, q, found, click_modifiers(ui));
                    }
                    // A snap override typed was for that point.
                    self.snap_once = None;
                }
            }
        }
        // A double click ends a spline or a polyline at the point clicked, as Enter does.
        if response.double_clicked() && !dragged && !writing && self.finishable() {
            self.finish_open_shape();
        }
        // And a ramp drawn along a line.
        if response.double_clicked() && !dragged && !writing && matches!(&self.tool, Tool::Ramp(pts) if pts.len() >= 2) {
            self.finish_ramp_path(level);
        }
        // And a stair drawn along a line: the stair of what is drawn so far.
        if response.double_clicked()
            && !dragged
            && !writing
            && matches!(self.stair_shape, crate::StairShape::Straight | crate::StairShape::Arc)
            && matches!(&self.tool, Tool::Stair(pts) if pts.len() >= 2)
        {
            self.finish_stair_path(level);
        }

        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, color(render::PAPER));
        self.paint_background_grid(&p, rect, view);
        // The underlay, made once the plan is: behind it here, or over it below.
        let hold = self.canvas.drawing.busy();
        // A ceiling plan has none: the floor plan's is the level's.
        let under = if up { None } else { self.underlay_now(ui.ctx(), &model, key, view, hold) };
        self.paint_underlay(ui.ctx(), &p, rect, view, under.as_ref(), false);
        // The floor or roof being shaped is drawn as it is, not in the selection's colour: edit mode's marks are what's lit.
        let shaped = self.shaping();
        // A group selected lights its members; a curtain wall selected stays as it is drawn, for the part Tab picks to be seen.
        let mut marked: Vec<Id> = crate::curtain::tinted_selection(&model, &bimcraft_core::groups::with_members(&model, &self.selection))
            .into_iter()
            .filter(|id| Some(*id) != shaped)
            .collect();
        // A railing's hosts, while they are edited.
        marked.extend(self.railing_hosts_lit());
        // Walls picked for Walls' Outline are lit as the selection is.
        if self.outline_pending {
            marked.extend(self.outline_walls.iter().copied());
        }
        if let Tool::Trim(Some((first, _))) | Tool::TrimTo { boundary: Some(first), .. } = self.tool {
            marked.push(first);
        }
        let pictures = self.canvas.drawing.pictures(ui.ctx(), &d.drawing);
        // Fillet Arc's lines picked so far, in the selection's colour.
        marked.extend(self.drawing.fillet.iter().filter_map(|(l, _)| match l {
            draw::Picked::Element(id) => Some(*id),
            draw::Picked::Sketch(_) => None,
        }));
        let sketch_trim = self.sketch.is_some() && matches!(self.tool, Tool::Trim(_) | Tool::TrimTo { .. });
        let painted_hover = if matches!(self.tool, Tool::Align(_)) || sketch_trim {
            None
        } else {
            crate::curtain::tinted_hover(&model, &self.selection, hovered)
        };
        let place = Place { hide: self.writing(), ..d.place };
        // A sketch is drawn with egui's shapes after the plan: the retained drawing's GPU callback can paint over them,
        // which hid a boundary line lying in a wall (its centre line). Sketches take the immediate painter instead, so
        // every sketch line is over the model.
        let kept = self.sketch.is_none()
            && pipeline.as_ref().is_some_and(|pipeline| {
                self.canvas.drawing.retained.paint(ui.ctx(), pipeline, &p, place, rect.min, &d.drawing, &marked, painted_hover, self.thin)
            });
        if !kept {
            paint(&p, place, &d, &marked, painted_hover, self.thin, &pictures);
        }
        // Edit Group: the rest of the plan greyed under a wash of the paper, the group's own (and what Add points at) over it.
        if let Some(scope) = &scope {
            let keep: HashSet<Id> = scope.members.iter().copied().chain(painted_hover).collect();
            grey_outside(&p, rect, place, &d, &keep, &marked, painted_hover, self.thin);
        }
        // A group under the pointer (a click takes it, Tab steps into it) has no lines of its own: its members light instead.
        if let Some(g) = painted_hover.filter(|g| model.elements.get(*g).and_then(bimcraft_core::groups::instance).is_some()) {
            let members: HashSet<Id> = bimcraft_core::groups::members(&model, g).into_iter().filter(|id| !marked.contains(id)).collect();
            paint_hovered(&p, place, &d, &members, self.thin);
        }
        // The guides' marks and the dwell ring are aids over the plan, not part of it: the retained plan is painted
        // after the preview pass, so they are drawn again here, on top.
        let marks = Scene { p: &p, m: &model, d: &d, place: d.place, level, key, v: &view };
        self.show_pins(&marks);
        if let Some((center, progress)) = self.canvas.dwell_view.get() {
            let ink = guide_ink();
            let r = crate::guide_refs::RING;
            p.circle_stroke(center, r, Stroke::new(1.0, ink.anchor.gamma_multiply(0.28)));
            if progress > 0.0 {
                let start = -std::f32::consts::FRAC_PI_2;
                let n = 28;
                let pts: Vec<Pos2> = (0..=n)
                    .map(|i| {
                        let a = start + std::f32::consts::TAU * progress * i as f32 / n as f32;
                        center + vec2(a.cos(), a.sin()) * r
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(2.0, ink.core)));
            }
        }
        self.paint_underlay(ui.ctx(), &p, rect, view, under.as_ref(), true);
        self.underlay_pick(ui, &response, &p, rect, &view, key, Some(level));
        let kind = if up { "ceiling" } else { "plan" };
        crate::cowork::paint_plan(&p, &self.cowork, &self.cowork_seen, &model, (kind, key), rect, &view, (&d.drawing, d.place));
        // A curtain wall selected shows by its outline, and the part Tab has picked, and the one it would go to, on it.
        if self.curtain_part.is_none() {
            for w in self.selection.iter().filter_map(|id| model.wall(*id).filter(|_| crate::curtain::is_curtain(&model, *id))) {
                let ring = bimcraft_core::curtain::outline_on_plan(&model, w).iter().map(|q| pos(rect.min, view.px(*q))).collect();
                crate::curtain::mark_wall(&p, ring);
            }
        }
        let under_cursor = crate::curtain::wall_to_tab(&model, &self.selection, &self.tool)
            .zip(self.canvas.cursor)
            .and_then(|(id, q)| crate::curtain::parts_under(&model, &self.curtain_laid.of(&model, id), key, id, q, view.scale));
        self.curtain_part_aim(under_cursor);
        let plan_mark = |p: &egui::Painter, id: Id, at, picked: bool| {
            let l = self.curtain_laid.of(&model, id);
            if let Some(ring) = model.wall(id).and_then(|w| bimcraft_core::curtain::plan_ring(&l, &model, w, at)) {
                crate::curtain::mark_part(p, ring.iter().map(|q| pos(rect.min, view.px(*q))).collect(), picked);
            }
        };
        if let Some((id, at)) = self.curtain_aim {
            plan_mark(&p, id, at, false);
        }
        if let Some((id, _)) = self.curtain_part {
            for at in self.curtain_parts_picked() {
                plan_mark(&p, id, at, true);
            }
        }
        // The framing member Tab would go to under the cursor, and the one it has picked.
        let cut = model.plan_range(key).cut;
        self.framing_aim = crate::framing_members::tab_wall(&model, &self.selection, hovered, self.tool == Tool::Modify)
            .zip(self.canvas.cursor)
            .and_then(|(id, q)| {
                let list = crate::framing_members::in_plan(&model, id, q, cut, f64::from(PICK) / view.scale);
                crate::framing_members::next_member(self.framing_member.as_ref(), id, &list)
            });
        for (member, picked) in [(self.framing_aim.clone(), false), (self.framing_member.clone(), true)] {
            if let Some((id, k)) = member
                && let Some(ring) = crate::framing_members::plan_ring(&model, id, &k, cut)
            {
                crate::framing_members::mark_ring(&p, ring.iter().map(|q| pos(rect.min, view.px(*q))).collect(), picked);
            }
        }
        // The part of a railing Tab has picked.
        crate::railingtype::mark_part(&p, &model, self.railing_part.as_ref(), &self.selection, |q| {
            Some(pos(rect.min, view.px(P2(q[0], q[1]))))
        });
        // The Curtain Grid tool: where the cursor would place a line.
        if let Tool::CurtainGrid { wall, way } = self.tool {
            let aim = self.canvas.cursor.zip(model.wall(wall)).and_then(|(q, w)| {
                let (along, off) = bimcraft_core::walls::Axis::of(w).project(q);
                let (ext, int) = bimcraft_core::walls::faces(&model, w);
                let reach = f64::from(PICK) / view.scale;
                let near = off >= int - reach && off <= ext + reach && way == bimcraft_core::curtain::GridWay::Vertical;
                near.then_some((along, 0.0))
            });
            self.curtain_hover = crate::curtain::grid_aim(&model, &self.tool, aim);
            if let Some((id, at, _)) = self.curtain_grid_hover()
                && let Some(w) = model.wall(id)
            {
                let ends = bimcraft_core::curtain::line_on_plan(&model, w, at).map(|q| pos(rect.min, view.px(q)));
                p.line_segment(ends, Stroke::new(2.0, pal().accent));
            }
        }
        // The working aid: which view this is. On the screen only; no drawing is made of it. (Where the project's 0, 0 is, is
        // the Internal Origin's mark, Site's in Visibility/Graphics.)
        if self.show_view_name {
            let name = model.view_name(key).unwrap_or_default();
            let name = if up { format!("{name} ({})", t("Ceiling Plan")) } else { name.to_string() };
            self.corner_name(ui.ctx(), &p, rect, &name);
        }
        if writing {
            self.note_canvas(ui, &response, &p, d.place, &d);
        }
        if let Some(edit) = &self.roof_edge_edit {
            edit.paint(&p, |q| pos(rect.min, view.px(P2(q[0], q[1]))), local.map(|q| pos(rect.min, q)));
        }
        if let Some(sk) = &self.sketch {
            let over = local
                .filter(|_| matches!(self.tool, Tool::Modify | Tool::Trim(_) | Tool::TrimTo { .. }) && sk.drag.is_none())
                .and_then(|q| sk.line_at(view.mm(q), f64::from(PICK) / view.scale));
            // A grip dragged is measured from the far end of its line, as a line drawn is from its last point.
            let anchor = match sk.drag {
                Some(crate::sketch::Drag::Grip(g)) => sk.grip_anchor(g),
                _ => Vec::new(),
            };
            let from: &[P2] = match &self.tool {
                Tool::SketchLine(chain) if self.shape() == draw::Shape::Line || chain.len() < 2 => chain,
                _ => &anchor,
            };
            let shift = ui.input(|i| i.modifiers.shift);
            // The snapped cursor is for a grip being dragged and for what a sketch tool shows; Modify's idle frames need none.
            let wanted = sk.drag.is_some() || matches!(self.tool, Tool::SketchLine(_) | Tool::SketchPick);
            let cursor = local.filter(|_| wanted).map(|q| self.snap(&model, level, &view, q, from, shift).at);
            // The walls picked for Walls' Outline, under the sketch's lines: the contour must stay over a wall's face.
            if self.outline_pending {
                for id in &self.outline_walls {
                    let ring: Vec<Pos2> = walls::outline(&model, *id).into_iter().map(|q| pos(rect.min, view.px(q))).collect();
                    if ring.len() >= 2 {
                        p.add(Shape::closed_line(ring, Stroke::new(2.5, canvas_pal().accent)));
                    }
                }
            }
            sk.paint(&p, |q| pos(rect.min, view.px(q)), over, cursor, &self.sketch_lit());
            if let (Some(q), Some(c)) = (local, cursor) {
                self.sketch_preview(&p, &view, rect.min, q, c, hovered);
            }
        }
        p.extend(crop);
        p.extend(callout);
        let lit: Vec<Id> = hovered.iter().chain(&self.selection).copied().collect();
        let outlines = self.canvas.drawing.room_outlines(&model, &lit);
        let hover_lit = usize::from(hovered.is_some());
        for (i, id) in lit.iter().enumerate() {
            // An unbounded room: the square it sits as, dashed.
            if let Some((outline, bounded)) = outlines.get(id) {
                let accent = if i < hover_lit { canvas_pal().hover } else { canvas_pal().accent };
                let mut ring: Vec<Pos2> = outline.iter().map(|q| pos(rect.min, view.px(*q))).collect();
                if *bounded {
                    p.add(Shape::closed_line(ring, Stroke::new(2.0, accent)));
                } else {
                    ring.extend(ring.first().copied());
                    p.extend(Shape::dashed_line(&ring, Stroke::new(2.0, accent), 6.0, 4.0));
                }
            }
        }
        // A group hovered or selected: a dashed frame round its members and a cross at its origin, as Revit draws one.
        group_frames(&p, &model, &d, &lit, hover_lit);
        p.extend(self.framing_grip_shapes(&model, &view, rect));
        match (self.canvas.drag, local) {
            (Some(Drag::Move { base, .. }), Some(q)) => {
                let square = ui.input(|i| i.modifiers.shift) || self.constrain;
                let by = self.dragged(&model, level, &view, base, q, &self.selection, square);
                let (a, b) = (view.px(base), view.px(base + by));
                // An elevation dragged alone: its mark as it will stand, turned round past the line it looks at.
                let turned = match self.selection.as_slice() {
                    &[id] => match model.elements.get(id) {
                        Some(Element::Elevation(e)) => bimcraft_core::elevation::dragged(e, true, bimcraft_core::elevation::Part::Mark, by)
                            .ok()
                            .map(Element::Elevation),
                        _ => None,
                    },
                    _ => None,
                };
                match turned {
                    Some(e) => {
                        let id = model.next_id;
                        ghost(&p, Place::at(p.clip_rect().min), &render::sketch(&model, view, id, &e), &[id], &|pt| pt);
                    }
                    None => ghost(&p, d.place, &d, &self.selection, &|q| q + vec2(b.0 - a.0, b.1 - a.1)),
                }
            }
            (Some(Drag::Box(from)), Some(q)) => p.extend(box_shapes(rect, from, q)),
            _ => {}
        }
        if let Some(q) = local {
            let scene = Scene { p: &p, m: &model, d: &d, place: d.place, level, key, v: &view };
            self.preview(&scene, q, hovered, mods.shift);
        } else {
            // The pointer is off the plan: no dwell ring, and no half-filled rest left for when it returns.
            self.canvas.dwell.set(None);
            self.canvas.dwell_view.set(None);
        }
        // The Measure tool's ruler, as laid.
        if let (Tool::Measure(_), Some((a, b))) = (&self.tool, self.measured) {
            let scene = Scene { p: &p, m: &model, d: &d, place: d.place, level, key, v: &view };
            p.extend(ruler_shapes(&scene, a, b, GuideLook::of(&p, false)));
            let r = snap::ruler(a, b);
            let units = model.units;
            let text = format!(
                "{}  {}  dx {}  dy {}",
                units.with_unit(r.length),
                degrees(r.angle),
                units.with_unit(r.dx.abs()),
                units.with_unit(r.dy.abs())
            );
            let (pa, pb) = (scene.screen(a), scene.screen(b));
            let n = (pb - pa).normalized().rot90();
            tag(&p, pa + (pb - pa) / 2.0 + n * 20.0, Align2::CENTER_CENTER, text);
            for q in [pa, pb] {
                p.rect_stroke(Rect::from_center_size(q, vec2(8.0, 8.0)), 0.0, Stroke::new(2.0, pal().accent), StrokeKind::Middle);
            }
        }
        self.grip_overlay(ui, &model, &view, rect, level, &d, d.place);
        self.adaptive_overlay(ui, rect, &view);
        self.view_extent_overlay(ui, &model, &view, rect);
        self.stair_grip_overlay(ui, &model, &view, rect, level);
        // The ramp's flight or landing picked on its own: its outline, thick.
        if let Some((id, i)) = self.canvas.ramp_part
            && self.selection.as_slice() == [id]
            && let Some(Element::Ramp(r)) = model.elements.get(id)
            && let Some(piece) = bimcraft_core::ramps::pieces(&model, r).get(i)
        {
            let ring: Vec<Pos2> = piece.ring.iter().map(|q| pos(rect.min, view.px(*q))).collect();
            ui.painter_at(rect).add(Shape::closed_line(ring, Stroke::new(3.0, pal().accent)));
        }
        // Where the cursor snaps is worked out only while a grip is held to it.
        let cursor = self
            .drawing
            .grip
            .and_then(|_| ui.input(|i| i.pointer.latest_pos()))
            .map(|q| self.snap(&model, level, &view, (q.x - rect.min.x, q.y - rect.min.y), &[], false).at);
        self.line_grip_overlay(&ui.painter_at(rect), rect, &view, cursor);
        let spot_cursor = self
            .spot_grip
            .and_then(|_| ui.input(|i| i.pointer.latest_pos()))
            .map(|q| self.snap(&model, level, &view, (q.x - rect.min.x, q.y - rect.min.y), &[], false).at);
        self.spot_grip_overlay(&ui.painter_at(rect), rect, &view, spot_cursor);
        self.image_frames(&ui.painter_at(rect), rect, &view, hovered);
        self.image_grip_overlay(ui, &ui.painter_at(rect), rect, &view);
        self.shape_overlay(ui, &model, &view, rect, level);
        self.temporary_dimension(ui, &model, &view, rect);
        self.dimension_overlays(ui, &model, &view, rect, key);
        self.locks(ui, &model, &view, rect, key);
        self.context_menu(&response);
        self.nav_bar(ui, rect, key);
        // A ring that is filling needs the next frame, even when the pointer is still.
        if self.canvas.dwell.get().is_some_and(|d| !d.marked) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// A selection box in a section or an elevation, where nothing moves by dragging (in a plan, a
    /// drag from an element moves it): any drag with Modify but a crop region's grip's; on release,
    /// what `inside` finds between its corners (from the left, what's wholly inside; from the right,
    /// what it crosses too) is picked up. What to paint while it's dragged.
    pub(crate) fn drag_box(
        &mut self,
        ui: &Ui,
        response: &Response,
        rect: Rect,
        inside: impl Fn((f32, f32), (f32, f32), bool) -> Vec<Id>,
    ) -> Vec<Shape> {
        let local = |p: Pos2| (p.x - rect.min.x, p.y - rect.min.y);
        if response.drag_started_by(PointerButton::Primary)
            && self.tool == Tool::Modify
            && self.canvas.crop_drag.is_none()
            && self.canvas.callout_drag.is_none()
            && self.canvas.callout_mark_drag.is_none()
            && self.canvas.level_grip.is_none()
            && let Some(o) = ui.input(|i| i.pointer.press_origin()).map(local)
        {
            self.canvas.prior = None;
            self.canvas.drag = Some(Drag::Box(o));
        }
        let at = ui.input(|i| i.pointer.latest_pos()).map(local);
        if response.drag_stopped()
            && let (Some(Drag::Box(from)), Some(q)) = (self.canvas.drag.take(), at)
            && self.finish_drag()
        {
            self.pick_up(inside(from, q, q.0 < from.0), click_modifiers(ui));
        }
        match (self.canvas.drag, at) {
            (Some(Drag::Box(from)), Some(q)) => box_shapes(rect, from, q),
            _ => Vec::new(),
        }
    }

    /// The navigation bar of view `id`, at its top right as in Revit: fit, zoom in, zoom out.
    pub(crate) fn nav_bar(&mut self, ui: &mut Ui, rect: Rect, id: Id) {
        let bar = Rect::from_min_size(self.nav_corner(rect), vec2(32.0, 80.0));
        ui.painter_at(rect).rect(bar, 6.0, pal().surface, Stroke::new(1.0, pal().border), StrokeKind::Inside);
        ui.scope_builder(UiBuilder::new().max_rect(bar.shrink(3.0)).layout(Layout::top_down(Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if icon_button(ui, Icon::Fit, "Zoom to Fit").clicked() {
                self.canvas.fit(id);
            }
            if icon_button(ui, Icon::ZoomIn, "Zoom In").clicked() {
                self.canvas.zoom(id, 1.25);
            }
            if icon_button(ui, Icon::ZoomOut, "Zoom Out").clicked() {
                self.canvas.zoom(id, 0.8);
            }
        });
    }

    /// View `id`'s crop region over it, in `rect` through `view`: its outline, and with Modify, a
    /// grip at the middle of each edge. A drag from a grip moves that edge; on release, `crop`.
    /// What to paint over the view once it's drawn.
    pub(crate) fn crop_grips(&mut self, ui: &Ui, response: &Response, rect: Rect, view: &View, id: Id) -> Vec<Shape> {
        // A Callout's boundary is its region, edited by `callout_grips` from either of its views.
        if matches!(self.session.model.elements.get(id), Some(Element::DetailView(_))) {
            return Vec::new();
        }
        let Some(region) = render::crop_region(&self.session.model, id) else { return Vec::new() };
        let at = |p: P2| pos(rect.min, view.px(p));
        let modify = self.tool == Tool::Modify;
        if modify
            && response.drag_started_by(PointerButton::Primary)
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
            && let Some(k) = geom::edge_grips(region).iter().position(|g| at(*g).distance(o) <= 8.0)
        {
            self.canvas.crop_drag = Some((id, k));
        }
        let held = self.canvas.crop_drag.filter(|(v, _)| *v == id).map(|(_, k)| k);
        let now = ui.input(|i| i.pointer.latest_pos()).map(|q| view.mm((q.x - rect.min.x, q.y - rect.min.y)));
        let shown = match (held, now) {
            (Some(k), Some(p)) => geom::move_edge(region, k, round(p)),
            _ => region,
        };
        if response.drag_stopped()
            && let Some(k) = held
        {
            self.canvas.crop_drag = None;
            let moved = !self.canvas.quick()
                && shown != region
                && self.run("crop", json!({"view": id, "region": [point(shown[0]), point(shown[1])]})).is_some();
            // A section's start went along its line: what's on screen stays where it was.
            if moved && k == 0 && self.session.model.section(id).is_some() {
                self.canvas.slide(id, -shown[0].0);
            }
        }
        let [lo, hi] = shown;
        let ring = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)].map(at).to_vec();
        let mut shapes = vec![Shape::closed_line(ring, Stroke::new(1.0, if held.is_some() { pal().accent } else { canvas_pal().muted }))];
        if modify {
            for g in geom::edge_grips(shown) {
                let r = Rect::from_center_size(at(g), vec2(9.0, 9.0));
                shapes.push(Shape::rect_filled(r, 1.0, pal().surface));
                shapes.push(Shape::rect_stroke(r, 1.0, Stroke::new(1.5, pal().accent), StrokeKind::Middle));
            }
        }
        shapes
    }

    /// The boundary, its grips and the mark of the Callout selected alone with Modify: on the view it is placed on (`current`
    /// is its parent) or on the Callout's own view. A drag from a grip edits its region; a drag from its mark moves the mark.
    /// Both run `modify`, so the boundary and the view stay one region.
    pub(crate) fn callout_grips(&mut self, ui: &Ui, response: &Response, rect: Rect, view: &View, current: Id) -> Vec<Shape> {
        let m = Arc::clone(&self.session.model);
        let Some((id, region, mark, on_parent, offset)) = (match self.selection.as_slice() {
            &[id] if self.tool == Tool::Modify => m.elements.get(id).and_then(|e| match e {
                Element::DetailView(v) if m.same(v.parent, current) => Some((id, v.region, v.mark, true, P2(0.0, 0.0))),
                Element::DetailView(v) if id == current => {
                    // A Callout's own view measures its section along the region, from 0: its parent's coordinates add that.
                    let offset = if m.plan_level(id).is_some() { P2(0.0, 0.0) } else { P2(v.region[0].0, 0.0) };
                    Some((id, v.region, v.mark, false, offset))
                }
                _ => None,
            }),
            _ => None,
        })
        .or_else(|| {
            // The Callout on screen shows its own boundary and grips while Modify is on, even before it is picked.
            match m.elements.get(current) {
                Some(Element::DetailView(v)) if self.tool == Tool::Modify => {
                    let offset = if m.plan_level(current).is_some() { P2(0.0, 0.0) } else { P2(v.region[0].0, 0.0) };
                    Some((current, v.region, v.mark, false, offset))
                }
                _ => None,
            }
        }) else {
            self.canvas.callout_drag = None;
            self.canvas.callout_mark_drag = None;
            return Vec::new();
        };
        let at = |p: P2| pos(rect.min, view.px(p - offset));
        let to_parent = |q: (f32, f32)| view.mm(q) + offset;
        let k = render::annotation(&m, current, *view);
        let r = (4.0 * bimcraft_core::sheet::DENSITY as f32) * k;
        let mark_at = |mark: Option<P2>, region: [P2; 2]| -> Pos2 {
            match mark {
                Some(p) => at(p),
                None => {
                    let corner = at(region[1]);
                    pos2(corner.x + 0.9 * r, corner.y - 0.9 * r)
                }
            }
        };
        if response.drag_started_by(PointerButton::Primary)
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
        {
            let marker = mark_at(mark, region);
            if on_parent && marker.distance(o) <= r + 4.0 {
                self.canvas.callout_mark_drag = Some(id);
            } else if let Some(k) = geom::edge_grips(region).iter().position(|g| at(*g).distance(o) <= 8.0) {
                self.canvas.callout_drag = Some((id, k));
            }
        }
        let held_edge = self.canvas.callout_drag.filter(|(v, _)| *v == id).map(|(_, k)| k);
        let held_mark = self.canvas.callout_mark_drag.filter(|v| *v == id).is_some();
        let now = ui.input(|i| i.pointer.latest_pos()).map(|q| to_parent((q.x - rect.min.x, q.y - rect.min.y)));
        let shown = match (held_edge, now) {
            (Some(k), Some(p)) => geom::move_edge(region, k, round(p)),
            _ => region,
        };
        if response.drag_stopped() {
            if held_edge.is_some() {
                self.canvas.callout_drag = None;
                if !self.canvas.quick() && shown != region {
                    self.run("modify", json!({"id": id, "region": [point(shown[0]), point(shown[1])]}));
                }
            }
            if held_mark {
                self.canvas.callout_mark_drag = None;
                if let Some(p) = now {
                    self.run("modify", json!({"id": id, "mark": point(round(p))}));
                }
            }
        }
        let ring = [shown[0], P2(shown[1].0, shown[0].1), shown[1], P2(shown[0].0, shown[1].1)].map(at).to_vec();
        let mut shapes = vec![Shape::closed_line(
            ring,
            Stroke::new(1.0, if held_edge.is_some() || held_mark { pal().accent } else { canvas_pal().muted }),
        )];
        if self.tool == Tool::Modify {
            for g in geom::edge_grips(shown) {
                let r = Rect::from_center_size(at(g), vec2(9.0, 9.0));
                shapes.push(Shape::rect_filled(r, 1.0, pal().surface));
                shapes.push(Shape::rect_stroke(r, 1.0, Stroke::new(1.5, pal().accent), StrokeKind::Middle));
            }
        }
        // The mark being dragged follows the pointer, its leader stopping on the boundary.
        if held_mark && let Some(p) = now {
            let old = mark_at(mark, shown);
            shapes.push(Shape::circle_filled(old, r + 3.0, pal().surface));
            let target = render::detail_boundary_point(shown, p);
            let cursor = at(p);
            let target = at(target);
            let (dx, dy) = (target.x - cursor.x, target.y - cursor.y);
            let len = dx.hypot(dy).max(1e-6);
            shapes.push(Shape::line_segment(
                [pos2(cursor.x + dx / len * r, cursor.y + dy / len * r), target],
                Stroke::new(1.0, canvas_pal().text),
            ));
            shapes.push(Shape::circle_filled(cursor, r, pal().surface));
            shapes.push(Shape::circle_stroke(cursor, r, Stroke::new(1.0, canvas_pal().text)));
        }
        shapes
    }

    /// The level selected alone, with Modify, in section or elevation `id` in `rect` through `view`:
    /// a grip at each end of its line. A drag from one moves that end along the line, and its extent
    /// with it (`Model::level_extent_along`); on release, `modify`. What to paint over the view.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn level_grips(
        &mut self,
        ui: &Ui,
        response: &Response,
        rect: Rect,
        view: &View,
        id: Id,
        ends: Option<(f64, f64)>,
    ) -> Vec<Shape> {
        let m = std::sync::Arc::clone(&self.session.model);
        let level = match self.selection.as_slice() {
            &[l] if self.tool == Tool::Modify => m.level(l).map(|lv| (l, lv.elevation)),
            _ => None,
        };
        let Some(((level, z), (a, b))) = level.and_then(|(l, z)| Some(((l, z), ends?))) else {
            self.canvas.level_grip = None;
            return Vec::new();
        };
        let at = |along: f64| pos(rect.min, view.px(P2(along, z)));
        if response.drag_started_by(PointerButton::Primary)
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
            && let Some(far) = [(false, a), (true, b)].into_iter().find(|(_, e)| at(*e).distance(o) <= 8.0).map(|(far, _)| far)
        {
            self.canvas.level_grip = Some((level, far));
        }
        let held = self.canvas.level_grip.filter(|(l, _)| *l == level).map(|(_, far)| far);
        let now = ui.input(|i| i.pointer.latest_pos()).map(|q| round(view.mm((q.x - rect.min.x, q.y - rect.min.y))).0);
        let ends = match (held, now) {
            (Some(true), Some(to)) => (a, to.max(a + 100.0)),
            (Some(false), Some(to)) => (to.min(b - 100.0), b),
            _ => (a, b),
        };
        if response.drag_stopped()
            && let (Some(far), Some(to)) = (held, now)
        {
            self.canvas.level_grip = None;
            if !self.canvas.quick()
                && let Some([lo, hi]) = m.level_extent_along(level, id, far, to)
            {
                self.run("modify", json!({"id": level, "extent": [point(lo), point(hi)]}));
            }
        }
        let mut shapes = Vec::new();
        if held.is_some() {
            shapes.push(Shape::line_segment([at(ends.0), at(ends.1)], Stroke::new(1.5, pal().accent)));
        }
        for e in [ends.0, ends.1] {
            let r = Rect::from_center_size(at(e), vec2(9.0, 9.0));
            shapes.push(Shape::rect_filled(r, 1.0, pal().surface));
            shapes.push(Shape::rect_stroke(r, 1.0, Stroke::new(1.5, pal().accent), StrokeKind::Middle));
        }
        shapes
    }

    /// The framing system selected alone, with Modify: eight grips on its box in plan, four corners (nodes) and four side
    /// midpoints (edges). Dragging one writes the box to `envelope` through `framing_system`; the model's contour, its 3D
    /// wire box and the grips follow it.
    pub(crate) fn framing_grip_drag(&mut self, ui: &Ui, response: &Response, rect: Rect, view: &View) -> bool {
        let m = Arc::clone(&self.session.model);
        let system = match self.selection.as_slice() {
            &[id] if self.tool == Tool::Modify => match m.elements.get(id) {
                Some(Element::FramingSystem(sys)) => Some((id, sys)),
                _ => None,
            },
            _ => None,
        };
        let Some((id, sys)) = system else {
            self.canvas.framing_grip = None;
            return false;
        };
        let Some((lo, hi)) = m.framing_system_box(sys) else {
            self.canvas.framing_grip = None;
            return false;
        };
        let grips = framing_grip_points(lo, hi);
        let screen = |q: P2| pos(rect.min, view.px(q));
        if response.drag_started_by(PointerButton::Primary)
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
            && let Some(k) = grips.iter().position(|q| screen(*q).distance(o) <= FRAMING_GRIP)
        {
            self.canvas.framing_grip = Some((id, k));
        }
        let held = self.canvas.framing_grip.filter(|(held, _)| *held == id).map(|(_, k)| k);
        if response.drag_stopped()
            && let (Some(k), Some(q)) = (held, ui.input(|i| i.pointer.latest_pos()))
        {
            let p = view.mm((q.x - rect.min.x, q.y - rect.min.y));
            let (lo, hi) = framing_dragged_box(lo, hi, k, p);
            self.canvas.framing_grip = None;
            self.run("framing_system", json!({"id": id, "envelope": [lo, hi]}));
            return true;
        }
        held.is_some()
    }

    /// The grips [`BimApp::framing_grip_drag`] holds, and the box a drag would leave: what to paint over the plan.
    pub(crate) fn framing_grip_shapes(&self, m: &Model, view: &View, rect: Rect) -> Vec<Shape> {
        let [id] = self.selection.as_slice() else { return Vec::new() };
        if self.tool != Tool::Modify {
            return Vec::new();
        }
        let id = *id;
        let Some(Element::FramingSystem(sys)) = m.elements.get(id) else { return Vec::new() };
        let Some((lo, hi)) = m.framing_system_box(sys) else { return Vec::new() };
        let held = self.canvas.framing_grip.filter(|(held, _)| *held == id);
        let (lo, hi) = match (held, self.canvas.cursor) {
            (Some((_, k)), Some(p)) => framing_dragged_box(lo, hi, k, p),
            _ => (lo, hi),
        };
        let at = |q: P2| pos(rect.min, view.px(q));
        let mut shapes = Vec::new();
        let corners = framing_grip_points(lo, hi);
        if held.is_some() {
            let ring: Vec<Pos2> = [corners[0], corners[1], corners[2], corners[3]].into_iter().map(at).collect();
            shapes.push(Shape::closed_line(ring, Stroke::new(1.5, pal().accent)));
        }
        for q in corners {
            let r = Rect::from_center_size(at(q), vec2(9.0, 9.0));
            shapes.push(Shape::rect_filled(r, 1.0, pal().surface));
            shapes.push(Shape::rect_stroke(r, 1.0, Stroke::new(1.5, pal().accent), StrokeKind::Middle));
        }
        shapes
    }

    /// Add `found` to the selection with Ctrl, take it away with Shift, else select just it.
    /// The walls whose outlines a box from `a` to `b` takes, in screen points: wholly inside it from the left, touching it
    /// too from the right, as Modify's box does.
    pub(super) fn outline_walls_in_box(&self, m: &Model, view: &View, rect: Rect, a: (f32, f32), b: (f32, f32)) -> Vec<Id> {
        let at = |q: P2| {
            let (x, y) = view.px(q);
            pos2(rect.min.x + x, rect.min.y + y)
        };
        let r = Rect::from_two_pos(pos2(rect.min.x + a.0, rect.min.y + a.1), pos2(rect.min.x + b.0, rect.min.y + b.1));
        let crossing = b.0 < a.0;
        m.elements
            .iter()
            .filter(|(_, e)| matches!(e, Element::Wall(_)))
            .filter(|(id, _)| {
                let shown: Vec<Pos2> = walls::outline(m, **id).into_iter().map(at).collect();
                if shown.is_empty() {
                    return false;
                }
                if crossing {
                    shown.iter().any(|q| r.contains(*q)) || shown.windows(2).any(|w| r.intersects(Rect::from_two_pos(w[0], w[1])))
                } else {
                    shown.iter().all(|q| r.contains(*q))
                }
            })
            .map(|(&id, _)| id)
            .collect()
    }

    pub(crate) fn pick_up(&mut self, found: Vec<Id>, mods: Modifiers) {
        // Edit Hosts' Add or Remove: the stair, ramp or floor picked joins the railing's hosts or leaves them.
        if self.railing_host_pick_up(&found) {
            return;
        }
        // Edit Group's Add or Remove: what is picked joins the group or leaves it, and isn't selected.
        if self.group_pick_up(&found) {
            return;
        }
        if mods.shift {
            self.selection.retain(|id| !found.contains(id));
        } else if mods.command {
            for id in found {
                if !self.selection.contains(&id) {
                    self.selection.push(id);
                }
            }
        } else {
            self.selection = found;
        }
        if !self.selection.is_empty() {
            self.raise_context();
        }
    }

    /// The parameters a click puts down for `cat`, with the type (and a door's or window's family) picked for the tool.
    pub(crate) fn typed(&self, cat: &str, mut p: Value) -> Value {
        if matches!(cat, "door" | "window") {
            // Of a family, by default the project's usual door or window of one; else one of the project's own types.
            let (family, ty) = self.opening_pick(cat);
            if let Some(f) = family {
                p["family"] = json!(f);
            }
            if let Some(t) = ty {
                p["type"] = json!(t);
            }
        } else if let Some(t) = self.types.get(cat) {
            p["type"] = json!(t);
        }
        p
    }

    /// The opening both the ghost and the next click place. Measure facing from the physical centre
    /// of the resolved host, even for an arc or a wall drawn on a face rather than its centre line.
    pub(super) fn opening_params(&self, m: &Model, v: &View, level: Id, at: (f32, f32), door: bool) -> Value {
        let cursor = v.mm(at);
        let mut params = self.typed(if door { "door" } else { "window" }, json!({"at": point(round(cursor)), "level": level}));
        if let Ok(Element::Door(o) | Element::Window(o)) = opening_of(m, &params, door) {
            if let Some(middle) = m.centred(&o, SNAP / v.scale) {
                params["offset"] = json!(middle);
            }
            if let Some(w) = m.wall(o.host) {
                let side = Axis::of(w).project(cursor).1 < walls::centre(m, w);
                if door {
                    if m.door_flips(o.family.as_deref(), &o.type_name).hand {
                        params["flip_hand"] = json!(self.door_flip_hand);
                        params["flip_facing"] = json!(side);
                    }
                } else {
                    // The window's face is the pointer's side, or the other way round while Space asks for it.
                    params["flip_facing"] = json!(side ^ self.window_flip_facing);
                }
            }
        }
        params
    }
}
