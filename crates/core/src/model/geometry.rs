#[allow(unused_imports)]
use super::*;

impl Model {
    /// Where a new tag of door or window `host` goes from its centre: beside the wall, 400 mm
    /// past its face, on the side the door doesn't swing to, or the window faces (its wall's
    /// exterior, unless flipped).
    pub fn tag_offset(&self, host: impl Key) -> P2 {
        let (Some(e @ (Element::Door(o) | Element::Window(o))), Some(w)) = (self.elements.get(host), self.wall_of(host)) else {
            // Anything else: a little up and to the right of the point the tag names.
            return if self.anchor(host).is_some() { P2(400.0, 400.0) } else { P2(0.0, 0.0) };
        };
        let (ext, int) = walls::faces(self, w);
        let outside = o.flip_facing == matches!(e, Element::Door(_));
        let p = walls::Axis::of(w).tangent(o.offset).perp() * if outside { ext + 400.0 } else { int - 400.0 };
        // `+ 0.0`: no `-0` in files.
        P2(p.0 + 0.0, p.1 + 0.0)
    }

    pub(super) fn wall_of(&self, opening: impl Key) -> Option<&Wall> {
        match self.elements.get(opening) {
            Some(Element::Door(o) | Element::Window(o)) => self.wall(o.host),
            _ => None,
        }
    }

    /// What a tag shows: the field of its host it names (as a schedule shows it, in the project's units), `?` while that has no
    /// value (a door's mark before it has one).
    pub fn tag_text(&self, t: &Tag) -> String {
        self.tag_text_with(t, &crate::rooms::Rooms::new(self))
    }

