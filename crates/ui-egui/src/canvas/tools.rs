#[allow(unused_imports)]
use super::*;

impl BimApp {
    /// How far dragging the selection from `base` to the pointer at `at` moves it: the pointer snaps as the Move tool's
    /// second point does, against the rest of the plan but never what moves (`avoid`); a lone door or window then slides to
    /// the middle of its stretch of wall when it comes within `SNAP` px of it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn dragged(&self, m: &Model, level: Id, v: &View, base: P2, at: (f32, f32), avoid: &[Id], square: bool) -> P2 {
        let to = self.snap_point_without(m, level, v, at, &[base], square, avoid);
        let by = to - base;
        let &[id] = self.selection.as_slice() else { return by };
        // A dimension's line moves only square to itself, as far as the drag goes that way: along it, it stays put.
        if let Some(Element::Dimension(d)) = m.elements.get(id) {
            let (n, _) = m.crossings(d);
            let off = n.perp();
            return if off.length() > 1e-9 { off * by.dot(off) } else { P2(0.0, 0.0) };
        }
        let Some(Element::Door(o) | Element::Window(o)) = m.elements.get(id) else { return by };
        let Some(w) = m.wall(o.host).filter(|w| w.arc == 0.0) else { return by };
        let u = (w.end - w.start).unit();
        let moved = bimcraft_core::model::Opening { offset: o.offset + by.dot(u), ..o.clone() };
        m.centred(&moved, SNAP / v.scale).map_or(by, |middle| by + u * (middle - moved.offset))
    }

    pub(super) fn click(&mut self, m: &Model, (level, key): (Id, Id), v: &View, at: (f32, f32), hovered: Option<Id>, mods: Modifiers) {
        // Edit Dimension References: picks take references out or put them in, a click away fixes the line.
        if self.dimension_refs_edit.is_some() {
            self.dimension_refs_click(m, key, v, at, hovered);
            return;
        }
        if let Tool::CurtainSegment { .. } = self.tool {
            self.status = Status { text: t("a segment is picked in a section, an elevation or the 3D view").into(), error: true };
            return;
        }
        if let Tool::CurtainGrid { way, .. } = self.tool {
            if way == bimcraft_core::curtain::GridWay::Horizontal {
                self.status =
                    Status { text: t("a horizontal grid is placed in a section, an elevation or the 3D view").into(), error: true };
            } else {
                self.curtain_grid_click();
            }
            return;
        }
        // Walls' Outline's panel is open: its clicks pick walls before this (`canvas.rs`), so nothing reaches the tool.
        match &self.tool {
            Tool::Table | Tool::Legend | Tool::NoteBlock => {}
            &Tool::Vertex { delete } if self.sketch.is_some() => self.vertex_click(None, v.mm(at), f64::from(PICK) / v.scale, delete),
            Tool::Split | Tool::Trim(_) | Tool::TrimTo { .. } | Tool::Offset if self.sketch.is_some() => {
                let p = self.snap(m, level, v, at, &[], false).at;
                self.sketch_modify(p, v.mm(at), f64::from(PICK) / v.scale);
            }
            Tool::Modify | Tool::SketchLine(_) | Tool::SketchPick if self.sketch.is_some() => {
                let from = match &self.tool {
                    Tool::SketchLine(chain) if self.shape() == draw::Shape::Line => chain.clone(),
                    Tool::SketchLine(chain) if chain.len() < 2 => chain.clone(),
                    _ => Vec::new(),
                };
                let p = self.snap(m, level, v, at, &from, mods.shift).at;
                self.sketch_click(m, p, v.mm(at), f64::from(PICK) / v.scale, hovered, mods);
            }
            // A sketch tool with the sketch gone: nothing to draw into.
            Tool::SketchLine(_) | Tool::SketchPick => self.tool = Tool::Modify,
            Tool::CurtainGrid { .. } | Tool::CurtainSegment { .. } => {}
            // A click on the stair already selected, one drawn along a line, picks the flight or landing under it.
            Tool::Modify
                if !mods.shift
                    && !mods.command
                    && hovered.is_some()
                    && self.selection.as_slice() == hovered.as_slice()
                    && let Some(Element::Stair(st)) = hovered.and_then(|id| m.elements.get(id))
                    && !st.path.is_empty()
                    && let Some(i) = bimcraft_core::stairs::part_at(st, v.mm(at)) =>
            {
                self.canvas.stair_part = hovered.map(|id| (id, i));
            }
            // A click on the ramp already selected picks the flight or landing under it.
            Tool::Modify
                if !mods.shift
                    && !mods.command
                    && hovered.is_some()
                    && self.selection.as_slice() == hovered.as_slice()
                    && let Some(Element::Ramp(r)) = hovered.and_then(|id| m.elements.get(id))
                    && let Some(i) = bimcraft_core::ramps::pieces(m, r).iter().position(|p| geom::contains(&p.ring, v.mm(at))) =>
            {
                self.canvas.ramp_part = hovered.map(|id| (id, i));
            }
            Tool::Modify => {
                self.canvas.stair_part = None;
                self.canvas.ramp_part = None;
                self.pick_up(hovered.into_iter().collect(), mods);
            }
            Tool::PickNewHost => self.rehost_click(hovered, v.mm(at), SNAP / v.scale),
            Tool::Door | Tool::Window => {
                let door = matches!(self.tool, Tool::Door);
                let cat = if door { "door" } else { "window" };
                let p = self.opening_params(m, v, level, at, door);
                // The placement takes the pending hinge or face; the next one starts as placed.
                if self.run(cat, p).is_some() {
                    self.door_flip_hand = false;
                    self.window_flip_facing = false;
                }
            }
            Tool::Room => {
                let p = self.typed("room", json!({"point": point(round(v.mm(at))), "level": level}));
                self.run("room", p);
            }
            Tool::Level => {}
            Tool::Elevation => match hovered {
                Some(id) => {
                    self.run("elevation", json!({"on": id, "at": point(round(v.mm(at)))}));
                }
                None => {
                    self.status = Status {
                        text: t("Click a straight wall, a line or a slab's edge for the elevation to look at.").into(),
                        error: false,
                    }
                }
            },
            Tool::Wall(_) if self.shape() == draw::Shape::Fillet => {
                let picked = hovered.filter(|id| m.wall(*id).is_some());
                self.fillet_pick(picked.map(draw::Picked::Element), v.mm(at));
            }
            Tool::Wall(_) if self.shape() == draw::Shape::PickLines => {
                if let Some(c) = hovered.and_then(|id| self.picked_curve(id, v.mm(at))) {
                    self.make_walls(level, &[c]);
                }
            }
            Tool::Wall(_) if self.shape() == draw::Shape::PickFaces => {
                match bimcraft_core::massing::face_at(m, v.mm(at), 2.0 * f64::from(PICK) / v.scale) {
                    Some((mass, face)) => {
                        let mut p = json!({"mass": mass, "faces": [face]});
                        if let Some(t) = self.types.get("wall") {
                            p["type"] = json!(t);
                        }
                        self.run("wall_by_face", p);
                    }
                    None => self.status = Status { text: t("Pick Faces: click a face of a mass").into(), error: true },
                }
            }
            Tool::Wall(_)
            | Tool::Grid(_)
            | Tool::ReferencePlane(_)
            | Tool::RoomSeparator(_)
            | Tool::Move(_)
            | Tool::Copy(_)
            | Tool::Section(_)
            | Tool::Camera(_)
            | Tool::Run(..)
            | Tool::Member(_) => {
                let chain: Vec<P2> = match &self.tool {
                    Tool::Wall(chain) => chain.clone(),
                    Tool::Grid(start)
                    | Tool::ReferencePlane(start)
                    | Tool::RoomSeparator(start)
                    | Tool::Move(start)
                    | Tool::Copy(start)
                    | Tool::Section(start)
                    | Tool::Camera(start)
                    | Tool::Run(_, start) => start.iter().copied().collect(),
                    Tool::Member(pl) => pl.start.iter().copied().collect(),
                    _ => Vec::new(),
                };
                // A shape's points past its second follow no guide from the points before.
                let chain = match (&self.tool, self.shape()) {
                    (Tool::Wall(_), draw::Shape::Line) => chain,
                    (Tool::Wall(_), _) if chain.len() >= 2 => Vec::new(),
                    (Tool::Wall(_), _) => chain.last().copied().into_iter().collect(),
                    _ => chain,
                };
                let square = mods.shift || (self.constrain && matches!(self.tool, Tool::Move(_) | Tool::Copy(_)));
                let pt = self.snap_point(m, level, v, at, &chain, square);
                // A click places what the preview shows: the reading's numbers lock the point as `Enter` does.
                let points = self.points().cloned().unwrap_or_default();
                let pt = self.typed_end(&points, pt);
                self.place(level, pt);
                if self.drawing.armed {
                    self.clear_typed();
                }
            }
            // The point that stays, or the two whose length is typed: snapped as any point, Shift squaring the second.
            &Tool::Scale(step) => {
                let from: Vec<P2> = match step {
                    crate::scale::Step::Second(a) => vec![a],
                    _ => Vec::new(),
                };
                let pt = self.snap_point(m, level, v, at, &from, mods.shift && !from.is_empty());
                self.scale_point(pt);
            }
            &Tool::Rotate { centre, start, place } => {
                self.tool = match (place, start) {
                    (true, _) => Tool::Rotate { centre: self.snap_point(m, level, v, at, &[], false), start: None, place: false },
                    // The angle's rays snap as any point does, with the angle guides running from the centre.
                    (false, None) => Tool::Rotate { centre, start: Some(self.snap_point(m, level, v, at, &[centre], false)), place: false },
                    (false, Some(from)) => {
                        let to = self.snap_point(m, level, v, at, &[centre], false);
                        return self.turn(centre, angle_between(centre, from, to, 0.0));
                    }
                };
            }
            Tool::ExportRegion(_) => self.export_region_at(v.mm(at)),
            Tool::SpecifyPoint => {
                // Snapped as any point, through the preview's one landing; its height by what it snapped to.
                let (f, found) = self.landed(m, level, v, at, &[], false);
                let source = f.source;
                let p = Self::on_guide(f, &found);
                let z = bimcraft_core::coordinates::picked_z(m, level, p, source);
                self.specify_at([p.0, p.1, z]);
            }
            &Tool::RotateNorth { centre, start, place } => {
                self.tool = match (place, start) {
                    (true, _) => Tool::RotateNorth { centre: self.snap_point(m, level, v, at, &[], false), start: None, place: false },
                    (false, None) => {
                        Tool::RotateNorth { centre, start: Some(self.snap_point(m, level, v, at, &[centre], false)), place: false }
                    }
                    (false, Some(from)) => {
                        let to = self.snap_point(m, level, v, at, &[centre], false);
                        let angle = angle_between(centre, from, to, 0.0);
                        return self.rotate_project_north(Some(angle), Some(centre));
                    }
                };
            }
            // A ruler: its start, then its end, which stays on show until Esc or another start.
            &Tool::Measure(first) => {
                let p = self.snap_point(m, level, v, at, first.as_slice(), mods.shift);
                match first {
                    None => {
                        self.measured = None;
                        self.tool = Tool::Measure(Some(p));
                    }
                    Some(a) if a.dist(p) > TOL => {
                        self.measured = Some((a, p));
                        self.tool = Tool::Measure(None);
                    }
                    Some(_) => {}
                }
            }
            Tool::Mirror { draw: false, .. } => {
                if let Some(axis) = hovered.and_then(|id| nearest_line(m, id, v.mm(at))) {
                    self.reflect(axis);
                }
            }
            &Tool::Mirror { draw: true, start } => {
                let p = self.snap_point(m, level, v, at, start.as_slice(), mods.shift);
                match start {
                    None => self.tool = Tool::Mirror { draw: true, start: Some(p) },
                    Some(a) => self.reflect((a, p)),
                }
            }
            &Tool::Align(reference) => match (
                reference,
                alignment_pick(m, key, self.sketch.as_ref(), reference, hovered, v.mm(at), 2.0 * f64::from(PICK) / v.scale),
            ) {
                (None, Some((picked, line, _))) => {
                    self.drawing.align_reference = Some(picked);
                    self.drawing.align_lock = None;
                    self.tool = Tool::Align(Some(line));
                }
                (Some(r), Some((draw::Picked::Sketch(i), line, _))) => self.align_sketch(r, i, line),
                (Some(r), Some((draw::Picked::Element(id), line, true))) => self.align_pattern(m, r, id, line),
                (Some(r), Some((draw::Picked::Element(id), line, false))) => self.align(r, id, line),
                _ => {}
            },
            Tool::Trim(_) | Tool::TrimTo { .. } => self.trim_click(hovered, v.mm(at)),
            Tool::Split => {
                if let Some(id) = hovered {
                    let at = self.snap_point(m, level, v, at, &[], false);
                    self.run("split", json!({"id": id, "at": point(at)}));
                }
            }
            Tool::Offset => {
                if let Some(id) = hovered.filter(|id| matches!(m.elements.get(*id), Some(Element::DetailLine(_)))) {
                    match m.units.parse(&self.offset).filter(|d| *d > 0.0) {
                        Some(d) => {
                            self.run("offset", json!({"id": id, "distance": d, "toward": point(v.mm(at)), "copy": self.offset_copy}));
                        }
                        None => self.status = Status { text: tf("offset: `{}` is not a distance", &[&self.offset]), error: true },
                    }
                } else if let Some(id) = hovered
                    && let Some(by) = self.offset_by(m, id, v.mm(at))
                {
                    self.run(if self.offset_copy { "copy" } else { "move" }, json!({"ids": [id], "by": point(by)}));
                }
            }
            &Tool::Vertex { delete } => {
                let p = self.snap(m, level, v, at, &[], false).at;
                self.vertex_click(hovered, if delete { v.mm(at) } else { p }, f64::from(PICK) / v.scale, delete);
            }
            Tool::Demolish => {
                if let Some(id) = hovered {
                    self.demolish(id);
                }
            }
            Tool::Linework => {
                if let Some(id) = hovered {
                    let mut p = json!({"view": key, "id": id, "at": point(v.mm(at))});
                    match self.linework_style.as_str() {
                        crate::linestyles::INVISIBLE => p["invisible"] = json!(true),
                        crate::linestyles::BY_CATEGORY => p["remove"] = json!(true),
                        style => p["style"] = json!(style),
                    }
                    self.run("linework", p);
                }
            }
            // Paint works in the 3D view, which it opens; a plan's tool goes back to Modify.
            Tool::Paint | Tool::Unpaint => {}
            // An endpoint or a reference under the cursor joins the dimension; a click away from them places it, laid as
            // its mode says.
            Tool::Dimension(mode, refs) => {
                let (mode, mut refs) = (*mode, refs.clone());
                let picked = self
                    .dimension_reference_hover
                    .filter(|(id, _)| Some(*id) == hovered)
                    .map(|(_, r)| r)
                    .or_else(|| hovered.and_then(|id| dimension_pick(m, &refs, id, v.mm(at), 2.0 * f64::from(PICK) / v.scale)));
                self.dimension_reference_hover = None;
                match picked {
                    Some(r) => {
                        // A reference picked again is taken out, as Revit's dimension tool does.
                        if let Some(i) = refs.iter().position(|x| *x == r) {
                            refs.remove(i);
                        } else {
                            refs.push(r);
                        }
                        self.tool = Tool::Dimension(mode, refs);
                    }
                    None if refs.len() >= 2 => {
                        let at = round(v.mm(at));
                        let (kind, orient) = mode.kind(m, &refs, at);
                        let mut p = json!({"kind": kind, "refs": refs, "at": point(at), "level": key});
                        if let Some(o) = orient {
                            p["orient"] = json!(o);
                        }
                        if let Some(t) = self.dimension_type_for(kind) {
                            p["type"] = json!(t);
                        }
                        if self.run("dimension", p).is_some() {
                            self.tool = Tool::Dimension(mode, Vec::new());
                        }
                    }
                    None => {}
                }
            }
            // Two lines that meet, then where the arc goes.
            Tool::Angular(refs) => {
                let mut refs = refs.clone();
                match hovered.and_then(|id| reference_for(m, DimKind::Angular, refs.first(), id, v.mm(at), 2.0 * f64::from(PICK) / v.scale))
                {
                    Some(r) if refs.len() < 2 && !refs.contains(&r) => {
                        refs.push(r);
                        self.tool = Tool::Angular(refs);
                    }
                    _ if refs.len() == 2 => {
                        let p = json!({"kind": "angular", "refs": refs, "at": point(round(v.mm(at))), "level": key});
                        if self.run("dimension", p).is_some() {
                            self.tool = Tool::Angular(Vec::new());
                        }
                    }
                    _ => {}
                }
            }
            // What is round, then (an arc length's) two points on its arc if it measures part of it, then where it goes.
            Tool::Round(kind, picked) => {
                let (kind, mut picked) = (*kind, picked.clone());
                let near = 2.0 * f64::from(PICK) / v.scale;
                let on_arc = match (kind, picked.first()) {
                    (DimKind::ArcLength, Some(arc)) => hovered.and_then(|id| bimcraft_core::dims::arc_point(m, arc, id, v.mm(at), near)),
                    _ => None,
                };
                match (picked.len(), on_arc) {
                    (0, _) => {
                        if let Some(r) = hovered.and_then(|id| bimcraft_core::dims::round_at(m, id, v.mm(at), kind)) {
                            self.tool = Tool::Round(kind, vec![r]);
                        }
                    }
                    (1 | 2, Some(r)) if !picked.contains(&r) => {
                        picked.push(r);
                        self.tool = Tool::Round(kind, picked);
                    }
                    (2, _) => {}
                    _ => {
                        let mut p = json!({"kind": kind, "refs": picked, "at": point(round(v.mm(at))), "level": key});
                        if let Some(t) = self.dimension_type_for(kind) {
                            p["type"] = json!(t);
                        }
                        if self.run("dimension", p).is_some() {
                            self.tool = Tool::Round(kind, Vec::new());
                        }
                    }
                }
            }
            Tool::Text => self.write_note(key, round(v.mm(at))),
            Tool::DetailGroup => {
                let p = self.snap_point(m, level, v, at, &[], false);
                self.place_group(key, p)
            }
            Tool::ModelGroup => {
                let p = self.snap_point(m, level, v, at, &[], false);
                self.place_model_group(level, p)
            }
            Tool::Paste => {
                let p = self.snap_point(m, level, v, at, &[], false);
                self.paste_at(key, p)
            }
            Tool::PickLevel => {
                self.status = Status { text: t("click a level line in a section or an elevation").into(), error: true };
            }
            &Tool::RepeatingDetail(start) => {
                let p = self.snap_point(m, level, v, at, start.as_slice(), mods.shift);
                match start {
                    None => self.tool = Tool::RepeatingDetail(Some(p)),
                    Some(a) => {
                        if self.repeat(key, a, p) {
                            self.tool = Tool::RepeatingDetail(None);
                        }
                    }
                }
            }
            Tool::Spot => {
                self.run("spot", json!({"at": point(round(v.mm(at))), "view": key}));
            }
            Tool::NorthArrow => {
                self.run("north_arrow", json!({"at": point(round(v.mm(at))), "view": key}));
            }
            Tool::SpotSlope => {
                self.run("spot_slope", json!({"at": point(round(v.mm(at))), "view": key}));
            }
            Tool::SpotCoordinate(first) => {
                let first = *first;
                let from: Vec<P2> = first.into_iter().collect();
                let p = self.snap_point(m, level, v, at, &from, mods.shift);
                self.spot_coordinate_click(key, first, p);
            }
            Tool::Acquire => {
                if let Some(id) = hovered {
                    self.acquire_from(id);
                }
            }
            Tool::Tag => {
                if let Some(id) = hovered {
                    let label = self.tag_label.trim();
                    let p = json!({"ids": [id], "level": key, "leader": self.tag_leader, "label": (!label.is_empty()).then_some(label)});
                    self.run("tag", p);
                }
            }
            // The selected walls, onto the roof or floor picked; then Modify, the walls still selected.
            Tool::Attach => {
                if let Some(id) = hovered {
                    self.attach_to(id);
                }
            }
            Tool::Component | Tool::Fixture(_) => {
                if self.adaptive_count().is_some() {
                    self.adaptive_click(m, level, v, at);
                } else if let Some((family, ty)) = self.placing_annotation() {
                    let at = self.snap_point(m, level, v, at, &[], false);
                    if let Some(made) = self.run(
                        "annotation",
                        json!({"family": family, "type": ty, "view": key, "at": point(at), "angle": self.component_angle}),
                    ) {
                        // It is placed: show it selected, as a component placed is, and leave the tool.
                        if let Some(id) = made["id"].as_u64() {
                            self.selection = vec![id];
                        }
                        self.set_tool(Tool::Modify);
                    }
                } else if let Some((family, ty)) = self.placing() {
                    let at = self.snap_point(m, level, v, at, &[], false);
                    let z = m.elevation(level);
                    self.place_component(
                        json!({"family": family, "type": ty, "at": point(at), "level": level, "angle": self.component_angle}),
                        z,
                    );
                }
            }
            &Tool::Stand(category) => {
                let at = self.snap_point(m, level, v, at, &[], false);
                self.place_stand(level, at, category);
            }
            Tool::Column => {
                let at = self.snap_point(m, level, v, at, &[], false);
                self.place_column(level, at, 0.0);
            }
            // Its start, where its first run ends, and which way the next turns: done when it climbs all
            // the way.
            Tool::Stair(pts) | Tool::Ramp(pts) => {
                let ramp = matches!(self.tool, Tool::Ramp(_));
                let mut pts = pts.clone();
                let p = self.snap_point(m, level, v, at, &pts, mods.shift);
                if pts.last().is_some_and(|l| l.dist(p) <= TOL) {
                    return;
                }
                // What the stretch to this click is: a flight at the slope said now, or a landing, straight or an arc.
                if ramp {
                    self.ramp_kinds.truncate(pts.len().saturating_sub(1));
                    if !pts.is_empty() {
                        let k = self.slope_unit.read(&self.ramp_slope).unwrap_or(8.33);
                        self.ramp_kinds.push((self.ramp_landing, self.ramp_shape == crate::RampShape::Arc, k));
                    }
                }
                if !ramp {
                    self.stair_kinds.truncate(pts.len().saturating_sub(1));
                    if !pts.is_empty() {
                        let wide = m.units.parse(&self.stair_width);
                        self.stair_kinds.push((self.stair_landing, self.stair_shape == crate::StairShape::Arc, wide));
                    }
                }
                pts.push(p);
                // Drawn by hand, each click is an end of a riser: Enter makes the stair.
                if !ramp && self.stair_shape == crate::StairShape::Risers {
                    self.tool = Tool::Stair(pts);
                    return;
                }
                let next = match (pts.len(), self.flight(m, level, &pts, ramp)) {
                    (1, _) | (_, Ok((_, false))) => pts,
                    (_, Ok((e, true))) => {
                        let mut params = serde_json::to_value(&e).unwrap_or_default();
                        params["railings"] = json!(self.railings);
                        self.run(e.category(), params);
                        if ramp {
                            self.ramp_kinds.clear();
                        }
                        Vec::new()
                    }
                    (_, Err(e)) => {
                        self.status = Status { text: e, error: true };
                        pts.truncate(1);
                        pts
                    }
                };
                self.tool = if ramp { Tool::Ramp(next) } else { Tool::Stair(next) };
            }
            // A stair or a ramp picked: one down each side; else the path's next point.
            Tool::Railing(path) => match (path.is_empty(), hovered) {
                (true, Some(host)) => {
                    let p = self.typed("railing", json!({"host": host}));
                    self.run("railing", p);
                }
                _ => {
                    let p = self.snap_point(m, level, v, at, path, mods.shift);
                    if let Tool::Railing(path) = &mut self.tool
                        && path.last().is_none_or(|l| l.dist(p) > TOL)
                    {
                        path.push(p);
                    }
                }
            },
            // The footprint's next corner; back on the first, it's done.
            Tool::Mass(path) => {
                let p = self.snap_point(m, level, v, at, path, mods.shift);
                if path.len() >= 3 && path.first().is_some_and(|f| f.dist(p) <= TOL) {
                    self.finish_mass(level);
                } else if let Tool::Mass(path) = &mut self.tool
                    && path.last().is_none_or(|l| l.dist(p) > TOL)
                {
                    path.push(p);
                }
            }
            Tool::DetailLine(path) => {
                let guide: Vec<P2> = match self.shape() {
                    draw::Shape::Line | draw::Shape::Polyline => path.clone(),
                    _ if path.len() >= 2 => Vec::new(),
                    _ => path.last().copied().into_iter().collect(),
                };
                // The guide its preview draws is the line the click goes on, as a wall's does.
                let p = self.snap_point(m, level, v, at, &guide, mods.shift);
                match self.shape() {
                    draw::Shape::Fillet => {
                        let picked = hovered.filter(|id| matches!(m.elements.get(*id), Some(Element::DetailLine(_))));
                        self.fillet_pick(picked.map(draw::Picked::Element), v.mm(at));
                    }
                    draw::Shape::PickLines => {
                        if let Some(c) = hovered.and_then(|id| self.picked_curve(id, v.mm(at))) {
                            self.make_detail_lines(key, &[c]);
                        }
                    }
                    _ => {
                        // A click places what the preview shows: the reading's numbers lock the point as `Enter` does.
                        let points = self.points().cloned().unwrap_or_default();
                        let p = self.typed_end(&points, p);
                        self.place_detail_line(key, p);
                        if self.drawing.armed {
                            self.clear_typed();
                        }
                    }
                }
            }
            // The Roof tool opens a contour from nothing, as the Floor's does: nothing is made until Finish Edit Mode.
            Tool::Roof => self.begin_contour(crate::contour::ContourTarget::Roof { level }),
            // Its line's start and end, then how far across it's swept; once made, selected.
            Tool::ExtrusionRoof(pts) => {
                let mut pts = pts.clone();
                let p = self.snap_point(m, level, v, at, &pts, mods.shift);
                if pts.last().is_some_and(|l| l.dist(p) <= TOL) {
                    return;
                }
                pts.push(p);
                if pts.len() < 3 {
                    self.tool = Tool::ExtrusionRoof(pts);
                    return;
                }
                match self.extrusion_roof(m, level, &pts) {
                    Ok(r) => {
                        let p = self.typed("roof", json!({"level": r.level, "extrusion": r.extrusion}));
                        if let Some(made) = self.run("roof", p) {
                            self.selection = made["id"].as_u64().into_iter().collect();
                            self.tool = Tool::Modify;
                        }
                    }
                    Err(e) => {
                        self.status = Status { text: e, error: true };
                        self.tool = Tool::ExtrusionRoof(Vec::new());
                    }
                }
            }
            // On the roof's slope under the cursor, as the Options Bar says.
            Tool::Dormer => {
                match (hovered, m.units.parse(&self.dormer_width), m.units.parse(&self.dormer_height), number(&self.roof_slope)) {
                    (None, ..) => {}
                    (Some(host), Some(width), Some(height), Some(slope)) => {
                        let at = point(round(v.mm(at)));
                        let mut p = self.typed("wall", json!({"host": host, "at": at, "width": width, "height": height, "slope": slope}));
                        // The window type picked last, else the smallest: a dormer's front is short.
                        if self.dormer_window {
                            let smallest =
                                m.types.window.iter().min_by(|a, b| (a.1.width * a.1.height).total_cmp(&(b.1.width * b.1.height)));
                            p["window"] = json!(self.types.get("window").cloned().or_else(|| smallest.map(|(n, _)| n.clone())));
                        }
                        self.run("dormer", p);
                    }
                    _ => {
                        let what = [self.dormer_width.as_str(), &self.dormer_height, &self.roof_slope];
                        self.status = Status {
                            text: tf("dormer: the width `{}`, the height `{}` and the slope `{}` must be numbers", &what),
                            error: true,
                        };
                    }
                }
            }
            // The roof edge picked stands upright, or slopes again.
            Tool::GableEdge => {
                if let Some((id, i)) = m.roof_edge(level, v.mm(at), f64::from(PICK) / v.scale)
                    && let Some(Element::Roof(r)) = m.elements.get(id)
                {
                    match m.roof_uprights(r) {
                        Ok(mut up) => {
                            if let Some(u) = up.get_mut(i) {
                                *u = !*u;
                            }
                            let gables: Vec<usize> = up.iter().enumerate().filter(|(_, u)| **u).map(|(i, _)| i).collect();
                            self.run("modify", json!({"id": id, "gables": gables, "gable": false}));
                        }
                        Err(e) => self.status = Status { text: e, error: true },
                    }
                }
            }
            // The floor, ceiling and shaft tools open a contour from nothing; nothing is made until Finish Edit Mode.
            Tool::Floor => self.begin_contour(crate::contour::ContourTarget::Floor { level }),
            Tool::Ceiling => self.begin_contour(crate::contour::ContourTarget::Ceiling { level }),
            Tool::Shaft(_) => self.begin_contour(crate::contour::ContourTarget::Shaft { level }),
            // A custom fill pattern's tile: two opposite corners, the pattern made of the lines picked on the second.
            &Tool::PatternCorner(first) => {
                let p = self.snap_point(m, level, v, at, first.as_slice(), false);
                match first {
                    None => self.tool = Tool::PatternCorner(Some(p)),
                    Some(a) => self.pattern_corners(a, p),
                }
            }
            // A callout's fragment: two opposite corners, on a plan, a section or an elevation.
            &Tool::DetailView(first) => {
                let p = self.snap_point(m, level, v, at, first.as_slice(), false);
                match first {
                    None => self.tool = Tool::DetailView(Some(p)),
                    Some(a) if a.dist(p) > TOL => {
                        if self.make_callout(key, a, p) {
                            self.tool = Tool::DetailView(None);
                        }
                    }
                    Some(_) => {}
                }
            }
            // The selected floor's slope arrow, from its tail to its head; then Modify, the floor
            // still selected.
            &Tool::SlopeArrow(tail) => {
                let p = self.snap_point(m, level, v, at, tail.as_slice(), mods.shift);
                match (tail, self.selected_floor(), number(&self.floor_slope)) {
                    (None, ..) => self.tool = Tool::SlopeArrow(Some(p)),
                    (Some(a), Some(floor), Some(slope)) if a.dist(p) > TOL => {
                        if self.run("modify", json!({"id": floor, "arrow": [point(a), point(p)], "slope": slope})).is_some() {
                            self.tool = Tool::Modify;
                        }
                    }
                    (Some(_), _, None) => {
                        self.status = Status { text: tf("slope arrow: `{}` is not a slope", &[&self.floor_slope]), error: true };
                    }
                    _ => {}
                }
            }
            // A point on the selected floor's top: at the Options Bar's elevation, or the top's height there; the tool stays
            // for the next one.
            Tool::AddPoint => {
                let (p, _) = self.shape_landing(m, level, v, at, &[], mods.shift);
                self.shape_add_point(p);
            }
            // A point of the selected floor's shape or a corner picked, or else an edge (a split line's, the outline's or an
            // opening's): selected, or with Shift or Ctrl added to the selection; the Options Bar's Elevation then reads it.
            Tool::ModifySubElements => {
                let (q, reach) = (v.mm(at), 2.0 * f64::from(PICK) / v.scale);
                self.shape_select(|f| bimcraft_core::view3d::shape_pick_plan(m, f, q, reach), mods.shift || mods.command);
            }
            // A split line across the selected floor's top, from one click to the next; then ready for another.
            &Tool::AddSplitLine(start) => {
                let (p, _) = self.shape_landing(m, level, v, at, start.as_slice(), mods.shift);
                self.shape_split(p);
            }
        }
    }

    /// The roof by extrusion the points clicked make, on the level above: its profile along the line
    /// from the first to the second, rising from it at the Options Bar's slope to a ridge over its
    /// middle (or a shed's, to its end), swept across to the third.
    pub(crate) fn extrusion_roof(&self, m: &Model, level: Id, pts: &[P2]) -> Result<Roof, String> {
        let (Some(&a), Some(&b), Some(&c)) = (pts.first(), pts.get(1), pts.get(2)) else { return Err(t("click its line's end").into()) };
        let slope = number(&self.roof_slope).filter(|s| *s > 0.0).ok_or_else(|| tf("roof: `{}` is not a slope", &[&self.roof_slope]))?;
        let (len, tan) = (a.dist(b), slope.to_radians().tan());
        let profile = if self.roof_shed {
            vec![P2(0.0, 0.0), P2(len, len * tan)]
        } else {
            vec![P2(0.0, 0.0), P2(len / 2.0, len / 2.0 * tan), P2(len, 0.0)]
        };
        let across = (c - a).dot((b - a).unit().perp());
        let type_name = self.types.get("roof").cloned().or_else(|| m.default_type("roof").map(String::from)).unwrap_or_default();
        Ok(Roof {
            type_name,
            level: m.level_above(level).unwrap_or(m.guid(level)),
            extrusion: Some(Extrusion { line: [a, b], profile, from: across.min(0.0), to: across.max(0.0) }),
            ..Roof::default()
        })
    }

    /// The stair or the ramp the points clicked make (its start, where its first run ends, and a
    /// point the next run goes toward from the landing), as the Options Bar sets it; and whether it's
    /// done: its first run climbs all the way, or its next one has turned.
    pub(crate) fn flight(&self, m: &Model, level: Id, pts: &[P2], ramp: bool) -> Result<(Element, bool), String> {
        let (start, end) = match pts {
            [a, b, ..] => (*a, *b),
            _ => return Err(t("click where its run ends").into()),
        };
        let (u, run) = ((end - start).unit(), start.dist(end));
        let angle = (u.1.atan2(u.0).to_degrees() * 1e9).round() / 1e9;
        // Ahead of the landing, beside it, or back behind it, to its left or right.
        let turn = pts.get(2).map_or(0.0, |&p| {
            let d = p - end;
            let a = d.dot(u.perp()).atan2(d.dot(u)).to_degrees();
            if a.abs() < 45.0 {
                0.0
            } else if a.abs() < 135.0 {
                90f64.copysign(a)
            } else {
                180f64.copysign(a)
            }
        });
        let _ = (run, turn, |landings: &[Landing]| landings.is_empty());
        if ramp {
            self.ramp_flight(m, level, pts)
        } else {
            let width = m
                .units
                .parse(&self.stair_width)
                .ok_or_else(|| tf("The width \"{}\" isn't a length. Type a number, such as 1200.", &[&self.stair_width]))?;
            // The rules of the type the stair will be of: its own where it has them, else the building code's.
            let kind = self.types.get("stair").cloned().or_else(|| m.default_type("stair").map(String::from)).unwrap_or_default();
            let held = bimcraft_core::codes::limits_of(m, &kind);
            let rules = &held.rules;
            let top = top_params(m, level, self.stair_top, &self.stair_height).map_err(|e| tf("stair: {}", &[&e]))?;
            let (top_level, height) = (top["top_level"].as_u64().map(|t| m.guid(t)), top["height"].as_f64().unwrap_or(DEFAULT_HEIGHT));
            let mut st = Stair {
                type_name: kind.clone(),
                params: Default::default(),
                level: m.guid(level),
                top_level,
                height,
                base_offset: 0.0,
                top_offset: 0.0,
                lock_going: self.stair_lock_going,
                unsketched: None,
                start,
                angle,
                width,
                riser: m.units.parse(&self.stair_riser).filter(|r| *r >= 50.0 && *r <= 500.0).unwrap_or(rules.riser),
                tread: m.units.parse(&self.stair_tread).filter(|g| *g >= 50.0 && *g <= 2000.0).unwrap_or(rules.going),
                landings: Vec::new(),
                line: self.stair_line,
                offset: m.units.parse(&self.stair_offset).unwrap_or(0.0),
                spiral: None,
                sketch: Vec::new(),
                path: Vec::new(),
                multistorey: false,
                edges: Vec::new(),
            };
            // Multistorey where it climbs past a level on the way.
            st.multistorey = self.stair_multistorey && m.storeys(&Stair { multistorey: true, ..st.clone() }).len() > 1;
            // Drawn by hand: each two points a riser, its left end and its right, going up.
            if self.stair_shape == crate::StairShape::Risers {
                st.sketch = (pts.as_chunks::<2>().0.iter())
                    .filter(|[a, b]| a.dist(*b) >= 1.0)
                    .map(|[a, b]| bimcraft_core::model::SketchStep { riser: [*a, *b], outline: Vec::new() })
                    .collect();
                let [a, b, ..] = st.sketch.as_slice() else {
                    return Err(t("Click both ends of each riser. A stair needs two risers at least.").into());
                };
                let way = b.mid() - a.mid();
                (st.start, st.angle) = (a.mid(), (way.1.atan2(way.0).to_degrees() * 1e9).round() / 1e9);
                (st.line, st.offset) = (Default::default(), 0.0);
                return Ok((Element::Stair(st), false));
            }
            // A spiral: the first click is its centre, the second the middle of its first riser; it winds counter-clockwise
            // from there, or clockwise as the Options Bar says, with treads of the code's depth on its middle line.
            if self.stair_shape == crate::StairShape::Spiral {
                let (out, radius) = ((end - start).unit(), start.dist(end));
                let way = if self.stair_clockwise { out.perp() * -1.0 } else { out.perp() };
                st.start = end;
                st.angle = (way.1.atan2(way.0).to_degrees() * 1e9).round() / 1e9;
                (st.line, st.offset) = (Default::default(), 0.0);
                if radius < width / 2.0 {
                    return Err(tf("stair: its centre is {} from its middle line at least, half its width", &[&m.with_unit(width / 2.0)]));
                }
                st.spiral = Some(bimcraft_core::model::Spiral { radius: if self.stair_clockwise { -radius } else { radius }, sweep: 0.0 });
                return Ok((Element::Stair(st), true));
            }
            // Along the line clicked: each stretch a flight or a landing, straight or an arc that leaves the one before it
            // smoothly. Winders, where the Options Bar asks, round a corner where a flight meets the flight before it.
            let mut way: Option<P2> = None;
            for (i, ends) in pts.windows(2).enumerate() {
                let &[a, b] = ends else { continue };
                if a.dist(b) < 1.0 {
                    continue;
                }
                let (landing, curved, wide) =
                    self.stair_kinds.get(i).copied().unwrap_or((self.stair_landing, self.stair_shape == crate::StairShape::Arc, None));
                // Each stretch as wide as the Width box said when it was clicked: one wider or narrower than the first
                // has a width of its own.
                let wide = wide.unwrap_or(width);
                if i == 0 {
                    st.width = wide;
                }
                let own = ((wide - st.width).abs() > 1e-6).then_some(wide);
                let chord = (b - a).unit();
                // An arc turns through twice the angle from the way it leaves to its chord.
                let arc = match way {
                    Some(from) if curved => {
                        let turn = 2.0 * (from.0 * chord.1 - from.1 * chord.0).atan2(from.dot(chord)).to_degrees();
                        if (1.0..=340.0).contains(&turn.abs()) { (turn * 1000.0).round() / 1000.0 } else { 0.0 }
                    }
                    _ => 0.0,
                };
                let after_flight = st.path.last().is_some_and(|s| !s.landing);
                let winders = if !landing && after_flight && arc == 0.0 { self.stair_winders.min(30) } else { 0 };
                st.path.push(bimcraft_core::model::PathSeg { to: b, landing, arc, winders, width: own });
                // The way it goes on from there: along the chord, or round the arc.
                let (s, c) = arc.to_radians().sin_cos();
                way = Some(match way {
                    Some(from) if arc != 0.0 => P2(from.0 * c - from.1 * s, from.0 * s + from.1 * c),
                    _ => chord,
                });
            }
            let Some(first) = st.path.first() else { return Err(t("click where its first stretch ends").into()) };
            let along = first.to - st.start;
            st.angle = (along.1.atan2(along.0).to_degrees() * 1e9).round() / 1e9;
            // Done when its flights, as drawn, hold all its risers.
            let done = st.path.last().is_some_and(|s| !s.landing) && bimcraft_core::stairs::path_full(m, &st);
            // Short of that, it is what is drawn and no more: each flight the risers its length holds, the stair's top
            // under its top level by the risers not drawn. What was clicked stays put whatever is drawn next, and a
            // double click finishes it there.
            if !done && !st.multistorey {
                let (n, each, _) = m.flight(&st);
                let k = bimcraft_core::stairs::drawn_risers(m, &st);
                if (2..n).contains(&k) {
                    let short = f64::from(n - k) * each;
                    if st.top_level.is_some() {
                        st.top_offset = short;
                    } else {
                        st.height -= short;
                    }
                    // Its risers as high as they were: the count it climbs in is the count drawn.
                    if m.flight(&st).0 != k {
                        st.riser = each;
                    }
                    // Drawn from the top, what is drawn hangs from the top level: its foot raised, not its top lowered.
                    if self.stair_from_top {
                        st.top_offset = 0.0;
                        st.base_offset = -short;
                    }
                }
            }
            // Drawn from the top, it climbs the other way along what was drawn.
            if self.stair_from_top
                && let Some(up) = bimcraft_core::stairs::flipped(m, &st)
            {
                st = up;
            }
            Ok((Element::Stair(st), done))
        }
    }

    /// The ramp the Ramp tool's clicks `pts` make: along the line clicked, each stretch a flight at the slope the Options
    /// Bar said when it was clicked (the last one's, as it says now) or a landing, straight or an arc leaving the one before
    /// smoothly; a flight that would climb past the top cut short there, which finishes it. Circular: about the first click,
    /// from the second, round until it reaches its top.
    pub(crate) fn ramp_flight(&self, m: &Model, level: Id, pts: &[P2]) -> Result<(Element, bool), String> {
        use bimcraft_core::model::RampSeg;
        use bimcraft_core::ramps;
        let slope = self
            .slope_unit
            .read(&self.ramp_slope)
            .filter(|k| (1.0..=50.0).contains(k))
            .ok_or_else(|| tf("ramp: `{}` is not a slope from 1 to 50%", &[&self.ramp_slope]))?;
        let width = m.units.parse(&self.ramp_width).ok_or_else(|| tf("ramp: `{}` is not a width", &[&self.ramp_width]))?;
        let top = top_params(m, level, self.ramp_top, &self.ramp_height).map_err(|e| tf("ramp: {}", &[&e]))?;
        let (top_level, height) = (top["top_level"].as_u64().map(|t| m.guid(t)), top["height"].as_f64().unwrap_or(0.0));
        let (bottom, top) = m.span(level, 0.0, top_level, height);
        let rise = top - bottom;
        let Some(&start) = pts.first() else { return Err(t("click where the ramp starts").into()) };
        let mut r = Ramp {
            params: Default::default(),
            level: m.guid(level),
            top_level,
            height,
            start,
            angle: 0.0,
            width,
            slope,
            landings: Vec::new(),
            path: Vec::new(),
            sketch: Vec::new(),
            flipped: false,
            type_name: self.types.get("ramp").cloned().or_else(|| m.default_type("ramp").map(String::from)).unwrap_or_default(),
            line: self.ramp_line,
        };
        if self.ramp_shape == crate::RampShape::Circular {
            // The first click its centre, the second the middle of its foot: round as far as its rise takes it.
            let [centre, foot, ..] = *pts else { return Err(t("click the middle of its foot").into()) };
            let radius = centre.dist(foot);
            if radius < width / 2.0 + 1.0 {
                return Err(tf("ramp: its centre is {} from its middle line at least, half its width", &[&m.with_unit(width / 2.0)]));
            }
            let sweep = (rise / (slope / 100.0) / radius).to_degrees();
            let n = (sweep / 170.0).ceil().max(1.0);
            let each = if self.ramp_clockwise { -sweep / n } else { sweep / n };
            let v = foot - centre;
            r.start = foot;
            r.line = Default::default();
            for k in 1..=(n as u32) {
                let (s, c) = (each * f64::from(k)).to_radians().sin_cos();
                r.path.push(RampSeg { to: centre + P2(v.0 * c - v.1 * s, v.0 * s + v.1 * c), landing: false, arc: each, slope: None });
            }
            let way = if self.ramp_clockwise { v.perp() * -1.0 } else { v.perp() };
            r.angle = (way.1.atan2(way.0).to_degrees() * 1e9).round() / 1e9;
            return Ok((Element::Ramp(r), true));
        }
        if pts.len() < 2 {
            return Err(t("click where its first stretch ends").into());
        }
        // Each stretch as the ribbon and the Options Bar said when it was clicked; the one to the cursor as they say now.
        let mut way: Option<P2> = None;
        let mut climbed = 0.0;
        let mut done = false;
        for (i, ends) in pts.windows(2).enumerate() {
            let &[a, b] = ends else { continue };
            if a.dist(b) < 1.0 {
                continue;
            }
            let (landing, curved, k) =
                self.ramp_kinds.get(i).copied().unwrap_or((self.ramp_landing, self.ramp_shape == crate::RampShape::Arc, slope));
            let chord = (b - a).unit();
            let arc = match way {
                Some(from) if curved => {
                    let turn = 2.0 * (from.0 * chord.1 - from.1 * chord.0).atan2(from.dot(chord)).to_degrees();
                    if (1.0..=340.0).contains(&turn.abs()) { (turn * 1000.0).round() / 1000.0 } else { 0.0 }
                }
                _ => 0.0,
            };
            let mut seg = RampSeg { to: b, landing, arc, slope: ((k - slope).abs() > 1e-9).then_some(k) };
            if !landing {
                let length = ramps::seg_length(a, &seg);
                let up = length * k / 100.0;
                // Past the top: cut short where it gets there.
                if climbed + up >= rise - 1.0 {
                    seg = ramps::cut_short(a, &seg, (rise - climbed) / (k / 100.0));
                    done = true;
                }
                climbed += ramps::seg_length(a, &seg) * k / 100.0;
            }
            r.path.push(seg);
            let (s, c) = arc.to_radians().sin_cos();
            way = Some(match way {
                Some(from) if arc != 0.0 => P2(from.0 * c - from.1 * s, from.0 * s + from.1 * c),
                _ => chord,
            });
            if done {
                break;
            }
        }
        // Its last flight to the top exactly: corners a landing takes make a flight a little shorter than its stretch.
        if done
            && let Some(last) = r.path.len().checked_sub(1)
            && let Some(seg) = r.path.get(last).copied()
        {
            let from = if last == 0 { start } else { r.path.get(last - 1).map_or(start, |s| s.to) };
            let k = seg.slope.unwrap_or(slope) / 100.0;
            let short = rise - ramps::path_rise(&r);
            let length = ramps::seg_length(from, &seg) + short / k;
            if let Some(s) = r.path.get_mut(last) {
                *s = ramps::cut_short(from, &seg, length);
            }
        }
        // The way it climbs from its foot: along its first stretch.
        if let Some(first) = r.path.first() {
            let along = first.to - start;
            r.angle = (along.1.atan2(along.0).to_degrees() * 1e9).round() / 1e9;
        }
        // Short of its top, it is what is drawn: as high as its flights climb.
        if !done {
            r.top_level = None;
            r.height = (climbed * 1000.0).round() / 1000.0;
        }
        Ok((Element::Ramp(r), done))
    }

    /// A double click or Enter while the Ramp tool draws along a line: the ramp of what is drawn, as high as it climbs.
    pub(crate) fn finish_ramp_path(&mut self, level: Id) {
        let Tool::Ramp(pts) = &mut self.tool else { return };
        if pts.len() < 2 {
            return;
        }
        let pts = std::mem::take(pts);
        let m = std::sync::Arc::clone(&self.session.model);
        match self.ramp_flight(&m, level, &pts) {
            Ok((e, _)) => {
                let mut params = serde_json::to_value(&e).unwrap_or_default();
                params["railings"] = json!(self.railings);
                self.run("ramp", params);
            }
            Err(e) => self.status = Status { text: e, error: true },
        }
        self.ramp_kinds.clear();
    }

    /// A double click or Enter while the Stair tool draws along a line: the stair of what is drawn, its last flight taking
    /// the risers left.
    pub(crate) fn finish_stair_path(&mut self, level: Id) {
        let Tool::Stair(pts) = &mut self.tool else { return };
        if pts.len() < 2 {
            return;
        }
        let pts = std::mem::take(pts);
        let m = std::sync::Arc::clone(&self.session.model);
        match self.flight(&m, level, &pts, false) {
            Ok((e, _)) => {
                let mut params = serde_json::to_value(&e).unwrap_or_default();
                params["railings"] = json!(self.railings);
                self.run("stair", params);
            }
            Err(e) => self.status = Status { text: e, error: true },
        }
        self.stair_kinds.clear();
    }

    /// The Stair tool's Enter while it draws by hand: the stair of the risers clicked.
    pub(crate) fn finish_stair_sketch(&mut self, level: Id) {
        let Tool::Stair(pts) = &mut self.tool else { return };
        let pts = std::mem::take(pts);
        let m = std::sync::Arc::clone(&self.session.model);
        match self.flight(&m, level, &pts, false) {
            Ok((e, _)) => {
                let mut params = serde_json::to_value(&e).unwrap_or_default();
                params["railings"] = json!(false);
                self.run("stair", params);
            }
            Err(e) => self.status = Status { text: e, error: true },
        }
    }

    /// The Railing tool's Enter: a railing along the path clicked, on the plan's level.
    pub(crate) fn finish_railing(&mut self, level: Id) {
        let Tool::Railing(path) = &mut self.tool else { return };
        let path = std::mem::take(path);
        if path.len() >= 2 {
            let mut p = json!({"path": path.iter().map(|q| point(*q)).collect::<Vec<_>>(), "level": level});
            if let Some(t) = self.types.get("railing") {
                p["type"] = json!(t);
            }
            self.run("railing", p);
        }
        self.canvas.guides_reset();
    }

    /// The Detail Line tool's next point. A line a click, as walls are: each click after the first makes a line from the
    /// one before, and with Chain goes on from there until back on the first point. With Polyline, the points gather into
    /// one line, closed when back on the first, else finished with Enter.
    pub(crate) fn place_detail_line(&mut self, view: Id, p: P2) {
        if !matches!(self.shape(), draw::Shape::Line | draw::Shape::Polyline) {
            if let Some(made) = self.shape_click(p) {
                self.make_detail_lines(view, &made);
            }
            return;
        }
        let polyline = self.one_line();
        let Tool::DetailLine(path) = &mut self.tool else { return };
        let (Some(first), Some(last)) = (path.first().copied(), path.last().copied()) else {
            path.push(p);
            return;
        };
        // The last point clicked again ends the chain, or makes the polyline, as Enter does.
        if last.dist(p) <= TOL {
            if path.len() >= 2 {
                self.finish_detail_line(view);
            } else {
                path.clear();
                self.canvas.guides_reset();
            }
            return;
        }
        if polyline {
            if path.len() >= 2 && first.dist(p) <= TOL {
                self.finish_detail_line_closed(view, true);
            } else {
                path.push(p);
            }
            return;
        }
        if self.options_refused() {
            return;
        }
        // Beside the points clicked, by the Options Bar's Offset.
        let line = draw::offset_line(last, p, self.draw_options().offset);
        let mut params = json!({"start": point(line[0]), "end": point(line[1]), "view": view});
        self.line_extras(&mut params);
        if self.run("detail_line", params).is_some() {
            let Tool::DetailLine(path) = &mut self.tool else { return };
            if !self.line_chain || first.dist(p) <= TOL {
                path.clear();
            } else {
                path.push(p);
            }
        }
    }

    /// Backspace in a wall or detail line chain: take the last point back, and the segment built to it, so the chain goes
    /// on from the point before. A detail line made only when its chain ends has no segment to undo.
    pub(crate) fn undo_chain_point(&mut self) -> bool {
        if !self.typed_length.is_empty() || !self.drawing.other.is_empty() {
            return false;
        }
        // Only a Line builds a segment a click: an arc, a spline or a polyline keeps its points until the shape is made.
        let (points, built) = match &self.tool {
            Tool::Wall(chain) => (chain.len(), self.shape() == draw::Shape::Line && chain.len() >= 2),
            Tool::DetailLine(path) => (path.len(), self.shape() == draw::Shape::Line && !self.one_line() && path.len() >= 2),
            _ => return false,
        };
        if points == 0 {
            return false;
        }
        // A chain is normally the last thing that changed the model: a click that built no segment pushes no point. Undo
        // first, so a failed undo leaves the chain as it was.
        if built {
            let start_edge = self.canvas.start_edge;
            if self.run("undo", json!({})).is_none() {
                return true;
            }
            // The undo clears the drawing's marks, as they may name what it took away; the wall the chain started on is not
            // one of them, so its line stays the chain's guide.
            self.canvas.start_edge = start_edge;
        }
        let left = match &mut self.tool {
            Tool::Wall(chain) => {
                chain.pop();
                chain.len()
            }
            Tool::DetailLine(path) => {
                path.pop();
                path.len()
            }
            _ => return false,
        };
        if left == 0 {
            self.canvas.start_edge = None;
            self.canvas.wall_face = None;
        }
        true
    }

    /// The Detail Line tool's Enter: with Polyline, a detail line through the points clicked, in the plan of `view`;
    /// else the chain ends, its lines made as it went.
    pub(crate) fn finish_detail_line(&mut self, view: Id) {
        if self.one_line() {
            self.finish_detail_line_closed(view, false);
        } else if self.shape().open_ended() {
            if let Some(made) = self.finish_shape() {
                self.make_detail_lines(view, &made);
            }
        } else if let Tool::DetailLine(path) = &mut self.tool {
            path.clear();
        }
        self.canvas.guides_reset();
    }

    /// A detail line through the points clicked, round to the first again where `closed`, in the Options Bar's line
    /// style; fewer than two points make none.
    pub(super) fn finish_detail_line_closed(&mut self, view: Id, closed: bool) {
        let Tool::DetailLine(path) = &mut self.tool else { return };
        let path = std::mem::take(path);
        if path.len() < 2 {
            return;
        }
        let mut p = json!({"points": path.iter().map(|q| point(*q)).collect::<Vec<_>>(), "view": view, "closed": closed});
        self.line_extras(&mut p);
        self.run("detail_line", p);
    }

    /// The Mass tool's Enter, or its first corner clicked again: a mass over the footprint clicked, on the plan's level,
    /// up to the Options Bar's top. Fewer than three corners make none.
    pub(crate) fn finish_mass(&mut self, level: Id) {
        let Tool::Mass(path) = &mut self.tool else { return };
        let path = std::mem::take(path);
        if path.len() < 3 {
            return;
        }
        match top_params(&self.session.model, level, self.mass_top, &self.mass_height) {
            Ok(mut q) => {
                q["boundary"] = json!(path.iter().map(|p| point(*p)).collect::<Vec<_>>());
                q["level"] = json!(level);
                self.run("mass", q);
            }
            Err(e) => self.status = Status { text: tf("mass: {}", &[&e]), error: true },
        }
        self.canvas.guides_reset();
    }

    /// The Text tool's click: a note saying what the Options Bar says, its top left at `at` in
    /// view `view` (a plan's level, a section, an elevation or a sheet).
    pub(crate) fn write_note(&mut self, view: Id, at: P2) {
        // With Leader, the first click is the point the leader reaches, the next where the note goes.
        let leader = match self.note_arrow.take() {
            Some((v, arrow)) if self.note_leader && v == view => Some(arrow),
            _ if self.note_leader => {
                self.note_arrow = Some((view, at));
                self.status = Status { text: t("Click where the note goes: its top left corner.").into(), error: false };
                return;
            }
            _ => None,
        };
        // Typed in the Options Bar, it goes straight there; else it is written on the canvas.
        if self.note_text.trim().is_empty() {
            self.start_note(view, at);
            if let Some(e) = &mut self.note_edit {
                e.note.leader = leader;
            }
            return;
        }
        // `\n` typed in the bar breaks the line.
        let text = self.note_text.replace("\\n", "\n");
        let mut p = json!({"text": text, "at": point(at), "view": view});
        if let Some(arrow) = leader {
            p["leader"] = point(arrow);
            p["leader_kind"] = json!(self.note_leader_kind.name());
        }
        self.run("text", p);
    }

    /// Rotate the selection about `centre` by `angle` degrees, counter-clockwise; with Copy, a
    /// turned copy.
    pub(crate) fn turn(&mut self, centre: P2, angle: f64) {
        let p = json!({"ids": self.selection, "about": point(centre), "angle": angle, "copy": self.rotate_copy});
        let made = self.run("rotate", p);
        self.edited(made, self.rotate_copy);
    }

    /// Turn the selection about `centre` and stay in Rotate, as Space stepping a viewport on its sheet does.
    pub(crate) fn turn_keep(&mut self, centre: P2, angle: f64) {
        let p = json!({"ids": self.selection, "about": point(centre), "angle": angle});
        let _ = self.run("rotate", p);
    }

    /// Mirror the selection across the line through `a` and `b`; with Copy (Revit's default), a
    /// mirrored copy.
    pub(crate) fn reflect(&mut self, (a, b): (P2, P2)) {
        if a.dist(b) > TOL {
            let made = self.run("mirror", json!({"ids": self.selection, "axis": [point(a), point(b)], "copy": self.mirror_copy}));
            self.edited(made, self.mirror_copy);
        }
    }

    /// After Rotate or Mirror: back to Modify, with the copies selected when there are copies.
    pub(super) fn edited(&mut self, made: Option<Value>, copied: bool) {
        let Some(made) = made else { return };
        if copied {
            self.selection = made["ids"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
        }
        self.tool = Tool::Modify;
    }

    /// Align's second pick: turn and move the element so its picked line lies on the reference.
    /// Its padlock is offered then, on the line where it went.
    pub(super) fn align(&mut self, reference: (P2, P2), id: Id, line: (P2, P2)) {
        let to = match self.drawing.align_reference {
            Some(draw::Picked::Element(r)) => Some(r),
            _ => None,
        };
        if let Some(made) = self
            .run("align", json!({"id": id, "reference": [point(reference.0), point(reference.1)], "line": [point(line.0), point(line.1)]}))
        {
            self.tool = Tool::Align(None);
            self.drawing.align_reference = None;
            let at = |k: usize| made["line"][k].as_array().and_then(|q| Some(P2(q.first()?.as_f64()?, q.get(1)?.as_f64()?)));
            self.drawing.align_lock = at(0).zip(at(1)).map(|line| draw::AlignLock { id, to, reference, line });
        }
    }

    /// Align on a pattern: element `id`'s pattern moved across so its `line` lies on `reference`. The core says where the
    /// pattern then starts (`Model::align_pattern`); the window only sends that through `modify`.
    pub(super) fn align_pattern(&mut self, m: &Model, reference: (P2, P2), id: Id, line: (P2, P2)) {
        match m.align_pattern(id, reference, line) {
            Ok(to) => {
                if self.run("modify", json!({"id": id, "pattern_origin": point(to)})).is_some() {
                    self.tool = Tool::Align(None);
                    self.drawing.align_reference = None;
                }
            }
            Err(e) => self.status = Status { text: t(&e).into(), error: true },
        }
    }

    /// Where Offset takes wall `id` for the cursor at `p`: across it, toward `p`, by the Options
    /// Bar's distance.
    pub(super) fn offset_by(&mut self, m: &Model, id: Id, p: P2) -> Option<P2> {
        let w = m.wall(id)?;
        if w.arc != 0.0 {
            self.status = Status { text: t("offset: it offsets straight walls").into(), error: true };
            return None;
        }
        let Some(d) = m.units.parse(&self.offset).filter(|d| *d > 0.0) else {
            self.status = Status { text: tf("offset: `{}` is not a distance", &[&self.offset]), error: true };
            return None;
        };
        let n = (w.end - w.start).unit().perp();
        Some(micron(n * if (p - w.start).dot(n) >= 0.0 { d } else { -d }))
    }

    /// The tool's next point: of a wall chain, a grid's ends, a move's or a copy's base point and
    /// destination.
    pub(crate) fn place(&mut self, level: Id, p: P2) {
        // A shape other than a line: its points, then the walls along what they make.
        if matches!(self.tool, Tool::Wall(_)) && self.shape() != draw::Shape::Line {
            if matches!(self.shape(), draw::Shape::PickLines | draw::Shape::PickFaces) {
                return;
            }
            if let Some(made) = self.shape_click(p) {
                self.make_walls(level, &made);
            }
            return;
        }
        if matches!(self.tool, Tool::Run(..)) {
            return self.place_run(level, p);
        }
        if matches!(self.tool, Tool::Member(_)) {
            return self.place_member(p);
        }
        // In the plan on screen, a plan view's own rather than its level's.
        if matches!(self.tool, Tool::DetailLine(_)) {
            return self.place_detail_line(self.plan_key().unwrap_or(level), p);
        }
        match &mut self.tool {
            // A line: each click after the first builds the wall from the one before it.
            Tool::Wall(chain) => match (chain.first().copied(), chain.last().copied()) {
                (Some(first), Some(last)) if last.dist(p) > TOL => {
                    if self.options_refused() {
                        return;
                    }
                    // A Fixed Grid ends the wall at its pattern's nearest length, and the chain goes on from there.
                    let fixed = self.drawing_fixed_curtain().cloned();
                    let p = self.fixed_end(fixed.as_ref(), last, p);
                    if self.build_walls(level, &draw::offset_line(last, p, self.draw_options().offset), false, 0.0) {
                        let Tool::Wall(chain) = &mut self.tool else { return };
                        // Back on its start, the chain closes; without Chain, every wall stands alone.
                        if !self.chain || first.dist(p) <= TOL {
                            chain.clear();
                            self.canvas.guides_reset();
                        } else {
                            chain.push(p);
                        }
                    }
                }
                // The last point clicked again ends the chain, as Escape does: what was built stays.
                (Some(_), _) => self.finish_wall(),
                (None, _) => {
                    chain.push(p);
                    // A chain whose first point the snap put on a wall — one of its faces or its centre line — draws with
                    // that line's direction and extension for as long as it runs.
                    if self.canvas.start_edge.is_none() {
                        self.canvas.start_edge = crate::guide_refs::wall_edge_at(&self.session.model, level, p, TOL);
                    }
                }
            },
            // Each click past the first a line from the one before, the chain going on from there.
            Tool::RoomSeparator(start) => match start.take() {
                // The last point clicked again ends the chain: the next click is a new line's start.
                Some(a) if a.dist(p) <= TOL => {}
                Some(a) => {
                    self.run("room_separator", json!({"points": [point(a), point(p)], "level": level}));
                    if let Tool::RoomSeparator(start) = &mut self.tool {
                        *start = Some(p);
                    }
                }
                None => *start = Some(p),
            },
            Tool::Grid(start) => match start.take() {
                None => *start = Some(p),
                Some(a) if a.dist(p) > TOL => {
                    let mut params = json!({"start": point(a), "end": point(p)});
                    if let Some(type_name) = self.grid_type_for() {
                        params["type"] = json!(type_name);
                    }
                    self.run("grid", params);
                }
                Some(a) => *start = Some(a),
            },
            // An upright plane through the two points, on the plan's level.
            Tool::ReferencePlane(start) => match start.take() {
                None => *start = Some(p),
                Some(a) if a.dist(p) > TOL => {
                    self.run("reference_plane", json!({"start": point(a), "end": point(p), "level": level}));
                }
                Some(a) => *start = Some(a),
            },
            Tool::Section(start) => match start.take() {
                None => *start = Some(p),
                Some(a) if a.dist(p) > TOL => {
                    self.run("section", json!({"start": point(a), "end": point(p)}));
                }
                Some(a) => *start = Some(a),
            },
            Tool::Camera(start) => match start.take() {
                None => *start = Some(p),
                Some(a) if a.dist(p) > TOL => {
                    // The eye stands at the first point, the camera looks at the second: the Options Bar's heights over the
                    // plan's level, and its lens.
                    let z0 = self.session.model.elevation(level);
                    let eye = z0 + self.units.parse(&self.camera_eye_height).unwrap_or(1600.0);
                    let target = z0 + self.units.parse(&self.camera_target_height).unwrap_or(1200.0);
                    let lens = self.camera_lens.trim().parse::<f64>().unwrap_or(35.0);
                    let params = json!({"eye": [a.0, a.1, eye], "target": [p.0, p.1, target], "lens": lens});
                    if let Some(made) = self.run("camera", params) {
                        self.open_3d(made["id"].as_u64());
                    }
                }
                Some(a) => *start = Some(a),
            },
            Tool::Move(base) | Tool::Copy(base) => match base.take() {
                None => *base = Some(p),
                Some(from) => self.shift_selection(from, p),
            },
            _ => {}
        }
    }

    /// The Move and Copy tools' second point: the selection moved or copied by `to - from`. A copy
    /// is selected afterwards; with Multiple, the tool goes on copying from the same base point.
    pub(crate) fn shift_selection(&mut self, from: P2, to: P2) {
        if self.curtain_grid_moving().is_some() {
            self.move_grid_on_plan(from, to);
            return;
        }
        let copy = matches!(self.tool, Tool::Copy(_));
        let again = if copy { Tool::Copy(Some(from)) } else { Tool::Move(Some(from)) };
        if from.dist(to) <= TOL {
            self.tool = again;
            return;
        }
        if !copy && self.move_point(to - from) {
            self.tool = Tool::Modify;
            return;
        }
        let params = json!({"ids": self.selection, "by": point(to - from)});
        match self.run(if copy { "copy" } else { "move" }, params) {
            None => self.tool = again,
            Some(_) if copy && self.multiple => self.tool = again,
            Some(made) => {
                if copy {
                    self.selection = made["ids"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
                }
                self.tool = Tool::Modify;
            }
        }
    }

    /// The typed length, from the tool's base point toward the cursor: along the guide the cursor
    /// snapped to, else onto the nearest snap angle when close. Enter while a length is typed.
    pub(crate) fn place_typed(&mut self, level: Id) {
        if self.filleting() {
            self.fillet_typed();
            return;
        }
        let Some(cursor) = self.canvas.cursor else { return };
        let at = self.canvas.found.get().map_or(cursor, |f| f.at);
        if self.place_numbers(level, at) {
            return;
        }
        let Some(_) = self.base() else { return };
        // What is typed must read as a length and an angle before it places; the preview shows what it can. Either way the
        // numbers were for this point, so Enter takes them.
        let (len, ang) = (self.typed_texts().0.to_string(), self.typed_texts().1.to_string());
        let points = self.points().cloned().unwrap_or_default();
        let end = self.typed_end(&points, at);
        self.clear_typed();
        if !len.is_empty() && self.session.model.units.parse(&len).is_none_or(|l| !(l.is_finite() && l > 0.0 && l <= MAX_COORD)) {
            self.status = Status { text: tf("`{}` is not a length", &[&len]), error: true };
            return;
        }
        if !ang.is_empty() && parse_angle(&ang).is_none() {
            self.status = Status { text: tf("`{}` is not an angle", &[&ang]), error: true };
            return;
        }
        self.put(level, micron(end));
    }

    /// What is typed for the length and for the angle, whichever field `Tab` is on.
    pub(crate) fn typed_texts(&self) -> (&str, &str) {
        if self.drawing.field == 1 {
            (self.drawing.other.trim(), self.typed_length.trim())
        } else {
            (self.typed_length.trim(), self.drawing.other.trim())
        }
    }

    /// The next point the reading's numbers put it at: a shape's own numbers through `draw::typed`, a line's or a wall's
    /// through the typed length along the typed angle (else the pointer's). `cursor` is the pointer's snapped point, so
    /// the direction is the snap's and the numbers only ever narrow it. What the preview draws, what `Enter` places and
    /// what a click places is this one answer. A typed angle not seen before is recorded here with the pointer it was typed
    /// at, for [`BimApp::angle_swept`].
    pub(crate) fn typed_end(&self, points: &[P2], cursor: P2) -> P2 {
        let (len, ang) = self.typed_texts();
        // Nothing typed is the pointer's own point, exactly: the lock changes nothing until a number is in hand.
        if len.is_empty() && ang.is_empty() {
            return cursor;
        }
        let shape = self.shape();
        let names = bimcraft_core::draw::numbers(shape, points.len());
        if !names.is_empty() {
            let values: Vec<Option<f64>> = names
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let text = if i == self.drawing.field.min(1) { &self.typed_length } else { &self.drawing.other };
                    self.number_value(name, text)
                })
                .collect();
            return bimcraft_core::draw::typed(shape, points, cursor, &values).unwrap_or(cursor);
        }
        let Some(base) = self.base() else { return cursor };
        let toward = match parse_angle(ang) {
            // The four directions the number names are offered, mirrored across the axes (60 is also -60, 120 and -120),
            // and the pointer's nearest wins — but only once the pointer has left the spot the number was typed at, so
            // `120` Enter is 120 and not the mirror nearest where the mouse happened to stop.
            Some(a) if self.angle_swept(ang, base) => mirrored_angle(a, cursor - base),
            Some(a) => bearing(a),
            None if ang.is_empty() => {
                let d = cursor - base;
                if d.length() <= TOL {
                    return cursor;
                }
                d.unit()
            }
            None => return cursor,
        };
        let len = match (len.is_empty(), self.session.model.units.parse(len)) {
            // The pointer's reach along the ray. Before it is swept the pointer may be behind the typed ray, and the reach
            // is still a length along it; after, the mirror is the ray nearest the pointer, so the reach is positive.
            (true, _) => (cursor - base).dot(toward).abs(),
            (false, Some(l)) => l,
            (false, None) => return cursor,
        };
        if len.is_finite() && (0.0..=MAX_COORD).contains(&len) { base + toward * len } else { cursor }
    }

    /// Whether the pointer has moved off the spot a typed angle was typed at: until it has, the number is the direction;
    /// after, the angle mirrors into the quadrant the pointer is in. A number, or a chain, seen for the first time is
    /// recorded here, so the same angle typed again later starts as typed too.
    pub(super) fn angle_swept(&self, ang: &str, base: P2) -> bool {
        let now = self.canvas.pointer.get();
        let mut seen = self.canvas.typed_angle.borrow_mut();
        match seen.as_ref() {
            Some((text, at, pointer)) if text == ang && *at == base => now.is_some_and(|p| p.distance(*pointer) > 4.0),
            _ => {
                if let Some(p) = now {
                    *seen = Some((ang.to_string(), base, p));
                }
                false
            }
        }
    }

    /// A shape's number as typed: an angle in degrees, else a length in the project's units.
    pub(super) fn number_value(&self, name: &str, text: &str) -> Option<f64> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let value = if name == "Angle" { parse_angle(text) } else { self.session.model.units.parse(text) };
        value.filter(|v| v.is_finite() && *v > 0.0 && *v <= MAX_COORD)
    }

    /// End the wall chain, its walls built as it went: the tool's Enter. An arc not finished yet
    /// is dropped.
    pub(crate) fn finish_wall(&mut self) {
        if let Tool::Wall(chain) = &mut self.tool {
            chain.clear();
        }
        self.canvas.guides_reset();
    }

    /// Walls along `points`, each turning `arc` degrees, as the Options Bar says: their type,
    /// their top, the line they stand on. Whether they were made.
    pub(super) fn build_walls(&mut self, level: Id, points: &[P2], closed: bool, arc: f64) -> bool {
        match self.wall_params(level, points, closed, arc) {
            Some(p) => self.run("wall", p).is_some(),
            None => false,
        }
    }

    /// The Wall tool's params for walls through `points`: the type and the Options Bar's location line and height.
    pub(crate) fn wall_params(&mut self, level: Id, points: &[P2], closed: bool, arc: f64) -> Option<Value> {
        let mut p = json!({
            "points": points.iter().map(|q| point(*q)).collect::<Vec<_>>(), "level": level, "closed": closed,
            "arc": arc, "location": self.wall_location.name(),
        });
        if let Some(t) = self.types.get("wall") {
            p["type"] = json!(t);
            // A curtain wall stands on its exterior or interior face: the command puts it on one unless one is asked for.
            let curtain = self.session.model.types.wall.get(t).is_some_and(|w| w.curtain.is_some());
            if curtain
                && !matches!(
                    self.wall_location,
                    bimcraft_core::model::Location::ExteriorFinish | bimcraft_core::model::Location::InteriorFinish
                )
            {
                p.as_object_mut().map(|o| o.remove("location"));
            }
        }
        // Drawn in the 3D view, on the face their base stands on.
        if let Some(offset) = self.orbit.wall_base {
            p["base_offset"] = json!(offset);
        }
        // The Options Bar's Height: up to a level, or unconnected at a height.
        match top_params(&self.session.model, level, self.wall_top, &self.wall_height) {
            Ok(Value::Object(top)) => p.as_object_mut().into_iter().for_each(|p| p.extend(top.clone())),
            Ok(_) => {}
            Err(e) => {
                self.status = Status { text: tf("wall: {}", &[&e]), error: true };
                return None;
            }
        }
        Some(p)
    }

    /// The section or elevation selected alone, with Modify: the one whose extent a plan shows, with its grips. With it,
    /// whether it is an elevation.
    pub(super) fn view_gripped(&self) -> Option<(Id, Section, bool)> {
        match (self.selection.as_slice(), &self.tool) {
            (&[id], Tool::Modify) => match self.session.model.elements.get(id)? {
                Element::Section(v) => Some((id, v.clone(), false)),
                Element::Elevation(v) => Some((id, v.clone(), true)),
                _ => None,
            },
            _ => None,
        }
    }

    /// A drag from a grip of the selected section or elevation moves that part: an end of its line along it (while the
    /// view is cropped), its far clip to and from it; from an elevation's line, the line the way it looks, its mark staying.
    /// On release, `move` with the part as its `end`.
    pub(super) fn view_grip_drag(&mut self, ui: &Ui, response: &Response, rect: Rect, view: &View) {
        use bimcraft_core::elevation::{self, Part};
        let Some((id, v, is_elevation)) = self.view_gripped() else {
            self.canvas.view_grip = None;
            return;
        };
        let at = |p: P2| pos(rect.min, view.px(p));
        if response.drag_started_by(PointerButton::Primary)
            && self.canvas.crop_drag.is_none()
            && self.canvas.callout_drag.is_none()
            && self.canvas.callout_mark_drag.is_none()
            && let Some(o) = ui.input(|i| i.pointer.press_origin())
        {
            let near = |p: P2| at(p).distance(o);
            let from = view.mm((o.x - rect.min.x, o.y - rect.min.y));
            let grip = elevation::grips(&v).into_iter().filter(|(_, p)| near(*p) <= 9.0).min_by(|a, b| near(a.1).total_cmp(&near(b.1)));
            // An elevation's line is taken anywhere along it, off its mark.
            let on_line = || {
                let (a, b) = (at(v.start), at(v.end));
                let (ab, ao) = (b - a, o - a);
                let t = (ao.dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
                is_elevation && (a + ab * t).distance(o) <= 5.0 && near(elevation::mark(&v)) > 18.0
            };
            if let Some((part, _)) = grip {
                self.canvas.view_grip = Some((id, part, from));
            } else if on_line() {
                self.canvas.view_grip = Some((id, Part::Line, from));
            }
        }
        let Some((held, part, from)) = self.canvas.view_grip else { return };
        if held != id {
            self.canvas.view_grip = None;
            return;
        }
        if response.drag_stopped() {
            self.canvas.view_grip = None;
            if !self.canvas.quick()
                && let Some(q) = ui.input(|i| i.pointer.latest_pos())
            {
                let by = view.mm((q.x - rect.min.x, q.y - rect.min.y)) - from;
                if by.length() > 1e-6 {
                    self.run("move", json!({"ids": [id], "by": point(by), "end": part.name()}));
                }
            }
        }
    }

    /// The selected section's or elevation's extent in plan, as Revit shows it: the line the view starts at; with a far
    /// clip, the line it sees as far as and the sides between them; a round grip at each end of the line while the view
    /// is cropped, and a pair of arrows on the far clip. A part being dragged shows where it would come to.
    pub(super) fn view_extent_overlay(&self, ui: &Ui, m: &Model, view: &View, rect: Rect) {
        use bimcraft_core::elevation;
        let Some((id, v, is_elevation)) = self.view_gripped() else { return };
        if m.section(id).is_none() {
            return;
        }
        let v = match (self.canvas.view_grip, ui.input(|i| i.pointer.latest_pos())) {
            (Some((held, part, from)), Some(q)) if held == id => {
                let by = view.mm((q.x - rect.min.x, q.y - rect.min.y)) - from;
                elevation::dragged(&v, is_elevation, part, by).unwrap_or(v)
            }
            _ => v,
        };
        let p = ui.painter_at(rect);
        let at = |q: P2| pos(rect.min, view.px(q));
        let blue = canvas_pal().accent;
        let (a, b) = (at(v.start), at(v.end));
        // The line it starts at: long dashes with a dot between, as a cut line is drawn.
        p.extend(Shape::dashed_line_with_offset(&[a, b], Stroke::new(1.5, blue), &[12.0, 2.0], &[4.0, 4.0], 0.0));
        if let Some((fa, fb)) = elevation::far(&v) {
            let faint = Stroke::new(1.0, blue.gamma_multiply(0.7));
            p.extend(Shape::dashed_line(&[a, at(fa), at(fb), b], faint, 5.0, 4.0));
        }
        // The near clip, when it is past the line: the band the view sees starts there.
        if let Some((na, nb)) = elevation::near(&v) {
            let fainter = Stroke::new(1.0, blue.gamma_multiply(0.45));
            p.extend(Shape::dashed_line(&[a, at(na), at(nb), b], fainter, 3.0, 4.0));
        }
        for (part, g) in elevation::grips(&v) {
            let c = at(g);
            if part == elevation::Part::Far {
                // Two arrows, to and from the view's line.
                let l = v.looking();
                let (n, t) = (vec2(l.0 as f32, -l.1 as f32), vec2(-l.1 as f32, -l.0 as f32));
                for k in [1.0, -1.0] {
                    let tip = c + n * (9.0 * k);
                    let base = c + n * (1.5 * k);
                    p.add(Shape::convex_polygon(vec![tip, base + t * 4.5, base - t * 4.5], blue, Stroke::new(1.0, pal().surface)));
                }
            } else {
                p.circle(c, 4.5, blue.gamma_multiply(0.75), Stroke::new(1.0, blue));
            }
        }
    }
}
