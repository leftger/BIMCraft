#[allow(unused_imports)]
use super::*;

impl BimApp {
    /// The wall, run or grid selected alone, with Modify: the one whose ends are grips.
    pub(super) fn gripped(&self) -> Option<Id> {
        // Walls' Outline picks walls; it does not move their ends.
        if self.outline_pending {
            return None;
        }
        let m = &self.session.model;
        match (self.selection.as_slice(), &self.tool) {
            (&[id], Tool::Modify)
                if m.wall(id).is_some() || m.run_of(id).is_some() || matches!(m.elements.get(id), Some(Element::Grid(_))) =>
            {
                Some(id)
            }
            _ => None,
        }
    }

    /// The ends of the element whose ends are grips, `(start, end)`: a wall's, a run's or a grid's line.
    pub(super) fn grip_ends(m: &Model, id: Id) -> Option<(P2, P2)> {
        match m.elements.get(id)? {
            Element::Wall(w) => Some((w.start, w.end)),
            Element::Grid(g) => Some((g.start, g.end)),
            e => Some((e.run()?.start, e.run()?.end)),
        }
    }

    /// Where the gripped end (else `start`, the line's other end) goes for a drag to pixel `q`:
    /// what that snaps to from the fixed end; with Ctrl, along that line at the line's own length,
    /// so it turns about the fixed end.
    pub(super) fn grip_target(
        &self,
        m: &Model,
        level: Id,
        v: &View,
        (ends, start): ((P2, P2), bool),
        q: (f32, f32),
        mods: Modifiers,
    ) -> (Found, P2) {
        let (mine, fixed) = if start { (ends.0, ends.1) } else { (ends.1, ends.0) };
        let found = self.snap(m, level, v, q, &[fixed], mods.shift);
        let at = if mods.command && fixed.dist(found.at) > TOL {
            micron(fixed + (found.at - fixed).unit() * mine.dist(fixed))
        } else {
            found.at
        };
        // A wall of a Fixed Grid stays in its pattern's lengths.
        let wall = self.gripped().and_then(|id| m.wall(id));
        let pattern = wall.and_then(|w| m.types.wall.get(&w.type_name)).and_then(|t| t.curtain.as_ref()).map(|l| &l.columns);
        let at = self.fixed_end(pattern.filter(|d| d.fit == bimcraft_core::curtain::Fit::Fixed), fixed, at);
        (found, at)
    }

    /// A drag from an end of the selected wall, run or grid moves that end: its angle and length follow
    /// the cursor, with the snaps and angle guides from the other end (Ctrl keeps the length); on
    /// release, `move`, and the walls joined there follow.
    pub(super) fn grip_drag(&mut self, ui: &Ui, response: &Response, rect: Rect, view: &View, level: Id) {
        let Some(id) = self.gripped() else {
            self.canvas.grip = None;
            return;
        };
        let m = std::sync::Arc::clone(&self.session.model);
        let Some(ends) = Self::grip_ends(&m, id) else { return };
        let at = |p: P2| pos(rect.min, view.px(p));
        if response.drag_started_by(PointerButton::Primary)
            && self.canvas.crop_drag.is_none()
            && self.canvas.callout_drag.is_none()
            && self.canvas.callout_mark_drag.is_none()
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
        {
            let near = |p: P2| at(p).distance(o);
            let nearest = [(true, ends.0), (false, ends.1)]
                .into_iter()
                .filter(|(_, p)| near(*p) <= 8.0)
                .min_by(|a, b| near(a.1).total_cmp(&near(b.1)));
            if let Some((start, _)) = nearest {
                self.canvas.grip = Some((id, start));
            }
        }
        let Some((held, start)) = self.canvas.grip else { return };
        if held != id {
            self.canvas.grip = None;
            return;
        }
        if response.drag_stopped() {
            self.canvas.grip = None;
            if !self.canvas.quick()
                && let Some(q) = ui.input(|i| i.pointer.latest_pos())
            {
                let mods = ui.input(|i| i.modifiers);
                let (_, to) = self.grip_target(&m, level, view, (ends, start), (q.x - rect.min.x, q.y - rect.min.y), mods);
                self.snap_once = None;
                let by = to - if start { ends.0 } else { ends.1 };
                if by.length() > 1e-6 {
                    self.run("move", json!({"ids": [id], "by": point(by), "end": if start { "start" } else { "end" }}));
                }
            }
        }
    }