    /// [`Model::tag_text`], a room's boundary found among `rooms`.
    pub fn tag_text_with(&self, t: &Tag, rooms: &crate::rooms::Rooms) -> String {
        let field = t.label.clone().or_else(|| self.elements.get(t.host).map(|e| Tag::usual(e.category()).to_string()));
        field
            .and_then(|f| crate::schedule::field_text_with(self, t.host, &f, rooms))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "?".into())
    }

    /// The line of column `e` that `face` names: its centre line along its angle, the line across
    /// it, its left and right faces, or its start and end caps.
    pub(super) fn column_reference_line(&self, e: &Element, face: Face, id: Guid) -> Result<Line, String> {
        let (Some(c), Some(t)) = (e.column(), self.column_type(e)) else {
            return Err(format!("{} {} has no type to measure", e.category(), id));
        };
        let (u, w, d) = (heading(c.angle), t.width / 2.0, t.depth / 2.0);
        let v = u.perp();
        if t.round {
            return match face {
                Face::Centre => Ok((c.at - u * w, c.at + u * w)),
                Face::Across => Ok((c.at - v * d, c.at + v * d)),
                _ => Err(format!("round {} {} has no faces; measure to its centre lines", e.category(), id)),
            };
        }
        Ok(match face {
            Face::Centre => (c.at - u * w, c.at + u * w),
            Face::Across => (c.at - v * d, c.at + v * d),
            Face::Left => (c.at + v * d - u * w, c.at + v * d + u * w),
            Face::Right => (c.at - v * d - u * w, c.at - v * d + u * w),
            Face::Start => (c.at - u * w - v * d, c.at - u * w + v * d),
            Face::End => (c.at + u * w - v * d, c.at + u * w + v * d),
            Face::Edge(_) | Face::Plane(_) | Face::Top | Face::Bottom => {
                return Err(format!("column {id} has no numbered edges or reference planes; measure to its centre lines or faces"));
            }
        })
    }

    /// Where link `link` (this project's element) stands: its model as it was loaded, and the map from that model's plan to
    /// this project's, turned and moved as the views draw it ([`crate::link::placement`]). A link that isn't loaded, or that
    /// is no link, gives why.
    pub fn link_map(&self, link: Guid) -> Result<(&Model, impl Fn(P2) -> P2 + use<>), String> {
        let Some(Element::Link(l)) = self.elements.get(link) else { return Err(format!("{link} isn't a link of this project")) };
        let other = self.loaded.get(&l.path).ok_or_else(|| format!("link {} isn't loaded", l.name))?;
        let (at, angle, _) = crate::link::placement(self, l, other);
        let (sin, cos) = angle.to_radians().sin_cos();
        Ok((other.as_ref(), move |p: P2| P2(p.0 * cos - p.1 * sin + at.0, p.0 * sin + p.1 * cos + at.1)))
    }

    /// The line `r` measures to, or why there is none. A straight wall's lines reach as far as its
    /// plan outline does, past the ends it shares; its ends, a curved wall's too, and a door's or a
    /// window's centre and jambs, run across it from face to face. Its centre is its centre line,
    /// wherever its location line is.
    pub fn reference_line(&self, r: &Reference) -> Result<Line, String> {
        // A linked model's element: measured there, placed as the link stands.
        if let Some(link) = r.link {
            let (other, map) = self.link_map(link)?;
            let (a, b) = other.reference_line(&r.own()).map_err(|e| format!("in the linked model: {e}"))?;
            return Ok((map(a), map(b)));
        }
        match (self.elements.get(r.id), r.face) {
            (Some(Element::Stair(st)), Face::Edge(i)) => crate::stairs::reference_edges(self, st)
                .get(i as usize)
                .copied()
                .ok_or_else(|| format!("stair {} has no edge {i} any more: it was changed; measure to it again", r.id)),
            (Some(Element::Stair(_)), _) => Err(format!("stair {}'s lines are its edges (`face`: {{\"edge\": n}})", r.id)),
            (_, Face::Edge(_)) => Err(format!("element {} has no numbered edges; only a stair does", r.id)),
            // A component's lines are its family's reference planes, placed where it stands.
            (Some(Element::Component(c)), face) => {
                self.component_reference_lines(c).into_iter().find(|(f, _)| *f == face).map(|(_, l)| l).ok_or_else(|| {
                    format!(
                        "component {} has no such {} in plan: measure to its centre lines (`centre`, `across`) or to a reference \
                         plane of its family that stands upright and is a reference",
                        r.id,
                        face.name()
                    )
                })
            }
            (Some(e), Face::Plane(_)) => Err(format!("{} {} has no reference planes; only a component does", e.category(), r.id)),
            (Some(Element::Grid(g)), Face::Centre) => Ok((g.start, g.end)),
            (Some(Element::Grid(_)), _) => Err(format!("grid {} has no faces; measure to its line", r.id)),
            (Some(e @ (Element::Column(_) | Element::StructuralColumn(_))), face) => self.column_reference_line(e, face, r.id),
            (Some(Element::Wall(w)), face) => {
                let axis = walls::Axis::of(w);
                let (ext, int) = walls::faces(self, w);
                let (a, b) = match axis.radius() {
                    Some(_) if !matches!(face, Face::Start | Face::End) => {
                        return Err(format!("wall {}'s faces are arcs; measure to its start or its end, or its radius", r.id));
                    }
                    Some(_) => (0.0, axis.length()),
                    None => {
                        let along: Vec<f64> = walls::outline(self, self.elements.id(r.id).unwrap_or_default())
                            .iter()
                            .map(|p| (*p - w.start).dot(axis.tangent(0.0)))
                            .collect();
                        (along.iter().copied().fold(0.0, f64::min), along.iter().copied().fold(axis.length(), f64::max))
                    }
                };
                Ok(match face {
                    Face::Centre => (axis.at(a, (ext + int) / 2.0), axis.at(b, (ext + int) / 2.0)),
                    Face::Left => (axis.at(a, ext), axis.at(b, ext)),
                    Face::Right => (axis.at(a, int), axis.at(b, int)),
                    Face::Start => (axis.at(a, int), axis.at(a, ext)),
                    Face::End => (axis.at(b, int), axis.at(b, ext)),
                    Face::Across | Face::Edge(_) | Face::Plane(_) | Face::Top | Face::Bottom => {
                        return Err(format!("wall {} has no across line; measure to its centre line, faces or ends", r.id));
                    }
                })
            }
            (Some(e @ (Element::Door(o) | Element::Window(o))), face) => {
                let what = format!("{} {}", e.category(), r.id);
                let (Some(w), Some(t)) = (self.wall(o.host), self.opening_type(e)) else {
                    return Err(format!("{what} has no wall or no type to measure"));
                };
                let (middle, _) = self.opening_middle(o);
                let along = match face {
                    Face::Centre => middle,
                    Face::Start => middle - t.width / 2.0,
                    Face::End => middle + t.width / 2.0,
                    Face::Left | Face::Right | Face::Across | Face::Edge(_) | Face::Plane(_) | Face::Top | Face::Bottom => {
                        return Err(format!("{what} has a centre and two jambs, start and end; measure to one of those"));
                    }
                };
                let (axis, (ext, int)) = (walls::Axis::of(w), walls::faces(self, w));
                Ok((axis.at(along, int), axis.at(along, ext)))
            }
            // A straight detail line: its line, or a short line square to it at either end.
            (Some(Element::DetailLine(l)), face) => {
                if l.curve.kind() != "line" {
                    return Err(format!(
                        "detail line {} is a {}; dimensions measure to straight ones (and radial ones to circles and arcs)",
                        r.id,
                        l.curve.kind()
                    ));
                }
                let (a, b) = (l.curve.start(), l.curve.end());
                let n = (b - a).unit().perp() * 100.0;
                match face {
                    Face::Centre => Ok((a, b)),
                    Face::Start => Ok((a - n, a + n)),
                    Face::End => Ok((b - n, b + n)),
                    Face::Left | Face::Right | Face::Across | Face::Edge(_) | Face::Plane(_) | Face::Top | Face::Bottom => {
                        Err(format!("detail line {} has a line and two ends; measure to one of those", r.id))
                    }
                }
            }
            (Some(e), _) => Err(format!("{} {} isn't a wall, a door, a window, a column, a grid or a detail line", e.category(), r.id)),
            (None, _) => Err(format!("element {} doesn't exist", r.id)),
        }
    }

    /// The point a reference names: the end of its line it holds (`point`). A wall's centre line ends where its location
    /// line does, and a face where the wall's outline turns off it (a corner, mitred where walls join); a curved wall's
    /// faces are arcs, ending square to its ends; a detail line of any shape ends where it does.
    pub fn reference_point(&self, r: &Reference) -> Result<P2, String> {
        if let Some(link) = r.link {
            let (other, map) = self.link_map(link)?;
            return other.reference_point(&r.own()).map(map).map_err(|e| format!("in the linked model: {e}"));
        }
        let Some(end) = r.point else { return Err(format!("{} {} is measured to as a line", self.cat(r.id), self.shown(r.id))) };
        let pick = |(a, b): Line| if end == End::Start { a } else { b };
        match (self.elements.get(r.id), r.face) {
            (Some(Element::Wall(w)), face @ (Face::Centre | Face::Left | Face::Right)) => {
                let axis = walls::Axis::of(w);
                let (ext, int) = walls::faces(self, w);
                let off = match face {
                    Face::Left => ext,
                    Face::Right => int,
                    _ => (ext + int) / 2.0,
                };
                if face == Face::Centre || axis.radius().is_some() {
                    return Ok(pick((axis.at(0.0, off), axis.at(axis.length(), off))));
                }
                let (a, b) = self.reference_line(&Reference::line(r.id, face))?;
                let u = (b - a).unit();
                let on: Vec<f64> = walls::outline(self, self.elements.id(r.id).unwrap_or_default())
                    .iter()
                    .filter(|p| (**p - a).cross(u).abs() <= 1e-6)
                    .map(|p| (*p - a).dot(u))
                    .collect();
                let (lo, hi) = (on.iter().copied().fold(f64::INFINITY, f64::min), on.iter().copied().fold(f64::NEG_INFINITY, f64::max));
                if !(lo.is_finite() && hi.is_finite()) {
                    return Ok(pick((a, b)));
                }
                Ok(pick((a + u * lo, a + u * hi)))
            }
            (Some(Element::DetailLine(l)), Face::Centre) => Ok(pick((l.curve.start(), l.curve.end()))),
            _ => self.reference_line(&Reference::line(r.id, r.face)).map(pick),
        }
    }

    /// What a dimension measures to on `r`: its line, or, for a point, a line of no length there.
    pub fn reference_geometry(&self, r: &Reference) -> Result<Line, String> {
        match r.point {
            Some(_) => self.reference_point(r).map(|p| (p, p)),
            None => self.reference_line(r),
        }
    }

    /// The points dimensions measure to on element `id`: both ends of each of its reference lines (and of a detail
    /// line of any shape).
    pub fn reference_points(&self, id: impl Key) -> Vec<(Reference, P2)> {
        let id = self.guid(id);
        let faces: &[Face] = match self.elements.get(id) {
            Some(Element::Wall(_)) => &[Face::Centre, Face::Left, Face::Right],
            Some(Element::Column(_) | Element::StructuralColumn(_)) => &[Face::Centre, Face::Across, Face::Left, Face::Right],
            Some(Element::Door(_) | Element::Window(_)) => &[Face::Centre, Face::Start, Face::End],
            Some(Element::Grid(_) | Element::DetailLine(_)) => &[Face::Centre],
            _ => &[],
        };
        faces
            .iter()
            .flat_map(|&face| [End::Start, End::End].map(|point| Reference { id, face, point: Some(point), link: None }))
            .filter_map(|r| Some((r, self.reference_point(&r).ok()?)))
            .collect()
    }

    /// Of element `id`'s reference points, the one nearest `p`, and how far it is.
    pub fn endpoint_at(&self, id: impl Key, p: P2) -> Option<(Reference, f64)> {
        self.reference_points(id).into_iter().map(|(r, q)| (r, q.dist(p))).min_by(|x, y| x.1.total_cmp(&y.1))
    }

    /// The way an aligned or linear dimension measures, a unit vector: a linear one's `orient`; else square to its first
    /// line, or with only points, from its first point toward the next elsewhere. None while its points are in one place.
    pub fn measured_along(&self, d: &Dimension) -> Option<P2> {
        if let Some(o) = d.orient {
            return Some(o.along());
        }
        let geo: Vec<Line> = d.refs.iter().filter_map(|r| crate::drawing_plane::reference(self, d.view, r).ok()).collect();
        if let Some((a, b)) = geo.iter().find(|(a, b)| a.dist(*b) > 1e-9) {
            return Some((*b - *a).unit().perp());
        }
        let first = geo.first()?.0;
        geo.iter().map(|g| g.0).find(|p| p.dist(first) > 1e-6).map(|p| (p - first).unit())
    }

    /// The lines dimensions measure to on element `id`: a wall's centre line, faces and ends, a
    /// column's two centre lines and four faces, a door's or a window's centre and jambs, a grid's line.
    pub fn reference_lines(&self, id: impl Key) -> Vec<(Reference, Line)> {
        let id = self.guid(id);
        // A stair's edges in plan, each by its place.
        if let Some(Element::Stair(st)) = self.elements.get(id) {
            return crate::stairs::reference_edges(self, st)
                .into_iter()
                .enumerate()
                .map(|(i, l)| (Reference::line(id, Face::Edge(i as u32)), l))
                .collect();
        }
        // A component's: its family's reference planes where it stands.
        if let Some(Element::Component(c)) = self.elements.get(id) {
            return self.component_reference_lines(c).into_iter().map(|(face, l)| (Reference::line(id, face), l)).collect();
        }
        let faces: &[Face] = match self.elements.get(id) {
            Some(Element::Wall(_)) => &[Face::Centre, Face::Left, Face::Right, Face::Start, Face::End],
            Some(Element::Column(_) | Element::StructuralColumn(_)) => {
                &[Face::Centre, Face::Across, Face::Left, Face::Right, Face::Start, Face::End]
            }
            Some(Element::Door(_) | Element::Window(_)) => &[Face::Centre, Face::Start, Face::End],
            Some(Element::Grid(_)) => &[Face::Centre],
            Some(Element::DetailLine(_)) => &[Face::Centre, Face::Start, Face::End],
            _ => &[],
        };
        faces
            .iter()
            .filter_map(|&face| {
                let r = Reference::line(id, face);
                Some((r, self.reference_line(&r).ok()?))
            })
            .collect()
    }

    /// Of element `id`'s reference lines that `keep` takes, the one nearest `p`, and how far it is.
    pub fn reference_at(&self, id: impl Key, p: P2, keep: impl Fn(Line) -> bool) -> Option<(Reference, f64)> {
        self.reference_lines(id)
            .into_iter()
            .filter(|(_, l)| keep(*l))
            .map(|(r, (a, b))| (r, geom::dist_to_segment(p, a, b)))
            .min_by(|x, y| x.1.total_cmp(&y.1))
    }

    /// How far a point standing on `level` at `at` is from the nearest wall centre line or grid east, north, west and south
    /// of it (a straight wall the level's plan cuts, as far as it runs; a grid as far as it is drawn): the temporary
    /// dimensions of a column or a component. A line it stands on is no distance away, so the next one counts.
    pub fn clearances(&self, level: impl Key, at: P2) -> [Option<Clearance>; 4] {
        let lines = self.plan_lines(level);
        [P2(1.0, 0.0), P2(0.0, 1.0), P2(-1.0, 0.0), P2(0.0, -1.0)].map(|toward| nearest(&lines, at, toward))
    }

    /// How far straight wall `id`'s centre line stands from the nearest parallel wall centre line or grid to its left and to
    /// its right (counter-clockwise from the way it runs, and clockwise), measured square to it from its middle, as
    /// [`Model::clearances`] finds them on its level's plan: the temporary dimensions a selected wall moves by. None for a
    /// curved wall, or a side with no such line across from its middle.
    pub fn wall_clearances(&self, id: impl Key) -> [Option<Clearance>; 2] {
        let Some(w) = self.wall(id).filter(|w| w.arc == 0.0) else { return [None, None] };
        let (axis, (ext, int)) = (walls::Axis::of(w), walls::faces(self, w));
        let length = axis.length();
        if length <= TOL {
            return [None, None];
        }
        let middle = axis.at(length / 2.0, (ext + int) / 2.0);
        let u = (w.end - w.start) * (1.0 / w.start.dist(w.end));
        let me = self.guid(id);
        let lines: Vec<(Reference, Line)> = self
            .plan_lines(w.level)
            .into_iter()
            .filter(|(to, (a, b))| to.id != me && a.dist(*b) > TOL && u.cross((*b - *a) * (1.0 / a.dist(*b))).abs() < 1e-6)
            .collect();
        [P2(-u.1, u.0), P2(u.1, -u.0)].map(|toward| nearest(&lines, middle, toward))
    }

    /// The centre lines of the straight walls `level`'s plan cuts, and the grids, each as a reference to it: what temporary
    /// dimensions measure to.
    pub(super) fn plan_lines(&self, level: impl Key) -> Vec<(Reference, Line)> {
        self.elements
            .with_guids()
            .filter_map(|(_, id, e)| match e {
                Element::Grid(g) => Some((Reference::line(id, Face::Centre), (g.start, g.end))),
                Element::Wall(w) if self.straight_at(w, level) => {
                    let (axis, (ext, int)) = (walls::Axis::of(w), walls::faces(self, w));
                    let mid = (ext + int) / 2.0;
                    Some((Reference::line(id, Face::Centre), (axis.at(0.0, mid), axis.at(axis.length(), mid))))
                }
                _ => None,
            })
            .collect()
    }

    /// The stretch of its wall's location line a door or window stands in, as distances along it: from the nearest face,
    /// on either side of its middle, of a wall that meets its wall (crossing it, or joined to it from either side) on the
    /// plan of its wall's level, else from the wall's start and to its end. What its temporary dimensions measure to, as
    /// Revit's do to wall faces. None on a curved wall.
    pub fn opening_span(&self, o: &Opening) -> Option<(f64, f64)> {
        let host = self.wall(o.host).filter(|w| w.arc == 0.0)?;
        let axis = walls::Axis::of(host);
        let length = axis.length();
        if length <= TOL {
            return None;
        }
        let (a, b) = (axis.at(0.0, 0.0), axis.at(length, 0.0));
        let along = |p: P2| (p - a).dot(b - a) / length;
        // A wall joined to it ends at its location line or at one of its faces.
        let (ext, int) = walls::faces(self, host);
        let reach = ext.abs().max(int.abs()) + TOL;
        let hits: Vec<f64> = self
            .elements
            .with_guids()
            .filter_map(|(_, id, e)| match e {
                Element::Wall(w) if id != o.host && self.straight_at(w, host.level) => Some(w),
                _ => None,
            })
            .flat_map(|w| {
                let (axis, (ext, int)) = (walls::Axis::of(w), walls::faces(self, w));
                [ext, int].map(|off| (axis.at(0.0, off), axis.at(axis.length(), off)))
            })
            .filter_map(|(p, q)| {
                let hit = geom::line_intersection(a, b, p, q)?;
                (geom::dist_to_segment(hit, p, q) <= reach).then(|| along(hit))
            })
            .collect();
        let (middle, _) = self.opening_middle(o);
        let start = hits.iter().copied().filter(|&t| t < middle).fold(0.0, f64::max);
        let end = hits.iter().copied().filter(|&t| t > middle).fold(length, f64::min);
        Some((start, end))
    }

    /// The offset halfway along opening `o`'s stretch of wall (`opening_span`), when `o` stands within `near` mm of it:
    /// where a door or window snaps as it's placed or dragged.
    pub fn centred(&self, o: &Opening, near: f64) -> Option<f64> {
        let (start, end) = self.opening_span(o)?;
        let middle = (start + end) / 2.0;
        // Its opening's middle there, which its offset is from its family's origin (`opening_middle`).
        let (at, _) = self.opening_middle(o);
        ((at - middle).abs() <= near).then_some(middle + (o.offset - at))
    }

    /// The circle a radial dimension measures on `r`: a round column's centre and radius, or a
    /// curved wall's, of its centre line or one of its faces.
    pub fn reference_arc(&self, r: &Reference) -> Result<(P2, f64), String> {
        let what = "a radial dimension measures round columns and curved walls";
        if r.link.is_some() {
            return Err(format!("{what} of the project's own, not of a linked model"));
        }
        match self.elements.get(r.id) {
            Some(e) if e.column().is_some() => match (e.column(), self.column_type(e)) {
                (Some(c), Some(t)) if t.round => Ok((c.at, t.width / 2.0)),
                _ => Err(format!("{} {} isn't round; {what}", e.category(), r.id)),
            },
            Some(Element::Wall(w)) => {
                let (axis, (ext, int)) = (walls::Axis::of(w), walls::faces(self, w));
                let off = match r.face {
                    Face::Left => ext,
                    Face::Right => int,
                    _ => (ext + int) / 2.0,
                };
                let c = axis.centre().ok_or_else(|| format!("wall {} is straight; {what}", r.id))?;
                Ok((c, axis.at(0.0, off).dist(c)))
            }
            Some(Element::DetailLine(l)) => match &l.curve {
                crate::curves::Curve::Circle { centre, radius } => Ok((*centre, *radius)),
                c => c
                    .segments()
                    .first()
                    .filter(|_| c.kind() == "arc")
                    .and_then(|s| Some((s.centre()?, s.radius()?)))
                    .ok_or_else(|| format!("detail line {} is a {}; {what}, circles and arcs", r.id, c.kind())),
            },
            Some(e) => Err(format!("{} {} isn't round; {what}", e.category(), r.id)),
            None => Err(format!("element {} doesn't exist", r.id)),
        }
    }

    /// The arc an arc length dimension measures along on `r`: its centre, its radius, the angle its start lies at from the
    /// centre and how far it sweeps (radians, counter-clockwise positive). A curved wall's centre line or one of its faces,
    /// or a detail line that is an arc.
    pub fn reference_sweep(&self, r: &Reference) -> Result<(P2, f64, f64, f64), String> {
        let what = "an arc length dimension measures along curved walls and arcs";
        if r.link.is_some() {
            return Err(format!("{what} of the project's own, not of a linked model"));
        }
        match self.elements.get(r.id) {
            Some(Element::Wall(w)) => {
                let axis = walls::Axis::of(w);
                let Some((c, radius, a0, sweep)) = axis.arc() else { return Err(format!("wall {} is straight; {what}", r.id)) };
                let (ext, int) = walls::faces(self, w);
                let off = match r.face {
                    Face::Left => ext,
                    Face::Right => int,
                    Face::Centre => (ext + int) / 2.0,
                    Face::Start | Face::End | Face::Across | Face::Edge(_) | Face::Plane(_) | Face::Top | Face::Bottom => {
                        return Err(format!("wall {}'s ends are straight; {what}", r.id));
                    }
                };
                Ok((c, radius - sweep.signum() * off, a0, sweep))
            }
            Some(Element::DetailLine(l)) => match &l.curve {
                crate::curves::Curve::Circle { .. } => Err(format!("detail line {} is a circle, which has no ends; {what}", r.id)),
                c => c
                    .segments()
                    .first()
                    .filter(|_| c.kind() == "arc")
                    .and_then(walls::Axis::arc)
                    .ok_or_else(|| format!("detail line {} is a {}; {what}", r.id, c.kind())),
            },
            Some(e) => Err(format!("{} {} isn't curved; {what}", e.category(), r.id)),
            None => Err(format!("element {} doesn't exist", r.id)),
        }
    }

    /// What an arc length dimension measures along: its arc ([`Model::reference_sweep`]), all of it, or with two points
    /// after it, from one to the other along it (either order). An error when a point isn't on the arc.
    pub fn arc_span(&self, d: &Dimension) -> Result<(P2, f64, f64, f64), String> {
        let Some(arc) = d.refs.first() else { return Err("an arc length dimension measures along an arc".into()) };
        let (c, radius, a0, sweep) = self.reference_sweep(arc)?;
        let points = &d.refs[1..];
        if points.is_empty() {
            return Ok((c, radius, a0, sweep));
        }
        let [p, q] = points else { return Err("an arc length dimension measures between two points on its arc, or all of it".into()) };
        let along = |r: &Reference| -> Result<f64, String> {
            let p = self.reference_point(r)?;
            let what = format!("{} {}'s {}", self.cat(r.id), self.shown(r.id), if r.point == Some(End::Start) { "start" } else { "end" });
            // How far round from the arc's start, the way it sweeps; on it, give or take a millimetre.
            let t = (sweep.signum() * ((p.1 - c.1).atan2(p.0 - c.0) - a0)).rem_euclid(TAU);
            let t = if t > sweep.abs() && TAU - t < 1.0 / radius.max(1.0) { 0.0 } else { t };
            if (p.dist(c) - radius).abs() > TOL || t > sweep.abs() + 1.0 / radius.max(1.0) {
                return Err(format!("{what} isn't on the arc it measures along"));
            }
            Ok(t.min(sweep.abs()))
        };
        let (s, e) = (along(p)?, along(q)?);
        Ok((c, radius, a0 + sweep.signum() * s.min(e), sweep.signum() * (s - e).abs()))
    }

    /// An angular dimension's arc: where its two lines meet, the angle (radians, counter-clockwise
    /// from east) of the ray it starts on, and how far it sweeps counter-clockwise to the other:
    /// the one of the four angles the lines make that holds `at`.
    pub fn angle_sector(&self, d: &Dimension) -> Option<(P2, f64, f64)> {
        let [r1, r2] = d.refs.as_slice() else { return None };
        let ((a, b), (c, e)) = (self.reference_line(r1).ok()?, self.reference_line(r2).ok()?);
        let o = geom::line_intersection(a, b, c, e)?;
        let at = d.at - o;
        let theta = at.1.atan2(at.0);
        let rays = |p: P2, q: P2| {
            let u = q - p;
            [u.1.atan2(u.0), (-u.1).atan2(-u.0)]
        };
        for s in rays(a, b) {
            for t in rays(c, e) {
                for (from, to) in [(s, t), (t, s)] {
                    let sweep = (to - from).rem_euclid(TAU);
                    if sweep < PI && (theta - from).rem_euclid(TAU) <= sweep {
                        return Some((o, from, sweep));
                    }
                }
            }
        }
        None
    }

    /// Which way a dimension's line runs, square to its first reference: eastward, or northward
    /// when it runs north and south. Then where its references cross it, in order that way: how
    /// far from `at`, and the reference's line.
    pub fn crossings(&self, d: &Dimension) -> (P2, Vec<(f64, Line)>) {
        let (n, stations) = self.stations(d);
        (n, stations.into_iter().map(|(s, l, _)| (s, l)).collect())
    }

    /// [`Model::crossings`], each with the reference it is of.
    pub fn stations(&self, d: &Dimension) -> (P2, Vec<(f64, Line, Reference)>) {
        let lines: Vec<(Line, Reference)> =
            d.refs.iter().filter_map(|r| Some((crate::drawing_plane::reference(self, d.view, r).ok()?, *r))).collect();
        let Some(n) = self.measured_along(d) else { return (P2(0.0, 0.0), Vec::new()) };
        let n = if n.0 < -1e-9 || (n.0.abs() <= 1e-9 && n.1 < 0.0) { n * -1.0 } else { n };
        let mut v: Vec<(f64, Line, Reference)> = lines
            .into_iter()
            .map(|((a, b), r)| {
                // A point is where it stands along the line; a line, where the dimension line crosses it.
                let c = if a.dist(b) <= 1e-9 { a } else { geom::line_intersection(d.at, d.at + n, a, b).unwrap_or(a) };
                ((c - d.at).dot(n), (a, b), r)
            })
            .collect();
        v.sort_by(|x, y| x.0.total_cmp(&y.0));
        (n, v)
    }

    /// The type dimension `d` draws in: its own, else (a type deleted while a command runs) one as a project starts with.
    pub fn dimension_type(&self, d: &Dimension) -> crate::dims::DimensionType {
        self.dimension_types.get(&d.type_name).cloned().unwrap_or_default()
    }

    /// What a dimension's numbers read, as its type and its own text say: each segment's length (a baseline string's
    /// from its first reference; an ordinate's, each witness line's, the first 0), an angle in degrees, a radius or a
    /// diameter after its type's symbol, an arc's length. Its prefix and suffix round each; its replacement stands for
    /// each; with equality, a string of more than one segment shows its type's equality text.
    pub fn dimension_labels(&self, d: &Dimension) -> Vec<String> {
        let t = self.dimension_type(d);
        let values = self.dimension_values(d);
        let length = |x: f64| t.length(self.units, self.decimals, x);
        let shown: Vec<String> = match d.kind {
            DimKind::Aligned | DimKind::Linear => {
                let sums = values.iter().scan(0.0, |sum, v| {
                    *sum += v;
                    Some(*sum)
                });
                match t.string {
                    crate::dims::DimString::Continuous => values.iter().map(|&v| length(v)).collect(),
                    crate::dims::DimString::Baseline => sums.map(length).collect(),
                    crate::dims::DimString::Ordinate => std::iter::once(0.0).chain(sums).map(length).collect(),
                }
            }
            DimKind::Angular => values.iter().map(|v| format!("{}°", (v * 100.0).round() / 100.0 + 0.0)).collect(),
            DimKind::Radial => values.iter().map(|&v| format!("{} {}", t.radius_symbol, length(v)).trim().to_string()).collect(),
            DimKind::Diameter => values.iter().map(|&v| format!("{} {}", t.diameter_symbol, length(v)).trim().to_string()).collect(),
            DimKind::ArcLength => values.iter().map(|&v| length(v)).collect(),
        };
        let equal = d.equality && values.len() > 1 && t.string == crate::dims::DimString::Continuous;
        shown
            .into_iter()
            .enumerate()
            .map(|(i, v)| match d.text(i, "replace") {
                _ if equal => t.equality_text.clone(),
                r if !r.is_empty() => r.to_string(),
                _ => format!("{}{v}{}", d.text(i, "prefix"), d.text(i, "suffix")),
            })
            .collect()
    }

    /// What number `i` of dimension `d` has over and under it.
    pub fn dimension_extra(&self, d: &Dimension, i: usize) -> (String, String) {
        (d.text(i, "above").to_string(), d.text(i, "below").to_string())
    }

    /// Which of dimension `d`'s numbers (as [`Model::dimension_labels`] counts them) is over point `p`: an aligned or a
    /// linear one's segment `p` lies across (an ordinate's witness line nearest it), else its only one.
    pub fn dimension_segment_at(&self, d: &Dimension, p: P2) -> usize {
        if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) {
            return 0;
        }
        let (n, cross) = self.crossings(d);
        let s = (p - d.at).dot(n);
        let ss: Vec<f64> = cross.iter().map(|c| c.0).collect();
        let last = ss.len().saturating_sub(2);
        match self.dimension_type(d).string {
            crate::dims::DimString::Ordinate => {
                ss.iter().enumerate().min_by(|a, b| (a.1 - s).abs().total_cmp(&(b.1 - s).abs())).map_or(0, |(i, _)| i)
            }
            // The segment it is over: a baseline's lines are told by where each ends, the first end past the point.
            crate::dims::DimString::Baseline | crate::dims::DimString::Continuous => {
                ss.iter().skip(1).position(|&e| s <= e).unwrap_or(last).min(last)
            }
        }
    }

    /// What a dimension shows: an aligned one's lengths, segment by segment (west to east, or
    /// south to north); an angular one's angle, in degrees; a radial one's radius.
    pub fn dimension_values(&self, d: &Dimension) -> Vec<f64> {
        match d.kind {
            DimKind::Aligned | DimKind::Linear => self
                .crossings(d)
                .1
                .windows(2)
                .filter_map(|w| match w {
                    [x, y] => Some(y.0 - x.0),
                    _ => None,
                })
                .collect(),
            DimKind::Angular => self.angle_sector(d).map(|(_, _, sweep)| sweep.to_degrees()).into_iter().collect(),
            DimKind::Radial => d.refs.first().and_then(|r| self.reference_arc(r).ok()).map(|(_, r)| r).into_iter().collect(),
            DimKind::Diameter => d.refs.first().and_then(|r| self.reference_arc(r).ok()).map(|(_, r)| 2.0 * r).into_iter().collect(),
            DimKind::ArcLength => self.arc_span(d).ok().map(|(_, r, _, t)| r * t.abs()).into_iter().collect(),
        }
    }

    /// What a spot elevation placed in the plan of `level` at `p` reads: the highest top there of
    /// what stands on the level.
    pub fn spot_host(&self, level: impl Key, p: P2) -> Option<Id> {
        // A floor plan looks down, under the ceilings.
        let on = |id: &Id| {
            self.elements
                .get(id)
                .is_some_and(|e| self.level_of(e).is_some_and(|l| self.same(l, level)) && !matches!(e, Element::Ceiling(_)))
        };
        crate::view3d::tops_at(self, p).into_iter().filter(|(id, _)| on(id)).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
    }

    /// What a spot elevation reads: in a plan, the top of its host at its point (none while its
    /// host isn't there); in a section or an elevation, its point's height.
    pub fn spot_value(&self, sp: &Spot) -> Option<f64> {
        // ponytail: builds every solid per spot, per drawing; share one set of solids if plans carry many spots.
        match self.elements.get(sp.view)? {
            Element::Level(_) | Element::PlanView(_) => crate::view3d::tops_at(self, sp.at).get(&self.elements.id(sp.host?)?).copied(),
            Element::Section(_) | Element::Elevation(_) => Some(sp.at.1),
            _ => None,
        }
    }

    /// What a spot elevation shows: its height from its origin, the Project Base Point or the Survey Point.
    pub fn spot_reads(&self, sp: &Spot) -> Option<f64> {
        self.spot_value(sp).map(|z| self.frames().elevation(z, sp.origin))
    }

    /// What a spot coordinate shows: in a plan, the east and north of its point from its type's origin.
    pub fn spot_coordinate(&self, sp: &Spot) -> Option<(f64, f64)> {
        self.spot_coordinate_reads(sp).map(|r| (r.east, r.north))
    }

    /// The links placed by base points or shared coordinates, loaded, whose remembered place isn't where they stand now, and
    /// where that is. None without a loaded link, without looking at the elements.
    pub fn links_moved(&self) -> Vec<(Id, Placed)> {
        if self.loaded.is_empty() {
            return Vec::new();
        }
        self.elements
            .iter()
            .filter_map(|(id, e)| match e {
                Element::Link(l) if l.by != crate::link::By::Manual => {
                    let other = self.loaded.get(&l.path)?;
                    let (at, angle, raised) = crate::link::placement(self, l, other);
                    let now = Placed { at, angle, raised };
                    (l.placed != Some(now)).then_some((*id, now))
                }
                _ => None,
            })
            .collect()
    }

    /// The type spot coordinate `sp` draws in: its own, else (one from before types) the one its origin takes, else one as a
    /// project starts with.
    pub fn spot_coordinate_type(&self, sp: &Spot) -> crate::spots::SpotCoordinateType {
        let types = &self.spot_coordinate_types;
        sp.type_name
            .as_ref()
            .and_then(|n| types.get(n))
            .or_else(|| crate::spots::default_type(types, sp.origin).and_then(|n| types.get(n)))
            .cloned()
            .unwrap_or_default()
    }

    /// What spot coordinate `sp` reads, from its type's origin: in a plan, the east and north of its point, and the elevation
    /// of its host's top there (of the plan's level where it has none).
    pub fn spot_coordinate_reads(&self, sp: &Spot) -> Option<crate::spots::Reads> {
        let level = self.plan_level(sp.view)?;
        let origin = self.spot_coordinate_type(sp).origin;
        let (east, north) = self.frames().plan(sp.at.0, sp.at.1, origin);
        let z = match sp.host {
            Some(_) => self.spot_value(sp),
            None => Some(self.elevation(level)),
        };
        Some(crate::spots::Reads { east, north, elevation: z.map(|z| self.frames().elevation(z, origin)) })
    }

    /// Spot coordinate `sp`'s lines of text, as its type lays them.
    pub fn spot_coordinate_text(&self, sp: &Spot) -> Vec<String> {
        self.spot_coordinate_type(sp).lines(self.spot_coordinate_reads(sp), self.units)
    }

    /// A level's elevation as it is shown: from its elevation base.
    pub fn level_shown(&self, l: &Level) -> f64 {
        self.frames().elevation(l.elevation, l.elevation_base)
    }

    /// The spot elevation type `sp` is drawn in: its own, else the project's default, else one as a project starts with.
    pub fn spot_elevation_type(&self, sp: &Spot) -> crate::elevation_types::SpotElevationType {
        sp.type_name
            .as_ref()
            .and_then(|n| self.spot_elevation_types.get(n))
            .or_else(|| {
                crate::elevation_types::default_spot_type(&self.spot_elevation_types).and_then(|n| self.spot_elevation_types.get(n))
            })
            .cloned()
            .unwrap_or_default()
    }

    /// The type level `l`'s label is drawn in: its own, else the project's default, else one as a project starts with.
    pub fn level_type(&self, l: &Level) -> crate::elevation_types::LevelType {
        l.type_name
            .as_ref()
            .and_then(|n| self.level_types.get(n))
            .or_else(|| crate::elevation_types::default_level_type(&self.level_types).and_then(|n| self.level_types.get(n)))
            .cloned()
            .unwrap_or_default()
    }

    /// The type a section `v` is drawn in: its own, else the project's default.
    pub fn section_type(&self, v: &Section) -> crate::headings::SectionType {
        v.type_name
            .as_ref()
            .and_then(|n| self.section_types.get(n))
            .or_else(|| crate::headings::default_section_type(&self.section_types).and_then(|n| self.section_types.get(n)))
            .cloned()
            .unwrap_or_default()
    }

    /// The type an elevation `v` is drawn in: its own, else the project's default.
    pub fn elevation_type(&self, v: &Section) -> crate::headings::ElevationType {
        v.type_name
            .as_ref()
            .and_then(|n| self.elevation_types.get(n))
            .or_else(|| crate::headings::default_elevation_type(&self.elevation_types).and_then(|n| self.elevation_types.get(n)))
            .cloned()
            .unwrap_or_default()
    }

    /// A section's heading text: its type's label over `{number}`, `{name}` and `{type}`.
    pub fn section_heading_text(&self, v: &Section) -> String {
        let t = self.section_type(v);
        let mut values = BTreeMap::new();
        let number = v.number.as_deref().map(|n| t.numbering.format(n)).unwrap_or_default();
        values.insert("number", number);
        values.insert("name", v.name.clone());
        values.insert("type", v.type_name.clone().unwrap_or_else(|| crate::headings::DEFAULT_SECTION.to_string()));
        values.insert("scale", String::new());
        crate::headings::heading_text(t.heading.label.as_deref(), &values, v.name.clone())
    }

    /// An elevation's heading text: its type's label over `{number}`, `{name}` and `{type}`.
    pub fn elevation_heading_text(&self, v: &Section) -> String {
        let t = self.elevation_type(v);
        let mut values = BTreeMap::new();
        let number = v.number.as_deref().map(|n| t.numbering.format(n)).unwrap_or_default();
        values.insert("number", number);
        values.insert("name", v.name.clone());
        values.insert("type", v.type_name.clone().unwrap_or_else(|| crate::headings::DEFAULT_ELEVATION.to_string()));
        values.insert("scale", String::new());
        crate::headings::heading_text(t.heading.label.as_deref(), &values, v.name.clone())
    }

    /// A level's heading text: its type's label over `{name}`, `{level}`, `{value}`, `{elevation}`
    /// and `{type}`; none, its name and height.
    pub fn level_heading_text(&self, l: &Level) -> String {
        let t = self.level_type(l);
        let value = self.level_elevation_text(l);
        let mut values = BTreeMap::new();
        values.insert("name", l.name.clone());
        values.insert("level", l.name.clone());
        values.insert("value", value.clone());
        values.insert("elevation", format!("{}", self.level_shown(l)));
        values.insert("type", l.type_name.clone().unwrap_or_else(|| crate::elevation_types::DEFAULT_LEVEL.to_string()));
        values.insert("scale", String::new());
        let default = if t.show_name { format!("{} {}", l.name, value) } else { value };
        crate::headings::heading_text(t.heading.label.as_deref(), &values, default)
    }

    /// A spot elevation's heading text: its type's label over `{value}`, `{elevation}` and `{type}`.
    pub fn spot_heading_text(&self, sp: &Spot) -> String {
        let t = self.spot_elevation_type(sp);
        let value = self.elevation_text(sp);
        let mut values = BTreeMap::new();
        values.insert("value", value.clone());
        values.insert("elevation", self.spot_reads(sp).map(|z| format!("{z}")).unwrap_or_default());
        values.insert("type", sp.type_name.clone().unwrap_or_else(|| crate::elevation_types::DEFAULT_SPOT.to_string()));
        values.insert("scale", String::new());
        crate::headings::heading_text(t.heading.label.as_deref(), &values, value)
    }

    /// The annotation family a heading names, when it has one.
    pub fn heading_family<'a>(&'a self, h: &'a crate::headings::Heading) -> Option<&'a crate::family::Family> {
        let family = h.family.as_ref()?;
        self.families.get(&family.family).filter(|f| f.is_annotation())
    }

    /// A heading family's values: its instance parameters from `params`, the owner values its
    /// `bindings` read, and the heading's own text. What `family::annotation::marks` draws.
    pub fn heading_values(
        &self,
        h: &crate::headings::Heading,
        owner: &BTreeMap<&str, String>,
        default: &str,
    ) -> Result<BTreeMap<String, crate::family::Val>, String> {
        let Some(hf) = &h.family else { return Ok(BTreeMap::new()) };
        let family = self.families.get(&hf.family).ok_or_else(|| {
            let names: Vec<&str> = self.families.keys().map(String::as_str).collect();
            format!("there's no family `{}` (there are: {})", hf.family, names.join(", "))
        })?;
        if !family.is_annotation() {
            return Err(format!("family `{}` is a component's, not an annotation family", hf.family));
        }
        let type_name = hf.type_name(family);
        if !family.types.contains_key(type_name) {
            let names: Vec<&str> = family.types.keys().map(String::as_str).collect();
            return Err(format!("family `{}` has no type `{type_name}` (there are: {})", hf.family, names.join(", ")));
        }
        let value = |name: &str, text: &str| -> serde_json::Value {
            let kind = family.parameters.iter().find(|p| p.name == name).map(|p| p.kind);
            match kind {
                Some(k) if k.text() => serde_json::Value::String(text.to_string()),
                Some(crate::family::Kind::YesNo) => {
                    serde_json::Value::Bool(matches!(text.trim().to_ascii_lowercase().as_str(), "yes" | "true" | "1"))
                }
                Some(_) => text
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .map(serde_json::Value::from)
                    .unwrap_or_else(|| serde_json::Value::String(text.to_string())),
                None => serde_json::Value::String(text.to_string()),
            }
        };
        let mut instance = BTreeMap::new();
        for (name, text) in &hf.params {
            instance.insert(name.clone(), value(name, text));
        }
        for (name, template) in &hf.bindings {
            let text = crate::headings::heading_text(Some(template), owner, String::new());
            instance.insert(name.clone(), value(name, &text));
        }
        let mut values = family.values(type_name, &instance)?;
        for (name, value) in owner {
            values.insert((*name).to_string(), crate::family::Val::Text(value.clone()));
        }
        values.insert(
            "heading_text".into(),
            crate::family::Val::Text(crate::headings::heading_text(h.label.as_deref(), owner, default.to_string())),
        );
        Ok(values)
    }

    /// Why a heading's family isn't usable, if it isn't: the family is annotation, its type exists,
    /// and each bound parameter is an instance text parameter.
    pub(crate) fn check_heading_family(&self, h: &crate::headings::Heading, who: &str) -> Result<(), String> {
        let Some(hf) = &h.family else { return Ok(()) };
        let family = self.families.get(&hf.family).ok_or_else(|| format!("{who}: there's no family `{}`", hf.family))?;
        if !family.is_annotation() {
            return Err(format!("{who}: family `{}` is a component's, not an annotation family", hf.family));
        }
        let type_name = hf.type_name(family);
        if !family.types.contains_key(type_name) {
            return Err(format!("{who}: family `{}` has no type `{type_name}`", hf.family));
        }
        for name in hf.params.keys() {
            if !family.parameters.iter().any(|p| p.name == *name) {
                return Err(format!("{who}: family `{}` has no parameter `{name}`", hf.family));
            }
        }
        for name in hf.bindings.keys() {
            let p = family
                .parameters
                .iter()
                .find(|p| p.name == *name)
                .ok_or_else(|| format!("{who}: family `{}` has no parameter `{name}`", hf.family))?;
            if !p.instance {
                return Err(format!("{who}: `{name}` is a type parameter; a binding needs an instance parameter"));
            }
            if !p.kind.text() {
                return Err(format!("{who}: `{name}` is {}, not text", p.kind.said()));
            }
        }
        Ok(())
    }

    /// The next free Arabic number for a new section.
    pub fn next_section_number(&self) -> String {
        let mut max = 0u32;
        for (_, e) in self.elements.iter() {
            if let Element::Section(v) = e
                && let Some(n) = v.number.as_deref().and_then(|n| n.trim().parse::<u32>().ok())
            {
                max = max.max(n);
            }
        }
        (max + 1).to_string()
    }

    /// The next free Cyrillic letter for a new elevation, skipping the type's exclusions.
    pub fn next_elevation_number(&self, t: &crate::headings::ElevationType) -> String {
        if let Some(n) = &t.numbering.next
            && !n.trim().is_empty()
        {
            return n.clone();
        }
        let used: BTreeSet<String> = self
            .elements
            .iter()
            .filter_map(|(_, e)| match e {
                Element::Elevation(v) => v.number.clone(),
                _ => None,
            })
            .collect();
        for c in crate::headings::CYRILLIC.chars() {
            if t.numbering.exclude.contains(&c) {
                continue;
            }
            let n = c.to_string();
            if !used.contains(&n) {
                return n;
            }
        }
        let first = crate::headings::CYRILLIC.chars().next().unwrap_or('А').to_string();
        let mut i = 2;
        loop {
            let n = format!("{first}{i}");
            if !used.contains(&n) {
                return n;
            }
            i += 1;
        }
    }

    /// A spot elevation's label: its height as its type reads it (`?` while it reads none).
    pub fn elevation_text(&self, sp: &Spot) -> String {
        let t = self.spot_elevation_type(sp);
        let Some(z) = self.spot_reads(sp) else { return "?".into() };
        let units = t.units.unwrap_or(self.units);
        let z = self.rounding.map_or(z, |digits| units.round_before(z, digits));
        t.format().text(z, self.units, self.decimals, &crate::elevation_types::spot_signs(self))
    }

    /// A level's label: its height as its type reads it.
    pub fn level_elevation_text(&self, l: &Level) -> String {
        let t = self.level_type(l);
        let units = t.units.unwrap_or(self.units);
        let z = self.level_shown(l);
        let z = self.rounding.map_or(z, |digits| units.round_before(z, digits));
        t.format().text(z, self.units, self.decimals, &crate::elevation_types::level_signs(self))
    }

    /// What a spot slope reads: in a plan, how steeply its host's top falls at its point, %, and which way, a unit vector
    /// downhill in plan (none on the level). None while its host isn't a floor or a roof there, or out of a plan.
    pub fn spot_slope(&self, sp: &Spot) -> Option<(f64, Option<P2>)> {
        if !matches!(self.elements.get(sp.view)?, Element::Level(_) | Element::PlanView(_)) {
            return None;
        }
        let plane = self.top_plane_at(sp.host?, sp.at)?;
        let fall = plane.g.length();
        Some((fall * 100.0, (fall > 1e-9).then(|| plane.g * (-1.0 / fall))))
    }

    /// The plane of floor or roof `id`'s top over plan point `q`: of the piece over it, or within a millimetre of one.
    pub fn top_plane_at(&self, id: impl Key, q: P2) -> Option<walls::Plane> {
        let near = |r: &[P2]| geom::contains(r, q) || geom::ring_edges(r).any(|(a, b)| geom::dist_to_segment(q, a, b) <= TOL);
        match self.elements.get(id)? {
            Element::Floor(f) => self.floor_faces(f).into_iter().find(|(r, _)| near(r)).map(|(_, p)| p),
            Element::Roof(r) => self.roof_prisms(r).into_iter().find(|(ring, ..)| near(ring)).map(|(_, _, top)| top),
            _ => None,
        }
    }

    /// What bounds the rooms of `level`: the centre lines of its walls, arcs as chords, and its room separation lines. A
    /// separation line drawn to a wall's face, as one drawn on a plan usually is, runs on to the wall's centre line, so it
    /// splits rooms measured there too. A parallel continuation at a straight wall's end joins across its cap instead.
    pub fn bounding_lines(&self, level: impl Key) -> Vec<(P2, P2)> {
        self.bounding_lines_in(level, Some(&walls::Index::new(self)))
    }

    /// [`Model::bounding_lines`], the walls' joins found through `index`, or among every wall without one.
    pub(crate) fn bounding_lines_in(&self, level: impl Key, index: Option<&walls::Index>) -> Vec<(P2, P2)> {
        let walls = self.wall_segments(&level, index, true);
        let mut lines: Vec<(P2, P2)> = walls.iter().map(|s| (s.start, s.end)).collect();
        for (a, b) in self.separators(level) {
            let (start, end) = (to_centre(b, a, &walls), to_centre(a, b, &walls));
            lines.push((start, end));
            for (from, drawn, extended) in [(b, a, start), (a, b, end)] {
                // Keep crossing extensions as before. A parallel end gets a short cap connection, so the separator
                // stays on its drawn line instead of tilting the whole room boundary towards the wall's centre.
                if drawn == extended
                    && let Some(centre) = parallel_wall_end(from, drawn, &walls)
                {
                    lines.push((drawn, centre));
                }
            }
        }
        lines
    }

    /// Centre lines of the walls that bound the rooms of `level`, arcs as chords.
    pub fn wall_lines(&self, level: impl Key) -> Vec<(P2, P2)> {
        self.wall_segments(&level, Some(&walls::Index::new(self)), false).into_iter().map(|s| (s.start, s.end)).collect()
    }

    /// The walls that bound the rooms of `level` (with `rooms`, those whose Room Bounding is on), by id.
    /// (Those whose heights reach the rooms' height, from the lookup when it is made; else among every element.)
    pub(crate) fn bounding_walls<'a>(&'a self, level: &'a impl Key, rooms: bool) -> impl Iterator<Item = Id> + 'a {
        let up = self.level(level).map_or(CUT_HEIGHT, |l| l.computation_height);
        let candidates: Box<dyn Iterator<Item = Id> + 'a> = match self.derived.made(&self.elements) {
            Some(look) => Box::new(look.walls_at(self.elevation(level) + up).into_iter()),
            None => Box::new(self.elements.iter().filter(|(_, e)| matches!(e, Element::Wall(_))).map(|(&id, _)| id)),
        };
        candidates.filter(move |&id| self.wall(id).is_some_and(|w| self.bounding(w, level) && (!rooms || w.room_bounding)))
    }

    /// The segments of [`Model::wall_lines`], each with half its wall's thickness and its eligible straight-wall end caps.
    /// With `rooms`, of the walls whose Room Bounding is on.
    /// Each wall's line found on its own, on every core.
    pub(super) fn wall_segments(&self, level: &impl Key, index: Option<&walls::Index>, rooms: bool) -> Vec<WallSegment> {
        use rayon::prelude::*;
        let level = self.guid(*level);
        let keep = |w: &Wall| self.bounding(w, level) && (!rooms || w.room_bounding);
        let walls: Vec<(Id, f64, bool)> = self
            .bounding_walls(&level, rooms)
            .filter_map(|id| {
                let wall = self.wall(id)?;
                Some((id, self.thickness(wall) / 2.0, wall.arc == 0.0))
            })
            .collect();
        let each: Vec<Vec<WallSegment>> = walls
            .into_par_iter()
            .map(|(id, half, straight)| {
                let line = walls::centre_line_filtered(self, id, index, &keep);
                line.windows(2)
                    .enumerate()
                    .filter_map(|(i, s)| {
                        s.first().zip(s.get(1)).map(|(a, b)| WallSegment {
                            start: *a,
                            end: *b,
                            half,
                            // A curved wall's chord direction is not its actual end-cap tangent.
                            caps: [straight && i == 0, straight && i + 2 == line.len()],
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        each.into_iter().flatten().collect()
    }

    /// The faces of the walls that bound the rooms of `level`: the edges of their outlines. Room separation lines
    /// aren't among them: a floor or a ceiling picked inside the walls runs past them.
    pub fn face_lines(&self, level: impl Key) -> Vec<(P2, P2)> {
        self.face_lines_in(level, Some(&walls::Index::new(self)), false)
    }

    /// [`Model::face_lines`] (with `rooms`, of the walls whose Room Bounding is on), the walls' joins found through `index`.
    pub(crate) fn face_lines_in(&self, level: impl Key, index: Option<&walls::Index>, rooms: bool) -> Vec<(P2, P2)> {
        let keep = |w: &Wall| self.bounding(w, level) && (!rooms || w.room_bounding);
        self.bounding_walls(&level, rooms)
            .flat_map(|id| geom::ring_edges(&walls::outline_filtered(self, id, index, &keep)).collect::<Vec<_>>())
            .collect()
    }

    /// The room separation lines on `level`.
    pub fn separators(&self, level: impl Key) -> Vec<(P2, P2)> {
        let level = self.guid(level);
        let line = |e: &Element| match e {
            Element::RoomSeparator(rs) if self.same(rs.level, level) => Some((rs.start, rs.end)),
            _ => None,
        };
        // What points at the level, from the lookup when it is made: in order of id, as among every element.
        match self.derived.made(&self.elements) {
            Some(look) => {
                let ids: BTreeSet<Id> = look.referrers(&level).collect();
                ids.into_iter().filter_map(|id| line(self.elements.get(id)?)).collect()
            }
            None => self.elements.values().filter_map(line).collect(),
        }
    }

    /// A room's boundary, from the walls around its point, where the project measures rooms (`room_area`). `None` when it
    /// isn't enclosed. To ask about many rooms, ask one [`Rooms`](crate::rooms::Rooms): it finds each level's once.
    pub fn room_region(&self, r: &Room) -> Option<Region> {
        self.room_region_at(r, self.room_area)
    }

    /// A room's boundary measured at `at`: the walls' centre lines (Revit's "At wall centerline") or their faces ("At wall
    /// finish": the area inside the walls, which Brazilian codes call área útil).
    pub fn room_region_at(&self, r: &Room, at: RoomArea) -> Option<Region> {
        self.room_bound(r, at).ok()
    }

    /// A room's boundary measured at `at`, or why it has none. A frozen room's is the one it keeps, found from nothing; else
    /// the loop round its point, unless a room placed before it already has its point in that loop: two rooms can't share a
    /// space, so the later is left unbounded, as Revit's redundant room. To ask about many rooms, ask one
    /// [`Rooms`](crate::rooms::Rooms).
    pub fn room_bound(&self, r: &Room, at: RoomArea) -> Result<Region, Unbound> {
        crate::rooms::Rooms::new(self).bound(r, at)
    }

    /// The room on `r`'s level, placed before it (of a lower id; any, for a room not yet in the model), whose point lies in
    /// `g`: the room that has the space `g` is.
    pub fn room_before(&self, r: &Room, g: &Region) -> Option<Id> {
        crate::rooms::Rooms::new(self).before(r, g)
    }

    /// What a room covers in plan: its boundary's outer ring where the project measures rooms, or, unbounded, a square
    /// [`UNBOUNDED_ROOM`] mm a side round its point, as Revit shows a room in no enclosed region. Whether it is bounded.
    pub fn room_outline(&self, r: &Room) -> (Vec<P2>, bool) {
        crate::rooms::Rooms::new(self).outline(r)
    }

    /// The room-bounding wall whose body a room's point lies in, when rooms are measured at `at` the finish faces. There the
    /// faces of a wall close its body into a loop of its own, so a point inside a wall would make a room of the wall. At the
    /// centre lines nothing closes a wall's body, so there is nothing to refuse.
    pub fn wall_holding(&self, r: &Room, at: RoomArea) -> Option<Id> {
        crate::rooms::Rooms::new(self).holding(r, at)
    }

    /// A room's bottom and top: its level's elevation plus its base offset, and its upper limit's (its level's, when it
    /// has none) plus its limit offset.
    pub fn room_span(&self, r: &Room) -> (f64, f64) {
        (self.elevation(r.level) + r.base_offset, self.elevation(r.top_level.unwrap_or(r.level)) + r.limit_offset)
    }

    /// A room's Unbounded Height: from its bottom up to its top (`room_span`).
    pub fn room_height(&self, r: &Room) -> f64 {
        let (bottom, top) = self.room_span(r);
        top - bottom
    }

    /// Frozen rooms that keep no boundary yet are given the one they have now; rooms no longer frozen let theirs go. The
    /// engine calls it after every command, so freezing is a field like any other (`modify {frozen: true}`).
    pub fn keep_rooms(&mut self) {
        let changed: Vec<(Id, Option<Kept>)> = self
            .elements
            .iter()
            .filter_map(|(&id, e)| match e {
                Element::Room(r) if r.frozen && r.kept.is_none() => Some((
                    id,
                    Some(Kept { centre: self.room_region_at(r, RoomArea::Centre), finish: self.room_region_at(r, RoomArea::Finish) }),
                )),
                Element::Room(r) if !r.frozen && r.kept.is_some() => Some((id, None)),
                _ => None,
            })
            .collect();
        for (id, kept) in changed {
            if let Some(Element::Room(r)) = self.elements.get_mut(id) {
                r.kept = kept;
            }
        }
    }

    /// The lines rooms on `level` are found among, measured at `at`.
    /// Room-bounding walls (their centre lines, or their faces) and separation lines, and the faces of room-bounding
    /// columns either way, a column having no centre line to measure to.
    pub fn room_lines(&self, level: impl Key, at: RoomArea) -> Vec<(P2, P2)> {
        self.room_lines_in(level, at, Some(&walls::Index::new(self)))
    }

    /// [`Model::room_lines`], the walls' joins found through `index`, or among every wall without one.
    pub(crate) fn room_lines_in(&self, level: impl Key, at: RoomArea, index: Option<&walls::Index>) -> Vec<(P2, P2)> {
        let level = self.guid(level);
        let mut lines = match at {
            RoomArea::Centre => self.bounding_lines_in(level, index),
            RoomArea::Finish => {
                let mut lines = self.face_lines_in(level, index, true);
                lines.extend(self.separators(level));
                lines
            }
        };
        for o in self.bounding_columns(level) {
            lines.extend(geom::ring_edges(&o));
        }
        lines
    }

    /// What a detail line, a filled region or a text note must be, wherever it is: in a view or in a detail group.
    pub(super) fn annotation_ok(&self, who: &str, e: &Element) -> Result<(), String> {
        match e {
            Element::Table(t) => {
                point(who, t.at)?;
                crate::table::check(self, t)?;
            }
            Element::Text(n) => {
                point(who, n.at)?;
                let len = n.text.chars().count();
                if len > crate::text::MAX_NOTE {
                    return Err(format!("{who}: its text is {len} characters long; a note holds up to {}", crate::text::MAX_NOTE));
                }
                if n.text.trim().is_empty() {
                    return Err(format!("{who}: a text note needs text"));
                }
                if n.size.is_some() {
                    return Err(format!("{who}: a note's size is its text type's; give it a `type` of that size (text_type makes one)"));
                }
                if !self.text_types.contains_key(&n.type_name) {
                    let there: Vec<&str> = self.text_types.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no text type `{}` (there are: {})", n.type_name, there.join(", ")));
                }
                crate::text::check_runs(who, &n.runs, len)?;
                coord(&format!("{who} angle"), n.angle)?;
                if let Some(l) = n.leader {
                    point(&format!("{who} leader"), l)?;
                }
            }
            Element::Annotation(a) => {
                point(who, a.at)?;
                coord(&format!("{who} angle"), a.angle)?;
                let f = self.families.get(&a.family).ok_or_else(|| {
                    let names: Vec<&str> = self.families.keys().map(String::as_str).collect();
                    format!("{who}: family `{}` doesn't exist (there are: {})", a.family, names.join(", "))
                })?;
                if !f.is_annotation() {
                    return Err(format!(
                        "{who}: family `{}` is a component's, not an annotation family (its category is not `annotation`)",
                        a.family
                    ));
                }
                if let Some(k) = a.params.keys().find(|k| !f.parameters.iter().any(|p| p.name == **k)) {
                    let names: Vec<&str> = f.parameters.iter().map(|p| p.name.as_str()).collect();
                    return Err(format!("{who}: `{k}` isn't a parameter of `{}` (there are: {})", a.family, names.join(", ")));
                }
                self.family_values_ok(who, &a.family, f, &a.params)?;
                let values = f.values(&a.type_name, &a.params).map_err(|e| format!("{who}: {e}"))?;
                crate::family::annotation::marks(f, &values).map_err(|e| format!("{who}: {e}"))?;
            }
            Element::DetailLine(l) => {
                l.check(who)?;
                if !self.line_styles.contains_key(&l.style) {
                    let there: Vec<&str> = self.line_styles.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no line style `{}` (there are: {})", l.style, there.join(", ")));
                }
            }
            Element::FilledRegion(r) => {
                point(&format!("{who} pattern origin"), r.pattern_origin)?;
                coord(&format!("{who} pattern angle"), r.pattern_angle)?;
                crate::sketch::check(who, &r.sketch)?;
                if r.sketch.is_empty() {
                    return Err(format!("{who}: a region's sketch has no lines; it needs a loop of them (a circle is one)"));
                }
                if let Err(problems) = crate::sketch::solve(&r.sketch) {
                    let said = crate::sketch::say(&problems, &crate::sketch::namer(&r.sketch));
                    return Err(format!("{who}: its sketch doesn't close into loops: {said}"));
                }
                if !self.region_types.contains_key(&r.type_name) {
                    let there: Vec<&str> = self.region_types.keys().map(String::as_str).collect();
                    return Err(format!("{who}: there's no filled region type `{}` (there are: {})", r.type_name, there.join(", ")));
                }
                if let Some(st) = &r.line_style
                    && !self.line_styles.contains_key(st)
                {
                    return Err(format!("{who}: there's no line style `{st}`"));
                }
                if let Some((i, st)) = r
                    .sketch
                    .iter()
                    .enumerate()
                    .find_map(|(i, l)| l.style.as_ref().filter(|st| !self.line_styles.contains_key(*st)).map(|st| (i, st)))
                {
                    return Err(format!("{who}: boundary line {i} is drawn in `{st}`, and there's no such line style"));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// What is amiss in the model but doesn't make it wrong: soft issues, said so they can be fixed. `check` refuses a model;
    /// these it accepts. A room the walls no longer close; a component off the face it is hosted on; a family of lighting, outlets or switches in use that holds no
    /// connector, so its devices count as a load of zero (a family of plan symbols alone, a symbol set's, is no device).
    pub fn warnings(&self) -> Vec<String> {
        let rooms = crate::rooms::Rooms::new(self);
        let mut out: Vec<String> = self
            .elements
            .iter()
            .filter_map(|(id, e)| match e {
                Element::Room(r) => match rooms.bound(r, self.room_area) {
                    Ok(_) => None,
                    Err(Unbound::NotEnclosed) => {
                        Some(format!("room {id} ({} {}) is not enclosed: the walls around it no longer close", r.number, r.name))
                    }
                    Err(Unbound::Shared(other)) => Some(format!(
                        "room {id} ({} {}) is in the space room {} has; two rooms can't share one, so it is unbounded: delete one, \
                         or part them with a room separation line",
                        r.number,
                        r.name,
                        self.shown(other)
                    )),
                },
                _ => None,
            })
            .collect();
        let mut bare: BTreeMap<&str, usize> = BTreeMap::new();
        for e in self.elements.values() {
            if let Element::Component(c) = e
                && let Some(f) = self.families.get(&c.family)
                && f.category.electrical_device()
                && f.connectors.is_empty()
                // A family of plan symbols alone (a symbol set's) is notation, not a device that draws a load.
                && !(f.forms.is_empty() && !f.symbols.is_empty())
            {
                *bare.entry(c.family.as_str()).or_default() += 1;
            }
        }
        out.extend(bare.into_iter().map(|(n, k)| {
            format!(
                "family `{n}` has no connector, so its {k} placed device{} count{} as a load of zero: give it one with `family` `connectors`",
                if k == 1 { "" } else { "s" },
                if k == 1 { "s" } else { "" }
            )
        }));
        // A face-hosted component its face no longer reaches (Revit's lost association): it keeps to the face's plane.
        out.extend(self.off_their_faces().into_iter().map(|(id, on)| {
            format!(
                "component {id} is off its host's face ({on}): it stays on the face's plane carried on; move it back onto the \
                 face, or put it on another work plane with `edit_work_plane`"
            )
        }));
        // A wall whose type has no thickness has no side area: say so, rather than show 0.
        out.extend(self.elements.iter().filter_map(|(id, e)| match e {
            Element::Wall(w) if self.thickness(w) <= 0.0 => Some(if self.types.wall.contains_key(&w.type_name) {
                format!("wall {id}: type `{}` has no thickness, so its area and volume are unknown", w.type_name)
            } else {
                format!("wall {id}: type `{}` isn't in the project, so its area and volume are unknown: choose a wall type", w.type_name)
            }),
            _ => None,
        }));
        // A roof whose faces can't be found has no area or volume either.
        out.extend(self.elements.iter().filter_map(|(id, e)| {
            match e {
                Element::Roof(r) => self
                    .roof_pieces(r)
                    .err()
                    .map(|why| format!("roof {id}: its faces can't be found ({why}), so its area and volume are unknown")),
                _ => None,
            }
        }));
        out.extend(crate::electrical::circuit_warnings(self));
        out.extend(crate::curtain::malformed_walls(self).into_iter().map(|id| format!("curtain wall {id}: {}", crate::curtain::MALFORMED)));
        out
    }

    /// A stair type's rules: its sizes and its rules' ranges, the patterns and materials it names, and a construction that
    /// can be built. [`Model::check`] holds every type to them; an import tries a type it reads before it takes it.
    pub fn check_stair_type(&self, n: &str, t: &StairType) -> Result<(), String> {
        let parts = [
            ("waist", t.waist),
            ("tread_thickness", t.tread_thickness),
            ("riser_thickness", t.riser_thickness),
            ("nosing", t.nosing),
            ("stringer_width", t.stringer_width),
            ("stringer_depth", t.stringer_depth),
            ("carriage_width", t.carriage_width),
            ("carriage_depth", t.carriage_depth),
            ("post", t.post),
            ("tread_cover", t.tread_cover),
            ("riser_cover", t.riser_cover),
            ("cover_nosing", t.cover_nosing),
            ("cover_side", t.cover_side),
        ];
        for (what, v) in parts {
            if !(0.0..=5000.0).contains(&v) {
                return Err(format!("stair type `{n}`: `{what}` is 0 to 5000 mm, not {v}"));
            }
        }
        for (what, v) in t.rules.each() {
            if v.is_some_and(|v| !(0.0..=100_000.0).contains(&v)) {
                return Err(format!("stair type `{n}`: its rule `{what}` is 0 to 100000, or off"));
            }
        }
        let r = &t.rules;
        let pairs = [
            ("riser", r.riser_min, r.riser_max),
            ("going", r.going_min, r.going_max),
            ("step", r.step_min, r.step_max),
            ("ratio", r.ratio_min, r.ratio_max),
            ("sum", r.sum_min, r.sum_max),
            ("pitch", r.pitch_min, r.pitch_max),
        ];
        for (what, low, high) in pairs {
            if let (Some(low), Some(high)) = (low, high)
                && low > high
            {
                return Err(format!("stair type `{n}`: its rule `{what}_min`, {low}, is over `{what}_max`, {high}"));
            }
        }
        for (what, name) in [("line_visible", &t.line_visible), ("line_hidden", &t.line_hidden), ("fill", &t.fill)] {
            if name.chars().count() > MAX_TEXT {
                return Err(format!("stair type `{n}`: `{what}` names a pattern in {MAX_TEXT} characters at most"));
            }
        }
        for (what, name) in [("material", &t.material), ("cover_material", &t.cover_material)] {
            if !name.is_empty() && !self.materials.contains_key(name) {
                return Err(format!("stair type `{n}`: `{what}` `{name}` isn't in the library; add it with `material`"));
            }
        }
        if t.profile == StepProfile::Slanted && (!t.monolithic() || t.nosing <= 0.0) {
            return Err(format!(
                "stair type `{n}`: only a monolithic stair can have slanted risers, and they lean back by the `nosing`, so give it a nosing too"
            ));
        }
        if t.construction.is_none() && t.waist == 0.0 && t.tread_thickness == 0.0 {
            return Err(format!(
                "stair type `{n}` has neither a `waist` (a slab under its steps) nor a `tread_thickness` (treads standing free)"
            ));
        }
        Ok(())
    }

    /// A file that names a line pattern it doesn't hold: the reference draws solid again, and the warnings say what was
    /// replaced, so such a file opens instead of failing (issue 566). A command still refuses, as ever: a file is read
    /// kindly, a command strictly.
    pub fn repair_line_patterns(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();
        for (n, s) in &mut self.line_styles {
            if let Some(p) = &s.pattern
                && !self.line_patterns.contains_key(p)
            {
                warnings.push(format!("line style `{n}`: line pattern `{p}` was replaced with {}", lines::SOLID));
                s.pattern = None;
            }
        }
        for (n, t) in &mut self.grid_types {
            if let Some(p) = &t.line_pattern
                && !self.line_patterns.contains_key(p)
            {
                warnings.push(format!("grid type `{n}`: line pattern `{p}` was replaced with {}", lines::SOLID));
                t.line_pattern = None;
            }
        }
        warnings
    }

    /// Everything that must hold between commands: references resolve, geometry is finite and
    /// not degenerate, doors and windows fit their walls and don't overlap.
    pub fn check(&self) -> Result<(), String> {
        if let Some(g) = self.pinned.iter().find(|g| self.elements.id(**g).is_none()) {
            return Err(format!("`pinned` names an element that is gone ({g})"));
        }
        if !(1..=100).contains(&self.halftone) {
            return Err(format!("`halftone` is how far toward the paper halftone draws, 1 to 100 percent, not {}", self.halftone));
        }
        if let Some(d) = self.decimals {
            match self.units.decimals() {
                Some(r) if r.contains(&d) => {}
                Some(r) => {
                    return Err(format!(
                        "`decimals` is {} to {} in {}, not {d}: run `units` with `decimals` null",
                        r.start(),
                        r.end(),
                        self.units.name()
                    ));
                }
                None => {
                    return Err(format!(
                        "inches and feet-inches show sixteenths and take no `decimals` (it is {d}): run `units` with `decimals` null"
                    ));
                }
            }
        }
        if let Some(signs) = &self.signs
            && signs.text.as_deref().is_some_and(|t| t.chars().count() > 12 || t.chars().any(char::is_control))
        {
            return Err("`signs.text` is one line of up to 12 characters".into());
        }
        if let Some(r) = self.rounding
            && !(1..=6).contains(&r)
        {
            return Err(format!("`rounding` is 1, 2 or 3 (to the nearest 10, 100 or 1000 in its units) up to 6, not {r}"));
        }
        if let Some(c) = &self.display.currency
            && (c.chars().count() > 8 || c.contains(['\n', '\r']))
        {
            return Err("`currency` is one line of up to 8 characters, such as `$` or `€`".into());
        }
        for (name, o) in &self.display.formats {
            if crate::units::Quantity::from_name(name).is_none() {
                return Err(format!("`display.formats` names `{name}`, which is not a quantity"));
            }
            if let Some(s) = &o.symbol
                && (s.chars().count() > 12 || s.contains(['\n', '\r']))
            {
                return Err(format!("`display.formats.{name}.symbol` is one line of up to 12 characters"));
            }
            if o.rounding.is_some_and(|r| !(1..=6).contains(&r)) {
                return Err(format!("`display.formats.{name}.rounding` is 1 to 6, before the point"));
            }
            if o.decimals.is_some_and(|d| d > 6) {
                return Err(format!("`display.formats.{name}.decimals` is 0 to 6"));
            }
        }
        self.classification.check()?;
        if let Some(lw) = &self.line_weights {
            lw.check()?;
        }
        if self.standards.len() > crate::standards::MAX_STANDARDS {
            return Err(format!(
                "the project has {} technical standards; it holds up to {}",
                self.standards.len(),
                crate::standards::MAX_STANDARDS
            ));
        }
        for (name, definition) in &self.standards {
            if name != &definition.name {
                return Err(format!("technical standard `{name}` calls itself `{}`; the project names it by its key", definition.name));
            }
            if crate::standards::TechnicalStandard::from_code(name).is_some() {
                return Err(format!("technical standard `{name}`: that is a code or name of a built-in standard; name it another way"));
            }
            definition.check()?;
        }
        if let Some(crate::standards::StandardRef::Custom(name)) = &self.standard {
            let Some(definition) = self.standards.get(name) else {
                return Err(format!("the project follows technical standard `{name}`, which it doesn't hold"));
            };
            for n in definition.level_heads.keys() {
                if !self.level_types.contains_key(n) {
                    return Err(format!(
                        "technical standard `{name}` owns level type `{n}`, which the project doesn't hold: apply the standard"
                    ));
                }
            }
            for n in definition.spot_elevations.keys() {
                if !self.spot_elevation_types.contains_key(n) {
                    return Err(format!(
                        "technical standard `{name}` owns spot elevation type `{n}`, which the project doesn't hold: apply the standard"
                    ));
                }
            }
            for n in definition.section_types.keys() {
                if !self.section_types.contains_key(n) {
                    return Err(format!(
                        "technical standard `{name}` owns section type `{n}`, which the project doesn't hold: apply the standard"
                    ));
                }
            }
            for n in definition.elevation_types.keys() {
                if !self.elevation_types.contains_key(n) {
                    return Err(format!(
                        "technical standard `{name}` owns elevation type `{n}`, which the project doesn't hold: apply the standard"
                    ));
                }
            }
            for n in definition.text_types.keys() {
                if !self.text_types.contains_key(n) {
                    return Err(format!(
                        "technical standard `{name}` owns text type `{n}`, which the project doesn't hold: apply the standard"
                    ));
                }
            }
            for n in definition.annotation_families.keys() {
                if !self.families.contains_key(n) {
                    return Err(format!(
                        "technical standard `{name}` owns annotation family `{n}`, which the project doesn't hold: apply the standard"
                    ));
                }
            }
        }
        self.codes.check()?;
        for (c, style) in &self.object_styles {
            crate::styles::known_standard(c)?;
            style.check(c)?;
        }
        for (n, p) in &self.line_patterns {
            if n.eq_ignore_ascii_case(lines::SOLID) {
                return Err(format!("line pattern `{n}`: {} is a line with no pattern; name it another way", lines::SOLID));
            }
            p.check(n)?;
        }
        for (n, s) in &self.line_styles {
            s.check(n, &self.line_patterns)?;
        }
        for (n, p) in &self.fill_patterns {
            p.check(n)?;
        }
        for (n, t) in &self.region_types {
            t.check(n, &self.fill_patterns)?;
        }
        for (n, t) in &self.text_types {
            t.check(n)?;
        }
        if self.reinforcement.len() > crate::reinforce::MAX_PRESETS {
            return Err(format!(
                "the project has {} reinforcement presets; it holds up to {}",
                self.reinforcement.len(),
                crate::reinforce::MAX_PRESETS
            ));
        }
        for (n, p) in &self.reinforcement {
            p.check(n)?;
        }
        if self.print_sets.len() > crate::printset::MAX_SETS {
            return Err(format!("the project has {} print sets; it holds up to {}", self.print_sets.len(), crate::printset::MAX_SETS));
        }
        for (n, p) in &self.print_sets {
            p.check(n)?;
        }
        if self.publish_sets.len() > crate::publish::MAX_SETS {
            return Err(format!(
                "the project has {} publishing sets; it holds up to {}",
                self.publish_sets.len(),
                crate::publish::MAX_SETS
            ));
        }
        for (n, p) in &self.publish_sets {
            p.check(n)?;
        }
        for (n, t) in &self.dimension_types {
            t.check(n)?;
        }
        for (n, t) in &self.grid_types {
            t.check(n, &self.line_patterns)?;
            self.check_heading_family(&t.heading, &format!("grid type `{n}`"))?;
        }
        for (n, t) in &self.title_blocks {
            t.check(n)?;
            if let Some((i, l)) = t.logos.iter().enumerate().find(|(_, l)| !self.images.contains_key(&l.image)) {
                return Err(format!("title block `{n}`: logo {i} is of picture `{}`, which the project doesn't hold", l.image));
            }
        }
        crate::titleblock::check_values("the project's title fields", &self.title_values)?;
        if self.spot_coordinate_types.len() > crate::spots::MAX_TYPES {
            return Err(format!(
                "the project has {} spot coordinate types; it holds up to {}",
                self.spot_coordinate_types.len(),
                crate::spots::MAX_TYPES
            ));
        }
        for (n, t) in &self.spot_coordinate_types {
            t.check(n)?;
        }
        for (what, n, max) in [
            ("spot elevation types", self.spot_elevation_types.len(), crate::elevation_types::MAX_TYPES),
            ("level types", self.level_types.len(), crate::elevation_types::MAX_TYPES),
        ] {
            if n > max {
                return Err(format!("the project has {n} {what}; it holds up to {max}"));
            }
        }
        for (n, t) in &self.spot_elevation_types {
            t.check(n)?;
            self.check_heading_family(&t.heading, &format!("spot elevation type `{n}`"))?;
            if t.units.is_none() {
                crate::elevation_types::ElevationFormat { units: Some(self.units), decimals: t.decimals }
                    .check(&format!("spot elevation type `{n}` in this project"))?;
            }
        }
        for (n, t) in &self.level_types {
            t.check(n)?;
            self.check_heading_family(&t.heading, &format!("level type `{n}`"))?;
            if t.units.is_none() {
                crate::elevation_types::ElevationFormat { units: Some(self.units), decimals: t.decimals }
                    .check(&format!("level type `{n}` in this project"))?;
            }
        }
        for (what, n, max) in [
            ("section types", self.section_types.len(), crate::headings::MAX_TYPES),
            ("elevation types", self.elevation_types.len(), crate::headings::MAX_TYPES),
        ] {
            if n > max {
                return Err(format!("the project has {n} {what}; it holds up to {max}"));
            }
        }
        for (n, t) in &self.section_types {
            t.check(n)?;
            self.check_heading_family(&t.heading, &format!("section type `{n}`"))?;
            for (what, family) in [("start", &t.start_family), ("end", &t.end_family)] {
                if let Some(family) = family {
                    let h = crate::headings::Heading { family: Some(family.clone()), ..Default::default() };
                    self.check_heading_family(&h, &format!("section type `{n}` {what}"))?;
                }
            }
        }
        for (n, t) in &self.elevation_types {
            t.check(n)?;
            self.check_heading_family(&t.heading, &format!("elevation type `{n}`"))?;
        }
        for (id, e) in self.elements.iter() {
            match e {
                Element::Section(v) => {
                    if let Some(t) = &v.type_name
                        && !self.section_types.contains_key(t)
                    {
                        return Err(format!("section {id}: there's no section type `{t}`"));
                    }
                    if self.adopt_dimension_types
                        && let Some(wanted) = self.adopted_section_type_name()
                    {
                        let actual = v.type_name.as_deref().unwrap_or("none");
                        let holds = match &v.type_name {
                            Some(t) => t == &wanted,
                            None => crate::headings::default_section_type(&self.section_types) == Some(&wanted),
                        };
                        if !holds {
                            return Err(self.adopted_annotation_error(&format!("section {id}"), "section type", actual, &wanted));
                        }
                    }
                }
                Element::Elevation(v) => {
                    if let Some(t) = &v.type_name
                        && !self.elevation_types.contains_key(t)
                    {
                        return Err(format!("elevation {id}: there's no elevation type `{t}`"));
                    }
                    if self.adopt_dimension_types
                        && let Some(wanted) = self.adopted_elevation_type_name()
                    {
                        let actual = v.type_name.as_deref().unwrap_or("none");
                        let holds = match &v.type_name {
                            Some(t) => t == &wanted,
                            None => crate::headings::default_elevation_type(&self.elevation_types) == Some(&wanted),
                        };
                        if !holds {
                            return Err(self.adopted_annotation_error(&format!("elevation {id}"), "elevation type", actual, &wanted));
                        }
                    }
                }
                _ => {}
            }
        }
        self.check_section_numbers()?;
        crate::electrical::check(self)?;
        if let Some(g) = &self.georeference {
            g.check().map_err(|e| format!("the project's georeference: {e}"))?;
        }
        self.coordinates.check()?;
        for (n, x) in &self.materials {
            for p in x.fills() {
                if !self.fill_patterns.contains_key(p) {
                    return Err(format!("material `{n}`: there's no fill pattern `{p}`"));
                }
            }
        }
        for (kind, groups) in [(crate::groups::Kind::Detail, &self.detail_groups), (crate::groups::Kind::Model, &self.model_groups)] {
            for (n, g) in groups {
                let what = format!("{} group `{n}`", kind.name());
                text(&what, "name", n)?;
                if g.members.is_empty() || g.members.len() > crate::groups::MAX_MEMBERS {
                    return Err(format!("{what}: it holds {} members; it holds 1 to {}", g.members.len(), crate::groups::MAX_MEMBERS));
                }
                let mut seen = BTreeSet::new();
                for (i, m) in g.members.iter().enumerate() {
                    let who = format!("{what} member {i}");
                    match crate::groups::kind_of(&m.element) {
                        Ok(k) if k == kind => {}
                        Ok(_) => return Err(format!("{who}: a {} can't be in a {} group", m.element.category(), kind.name())),
                        Err(why) => return Err(format!("{who}: a {} can't be in a group: {why}", m.element.category())),
                    }
                    if !m.guid.is_nil() && !seen.insert(m.guid) {
                        return Err(format!("{who}: its GUID {} is another member's", m.guid));
                    }
                    if kind == crate::groups::Kind::Detail {
                        self.annotation_ok(&who, &m.element)?;
                    }
                }
                if kind == crate::groups::Kind::Detail && !g.levels.is_empty() {
                    return Err(format!("{what}: a detail group stands in a view, and has no storeys"));
                }
                for (k, st) in g.levels.iter().enumerate() {
                    coord(&format!("{what} storey {k}"), st.height)?;
                    if st.above > 10_000 {
                        return Err(format!("{what} storey {k}: {} levels above is past any project", st.above));
                    }
                }
                if g.levels.first().is_some_and(|st| st.above != 0 || st.height != 0.0) {
                    return Err(format!("{what}: its first storey is its own level, 0 above it"));
                }
            }
        }
        for (cat, map) in [("door", &self.types.door), ("window", &self.types.window)] {
            for (n, t) in map {
                size(&format!("{cat} type `{n}` width"), t.width)?;
                size(&format!("{cat} type `{n}` height"), t.height)?;
                coord(&format!("{cat} type `{n}` sill"), t.sill)?;
                if cat == "window"
                    && let Some(op) = t.operation.filter(|op| op.industrial())
                {
                    return Err(format!(
                        "window type `{n}`: `{}` is a door's operation, a gate's; give the window another, or make it a door type",
                        op.name()
                    ));
                }
            }
        }
        if self.images.len() > MAX_IMAGES {
            return Err(format!("the project has {} pictures; it holds up to {MAX_IMAGES}", self.images.len()));
        }
        for id in self.images.keys() {
            text(&format!("picture `{id}`"), "id", id)?;
        }
        if let Some(id) = self.pdfs.keys().find(|id| !self.images.contains_key(*id)) {
            return Err(format!("PDF `{id}` has no picture of its page among the project's pictures"));
        }
        if self.clouds.len() > crate::cloud::MAX_CLOUDS {
            return Err(format!("the project has {} scans; it holds up to {}", self.clouds.len(), crate::cloud::MAX_CLOUDS));
        }
        let held: usize = self.clouds.values().map(crate::cloud::Cloud::len).sum();
        if held > crate::cloud::MAX_CLOUD_POINTS {
            return Err(format!("the project's scans hold {held} points; it holds up to {}", crate::cloud::MAX_CLOUD_POINTS));
        }
        for name in self.clouds.keys() {
            text(&format!("scan `{name}`"), "name", name)?;
        }
        if self.cads.len() > crate::cad::MAX_CADS {
            return Err(format!("the project has {} CAD drawings; it holds up to {}", self.cads.len(), crate::cad::MAX_CADS));
        }
        let held: usize = self.cads.values().map(Cad::len).sum();
        if held > crate::cad::MAX_HELD {
            return Err(format!("the project's CAD drawings hold {held} bytes; it holds up to {}", crate::cad::MAX_HELD));
        }
        for name in self.cads.keys() {
            text(&format!("CAD drawing `{name}`"), "name", name)?;
        }
        for (n, x) in &self.materials {
            text(&format!("material `{n}`"), "name", n)?;
            if n.trim().is_empty() {
                return Err("a material needs a name".into());
            }
            if x.transparency > 100 {
                return Err(format!("material `{n}`: transparency is a percent, 0 to 100, not {}", x.transparency));
            }
            if let Some(t) = &x.texture {
                t.check(&self.images).map_err(|e| format!("material `{n}`: texture: {e}"))?;
            }
            for (what, f) in [("cut", &x.cut_image), ("surface", &x.surface_image)] {
                if let Some(f) = f {
                    f.check_fill(&self.images).map_err(|e| format!("material `{n}`: {what} image fill: {e}"))?;
                }
            }
        }
        for (n, f) in &self.families {
            text(&format!("family `{n}`"), "name", n)?;
            if n.trim().is_empty() {
                return Err("a family needs a name".into());
            }
            f.check_in(&|m| self.materials.contains_key(m), &mut vec![n.clone()], &mut 0).map_err(|e| format!("family `{n}`: {e}"))?;
        }
        self.check_shared_parameters()?;
        if self.parameters.len() > MAX_PROJECT_PARAMETERS {
            return Err(format!("the project has {} parameters; it holds up to {MAX_PROJECT_PARAMETERS}", self.parameters.len()));
        }
        // The dictionaries its parameters came from: as many as a project keeps, each named, with where it was.
        if self.dictionaries.len() > crate::parameters::MAX_DICTIONARIES {
            return Err(format!(
                "the project keeps up to {} dictionaries, not {}",
                crate::parameters::MAX_DICTIONARIES,
                self.dictionaries.len()
            ));
        }
        for (n, d) in &self.dictionaries {
            text(&format!("dictionary `{n}`"), "name", n)?;
            if n.trim().is_empty() {
                return Err("a dictionary needs a name".into());
            }
            if d.path.chars().count() > MAX_TEXT || d.version.chars().count() > MAX_TEXT {
                return Err(format!("dictionary `{n}`: its path and its version hold up to {MAX_TEXT} characters each"));
            }
        }
        // What files imported call categories, each to one of a parameter's or none: as many as a project has parameters.
        if self.parameter_map.len() > MAX_PROJECT_PARAMETERS {
            return Err(format!(
                "the project maps up to {MAX_PROJECT_PARAMETERS} categories of other files, not {}",
                self.parameter_map.len()
            ));
        }
        for (raw, ours) in &self.parameter_map {
            text("a category of another file", "name", raw)?;
            if let Some(c) = ours.as_ref().filter(|c| !PARAMETER_CATEGORIES.contains(&c.as_str())) {
                return Err(format!(
                    "`{raw}` maps to `{c}`, which isn't a category a parameter is for; one of {}",
                    PARAMETER_CATEGORIES.join(", ")
                ));
            }
        }
        for (n, p) in &self.parameters {
            let who = format!("parameter `{n}`");
            if !crate::family::nameable(n) {
                return Err(format!("{who}: a name starts with a letter and holds letters, digits, `_` and spaces, up to {MAX_TEXT}"));
            }
            if crate::paint::reserved(n) || phasing::reserved(n) || crate::massing::reserved(n) {
                return Err(format!(
                    "{who}: elements hold their phase, their design option, their paint and their mass under that name; name it otherwise"
                ));
            }
            if p.categories.is_empty() {
                return Err(format!("{who}: it needs a category: one of {}", PARAMETER_CATEGORIES.join(", ")));
            }
            if p.description.chars().count() > MAX_TEXT {
                return Err(format!("{who}: a description holds up to {MAX_TEXT} characters"));
            }
            if let Some(u) = &p.group {
                u.check(&who)?;
            }
            // Said to be other parameters (merged from them): a GUID once each, never its own.
            if p.same_as.len() > MAX_PROJECT_PARAMETERS {
                return Err(format!("{who}: it is said to be up to {MAX_PROJECT_PARAMETERS} other parameters"));
            }
            let own = self.library.guid(&crate::library::Kind::Parameter, n);
            if p.same_as.iter().enumerate().any(|(i, g)| Some(*g) == own || p.same_as[..i].contains(g)) {
                return Err(format!("{who}: `same_as` holds its own GUID, or one GUID twice"));
            }
            if let Some(d) = p.dictionary.as_ref().filter(|d| !self.dictionaries.contains_key(*d)) {
                return Err(format!("{who}: there's no dictionary `{d}`; make it a project parameter with `dictionary` null"));
            }
            if let Some(c) = p.categories.iter().find(|c| !PARAMETER_CATEGORIES.contains(&c.as_str())) {
                return Err(format!("{who}: `{c}` isn't a category it can be for; there are {}", PARAMETER_CATEGORIES.join(", ")));
            }
            if let Some(c) = p.categories.iter().find(|c| crate::schedule::own_field(c, n)) {
                return Err(format!("{who}: {c}s have a `{n}` of their own; name it otherwise"));
            }
            if p.categories.iter().any(|c| c == "component")
                && let Some(f) = crate::parameters::family_clash(self, n, p)
            {
                return Err(format!("{who}: family `{f}` has a parameter of that name; name it otherwise"));
            }
            p.check_ifc().map_err(|e| format!("{who}: {e}"))?;
            if p.scope == Scope::Type {
                if let Some(c) = p.categories.iter().find(|c| crate::parameters::TYPELESS.contains(&c.as_str())) {
                    return Err(format!(
                        "{who}: {c}s have no types, so it can't be a type parameter for them; make it an instance parameter or take {c} off"
                    ));
                }
            } else if !p.type_values.is_empty() {
                return Err(format!("{who}: it holds values of types and isn't a type parameter"));
            }
            if let Some(v) = p.type_values.values().find(|v| !p.holds(v)) {
                return Err(format!("{who}: a type's value {v} isn't what it holds"));
            }
        }
        crate::materials::check(self)?;
        graphics::check_project(self)?;
        phasing::check_project(self)?;
        crate::curtain::check(self)?;
        for (cat, n, thickness, layers) in self.layered_types() {
            let who = format!("{cat} type `{n}`");
            // A curtain wall type is as thick as its panels and mullions make it: one of neither (Revit's of empty panels and no
            // mullions, whose panels and mullions an import brings in on their own) is 0 mm thick.
            if cat == "wall" && self.types.wall.get(n).is_some_and(|t| t.curtain.is_some()) {
                coord(&format!("{who} thickness"), thickness)?;
            } else {
                size(&format!("{who} thickness"), thickness)?;
            }
            if layers.len() > MAX_LAYERS {
                return Err(format!("{who}: more than {MAX_LAYERS} layers"));
            }
            for (i, l) in layers.iter().enumerate() {
                let what = format!("{who} layer {}", i + 1);
                text(&what, "material", &l.material)?;
                if !l.material.is_empty() && !self.materials.contains_key(&l.material) {
                    return Err(format!("{what}: material `{}` isn't in the library; add it with `material`", l.material));
                }
                match l.function {
                    Function::Membrane if l.thickness == 0.0 => {}
                    _ => size(&format!("{what} thickness"), l.thickness)?,
                }
            }
            match layers.iter().filter(|l| l.variable).count() {
                0 => {}
                _ if matches!(cat, "wall" | "ceiling" | "toposolid" | "ramp") => {
                    return Err(format!("{who}: only a floor's or a roof's layer can be variable, to take up a shaped top's falls"));
                }
                1 => {}
                n => return Err(format!("{who}: {n} variable layers; a type has one variable layer at most")),
            }
            if let Some((i, l)) = layers.iter().enumerate().find(|(_, l)| l.framed && l.function != Function::Structure) {
                return Err(format!(
                    "{who} layer {}: only a structure layer holds the framing members, and this one is {:?}; mark a structure layer",
                    i + 1,
                    l.function
                ));
            }
            if let n @ 2.. = layers.iter().filter(|l| l.framed).count() {
                return Err(format!("{who}: {n} layers hold the framing members; mark one structure layer at most"));
            }
            let sum: f64 = layers.iter().map(|l| l.thickness).sum();
            if !layers.is_empty() && (sum - thickness).abs() > 1e-6 {
                return Err(format!("{who}: its layers add up to {sum} mm, not its thickness, {thickness} mm"));
            }
        }
        for (cat, types) in
            [("column", &self.types.column), ("structural column", &self.types.structural_column), ("footing", &self.types.footing)]
        {
            for (n, t) in types {
                size(&format!("{cat} type `{n}` width"), t.width)?;
                size(&format!("{cat} type `{n}` depth"), t.depth)?;
                if let Some(p) = &t.profile {
                    if cat != "structural column" {
                        return Err(format!("{cat} type `{n}`: a steel section is a structural column's or a beam's, not a {cat}'s"));
                    }
                    p.check(&format!("{cat} type `{n}`"), t.width, t.depth, t.round)?;
                }
            }
        }
        for (cat, types) in &self.types.runs {
            if !RUN_CATEGORIES.contains(&cat.as_str()) {
                return Err(format!("`{cat}` has no run types; there are {}", RUN_CATEGORIES.join(", ")));
            }
            for (n, t) in types {
                let who = format!("{cat} type `{n}`");
                size(&format!("{who} width"), t.width)?;
                size(&format!("{who} depth"), t.depth)?;
                if t.round && t.depth != t.width {
                    return Err(format!("{who}: a round section is as deep as it is wide ({} mm), not {} mm", t.width, t.depth));
                }
                if let Some(p) = &t.profile {
                    if cat != "beam" {
                        return Err(format!("{who}: a steel section is a structural column's or a beam's, not a {cat}'s"));
                    }
                    p.check(&who, t.width, t.depth, t.round)?;
                }
                if let Some(section) = t.clear_section {
                    section.check(&who, cat, t)?;
                }
                text(&who, "material", &t.material)?;
                if !t.material.is_empty() && !self.materials.contains_key(&t.material) {
                    return Err(format!("{who}: material `{}` isn't in the library; add it with `material`", t.material));
                }
            }
        }
        for (n, t) in &self.types.stair {
            self.check_stair_type(n, t)?;
        }
        for (n, t) in &self.types.railing {
            crate::railings::check_type(self, n, t)?;
        }
        for (n, t) in &self.types.framing {
            crate::framing::check_type(self, n, t)?;
        }
        for (n, t) in self.types.wall.iter() {
            crate::framing::check_wall_type(self, n, t)?;
        }
        for (n, t) in &self.types.room {
            let who = format!("room type `{n}`");
            if let Some(f) = &t.floor {
                known(&format!("{who}'s floor"), f, &self.types.floor)?;
            }
            if let Some(c) = &t.ceiling {
                known(&format!("{who}'s ceiling"), c, &self.types.ceiling)?;
            }
            coord(&format!("{who} floor offset"), t.floor_offset)?;
            coord(&format!("{who} ceiling offset"), t.ceiling_offset)?;
        }
        for (n, t) in &self.types.ceiling {
            // A finer grid would draw a line every few pixels, and millions over a large ceiling.
            if !(t.grid == 0.0 || (100.0..=MAX_COORD).contains(&t.grid)) {
                return Err(format!("ceiling type `{n}`: grid {} mm; its tiles are 100 mm or wider, or 0 for none", t.grid));
            }
        }
        let t = match self.tally_on_every_core().filter(|_| !cfg!(test) || !ONE_BY_ONE.with(std::cell::Cell::get)) {
            Some(t) => t,
            // The way it always was, which says the first thing wrong in the order of the ids.
            None => {
                let mut t = Tally::default();
                for (&id, e) in &self.elements {
                    self.check_element(id, e, &mut t)?;
                }
                t
            }
        };
        self.check_shared(&t)?;
        // Last, so what a rule above says of a reference comes first.
        self.check_ids()
    }

    /// The elements' tally as [`Model::check`] goes through them, made on every core: each part of the elements checked on its
    /// own, the parts' tallies then put together in the order of the ids. None for a small project, or wherever anything is
    /// wrong or two parts hold what the whole may hold once (a name, a view placed, the project's information): the check then
    /// goes through them one by one, so what it says is what it always said (`a_check_on_every_core_..` holds the two together).
    pub(super) fn tally_on_every_core(&self) -> Option<Tally<'_>> {
        use rayon::prelude::*;
        if self.elements.len() < 20_000 {
            return None;
        }
        let all: Vec<(Id, &Element)> = self.elements.iter().map(|(id, e)| (*id, e)).collect();
        let parts: Vec<Option<Tally<'_>>> = all
            .par_chunks(4096)
            .map(|chunk| {
                let mut t = Tally::default();
                chunk.iter().try_for_each(|(id, e)| self.check_element(*id, e, &mut t)).ok().map(|()| t)
            })
            .collect();
        let mut whole = Tally::default();
        for part in parts {
            whole.join(part?)?;
        }
        Some(whole)
    }

    /// What [`Model::check`] says is wrong with each element on its own, in the order of the ids, on every core: what an
    /// element breaks of its own rules, the others' held as they are. What elements may hold once between them (a name, a
    /// view placed) and what the project holds isn't asked: [`Model::check`] still says that. An import leaves out at once
    /// what this finds, rather than checking the whole model again for each (`import::from_step`).
    pub(crate) fn element_errors(&self) -> Vec<(Id, String)> {
        use rayon::prelude::*;
        let all: Vec<(Id, &Element)> = self.elements.iter().map(|(id, e)| (*id, e)).collect();
        all.par_chunks(1024)
            .flat_map_iter(|chunk| {
                chunk.iter().filter_map(|(id, e)| self.check_element(*id, e, &mut Tally::default()).err().map(|why| (*id, why)))
            })
            .collect()
    }

    /// What [`Model::check`] asks of what the elements it went through hold in common.
    pub(super) fn check_shared(&self, t: &Tally) -> Result<(), String> {
        if let Some(n) = t.view_names.intersection(&t.level_names).next() {
            return Err(format!("a view is named `{n}`, as a level is; name it otherwise"));
        }
        for (host, v) in &t.spans {
            // Openings share a wall's place only where they share its height too: one over the other is not an overlap, and a
            // storefront wall with a window a storey is a wall whose windows overlap in plan alone.
            for (i, a) in v.iter().enumerate() {
                for b in v.iter().skip(i + 1) {
                    if b.start > a.end + TOL {
                        break;
                    }
                    if a.end > b.start + TOL && a.head > b.sill + TOL && b.head > a.sill + TOL {
                        return Err(format!("{} {} and {} {} overlap in wall {host}", self.cat(a.id), a.id, self.cat(b.id), b.id));
                    }
                }
            }
        }
        Ok(())
    }

    /// The number a section's or an elevation's head prints is unique among its kind, as [`Model::check`] asks. Kept apart
    /// from the element walk so a changed section or elevation can be held to it without checking the whole model.
    pub(super) fn check_section_numbers(&self) -> Result<(), String> {
        let mut section_numbers = BTreeSet::new();
        let mut elevation_numbers = BTreeSet::new();
        for (id, e) in self.elements.iter() {
            match e {
                Element::Section(v) => {
                    if let Some(n) = &v.number {
                        if n.trim().is_empty() {
                            return Err(format!("section {id}: its number is empty"));
                        }
                        if !section_numbers.insert(n.clone()) {
                            return Err(format!("section {id}: its number `{n}` is another section's"));
                        }
                    }
                }
                Element::Elevation(v) => {
                    if let Some(n) = &v.number {
                        if n.trim().is_empty() {
                            return Err(format!("elevation {id}: its number is empty"));
                        }
                        if !elevation_numbers.insert(n.clone()) {
                            return Err(format!("elevation {id}: its number `{n}` is another elevation's"));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
