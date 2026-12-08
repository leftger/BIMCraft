#[allow(unused_imports)]
use super::*;

pub(super) fn match_properties(s: &mut Session, p: &Value) -> R {
    let c = "match_properties";
    let m = &s.model;
    let from = element_id(c, m, p.get("from").ok_or_else(|| bad(c, "`from` (an element id or GUID) is required"))?)?;
    let source = m.elements.get(from).ok_or_else(|| bad(c, format!("no element {from}")))?;
    let v = serde_json::to_value(source).map_err(|e| bad(c, e))?;
    let typ =
        v.get("type").and_then(Value::as_str).filter(|t| !t.is_empty()).ok_or_else(|| bad(c, format!("element {from} has no type")))?;
    let mut fields = json!({"type": typ});
    if let Some(family) = v.get("family").and_then(Value::as_str) {
        fields["family"] = json!(family);
    }
    let (matched, skipped): (Vec<Id>, Vec<Id>) = ids_param(c, m, p)?
        .into_iter()
        .filter(|id| *id != from)
        .partition(|id| m.elements.get(*id).is_some_and(|e| e.category() == source.category()));
    if matched.is_empty() {
        return Err(bad(c, format!("none of the elements is in the category of element {from} ({})", source.category())));
    }
    fields["ids"] = json!(matched);
    modify(s, &fields)?;
    Ok(json!({"modified": matched, "skipped": skipped}))
}

pub(super) fn pin(s: &mut Session, p: &Value) -> R {
    let c = "pin";
    let ids = ids_param(c, &s.model, p)?;
    let added: Vec<Guid> = ids.iter().filter(|id| !s.model.is_pinned(**id)).map(|id| s.model.guid(*id)).collect();
    if !added.is_empty() {
        s.model_mut().pinned.extend(added);
    }
    Ok(json!({"pinned": ids}))
}

pub(super) fn unpin(s: &mut Session, p: &Value) -> R {
    let c = "unpin";
    let ids = ids_param(c, &s.model, p)?;
    let removed: Vec<Guid> = ids.iter().filter(|id| s.model.is_pinned(**id)).map(|id| s.model.guid(*id)).collect();
    if !removed.is_empty() {
        let m = s.model_mut();
        for g in removed {
            m.pinned.remove(&g);
        }
    }
    Ok(json!({"unpinned": ids}))
}