    /// The selected wall's, run's or grid's grips at its ends and, beside each for a wall, its angle to
    /// click and type: the wall turns about that end. Dragging one, the element as it would stand,
    /// with its ruler.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn grip_overlay(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect, level: Id, d: &Drawing, place: Place) {
        let Some(id) = self.gripped() else {
            self.angle_edit = None;
            return;
        };
        let Some(ends) = Self::grip_ends(m, id) else { return };
        let wall = m.wall(id).cloned();
        let is_grid = matches!(m.elements.get(id), Some(Element::Grid(_)));
        let p = ui.painter_at(rect);
        let at = |q: P2| pos(rect.min, v.px(q));
        let held = self.canvas.grip.filter(|(g, _)| *g == id).map(|(_, start)| start);
        let mut ends_drawn = [ends.0, ends.1];
        if let (Some(start), Some(q)) = (held, ui.input(|i| i.pointer.latest_pos())) {
            let (mods, q) = (ui.input(|i| i.modifiers), (q.x - rect.min.x, q.y - rect.min.y));
            let (found, to) = self.grip_target(m, level, v, (ends, start), q, mods);
            let sc = Scene { p: &p, m, d, place, level, key: level, v };
            // The element as it would stand: its outline, and the ruler from the end that stays.
            let moved_ends = if start { (to, ends.1) } else { (ends.0, to) };
            let ring: Vec<P2> = match &wall {
                // A wall's faces, where its location line puts them.
                Some(w) => {
                    let moved = Wall { start: moved_ends.0, end: moved_ends.1, ..w.clone() };
                    let (ext, int) = walls::faces(m, &moved);
                    let axis = Axis::of(&moved);
                    let (left, right) = (axis.points(0.0, axis.length(), ext), axis.points(0.0, axis.length(), int));
                    left.into_iter().chain(right.into_iter().rev()).collect()
                }
                // A grid is its line.
                None if is_grid => vec![moved_ends.0, moved_ends.1],
                // A run's footprint across its axis, in the state it would take.
                None => m
                    .elements
                    .get(id)
                    .and_then(|e| {
                        let mut e = e.clone();
                        let r = e.run_mut()?;
                        (r.start, r.end) = moved_ends;
                        m.run_geom(&e).map(|g| g.footprint())
                    })
                    .unwrap_or_default(),
            };
            let ring: Vec<Pos2> = ring.into_iter().map(&at).collect();
            let stroke = Stroke::new(1.0, pal().accent);
            p.add(if is_grid { Shape::line(ring, stroke) } else { Shape::closed_line(ring, stroke) });
            let fixed = if start { ends.1 } else { ends.0 };
            p.extend(ruler_shapes(&sc, fixed, to, GuideLook::of(&p, self.refined_guides())));
            self.show_snap(&sc, &found, Lock::Free);
            self.canvas.found.set(Some(found));
            let r = snap::ruler(fixed, to);
            let reading = format!("{}  {}", m.with_unit(r.length), degrees(if start { norm_turn(r.angle + 180.0) } else { r.angle }));
            tag(&p, at(to) + vec2(12.0, -12.0), Align2::LEFT_BOTTOM, reading);
            ends_drawn[usize::from(!start)] = to;
        }
        for (k, e) in ends_drawn.into_iter().enumerate() {
            let r = Rect::from_center_size(at(e), vec2(9.0, 9.0));
            let live = held.is_some_and(|s| s == (k == 0));
            p.rect_filled(r, 1.0, if live { pal().accent } else { pal().surface });
            p.rect_stroke(r, 1.0, Stroke::new(1.5, pal().accent), StrokeKind::Middle);
        }
        // Angles to type are a wall's: a run turns with its other commands.
        if held.is_none()
            && let Some(w) = wall
        {
            self.wall_angles(ui, &p, id, &w, v, rect);
        }
    }

    /// A selected wall's angle beside each end, to click and type: the wall turns about that end,
    /// to the angle typed (degrees from east, counter-clockwise).
    pub(super) fn wall_angles(&mut self, ui: &mut Ui, p: &Painter, id: Id, w: &Wall, v: &View, rect: Rect) {
        let (a, b) = (pos(rect.min, v.px(w.start)), pos(rect.min, v.px(w.end)));
        if a.distance(b) < 80.0 {
            return;
        }
        let u = (b - a).normalized();
        let angle = snap::ruler(w.start, w.end).angle;
        let text = degrees(angle);
        let font = FontId::proportional(12.0);
        let (mut done, mut clicked) = (None, None);
        for start in [true, false] {
            let anchor = if start { a - u * 32.0 } else { b + u * 32.0 };
            let size = p.layout_no_wrap(text.clone(), font.clone(), pal().accent).size() + vec2(10.0, 4.0);
            let at = Rect::from_center_size(anchor, size);
            let field = ui.id().with(("wall angle", id, start));
            match &mut self.angle_edit {
                Some((wall, which, typed)) if *wall == id && *which == start => {
                    let edit = ui.put(at.expand2(vec2(18.0, 2.0)), TextEdit::singleline(typed).id(field).horizontal_align(Align::Center));
                    if edit.lost_focus() {
                        done = Some((start, ui.input(|i| !i.key_pressed(Key::Escape)).then(|| typed.clone())));
                    } else if !edit.has_focus() {
                        edit.request_focus();
                    }
                }
                _ => {
                    let r = ui.interact(at, field, Sense::click());
                    let which = t(if start { "start" } else { "end" });
                    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tf("Turn the wall about its {}: {}", &[which, &text])));
                    p.rect_filled(at, 2.0, pal().surface);
                    p.text(at.center(), Align2::CENTER_CENTER, &text, font.clone(), if r.hovered() { pal().hover } else { pal().accent });
                    if r.clicked() {
                        clicked = Some(start);
                    }
                }
            }
        }
        if let Some(start) = clicked {
            self.angle_edit = Some((id, start, text));
        }
        if let Some((start, typed)) = done {
            self.angle_edit = None;
            let Some(typed) = typed else { return };
            match number(typed.trim().trim_end_matches('°')) {
                Some(deg) => {
                    let mut by = (deg - angle).rem_euclid(360.0);
                    if by > 180.0 {
                        by -= 360.0;
                    }
                    // The label reads to the hundredth: what it said, typed back, turns nothing.
                    if by.abs() > 1e-9 && (deg - (angle * 100.0).round() / 100.0).abs() > 1e-9 {
                        let about = if start { w.start } else { w.end };
                        self.run("rotate", json!({"ids": [id], "about": point(about), "angle": by}));
                    }
                }
                None => self.status = Status { text: tf("`{}` is not an angle", &[typed.trim()]), error: true },
            }
        }
    }

    /// A temporary dimension's number at `at`, which a click turns into a field to type a new one: what was typed once
    /// the field is left (None inside it for Esc). `key` is the element and which of its dimensions.
    pub(super) fn dimension_number(&mut self, ui: &mut Ui, at: Rect, key: (Id, usize), text: &str) -> Option<Option<String>> {
        let look = NumberInk { size: 12.0, color: pal().accent };
        self.number_field(ui, at, key, text, bimcraft_i18n::msg!("Temporary dimension {}"), look)
    }

    /// A dimension's number at `at`, as [`dimension_number`](Self::dimension_number) shows one, named `name` (with the number
    /// in it) for the screen reader. A field opens empty: what was typed once it is left (None for Esc, an empty one, or a
    /// click elsewhere), and a null for a number left empty.
    pub(super) fn number_field(
        &mut self,
        ui: &mut Ui,
        at: Rect,
        key: (Id, usize),
        text: &str,
        name: &str,
        look: NumberInk,
    ) -> Option<Option<String>> {
        let font = FontId::proportional(look.size);
        let field = ui.id().with(("temporary dimension", key));
        let (mut done, mut start, mut escaped) = (None, false, false);
        match &mut self.dim_edit {
            Some((id, n, typed)) if (*id, *n) == key => {
                self.over_dimension_control = true;
                let edit = ui.put(at.expand2(vec2(18.0, 2.0)), TextEdit::singleline(typed).id(field).horizontal_align(Align::Center));
                if edit.lost_focus() {
                    escaped = ui.input(|i| i.key_pressed(Key::Escape));
                    let typed = typed.trim().to_string();
                    done = Some((!escaped && !typed.is_empty()).then_some(typed));
                } else if !edit.has_focus() {
                    edit.request_focus();
                }
            }
            _ => {
                let r = ui.interact(at, field.with("number"), Sense::click());
                if r.hovered() {
                    self.over_dimension_control = true;
                }
                r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tf(name, &[text])));
                ui.painter().rect_filled(at, 2.0, pal().surface);
                let ink = if r.hovered() { pal().hover } else { look.color };
                ui.painter().text(at.center(), Align2::CENTER_CENTER, text, font, ink);
                start = r.clicked();
            }
        }
        if start {
            self.dim_edit = Some((key.0, key.1, String::new()));
        }
        if escaped {
            self.dim_edit_escaped = true;
        }
        if done.is_some() {
            self.dim_edit = None;
        }
        done
    }

    /// A selected aligned or linear dimension's constraints, as Revit shows them: a padlock under each segment, which a
    /// click locks at its length or unlocks, and past its end, over a string of two segments or more, EQ, which a click
    /// makes equal or not (crossed out while it isn't).
    pub(super) fn dimension_constraints(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect, id: Id, d: &Dimension) {
        if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) {
            return;
        }
        let (n, cross) = m.crossings(d);
        if cross.len() < 2 {
            return;
        }
        let screen = |q: P2| pos(rect.min, v.px(q));
        let on = |s: f64| screen(d.at + n * s);
        // On screen: off the line to the side its numbers aren't.
        let side = (screen(d.at - n.perp()) - screen(d.at)).normalized();
        let p = ui.painter_at(rect);
        for (i, pair) in cross.windows(2).enumerate() {
            let [(s0, _), (s1, _)] = pair else { continue };
            let at = on((s0 + s1) / 2.0) + side * 14.0;
            let locked = d.locked.iter().any(|l| l.segment == i);
            let r = ui.interact(Rect::from_center_size(at, vec2(16.0, 18.0)), ui.id().with(("dimension lock", id, i)), Sense::click());
            if r.hovered() {
                self.over_dimension_control = true;
            }
            let name = tf("Lock segment {}", &[&(i + 1).to_string()]);
            r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, locked, name.clone()));
            let ink = if r.hovered() {
                pal().hover
            } else if locked {
                pal().accent
            } else {
                pal().muted
            };
            padlock(&p, at, locked, ink);
            let r = r.on_hover_text(if locked {
                tf("Segment {} is locked at its length: what it measures to moves together. Click to unlock it", &[&(i + 1).to_string()])
            } else {
                tf("Lock segment {} at its length, so what it measures to moves together", &[&(i + 1).to_string()])
            });
            if r.clicked() {
                let mut segments: Vec<usize> = d.locked.iter().map(|l| l.segment).filter(|&s| s != i).collect();
                if !locked {
                    segments.push(i);
                }
                self.run("dimension_constraint", json!({"id": id, "locked": segments}));
            }
        }
        // Each segment's number, which a click turns into a field: a length typed there moves what the segment ends at
        // (`dimension_value`), as a temporary dimension's does; under it, a small T opens the number's Dimension Text.
        if m.dimension_type(d).string == bimcraft_core::dims::DimString::Continuous {
            for (i, (pair, label)) in cross.windows(2).zip(m.dimension_labels(d)).enumerate() {
                let [(s0, _), (s1, _)] = pair else { continue };
                let size = p.layout_no_wrap(label.clone(), FontId::proportional(12.0), pal().accent).size() + vec2(10.0, 4.0);
                let at = Rect::from_center_size(on((s0 + s1) / 2.0) - side * 12.0, size);
                // A larger button over the number, which opens the same Dimension Text the double click does.
                let icon = Rect::from_center_size(at.center() - vec2(0.0, at.height() / 2.0 + 12.0), vec2(24.0, 20.0));
                let r = ui.interact(icon, ui.id().with(("dimension text", id, i)), Sense::click());
                if r.hovered() {
                    self.over_dimension_control = true;
                }
                r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, t("Dimension text")));
                let ink = if r.hovered() { pal().hover } else { pal().accent_ink };
                p.rect_filled(icon, 3.0, pal().surface);
                p.rect_stroke(icon, 3.0, Stroke::new(1.0, ink), StrokeKind::Inside);
                p.text(icon.center(), Align2::CENTER_CENTER, "Aa", FontId::proportional(12.0), ink);
                if r.clicked() {
                    self.dimension_text_dialog = Some(crate::dimtypes::DimensionTextDialog::new(m, id, i));
                }
                let look = NumberInk { size: 12.0, color: pal().accent };
                let Some(Some(typed)) = self.number_field(ui, at, (id, i), &label, bimcraft_i18n::msg!("Dimension {}"), look) else {
                    continue;
                };
                match m.units.parse(&typed) {
                    Some(value) => {
                        self.run("dimension_value", json!({"id": id, "segment": i, "value": value}));
                    }
                    None => self.status = Status { text: tf("`{}` is not a length", &[typed.trim()]), error: true },
                }
            }
        }
    }

    /// A selected element's dimensions, whose numbers are picked to type a value into: shown smaller and in the accent's
    /// ink (Revit's own), a click opening an empty field. What is typed moves the selected element, the far reference
    /// staying where it is; an equal dimension takes its value at the end opposite the element.
    pub(super) fn dimension_highlights(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect, key: Id) {
        if self.tool != Tool::Modify || self.canvas.drag.is_some() || self.canvas.grip.is_some() || self.drawing.grip.is_some() {
            return;
        }
        let &[sel] = self.selection.as_slice() else { return };
        if matches!(m.elements.get(sel), Some(Element::Dimension(_))) {
            return;
        }
        let Some(sel_guid) = m.elements.guid(sel) else { return };
        let screen = |q: P2| pos(rect.min, v.px(q));
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let p = ui.painter_at(rect);
        // The dimensions that point at it, through the lookup: walking every element each frame cost a tower a second a frame.
        let lookup = m.lookup();
        let dims: Vec<(Id, Dimension)> = lookup
            .referrers(&sel_guid)
            .filter_map(|id| Some((id, m.elements.get(id)?)))
            .filter_map(|(id, e)| match e {
                Element::Dimension(d)
                    if matches!(d.kind, DimKind::Aligned | DimKind::Linear)
                        && !d.alignment
                        && m.annotation_in(e, key, matches!(self.sheet, Sheet::Ceiling(_)))
                        && d.refs.iter().any(|r| r.id == sel_guid) =>
                {
                    Some((id, d.clone()))
                }
                _ => None,
            })
            .collect();
        for (id, d) in dims {
            let (n, cross) = m.crossings(&d);
            if cross.len() < 2 {
                continue;
            }
            let side = (screen(d.at - n.perp()) - screen(d.at)).normalized();
            let on = |s: f64| screen(d.at + n * s);
            let labels = m.dimension_labels(&d);
            for (i, (pair, label)) in cross.windows(2).zip(labels).enumerate() {
                let [(s0, _), (s1, _)] = pair else { continue };
                let size = p.layout_no_wrap(label.clone(), FontId::proportional(11.0), pal().accent_ink).size() + vec2(10.0, 4.0);
                let at = Rect::from_center_size(on((s0 + s1) / 2.0) - side * 12.0, size);
                let editing = matches!(&self.dim_edit, Some((eid, ei, _)) if (*eid, *ei) == (id, i));
                if pointer.is_some_and(|q| at.expand2(vec2(18.0, 2.0)).contains(q)) || editing {
                    self.over_dimension_control = true;
                }
                let look = NumberInk { size: 11.0, color: pal().accent_ink };
                let Some(Some(typed)) = self.number_field(ui, at, (id, i), &label, bimcraft_i18n::msg!("Dimension {}"), look) else {
                    continue;
                };
                let Some(value) = m.units.parse(&typed) else {
                    self.status = Status { text: tf("`{}` is not a length", &[typed.trim()]), error: true };
                    continue;
                };
                // The far reference stays: the clicked segment's other station, or an equal dimension's opposite end.
                let (_, st) = m.stations(&d);
                let hold = if d.equal {
                    let k = st.len().saturating_sub(1);
                    let near = st.iter().position(|(_, _, r)| r.id == sel_guid).unwrap_or(0);
                    st.get(if near * 2 <= k { k } else { 0 }).map(|(_, _, r)| *r)
                } else {
                    match (st.get(i), st.get(i + 1)) {
                        (Some((_, _, a)), Some((_, _, b))) if a.id == sel_guid => Some(*b),
                        (Some((_, _, a)), Some((_, _, b))) if b.id == sel_guid => Some(*a),
                        _ => None,
                    }
                };
                let mut params = json!({"id": id, "segment": i, "value": value});
                if let Some(hold) = hold {
                    params["hold"] = json!(hold);
                }
                self.run("dimension_value", params);
            }
        }
    }

    /// A selected element's dimensions, each number picked as [`dimension_highlights`](Self::dimension_highlights) says.
    pub(super) fn dimension_overlays(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect, key: Id) {
        self.dimension_reference_highlight(ui, m, v, rect);
        if let Some(edit) = &self.dimension_refs_edit {
            // The references picked so far, each marked where it crosses the line being edited.
            if let Some(Element::Dimension(old)) = m.elements.get(edit.id) {
                let d = Dimension { refs: edit.refs.clone(), ..old.clone() };
                let (_, st) = m.stations(&d);
                let p = ui.painter_at(rect);
                for (_, _, r) in st {
                    if let Ok((a, b)) = m.reference_geometry(&r) {
                        let c = pos(rect.min, v.px((a + b) * 0.5));
                        p.circle_stroke(c, 7.0, Stroke::new(2.0, pal().accent));
                    }
                }
            }
            return;
        }
        self.dimension_segment_highlight(ui, m, v, rect);
        self.dimension_eq_hint(ui, m, v, rect, key);
        self.dimension_highlights(ui, m, v, rect, key);
    }

    /// The equality control over the middle of a dimension's chain: over an equal chain while the pointer is near it, and
    /// always while the dimension is selected. A click makes the chain equal or not, as Revit's EQ; one that isn't equal
    /// wears it struck through. Screen only: never drawn in a plan, a PNG or on paper.
    pub(super) fn dimension_eq_hint(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect, key: Id) {
        let cursor = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p));
        let q = cursor.map(|p| v.mm((p.x - rect.min.x, p.y - rect.min.y)));
        let near = 25.0 / v.scale;
        let mut toggle: Option<(Id, bool)> = None;
        let p = ui.painter_at(rect);
        // Only the dimensions of this view that may show the control: the one selected, and equal ones. Each dimension's stations
        // are its references' geometry, walls' outlines among them, so finding them for every dimension of a tower every frame
        // took most of a second.
        let lookup = m.lookup();
        for id in lookup.dimensions() {
            let Some(e @ Element::Dimension(d)) = m.elements.get(id) else { continue };
            if d.alignment || !matches!(d.kind, DimKind::Aligned | DimKind::Linear) {
                continue;
            }
            let selected = matches!(self.selection.as_slice(), [one] if *one == id) && self.tool == Tool::Modify;
            if !(selected || d.equal && cursor.is_some()) || !m.annotation_in(e, key, matches!(self.sheet, Sheet::Ceiling(_))) {
                continue;
            }
            let (n, st) = m.stations(d);
            if st.len() < 3 {
                continue;
            }
            let (first, last) = (st[0].0, st[st.len() - 1].0);
            let hovered = q.is_some_and(|q| {
                let s = (q - d.at).dot(n);
                s >= first - near && s <= last + near && (q - (d.at + n * s)).length() <= near
            });
            if !selected && !(hovered && d.equal) {
                continue;
            }
            let at = pos(rect.min, v.px(d.at + n * ((first + last) / 2.0))) + vec2(0.0, -30.0);
            let text = m.dimension_type(d).equality_text;
            let size = p.layout_no_wrap(text.clone(), FontId::proportional(12.0), pal().accent_ink).size() + vec2(10.0, 4.0);
            let chip = Rect::from_center_size(at, size);
            let r = ui.interact(chip, ui.id().with(("dimension eq", id)), Sense::click());
            if r.hovered() {
                self.over_dimension_control = true;
            }
            r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, d.equal, t("Equal")));
            let ink = if r.hovered() {
                pal().hover
            } else if d.equal {
                pal().accent
            } else {
                pal().muted
            };
            p.rect_filled(chip, 3.0, pal().surface);
            p.rect_stroke(chip, 3.0, Stroke::new(1.0, ink), StrokeKind::Inside);
            p.text(at, Align2::CENTER_CENTER, text, FontId::proportional(12.0), ink);
            if !d.equal {
                p.line_segment([chip.left_bottom() + vec2(4.0, -3.0), chip.right_top() + vec2(-4.0, 3.0)], Stroke::new(1.2, ink));
            }
            if r.clicked() {
                toggle = Some((id, !d.equal));
            }
        }
        if let Some((id, equal)) = toggle {
            self.run("dimension_constraint", json!({"id": id, "equal": equal}));
        }
    }

    /// The reference Tab picked on the element under the cursor, drawn over the plan: a line brightened, or a corner ringed.
    pub(super) fn dimension_reference_highlight(&self, ui: &Ui, m: &Model, v: &View, rect: Rect) {
        let Some((_, r)) = self.dimension_reference_hover else { return };
        let Ok((a, b)) = m.reference_geometry(&r) else { return };
        let p = ui.painter_at(rect);
        if a.dist(b) > 1e-9 {
            p.line_segment([pos(rect.min, v.px(a)), pos(rect.min, v.px(b))], Stroke::new(3.5, pal().accent));
        } else {
            p.circle_stroke(pos(rect.min, v.px(a)), 6.0, Stroke::new(2.0, pal().accent));
        }
    }

    /// The segment Tab picked, or a click selected, drawn over the dimension line: brighter while it is the picked one.
    pub(super) fn dimension_segment_highlight(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect) {
        let Some((id, segment)) = self.dimension_segment.or(self.dimension_segment_hover) else { return };
        let Some(Element::Dimension(d)) = m.elements.get(id) else {
            self.dimension_segment = None;
            self.dimension_segment_hover = None;
            return;
        };
        let (n, st) = m.stations(d);
        let (Some(a), Some(b)) = (st.get(segment), st.get(segment + 1)) else { return };
        let on = |s: f64| pos(rect.min, v.px(d.at + n * s));
        let p = ui.painter_at(rect);
        let (ink, width) = if self.dimension_segment == Some((id, segment)) { (pal().accent, 5.0) } else { (pal().hover, 3.0) };
        p.line_segment([on(a.0), on(b.0)], Stroke::new(width, ink));
        p.circle_filled(on((a.0 + b.0) / 2.0), 5.0, ink);
    }

    /// Starts Edit Dimension References on the selected dimension, if it is one.
    pub(crate) fn start_dimension_refs_edit(&mut self) {
        let &[id] = self.selection.as_slice() else { return };
        let Some(Element::Dimension(d)) = self.session.model.elements.get(id) else { return };
        if d.alignment {
            return;
        }
        self.tool = Tool::Modify;
        self.dimension_reference_hover = None;
        self.dimension_refs_edit = Some(DimensionRefsEdit { id, refs: d.refs.clone(), at: d.at });
    }

    /// Confirms Edit Dimension References: one command, one undo step; nothing while fewer than two references are left.
    pub(crate) fn commit_dimension_refs(&mut self) {
        let Some(edit) = self.dimension_refs_edit.take() else { return };
        self.dimension_reference_hover = None;
        if edit.refs.len() < 2 {
            self.status = Status { text: bimcraft_i18n::msg!("A dimension has two references at least.").to_string(), error: true };
            return;
        }
        // The line may have been dragged while its references were picked: commit where the dimension is now.
        let (at, same) = match self.session.model.elements.get(edit.id) {
            Some(Element::Dimension(d)) => (d.at, d.refs == edit.refs),
            _ => (edit.at, false),
        };
        // Nothing picked differently: leaving the mode is enough, and makes no undo step.
        if same {
            return;
        }
        if self.run("dimension", json!({"id": edit.id, "refs": edit.refs, "at": point(at)})).is_none() {
            self.dimension_refs_edit = Some(edit);
        }
    }

    /// A click while editing a dimension's references: one picked again goes, another is added; a click in the open confirms
    /// and leaves the mode. The line moves only by dragging.
    pub(super) fn dimension_refs_click(&mut self, m: &Model, _key: Id, v: &View, at: (f32, f32), hovered: Option<Id>) {
        let Some(mut edit) = self.dimension_refs_edit.take() else { return };
        let q = v.mm(at);
        // The reference Tab picked, else the one nearest the cursor: a face, an axis or a corner.
        let picked = self
            .dimension_reference_hover
            .filter(|(id, _)| Some(*id) == hovered)
            .map(|(_, r)| r)
            .or_else(|| hovered.and_then(|id| dimension_pick(m, &edit.refs, id, q, 2.0 * f64::from(PICK) / v.scale)));
        self.dimension_reference_hover = None;
        if let Some(r) = picked {
            if let Some(i) = edit.refs.iter().position(|x| *x == r) {
                edit.refs.remove(i);
            } else {
                edit.refs.push(r);
            }
            self.dimension_refs_edit = Some(edit);
            return;
        }
        // A click in the open confirms the edit and leaves the mode; the line itself is moved by dragging, not here.
        self.dimension_refs_edit = Some(edit);
        self.commit_dimension_refs();
    }

    /// The locks of the dimensions in plan `key`, shown whether they're selected or not, as Revit shows them: a shut padlock
    /// under each locked segment, and where Align left a lock, a padlock a click on which unlocks it (deletes the lock). The
    /// dimension selected alone shows its own, which a click toggles (`dimension_constraints`); and while Align's last two
    /// lines are lined up, an open padlock a click on which locks them (`align` with `lock`).
    pub(super) fn locks(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect, key: Id) {
        let screen = |q: P2| pos(rect.min, v.px(q));
        let p = ui.painter_at(rect);
        let alone = match (self.selection.as_slice(), &self.tool) {
            (&[id], Tool::Modify) => Some(id),
            _ => None,
        };
        let mut unlock = None;
        let mut unlocked: Vec<(Id, usize)> = Vec::new();
        // The dimensions through the lookup, which keeps them: a tower's every element walked each frame cost a frame.
        let lookup = m.lookup();
        for id in lookup.dimensions() {
            let Some(e @ Element::Dimension(d)) = m.elements.get(id) else { continue };
            if d.locked.is_empty() || Some(id) == alone || !m.annotation_in(e, key, matches!(self.sheet, Sheet::Ceiling(_))) {
                continue;
            }
            if d.alignment {
                let at = screen(d.at) + vec2(12.0, -12.0);
                let r = ui.interact(Rect::from_center_size(at, vec2(16.0, 18.0)), ui.id().with(("alignment lock", id)), Sense::click());
                if r.hovered() {
                    self.over_dimension_control = true;
                }
                r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, true, t("Unlock alignment")));
                padlock(&p, at, true, if r.hovered() { pal().hover } else { pal().accent });
                if r.clicked() {
                    unlock = Some(id);
                }
                continue;
            }
            let (n, cross) = m.crossings(d);
            let on = |s: f64| screen(d.at + n * s);
            let side = (screen(d.at - n.perp()) - screen(d.at)).normalized();
            for (i, pair) in cross.windows(2).enumerate() {
                let [(s0, _), (s1, _)] = pair else { continue };
                if d.locked.iter().any(|l| l.segment == i) {
                    let at = on((s0 + s1) / 2.0) + side * 14.0;
                    let r = ui.interact(Rect::from_center_size(at, vec2(18.0, 20.0)), ui.id().with(("shown lock", id, i)), Sense::click());
                    if r.hovered() {
                        self.over_dimension_control = true;
                    }
                    let name = tf("Locked segment {}", &[&(i + 1).to_string()]);
                    r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, true, name.clone()));
                    padlock(&p, at, true, if r.hovered() { pal().hover } else { pal().muted });
                    if r.clicked() {
                        unlocked.push((id, i));
                    }
                }
            }
        }
        for (id, i) in unlocked {
            let Some(Element::Dimension(d)) = self.session.model.elements.get(id) else { continue };
            let segments: Vec<usize> = d.locked.iter().map(|l| l.segment).filter(|&s| s != i).collect();
            self.run("dimension_constraint", json!({"id": id, "locked": segments}));
        }
        if let Some(id) = unlock {
            self.run("delete", json!({"ids": [id]}));
        }
        // Align's offer, while its tool is on.
        let Some(lock) = self.drawing.align_lock.filter(|_| matches!(self.tool, Tool::Align(_))) else { return };
        let at = screen((lock.line.0 + lock.line.1) * 0.5) + vec2(12.0, -12.0);
        let r = ui.interact(Rect::from_center_size(at, vec2(16.0, 18.0)), ui.id().with("align lock"), Sense::click());
        r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, false, t("Lock alignment")));
        padlock(&p, at, false, if r.hovered() { pal().hover } else { pal().accent });
        if r.clicked() {
            let (a, b) = (lock.reference, lock.line);
            let mut params = json!({"id": lock.id, "reference": [point(a.0), point(a.1)], "line": [point(b.0), point(b.1)], "lock": true});
            if let Some(to) = lock.to {
                params["to"] = json!(to);
            }
            if self.run("align", params).is_some() {
                self.drawing.align_lock = None;
            }
        }
    }

    /// The selected wall's length as a temporary dimension beside it, as Revit shows one; a door's or a window's two,
    /// to the ends of its wall. A click on a number types a new length: a wall's end moves (the walls joined there
    /// follow), an opening slides along its wall.
    pub(super) fn temporary_dimension(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect) {
        self.over_dimension_control = false;
        let &[id] = self.selection.as_slice() else {
            self.dim_edit = None;
            return;
        };
        if self.tool != Tool::Modify || self.canvas.drag.is_some() || self.canvas.grip.is_some() || self.drawing.grip.is_some() {
            return;
        }
        match m.elements.get(id) {
            Some(Element::Door(o) | Element::Window(o)) => return self.opening_dimension(ui, m, v, rect, id, o),
            Some(e @ (Element::Column(_) | Element::StructuralColumn(_) | Element::Footing(_) | Element::Component(_))) => {
                return self.standing_dimension(ui, m, v, rect, id, e);
            }
            Some(Element::Dimension(d)) => return self.dimension_constraints(ui, m, v, rect, id, d),
            _ => {}
        }
        let Some(w) = m.wall(id) else { return };
        let (a, b) = (pos(rect.min, v.px(w.start)), pos(rect.min, v.px(w.end)));
        let along = b - a;
        if along.length() < 24.0 {
            return;
        }
        let u = along / along.length();
        // On the side away from the middle of the view: outside, for an outside wall.
        let n = vec2(u.y, -u.x);
        let n = if (a + along / 2.0 + n - rect.center()).length() < (a + along / 2.0 - n - rect.center()).length() { -n } else { n };
        let off = (m.thickness(w) / 2.0 * v.scale) as f32 + 18.0;
        let stroke = Stroke::new(1.0, pal().accent);
        let p = ui.painter_at(rect);
        let axis = Axis::of(w);
        let length = axis.length();
        // Along a curved wall, an arc round its outside; its number at the arc's middle.
        let middle = if axis.centre().is_some() {
            // Turning left, its left is in toward the centre: outside, to its right.
            let side = w.arc.signum();
            let along_arc = |px: f32| axis.points(0.0, length, -side * f64::from(px) / v.scale).into_iter().map(|q| pos(rect.min, v.px(q)));
            p.add(Shape::line(along_arc(off).collect(), stroke));
            for s in [0.0, length] {
                let (i, o) = (axis.at(s, -side * f64::from(off - 10.0) / v.scale), axis.at(s, -side * f64::from(off + 4.0) / v.scale));
                p.line_segment([pos(rect.min, v.px(i)), pos(rect.min, v.px(o))], stroke);
            }
            pos(rect.min, v.px(axis.at(length / 2.0, -side * f64::from(off + 11.0) / v.scale)))
        } else {
            dimension_line(&p, a, b, n, off)
        };
        let text = m.length(length);
        let size = p.layout_no_wrap(text.clone(), FontId::proportional(12.0), pal().accent).size() + vec2(10.0, 4.0);
        let number = Rect::from_center_size(middle, size);
        // Under the number, a small dimension-line button makes the temporary dimension a real one: a dimension between
        // the wall's ends, where the temporary line is. A curved wall's length along its arc is no aligned dimension's.
        if w.arc == 0.0 {
            let icon = Rect::from_center_size(middle + vec2(0.0, size.y / 2.0 + 10.0), vec2(22.0, 16.0));
            let r = ui.interact(icon, ui.id().with(("permanent dimension", id)), Sense::click());
            if r.hovered() {
                self.over_dimension_control = true;
            }
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, t("Make Dimension Permanent")));
            let ink = if r.hovered() { pal().hover } else { pal().accent_ink };
            p.rect_filled(icon, 3.0, pal().surface);
            p.rect_stroke(icon, 3.0, Stroke::new(1.0, ink), StrokeKind::Inside);
            let y = icon.center().y;
            let (left, right) = (icon.left() + 4.0, icon.right() - 4.0);
            p.line_segment([pos2(left, y), pos2(right, y)], Stroke::new(1.0, ink));
            for x in [left, right] {
                p.line_segment([pos2(x, y - 3.0), pos2(x, y + 3.0)], Stroke::new(1.0, ink));
            }
            if r.clicked() {
                let at = v.mm((icon.center().x - rect.min.x, icon.center().y - rect.min.y));
                // A perpendicular wall joined at an end is what the dimension is measured to there: changing it moves
                // that whole wall, not just its joined end (which would leave it out of square).
                let start = walls::joined_perpendicular(m, id, false);
                let end = walls::joined_perpendicular(m, id, true);
                let refs = match (start, end) {
                    (Some(a), Some(b)) if a != b => json!([{"id": a}, {"id": b}]),
                    (Some(a), None) => json!([{"id": a}, {"id": id, "point": "end"}]),
                    (None, Some(b)) => json!([{"id": id, "point": "start"}, {"id": b}]),
                    _ => json!([{"id": id, "point": "start"}, {"id": id, "point": "end"}]),
                };
                self.run("dimension", json!({"refs": refs, "at": point(at)}));
            }
        }
        if let Some(typed) = self.dimension_number(ui, number, (id, 0), &text) {
            match typed.map(|t| (m.units.parse(&t), t)) {
                Some((Some(len), _)) if len > 0.0 => {
                    self.run("wall_length", json!({"id": id, "value": len}));
                }
                Some((_, typed)) => self.status = Status { text: tf("`{}` is not a length", &[typed.trim()]), error: true },
                None => {}
            }
        }
        // To the nearest parallel wall or grid either side: a length typed there moves the wall square to itself.
        for (n, middle, text, c) in wall_dimensions(&p, m, v, id) {
            let size = p.layout_no_wrap(text.clone(), FontId::proportional(12.0), pal().accent).size() + vec2(10.0, 4.0);
            let Some(typed) = self.dimension_number(ui, Rect::from_center_size(middle, size), (id, n + 1), &text) else { continue };
            match typed.map(|t| (m.units.parse(&t), t)) {
                Some((Some(len), _)) if len > 0.0 => {
                    let by = c.toward * (c.distance - len);
                    if by.length() > 1e-6 {
                        self.run("move", json!({"ids": [id], "by": point(by)}));
                    }
                }
                Some((_, typed)) => self.status = Status { text: tf("`{}` is not a length", &[typed.trim()]), error: true },
                None => {}
            }
        }
    }

    /// The listening dimensions of a shape being drawn, with the cursor at `next`: a rectangle's width and height by
    /// their sides, a radius, an angle or a reach by the cursor, each as typed once something is; else the length
    /// from the last point, as a line's. The number Tab is on is boxed.
    pub(super) fn shape_dimensions(&self, sc: &Scene, chain: &[P2], next: P2) {
        let names = bimcraft_core::draw::numbers(self.shape(), chain.len());
        let field = self.drawing.field.min(names.len().saturating_sub(1));
        for (i, (at, text)) in self.shape_texts(sc.m, chain, next).into_iter().enumerate() {
            let q = sc.screen(at) + vec2(12.0, -12.0);
            if !names.is_empty() && self.drawing.armed && i == field {
                selection_box(sc.p, q, Align2::LEFT_BOTTOM, &text);
            } else {
                tag(sc.p, q, Align2::LEFT_BOTTOM, text);
            }
        }
    }

    /// The line or wall being drawn: its length and its angle from east — the angle a typed number places — the field
    /// that takes the digits boxed, and which numbers are typed.
    pub(crate) fn line_reading(&self, m: &Model, chain: &[P2], next: P2) -> Option<Reading> {
        let &last = chain.last()?;
        let (len, ang) = self.typed_texts();
        let focus = self.drawing.armed.then_some(self.drawing.field.min(1));
        // The field in hand shows its digits alone, as a text field does; a number that is locked and now out of hand keeps
        // its unit, so a dimmed 1500 cannot be read as the wrong kind of number.
        let len = if len.is_empty() {
            m.with_unit(last.dist(next))
        } else if focus == Some(0) {
            len.to_string()
        } else {
            m.units.parse(len).map_or_else(|| len.to_string(), |v| m.with_unit(v))
        };
        // Degrees from east, the convention the field and its reference arc use, so the number in the pill is the number
        // to type. It showed the corner the chain turns at, which a typed angle could not reproduce.
        let ang = if ang.is_empty() {
            degrees(snap::ruler(last, next).angle)
        } else if focus == Some(1) {
            ang.to_string()
        } else {
            format!("{}°", ang)
        };
        Some(Reading {
            len,
            ang,
            focus,
            caret: self.drawing.armed
                && !self.drawing.selected
                && (!self.typed_length.trim().is_empty() || !self.drawing.other.trim().is_empty()),
            len_locked: !self.typed_texts().0.is_empty(),
            ang_locked: !self.typed_texts().1.is_empty(),
        })
    }

    /// What [`BimApp::shape_dimensions`] says, and where (a model point each).
    pub(crate) fn shape_texts(&self, m: &Model, chain: &[P2], next: P2) -> Vec<(P2, String)> {
        let shape = self.shape();
        let names = bimcraft_core::draw::numbers(shape, chain.len());
        // The radius by the cursor, or as typed.
        if shape == draw::Shape::Fillet {
            return match self.fillet_radius_at(next).filter(|_| self.filleting()) {
                _ if !self.typed_length.is_empty() && self.filleting() => vec![(next, format!("R {} (Enter)", self.typed_length.trim()))],
                Some(r) => vec![(next, format!("R {}", m.with_unit(r)))],
                None => Vec::new(),
            };
        }
        if names.is_empty() {
            // The length and the angle, both shown while a segment is drawn: the field that takes the digits is the one
            // in brackets, and `line_reading` is what the pill draws, so the two cannot say different things.
            let Some(reading) = self.line_reading(m, chain, next) else { return Vec::new() };
            return vec![(next, reading.text())];
        }
        let now = bimcraft_core::draw::reading(shape, chain, next);
        let field = self.drawing.field.min(names.len() - 1);
        let places: Vec<P2> = match (shape, chain) {
            (draw::Shape::Rectangle, &[a]) => vec![(a + P2(next.0, a.1)) * 0.5, (P2(next.0, a.1) + next) * 0.5],
            _ => vec![next],
        };
        let mut out = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let typed = if i == field { &self.typed_length } else { &self.drawing.other };
            let shown = match now.get(i) {
                _ if !typed.is_empty() => typed.trim().to_string(),
                Some(v) if *name == "Angle" => degrees(*v),
                Some(v) if *name == "Radius" => format!("R {}", m.with_unit(*v)),
                Some(v) => m.with_unit(*v),
                None => continue,
            };
            out.push((places.get(i).copied().unwrap_or(next), shown));
        }
        out
    }

    /// A selected door's or window's two temporary dimensions: how far its middle stands from the faces of the walls
    /// meeting its wall either side of it, or its wall's ends. Typing one moves it along the wall; the other follows.
    pub(super) fn opening_dimension(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect, id: Id, o: &bimcraft_core::model::Opening) {
        let Some((start, end)) = m.opening_span(o) else { return };
        let p = ui.painter_at(rect);
        for (n, (middle, text, _)) in opening_dimensions(&p, m, v, o).into_iter().enumerate() {
            let size = p.layout_no_wrap(text.clone(), FontId::proportional(12.0), pal().accent).size() + vec2(10.0, 4.0);
            let Some(typed) = self.dimension_number(ui, Rect::from_center_size(middle, size), (id, n), &text) else { continue };
            match typed.map(|t| (m.units.parse(&t), t)) {
                Some((Some(len), _)) if (0.0..=end - start).contains(&len) => {
                    let offset = if n == 0 { start + len } else { end - len };
                    if (offset - o.offset).abs() > 1e-6 {
                        self.run("modify", json!({"id": id, "offset": offset}));
                    }
                }
                Some((Some(_), _)) => self.status = Status { text: t("the opening has to stay on its wall").into(), error: true },
                Some((None, typed)) => self.status = Status { text: tf("`{}` is not a length", &[typed.trim()]), error: true },
                None => {}
            }
        }
    }

    /// A selected column's or component's temporary dimensions: how far it stands from the nearest wall or grid on each
    /// side along x and y. Typing one moves it, the others follow.
    pub(super) fn standing_dimension(&mut self, ui: &mut Ui, m: &Model, v: &View, rect: Rect, id: Id, e: &Element) {
        let p = ui.painter_at(rect);
        for (n, middle, text, c) in standing_dimensions(&p, m, v, e) {
            let size = p.layout_no_wrap(text.clone(), FontId::proportional(12.0), pal().accent).size() + vec2(10.0, 4.0);
            let Some(typed) = self.dimension_number(ui, Rect::from_center_size(middle, size), (id, n), &text) else { continue };
            match typed.map(|t| (m.units.parse(&t), t)) {
                Some((Some(len), _)) if len >= 0.0 => {
                    let by = c.toward * (c.distance - len);
                    if by.length() > 1e-6 {
                        self.run("move", json!({"ids": [id], "by": point(by)}));
                    }
                }
                Some((_, typed)) => self.status = Status { text: tf("`{}` is not a length", &[typed.trim()]), error: true },
                None => {}
            }
        }
    }

    /// What the tool would do at pixel `q`: a chain's next segment, the room a click would bound,
    /// where a move, turn or mirror puts the selection, the line Align or Offset would use.
    pub(super) fn preview(&self, sc: &Scene, q: (f32, f32), hovered: Option<Id>, shift: bool) {
        let (p, m, v, level, key) = (sc.p, sc.m, sc.v, sc.level, sc.key);
        let origin = p.clip_rect().min;
        let cursor = pos(origin, q);
        let refined = self.refined_guides();
        let stroke = Stroke::new(2.0, canvas_pal().accent);
        let thin = Stroke::new(1.0, canvas_pal().accent);
        let label = |at: Pos2, text: String| tag(p, at + vec2(12.0, -12.0), Align2::LEFT_BOTTOM, text);
        let dashed = |a: Pos2, b: Pos2| p.extend(Shape::dashed_line(&[a, b], thin, 8.0, 4.0));
        // An element a click would add, drawn as the plan would draw it.
        // What a dimension or a tag made here says it is in: the plan view, when the plan on screen is one.
        let in_view = || m.plan_view(key).map(|_| m.guid(key));
        let sketched = |e: &Element| ghost(p, Place::at(origin), &render::sketch(m, *v, m.next_id, e), &[m.next_id], &|pt| pt);
        let ghost_of = |ids: &[Id], f: &dyn Fn(Pos2) -> Pos2| ghost(p, sc.place, sc.d, ids, f);
        let ghost = |f: &dyn Fn(Pos2) -> Pos2| ghost_of(&self.selection, f);
        let chain = match &self.tool {
            Tool::PickNewHost => {
                match self.rehost_params(hovered, v.mm(q), SNAP / v.scale).and_then(|params| self.rehost_preview(&params)) {
                    Ok(scratch) => {
                        if let Some(&id) = self.selection.first()
                            && let Some(e) = scratch.elements.get(id)
                        {
                            sketched(e);
                            if let Element::Door(o) | Element::Window(o) = e {
                                for (at, text, _) in opening_dimensions(p, &scratch, v, o) {
                                    tag(p, at, Align2::CENTER_CENTER, text);
                                }
                            }
                        }
                    }
                    Err(error) => label(cursor, error),
                }
                return;
            }
            Tool::Wall(chain) | Tool::Railing(chain) | Tool::Mass(chain) | Tool::DetailLine(chain) | Tool::SketchLine(chain) => {
                chain.as_slice()
            }
            Tool::SketchPick => &[],
            // What a click would paste, its middle at the cursor.
            Tool::Paste => {
                if let (Some(ps), Some(frame)) = (&self.pasting, bimcraft_core::clipboard::Frame::of(m, key)) {
                    paste_ghost(p, origin, v, ps, &frame, self.found(sc, q, &[], false));
                }
                return;
            }
            // The group a click would place.
            Tool::DetailGroup => {
                for e in self.group_at(m, key, self.found(sc, q, &[], false)) {
                    sketched(&e);
                }
                return;
            }
            Tool::ModelGroup => {
                for e in self.model_group_at(m, level, self.found(sc, q, &[], false)) {
                    sketched(&e);
                }
                return;
            }
            &Tool::RepeatingDetail(Some(a)) => {
                if let Some(e) = self.repeat_to(m, key, a, self.found(sc, q, &[a], shift)) {
                    sketched(&e);
                }
                return;
            }
            Tool::RepeatingDetail(None) => &[],
            Tool::ExtrusionRoof(pts) if pts.len() < 2 => pts.as_slice(),
            // The roof a click would make, swept across to the cursor.
            Tool::ExtrusionRoof(pts) => {
                let mut with = pts.clone();
                with.push(self.found(sc, q, pts, false));
                if let Ok(r) = self.extrusion_roof(m, level, &with) {
                    sketched(&Element::Roof(r));
                }
                return;
            }
            // The edge a click would stand up, or slope.
            Tool::GableEdge => {
                if let Some((id, i)) = m.roof_edge(level, v.mm(q), f64::from(PICK) / v.scale)
                    && let Some(Element::Roof(r)) = m.elements.get(id)
                    && let Some((a, b)) = r.edges().nth(i)
                {
                    p.line_segment([sc.screen(a), sc.screen(b)], Stroke::new(4.0, pal().accent));
                }
                return;
            }
            Tool::Stair(pts) | Tool::Ramp(pts) if pts.is_empty() => &[],
            // The stair or the ramp a click would make, and how far up its first run goes.
            Tool::Stair(pts) | Tool::Ramp(pts) => {
                let ramp = matches!(self.tool, Tool::Ramp(_));
                let mut with = pts.clone();
                with.push(self.found(sc, q, pts, shift));
                if let Ok((e, _)) = self.flight(m, level, &with, ramp) {
                    sketched(&e);
                    let first = match &e {
                        // Along a line: the risers drawn, of those it needs to reach its top level.
                        // Along a line: the risers drawn, of those it needs to reach its top (its top level, or the
                        // height asked), and how high the last of them climbs.
                        Element::Stair(st) if !st.path.is_empty() => {
                            let height = top_params(m, level, self.stair_top, &self.stair_height)
                                .ok()
                                .and_then(|p| p["height"].as_f64())
                                .unwrap_or(st.height);
                            let whole = Stair { top_offset: 0.0, height, ..st.clone() };
                            let (full, each, _) = m.flight(&whole);
                            let drawn = bimcraft_core::stairs::drawn_risers(m, &whole).clamp(1, full.max(1));
                            Some(tf("Step {} of {} - {}", &[&drawn.to_string(), &full.to_string(), &m.with_unit(f64::from(drawn) * each)]))
                        }
                        Element::Stair(st) => {
                            st.landings.first().map(|l| tf("{} of {} risers", &[&l.at.to_string(), &m.flight(st).0.to_string()]))
                        }
                        Element::Ramp(r) => {
                            let target = top_params(m, level, self.ramp_top, &self.ramp_height)
                                .ok()
                                .map(|p| {
                                    let tl = p["top_level"].as_u64().map(|t| m.guid(t));
                                    let (b, t) = m.span(m.guid(level), 0.0, tl, p["height"].as_f64().unwrap_or(0.0));
                                    t - b
                                })
                                .unwrap_or(0.0);
                            let up = bimcraft_core::ramps::path_rise(r);
                            Some(tf("{} of {} up, at {}", &[&m.with_unit(up), &m.with_unit(target), &self.ramp_slope]))
                        }
                        _ => None,
                    };
                    let along = matches!(&e, Element::Stair(st) if !st.path.is_empty()) || matches!(&e, Element::Ramp(_));
                    if let Some(text) = first.filter(|_| with.len() == 2 || along) {
                        label(cursor, text);
                    }
                    // What the project's building code would say of the stair as it would be made: under the cursor.
                    if let Element::Stair(st) = &e {
                        let outside = bimcraft_core::codes::stair_findings(m, st);
                        let named: Vec<&str> = outside.iter().take(3).map(|f| crate::codes::rule_label(f.rule)).collect();
                        let (said, color) = match outside.len() {
                            0 => (t("Inside the rules").to_string(), pal().muted),
                            1 => (format!("{}: {}", t("Outside 1 rule"), named.join(", ")), crate::codes::OUTSIDE),
                            n => (format!("{}: {}", tf("Outside {} rules", &[&n.to_string()]), named.join(", ")), crate::codes::OUTSIDE),
                        };
                        p.text(cursor + vec2(18.0, 22.0), Align2::LEFT_TOP, said, FontId::proportional(11.5), color);
                        // The nearest stair that fits, offered: Tab takes its riser, tread and width.
                        if !outside.is_empty() && st.sketch.is_empty() {
                            let locks = bimcraft_core::codes::Locks { landings: true, ..Default::default() };
                            if let Some(best) =
                                bimcraft_core::codes::solve(m, st, locks).into_iter().next().filter(|b| b.findings.is_empty())
                            {
                                let tip = tf(
                                    "Tab: {} risers of {}, treads {}",
                                    &[&best.risers.to_string(), &m.with_unit(best.riser), &m.with_unit(best.tread)],
                                );
                                p.text(cursor + vec2(18.0, 38.0), Align2::LEFT_TOP, tip, FontId::proportional(11.5), pal().accent);
                                self.stair_offer.set(Some((best.riser, best.tread, best.width)));
                            }
                        } else {
                            self.stair_offer.set(None);
                        }
                    }
                }
                return;
            }
            Tool::Grid(_)
            | Tool::ReferencePlane(_)
            | Tool::RoomSeparator(_)
            | Tool::Run(_, None)
            | Tool::Move(_)
            | Tool::Copy(_)
            | Tool::Section(None)
            | Tool::DetailView(None)
            | Tool::Shaft(None)
            | Tool::PatternCorner(None)
            | Tool::SlopeArrow(None)
            | Tool::Measure(_) => start_of(&self.tool),
            // A member with no start shows none; with one, the member itself, below.
            Tool::Member(pl) if pl.start.is_none() => start_of(&self.tool),
            // The point a click would add, and its elevation.
            // The point a click would add, and how high above the level it would be.
            Tool::AddPoint => {
                let to = self.shape_found(sc, q, &[], shift);
                p.circle_stroke(sc.screen(to), 4.0, stroke);
                if let Some(z) = self.landing_height(to) {
                    label(cursor, m.length(z));
                }
                return;
            }
            // The split line a click would make, and how high its end would be.
            &Tool::AddSplitLine(Some(start)) => {
                let to = self.shape_found(sc, q, &[start], shift);
                p.line_segment([sc.screen(start), sc.screen(to)], stroke);
                if let Some(z) = self.landing_height(to) {
                    label(cursor, m.length(z));
                }
                return;
            }
            // Where a split line would start, and how high.
            Tool::AddSplitLine(None) => {
                let to = self.shape_found(sc, q, &[], shift);
                p.circle_stroke(sc.screen(to), 4.0, stroke);
                if let Some(z) = self.landing_height(to) {
                    label(cursor, m.length(z));
                }
                return;
            }
            // The section a click would end, and the elevation a click would place.
            &Tool::Section(Some(start)) => {
                let end = self.found(sc, q, &[start], shift);
                sketched(&Element::Section(Section {
                    name: m.free_view_name("Section", true),
                    type_name: None,
                    number: None,
                    start,
                    end,
                    near: None,
                    depth: None,
                    crop: None,
                    reference: None,
                    mark: None,
                    graphics: Default::default(),
                    underlay: None,
                }));
                return;
            }
            Tool::Elevation => {
                let at = round(v.mm(q));
                if let Some(line) = hovered.and_then(|id| bimcraft_core::elevation::reference(m, id, at))
                    && let Some((start, end)) = bimcraft_core::elevation::new_line(line, bimcraft_core::elevation::place(line, at))
                {
                    let name = m.free_view_name(m.language.word("Elevation"), true);
                    let reference = Some([line.0, line.1]);
                    // The edge it would look at, and the mark where it would stand.
                    p.line_segment([sc.screen(line.0), sc.screen(line.1)], stroke);
                    sketched(&Element::Elevation(Section {
                        name,
                        type_name: None,
                        number: None,
                        start,
                        end,
                        near: None,
                        depth: None,
                        crop: None,
                        reference,
                        mark: None,
                        graphics: Default::default(),
                        underlay: None,
                    }));
                }
                return;
            }
            Tool::Room => {
                if let Some(g) = geom::region_at(&m.room_lines(level, m.room_area), v.mm(q), TOL) {
                    p.add(Shape::closed_line(g.outer.iter().map(|pt| sc.screen(*pt)).collect(), stroke));
                    let (area, unit) = m.area(g.area());
                    label(cursor, format!("{area:.2} {unit}"));
                }
                return;
            }
            &Tool::Scale(step) => {
                use crate::scale::Step;
                let cross = |c: Pos2| {
                    p.circle_stroke(c, 5.0, stroke);
                    p.line_segment([c - vec2(8.0, 0.0), c + vec2(8.0, 0.0)], thin);
                    p.line_segment([c - vec2(0.0, 8.0), c + vec2(0.0, 8.0)], thin);
                };
                // What it scales, as it would stand, about the point on screen `c`.
                let taken = self.scaled_selection();
                let grown = |c: Pos2, k: f64| ghost_of(&taken, &|pt: Pos2| c + (pt - c) * k as f32);
                match step {
                    Step::Choose => {}
                    Step::Base(k) => {
                        let c = sc.screen(self.found(sc, q, &[], false));
                        cross(c);
                        grown(c, k);
                        label(cursor, format!("{}%", (k * 1e4).round() / 100.0));
                    }
                    Step::First => cross(sc.screen(self.found(sc, q, &[], false))),
                    Step::Second(a) => {
                        let b = self.found(sc, q, &[a], shift);
                        cross(sc.screen(a));
                        p.line_segment([sc.screen(a), sc.screen(b)], stroke);
                        label(cursor, m.length(a.dist(b)));
                    }
                    Step::Length(a, b) => {
                        cross(sc.screen(a));
                        p.line_segment([sc.screen(a), sc.screen(b)], stroke);
                        if let Some((about, k)) = self.scale_typed() {
                            grown(sc.screen(about), k);
                        }
                    }
                }
                return;
            }
            &Tool::Rotate { centre, start, place } => {
                // Placing the centre, the cross sits where a click would put it, with its snap's marker.
                let at = if place { self.found(sc, q, &[], false) } else { centre };
                let c = sc.screen(at);
                p.circle_stroke(c, 5.0, stroke);
                p.line_segment([c - vec2(8.0, 0.0), c + vec2(8.0, 0.0)], thin);
                p.line_segment([c - vec2(0.0, 8.0), c + vec2(0.0, 8.0)], thin);
                if place {
                    return;
                }
                // The ray a click would take, snapped, with its marker; or the angle typed.
                let to = self.found(sc, q, &[centre], false);
                let typed = self.typed_angle();
                match (start, typed) {
                    (_, Some(angle)) => {
                        ghost(&turned(c, angle));
                        label(cursor, format!("{}° (Enter)", self.typed_length.trim()));
                    }
                    (Some(from), None) => {
                        let angle = angle_between(centre, from, to, 0.0);
                        p.line_segment([c, sc.screen(from)], thin);
                        p.line_segment([c, sc.screen(to)], stroke);
                        ghost(&turned(c, angle));
                        label(cursor, format!("{}°", (angle * 100.0).round() / 100.0));
                    }
                    (None, None) => {}
                }
                return;
            }
            &Tool::ExportRegion(first) => {
                crate::export::region_band(p, first.map(|a| sc.screen(a)), cursor);
                return;
            }
            Tool::SpecifyPoint => {
                let at = self.found(sc, q, &[], false);
                if let Some(d) = &self.coordinates_dialog {
                    label(sc.screen(at), d.pick_label());
                }
                return;
            }
            &Tool::RotateNorth { centre, start, place } => {
                let at = if place { self.found(sc, q, &[], false) } else { centre };
                let c = sc.screen(at);
                p.circle_stroke(c, 5.0, stroke);
                p.line_segment([c - vec2(8.0, 0.0), c + vec2(8.0, 0.0)], thin);
                p.line_segment([c - vec2(0.0, 8.0), c + vec2(0.0, 8.0)], thin);
                // Project north (up the plan) and true north (the active location's angle), as long arrows from the centre.
                let true_north = m.site().rotation;
                let north = |deg: f64, ink: Color32, label: &str, p: &Painter| {
                    let (sn, cs) = (deg.to_radians() as f32).sin_cos();
                    let dir = vec2(sn, -cs);
                    let tip = c + dir * 96.0;
                    p.line_segment([c, tip], Stroke::new(1.5, ink));
                    let side = vec2(-dir.y, dir.x);
                    p.add(Shape::convex_polygon(
                        vec![tip + dir * 3.0, tip - dir * 8.0 + side * 4.0, tip - dir * 8.0 - side * 4.0],
                        ink,
                        Stroke::NONE,
                    ));
                    tag(p, tip + dir * 14.0, Align2::CENTER_CENTER, label);
                };
                // The point a click would take, snapped, with its marker, whatever the click is for.
                let to = (!place).then(|| self.found(sc, q, &[centre], false));
                let turning = match (place, self.typed_angle()) {
                    (true, _) => None,
                    (false, Some(a)) => Some(a),
                    (false, None) => start.zip(to).map(|(from, to)| angle_between(centre, from, to, 0.0)),
                };
                match turning {
                    Some(angle) => {
                        // As it will be: the model turned, true north turned back; project north stays up.
                        north(0.0, pal().muted, t("Project North"), p);
                        north(true_north - angle, pal().accent, t("True North"), p);
                        if let Some(from) = start {
                            p.line_segment([c, sc.screen(from)], thin);
                            p.line_segment([c, cursor], stroke);
                        }
                        let everything: Vec<Id> = sc.d.owners.iter().flatten().copied().collect::<HashSet<_>>().into_iter().collect();
                        ghost_of(&everything, &turned(c, angle));
                        let typed = if self.typed_length.is_empty() { String::new() } else { " (Enter)".into() };
                        label(cursor, format!("{}°{typed}", (angle * 100.0).round() / 100.0));
                    }
                    None => {
                        north(0.0, pal().muted, t("Project North"), p);
                        north(true_north, pal().accent, t("True North"), p);
                    }
                }
                return;
            }
            &Tool::Mirror { draw, start } => {
                let axis = match (draw, start) {
                    (false, _) => hovered.and_then(|id| nearest_line(m, id, v.mm(q))).map(|(a, b)| (sc.screen(a), sc.screen(b))),
                    (true, Some(a)) => Some((sc.screen(a), sc.screen(self.found(sc, q, &[a], shift)))),
                    (true, None) => None,
                };
                if let Some((a, b)) = axis.filter(|(a, b)| a.distance(*b) > 1.0) {
                    dashed(a, b);
                    ghost(&mirrored(a, b));
                }
                return;
            }
            Tool::Align(reference) => {
                if let Some((a, b)) = reference {
                    // The reference, drawn on past its ends.
                    let (a, b) = (sc.screen(*a), sc.screen(*b));
                    let u = (b - a).normalized() * 2000.0;
                    dashed(a - u, b + u);
                }
                if let Some((_, line, _)) =
                    alignment_pick(m, key, self.sketch.as_ref(), *reference, hovered, v.mm(q), 2.0 * f64::from(PICK) / v.scale)
                {
                    p.line_segment([sc.screen(line.0), sc.screen(line.1)], Stroke::new(4.0, canvas_pal().hover));
                }
                return;
            }
            Tool::Split => {
                if hovered.is_some() {
                    let at = sc.screen(self.found(sc, q, &[], false));
                    p.line_segment([at - vec2(0.0, 9.0), at + vec2(0.0, 9.0)], stroke);
                    p.line_segment([at - vec2(9.0, 0.0), at + vec2(9.0, 0.0)], stroke);
                }
                return;
            }
            // The copy a click would make, on the cursor's side: of a wall, a detail line or a sketch line.
            Tool::Offset => {
                let d = m.units.parse(&self.offset).filter(|d| *d > 0.0);
                let at = v.mm(q);
                let line = match &self.sketch {
                    Some(sk) => sk.line_at(at, f64::from(PICK) / v.scale).and_then(|i| sk.lines.get(i)).map(|l| l.curve.clone()),
                    None => hovered
                        .filter(|id| matches!(m.elements.get(*id), Some(Element::DetailLine(_))))
                        .and_then(|id| draw::element_curve(m, id)),
                };
                if let (Some(c), Some(d)) = (line, d) {
                    if let Some(copy) = bimcraft_core::draw::pick(&c, at, d) {
                        let pts: Vec<Pos2> = copy.points().into_iter().map(|pt| sc.screen(pt)).collect();
                        p.extend(Shape::dashed_line(&pts, stroke, 8.0, 4.0));
                    }
                } else if let (Some(w), Some(d)) = (hovered.and_then(|id| m.wall(id)).filter(|w| w.arc == 0.0), d) {
                    let n = (w.end - w.start).unit().perp();
                    let by = n * if (at - w.start).dot(n) >= 0.0 { d } else { -d };
                    p.extend(Shape::dashed_line(&[sc.screen(w.start + by), sc.screen(w.end + by)], stroke, 8.0, 4.0));
                }
                return;
            }
            // The references and endpoints picked, the one under the cursor, else the dimension a click places.
            Tool::Dimension(mode, refs) => {
                let candidate = self
                    .dimension_reference_hover
                    .filter(|(id, _)| Some(*id) == hovered)
                    .map(|(_, r)| r)
                    .or_else(|| hovered.and_then(|id| dimension_pick(m, refs, id, v.mm(q), 2.0 * f64::from(PICK) / v.scale)));
                for r in refs.iter().chain(&candidate) {
                    match (r.point, m.reference_geometry(r)) {
                        (Some(_), Ok((a, _))) => {
                            let c = sc.screen(a);
                            p.rect_stroke(Rect::from_center_size(c, vec2(9.0, 9.0)), 0.0, stroke, StrokeKind::Middle);
                        }
                        (None, Ok((a, b))) => dashed(sc.screen(a), sc.screen(b)),
                        _ => {}
                    }
                }
                if candidate.is_none() && refs.len() >= 2 {
                    let at = round(v.mm(q));
                    let (kind, orient) = mode.kind(m, refs, at);
                    let type_name = self.dimension_type_for(kind).unwrap_or_default();
                    sketched(&Element::Dimension(Dimension {
                        level: m.guid(level),
                        view: in_view(),
                        kind,
                        orient,
                        refs: refs.clone(),
                        at,
                        type_name,
                        ..Dimension::default()
                    }));
                }
                return;
            }
            Tool::Tag => {
                if let Some(id) = hovered {
                    let label = Some(self.tag_label.trim().to_string()).filter(|l| !l.is_empty());
                    sketched(&Element::Tag(Tag {
                        host: m.guid(id),
                        view: in_view(),
                        ceiling: matches!(self.sheet, Sheet::Ceiling(_)),
                        offset: m.tag_offset(id),
                        leader: self.tag_leader,
                        label,
                    }));
                }
                return;
            }
            // The lines picked, the one under the cursor, else the arc a click places.
            Tool::Angular(refs) => {
                let candidate =
                    hovered.and_then(|id| reference_for(m, DimKind::Angular, refs.first(), id, v.mm(q), 2.0 * f64::from(PICK) / v.scale));
                for r in refs.iter().chain(candidate.as_ref().filter(|_| refs.len() < 2)) {
                    if let Ok((a, b)) = m.reference_line(r) {
                        dashed(sc.screen(a), sc.screen(b));
                    }
                }
                if refs.len() == 2 {
                    sketched(&Element::Dimension(Dimension {
                        level: m.guid(level),
                        view: in_view(),
                        kind: DimKind::Angular,
                        orient: None,
                        refs: refs.clone(),
                        at: round(v.mm(q)),
                        type_name: bimcraft_core::dims::default_type(&m.dimension_types, DimKind::Angular).cloned().unwrap_or_default(),
                        ..Dimension::default()
                    }));
                }
                return;
            }
            Tool::Round(kind, picked) if picked.len() == 1 || picked.len() == 3 => {
                sketched(&Element::Dimension(Dimension {
                    level: m.guid(level),
                    view: in_view(),
                    kind: *kind,
                    refs: picked.clone(),
                    at: round(v.mm(q)),
                    type_name: self.dimension_type_for(*kind).unwrap_or_default(),
                    ..Dimension::default()
                }));
                return;
            }
            Tool::Text if !self.note_text.trim().is_empty() => {
                let text = self.note_text.replace("\\n", "\n");
                let mut n = crate::notes::NoteEdit::new(m, key, round(v.mm(q)), self.note_type()).note;
                n.text = text;
                n.leader = self.note_arrow.filter(|(view, _)| *view == key).map(|(_, arrow)| arrow);
                n.leader_kind = self.note_leader_kind;
                sketched(&Element::Text(n));
                return;
            }
            Tool::Spot => {
                let at = round(v.mm(q));
                sketched(&Element::Spot(Spot {
                    host: m.spot_host(level, at).map(|h| m.guid(h)),
                    slope: false,
                    ..Spot::new(m.guid(key), at)
                }));
                return;
            }
            Tool::SpotSlope => {
                let at = round(v.mm(q));
                sketched(&Element::Spot(Spot {
                    host: m.spot_host(level, at).map(|h| m.guid(h)),
                    slope: true,
                    ..Spot::new(m.guid(key), at)
                }));
                return;
            }
            Tool::NorthArrow => {
                sketched(&Element::NorthArrow(bimcraft_core::model::NorthArrow { view: m.guid(key), at: round(v.mm(q)) }));
                return;
            }
            // The spot coordinate as it would be: on the cursor, then from its point to the cursor.
            Tool::SpotCoordinate(first) => {
                let from: Vec<P2> = first.iter().copied().collect();
                // The same landing the click takes, with the marker: the guide's exact point, not the snap's rounded one.
                let p = self.found(sc, q, &from, false);
                let (at, end) = match *first {
                    None => (p, None),
                    Some(a) => (a, Some(p)),
                };
                sketched(&Element::Spot(Spot {
                    host: m.spot_host(level, at).map(|h| m.guid(h)),
                    coordinate: true,
                    type_name: self.spot_type(),
                    end,
                    ..Spot::new(m.guid(key), at)
                }));
                return;
            }
            // The door or window a click would put in the wall, as the command makes it, and how far it stands from
            // the wall's ends.
            Tool::Door | Tool::Window => {
                let door = matches!(self.tool, Tool::Door);
                let params = self.opening_params(m, v, level, q, door);
                if let Ok(e) = opening_of(m, &params, door) {
                    sketched(&e);
                    if let Element::Door(o) | Element::Window(o) = &e {
                        for (at, text, _) in opening_dimensions(p, m, v, o) {
                            tag(p, at, Align2::CENTER_CENTER, text);
                        }
                    }
                }
                return;
            }
            Tool::Component | Tool::Fixture(_) => {
                // An adaptive instance shows only the points clicked for it (`adaptive_overlay`), until its last places it.
                if self.adaptive_count().is_none()
                    && let Some((family, type_name)) = self.placing()
                {
                    let at = self.found(sc, q, &[], false);
                    let angle = self.component_angle;
                    let c = Component {
                        tilt: None,
                        adaptive: None,
                        family,
                        type_name,
                        level: m.guid(level),
                        at,
                        angle,
                        offset: 0.0,
                        mirrored: false,
                        params: Default::default(),
                        host: None,
                        panel: None,
                    };
                    let e = Element::Component(c);
                    sketched(&e);
                    for (_, at, text, _) in standing_dimensions(p, m, v, &e) {
                        tag(p, at, Align2::CENTER_CENTER, text);
                    }
                }
                return;
            }
            // The beam or wall footing a click would make, and how long it is.
            &Tool::Run(category, Some(start)) => {
                let end = self.found(sc, q, &[start], shift);
                for e in self.run_sketch(m, category, level, start, end) {
                    sketched(&e);
                }
                label(cursor, m.length(start.dist(end)));
                return;
            }
            // The framing member a second click would make, from its start to the cursor.
            Tool::Member(pl) => {
                if let Some(start) = pl.start {
                    let end = self.found(sc, q, &[start], shift);
                    dashed(sc.screen(start), sc.screen(end));
                    label(cursor, m.length(start.dist(end)));
                }
                return;
            }
            // The structural column or footing a click would put down, and how far it stands from the walls.
            &Tool::Stand(category) => {
                let at = self.found(sc, q, &[], false);
                if let Some(e) = self.stand_sketch(m, category, level, at) {
                    sketched(&e);
                    for (_, at, text, _) in standing_dimensions(p, m, v, &e) {
                        tag(p, at, Align2::CENTER_CENTER, text);
                    }
                }
                return;
            }
            Tool::Column => {
                let at = self.found(sc, q, &[], false);
                let type_name =
                    self.types.get("column").cloned().or_else(|| m.default_type("column").map(String::from)).unwrap_or_default();
                let e = Element::Column(Column {
                    imported: None,
                    room_bounding: true,
                    params: Default::default(),
                    type_name,
                    level: m.guid(level),
                    at,
                    angle: 0.0,
                    top_level: None,
                    height: 0.0,
                    base_offset: 0.0,
                    top_offset: 0.0,
                    attach_top: None,
                    attach_base: None,
                });
                sketched(&e);
                for (_, at, text, _) in standing_dimensions(p, m, v, &e) {
                    tag(p, at, Align2::CENTER_CENTER, text);
                }
                return;
            }
            // The floor a click would make, under the walls, along the faces Pick Walls' options choose.
            Tool::Floor => {
                let face =
                    if self.pick_core { bimcraft_core::walls::Face::InteriorCore } else { bimcraft_core::walls::Face::InteriorFinish };
                let offset = match self.pick_offset.trim() {
                    "" => Some(0.0),
                    text => m.units.parse(text),
                };
                if let Some(offset) = offset
                    && let Ok((ring, courtyards)) = floor_outline_faces(m, level, face, offset)
                {
                    for r in std::iter::once(&ring).chain(&courtyards) {
                        p.add(Shape::closed_line(r.iter().map(|pt| sc.screen(*pt)).collect(), stroke));
                    }
                }
                return;
            }
            // The tile a click would close: the rectangle to the cursor.
            &Tool::PatternCorner(Some(a)) => {
                let b = self.found(sc, q, &[a], false);
                let c = [a, P2(b.0, a.1), b, P2(a.0, b.1)].map(|pt| sc.screen(pt));
                p.add(Shape::closed_line(c.to_vec(), stroke));
                return;
            }
            // The fragment a callout would take: the rectangle to the cursor.
            &Tool::DetailView(Some(a)) => {
                let b = self.found(sc, q, &[a], false);
                let c = [a, P2(b.0, a.1), b, P2(a.0, b.1)].map(|pt| sc.screen(pt));
                p.add(Shape::closed_line(c.to_vec(), stroke));
                return;
            }
            // The slope arrow a click would make, and its slope.
            &Tool::SlopeArrow(Some(tail)) => {
                let (a, b) = (sc.screen(tail), sc.screen(self.found(sc, q, &[tail], shift)));
                p.line_segment([a, b], stroke);
                if a.distance(b) > 1.0 {
                    let (u, n) = ((b - a).normalized() * 10.0, (b - a).normalized().rot90() * 4.0);
                    p.add(Shape::convex_polygon(vec![b, b - u + n, b - u - n], pal().accent, Stroke::NONE));
                }
                label(cursor, format!("{}°", self.floor_slope.trim()));
                return;
            }
            _ => return,
        };
        let square = shift || (self.constrain && matches!(self.tool, Tool::Move(_) | Tool::Copy(_)));
        // A shape other than a line: guided from its last point only, and its third point from none.
        let shape = self.shape();
        let shaped = self.target().is_some() && !matches!(shape, draw::Shape::Line | draw::Shape::Polyline);
        let guide = match (shaped, chain) {
            (false, _) => chain,
            (true, [.., last]) if chain.len() < 2 || shape.open_ended() => std::slice::from_ref(last),
            (true, _) => &[],
        };
        // The pointer's snapped point first, so the direction is the snap's; then the reading's numbers lock it: a typed
        // length keeps the angle the pointer sweeps, a typed angle keeps the ray the pointer slides along.
        let pointer = self.found(sc, q, guide, square);
        let next = self.typed_end(chain, pointer);
        if shaped {
            for c in self.shape_preview(next) {
                p.add(Shape::line(c.points().into_iter().map(|pt| sc.screen(pt)).collect(), stroke));
            }
            if let (Some(&last), true) =
                (chain.last(), matches!(shape, draw::Shape::Circle | draw::Shape::Inscribed | draw::Shape::Circumscribed))
            {
                p.extend(ruler_shapes(sc, last, next, GuideLook::of(sc.p, refined)));
            }
            self.shape_dimensions(sc, chain, next);
            return;
        }
        if let Tool::Move(Some(base)) | Tool::Copy(Some(base)) = &self.tool {
            let delta = sc.screen(next) - sc.screen(*base);
            ghost(&|pt| pt + delta);
        }
        // A line's walls are built as it goes: only the next one is to come.
        // Walls, detail lines and sketch lines a click are made as they go: only the next one is still a preview, and
        // with the Options Bar's Offset it lies on the side the next click would put it.
        let one_by_one = matches!(self.tool, Tool::Wall(_) | Tool::DetailLine(_) | Tool::SketchLine(_))
            && shape == draw::Shape::Line
            && !self.one_line();
        let built = if one_by_one { chain.len().saturating_sub(1) } else { 0 };
        let mut world: Vec<P2> = chain.iter().skip(built).copied().collect();
        world.push(next);
        if one_by_one && world.len() == 2 {
            let [a, b] = draw::offset_line(world[0], world[1], self.draw_options().offset);
            world = vec![a, b];
        }
        let pts: Vec<Pos2> = world.iter().map(|pt| sc.screen(*pt)).collect();
        p.add(Shape::line(pts, stroke));
        // The mass a click would close: its outline as the plan draws it, and its area.
        if let (Tool::Mass(_), true) = (&self.tool, chain.len() >= 2) {
            let ring: Vec<P2> = chain.iter().copied().chain([next]).collect();
            sketched(&Element::Mass(Mass {
                name: String::new(),
                level: m.guid(level),
                boundary: ring.clone(),
                top: None,
                top_level: None,
                height: 1.0,
                base_offset: 0.0,
                params: Default::default(),
            }));
            let (area, unit) = m.area(geom::area(&ring).abs());
            let middle = ring.iter().fold(P2(0.0, 0.0), |a, q| a + *q * (1.0 / ring.len() as f64));
            label(sc.screen(middle), format!("{area:.2} {unit}"));
        }
        // The ruler along the new line, and an arc at the corner it turns from the line before.
        if let Some(&last) = chain.last() {
            p.extend(ruler_shapes(sc, last, next, GuideLook::of(sc.p, refined)));
            if let [.., prev, l] = chain
                && !(self.drawing.armed && self.drawing.field == 1)
            {
                let (c, to_prev, to_next) = (sc.screen(*l), sc.screen(*prev) - sc.screen(*l), sc.screen(next) - sc.screen(*l));
                p.extend(corner_arc(c, to_prev, to_next, GuideLook::of(sc.p, refined)));
            }
        }
        // With the angle in hand, the baseline it is read from (east) and the arc it turns through: degrees from east, as
        // the reading and the command say, so the two are never at odds. The arc is `corner_arc`'s 26 px, a screen size.
        if self.drawing.armed
            && self.drawing.field == 1
            && let Some(&base) = chain.last()
        {
            let c = sc.screen(base);
            let look = GuideLook::of(sc.p, refined);
            // East on the screen: a plan turned to true north turns the baseline with it, as the reading's number does.
            let (ex, ey) = sc.v.along(P2(1.0, 0.0));
            let e = vec2(ex as f32, ey as f32);
            let east = if e.length() > f32::EPSILON { e / e.length() } else { vec2(1.0, 0.0) };
            // A short, muted stub just past the arc's radius: the reference the angle is read from, not a guide.
            p.extend(Shape::dashed_line(&[c, c + east * 40.0], Stroke::new(look.hair, look.ink.arc), 4.0, 3.0));
            p.extend(corner_arc(c, east * 40.0, sc.screen(next) - c, look));
        }
        // One reading in every state: `line_reading` is its numbers and the field that takes the digits, so Idle, armed,
        // typing and locked are the same pill in the same place.
        if let Some(reading) = self.line_reading(m, chain, next) {
            if refined {
                // Beside the segment's middle, on the outside of the corner it turns at, and clear of the line by the pill's
                // own width so a wide pill never crosses back over a steep segment; the badge it must keep off is known.
                let last = chain.last().copied().unwrap_or(next);
                let (pl, pn) = (sc.screen(last), sc.screen(next));
                let prev = match chain {
                    [.., prev, _] => Some(sc.screen(*prev)),
                    _ => None,
                };
                reading_pill(sc.p, pl, pn, prev, &reading, guide_ink(), self.canvas.badge.get());
            } else {
                label(sc.screen(next), reading.text());
            }
        }
    }
}