/// `patch` merged into `into`, as JSON Merge Patch (RFC 7386) does: objects merge key by key, a
/// null removes its key, anything else replaces what was there.
pub(super) fn merge(into: &mut Value, patch: &Value) {
    let Value::Object(b) = patch else {
        *into = patch.clone();
        return;
    };
    // Into what isn't an object yet, a new one: its nulls are values taken away, never kept.
    if !into.is_object() {
        *into = Value::Object(Map::new());
    }
    if let Value::Object(a) = into {
        for (k, v) in b {
            if v.is_null() {
                a.remove(k);
            } else {
                merge(a.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
    }
}

/// `p` to the micron: what a point meant to be exact is, without float noise.
pub(crate) fn micron(p: P2) -> P2 {
    // `+ 0.0`: no `-0` in files.
    P2((p.0 * 1e3).round() / 1e3 + 0.0, (p.1 * 1e3).round() / 1e3 + 0.0)
}

/// How a command takes elements: through `map`, a translation, a turn or a mirror. A translation
/// slides a door or window on its own along its wall by `slide`; a mirror flips the way doors and
/// windows face, as a mirror image does.
pub(crate) struct Motion<'a> {
    pub(crate) map: &'a dyn Fn(P2) -> P2,
    pub(crate) slide: Option<P2>,
    pub(crate) mirror: bool,
}

/// The element taken by `mo`. Levels have no place in plan; a door or window on its own goes
/// only along its wall, by a translation, else only with its wall.
pub(crate) fn transformed(c: &str, m: &Model, id: Id, mo: &Motion, with: &BTreeSet<Id>) -> Result<Element, String> {
    let e = m.elements.get(id).cloned().ok_or_else(|| bad(c, format!("no element {id}")))?;
    transform(c, m, e, id, mo, with)
}

/// Element `e`, element `id` of `m` or a detail group's member, taken by `mo`, as [`transformed`].
pub(crate) fn transform(c: &str, m: &Model, mut e: Element, id: Id, mo: &Motion, with: &BTreeSet<Id>) -> Result<Element, String> {
    let f = mo.map;
    let within = |g: Guid| m.elements.id(g).is_some_and(|i| with.contains(&i));
    let category = e.category();
    // Its sketch goes with it, line for line.
    if let Some(lines) = e.sketch_mut() {
        lines.iter_mut().for_each(|l| *l = l.map(f));
    }
    match &mut e {
        Element::Level(_) => return Err(bad(c, format!("level {id} has no place in plan; change its elevation, or add a level"))),
        Element::Sheet(_) => return Err(bad(c, format!("sheet {id} has no place in plan; move the views on it"))),
        Element::Schedule(_) | Element::PanelSchedule(_) | Element::RebarDetail(_) | Element::PlanView(_) => {
            return Err(bad(c, format!("{category} {id} has no place in plan; move its viewport on its sheet")));
        }
        // A callout moves with its fragment: its boundary, its mark and the region its view shows, together.
        Element::DetailView(v) => {
            let o = f(P2(0.0, 0.0));
            let moved = (f(P2(1.0, 0.0)) - o).dist(P2(1.0, 0.0)) < 1e-9 && (f(P2(0.0, 1.0)) - o).dist(P2(0.0, 1.0)) < 1e-9;
            if mo.mirror || !moved {
                return Err(bad(c, format!("callout {id} moves with its fragment; it can't be turned or mirrored")));
            }
            v.region = [v.region[0] + o, v.region[1] + o];
            v.mark = v.mark.map(|m| m + o);
        }
        Element::ProjectInfo(_) => {
            return Err(bad(c, format!("{id} is the project's information, which has no place in plan; a project has one")));
        }
        // A camera view has a place in plan: its mark. The camera goes as a whole (the plan point of its eye and its
        // target, each keeping its height), so moving, copying, turning or mirroring it keeps it looking the same way.
        Element::View3D(v) => match v.camera {
            Some(cam) => {
                let lift = |p: [f64; 3]| {
                    let q = f(P2(p[0], p[1]));
                    [q.0, q.1, p[2]]
                };
                v.camera = Some(crate::model::ViewCamera { eye: lift(cam.eye), target: lift(cam.target) });
            }
            None => return Err(bad(c, format!("view3d {id} has no place in plan; move its viewport on its sheet"))),
        },
        Element::CadImport(ci) => {
            if mo.mirror {
                return Err(bad(
                    c,
                    format!("CAD import {id} can't be mirrored; mirror it in the program that made the drawing, or turn it"),
                ));
            }
            (ci.at, ci.angle) = turned(f, ci.at, ci.angle);
        }
        Element::Image(im) => {
            // It stands square to the plan: turned, its middle goes round and it stays upright. Mirrored about an upright
            // line it flips left to right, about a level one top to bottom.
            if mo.mirror {
                let (o, x, y) = (f(im.at), f(im.at + P2(1.0, 0.0)), f(im.at + P2(0.0, 1.0)));
                let (ex, ey) = (x - o, y - o);
                if (ex.0 + 1.0).abs() < 1e-6 && (ey.1 - 1.0).abs() < 1e-6 {
                    im.flip_x = !im.flip_x;
                } else if (ex.0 - 1.0).abs() < 1e-6 && (ey.1 + 1.0).abs() < 1e-6 {
                    im.flip_y = !im.flip_y;
                } else {
                    return Err(bad(
                        c,
                        format!("image {id} is mirrored about an upright or a level line only: it stands square to the plan"),
                    ));
                }
            }
            im.at = f(im.at);
        }
        Element::PointCloud(pc) => {
            if mo.mirror {
                return Err(bad(c, format!("point cloud {id} can't be mirrored: a scan is what was measured; move it or turn it")));
            }
            (pc.at, pc.angle) = turned(f, pc.at, pc.angle);
        }
        Element::Text(n) => {
            let (at, angle) = turned(f, n.at, n.angle);
            // A mirrored note still reads the right way round.
            (n.at, n.angle) = (at, if mo.mirror { n.angle } else { angle });
            n.leader = n.leader.map(f);
        }
        Element::Annotation(a) => {
            let (at, angle) = turned(f, a.at, a.angle);
            // A mirrored annotation keeps its lettering readable, as a note does.
            (a.at, a.angle) = (at, if mo.mirror { a.angle } else { angle });
            a.mirrored ^= mo.mirror;
        }
        Element::Table(t) => t.at = f(t.at),
        Element::Spot(sp) => {
            sp.at = f(sp.at);
            sp.end = sp.end.map(f);
        }
        Element::NorthArrow(n) => n.at = f(n.at),
        Element::DetailLine(l) => l.curve = l.curve.map(|p| micron(f(p))),
        // Its sketch went with it, above; its pattern goes too.
        Element::FilledRegion(r) => (r.pattern_origin, r.pattern_angle) = turned(f, r.pattern_origin, r.pattern_angle),
        // Its members go with it; a mirror image is its type's, flipped.
        Element::DetailGroup(g) => {
            (g.at, g.angle) = turned(f, g.at, g.angle);
            g.mirrored ^= mo.mirror;
        }
        Element::ModelGroup(g) => {
            (g.at, g.angle) = turned(f, g.at, g.angle);
            g.mirrored ^= mo.mirror;
        }
        Element::RepeatingDetail(r) => {
            (r.start, r.end) = (f(r.start), f(r.end));
            r.mirrored ^= mo.mirror;
        }
        // A link is moved and turned as a whole; its file stays as it is.
        // Placed by base points or shared coordinates, where it stands is worked out, never moved by hand.
        Element::Link(l) if !l.by.is_default() => {
            return Err(bad(
                c,
                format!(
                    "link `{}` stands by {}, worked out each time: `modify` it with `by: manual` (and `at`, `angle`) to place it by hand",
                    l.name,
                    if l.by == crate::link::By::Shared { "shared coordinates" } else { "base points" }
                ),
            ));
        }
        Element::Link(l) => (l.at, l.angle) = turned(f, l.at, l.angle),
        Element::Viewport(v) if mo.mirror => {
            return Err(bad(c, "a viewport is turned, not mirrored: use rotate"));
        }
        Element::Viewport(v) => {
            let (at, angle) = turned(f, v.at, v.angle);
            (v.at, v.angle) = (at, crate::model::normalize_angle(angle));
        }
        Element::Column(col) | Element::StructuralColumn(col) | Element::Footing(col) => (col.at, col.angle) = turned(f, col.at, col.angle),
        // A run keeps its heights at its ends; its section is the same either way round.
        crate::model::run_arm!(r) => (r.start, r.end) = (f(r.start), f(r.end)),
        // A mirror image is the family's, flipped. A tilt is taken before `angle`, which the mirror reflects across its own
        // line, so what is left of it is a reflection across the family's x and z: its directions' y the other way.
        Element::Component(cp) => {
            (cp.at, cp.angle) = turned(f, cp.at, cp.angle);
            cp.mirrored ^= mo.mirror;
            if let (true, Some(t)) = (mo.mirror, &mut cp.tilt) {
                t.iter_mut().for_each(|v| v[1] = -v[1]);
            }
        }
        // A mirror image turns the other way at its landings.
        Element::Stair(st) => {
            (st.start, st.angle) = turned(f, st.start, st.angle);
            // One drawn along a path goes with it, point by point; a mirror image's arcs and corners turn the other way.
            for seg in &mut st.path {
                seg.to = f(seg.to);
                if mo.mirror {
                    seg.arc = -seg.arc + 0.0;
                }
            }
            // One drawn by hand goes with it, riser by riser.
            for step in &mut st.sketch {
                step.riser = [f(step.riser[0]), f(step.riser[1])];
                step.outline = step.outline.iter().map(|q| f(*q)).collect();
                if mo.mirror {
                    step.riser.swap(0, 1);
                }
            }
            // And stands to the other side of its line.
            if mo.mirror {
                st.landings.iter_mut().for_each(|l| l.turn = -l.turn + 0.0);
                st.offset = -st.offset + 0.0;
                st.line = match st.line {
                    crate::model::StairLine::Left => crate::model::StairLine::Right,
                    crate::model::StairLine::Right => crate::model::StairLine::Left,
                    line => line,
                };
            }
        }
        Element::Ramp(Ramp { start, angle, landings, path, .. }) => {
            (*start, *angle) = turned(f, *start, *angle);
            path.iter_mut().for_each(|s| s.to = f(s.to));
            if mo.mirror {
                landings.iter_mut().for_each(|l| l.turn = -l.turn + 0.0);
                path.iter_mut().for_each(|s| s.arc = -s.arc + 0.0);
            }
        }
        Element::Railing(rl) => match rl.host {
            // Its stair's or ramp's, mirrored, its sides swap.
            Some(h) if within(h) => {
                if mo.mirror {
                    rl.side = rl.side.map(other_side);
                }
            }
            Some(_) => return Err(bad(c, format!("railing {id} goes only with its stair or ramp; select that too"))),
            None => rl.path.iter_mut().for_each(|q| *q = f(*q)),
        },
        // Its edges keep their numbers, its gables with them; a mirror image sweeps the other way.
        Element::Roof(r) => {
            r.boundary.iter_mut().chain(r.courtyards.iter_mut().flatten()).chain(r.openings.iter_mut().flatten()).for_each(|q| *q = f(*q));
            // A flat one's shape goes with it, each point at its height.
            r.shape.points.iter_mut().for_each(|x| x.at = f(x.at));
            r.shape.lines.iter_mut().for_each(|l| (l.a, l.b) = (f(l.a), f(l.b)));
            if let Some(x) = &mut r.extrusion {
                x.line = x.line.map(&f);
                if mo.mirror {
                    (x.from, x.to) = (-x.to, -x.from);
                }
            }
        }
        // A mirror image runs back the other way, so its exterior side is the mirror image of the old one.
        Element::Wall(w) => (w.start, w.end) = if mo.mirror { (f(w.end), f(w.start)) } else { (f(w.start), f(w.end)) },
        Element::Grid(g) => (g.start, g.end) = (f(g.start), f(g.end)),
        // Its line goes as a grid's, each end keeping its height; its `up` turns with it (a mirror image's too).
        Element::RefPlane(rp) => {
            let lift = |p: [f64; 3]| {
                let q = f(P2(p[0], p[1]));
                [q.0, q.1, p[2]]
            };
            // A direction, taken a long way out so the micron a point is kept to costs it nothing.
            const FAR: f64 = 1e6;
            let o = f(P2(0.0, 0.0));
            let up = f(P2(rp.up[0] * FAR, rp.up[1] * FAR));
            rp.up = [(up.0 - o.0) / FAR, (up.1 - o.1) / FAR, rp.up[2]];
            (rp.start, rp.end) = (lift(rp.start), lift(rp.end));
        }
        Element::RoomSeparator(rs) => (rs.start, rs.end) = (f(rs.start), f(rs.end)),
        Element::PropertyLine(pl) => pl.points.iter_mut().for_each(|q| *q = f(*q)),
        Element::Rebar(rb) => {
            for q in &mut rb.path {
                let moved = f(P2(q[0], q[1]));
                (q[0], q[1]) = (moved.0, moved.1);
            }
        }
        Element::Floor(fl) => {
            fl.boundary.iter_mut().chain(fl.openings.iter_mut().flatten()).for_each(|q| *q = f(*q));
            // A mirror turns the outline clockwise; floors keep theirs counter-clockwise.
            if mo.mirror {
                fl.boundary.reverse();
            }
            fl.arrow = fl.arrow.map(|a| a.map(f));
            (fl.pattern_origin, fl.pattern_angle) = turned(f, fl.pattern_origin, fl.pattern_angle);
            // Its shape's points and lines go with it, each at its height.
            fl.shape.points.iter_mut().for_each(|x| x.at = f(x.at));
            fl.shape.lines.iter_mut().for_each(|l| (l.a, l.b) = (f(l.a), f(l.b)));
        }
        Element::Ceiling(cl) => {
            cl.boundary.iter_mut().chain(cl.openings.iter_mut().flatten()).for_each(|q| *q = f(*q));
            if mo.mirror {
                cl.boundary.reverse();
            }
        }
        Element::Toposolid(t) => {
            t.boundary.iter_mut().for_each(|q| *q = f(*q));
            // A mirror turns the outline clockwise; a toposolid keeps it counter-clockwise.
            if mo.mirror {
                t.boundary.reverse();
            }
            t.shape.points.iter_mut().for_each(|x| x.at = f(x.at));
            t.shape.lines.iter_mut().for_each(|l| (l.a, l.b) = (f(l.a), f(l.b)));
            // Its top's pattern goes with it: turned as the element turns, moved as its origin moves.
            (t.pattern_origin, t.pattern_angle) = turned(f, t.pattern_origin, t.pattern_angle);
        }
        Element::Shaft(Shaft { boundary, openings, .. }) => {
            for ring in std::iter::once(boundary).chain(openings.iter_mut()) {
                ring.iter_mut().for_each(|q| *q = f(*q));
                if mo.mirror {
                    ring.reverse();
                }
            }
        }
        // Its top outline goes the same way, twin for twin.
        Element::Mass(Mass { boundary, top, .. }) => {
            for ring in std::iter::once(boundary).chain(top.as_mut()) {
                ring.iter_mut().for_each(|q| *q = f(*q));
                if mo.mirror {
                    ring.reverse();
                }
            }
        }
        // A frozen room's boundary goes with it.
        Element::Room(r) => {
            r.point = f(r.point);
            if let Some(k) = &mut r.kept {
                k.map(f);
            }
        }
        Element::Door(o) | Element::Window(o) if !within(o.host) => match (mo.slide, m.wall(o.host)) {
            (Some(by), Some(w)) => o.offset += by.dot((w.end - w.start).unit()),
            _ => return Err(bad(c, format!("{category} {id} turns and mirrors only with its wall; select the wall too"))),
        },
        Element::Door(_) | Element::Window(_) => {}
        Element::Dimension(d) => d.at = f(d.at),
        // In plan, its points and edges; their heights stay.
        Element::Dimension3D(d) => {
            let flat = |q: &mut [f64; 3]| {
                let P2(x, y) = f(P2(q[0], q[1]));
                (q[0], q[1]) = (x, y);
            };
            flat(&mut d.at);
            for r in &mut d.refs {
                flat(&mut r.at);
                if let Some(e) = &mut r.edge {
                    e.iter_mut().for_each(flat);
                }
            }
        }
        // A tag's place hangs on its door or window's: see `relocate` and `duplicate`.
        Element::Tag(_) => {}
        // A circuit has no place: it follows its board and its devices.
        Element::Circuit(_) => {}
        Element::Section(v) | Element::Elevation(v) => {
            (v.start, v.end, v.mark) = (f(v.start), f(v.end), v.mark.map(|q| micron(f(q))));
            // A mirror image of it looks the mirrored way round: to the left of its line again.
            if mo.mirror {
                std::mem::swap(&mut v.start, &mut v.end);
            }
            // The line an elevation looks at goes with it when it is carried along with other things; taken on its own
            // (or with other marks), the line stays and it looks at it from where it comes to stand.
            let marks = |id: &Id| matches!(m.elements.get(*id), Some(Element::Section(_) | Element::Elevation(_)));
            if !with.iter().all(marks) {
                v.reference = v.reference.map(|[a, b]| [micron(f(a)), micron(f(b))]);
            }
            crate::elevation::settle(v);
        }
        // A member's axis and section directions go with it; its heights stay.
        Element::FramingMember(mb) => {
            let lift = |p: [f64; 3]| {
                let q = f(P2(p[0], p[1]));
                [q.0, q.1, p[2]]
            };
            const FAR: f64 = 1e6;
            let o = f(P2(0.0, 0.0));
            let dir = |v: [f64; 3]| {
                let q = f(P2(v[0] * FAR, v[1] * FAR));
                [(q.0 - o.0) / FAR, (q.1 - o.1) / FAR, v[2]]
            };
            (mb.start, mb.end) = (lift(mb.start), lift(mb.end));
            mb.width_axis = dir(mb.width_axis);
            mb.depth_axis = dir(mb.depth_axis);
        }
        // A system's path, contour, holes and box go with it; its host stays where it is.
        Element::FramingSystem(sys) => {
            if let Some(path) = &mut sys.path {
                *path = path.map(f);
            }
            if let Some(outline) = &mut sys.outline {
                outline.iter_mut().for_each(|q| *q = f(*q));
                if mo.mirror {
                    outline.reverse();
                }
            }
            for hole in &mut sys.holes {
                hole.iter_mut().for_each(|q| *q = f(*q));
                if mo.mirror {
                    hole.reverse();
                }
            }
            if let Some(at) = &mut sys.at {
                let q = f(P2(at[0], at[1]));
                *at = [q.0, q.1];
            }
            if let Some([lo, hi]) = &mut sys.envelope {
                let a = f(P2(lo[0], lo[1]));
                let b = f(P2(hi[0], hi[1]));
                *lo = [a.0.min(b.0), a.1.min(b.1), lo[2]];
                *hi = [a.0.max(b.0), a.1.max(b.1), hi[2]];
            }
        }
    }
    Ok(e)
}

pub(super) fn other_side(s: Side) -> Side {
    match s {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
    }
}

/// Where `f` takes a point and the way `angle` degrees points from it.
pub(super) fn turned(f: &dyn Fn(P2) -> P2, at: P2, angle: f64) -> (P2, f64) {
    let (a, b) = (f(at), f(at + heading(angle) * 1000.0));
    (a, degrees((b.1 - a.1).atan2(b.0 - a.0).to_degrees()))
}

/// Where `mo` takes the heads of the tags among `ids`.
pub(super) fn tag_heads(m: &Model, ids: &[Id], mo: &Motion) -> Vec<(Id, P2)> {
    ids.iter()
        .filter_map(|id| match m.elements.get(id) {
            Some(Element::Tag(t)) => Some((*id, (mo.map)(m.anchor(t.host)? + t.offset))),
            _ => None,
        })
        .collect()
}

/// Tag `id`, its head put at `head` whatever its door or window did.
pub(super) fn place_tag(m: &mut Model, id: Id, head: P2) {
    let Some(Element::Tag(t)) = m.elements.get(id) else { return };
    let Some(a) = m.anchor(t.host) else { return };
    if let Some(Element::Tag(t)) = m.elements.get_mut(id) {
        t.offset = micron(head - a);
    }
}

/// How many walls and runs that join have an end at `at` at heights `(lo, hi)`: the arms of the node
/// there. Three or more is a corner where several elements meet, not one element simply carrying on
/// under another.
pub(super) fn arms_at(m: &Model, at: P2, (lo, hi): (f64, f64)) -> usize {
    m.elements
        .values()
        .filter(|e| match e {
            Element::Wall(w) => {
                w.join && (w.start.dist(at) <= TOL || w.end.dist(at) <= TOL) && m.base_z(w) <= hi + TOL && lo - TOL <= m.top_z(w)
            }
            e => e.run().is_some_and(|r| {
                r.join
                    && (r.start.dist(at) <= TOL || r.end.dist(at) <= TOL)
                    && m.run_geom(e).is_some_and(|g| {
                        let (rlo, rhi) = g.z_span();
                        rlo <= hi + TOL && lo - TOL <= rhi
                    })
            }),
        })
        .count()
}

/// Whether two lines run the same way, so that one carries on under the other rather than meeting it
/// at a corner.
pub(super) fn same_way(a: (P2, P2), b: (P2, P2)) -> bool {
    let (u, v) = (a.1 - a.0, b.1 - b.0);
    u.length() > TOL && v.length() > TOL && u.unit().cross(v.unit()).abs() <= 1e-9
}

/// The line of the first of `candidates` that `line_of` gives one for and whose span holds `was`, within `TOL`: the
/// staying wall or run a taken end lay on, along which that end slides to the new crossing.
pub(super) fn host_line(
    was: P2,
    candidates: impl IntoIterator<Item = Id>,
    line_of: impl FnMut(Id) -> Option<(P2, P2)>,
) -> Option<(P2, P2)> {
    candidates.into_iter().filter_map(line_of).find(|&(a, b)| geom::dist_to_segment(was, a, b) <= TOL)
}

/// The components on the faces of elements `ids` (Place on Face): those on a floor's, a ceiling's or a roof's, which a
/// command taking their host whole takes too; and those on a wall's side, which their wall takes by itself.
pub(super) fn face_hosted(m: &Model, ids: &[Id]) -> (Vec<Id>, Vec<Id>) {
    let lookup = m.lookup();
    let (mut slabs, mut sides) = (Vec::new(), Vec::new());
    for &id in ids {
        let Some(e) = m.elements.get(id) else { continue };
        if !matches!(e.category(), "wall" | "floor" | "ceiling" | "roof") {
            continue;
        }
        let g = m.guid(id);
        for r in lookup.referrers(&g) {
            if let Some(Element::Component(cp)) = m.elements.get(r)
                && let Some(Hosted { host: HostRef::Face { element, .. }, .. }) = cp.host
                && element == g
            {
                if e.category() == "wall" { sides.push(r) } else { slabs.push(r) }
            }
        }
    }
    (slabs, sides)
}

/// Component `e`, on a wall's side, as it is once its wall is mirrored, which runs back the other way: as far from the
/// wall's other end, turned the other way on the face and mirrored.
pub(super) fn side_mirrored(m: &Model, e: &Element) -> Option<Element> {
    let Element::Component(cp) = e else { return None };
    let mut cp = cp.clone();
    let h = cp.host.as_mut()?;
    let length = Axis::of(m.wall(h.host.guid())?).length();
    h.uv[0] = length - h.uv[0];
    cp.angle = 180.0 - cp.angle + 0.0;
    cp.mirrored = !cp.mirrored;
    Some(Element::Component(cp))
}

/// The doors and windows whose host is one of `hosts`, in order of id: what a wall carries when it moves or turns round.
/// Found among what points at each host in the model's lookup, not among every element.
pub(super) fn hosted_openings(m: &Model, hosts: &BTreeSet<Guid>) -> Vec<Id> {
    if hosts.is_empty() {
        return Vec::new();
    }
    let lookup = m.lookup();
    let mut out: Vec<Id> = hosts
        .iter()
        .flat_map(|g| lookup.referrers(g))
        .filter(|id| matches!(m.elements.get(*id), Some(Element::Door(o) | Element::Window(o)) if hosts.contains(&o.host)))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// An error naming the pinned elements among `ids`, which command `c` would `verb`; a command that changes where an
/// element is calls this before it touches the model.
pub(super) fn refuse_pinned(c: &str, m: &Model, ids: &[Id], verb: &str) -> Result<(), String> {
    let mut pinned: Vec<Id> = ids.iter().copied().filter(|id| m.is_pinned(*id)).collect();
    pinned.sort_unstable();
    pinned.dedup();
    let name = |id: Id| format!("{} {id}", m.elements.get(id).map_or("element", Element::category));
    match pinned.as_slice() {
        [] => Ok(()),
        [one] => Err(bad(c, format!("{} is pinned: `unpin` it first to {verb} it", name(*one)))),
        many => Err(bad(
            c,
            format!("{} are pinned: `unpin` them first to {verb} them", many.iter().map(|id| name(*id)).collect::<Vec<_>>().join(", ")),
        )),
    }
}

/// Take elements by `mo`, keeping walls joined: walls joined to a taken wall stretch to stay
/// joined, and doors and windows in walls that changed keep their place or go with their wall.
/// With `end` (`Some(true)` the start, `Some(false)` the end), only that end of one wall or one run goes.
pub(super) fn relocate(c: &str, s: &mut Session, ids: &[Id], mo: &Motion, end: Option<bool>) -> Result<(), String> {
    let m = &s.model;
    // The walls, and what points at each: found among those, not every element.
    let lookup = m.lookup();
    // What is on a face of a floor, a ceiling or a roof taken whole goes with it, as Revit's hosted elements do; what is
    // on a wall's side keeps its place along it, so the wall takes it (mirrored, from its other end).
    let (carried_faces, on_sides) = face_hosted(m, ids);
    let mut ids: Vec<Id> = if end.is_none() {
        ids.iter().copied().filter(|id| !on_sides.contains(id)).chain(carried_faces.into_iter().filter(|id| !ids.contains(id))).collect()
    } else {
        ids.to_vec()
    };
    // A manual framing system carries its members: they are its own, not their host's.
    if end.is_none() {
        let systems: BTreeSet<Guid> = ids
            .iter()
            .filter_map(|id| match m.elements.get(*id) {
                Some(Element::FramingSystem(sys)) if sys.host.is_none() => Some(m.guid(*id)),
                _ => None,
            })
            .collect();
        if !systems.is_empty() {
            for (member, e) in m.elements.iter() {
                if let Element::FramingMember(mb) = e
                    && mb.system.is_some_and(|system| systems.contains(&system))
                    && !ids.contains(member)
                {
                    ids.push(*member);
                }
            }
        }
    }
    let ids = ids.as_slice();
    let sides: Vec<(Id, Element)> = if end.is_none() && mo.mirror {
        on_sides.iter().filter_map(|id| Some((*id, side_mirrored(m, m.elements.get(*id)?)?))).collect()
    } else {
        Vec::new()
    };
    let f = mo.map;
    let moving: BTreeSet<Id> = ids.iter().copied().collect();
    let moving_guids: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    // A wall carries its doors and windows, or shifts them when its start moves: a pinned one stops the wall too.
    let mut blocked = ids.to_vec();
    if end != Some(false) {
        blocked.extend(hosted_openings(m, &moving_guids));
    }
    refuse_pinned(c, m, &blocked, "move")?;
    let heads = tag_heads(m, ids, mo);
    // Doors and windows of walls taken whole ride along.
    let carried = |host: Guid| moving_guids.contains(&host) && end.is_none();
    let mut walls: BTreeMap<Id, Wall> = BTreeMap::new();
    let mut others: Vec<(Id, Element)> = Vec::new();
    // The runs taken, as they were and as they now stand: what stretches to keep its joins with them.
    let mut taken: BTreeMap<Id, (crate::model::Run, crate::model::Run)> = BTreeMap::new();
    for &id in ids {
        match transformed(c, m, id, mo, &moving)? {
            Element::Wall(mut w) => {
                match (end, m.wall(id)) {
                    (Some(true), Some(old)) => w.end = old.end,
                    (Some(false), Some(old)) => w.start = old.start,
                    _ => {}
                }
                walls.insert(id, w);
            }
            Element::Door(o) | Element::Window(o) if moving_guids.contains(&o.host) => {}
            // Moving one end of a run or a grid: the other end stays where it was, as a wall's does.
            mut e => {
                if let (Some(at_start), Some(me), Some(old)) = (end, e.run_mut(), m.run_of(id)) {
                    if at_start { me.end = old.end } else { me.start = old.start }
                }
                if let (Some(at_start), Element::Grid(me), Some(Element::Grid(old))) = (end, &mut e, m.elements.get(id)) {
                    if at_start { me.end = old.end } else { me.start = old.start }
                }
                if let (Some(before), Some(after)) = (m.run_of(id).cloned(), e.run().cloned()) {
                    taken.insert(id, (before, after));
                }
                others.push((id, e));
            }
        }
    }
    let old = |id: &Id| m.wall(*id);
    // Glued footings move with their walls; make that planned move a taken run before finding what stretches to
    // keep its joins. Otherwise an angled footing sees only the old position and stays behind after the glue runs.
    let mut glued: Vec<(Id, crate::model::Run, crate::model::Run)> = if end.is_none() {
        let walls: Vec<Id> = walls.keys().copied().collect();
        crate::glue::footings_of(m, &walls)
            .into_iter()
            .filter_map(|(fid, _)| {
                let r = m.run_of(fid)?.clone();
                let after = crate::glue::mapped(&r, f);
                Some((fid, r, after))
            })
            .collect()
    } else {
        Vec::new()
    };
    let glued_moving: BTreeSet<Id> = glued.iter().map(|(id, ..)| *id).collect();
    for (id, before, after) in &glued {
        if !moving.contains(id) {
            taken.entry(*id).or_insert_with(|| (before.clone(), after.clone()));
        }
    }
    // The runs a taken wall's or run's end was on, from the lookup (`walls::RunsNear`, the same runs as the tile index of
    // every element gives, which a move made for each command), and only when one asks.
    let made = std::cell::OnceCell::new();
    let index = || made.get_or_init(|| crate::walls::RunsNear::new(m));
    let thickest = m.types.wall.values().map(|t| t.thickness).filter(|t| t.is_finite()).fold(0.0, f64::max);
    // What a taken end may slide along: neither taken nor riding a taken wall.
    let staying = |other: Id| !moving.contains(&other) && !glued_moving.contains(&other);
    // A taken line's end that was on a staying line slides along that line to the new crossing, as two
    // walls' ends do: the staying element keeps its own axis and only runs on or is cut back. An end taken
    // on its own (with `end`) goes where it is told. Runs of one category meet each other; a strip footing
    // meets a wall by its top touching the wall's base, as the run's own outline has it.
    if end.is_none() {
        for (id, w) in walls.iter_mut() {
            let Some(before) = old(id).filter(|b| b.arc == 0.0) else { continue };
            let line = (w.start, w.end);
            for (end, was) in [(&mut w.start, before.start), (&mut w.end, before.end)] {
                let (lo, hi) = (m.base_z(before), m.top_z(before));
                let at = ([was.0, was.1, was.0, was.1], lo, hi);
                let host = host_line(was, lookup.walls_near_at(&[at], 2.0 * TOL), |other| {
                    let o = m.wall(other).filter(|o| staying(other) && o.join && before.join && o.arc == 0.0 && stacked(m, o, before))?;
                    Some((o.start, o.end))
                })
                .or_else(|| {
                    host_line(was, index().runs_near(was, lo - TOL, hi + TOL), |other| {
                        let e = m.elements.get(other).filter(|e| staying(other) && e.category() == "stripfooting")?;
                        let r = e.run().filter(|r| r.join && before.join && crate::runs::flat(r))?;
                        let (rlo, rhi) = m.run_geom(e)?.z_span();
                        (rlo - TOL <= hi && lo - TOL <= rhi).then_some((r.start, r.end))
                    })
                });
                if let Some((a, b)) = host {
                    *end = geom::line_intersection(line.0, line.1, a, b).map_or(*end, micron);
                }
            }
        }
        for (id, (before, after)) in taken.iter_mut() {
            if !before.join || !after.join || !crate::runs::flat(before) {
                continue;
            }
            let Some(e) = m.elements.get(*id) else { continue };
            let category = e.category();
            let Some((lo, hi)) = m.run_geom(e).map(|g| g.z_span()) else { continue };
            let line = (after.start, after.end);
            for (end, was) in [(&mut after.start, before.start), (&mut after.end, before.end)] {
                let host = host_line(was, index().runs_near(was, lo - TOL, hi + TOL), |other| {
                    let oe = m.elements.get(other).filter(|oe| other != *id && staying(other) && oe.category() == category)?;
                    let r = oe.run().filter(|r| r.join && crate::runs::flat(r))?;
                    let (olo, ohi) = m.run_geom(oe)?.z_span();
                    (lo < ohi && olo < hi).then_some((r.start, r.end))
                })
                .or_else(|| {
                    if category != "stripfooting" {
                        return None;
                    }
                    let at = ([was.0, was.1, was.0, was.1], lo - TOL, hi + TOL);
                    host_line(was, lookup.walls_near_at(&[at], thickest + 1.0), |other| {
                        let w = m.wall(other).filter(|w| !moving.contains(&other) && w.join && w.arc == 0.0)?;
                        (lo - TOL <= m.top_z(w) && m.base_z(w) - TOL <= hi).then_some((w.start, w.end))
                    })
                });
                if let Some((a, b)) = host {
                    *end = geom::line_intersection(line.0, line.1, a, b).map_or(*end, micron);
                }
            }
        }
        // A glued footing rides the corrected line of its wall: take the wall's crossing, not the bare move.
        for (id, _, after) in glued.iter_mut() {
            if let Some((_, corrected)) = taken.get(id) {
                *after = corrected.clone();
            }
        }
        // The taken runs themselves stand where they were cut or run on to the crossing, as the walls do.
        for (id, (_, after)) in &taken {
            if !moving.contains(id) {
                continue;
            }
            let Some(e) = m.elements.get(*id) else { continue };
            if let Some(corrected) = Element::of_run(e.category(), after.clone())
                && let Some(slot) = others.iter_mut().find(|(other, _)| other == id)
            {
                slot.1 = corrected;
            }
        }
    }
    // Walls staying put stretch to keep their joins with the taken ones: an end on a taken wall's
    // end goes with it; an end on a taken wall's span slides along its own wall onto it. At a corner
    // where a strip footing ends too, the wall's end and the footing's go together, as walls' do.
    let moved: Vec<(Wall, Wall)> = walls.iter().filter_map(|(id, w)| Some((old(id)?.clone(), w.clone()))).collect();
    // The walls whose ends may lie on a taken wall's line as it was, and those near a taken footing: its end
    // or span may meet a wall's end there, as the footing's own outline meets it.
    let boxes: Vec<_> = moved.iter().map(|(before, _)| (crate::derived::axis_box(before), m.base_z(before), m.top_z(before))).collect();
    // As far off as the thickest wall: a wall on another location line ends across a taken one's end, its line's end apart.
    let mut near = if boxes.is_empty() { BTreeSet::new() } else { lookup.walls_near_at(&boxes, thickest + 2.0 * TOL) };
    for (rid, (before, _)) in &taken {
        let Some(e) = m.elements.get(*rid) else { continue };
        let Some(g) = m.run_geom(e) else { continue };
        if e.category() != "stripfooting" || !before.join {
            continue;
        }
        let box_of = [
            before.start.0.min(before.end.0),
            before.start.1.min(before.end.1),
            before.start.0.max(before.end.0),
            before.start.1.max(before.end.1),
        ];
        let (lo, hi) = g.z_span();
        near.extend(lookup.walls_near_at(&[(box_of, lo - TOL, hi + TOL)], thickest + g.width / 2.0 + 1.0));
    }
    for id in near {
        let Some(w) = m.wall(id) else { continue };
        // An unjoined wall stretches for no one, as it joins nothing itself.
        if moving.contains(&id) || !w.join {
            continue;
        }
        let mut n = w.clone();
        for (end, at, at_end) in [(&mut n.start, w.start, false), (&mut n.end, w.end, true)] {
            for (before, after) in moved.iter().filter(|(before, _)| before.join && stacked(m, w, before)) {
                if at.dist(before.start) <= TOL || at.dist(before.end) <= TOL {
                    *end = if at.dist(before.start) <= TOL { after.start } else { after.end };
                    break;
                }
                // Ends meeting across each other, of walls on different location lines: it goes as far as that end went.
                if let Some((from, to)) = [(before.start, after.start, false), (before.end, after.end, true)]
                    .into_iter()
                    .find(|(_, _, its_end)| crate::walls::ends_meet(m, w, at_end, before, *its_end))
                    .map(|(from, to, _)| (from, to))
                {
                    *end = micron(at + (to - from));
                    break;
                }
                if Axis::of(before).distance(at, 0.0) <= TOL {
                    let straight = w.arc == 0.0 && after.arc == 0.0;
                    *end =
                        geom::line_intersection(w.start, w.end, after.start, after.end).filter(|_| straight).map_or_else(|| f(at), micron);
                    break;
                }
            }
            // A strip footing meets a wall by its top touching the wall's base, as it does in the run's own
            // outline: the wall's end goes with a footing's the same way it goes with another wall's.
            for (rid, (before, after)) in taken.iter() {
                if !before.join || !after.join || !crate::runs::flat(before) {
                    continue;
                }
                let Some(e) = m.elements.get(*rid) else { continue };
                if e.category() != "stripfooting" {
                    continue;
                }
                let Some(g) = m.run_geom(e) else { continue };
                let (lo, hi) = g.z_span();
                if !(lo - TOL <= m.top_z(w) && m.base_z(w) - TOL <= hi) {
                    continue;
                }
                // A footing simply running on under the wall keeps its length: only a real corner, where
                // another element also ends, takes the footing's end with the wall's.
                let same = w.arc == 0.0 && same_way((w.start, w.end), (before.start, before.end));
                if same && arms_at(m, at, (m.base_z(w), m.top_z(w))) <= 2 {
                    continue;
                }
                if at.dist(before.start) <= TOL || at.dist(before.end) <= TOL {
                    *end = if at.dist(before.start) <= TOL { after.start } else { after.end };
                    break;
                }
                if geom::dist_to_segment(at, before.start, before.end) <= TOL {
                    let straight = w.arc == 0.0;
                    *end =
                        geom::line_intersection(w.start, w.end, after.start, after.end).filter(|_| straight).map_or_else(|| f(at), micron);
                    break;
                }
            }
        }
        if n != *w {
            if m.is_pinned(id) {
                return refuse_pinned(c, m, &[id], "move");
            }
            walls.insert(id, n);
        }
    }
    // A footing glued to a wall the move dragged (not taken itself) rides it too. Under a taken wall it takes the
    // command's motion, as the footing under either of two collinear wall segments does; under a dragged wall it
    // follows that wall's own new line, so a corner does not push it past the wall it carries.
    let mut glued_ids: BTreeSet<Id> = glued.iter().map(|(id, ..)| *id).collect();
    let glued_walls: Vec<Id> = walls.keys().copied().collect();
    for (fid, _) in if end.is_none() { crate::glue::footings_of(m, &glued_walls) } else { Vec::new() } {
        if glued_ids.contains(&fid) {
            continue;
        }
        let Some(before) = m.run_of(fid).cloned() else { continue };
        let category = m.elements.get(fid).map(|e| e.category()).unwrap_or_default();
        let under_taken = moved.iter().any(|(wall, _)| crate::glue::holds(m, wall, &before, category));
        let along_wall =
            (!under_taken).then(|| crate::glue::wall_of(m, fid)).flatten().and_then(|w| Some((m.wall(w)?.clone(), walls.get(&w)?.clone())));
        let after = match along_wall {
            Some((was, now)) => {
                let u = was.end - was.start;
                let along = |p: P2| {
                    if u.length() <= TOL { f(p) } else { now.start + (now.end - now.start) * ((p - was.start).dot(u) / u.dot(u)) }
                };
                crate::glue::mapped(&before, along)
            }
            None => crate::glue::mapped(&before, f),
        };
        if m.is_pinned(fid) && before != after {
            return refuse_pinned(c, m, &[fid], "move");
        }
        taken.insert(fid, (before.clone(), after.clone()));
        glued.push((fid, before, after));
        glued_ids.insert(fid);
    }
    // Runs staying put stretch to keep their joins with the taken ones, as the walls above do: an end on
    // a taken run's end goes with it; an end on its span slides along the staying run's own line onto the
    // intersection. A strip footing takes a taken wall's end at a corner the same way, and what refuses to
    // join, doesn't lie flat, or shares no category or heights with the taken run is left where it is — the
    // flags act on the whole element, both ends alike.
    if !taken.is_empty() || !moved.is_empty() {
        // The heights a run reaches: its section's, worked out as every view draws it — of a taken run
        // from the model, whose plan a command changes nothing of (its heights are what stay put).
        let span_of = |id: &Id| m.elements.get(*id).and_then(|e| m.run_geom(e)).map(|g| g.z_span());
        let box_of =
            |r: &crate::model::Run| [r.start.0.min(r.end.0), r.start.1.min(r.end.1), r.start.0.max(r.end.0), r.start.1.max(r.end.1)];
        let mut met: BTreeSet<Id> = taken
            .iter()
            .filter(|(id, (before, after))| {
                before.join && after.join && crate::runs::flat(before) && crate::runs::flat(after) && span_of(id).is_some()
            })
            .flat_map(|(id, (before, _))| {
                let (lo, hi) = span_of(id).unwrap_or((0.0, 0.0));
                index().runs_near_box(box_of(before), 2.0 * TOL, lo, hi)
            })
            .collect();
        // A strip footing ending on a taken wall follows it too: the touch of its top with the wall's base
        // is its joint, as the run's own outline has it.
        for (before, after) in &moved {
            if !before.join || !after.join {
                continue;
            }
            let (lo, hi) = (m.base_z(before), m.top_z(before));
            met.extend(index().runs_near_box(crate::derived::axis_box(before), 2.0 * TOL, lo - TOL, hi + TOL));
        }
        for id in met {
            if moving.contains(&id) {
                continue;
            }
            let Some(e) = m.elements.get(id) else { continue };
            let (Some(r), category) = (e.run(), e.category()) else { continue };
            let Some((lo, hi)) = span_of(&id) else { continue };
            if !r.join || !crate::runs::flat(r) {
                continue;
            }
            let mut n = r.clone();
            for (end, at) in [(&mut n.start, r.start), (&mut n.end, r.end)] {
                for (tid, (before, after)) in taken.iter() {
                    if !before.join || !after.join || !crate::runs::flat(before) || !crate::runs::flat(after) {
                        continue;
                    }
                    if m.elements.get(*tid).is_none_or(|o| o.category() != category) {
                        continue;
                    }
                    let Some((blo, bhi)) = span_of(tid) else { continue };
                    if !(lo < bhi && blo < hi) {
                        continue;
                    }
                    if at.dist(before.start) <= TOL {
                        *end = after.start;
                        break;
                    }
                    if at.dist(before.end) <= TOL {
                        *end = after.end;
                        break;
                    }
                    if geom::dist_to_segment(at, before.start, before.end) <= TOL {
                        *end = geom::line_intersection(r.start, r.end, after.start, after.end).map_or_else(|| f(at), micron);
                        break;
                    }
                }
                if category != "stripfooting" {
                    continue;
                }
                for (before, after) in moved.iter().filter(|(before, after)| before.join && after.join) {
                    let (wlo, whi) = (m.base_z(before), m.top_z(before));
                    if !(lo - TOL <= whi && wlo - TOL <= hi) {
                        continue;
                    }
                    // As above: a wall running on over the footing leaves its length be; a corner takes it.
                    let same = before.arc == 0.0 && same_way((r.start, r.end), (before.start, before.end));
                    if same && arms_at(m, at, (lo, hi)) <= 2 {
                        continue;
                    }
                    if at.dist(before.start) <= TOL {
                        *end = after.start;
                        break;
                    }
                    if at.dist(before.end) <= TOL {
                        *end = after.end;
                        break;
                    }
                    if geom::dist_to_segment(at, before.start, before.end) <= TOL {
                        let straight = before.arc == 0.0 && after.arc == 0.0;
                        *end = geom::line_intersection(r.start, r.end, after.start, after.end)
                            .filter(|_| straight)
                            .map_or_else(|| f(at), micron);
                        break;
                    }
                }
            }
            if n != *r {
                if m.is_pinned(id) {
                    return refuse_pinned(c, m, &[id], "move");
                }
                if let Some(moved_run) = Element::of_run(category, n) {
                    others.push((id, moved_run));
                }
            }
        }
    }
    // The strip footings glued to the walls taken whole ride them in plan, by the very transformation: their
    // lines are the walls', so the lines still are after. A wall's end dragged (with `end`) doesn't move its
    // footing as a whole: the condition is left to be read again after the command.
    for (id, _, after) in glued {
        if moving.contains(&id) {
            continue;
        }
        if let Some(e) = crate::model::Element::of_run("stripfooting", after) {
            others.retain(|(other, _)| *other != id);
            others.push((id, e));
        }
    }
    // Doors and windows in walls that changed keep their place, or go with their wall: those pointing at them, by id.
    let hosted: BTreeSet<Id> =
        walls.keys().filter_map(|w| m.elements.guid(*w)).flat_map(|g| lookup.referrers(&g).collect::<Vec<_>>()).collect();
    for (id, e) in hosted.into_iter().filter_map(|id| Some((id, m.elements.get(id)?))) {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        let Some(host) = m.elements.id(o.host) else { continue };
        let (Some(before), Some(after)) = (old(&host), walls.get(&host)) else { continue };
        let along = carried(o.host) || moving.contains(&id);
        let spot = Axis::of(before).at(o.offset, 0.0);
        let at = if along { f(spot) } else { spot };
        let mut o = o.clone();
        let (axis, straight) = (Axis::of(after), after.arc == 0.0);
        o.offset = if straight { (at - after.start).dot(axis.tangent(0.0)) } else { axis.project(at).0 };
        // Its mirror image runs back the other way: the door hangs on the other jamb, toward the same side.
        if mo.mirror && carried(o.host) {
            o.flip_hand = !o.flip_hand;
        }
        others.retain(|(other, _)| *other != id);
        others.push((id, if matches!(e, Element::Door(_)) { Element::Door(o) } else { Element::Window(o) }));
    }
    let m = s.model_mut();
    let mut flipped = Vec::new();
    for (id, w) in walls {
        m.elements.insert(id, Element::Wall(w));
    }
    for (id, e) in sides {
        m.elements.insert(id, e);
    }
    for (id, e) in others {
        if mo.mirror && matches!(e, Element::Mass(_)) {
            flipped.push(id);
        }
        m.elements.insert(id, e);
    }
    for id in flipped {
        massing::mirrored(m, id);
    }
    // Dimensions keep to the same lines of mirrored walls, which run the other way: their starts
    // and ends swap, and their doors' and windows' jambs.
    if mo.mirror && end.is_none() {
        let hosts: BTreeMap<Guid, Guid> = m
            .elements
            .with_guids()
            .filter_map(|(_, id, e)| match e {
                Element::Door(o) | Element::Window(o) => Some((id, o.host)),
                _ => None,
            })
            .collect();
        let turned = |id: &Guid| moving_guids.contains(id) || hosts.get(id).is_some_and(|h| moving_guids.contains(h));
        let columns: BTreeSet<Guid> = moving_guids
            .iter()
            .copied()
            .filter(|g| matches!(m.elements.get(*g), Some(Element::Column(_) | Element::StructuralColumn(_))))
            .collect();
        for e in m.elements.values_mut() {
            if let Element::Dimension(d) = e {
                d.refs
                    .iter_mut()
                    .filter(|r| turned(&r.id))
                    .for_each(|r| *r = if columns.contains(&r.id) { r.mirrored_column() } else { r.mirrored(hosts.contains_key(&r.id)) });
            }
        }
    }
    for (id, head) in heads {
        place_tag(m, id, head);
    }
    Ok(())
}

/// Copies of elements taken by `mo`, with the doors and windows of copied walls; the copies' ids.
/// Copied dimensions and tags go onto the copies of what they measure and name, where there are.
pub(super) fn duplicate(c: &str, s: &mut Session, ids: &[Id], mo: &Motion) -> R {
    let m = &s.model;
    if ids.iter().any(|id| matches!(m.elements.get(*id), Some(Element::Viewport(_)))) {
        return Err(bad(c, "a viewport isn't copied: place the view again or rotate it"));
    }
    // A circuit is of its devices and its board, which a copy of them is not on: copy those, and make a circuit of the copies.
    let kept: Vec<Id> =
        ids.iter().copied().filter(|id| !matches!(m.elements.get(id), Some(Element::Circuit(_) | Element::PanelSchedule(_)))).collect();
    if kept.is_empty() && !ids.is_empty() {
        return Err(bad(c, "a circuit is not copied: copy its devices, and make a circuit of the copies with `circuit`"));
    }
    let ids = kept.as_slice();
    let copying: BTreeSet<Id> = ids.iter().copied().collect();
    let mut copying_guids: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    // A copied curtain wall brings the walls in its cells, and those their doors.
    let hosts_copied = copying_guids.clone();
    let panel = |e: &Element| matches!(e, Element::Wall(Wall { panel_of: Some(q), .. }) if hosts_copied.contains(&q.host));
    copying_guids.extend(m.elements.iter().filter(|(_, e)| panel(e)).map(|(id, _)| m.guid(*id)));
    let heads: BTreeMap<Id, P2> = tag_heads(m, ids, mo).into_iter().collect();
    let mut copies = Vec::new();
    // Dimensions and tags, copied last: they may refer to copies.
    let mut notes = Vec::new();
    for &id in ids {
        match transformed(c, m, id, mo, &copying)? {
            // A copied wall brings its doors and windows, a stair or a ramp its railings; see below.
            Element::Door(o) | Element::Window(o) if copying_guids.contains(&o.host) => {}
            Element::Railing(Railing { host: Some(h), .. }) if copying_guids.contains(&h) => {}
            Element::Component(cp)
                if cp.host.is_some_and(|h| matches!(h.host, HostRef::Face { .. }) && copying_guids.contains(&h.host.guid())) => {}
            ref e if panel(e) => {}
            e @ (Element::Dimension(_) | Element::Tag(_) | Element::Spot(_)) => notes.push((id, e)),
            e => copies.push((id, e)),
        }
    }
    let hosted: Vec<(Id, Element)> = m
        .elements
        .iter()
        .filter(|(_, e)| match e {
            Element::Door(o) | Element::Window(o) => copying_guids.contains(&o.host),
            Element::Railing(r) => r.host.is_some_and(|h| copying_guids.contains(&h)),
            e => panel(e),
        })
        .map(|(&id, e)| {
            let mut e = e.clone();
            match &mut e {
                // On a mirrored copy, which runs back the other way: from its other end, on the other jamb.
                Element::Door(o) | Element::Window(o) if mo.mirror => {
                    o.offset = m.wall(o.host).map_or(o.offset, |w| Axis::of(w).length() - o.offset);
                    o.flip_hand = !o.flip_hand;
                }
                Element::Railing(r) if mo.mirror => r.side = r.side.map(other_side),
                _ => {}
            }
            (id, e)
        })
        .collect();
    // What is on the faces of copied hosts: a copy on the copy, taken as its host is (on a floor's, a ceiling's or a roof's),
    // or at its place along the copied wall's side.
    let (slabs, sides) = face_hosted(m, ids);
    let mut on_faces: Vec<(Id, Element)> = Vec::new();
    for id in slabs {
        on_faces.push((id, transformed(c, m, id, mo, &copying)?));
    }
    for id in sides {
        let Some(e) = m.elements.get(id) else { continue };
        on_faces.push((id, if mo.mirror { side_mirrored(m, e).unwrap_or_else(|| e.clone()) } else { e.clone() }));
    }
    let m = s.model_mut();
    let mut made = Vec::new();
    // Each copied element's copy.
    let mut hosts = BTreeMap::new();
    for (from, mut e) in copies.into_iter().chain(hosted).chain(on_faces) {
        let door = matches!(e, Element::Door(_));
        match &mut e {
            Element::Grid(g) => g.name = next_grid_name(m),
            Element::Section(v) => v.name = m.free_view_name(m.language.word("Section"), true),
            Element::Elevation(v) => v.name = m.free_view_name(m.language.word("Elevation"), true),
            Element::Room(r) => {
                r.number = next_number(m.elements.values().filter_map(|e| match e {
                    Element::Room(r) => Some(r.number.as_str()),
                    _ => None,
                }))
            }
            Element::Railing(r) => {
                r.host = r.host.map(|h| hosts.get(&h).copied().unwrap_or(h));
                for h in &mut r.hosts {
                    *h = hosts.get(h).copied().unwrap_or(*h);
                }
            }
            // On the copy of its host's face, where its place there puts it.
            Element::Component(cp)
                if cp.host.is_some_and(|h| matches!(h.host, HostRef::Face { .. }) && hosts.contains_key(&h.host.guid())) =>
            {
                if let Some(h) = &mut cp.host {
                    let g = h.host.guid_mut();
                    *g = hosts.get(g).copied().unwrap_or(*g);
                }
                // On a wall's side its place along the copy puts it; on a floor's, a ceiling's or a roof's it went with it.
                if let Some(h) = cp.host
                    && m.wall(h.host.guid()).is_some()
                    && let Some((at, offset)) = m.hosted_at(&h, cp.level)
                {
                    (cp.at, cp.offset) = (at, offset);
                }
            }
            Element::Wall(Wall { panel_of: Some(q), .. }) => q.host = hosts.get(&q.host).copied().unwrap_or(q.host),
            Element::Door(o) | Element::Window(o) => {
                o.host = hosts.get(&o.host).copied().unwrap_or(o.host);
                o.mark = next_number(m.elements.values().filter_map(|e| match e {
                    Element::Door(o) if door => Some(o.mark.as_str()),
                    Element::Window(o) if !door => Some(o.mark.as_str()),
                    _ => None,
                }));
            }
            _ => {}
        }
        // A copy is no mass's floor or face.
        if let Some(params) = e.params_mut() {
            massing::detach(params);
        }
        // A group's copy places its members anew (`groups::keep`).
        crate::groups::commands::as_copy(&mut e);
        let id = m.insert(e);
        hosts.insert(m.guid(from), m.guid(id));
        made.push(id);
    }
    // Copied walls attached to roofs or floors copied with them attach to the copies.
    for id in &made {
        let ties = match m.elements.get_mut(id) {
            Some(Element::Wall(w)) => vec![&mut w.attach_top, &mut w.attach_base],
            Some(Element::Column(col) | Element::StructuralColumn(col)) => vec![&mut col.attach_top, &mut col.attach_base],
            _ => Vec::new(),
        };
        for at in ties {
            *at = at.map(|a| hosts.get(&a).copied().unwrap_or(a));
        }
    }
    for (from, mut e) in notes {
        match &mut e {
            Element::Dimension(d) => {
                for r in &mut d.refs {
                    if let Some(&to) = hosts.get(&r.id) {
                        let opening = matches!(m.elements.get(r.id), Some(Element::Door(_) | Element::Window(_)));
                        let column = matches!(m.elements.get(r.id), Some(Element::Column(_) | Element::StructuralColumn(_)));
                        r.id = to;
                        if mo.mirror {
                            *r = if column { r.mirrored_column() } else { r.mirrored(opening) };
                        }
                    }
                }
            }
            Element::Tag(t) => t.host = hosts.get(&t.host).copied().unwrap_or(t.host),
            Element::Spot(sp) => sp.host = sp.host.map(|h| hosts.get(&h).copied().unwrap_or(h)),
            _ => {}
        }
        let id = m.insert(e);
        if let Some(&head) = heads.get(&from) {
            place_tag(m, id, head);
        }
        made.push(id);
    }
    // A group's copy takes its original's values of the parameters that vary by group instance.
    let groups: Vec<(Guid, Guid)> = hosts
        .iter()
        .filter(|(_, to)| m.elements.id(**to).and_then(|i| m.elements.get(i)).and_then(crate::groups::instance).is_some())
        .map(|(a, b)| (*a, *b))
        .collect();
    for (from, to) in groups {
        crate::groups::commands::copy_own(m, from, to).map_err(|e| bad(c, e))?;
    }
    Ok(json!({"ids": made}))
}

pub(super) fn align_element(s: &mut Session, p: &Value) -> R {
    let c = "align";
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id` is required"))?;
    let line = |name| -> Result<Line, String> {
        match points(c, p, name)?.as_slice() {
            [a, b] => Ok((*a, *b)),
            _ => Err(bad(c, format!("`{name}` must contain two points"))),
        }
    };
    let placement = crate::align::Placement::new(line("reference")?, line("line")?)?;
    let id = s.model.elements.id(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
    if crate::align::lines(&s.model, id).is_empty() {
        return Err(bad(c, format!("element {id} has no straight alignment line in plan")));
    }
    if s.model.elements.get(id).and_then(|e| s.model.run_geom(e)).is_some_and(|g| g.vertical()) && placement.angle.abs() > 1e-9 {
        return Err(bad(c, "an upright run has no plan rotation; choose a parallel reference"));
    }
    if let Some(Element::Door(o) | Element::Window(o)) = s.model.elements.get(id)
        && let Some(w) = s.model.wall(o.host)
        && (placement.angle.abs() > 1e-9 || placement.by.cross((w.end - w.start).unit()).abs() > TOL)
    {
        return Err(bad(c, "a door or window can only slide along its host wall; align its jambs, or align the wall"));
    }
    let mo = Motion { map: &|q| placement.map(q), slide: (placement.angle.abs() <= 1e-9).then_some(placement.by), mirror: false };
    relocate(c, s, &[id], &mo, None)?;
    let (reference, line) = (line("reference")?, line("line")?);
    let moved = (placement.map(line.0), placement.map(line.1));
    let lock = if flag(c, p, "lock")? { Some(alignment_lock(c, s, id, id_opt(c, p, "to")?, reference, moved)?) } else { None };
    Ok(json!({"aligned": id, "angle": placement.angle, "by": placement.by, "line": [moved.0, moved.1], "lock": lock}))
}

/// Align's padlock: element `id`'s reference along `moved`, and the reference of element `to` (else of whatever has one) along
/// `reference`, kept on one line: a dimension between them, its one segment locked at 0 (`Dimension::alignment`), which
/// `constraints::keep` holds as it holds the others.
pub(super) fn alignment_lock(c: &str, s: &mut Session, id: Id, to: Option<Guid>, reference: Line, moved: Line) -> Result<Id, String> {
    let m = &s.model;
    // Whether line `l` lies along the line through `on`.
    let along = |l: Line, on: Line| {
        let (u, len) = ((on.1 - on.0).unit(), on.0.dist(on.1));
        len > TOL && l.0.dist(l.1) > TOL && [l.0, l.1].iter().all(|q| (*q - on.0).cross(u).abs() <= TOL)
    };
    let of = |e: Id, on: Line| m.reference_lines(e).into_iter().find(|(r, l)| r.point.is_none() && along(*l, on)).map(|(r, _)| r);
    let mine = of(id, moved).ok_or_else(|| bad(c, format!("element {id} has no line along the one aligned to lock")))?;
    let theirs = match to {
        Some(g) => {
            let t = m.elements.id(g).ok_or_else(|| bad(c, format!("`to`: no element {g:?}")))?;
            of(t, reference).ok_or_else(|| bad(c, format!("element {t} has no line along the reference to lock to")))?
        }
        None => m
            .elements
            .keys()
            .filter(|e| **e != id)
            .find_map(|e| of(*e, reference))
            .ok_or_else(|| bad(c, "nothing has a line along the reference to lock to: a wall's face or centre, a grid…"))?,
    };
    let level = m
        .elements
        .get(id)
        .and_then(|e| m.level_of(e))
        .or_else(|| m.levels().first().map(|(l, _)| m.guid(*l)))
        .ok_or_else(|| bad(c, "the project has no level for the lock"))?;
    let d = Dimension {
        level,
        refs: vec![theirs, mine],
        at: micron((moved.0 + moved.1) * 0.5),
        type_name: crate::dims::default_type(&m.dimension_types, DimKind::Aligned).cloned().unwrap_or_default(),
        locked: vec![crate::model::Lock { segment: 0, length: 0.0 }],
        alignment: true,
        ..Dimension::default()
    };
    Ok(s.model_mut().insert(Element::Dimension(d)))
}

/// Which end of a segment stays put when its value is typed: as `dimension_value`'s `hold` says.
pub(super) enum Hold {
    /// The segment's first station, or an equal dimension's first end.
    Start,
    /// The segment's second station, or an equal dimension's last end.
    End,
    /// Both ends of an equal dimension: only a value that keeps them both can be typed.
    Both,
    /// A station the segment ends at, named by its reference.
    At(Reference),
}

/// `hold`, as [`dimension_value`] takes it.
pub(super) fn hold_param(m: &Model, c: &str, p: &Value) -> Result<Hold, String> {
    match p.get("hold") {
        None | Some(Value::Null) => Ok(Hold::Start),
        Some(Value::String(s)) => match s.as_str() {
            "start" => Ok(Hold::Start),
            "end" => Ok(Hold::End),
            "both" => Ok(Hold::Both),
            other => Err(bad(c, format!("`hold` is `start`, `end`, `both` or a reference, not `{other}`"))),
        },
        Some(v @ Value::Object(_)) => serde_json::from_value::<Reference>(v.clone())
            .map(|r| Hold::At(resolved_reference(m, r)))
            .map_err(|e| bad(c, format!("{v} is not a reference {{id, face?, point?}}: {e}"))),
        Some(v) => Err(bad(c, format!("`hold` is `start`, `end`, `both` or a reference, not {v}"))),
    }
}

/// `r` with an id an element's GUID already, as the model's references are.
pub(super) fn resolved_reference(m: &Model, mut r: Reference) -> Reference {
    if let Some(id) = r.id.pending()
        && let Some(g) = m.elements.guid(id)
    {
        r.id = g;
    }
    r
}

/// Whether two references name the same line or point.
pub(super) fn same_reference(a: &Reference, b: &Reference) -> bool {
    a.id == b.id && a.face == b.face && a.point == b.point && a.link == b.link
}

/// How `hold` names a reference the segment doesn't end at, for an error.
pub(super) fn reference_way(r: &Reference) -> String {
    let face = match r.face {
        Face::Centre => "centre line",
        Face::Across => "across line",
        Face::Left => "left face",
        Face::Right => "right face",
        Face::Start => "start",
        Face::End => "end",
        Face::Edge(_) => "stair edge",
        Face::Plane(_) => "reference plane",
        Face::Top => "top",
        Face::Bottom => "bottom",
    };
    match r.point {
        Some(End::Start) => format!("{face}'s start"),
        Some(End::End) => format!("{face}'s end"),
        None => face.to_string(),
    }
}

/// A reference of a too-long chain's end, held by what a value would move, for an error.
pub(super) fn held_reference(s: &Model, r: &Reference) -> String {
    format!("{} {}", s.elements.get(r.id).map_or("element", |e| e.category()), s.shown(r.id))
}

/// The dimension `id` as the model holds it now.
pub(super) fn current_dimension(s: &Session, c: &str, id: Id) -> Result<Dimension, String> {
    match s.model.elements.get(id) {
        Some(Element::Dimension(d)) => Ok(d.clone()),
        _ => Err(bad(c, format!("dimension {id} is gone"))),
    }
}

/// A typed value for a dimension's segment, as Revit's: the reference `hold` leaves in place keeps still, and the other
/// end of the segment moves along the dimension so the segment is that long; a locked segment is locked at it. An equal
/// dimension takes its value at one of its ends, every segment becoming `value`. A dimension across or along one wall
/// resizes the wall, or is refused where its thickness is its type's. The result is checked, and an error leaves the model
/// as it was (the engine rolls a refused command back).
pub(super) fn dimension_value(s: &mut Session, p: &Value) -> R {
    let c = "dimension_value";
    only(c, p, &["id", "value", "segment", "hold"])?;
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let Some(Element::Dimension(d)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) || d.alignment {
        return Err(bad(c, format!("dimension {id} isn't an aligned or a linear one: only their lengths are typed")));
    }
    let mut d = d.clone();
    if d.view.is_some_and(|v| s.model.section_geometry(v).is_some()) {
        return Err(bad(c, "section/elevation dimensions measure only; use Move or Properties to edit their references"));
    }
    let value = num(c, p, "value")?.ok_or_else(|| bad(c, "`value`, the length in mm, is required"))?;
    if !(value > TOL && value <= MAX_COORD) {
        return Err(bad(c, format!("`value` is a length above 0 and at most {MAX_COORD} mm, not {value}")));
    }
    let (n, st) = s.model.stations(&d);
    let segment = count_opt(c, p, "segment", 0)?;
    if st.len() < 2 || segment + 1 >= st.len() {
        return Err(bad(c, format!("dimension {id} has segments 0 to {}, not {segment}", st.len().saturating_sub(2))));
    }
    let hold = hold_param(&s.model, c, p)?;
    let before = Arc::clone(&s.model);
    if d.equal {
        let change = EqualChange { n, st: &st, before: &before };
        return dimension_value_equal(s, c, id, &mut d, value, &hold, &change);
    }
    let (anchor, mover) = match &hold {
        Hold::Start => (segment, segment + 1),
        Hold::End => (segment + 1, segment),
        Hold::Both => return Err(bad(c, "hold both is for an equal dimension")),
        Hold::At(r) => {
            if same_reference(r, &st[segment].2) {
                (segment, segment + 1)
            } else if same_reference(r, &st[segment + 1].2) {
                (segment + 1, segment)
            } else {
                return Err(bad(c, format!("`hold` is a reference this segment ends at, not {}", reference_way(r))));
            }
        }
    };
    let (from, to) = (st[anchor].0, st[mover].0);
    let distance = (to - from).abs();
    let signed = if to >= from { value - distance } else { distance - value };
    let (r_anchor, r_mover) = (&st[anchor].2, &st[mover].2);
    // A locked segment is locked at the value before what keeps it is kept, so the lock holds the new length.
    if let Some(l) = d.locked.iter_mut().find(|l| l.segment == segment) {
        l.length = value;
        s.model_mut().elements.insert(id, Element::Dimension(d.clone()));
    }
    // One element gives both ends of the segment: its length (or its thickness, which isn't the dimension's to set).
    let moved_id = s.model.elements.id(r_mover.id).ok_or_else(|| bad(c, "what it measures to is gone"))?;
    let moved = if r_anchor.id == r_mover.id {
        let Some(w) = s.model.wall(moved_id).cloned() else {
            return Err(bad(
                c,
                format!(
                    "segment {segment} lies within one {}: its size is its type's, not the dimension's to set",
                    s.model.elements.get(moved_id).map_or("element", |e| e.category())
                ),
            ));
        };
        let u = (w.end - w.start).unit();
        if u.cross(n).abs() <= 1e-6 {
            // Along the wall: its two ends are the segment's. Face corners and ends move a little differently where
            // walls join, so nudge the wall until what the dimension measures is the value (the first try is exact for
            // the location line's own points).
            for _ in 0..6 {
                let now = current_dimension(s, c, id)?;
                let (_, st_now) = s.model.stations(&now);
                let (Some(a), Some(b)) = (st_now.get(anchor), st_now.get(mover)) else { break };
                let distance = (b.0 - a.0).abs();
                let need = if b.0 >= a.0 { value - distance } else { distance - value };
                if need.abs() <= 0.01 {
                    break;
                }
                let Some(w) = s.model.wall(moved_id).cloned() else { break };
                resize_wall(s, c, id, &WallGrowth { wall_id: moved_id, wall: &w, signed: need, n, segment })?;
            }
            moved_id
        } else if u.dot(n).abs() <= 1e-6 {
            return Err(bad(
                c,
                format!("segment {segment} lies across one wall: its thickness is its Wall Type's, not the dimension's to set"),
            ));
        } else {
            return Err(bad(c, format!("segment {segment} spans one wall at an angle; type its length along the wall")));
        }
    } else {
        if signed.abs() > 1e-9 {
            move_by(s, moved_id, n * signed)?;
        }
        moved_id
    };
    // The segment is that long once what keeps it is kept, and every lock holds: else the engine takes it all back.
    crate::constraints::keep(s, &before).map_err(|e| bad(c, format!("segment {segment} can't be {value}: {e}")))?;
    let now = current_dimension(s, c, id)?;
    let values = s.model.dimension_values(&now);
    if values.get(segment).is_none_or(|v| (v - value).abs() > 0.01) {
        return Err(bad(
            c,
            format!(
                "segment {segment} can't be {value}: what it measures to is joined to something that stays ({})",
                held_reference(&s.model, r_mover)
            ),
        ));
    }
    let values = values.into_iter().map(hundredth).collect::<Vec<_>>();
    Ok(json!({"id": id, "moved": moved, "by": hundredth(signed), "values": values}))
}

/// A typed value into an equal dimension: every segment becomes `value`, an end `hold` names staying put.
pub(super) struct EqualChange<'a> {
    /// The way the dimension measures.
    n: P2,
    /// Its stations before the value.
    st: &'a [(f64, Line, Reference)],
    /// The model before the command.
    before: &'a Model,
}

pub(super) fn dimension_value_equal(
    s: &mut Session,
    c: &str,
    id: Id,
    d: &mut Dimension,
    value: f64,
    hold: &Hold,
    change: &EqualChange,
) -> Result<Value, String> {
    let (n, st, before) = (change.n, change.st, change.before);
    let k = st.len() - 1;
    let (anchor, mover) = match hold {
        Hold::Both => {
            let total = st[k].0 - st[0].0;
            let even = total / k as f64;
            if (value - even).abs() > 0.01 {
                return Err(bad(c, format!("an equal dimension's value would move both ends: {value} isn't {total} / {k}")));
            }
            (0, k)
        }
        Hold::Start => (0, k),
        Hold::End => (k, 0),
        Hold::At(r) => match st.iter().position(|(_, _, x)| same_reference(x, r)) {
            Some(0) => (0, k),
            Some(i) if i == k => (k, 0),
            Some(_) => return Err(bad(c, "an equal dimension is anchored at one of its ends")),
            None => return Err(bad(c, format!("`hold` is a reference this segment ends at, not {}", reference_way(r)))),
        },
    };
    // Its locks must agree with one another, then all take the value.
    let lengths: Vec<f64> = d.locked.iter().map(|l| l.length).collect();
    if let Some(&first) = lengths.first()
        && lengths.iter().any(|l| (l - first).abs() > 0.01)
    {
        return Err(bad(c, "its locked segments differ in length, so they can't be equal"));
    }
    for l in d.locked.iter_mut() {
        l.length = value;
    }
    s.model_mut().elements.insert(id, Element::Dimension(d.clone()));
    let (from, to) = (st[anchor].0, st[mover].0);
    let distance = (to - from).abs();
    // Both ends stay: nothing moves, the even spread does it. Else the far end goes so that all `k` segments are `value`.
    let target = k as f64 * value;
    let signed = match hold {
        Hold::Both => 0.0,
        _ if to >= from => target - distance,
        _ => distance - target,
    };
    let r_mover = &st[mover].2;
    let moved_id = s.model.elements.id(r_mover.id).ok_or_else(|| bad(c, "what it measures to is gone"))?;
    if signed.abs() > 1e-9 {
        move_by(s, moved_id, n * signed)?;
    }
    crate::constraints::keep_more(s, before, &[st[0].2.id, st[k].2.id])
        .map_err(|e| bad(c, format!("its segments can't all be {value}: {e}")))?;
    let now = current_dimension(s, c, id)?;
    let (_, after) = s.model.stations(&now);
    let values = s.model.dimension_values(&now);
    if before_station_moved(after.as_slice(), st, anchor) {
        return Err(bad(c, format!("an equal dimension is anchored at one of its ends: its {} end moved", anchor + 1)));
    }
    if values.iter().any(|v| (v - value).abs() > 0.01) {
        return Err(bad(c, format!("its segments can't all be {value}: what it measures to is joined to something that stays")));
    }
    let values = values.into_iter().map(hundredth).collect::<Vec<_>>();
    Ok(json!({"id": id, "moved": moved_id, "by": hundredth(signed), "values": values}))
}

/// Whether the station `anchor` of the chain has moved from where it was.
pub(super) fn before_station_moved(after: &[(f64, Line, Reference)], before: &[(f64, Line, Reference)], index: usize) -> bool {
    match (after.get(index), before.get(index)) {
        (Some((a, _, ra)), Some((b, _, rb))) => same_reference(ra, rb) && (a - b).abs() > 0.01,
        _ => true,
    }
}

/// Resizes wall `wall_id` so that the dimension's segment `id` reads `value`: both ends free or both joined move apart
/// evenly, one joined moves its free end alone. `signed` is how much longer it must get along its own way, `n`.
pub(super) struct WallGrowth<'a> {
    wall_id: Id,
    wall: &'a Wall,
    signed: f64,
    n: P2,
    segment: usize,
}

pub(super) fn resize_wall(s: &mut Session, c: &str, id: Id, growth: &WallGrowth) -> Result<(), String> {
    let (wall_id, w, signed, n, segment) = (growth.wall_id, growth.wall, growth.signed, growth.n, growth.segment);
    if w.arc != 0.0 {
        return Err(bad(c, format!("dimension {id}'s segment {segment} spans a curved wall; only straight walls are resized")));
    }
    let u = (w.end - w.start).unit();
    if u.cross(n).abs() > 1e-6 {
        return Err(bad(c, format!("segment {segment} spans one wall at an angle; type its length along the wall")));
    }
    // How much longer the wall gets: the dimension may run the other way along it.
    let signed = signed * if u.dot(n) >= 0.0 { 1.0 } else { -1.0 };
    let index = crate::walls::Index::new(&s.model);
    let start_joined = crate::walls::joined_at(&s.model, wall_id, false, Some(&index));
    let end_joined = crate::walls::joined_at(&s.model, wall_id, true, Some(&index));
    // Both ends alike, one joined or neither: each moves half; one joined alone leaves that one and moves the other.
    let (start, end) = match (start_joined, end_joined) {
        (true, false) => (0.0, signed),
        (false, true) => (-signed, 0.0),
        _ => (-signed / 2.0, signed / 2.0),
    };
    for (end_name, by) in [("start", start), ("end", end)] {
        if by.abs() > 1e-9 {
            move_elements(s, &json!({"ids": [wall_id], "by": [u.0 * by, u.1 * by], "end": end_name}))?;
        }
    }
    Ok(())
}

/// A wall given its length, as a temporary dimension beside it types one: both ends free or both joined move apart
/// evenly, one joined moves its free end alone; a curved wall keeps its turn, its end moving along its chord.
pub(super) fn wall_length(s: &mut Session, p: &Value) -> R {
    let c = "wall_length";
    only(c, p, &["id", "value"])?;
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let Some(w) = s.model.wall(id).cloned() else {
        return Err(bad(c, format!("{} {id} isn't a wall", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    let value = num(c, p, "value")?.ok_or_else(|| bad(c, "`value`, the length in mm, is required"))?;
    if !(value > TOL && value <= MAX_COORD) {
        return Err(bad(c, format!("`value` is a length above 0 and at most {MAX_COORD} mm, not {value}")));
    }
    let before = Arc::clone(&s.model);
    let by;
    if w.arc != 0.0 {
        let length = Axis::of(&w).length();
        if length <= TOL {
            return Err(bad(c, "the wall has no length"));
        }
        let chord = (w.end - w.start) * (value / length - 1.0);
        by = chord.length();
        if chord.length() > 1e-9 {
            move_elements(s, &json!({"ids": [id], "by": [chord.0, chord.1], "end": "end"}))?;
        }
    } else {
        let u = (w.end - w.start).unit();
        let signed = value - (w.end - w.start).length();
        by = signed;
        if signed.abs() > 1e-9 {
            resize_wall(s, c, id, &WallGrowth { wall_id: id, wall: &w, signed, n: u, segment: 0 })?;
        }
    }
    crate::constraints::keep(s, &before)?;
    let Some(now) = s.model.wall(id) else { return Err(bad(c, "the wall is gone")) };
    let length = Axis::of(now).length();
    if (length - value).abs() > 0.01 {
        return Err(bad(c, format!("the wall can't be {value}: what keeps it is joined to something that stays")));
    }
    Ok(json!({"moved": id, "by": hundredth(by), "length": hundredth(length)}))
}

/// Takes one segment out of an aligned or a linear dimension's chain, leaving what lay on either side of it as chains of their
/// own, each measured to the references it had: the left chain keeps the original dimension, the right one is a new dimension
/// at the same line. Its locks and segment texts follow the pairs of references that remain; a chain left with one segment
/// loses its equality, and a segment alone takes the whole dimension away.
pub(super) fn dimension_segment(s: &mut Session, p: &Value) -> R {
    let c = "dimension_segment";
    only(c, p, &["id", "segment"])?;
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let Some(Element::Dimension(d)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) || d.alignment {
        return Err(bad(c, format!("dimension {id} isn't an aligned or a linear one: only their segments are taken out")));
    }
    let d = d.clone();
    let (_, st) = s.model.stations(&d);
    let count = st.len().saturating_sub(1);
    let segment = count_opt(c, p, "segment", 0)?;
    if count == 0 || segment >= count {
        return Err(bad(c, format!("dimension {id} has segments 0 to {}, not {segment}", count.saturating_sub(1))));
    }
    // One segment alone: the dimension goes with it.
    if count == 1 {
        s.model_mut().elements.remove(id);
        return Ok(json!({"deleted": id}));
    }
    // The stations either side of the segment are the two chains' ends; the deleted segment's own two stay apart.
    let refs_of = |part: &[(f64, Line, Reference)]| part.iter().map(|(_, _, r)| *r).collect::<Vec<_>>();
    let part = |refs: Vec<Reference>| {
        let mut part = d.clone();
        part.refs = refs;
        let (_, new_st) = s.model.stations(&part);
        part.locked = d
            .locked
            .iter()
            .filter_map(|l| {
                let (a, b) = (st.get(l.segment)?.2, st.get(l.segment + 1)?.2);
                Some(crate::model::Lock { segment: segment_of(&new_st, &a, &b)?, length: l.length })
            })
            .collect();
        part.texts = d
            .texts
            .iter()
            .filter_map(|t| {
                let (a, b) = (st.get(t.segment)?.2, st.get(t.segment + 1)?.2);
                Some(crate::model::SegmentText { segment: segment_of(&new_st, &a, &b)?, ..t.clone() })
            })
            .collect();
        part.texts.sort_by_key(|t| t.segment);
        if new_st.len() < 3 {
            part.equal = false;
            part.equality = false;
        }
        part
    };
    let left = (segment > 0).then(|| part(refs_of(&st[..=segment])));
    let right = (segment + 1 < count).then(|| part(refs_of(&st[segment + 1..])));
    let mut right_id: Option<Id> = None;
    match (left, right) {
        (Some(left), Some(right)) => {
            s.model_mut().elements.insert(id, Element::Dimension(left));
            right_id = Some(s.model_mut().insert(Element::Dimension(right)));
        }
        (Some(left), None) => {
            s.model_mut().elements.insert(id, Element::Dimension(left));
        }
        (None, Some(right)) => {
            s.model_mut().elements.insert(id, Element::Dimension(right));
        }
        (None, None) => return Err(bad(c, "the segment is the whole dimension: nothing is left to keep")),
    }
    let now = current_dimension(s, c, id)?;
    let values = s.model.dimension_values(&now).into_iter().map(hundredth).collect::<Vec<_>>();
    let mut reply = json!({"id": id, "deleted": segment, "values": values});
    if let Some(right) = right_id {
        let values = current_dimension(s, c, right).map(|d| s.model.dimension_values(&d))?;
        reply["right"] = json!(right);
        reply["right_values"] = json!(values.into_iter().map(hundredth).collect::<Vec<_>>());
    }
    Ok(reply)
}

/// Element `id` moved `by` in plan, as `move` moves it: what keeps a dimension's constraints.
pub(crate) fn move_by(s: &mut Session, id: Id, by: P2) -> Result<(), String> {
    move_elements(s, &json!({"ids": [id], "by": [by.0, by.1]})).map(|_| ())
}

/// All members are checked before mutation; Session owns rollback and one history entry.
/// An annotation moves in drawing coordinates; an opening in its host; a free component in world space.
pub(super) fn move_in_view(s: &mut Session, view: Id, ids: &[Id], by: P2) -> R {
    let c = "move";
    let m = &s.model;
    refuse_pinned(c, m, ids, "move")?;
    let plane = crate::drawing_plane::DrawingPlane::of(m, view).ok_or_else(|| bad(c, "no drawing plane"))?;
    let delta = plane.vector(by);
    let xy = P2(delta[0], delta[1]);
    let mut edits = Vec::new();
    let mut annotations = Vec::new();
    for &id in ids {
        let e = m.elements.get(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        if let Some(own) = m.annotation_plan(e) {
            if !m.same(own, view) {
                return Err(bad(c, format!("annotation {id} belongs to another view")));
            }
            annotations.push(id);
            continue;
        }
        match e {
            Element::Door(o) | Element::Window(o) => {
                let w = m
                    .wall(o.host)
                    .filter(|w| w.arc == 0.0)
                    .ok_or_else(|| bad(c, "Move in a vertical view needs a straight opening host"))?;
                let u = (w.end - w.start).unit();
                if xy.cross(u).abs() > TOL {
                    return Err(bad(c, "the opening cannot move off its host plane; use a view parallel to the wall"));
                }
                edits.push(json!({"id":id,"offset":o.offset+xy.dot(u),"sill":o.sill+delta[2]}));
            }
            Element::Component(cmp) if cmp.host.is_none() && !m.placed_by_points(cmp) => {
                edits.push(json!({"id":id,"at":[cmp.at.0+xy.0,cmp.at.1+xy.1],"offset":cmp.offset+delta[2]}));
            }
            // A level goes up or down, and what stands on it with it.
            Element::Level(l) => edits.push(json!({"id": id, "elevation": l.elevation + delta[2]})),
            _ => {
                return Err(bad(
                    c,
                    format!(
                        "{} {id}: Move in sections/elevations currently supports own-view annotations, levels, straight-wall openings and unhosted components",
                        e.category()
                    ),
                ));
            }
        }
    }
    if !annotations.is_empty() {
        relocate(c, s, &annotations, &Motion { map: &|q| micron(q + by), slide: Some(by), mirror: false }, None)?;
    }
    for p in edits {
        modify(s, &p)?;
    }
    Ok(json!({"moved":ids}))
}

/// `by`, [dx, dy] or [dx, dy, dz] mm: how far in plan, and how far up.
pub(super) fn shift_param(c: &str, p: &Value) -> Result<(P2, f64), String> {
    match p.get("by") {
        Some(v @ Value::Array(a)) if a.len() == 3 => {
            let q = point3(v).ok_or_else(|| bad(c, format!("`by` must be [dx, dy] or [dx, dy, dz] in mm, got {v}")))?;
            Ok((P2(q[0], q[1]), q[2]))
        }
        _ => Ok((point_req(c, p, "by")?, 0.0)),
    }
}

/// The name a copy of level `name` takes: the next number after its own that no level has (`Level 2` gives `Level 3`), or
/// `name 2` onward where it ends in none.
pub(super) fn next_level_name(m: &Model, name: &str) -> String {
    let taken: BTreeSet<String> = m.levels().into_iter().map(|(_, l)| l.name.clone()).collect();
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (stem, n) = match name.get(name.len() - digits..).and_then(|d| d.parse::<u64>().ok()) {
        Some(n) => (name[..name.len() - digits].to_string(), n),
        None => (format!("{name} "), 1),
    };
    (n.saturating_add(1)..n.saturating_add(10_000))
        .map(|k| format!("{stem}{k}"))
        .find(|k| !taken.contains(k))
        .unwrap_or_else(|| format!("{name} copy"))
}

/// The levels among `ids`, and the rest.
pub(super) fn levels_apart(m: &Model, ids: &[Id]) -> (Vec<Id>, Vec<Id>) {
    ids.iter().partition(|id| matches!(m.elements.get(**id), Some(Element::Level(_))))
}

/// Each of `ids` raised by `dz` (`relevel::lifted`); a door or a window whose wall goes up with it stays on it as it is, and what
/// has no height of its own stays. A group is refused: its members are its type's.
pub(super) fn lift(c: &str, s: &mut Session, ids: &[Id], dz: f64) -> Result<(), String> {
    if dz == 0.0 {
        return Ok(());
    }
    let m = &s.model;
    let raised: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    let mut changed = Vec::new();
    for &id in ids {
        let e = m.elements.get(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        if crate::groups::instance(e).is_some() {
            return Err(bad(c, format!("{} {id} is a group: it moves in plan; raise its members in Edit Group", e.category())));
        }
        if let Element::Door(o) | Element::Window(o) = e
            && raised.contains(&o.host)
        {
            continue;
        }
        if let Some(up) = crate::relevel::lifted(m, e, dz) {
            changed.push((id, up));
        }
    }
    let model = s.model_mut();
    for (id, e) in changed {
        if let Some(slot) = model.elements.get_mut(id) {
            *slot = e;
        }
    }
    Ok(())
}

pub(super) fn move_elements(s: &mut Session, p: &Value) -> R {
    let c = "move";
    let ids = ids_param(c, &s.model, p)?;
    let (by, dz) = shift_param(c, p)?;
    if dz != 0.0 && (!absent(p.get("view")) || !absent(p.get("end"))) {
        return Err(bad(c, "`by` [dx, dy, dz] moves whole elements in the model: give no `view` or `end` with a dz"));
    }
    if dz != 0.0 {
        refuse_pinned(c, &s.model, &ids, "move")?;
    }
    if !absent(p.get("view")) {
        let view = view_param(c, &s.model, p, false)?;
        if !absent(p.get("end")) || s.model.section(view).is_none() {
            return Err(bad(c, "`view` moves whole elements in a section or elevation; do not give `end`"));
        }
        return move_in_view(s, view, &ids, by);
    }
    // Moving one end: `Some(true)` the start, `Some(false)` the end.
    let end = match string(c, p, "end")? {
        None => None,
        Some(name) => {
            // A part of a section or an elevation, as its grips in plan move it.
            if let [one] = ids.as_slice()
                && let Some(e @ (Element::Section(v) | Element::Elevation(v))) = s.model.elements.get(*one)
            {
                let part = crate::elevation::Part::named(&name)
                    .ok_or_else(|| bad(c, format!("`end` of a section or an elevation is mark, line, start, end or far, not `{name}`")))?;
                let moved = crate::elevation::dragged(v, matches!(e, Element::Elevation(_)), part, by).map_err(|e| bad(c, e))?;
                let shift = (moved.start - v.start).dot((v.end - v.start).unit());
                view_line(s.model_mut(), *one, moved, shift);
                return Ok(json!({"moved": ids, "end": name}));
            }
            match name.as_str() {
                "start" => Some(true),
                "end" => Some(false),
                other => return Err(bad(c, format!("`end` is `start` or `end`, not `{other}`"))),
            }
        }
    };
    let is_grid = |one: &Id| matches!(s.model.elements.get(*one), Some(Element::Grid(_)));
    if end.is_some() && !matches!(ids.as_slice(), [one] if s.model.wall(*one).is_some() || s.model.run_of(*one).is_some() || is_grid(one)) {
        return Err(bad(
            c,
            "`end` moves an end of one wall or one run, or of one grid, or a part of one section or elevation; give `ids` one of those",
        ));
    }
    // Levels go up or down only, and what stands on them with them.
    let (levels, ids_rest) = levels_apart(&s.model, &ids);
    if !levels.is_empty() && by.length() > TOL {
        return Err(bad(c, "a level moves only up or down, its elevation: give `by` [0, 0, dz]"));
    }
    if !ids_rest.is_empty() && (by.length() > 0.0 || dz == 0.0) {
        // A group goes with its members.
        let taken = if end.is_none() { crate::groups::with_members(&s.model, &ids_rest) } else { ids_rest.clone() };
        relocate(c, s, &taken, &Motion { map: &|q| q + by, slide: Some(by), mirror: false }, end)?;
    }
    lift(c, s, &ids_rest, dz)?;
    for l in levels {
        if let Some(Element::Level(level)) = s.model_mut().elements.get_mut(l) {
            level.elevation += dz;
        }
    }
    Ok(json!({"moved": ids}))
}

pub(super) fn copy(s: &mut Session, p: &Value) -> R {
    let c = "copy";
    let ids = ids_param(c, &s.model, p)?;
    let (by, dz) = shift_param(c, p)?;
    // A level copied is a new level as far above or below it.
    let (levels, ids) = levels_apart(&s.model, &ids);
    if !levels.is_empty() && (by.length() > TOL || dz == 0.0) {
        return Err(bad(c, "a level is copied only up or down: give `by` [0, 0, dz]"));
    }
    let mut made = Vec::new();
    for l in levels {
        let Some(Element::Level(from)) = s.model.elements.get(l) else { continue };
        let (name, elevation) = (from.name.clone(), from.elevation + dz);
        let base = next_level_name(&s.model, &name);
        let new = Level { extent: from.extent, elevation_base: from.elevation_base, ..Level::new(base, elevation) };
        made.push(s.model_mut().insert(Element::Level(new)));
    }
    if ids.is_empty() {
        return Ok(json!({"ids": made}));
    }
    let mut out = duplicate(c, s, &ids, &Motion { map: &|q| q + by, slide: Some(by), mirror: false })?;
    let copies: Vec<Id> = out["ids"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
    lift(c, s, &copies, dz)?;
    if !made.is_empty()
        && let Some(a) = out["ids"].as_array_mut()
    {
        a.extend(made.into_iter().map(|id| json!(id)));
    }
    Ok(out)
}

pub(super) fn copy_to_clipboard(s: &mut Session, p: &Value) -> R {
    let c = "copy_to_clipboard";
    only(c, p, &["ids", "id", "view"])?;
    let (made, _) = clipboard_of(c, s, p)?;
    Ok(json!({"clipboard": &*made.text, "count": made.count, "left_out": made.left_out}))
}

/// What `copy_to_clipboard` and `cut_to_clipboard` keep: the clipboard of `ids` in `view`, kept by the session; and the ids
/// it holds.
pub(super) fn clipboard_of(c: &str, s: &mut Session, p: &Value) -> Result<(crate::clipboard::Copied, Vec<Id>), String> {
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let view = match p.get("view") {
        v if absent(v) => None,
        Some(_) => Some(view_param(c, m, p, true)?),
        None => None,
    };
    let made = crate::clipboard::copy(m, &ids, view).map_err(|e| bad(c, e))?;
    let held = crate::clipboard::read(&made.text).map(|clip| clip.source.ids).map_err(|e| bad(c, e))?;
    s.clipboard = Some(Arc::from(made.text.as_str()));
    Ok((made, held))
}

pub(super) fn cut_to_clipboard(s: &mut Session, p: &Value) -> R {
    let c = "cut_to_clipboard";
    only(c, p, &["ids", "id", "view"])?;
    let (made, held) = clipboard_of(c, s, p)?;
    refuse_pinned(c, &s.model, &held, "cut")?;
    delete(s, &json!({"ids": held})).map_err(|e| bad(c, e.trim_start_matches("delete: ")))?;
    Ok(json!({"clipboard": &*made.text, "count": made.count, "left_out": made.left_out, "deleted": held}))
}

pub(super) fn paste(s: &mut Session, p: &Value) -> R {
    use crate::clipboard::Mode;
    let c = "paste";
    only(c, p, &["clipboard", "mode", "view", "at", "by", "levels", "level", "views"])?;
    let text: Arc<str> = match p.get("clipboard") {
        v if absent(v) => {
            s.clipboard.clone().ok_or_else(|| bad(c, "the clipboard is empty: `copy_to_clipboard` first, or give `clipboard`"))?
        }
        Some(Value::String(t)) => Arc::from(t.as_str()),
        Some(_) => return Err(bad(c, "`clipboard` is the text `copy_to_clipboard` gave")),
        None => return Err(bad(c, "the clipboard is empty")),
    };
    let clip = crate::clipboard::read(&text).map_err(|e| bad(c, e))?;
    // The default 3D view by its name: made when nothing has made it yet, as a camera or a section box makes it.
    let default_3d = matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    let view = match p.get("view") {
        _ if default_3d => Some(match s.model.default_3d() {
            Some(v) => v,
            None => s.model_mut().insert(Element::View3D(View3D::default_view())),
        }),
        v if absent(v) => None,
        Some(_) => Some(view_param(c, &s.model, p, true)?),
        None => None,
    };
    let m = &s.model;
    let (at, by) = (point_opt(c, p, "at")?, point_opt(c, p, "by")?);
    let level_of = |v: &Value| -> Result<Guid, String> {
        let id = match v {
            Value::String(n) if Guid::parse(n).is_none() => m
                .levels()
                .into_iter()
                .find(|(_, l)| l.name == *n)
                .map(|(id, _)| id)
                .ok_or_else(|| bad(c, format!("no level named `{n}`")))?,
            v => element_id(c, m, v)?,
        };
        m.level(id).map(|_| m.guid(id)).ok_or_else(|| bad(c, format!("{id} is not a level")))
    };
    let list = |key: &str| -> Result<&Vec<Value>, String> {
        match p.get(key) {
            Some(Value::Array(a)) if a.len() <= MAX_POINTS => Ok(a),
            _ => Err(bad(c, format!("`{key}` is a list"))),
        }
    };
    let mode = match string(c, p, "mode")?.as_deref() {
        None if at.is_none() && by.is_none() => {
            return Err(bad(
                c,
                "give `mode` (manual, current_view, same_place, levels, views or picked_level), or `at` or `by` to paste by hand",
            ));
        }
        None | Some("manual") => {
            let by = match (at, by) {
                (_, Some(by)) => by,
                (Some(at), None) => {
                    let v = view.ok_or_else(|| bad(c, "a paste by hand needs `view`"))?;
                    let frame = crate::clipboard::Frame::of(m, v).ok_or_else(|| bad(c, format!("{v} is not a view a paste goes into")))?;
                    let middle = clip.middle_in(&frame).ok_or_else(|| bad(c, "nothing on the clipboard has a place in that view"))?;
                    at - middle
                }
                (None, None) => return Err(bad(c, "a paste by hand needs `at` or `by`")),
            };
            if !(by.0.is_finite() && by.1.is_finite() && by.0.abs() <= MAX_COORD && by.1.abs() <= MAX_COORD) {
                return Err(bad(c, "`at` or `by` is out of range"));
            }
            let level = match p.get("level") {
                v if absent(v) => None,
                Some(v) => Some(level_of(v)?),
                None => None,
            };
            Mode::Manual { by: micron(by), level }
        }
        Some("current_view") => Mode::CurrentView,
        Some("same_place") => Mode::SamePlace,
        Some("levels") => Mode::Levels(list("levels")?.iter().map(level_of).collect::<Result<_, _>>()?),
        Some("picked_level") => Mode::PickedLevel(level_of(p.get("level").ok_or_else(|| bad(c, "`picked_level` needs `level`"))?)?),
        Some("views") => Mode::Views(
            list("views")?.iter().map(|v| view_param(c, m, &json!({"view": v}), true).map(|id| m.guid(id))).collect::<Result<_, _>>()?,
        ),
        Some(other) => {
            return Err(bad(c, format!("`mode` is manual, current_view, same_place, levels, views or picked_level, not `{other}`")));
        }
    };
    let made = crate::clipboard::paste(s.model_mut(), &clip, &mode, view).map_err(|e| bad(c, e))?;
    Ok(json!({"ids": made.ids, "left_out": made.left_out}))
}

pub(super) fn rotate(s: &mut Session, p: &Value) -> R {
    let c = "rotate";
    let ids = ids_param(c, &s.model, p)?;
    let m = &s.model;
    // A viewport is in paper mm, apart from the model: it may turn with the sheet's own notes, never with model elements,
    // and all its viewports sit on one sheet.
    let sheet = ids.iter().find_map(|id| match m.elements.get(*id) {
        Some(Element::Viewport(v)) => Some(v.sheet),
        _ => None,
    });
    if let Some(sheet) = sheet {
        for id in &ids {
            match m.elements.get(*id) {
                Some(Element::Viewport(v)) if v.sheet == sheet => {}
                Some(e) if m.annotation_plan(e) == Some(sheet) => {}
                _ => {
                    return Err(bad(c, "a viewport turns on its sheet, apart from model elements; rotate them separately"));
                }
            }
        }
    }
    let about = match point_opt(c, p, "about")? {
        Some(about) => about,
        // One viewport turns about its own middle unless told otherwise.
        None => match ids.as_slice() {
            [one] => match m.elements.get(*one) {
                Some(Element::Viewport(v)) => v.at,
                _ => return Err(bad(c, "`about` [x, y] is required")),
            },
            _ => return Err(bad(c, "`about` [x, y] is required")),
        },
    };
    let angle = angle_param(c, p, "angle")?.ok_or_else(|| bad(c, "`angle` in degrees, counter-clockwise, is required"))?;
    let (sin, cos) = angle.to_radians().sin_cos();
    let turn = |q: P2| {
        let d = q - about;
        micron(about + P2(d.0 * cos - d.1 * sin, d.0 * sin + d.1 * cos))
    };
    let mo = Motion { map: &turn, slide: None, mirror: false };
    if flag(c, p, "copy")? {
        if ids.iter().any(|id| matches!(m.elements.get(*id), Some(Element::Viewport(_)))) {
            return Err(bad(c, "a viewport isn't copied: place the view again or rotate it"));
        }
        return duplicate(c, s, &ids, &mo);
    }
    relocate(c, s, &crate::groups::with_members(&s.model, &ids), &mo, None)?;
    let warning = ids.iter().find_map(|id| match s.model.elements.get(*id) {
        Some(Element::Viewport(v)) => sheet::off_paper(&s.model, v.sheet, v.view, v.scale, v.at, v.angle, v.detail_number),
        _ => None,
    });
    let mut out = json!({"rotated": ids});
    if let Some(w) = warning {
        out["warning"] = json!(w);
    }
    Ok(out)
}

pub(super) fn mirror(s: &mut Session, p: &Value) -> R {
    let c = "mirror";
    let ids = ids_param(c, &s.model, p)?;
    if ids.iter().any(|id| matches!(s.model.elements.get(*id), Some(Element::Viewport(_)))) {
        return Err(bad(c, "a viewport is turned, not mirrored: use rotate"));
    }
    let axis = points(c, p, "axis")?;
    let (a, b) = match axis.as_slice() {
        [a, b] if a.dist(*b) > TOL => (*a, *b),
        _ => return Err(bad(c, "`axis` is two different points [[x, y], [x, y]]")),
    };
    let u = (b - a).unit();
    let reflect = |q: P2| {
        let d = q - a;
        micron(a + u * (2.0 * d.dot(u)) - d)
    };
    let mo = Motion { map: &reflect, slide: None, mirror: true };
    if flag(c, p, "copy")? {
        return duplicate(c, s, &ids, &mo);
    }
    relocate(c, s, &crate::groups::with_members(&s.model, &ids), &mo, None)?;
    Ok(json!({"mirrored": ids}))
}

pub(super) fn scale_elements(s: &mut Session, p: &Value) -> R {
    use crate::scale::Plan;
    let c = "scale_elements";
    only(c, p, &["ids", "about", "factor"])?;
    let ids = ids_param(c, &s.model, p)?;
    let about = point_req(c, p, "about")?;
    let k = num(c, p, "factor")?.ok_or_else(|| bad(c, "`factor`, how many times bigger (0.5 halves), is required"))?;
    if !crate::scale::FACTORS.contains(&k) {
        return Err(bad(c, format!("`factor` is from 0.001 to 1000 times the size, not {k}")));
    }
    let m = &s.model;
    let chosen: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    let (mut drawn, mut plan, mut moved, mut left_out) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for &id in &ids {
        let e = m.elements.get(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        match (crate::scale::in_plan(e), e) {
            // A door or a window goes along its wall, as far along as the wall grows.
            (_, Element::Door(o) | Element::Window(o)) if !chosen.contains(&o.host) => {
                left_out.push(json!({"id": id, "why": "a door or a window goes along its wall: select the wall too"}));
            }
            // A stair's or a ramp's railing goes with it.
            (_, Element::Railing(Railing { host: Some(h), .. })) if chosen.contains(h) => {}
            (_, Element::Railing(Railing { host: Some(_), .. })) => {
                left_out.push(json!({"id": id, "why": "a stair's or a ramp's railing goes with it: select the stair or the ramp"}));
            }
            (Some(Plan::Scaled), _) => plan.push(id),
            (Some(Plan::Moved), _) => moved.push(id),
            (None, e) => match crate::scale::scaled(e, about, k) {
                Ok(e) => drawn.push((id, e)),
                Err(why) => left_out.push(json!({"id": id, "why": why})),
            },
        }
    }
    let taken: Vec<Id> = drawn.iter().map(|(id, _)| *id).chain(plan.iter().copied()).chain(moved.iter().copied()).collect();
    if taken.is_empty() {
        let why = left_out.first().and_then(|l| l["why"].as_str()).unwrap_or("nothing to scale");
        return Err(bad(c, format!("nothing selected is scaled: {why}")));
    }
    refuse_pinned(c, m, &taken, "scale")?;
    // What a scaled move by points keeps as long as it was, as it was: sketches' circles and ellipses, a wall's profile and an
    // extrusion roof's along its line; and the families on a scaled wall's side, as far along it.
    let was: Vec<(Id, Element)> = plan.iter().filter_map(|id| Some((*id, m.elements.get(*id)?.clone()))).collect();
    let (_, on_sides) = face_hosted(m, &plan);
    let sides: Vec<(Id, f64)> = on_sides
        .iter()
        .filter_map(|id| match m.elements.get(*id) {
            Some(Element::Component(Component { host: Some(h), .. })) => Some((*id, h.uv[0])),
            _ => None,
        })
        .collect();
    let mo = s.model_mut();
    for (id, e) in drawn {
        mo.elements.insert(id, e);
    }
    if !plan.is_empty() {
        let f = |q: P2| micron(about + (q - about) * k);
        relocate(c, s, &plan, &Motion { map: &f, slide: None, mirror: false }, None)?;
    }
    for id in moved {
        let start = match s.model.elements.get(id) {
            Some(Element::Stair(st)) => st.start,
            Some(Element::Ramp(r)) => r.start,
            _ => continue,
        };
        let by = micron(about + (start - about) * k) - start;
        relocate(c, s, &[id], &Motion { map: &|q| q + by, slide: Some(by), mirror: false }, None)?;
    }
    let along = |q: P2| micron(P2(q.0 * k, q.1));
    let mo = s.model_mut();
    for (id, mut before) in was {
        let Some(now) = mo.elements.get_mut(id) else { continue };
        if let (Some(old), Some(new)) = (before.sketch_mut(), now.sketch_mut()) {
            *new = old.iter().map(|l| SketchLine { curve: l.curve.scaled(about, k).map(micron), ..l.clone() }).collect();
        }
        match (&before, now) {
            (Element::Wall(old), Element::Wall(w)) => {
                w.profile = old.profile.iter().map(|l| l.iter().map(|q| along(*q)).collect()).collect()
            }
            (Element::Roof(Roof { extrusion: Some(old), .. }), Element::Roof(Roof { extrusion: Some(x), .. })) => {
                x.profile = old.profile.iter().map(|q| along(*q)).collect();
                (x.from, x.to) = (old.from * k, old.to * k);
            }
            _ => {}
        }
    }
    for (id, u) in sides {
        if let Some(Element::Component(Component { host: Some(h), .. })) = mo.elements.get_mut(id) {
            h.uv[0] = u * k;
        }
    }
    Ok(json!({"scaled": taken, "left_out": left_out}))
}

pub(super) fn corner(s: &mut Session, p: &Value) -> R {
    let c = "corner";
    let ids = ids_param(c, &s.model, p)?;
    let m = &s.model;
    refuse_pinned(c, m, &ids, "trim")?;
    let [a, b] = ids.as_slice() else { return Err(bad(c, "`ids` takes two walls")) };
    if let (Some(Element::DetailLine(la)), Some(Element::DetailLine(lb))) = (m.elements.get(*a), m.elements.get(*b)) {
        if la.view != lb.view {
            return Err(bad(c, format!("detail lines {a} and {b} are in different views; trim lines of one view")));
        }
        let keep = if absent(p.get("keep")) { vec![la.curve.middle(), lb.curve.middle()] } else { points(c, p, "keep")? };
        if keep.len() != 2 {
            return Err(bad(c, "`keep` is a point on each line, [[x, y], [x, y]]"));
        }
        let (ca, cb) = crate::draw::corner(&la.curve, keep[0], &lb.curve, keep[1]).ok_or_else(|| {
            bad(c, "the lines don't meet, run on as far as need be: they're parallel, or an arc's circle misses the other")
        })?;
        let (ia, ib) = (*a, *b);
        let (la, lb) = (la.clone(), lb.clone());
        let m = s.model_mut();
        m.elements.insert(ia, Element::DetailLine(DetailLine { curve: ca.map(micron), ..la }));
        m.elements.insert(ib, Element::DetailLine(DetailLine { curve: cb.map(micron), ..lb }));
        return Ok(json!({"ids": [ia, ib]}));
    }
    let (Some(wa), Some(wb)) = (m.wall(*a), m.wall(*b)) else { return Err(bad(c, "`ids` takes two walls")) };
    if wa.arc != 0.0 || wb.arc != 0.0 {
        return Err(bad(c, "it trims and extends straight walls; a curved one changes by its ends or its `arc`"));
    }
    let keep = if absent(p.get("keep")) { Vec::new() } else { points(c, p, "keep")? };
    if !keep.is_empty() && keep.len() != 2 {
        return Err(bad(c, "`keep` is a point on each wall, [[x, y], [x, y]]"));
    }
    let hit = micron(
        geom::line_intersection(wa.start, wa.end, wb.start, wb.end).ok_or_else(|| bad(c, "the walls are parallel: they never meet"))?,
    );
    for (i, &id) in [*a, *b].iter().enumerate() {
        let Some(w) = s.model.wall(id).cloned() else { continue };
        let u = (w.end - w.start).unit();
        let at = |q: P2| (q - w.start).dot(u);
        // The end that goes to the corner: away from the part kept, else the one nearer to it.
        let start = match keep.get(i) {
            Some(k) => at(*k) > at(hit),
            None => hit.dist(w.start) < hit.dist(w.end),
        };
        let by = hit - if start { w.start } else { w.end };
        if by.length() > 1e-6 {
            relocate(c, s, &[id], &Motion { map: &|q| q + by, slide: Some(by), mirror: false }, Some(start))?;
        }
    }
    Ok(json!({"corner": [hit.0, hit.1]}))
}

pub(super) fn split(s: &mut Session, p: &Value) -> R {
    let c = "split";
    let m = &s.model;
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, a wall or a detail line, is required"))?;
    if let Some(lid) = m.elements.id(id) {
        refuse_pinned(c, m, &[lid], "split")?;
    }
    if let Some(lid) = m.elements.id(id)
        && let Some(Element::DetailLine(l)) = m.elements.get(lid)
    {
        let (l, at) = (l.clone(), point_req(c, p, "at")?);
        return split_line(s, lid, l, at);
    }
    let w = m.wall(id).cloned().ok_or_else(|| bad(c, format!("{id} is not a wall")))?;
    let id = m.elements.id(id).unwrap_or_default();
    let at = point_req(c, p, "at")?;
    if off_centre(m, &w, at) > m.thickness(&w) / 2.0 + 100.0 {
        return Err(bad(c, format!("[{}, {}] isn't on wall {id}", at.0, at.1)));
    }
    let axis = Axis::of(&w);
    let len = axis.length();
    // Along a straight wall, to the micron; an arc keeps its exact share.
    let along = if w.arc == 0.0 { (axis.project(at).0 * 1e3).round() / 1e3 } else { axis.project(at).0 };
    if along <= TOL || along >= len - TOL {
        return Err(bad(c, "split between the wall's ends"));
    }
    let cut = micron(axis.at(along, 0.0));
    // Doors and windows go with the part they're in; one across the cut is in the way.
    let mut later = Vec::new();
    for (&oid, e) in &m.elements {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        if !m.same(o.host, id) {
            continue;
        }
        let half = m.opening_type(e).map_or(0.0, |t| t.width / 2.0);
        let (middle, _) = m.opening_middle(o);
        if middle + half <= along + TOL {
            continue;
        }
        if middle - half < along - TOL {
            return Err(bad(c, format!("{} {oid} is in the way; split elsewhere", e.category())));
        }
        later.push(oid);
    }
    let (mut first, mut second) = (w.clone(), w);
    (first.end, second.start) = (cut, cut);
    // Neither piece is the mass's face now.
    massing::detach(&mut first.params);
    massing::detach(&mut second.params);
    // An arc's turn shared out as its length is.
    first.arc = degrees(first.arc * along / len);
    second.arc = degrees(second.arc - first.arc);
    let m = s.model_mut();
    m.elements.insert(id, Element::Wall(first));
    let new = m.insert(Element::Wall(second));
    let host = m.guid(new);
    for oid in later {
        if let Some(Element::Door(o) | Element::Window(o)) = m.elements.get_mut(oid) {
            o.host = host;
            o.offset -= along;
        }
    }
    Ok(json!({"ids": [id, new]}))
}

/// Detail line `id` split where it passes nearest `at`, or a closed one opened there.
pub(super) fn split_line(s: &mut Session, id: Id, l: DetailLine, at: P2) -> R {
    let c = "split";
    let (t, off) = l.curve.nearest(at);
    if off > 100.0 {
        return Err(bad(c, format!("[{}, {}] isn't on detail line {id}: it passes {} mm from it", at.0, at.1, hundredth(off))));
    }
    let (first, second) = l.curve.split(t).ok_or_else(|| bad(c, "split between the line's ends"))?;
    let m = s.model_mut();
    m.elements.insert(id, Element::DetailLine(DetailLine { curve: first, ..l.clone() }));
    match second {
        Some(curve) => {
            let new = m.insert(Element::DetailLine(DetailLine { curve, ..l }));
            Ok(json!({"ids": [id, new]}))
        }
        None => Ok(json!({"ids": [id], "opened": true})),
    }
}

pub(super) fn join_polyline(s: &mut Session, p: &Value) -> R {
    let c = "join_polyline";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    refuse_pinned(c, m, &ids, "join")?;
    if ids.len() < 2 {
        return Err(bad(c, "give two detail lines or more to join"));
    }
    let mut lines: Vec<DetailLine> = Vec::new();
    for &id in &ids {
        match m.elements.get(id) {
            Some(Element::DetailLine(l)) => lines.push(l.clone()),
            _ => return Err(bad(c, format!("{id} is not a detail line"))),
        }
    }
    let Some(first) = lines.first().cloned() else { return Err(bad(c, "give two detail lines or more to join")) };
    if let Some((i, _)) = lines.iter().enumerate().find(|(_, l)| l.view != first.view) {
        return Err(bad(c, format!("detail line {} is in another view than {}; join lines of one view", ids[i], ids[0])));
    }
    if let Some((i, l)) = lines.iter().enumerate().find(|(_, l)| !l.curve.is_poly() || l.curve.is_closed()) {
        return Err(bad(c, format!("detail line {} is a {}; only open lines, arcs and polylines join", ids[i], l.curve.kind())));
    }
    let curves: Vec<crate::curves::Curve> = lines.iter().map(|l| l.curve.clone()).collect();
    let curve =
        crate::curves::join(&curves).ok_or_else(|| bad(c, "the lines don't make one chain, each end meeting the next within 1 mm"))?;
    // The lines joined in go as Delete takes them: a dimension that measured one loses it (and goes, left with fewer than two).
    let joined_in: Vec<Guid> = ids[1..].iter().map(|id| m.guid(*id)).collect();
    let measuring: Vec<Id> = m
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, Element::Dimension(d) if d.refs.iter().any(|r| joined_in.contains(&r.id))))
        .map(|(id, _)| *id)
        .collect();
    delete(s, &json!({"ids": &ids[1..]}))?;
    s.model_mut().elements.insert(ids[0], Element::DetailLine(DetailLine { curve, ..first }));
    let notes: Vec<String> = measuring
        .into_iter()
        .map(|d| match s.model.elements.get(d) {
            Some(_) => format!("dimension {d} measured a line that is joined in: it lost that reference"),
            None => format!("dimension {d} measured a line that is joined in, was left with fewer than two references, and is deleted"),
        })
        .collect();
    Ok(if notes.is_empty() { json!({"id": ids[0]}) } else { json!({"id": ids[0], "notes": notes}) })
}

pub(super) fn offset(s: &mut Session, p: &Value) -> R {
    let c = "offset";
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a detail line, is required"))?;
    let Some(Element::DetailLine(l)) = m.elements.get(id).cloned() else { return Err(bad(c, format!("{id} is not a detail line"))) };
    let d = num(c, p, "distance")?.ok_or_else(|| bad(c, "`distance`, mm, is required"))?;
    if !(d.is_finite() && d > 0.0 && d <= MAX_COORD) {
        return Err(bad(c, format!("`distance` is more than 0 mm, not {d}")));
    }
    let toward = point_req(c, p, "toward")?;
    let curve = crate::draw::pick(&l.curve, toward, d)
        .ok_or_else(|| bad(c, format!("a {} can't be offset by {d} mm (it would turn inside out, or fold over itself)", l.curve.kind())))?
        .map(micron);
    let copy = absent(p.get("copy")) || flag(c, p, "copy")?;
    if !copy {
        refuse_pinned(c, m, &[id], "offset")?;
    }
    let m = s.model_mut();
    let out = DetailLine { curve, ..l };
    if copy {
        let new = m.insert(Element::DetailLine(out));
        Ok(json!({"id": new}))
    } else {
        m.elements.insert(id, Element::DetailLine(out));
        Ok(json!({"id": id}))
    }
}

/// Whether `boundary` is drawn where detail line `l` is: another detail line of its view, or a plan element on the level
/// of the plan it is in (a grid, which has no level, in any plan). Its coordinates are the view's: a section's along and
/// up, a sheet's paper mm, not the plan's.
pub(super) fn drawn_in_view(m: &Model, l: &DetailLine, boundary: Id) -> bool {
    match m.elements.get(boundary) {
        Some(Element::DetailLine(b)) => b.view == l.view,
        Some(e) => m.plan_level(l.view).is_some_and(|plan| m.level_of(e).is_none_or(|level| m.guid(plan) == level)),
        None => false,
    }
}

pub(super) fn trim_extend(s: &mut Session, p: &Value) -> R {
    let c = "trim_extend";
    let m = &s.model;
    let boundary = id_opt(c, p, "boundary")?
        .and_then(|g| m.elements.id(g))
        .ok_or_else(|| bad(c, "`boundary`, a line to trim or extend to, is required"))?;
    let edge = crate::draw::element_curve(m, boundary).ok_or_else(|| bad(c, format!("{boundary} has no line to trim or extend to")))?;
    let ids = ids_param(c, m, p)?;
    refuse_pinned(c, m, &ids, "trim")?;
    let keep = points(c, p, "keep")?;
    if keep.len() != ids.len() {
        return Err(bad(c, format!("`keep` gives a point on each line to keep: {} for {} lines", keep.len(), ids.len())));
    }
    let mut done = Vec::new();
    for (&id, &k) in ids.iter().zip(&keep) {
        let Some(Element::DetailLine(l)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a detail line"))) };
        if !drawn_in_view(m, l, boundary) {
            return Err(bad(
                c,
                format!("detail line {id} is in another view than {boundary} is drawn in; trim it to a line of its own view"),
            ));
        }
        let x = crate::draw::meet(&l.curve, &edge, k).ok_or_else(|| bad(c, format!("detail line {id} never meets {boundary}")))?;
        let curve = crate::draw::trim_to(&l.curve, k, x)
            .ok_or_else(|| bad(c, format!("detail line {id} can't be cut there: nothing would be left")))?;
        done.push((id, DetailLine { curve: curve.map(micron), ..l.clone() }));
    }
    let m = s.model_mut();
    for (id, l) in done {
        m.elements.insert(id, Element::DetailLine(l));
    }
    Ok(json!({"ids": ids}))
}

/// The doors and windows of straight wall `id` as they are once it is `before` becomes `after` (cut back at an end): each
/// where it was in the plan, so its offset along the wall moves by what the start moved. An error if one would be cut off.
pub(super) fn keep_openings(c: &str, m: &Model, id: Id, before: &Wall, after: &Wall) -> Result<Vec<(Id, Element)>, String> {
    let (was, now) = (Axis::of(before), Axis::of(after));
    let mut out = Vec::new();
    for (&oid, e) in &m.elements {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        if !m.same(o.host, id) {
            continue;
        }
        let half = m.opening_type(e).map_or(0.0, |t| t.width / 2.0);
        let along = ((was.at(o.offset, 0.0) - after.start).dot(now.tangent(0.0)) * 1e3).round() / 1e3;
        if along - half < -TOL || along + half > now.length() + TOL {
            return Err(bad(
                c,
                format!("{} {oid} is in the part of wall {id} the fillet cuts away; move it along the wall first", e.category()),
            ));
        }
        let o = Opening { offset: along, ..o.clone() };
        out.push((oid, if matches!(e, Element::Door(_)) { Element::Door(o) } else { Element::Window(o) }));
    }
    Ok(out)
}

pub(super) fn fillet(s: &mut Session, p: &Value) -> R {
    let c = "fillet";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    refuse_pinned(c, m, &ids, "round")?;
    let &[a, b] = ids.as_slice() else { return Err(bad(c, "`ids` is two detail lines")) };
    // Two straight walls: cut back, and an arc wall like the first between them.
    if let (Some(wa), Some(wb)) = (m.wall(a).cloned(), m.wall(b).cloned()) {
        let radius = num(c, p, "radius")?.ok_or_else(|| bad(c, "`radius`, mm, is required"))?;
        if !(radius.is_finite() && radius > TOL && radius <= MAX_COORD) {
            return Err(bad(c, format!("`radius` is more than {TOL} mm, not {radius}")));
        }
        if wa.arc != 0.0 || wb.arc != 0.0 {
            return Err(bad(c, "it rounds two straight walls; a curved one changes by its ends or its `arc`"));
        }
        let (ca, arc, cb) =
            crate::draw::fillet_lines(&crate::curves::Curve::line(wa.start, wa.end), &crate::curves::Curve::line(wb.start, wb.end), radius)
                .ok_or_else(|| {
                    bad(c, "the walls are straight, meet at an angle and are long enough for the arc; these aren't, or it doesn't fit")
                })?;
        let sweep = match &arc {
            crate::curves::Curve::Poly { arcs, .. } => arcs.first().copied().unwrap_or(0.0),
            _ => 0.0,
        };
        let (pa, pb) = (ca.vertices(), cb.vertices());
        let (&[a0, a1], &[b0, b1]) = (pa.as_slice(), pb.as_slice()) else { return Err(bad(c, "the walls can't be rounded")) };
        let mut round = Wall { start: micron(arc.start()), end: micron(arc.end()), arc: degrees(sweep), ..wa.clone() };
        massing::detach(&mut round.params);
        let (cut_a, cut_b) =
            (Wall { start: micron(a0), end: micron(a1), ..wa.clone() }, Wall { start: micron(b0), end: micron(b1), ..wb.clone() });
        // Doors and windows stay where they are in the plan, as `corner` leaves them, or the fillet is refused if it cuts one off.
        let mut hosted = keep_openings(c, m, a, &wa, &cut_a)?;
        hosted.extend(keep_openings(c, m, b, &wb, &cut_b)?);
        let m = s.model_mut();
        m.elements.insert(a, Element::Wall(cut_a));
        m.elements.insert(b, Element::Wall(cut_b));
        for (id, e) in hosted {
            m.elements.insert(id, e);
        }
        let id = m.insert(Element::Wall(round));
        return Ok(json!({"id": id, "ids": [a, b]}));
    }
    let line = |id: Id| match m.elements.get(id) {
        Some(Element::DetailLine(l)) => Ok(l.clone()),
        _ => Err(bad(c, format!("{id} is not a detail line"))),
    };
    let (la, lb) = (line(a)?, line(b)?);
    if la.view != lb.view {
        return Err(bad(c, format!("detail lines {a} and {b} are in different views")));
    }
    let radius = num(c, p, "radius")?.ok_or_else(|| bad(c, "`radius`, mm, is required"))?;
    if !(radius.is_finite() && radius > TOL && radius <= MAX_COORD) {
        return Err(bad(c, format!("`radius` is more than {TOL} mm, not {radius}")));
    }
    // Two straight lines, not a circle, a polyline or a spline (Revit rounds the corner of two lines).
    for (id, l) in [(a, &la), (b, &lb)] {
        if l.curve.kind() != "line" {
            return Err(bad(c, format!("detail line {id} is a {}: Fillet Arc rounds two straight lines", l.curve.kind())));
        }
    }
    let (ca, arc, cb) = crate::draw::fillet_lines(&la.curve, &lb.curve, radius).ok_or_else(|| {
        bad(c, "the lines meet at an angle and are long enough for the arc; these are parallel, or too short for it, or it doesn't fit")
    })?;
    let (ca, arc, cb) = (ca.map(micron), arc.map(micron), cb.map(micron));
    let m = s.model_mut();
    m.elements.insert(a, Element::DetailLine(DetailLine { curve: ca, ..la.clone() }));
    m.elements.insert(b, Element::DetailLine(DetailLine { curve: cb, ..lb }));
    let id = m.insert(Element::DetailLine(DetailLine { curve: arc, ..la }));
    Ok(json!({"id": id, "ids": [a, b]}))
}

/// Detail line `id`, as `p` names it, for a command `c` that changes its curve.
pub(super) fn line_of(c: &str, m: &Model, p: &Value) -> Result<(Id, DetailLine), String> {
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a detail line, is required"))?;
    match m.elements.get(id) {
        Some(Element::DetailLine(l)) => Ok((id, l.clone())),
        _ => Err(bad(c, format!("{id} is not a detail line"))),
    }
}

pub(super) fn vertex(s: &mut Session, p: &Value) -> R {
    let c = "vertex";
    let (id, l) = line_of(c, &s.model, p)?;
    refuse_pinned(c, &s.model, &[id], "change")?;
    let at = point_req(c, p, "at")?;
    let delete = flag(c, p, "delete")?;
    // Near the line, as Split asks, or the vertex nearest: not a point across the drawing.
    let off = if delete { l.curve.vertices().iter().map(|v| v.dist(at)).fold(f64::INFINITY, f64::min) } else { l.curve.nearest(at).1 };
    if off > 100.0 && off.is_finite() {
        let on = if delete { "a vertex of detail line" } else { "detail line" };
        return Err(bad(c, format!("[{}, {}] isn't on {on} {id}: it is {} mm from it", at.0, at.1, hundredth(off))));
    }
    let curve = if delete { l.curve.without_vertex(at) } else { l.curve.with_vertex(at) }.ok_or_else(|| {
        bad(
            c,
            match delete {
                true => format!("detail line {id} is a {}: it has no vertex to spare", l.curve.kind()),
                false => format!("detail line {id} is a {}: only polylines and splines take a vertex, between their ends", l.curve.kind()),
            },
        )
    })?;
    s.model_mut().elements.insert(id, Element::DetailLine(DetailLine { curve: rounded(curve), ..l }));
    Ok(json!({"id": id}))
}

pub(super) fn convert_spline(s: &mut Session, p: &Value) -> R {
    let c = "convert_spline";
    let (id, l) = line_of(c, &s.model, p)?;
    refuse_pinned(c, &s.model, &[id], "convert")?;
    let curve = l.curve.converted().ok_or_else(|| bad(c, format!("detail line {id} is a {}, not a spline", l.curve.kind())))?;
    let kind = curve.kind();
    let curve = rounded(curve);
    s.model_mut().elements.insert(id, Element::DetailLine(DetailLine { curve, ..l }));
    Ok(json!({"id": id, "shape": kind}))
}

pub(super) fn explode(s: &mut Session, p: &Value) -> R {
    let c = "explode";
    let m = &s.model;
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, a detail line, is required"))?;
    let lid = m.elements.id(id).ok_or_else(|| bad(c, "there's no such element"))?;
    refuse_pinned(c, m, &[lid], "explode")?;
    let Some(Element::DetailLine(l)) = m.elements.get(lid).cloned() else { return Err(bad(c, format!("{lid} is not a detail line"))) };
    let parts = crate::curves::explode(&l.curve);
    if parts.len() < 2 {
        return Err(bad(c, format!("detail line {lid} is a {}, already one piece", l.curve.kind())));
    }
    let m = s.model_mut();
    let mut ids = vec![lid];
    for (i, curve) in parts.into_iter().enumerate() {
        let part = Element::DetailLine(DetailLine { curve, ..l.clone() });
        if i == 0 {
            m.elements.insert(lid, part);
        } else {
            ids.push(m.insert(part));
        }
    }
    Ok(json!({"ids": ids}))
}

/// How an entry reads in a message: `wall type`, `family`, `family type`; and the library entry it is.
pub(super) fn entry_of(c: &str, m: &Model, p: &Value) -> Result<(LibKind, String), String> {
    let (cat, family, ty) = (string(c, p, "category")?, string(c, p, "family")?, string(c, p, "type")?);
    match (cat, family, ty) {
        (Some(cat), None, Some(ty)) => {
            let cat = category(&cat);
            let names = m.type_names(&cat);
            if !names.contains(&ty.as_str()) {
                return Err(bad(c, format!("there is no {cat} type `{ty}`{}", known_names(&names))));
            }
            // A grid's type is a library entry of its own, not a `type:grid` of the model's types.
            let kind = if cat == "grid" { LibKind::GridType } else { LibKind::Type(cat) };
            Ok((kind, ty))
        }
        (None, Some(f), None) => {
            if !m.families.contains_key(&f) {
                let names: Vec<&str> = m.families.keys().map(String::as_str).collect();
                return Err(bad(c, format!("there is no family `{f}`{}", known_names(&names))));
            }
            Ok((LibKind::Family, f))
        }
        (None, Some(f), Some(ty)) => {
            let fam = m.families.get(&f).ok_or_else(|| bad(c, format!("there is no family `{f}`")))?;
            if !fam.types.contains_key(&ty) {
                let names: Vec<&str> = fam.types.keys().map(String::as_str).collect();
                return Err(bad(c, format!("family `{f}` has no type `{ty}`{}", known_names(&names))));
            }
            Ok((LibKind::FamilyType, format!("{f}: {ty}")))
        }
        _ => Err(bad(c, "give `category` and `type`, or `family`, or `family` and `type`")),
    }
}

pub(super) fn delete_type(s: &mut Session, p: &Value) -> R {
    let c = "delete_type";
    let m = &s.model;
    let (kind, name) = entry_of(c, m, p)?;
    let label = kind.label();
    let used = m.library_uses().get(&(kind.clone(), name.clone())).copied().unwrap_or(0);
    if used > 0 {
        return Err(bad(
            c,
            format!("{label} `{name}` is used {used} time{}: change or delete what uses it first", if used == 1 { "" } else { "s" }),
        ));
    }
    match &kind {
        // A project needs no framing type: `frame` makes one again.
        LibKind::Type(cat) if cat != "framing" && m.type_names(cat).len() <= 1 => {
            return Err(bad(c, format!("`{name}` is the last {label}: a {cat} needs one; make another first")));
        }
        LibKind::GridType if m.grid_types.len() <= 1 => {
            return Err(bad(c, format!("`{name}` is the last {label}: a grid needs one; make another first")));
        }
        LibKind::FamilyType if name.split_once(": ").and_then(|(f, _)| m.families.get(f)).is_some_and(|f| f.types.len() <= 1) => {
            return Err(bad(c, format!("`{name}` is its family's last type: delete the family")));
        }
        _ => {}
    }
    s.model_mut().remove_entry(&kind, &name);
    Ok(json!({"deleted": {"kind": label, "name": name}}))
}

pub(super) fn rename_type(s: &mut Session, p: &Value) -> R {
    let c = "rename_type";
    only(c, p, &["category", "family", "type", "name"])?;
    let to = name_param(c, p, "name")?.ok_or_else(|| bad(c, "`name` is required: the type's new name"))?;
    let (kind, from) = entry_of(c, &s.model, p)?;
    let label = kind.label();
    // A family's type is `family: type` in the library.
    let (to_entry, to) = match (&kind, from.split_once(": ")) {
        (LibKind::FamilyType, Some((f, _))) => (format!("{f}: {to}"), to),
        _ => (to.clone(), to),
    };
    if to_entry == from {
        return Ok(json!({"renamed": {"kind": label, "from": from, "to": to}}));
    }
    let m = s.model_mut();
    if m.library_names().iter().any(|(k, n)| *k == kind && *n == to_entry) {
        return Err(bad(c, format!("there's already a {label} `{to}`")));
    }
    if !m.move_entry(&kind, &from, &to_entry) {
        return Err(bad(c, format!("there is no {label} `{from}`")));
    }
    rename_entry(m, &kind, &from, &to_entry);
    let shown = |n: &str| n.split_once(": ").filter(|_| kind == LibKind::FamilyType).map_or(n, |(_, t)| t).to_string();
    Ok(json!({"renamed": {"kind": label, "from": shown(&from), "to": to}}))
}

/// How many passes Purge Unused makes at most: what a pass takes out may leave more unused (a family's material), a few deep.
pub(super) const PURGE_PASSES: usize = 16;

pub(super) fn purge(s: &mut Session, p: &Value) -> R {
    let c = "purge";
    let kinds: Vec<String> = match p.get("kinds") {
        v if absent(v) => vec!["type".into(), "family".into()],
        Some(Value::Array(a)) => a
            .iter()
            .map(|k| {
                k.as_str()
                    .filter(|k| crate::library::PURGE_KINDS.contains(k))
                    .map(String::from)
                    .ok_or_else(|| bad(c, format!("`kinds` holds {}, not {k}", crate::library::PURGE_KINDS.join(", "))))
            })
            .collect::<Result<_, _>>()?,
        Some(v) => return Err(bad(c, format!("`kinds` is a list of what to purge, not {v}"))),
        None => vec!["type".into(), "family".into()],
    };
    let dry_run = flag(c, p, "dry_run")?;
    let keep = purge_keep(c, p)?;
    let kept = |kind: &LibKind, name: &str| {
        let label = kind.label();
        keep.iter().any(|(k, n)| {
            (*k == label && n == name)
                || (*kind == LibKind::FamilyType && k == "family" && name.strip_prefix(n.as_str()).is_some_and(|t| t.starts_with(": ")))
        })
    };
    let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
    // On a copy, pass by pass: the list of a dry run is what the run would take out.
    let mut model = (*s.model).clone();
    let mut removed: Vec<(LibKind, String)> = Vec::new();
    for _ in 0..PURGE_PASSES {
        let pass: Vec<(LibKind, String)> = model.unused_entries(&kinds).into_iter().filter(|(k, n)| !kept(k, n)).collect();
        if pass.is_empty() {
            break;
        }
        for (kind, name) in pass {
            if model.remove_entry(&kind, &name) {
                removed.push((kind, name));
            }
        }
    }
    if !dry_run && !removed.is_empty() {
        *s.model_mut() = model;
    }
    let listed: Vec<Value> = removed.iter().map(|(k, n)| json!({"kind": k.label(), "name": n})).collect();
    Ok(json!({"removed": listed, "count": listed.len(), "dry_run": dry_run}))
}

/// `purge`'s `keep`: the entries to leave, each a kind and a name as `removed` lists them.
pub(super) fn purge_keep(c: &str, p: &Value) -> Result<Vec<(String, String)>, String> {
    let wrong = |v: &Value| bad(c, format!("`keep` is a list of {{kind, name}}, as `removed` lists them, not {v}"));
    match p.get("keep") {
        v if absent(v) => Ok(Vec::new()),
        Some(Value::Array(a)) if a.len() <= MAX_POINTS => a
            .iter()
            .map(|e| match (e.get("kind").and_then(Value::as_str), e.get("name").and_then(Value::as_str)) {
                (Some(k), Some(n)) => Ok((k.to_string(), n.to_string())),
                _ => Err(wrong(e)),
            })
            .collect(),
        Some(v) => Err(wrong(v)),
        None => Ok(Vec::new()),
    }
}

pub(super) fn delete(s: &mut Session, p: &Value) -> R {
    // A group goes with its members.
    let grouped = with_members_param(s, p)?;
    let p = grouped.as_ref().unwrap_or(p);
    // A room's own floor and ceiling go with it, unless they are to be kept: then they stay, ordinary ones.
    let with = with_finishes(s, p)?;
    let p = with.as_ref().unwrap_or(p);
    #[cfg(test)]
    let mut twin = s.clone();
    let result = delete_indexed(s, p);
    #[cfg(test)]
    {
        let expected = delete_from_scratch(&mut twin, p);
        assert_eq!(result, expected, "indexed deletion returned a different reply");
        assert_eq!(s.model, twin.model, "indexed deletion left a different model");
    }
    result
}

/// `delete`'s params with the members of the groups among them added, when there are any.
pub(super) fn with_members_param(s: &Session, p: &Value) -> Result<Option<Value>, String> {
    let m = &s.model;
    let Ok(ids) = ids_param("delete", m, p) else { return Ok(None) };
    if crate::groups::commands::instances_in(m, &ids).is_empty() {
        return Ok(None);
    }
    let mut q = p.clone();
    q["ids"] = json!(crate::groups::with_members(m, &ids));
    if let Some(o) = q.as_object_mut() {
        o.remove("id");
    }
    Ok(Some(q))
}

/// Deletes elements `ids` as `delete` does, for the commands that delete on their way.
pub(crate) fn delete_ids(s: &mut Session, ids: &[Id]) -> Result<(), String> {
    delete_indexed(s, &json!({"ids": ids})).map(|_| ())
}

/// `delete`'s params with the floors and ceilings of the rooms among them added, when there are any and `keep_finishes`
/// isn't given.
pub(super) fn with_finishes(s: &Session, p: &Value) -> Result<Option<Value>, String> {
    let c = "delete";
    let keep = flag(c, p, "keep_finishes")?;
    let m = &s.model;
    let Ok(mut ids) = ids_param(c, m, p) else { return Ok(None) };
    let own: Vec<Id> = ids
        .iter()
        .filter_map(|id| match m.elements.get(*id) {
            Some(Element::Room(r)) => Some([r.floor, r.ceiling]),
            _ => None,
        })
        .flatten()
        .filter_map(|f| m.elements.id(f.connected()?))
        .filter(|id| !ids.contains(id))
        .collect();
    if own.is_empty() || keep {
        // (The key is `delete`'s own: what deletes is given the ids alone.)
        return Ok(keep.then(|| json!({"ids": ids})));
    }
    ids.extend(own);
    Ok(Some(json!({"ids": ids})))
}

/// Refused for the project's information, which a project keeps: emptied, it says nothing.
pub(super) fn deletable(c: &str, m: &Model, ids: &[Id]) -> Result<(), String> {
    match ids.iter().find(|id| matches!(m.elements.get(**id), Some(Element::ProjectInfo(_)))) {
        Some(id) => Err(bad(c, format!("{id} is the project's information, which a project keeps; empty its fields with `project_info`"))),
        None => Ok(()),
    }
}

pub(super) fn delete_indexed(s: &mut Session, p: &Value) -> R {
    let m = &s.model;
    let ids = ids_param("delete", m, p)?;
    deletable("delete", m, &ids)?;
    let lookup = m.lookup();
    let mut gone: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    let mut frontier = gone.clone();
    // Only referrers can be hosted by a deleted element. Keep the original cascade rules.
    while !frontier.is_empty() {
        let candidates: BTreeSet<Id> = frontier.iter().flat_map(|g| lookup.referrers(g)).collect();
        let mut next = BTreeSet::new();
        for id in candidates {
            let guid = m.guid(id);
            if gone.contains(&guid) {
                continue;
            }
            let hosted = match m.elements.get(id) {
                Some(Element::Wall(w)) => w.panel_of.is_some_and(|q| gone.contains(&q.host)),
                Some(Element::Door(o) | Element::Window(o)) => gone.contains(&o.host),
                Some(Element::Railing(r)) => r.host.is_some_and(|h| gone.contains(&h)),
                Some(Element::Rebar(rb)) => rb.host.is_some_and(|h| gone.contains(&h)),
                Some(Element::Component(cp)) => cp.host.is_some_and(|h| gone.contains(&h.host.guid())),
                Some(Element::PlanView(v)) => gone.contains(&v.level) || v.parent.is_some_and(|p| gone.contains(&p)),
                // A detail goes with its parent, as its callout does with it.
                Some(Element::DetailView(v)) => gone.contains(&v.parent),
                Some(Element::Tag(t)) => gone.contains(&t.host) || t.view.is_some_and(|v| gone.contains(&v)),
                Some(Element::Dimension(d)) => d.view.is_some_and(|v| gone.contains(&v)),
                Some(Element::Dimension3D(d)) => gone.contains(&d.view),
                Some(Element::Viewport(v)) => gone.contains(&v.sheet) || gone.contains(&v.view),
                Some(Element::Text(n)) => gone.contains(&n.view),
                Some(Element::Annotation(a)) => gone.contains(&a.view),
                Some(Element::NorthArrow(n)) => gone.contains(&n.view),
                Some(Element::DetailLine(l)) => gone.contains(&l.view),
                Some(Element::FilledRegion(r)) => gone.contains(&r.view),
                Some(Element::DetailGroup(g)) => gone.contains(&g.view),
                Some(Element::RepeatingDetail(r)) => gone.contains(&r.view),
                Some(Element::Spot(sp)) => gone.contains(&sp.view) || sp.host.is_some_and(|h| gone.contains(&h)),
                Some(Element::CadImport(ci)) => ci.view.is_some_and(|v| gone.contains(&v)),
                // A board takes its circuits.
                Some(Element::Circuit(x)) => gone.contains(&x.panel),
                // And its panel schedules.
                Some(Element::PanelSchedule(v)) => gone.contains(&v.panel),
                // A member takes its detail.
                Some(Element::RebarDetail(v)) => gone.contains(&v.host),
                // A framing member goes with its system and its host; a system with its host.
                Some(Element::FramingMember(mb)) => {
                    mb.host.is_some_and(|h| gone.contains(&h)) || mb.system.is_some_and(|s| gone.contains(&s))
                }
                Some(Element::FramingSystem(sys)) => sys.host.is_some_and(|h| gone.contains(&h)),
                _ => false,
            };
            if hosted {
                next.insert(guid);
            }
        }
        gone.extend(&next);
        frontier = next;
    }
    let mut dimensions: BTreeSet<Id> =
        gone.iter().flat_map(|g| lookup.referrers(g)).filter(|id| matches!(m.elements.get(*id), Some(Element::Dimension(_)))).collect();
    let mut kept = Vec::new();
    while let Some(id) = dimensions.pop_first() {
        let guid = m.guid(id);
        let Some(Element::Dimension(d)) = m.elements.get(id) else { continue };
        if gone.contains(&guid) || !d.refs.iter().any(|r| gone.contains(&r.target())) {
            continue;
        }
        let mut d = d.clone();
        d.refs.retain(|r| !gone.contains(&r.target()));
        if d.refs.len() < 2 {
            gone.insert(guid);
            // The oracle visits dimensions once in id order; preserve that ordering even
            // when a dimension references another dimension that has just gone.
            dimensions.extend(
                lookup.referrers(&guid).filter(|other| *other > id && matches!(m.elements.get(*other), Some(Element::Dimension(_)))),
            );
        } else {
            kept.push((id, d));
        }
    }
    // What goes takes what is pinned with it: refuse, rather than delete what was locked.
    let pinned: Vec<Id> = gone.iter().filter(|g| m.pinned.contains(*g)).filter_map(|g| m.elements.id(*g)).collect();
    refuse_pinned("delete", m, &pinned, "delete")?;
    let mut deleted: Vec<Id> = gone.iter().filter_map(|g| m.elements.id(*g)).collect();
    deleted.sort_unstable();
    let removed_systems: Vec<Id> =
        deleted.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::FramingSystem(_)))).collect();
    let removed_members: Vec<Id> =
        deleted.iter().copied().filter(|id| matches!(m.elements.get(*id), Some(Element::FramingMember(_)))).collect();
    let ties: BTreeSet<Id> = gone
        .iter()
        .flat_map(|g| lookup.referrers(g))
        .filter(|id| match m.elements.get(*id) {
            Some(Element::Wall(w)) => w.attach_top.is_some_and(|g| gone.contains(&g)) || w.attach_base.is_some_and(|g| gone.contains(&g)),
            Some(Element::Column(col) | Element::StructuralColumn(col)) => {
                col.attach_top.is_some_and(|g| gone.contains(&g)) || col.attach_base.is_some_and(|g| gone.contains(&g))
            }
            Some(Element::Roof(r)) => r.join.is_some_and(|g| gone.contains(&g)),
            // A railing loses the hosts that go, beyond the one it is made along.
            Some(Element::Railing(r)) => r.hosts.iter().any(|g| gone.contains(g)),
            // A 3D view whose work plane's level goes sketches on the lowest level again.
            Some(Element::View3D(v)) => v.work_plane.as_ref().is_some_and(|wp| wp.level.is_some_and(|l| gone.contains(&l))),
            // A board supplied by one that goes is left without a supply.
            Some(Element::Component(c)) => c.panel.as_ref().and_then(|p| p.supply_from).is_some_and(|up| gone.contains(&up)),
            // A circuit loses the devices that go, and stays, a spare, when none is left.
            Some(Element::Circuit(x)) => x.devices.iter().any(|d| gone.contains(d)),
            // A framing system loses the members that go; a member gone directly leaves its system.
            Some(Element::FramingSystem(sys)) => sys.members.iter().any(|g| gone.contains(g)),
            _ => false,
        })
        .collect();
    // Linework is not currently part of Element::refs; inspect the small view index as
    // well as graphics overrides, without mutably visiting every model element.
    let views: BTreeSet<Id> = lookup
        .levels()
        .chain(["planview", "section", "elevation", "detail", "view3d"].into_iter().flat_map(|cat| lookup.rare(cat)))
        .filter(|id| !gone.contains(&m.guid(*id)))
        .filter(|id| {
            let e = m.elements.get(*id);
            e.and_then(graphics::graphics_of_element)
                .is_some_and(|g| g.elements.keys().any(|id| gone.contains(id)) || g.linework.iter().any(|l| gone.contains(&l.element)))
                || e.and_then(crate::underlay::of_element).is_some_and(|u| gone.contains(&u.view))
        })
        .collect();
    // A plan whose view range is measured from a level that goes is measured from its own level, at the height it was.
    let rebased = crate::view_range::rebased(&s.model, &gone);
    let m = s.model_mut();
    m.pinned.retain(|g| !gone.contains(g));
    for id in &gone {
        m.elements.remove(id);
    }
    massing::forget(m, &gone);
    for id in views {
        if let Some(g) = m.elements.get_mut(id).and_then(graphics::graphics_mut) {
            g.elements.retain(|id, _| !gone.contains(id));
            g.linework.retain(|l| !gone.contains(&l.element));
        }
        // A view whose underlay's view goes shows none.
        if let Some(slot) = m.elements.get_mut(id).and_then(crate::underlay::slot)
            && slot.as_ref().is_some_and(|u| gone.contains(&u.view))
        {
            *slot = None;
        }
    }
    for (id, r) in rebased {
        if let Some(slot) = m.elements.get_mut(id).and_then(crate::view_range::of_mut) {
            *slot = r;
        }
    }
    for (id, d) in kept {
        m.elements.insert(id, Element::Dimension(d));
    }
    for id in ties {
        match m.elements.get_mut(id) {
            Some(Element::Wall(w)) => {
                if w.attach_top.is_some_and(|g| gone.contains(&g)) {
                    w.attach_top = None;
                }
                if w.attach_base.is_some_and(|g| gone.contains(&g)) {
                    w.attach_base = None;
                }
            }
            Some(Element::Column(col) | Element::StructuralColumn(col)) => {
                if col.attach_top.is_some_and(|g| gone.contains(&g)) {
                    col.attach_top = None;
                }
                if col.attach_base.is_some_and(|g| gone.contains(&g)) {
                    col.attach_base = None;
                }
            }
            Some(Element::Roof(r)) if r.join.is_some_and(|g| gone.contains(&g)) => r.join = None,
            Some(Element::View3D(v)) if v.work_plane.as_ref().is_some_and(|wp| wp.level.is_some_and(|l| gone.contains(&l))) => {
                v.work_plane = None
            }
            Some(Element::Component(c)) => {
                if let Some(p) = &mut c.panel
                    && p.supply_from.is_some_and(|up| gone.contains(&up))
                {
                    p.supply_from = None;
                }
            }
            Some(Element::Circuit(x)) => x.devices.retain(|d| !gone.contains(d)),
            // A system loses the members that go; a member gone directly leaves its system.
            Some(Element::FramingSystem(sys)) => sys.members.retain(|g| !gone.contains(g)),
            Some(Element::Railing(r)) => r.hosts.retain(|g| !gone.contains(g)),
            _ => {}
        }
    }
    Ok(json!({"deleted": deleted, "removed_systems": removed_systems, "removed_members": removed_members}))
}
