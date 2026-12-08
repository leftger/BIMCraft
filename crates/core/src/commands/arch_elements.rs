#[allow(unused_imports)]
use super::*;

pub(super) fn curtain_panel_wall(s: &mut Session, p: &Value) -> R {
    let c = "curtain_panel_wall";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let (column, row) = (whole(c, p, "column")?, whole(c, p, "row")?);
    let host = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?.clone();
    let laid = crate::curtain::layout(m, &host);
    // A merged panel goes by its first cell, which a wall in its place stands in, over all of it.
    let (column, row) = laid.merged.get(&(column, row)).copied().unwrap_or((column, row));
    if !laid.has(crate::curtain::Address::Cell { column, row }) {
        return Err(bad(c, format!("no such cell on wall {id} at column {column}, row {row}; `curtain_parts` lists them")));
    }
    let type_name = match string(c, p, "type")? {
        Some(n) => n,
        None => m.default_type("wall").map(String::from).ok_or_else(|| bad(c, "the project has no wall type"))?,
    };
    match m.types.wall.get(&type_name) {
        None => return Err(bad(c, format!("no wall type `{type_name}`"))),
        Some(t) if t.curtain.is_some() => return Err(bad(c, format!("`{type_name}` is a curtain wall: a cell takes a plain wall"))),
        Some(_) => {}
    }
    let guid = m.guid(id);
    let panel_of = Some(crate::curtain::PanelOf { host: guid, column, row });
    let new = Wall {
        type_name,
        panel_of,
        curtain: None,
        room_bounding: false,
        location: Location::Centre,
        profile: Vec::new(),
        attach_top: None,
        attach_base: None,
        slant: 0.0,
        ..host
    };
    let made = s.model_mut().insert(Element::Wall(new));
    Ok(json!({"id": made}))
}

pub(super) fn floor_by_face(s: &mut Session, p: &Value) -> R {
    let (mass, ms) = mass_of("floor_by_face", &s.model, p)?;
    let (level, offset) = ms.top_face();
    let made = floor(s, &passing(p, &["type"], json!({"boundary": ms.top_ring(), "level": level, "offset": offset})))?;
    mark(s, &made["id"], massing::FACE, json!({"mass": mass, "face": "top"}));
    Ok(made)
}

pub(super) fn roof_by_face(s: &mut Session, p: &Value) -> R {
    let (mass, ms) = mass_of("roof_by_face", &s.model, p)?;
    let (level, offset) = ms.top_face();
    let q = json!({"boundary": ms.top_ring(), "level": level, "offset": offset, "slope": 0, "overhang": 0});
    let made = roof(s, &passing(p, &["type", "slope", "overhang"], q))?;
    mark(s, &made["id"], massing::FACE, json!({"mass": mass, "face": "top"}));
    Ok(made)
}

pub(super) fn update_by_face(s: &mut Session, p: &Value) -> R {
    let c = "update_by_face";
    let m = &s.model;
    let made_by_face = || m.elements.iter().filter_map(|(id, e)| Some((*id, massing::face_of(e)?)));
    let ids: Vec<Id> = match (absent(p.get("ids")) && absent(p.get("id")), id_opt(c, p, "mass")?) {
        (false, Some(_)) => return Err(bad(c, "give `ids` or `mass`, not both")),
        (true, Some(mass)) => {
            mass_of(c, m, p)?;
            made_by_face().filter(|(_, (of, _))| m.same(*of, mass)).map(|(id, _)| id).collect()
        }
        (false, None) => {
            let ids = ids_param(c, m, p)?;
            if let Some(id) = ids.iter().find(|id| m.elements.get(id).and_then(massing::face_of).is_none()) {
                return Err(bad(c, format!("{id} isn't made by face; `wall_by_face`, `floor_by_face` and `roof_by_face` make them")));
            }
            ids
        }
        (true, None) => made_by_face().map(|(id, _)| id).collect(),
    };
    if ids.is_empty() {
        return Err(bad(
            c,
            "nothing is made by face: `wall_by_face`, `floor_by_face` and `roof_by_face` make walls, floors and roofs that follow a mass",
        ));
    }
    let (mut changed, mut same, mut gone) = (Vec::new(), Vec::new(), Vec::new());
    for id in ids {
        let Some((e, (mass, face))) = m.elements.get(id).and_then(|e| Some((e, massing::face_of(e)?))) else { continue };
        let mut now = e.clone();
        match m.elements.get(mass) {
            Some(Element::Mass(ms)) => match massing::follow(&mut now, ms, m.elements.id(mass).unwrap_or_default(), face) {
                Ok(()) if now == *e => same.push(id),
                Ok(()) => changed.push((id, now)),
                Err(why) => gone.push(format!("{} {id} {why}", e.category())),
            },
            _ => gone.push(format!("{} {id} was made from mass {mass}, which isn't there", e.category())),
        }
    }
    if !gone.is_empty() {
        return Err(bad(c, gone.join("; ")));
    }
    let updated: Vec<Id> = changed.iter().map(|(id, _)| *id).collect();
    for (id, e) in changed {
        s.model_mut().elements.insert(id, e);
    }
    Ok(json!({"updated": updated, "unchanged": same}))
}

pub(super) fn room(s: &mut Session, p: &Value) -> R {
    let c = "room";
    let m = &s.model;
    let point = point_req(c, p, "point")?;
    let level = level_param(c, m, p, "level")?;
    let name = string(c, p, "name")?.unwrap_or_else(|| m.language.word("Room").into());
    let number = match string(c, p, "number")? {
        Some(n) => n,
        None => next_number(m.elements.values().filter_map(|e| match e {
            Element::Room(r) => Some(r.number.as_str()),
            _ => None,
        })),
    };
    let mut r = Room::new(level, point, name, number.clone());
    r.type_name = type_param(c, p, m, "room")?;
    if !m.types.room.contains_key(&r.type_name) {
        let names: Vec<&str> = m.types.room.keys().map(String::as_str).collect();
        return Err(bad(c, format!("there is no room type `{}` (there are: {}); `type` makes one", r.type_name, names.join(", "))));
    }
    r.frozen = flag(c, p, "frozen")?;
    r.base_offset = num(c, p, "base_offset")?.unwrap_or(0.0);
    let limit_offset = num(c, p, "limit_offset")?;
    // Unless told, up to 300 mm under the level above; with none above, not bounded, 2500 mm tall.
    (r.top_level, r.limit_offset) = match (p.get("top_level"), limit_offset) {
        (v, None) if absent(v) => match m.level_above(level) {
            Some(above) => (Some(above), crate::model::ROOM_BELOW_ABOVE),
            None => (None, crate::model::ROOM_LIMIT_OFFSET),
        },
        (v, offset) if absent(v) => (None, offset.unwrap_or(crate::model::ROOM_LIMIT_OFFSET)),
        (_, offset) => (Some(level_param(c, m, p, "top_level")?), offset.unwrap_or(0.0)),
    };
    if let Some(wall) = m.wall_holding(&r, m.room_area) {
        return Err(bad(
            c,
            format!(
                "[{}, {}] lies inside wall {}; place a room in the space between walls, not in a wall",
                point.0,
                point.1,
                m.shown(wall)
            ),
        ));
    }
    // Unbounded, it is placed all the same, as Revit's, with a warning that says why.
    let (area, warning) = match m.room_bound(&r, m.room_area) {
        Ok(region) => (m2(region.area()), None),
        Err(Unbound::NotEnclosed) => (
            0.0,
            Some(format!(
                "[{}, {}] isn't enclosed by walls or room separation lines on {}: the room is placed unbounded, a {} mm square, \
                 until they close round it",
                point.0,
                point.1,
                level_name(m, level),
                crate::model::UNBOUNDED_ROOM
            )),
        ),
        Err(Unbound::Shared(other)) => (
            0.0,
            Some(format!(
                "room {} is already in this space; two rooms can't share one, so this one is placed unbounded: move it, delete \
                 one of them, or part them with a room separation line",
                m.shown(other)
            )),
        ),
    };
    let id = s.model_mut().insert(Element::Room(r));
    let mut out = json!({"id": id, "number": number, "area_m2": area});
    if let Some(w) = warning {
        out["warning"] = json!(w);
    }
    Ok(out)
}

/// The elements whose reference lines may come within `reach` mm of `p` in a plan of `level`, by id: the walls near it
/// that span the plan's cut height (a wall's faces and caps stay within twice the thickest wall's thickness of its location
/// line: a cap runs on no farther than the thickest wall meeting it, [`walls::cap`]), the doors and windows in them, the
/// grids, and the columns (and structural columns) near it that the plan cuts, from whatever level they stand on.
pub(super) fn near_point(m: &Model, level: Guid, p: P2, reach: f64) -> BTreeSet<Id> {
    let look = m.lookup();
    let thickest = m.types.wall.values().map(|t| t.thickness).filter(|t| t.is_finite()).fold(0.0, f64::max);
    // Of the walls the plan cuts: those that span its cut height.
    let cut = m.plan_range(level).cut;
    let walls = look.walls_near_at(&[([p.0, p.1, p.0, p.1], cut, cut)], reach + 2.0 * thickest + 1.0);
    let mut out = BTreeSet::new();
    for &w in &walls {
        let g = m.guid(w);
        out.extend(
            look.referrers(&g).filter(|id| matches!(m.elements.get(*id), Some(Element::Door(o) | Element::Window(o)) if o.host == g)),
        );
    }
    out.extend(walls);
    out.extend(look.grids());
    // A column's lines stay within its width or depth, the greater, of its centre.
    out.extend(look.rare("column").chain(look.rare("structuralcolumn")).filter(|&id| match m.elements.get(id) {
        Some(e @ (Element::Column(c) | Element::StructuralColumn(c))) => {
            let size = m.column_type(e).map_or(0.0, |t| t.width.max(t.depth));
            // (Near first: whether the plan cuts it asks for the plan's range, which sorts the levels.)
            c.at.dist(p) <= reach + size && m.column_cut_by(e, level)
        }
        _ => false,
    }));
    // A component's reference planes stay within [`COMPONENT_REACH`] of where it stands, the most a family's planes are
    // drawn out: those on the level.
    // (Those the lookup keeps on the level in the plan tiles near, not every component of the project.)
    out.extend(look.components_near(level, p, reach + COMPONENT_REACH).into_iter().filter(
        |&id| matches!(m.elements.get(id), Some(Element::Component(c)) if c.level == level && c.at.dist(p) <= reach + COMPONENT_REACH),
    ));
    out
}

/// How far a component's reference planes may reach from its insertion point in plan, mm, for finding the one near a point.
pub(super) const COMPONENT_REACH: f64 = 5000.0;

/// Of the lines a plan of `level` shows that `keep` takes (walls' faces, centre lines and ends,
/// doors' and windows' centres and jambs, grids, the centre lines and faces of the columns it cuts), the nearest `p`,
/// within 100 mm.
pub(crate) fn reference_near(m: &Model, level: impl Key, p: P2, keep: impl Fn(Line) -> bool) -> Option<Reference> {
    let level = m.guid(level);
    nearest_reference(m, level, p, keep, near_point(m, level, p, 100.0).into_iter())
}

/// [`reference_near`] among every element: its twin, which tests hold it to.
#[cfg(test)]
pub(crate) fn reference_near_everywhere(m: &Model, level: impl Key, p: P2, keep: impl Fn(Line) -> bool) -> Option<Reference> {
    let level = m.guid(level);
    nearest_reference(m, level, p, keep, m.elements.iter().map(|(id, _)| *id))
}

pub(super) fn nearest_reference(
    m: &Model,
    level: Guid,
    p: P2,
    keep: impl Fn(Line) -> bool,
    ids: impl Iterator<Item = Id>,
) -> Option<Reference> {
    let cut = |w: Option<&Wall>| w.is_some_and(|w| m.cut_by(w, level));
    ids.filter(|id| match m.elements.get(*id) {
        Some(Element::Wall(w)) => cut(Some(w)),
        Some(Element::Door(o) | Element::Window(o)) => cut(m.wall(o.host)),
        Some(e @ (Element::Column(_) | Element::StructuralColumn(_))) => m.column_cut_by(e, level),
        Some(Element::Grid(_)) => true,
        Some(Element::Stair(st)) => st.level == level || st.top_level == Some(level),
        Some(Element::Component(c)) => c.level == level,
        _ => false,
    })
    .filter_map(|id| m.reference_at(id, p, &keep))
    .filter(|(_, d)| *d <= 100.0)
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(r, _)| r)
}

/// Of the ends of the lines a plan of `level` (`view`, when not the level's own) shows (walls' centre lines and faces,
/// doors' and windows' jambs, grids, the corners and centre lines of the columns it cuts, its detail lines), the nearest
/// `p`, within 100 mm.
pub(crate) fn endpoint_near(m: &Model, level: Guid, view: Option<Guid>, p: P2) -> Option<Reference> {
    let plan = view.unwrap_or(level);
    let mut ids = near_point(m, level, p, 100.0);
    // The view's detail lines: what points at it.
    ids.extend(m.lookup().referrers(&m.guid(plan)).filter(|id| matches!(m.elements.get(*id), Some(Element::DetailLine(_)))));
    nearest_end(m, level, view, p, ids.into_iter())
}

/// [`endpoint_near`] among every element: its twin, which tests hold it to.
#[cfg(test)]
pub(crate) fn endpoint_near_everywhere(m: &Model, level: Guid, view: Option<Guid>, p: P2) -> Option<Reference> {
    nearest_end(m, level, view, p, m.elements.iter().map(|(id, _)| *id))
}

pub(super) fn nearest_end(m: &Model, level: Guid, view: Option<Guid>, p: P2, ids: impl Iterator<Item = Id>) -> Option<Reference> {
    let cut = |w: Option<&Wall>| w.is_some_and(|w| m.cut_by(w, level));
    let plan = view.unwrap_or(level);
    ids.filter(|id| match m.elements.get(*id) {
        Some(Element::Wall(w)) => cut(Some(w)),
        Some(Element::Door(o) | Element::Window(o)) => cut(m.wall(o.host)),
        Some(e @ (Element::Column(_) | Element::StructuralColumn(_))) => m.column_cut_by(e, level),
        Some(Element::Grid(_)) => true,
        Some(Element::DetailLine(l)) => m.same(l.view, plan),
        _ => false,
    })
    .filter_map(|id| m.endpoint_at(id, p))
    .filter(|(_, d)| *d <= 100.0)
    .min_by(|a, b| a.1.total_cmp(&b.1))
    .map(|(r, _)| r)
}

/// Of the arcs a plan of `level` (`view`, when not the level's own) shows (its curved walls' centre lines and faces, its
/// detail lines that are arcs), the one passing nearest `p`, within 100 mm.
pub(super) fn sweep_near(m: &Model, level: Guid, view: Option<Guid>, p: P2) -> Option<Reference> {
    let plan = view.unwrap_or(level);
    m.elements
        .with_guids()
        .flat_map(|(_, id, e)| {
            match e {
                Element::Wall(w) if w.arc != 0.0 && m.cut_by(w, level) => vec![Face::Centre, Face::Left, Face::Right],
                Element::DetailLine(l) if m.same(l.view, plan) => vec![Face::Centre],
                _ => Vec::new(),
            }
            .into_iter()
            .map(move |face| Reference::line(id, face))
        })
        .filter_map(|r| {
            let (c, radius, a0, sweep) = m.reference_sweep(&r).ok()?;
            // How far round from its start `p` lies, the way it sweeps: within it, the distance off it; else from its ends.
            let t = (sweep.signum() * ((p.1 - c.1).atan2(p.0 - c.0) - a0)).rem_euclid(std::f64::consts::TAU);
            let gap = if t <= sweep.abs() {
                (p.dist(c) - radius).abs()
            } else {
                let end = |a: f64| c + P2(a.cos(), a.sin()) * radius;
                p.dist(end(a0)).min(p.dist(end(a0 + sweep)))
            };
            Some((r, gap))
        })
        .filter(|(_, d)| *d <= 100.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(r, _)| r)
}

/// Of what a plan of `level` (`view`, when not the level's own) shows round (the round columns it cuts, its round footings,
/// its curved walls' centre lines and faces, its detail lines that are circles or arcs), the one whose edge passes nearest
/// `p`, within 100 mm.
pub(super) fn arc_near(m: &Model, level: Guid, view: Option<Guid>, p: P2) -> Option<Reference> {
    let plan = view.unwrap_or(level);
    m.elements
        .with_guids()
        .flat_map(|(_, id, e)| {
            match e {
                Element::Column(_) | Element::StructuralColumn(_) if m.column_cut_by(e, level) => vec![Face::Centre],
                Element::Footing(f) if f.level == level => vec![Face::Centre],
                Element::Wall(w) if w.arc != 0.0 && m.cut_by(w, level) => vec![Face::Centre, Face::Left, Face::Right],
                Element::DetailLine(l) if m.same(l.view, plan) => vec![Face::Centre],
                _ => Vec::new(),
            }
            .into_iter()
            .map(move |face| Reference::line(id, face))
        })
        .filter_map(|r| {
            let (c, radius) = m.reference_arc(&r).ok()?;
            Some((r, (p.dist(c) - radius).abs()))
        })
        .filter(|(_, d)| *d <= 100.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(r, _)| r)
}

/// A dimension in a 3D view: see its params doc.
pub(super) fn dimension_3d(s: &mut Session, p: &Value) -> R {
    let c = "dimension_3d";
    let m = &s.model;
    let default = absent(p.get("view"))
        || matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    let view = if default {
        m.default_3d()
    } else {
        let v = view_param(c, m, p, false)?;
        if !matches!(m.elements.get(v), Some(Element::View3D(_))) {
            return Err(bad(
                c,
                format!("{} isn't a 3D view; a dimension of points and edges in space goes in a 3D view", view_title(m, v)),
            ));
        }
        Some(v)
    };
    let refs = match p.get("refs") {
        Some(Value::Array(a)) if a.len() == 2 => a,
        _ => return Err(bad(c, "`refs` is two references [{at: [x, y, z], edge?: [[x, y, z], [x, y, z]]}, …]")),
    };
    let one = |v: &Value| -> Result<Ref3, String> {
        let r = serde_json::from_value::<Ref3>(v.clone()).map_err(|e| bad(c, format!("a ref is {{at: [x, y, z], edge?}}: {e}")))?;
        let fine = |q: [f64; 3]| q.iter().all(|x| x.is_finite() && x.abs() <= MAX_COORD);
        if !fine(r.at) || r.edge.is_some_and(|[a, b]| !fine(a) || !fine(b)) {
            return Err(bad(c, format!("a ref's points must be [x, y, z] in mm within ±{MAX_COORD}, got {v}")));
        }
        Ok(r)
    };
    let refs = [one(&refs[0])?, one(&refs[1])?];
    let at = point3_req(c, p, "at")?;
    let type_name = match string(c, p, "type")? {
        Some(t) => t,
        None => m.dimension_type_for_new(DimKind::Aligned),
    };
    let view = match view {
        Some(v) => v,
        None => s.model_mut().insert(Element::View3D(View3D::default_view())),
    };
    let d = Dimension3D { view: s.model.guid(view), refs, at, type_name };
    let length = crate::dims3d::length(&d);
    let id = s.model_mut().insert(Element::Dimension3D(d));
    Ok(json!({"id": id, "view": view, "length": hundredth(length)}))
}

pub(super) fn dimension(s: &mut Session, p: &Value) -> R {
    let c = "dimension";
    // With an id, it edits the dimension there rather than making one.
    if let Some(g) = id_opt(c, p, "id")? {
        return dimension_edit(s, p, g);
    }
    let m = &s.model;
    let (level, view) = if !absent(p.get("view")) {
        let id = view_param(c, m, p, false)?;
        if m.section_geometry(id).is_some() {
            (m.guid(id), Some(m.guid(id)))
        } else if matches!(m.elements.get(id), Some(Element::DetailView(_))) {
            // A detail of a plan is a plan of its own: its annotation is in the detail.
            let level = m.plan_level(id).map(|l| m.guid(l)).ok_or_else(|| bad(c, "a detail of a plan needs its parent plan"))?;
            (level, Some(m.guid(id)))
        } else {
            plan_param(c, m, &json!({"level":id}), "level")?
        }
    } else {
        annotation_plan_param(c, m, p, "level")?
    };
    let at = point_req(c, p, "at")?;
    let kind = match string(c, p, "kind")? {
        None => DimKind::Aligned,
        Some(k) => serde_json::from_value(json!(k))
            .map_err(|_| bad(c, format!("`kind` is aligned, linear, angular, radial, diameter or arc_length, not `{k}`")))?,
    };
    let mut orient: Option<Orient> = match string(c, p, "orient")? {
        None => None,
        Some(o) => Some(serde_json::from_value(json!(o)).map_err(|_| bad(c, format!("`orient` is horizontal or vertical, not `{o}`")))?),
    };
    let given = p.get("refs").and_then(Value::as_array).ok_or_else(|| bad(c, "`refs` [ref, …] is required"))?;
    let refs = dimension_refs(c, m, &s.views, level, view, kind, given)?;
    if kind == DimKind::Linear && orient.is_none() {
        // East or west of everything it measures, vertical; else horizontal.
        let xs: Vec<f64> =
            refs.iter().filter_map(|r| crate::drawing_plane::reference(m, view, r).ok()).flat_map(|(a, b)| [a.0, b.0]).collect();
        let beside = xs.iter().all(|&x| x < at.0) || xs.iter().all(|&x| x > at.0);
        orient = Some(if beside && !xs.is_empty() { Orient::Vertical } else { Orient::Horizontal });
    }
    let type_name = match name_param(c, p, "type")? {
        Some(t) => t,
        None => m.dimension_type_for_new(kind),
    };
    let text = |key: &str| string(c, p, key).map(Option::unwrap_or_default);
    let d = Dimension {
        level,
        view,
        ceiling: ceiling_param(c, m, p, view.unwrap_or(level))?,
        kind,
        orient,
        refs,
        at,
        type_name,
        prefix: text("prefix")?,
        suffix: text("suffix")?,
        above: text("above")?,
        below: text("below")?,
        replace: text("replace")?,
        equality: flag(c, p, "equality")?,
        texts: Vec::new(),
        equal: false,
        locked: Vec::new(),
        alignment: false,
    };
    let values: Vec<f64> = m.dimension_values(&d).into_iter().map(hundredth).collect();
    let id = s.model_mut().insert(Element::Dimension(d));
    Ok(json!({"id": id, "values": values}))
}

/// `refs` of a dimension being made or edited: references, `{endpoint}`, or points near what the plan shows.
pub(super) fn dimension_refs(
    c: &str,
    m: &Arc<Model>,
    views: &crate::link::Views,
    level: Guid,
    view: Option<Guid>,
    kind: DimKind,
    given: &[Value],
) -> Result<Vec<Reference>, String> {
    if given.len() > MAX_POINTS {
        return Err(bad(c, format!("`refs` has more than {MAX_POINTS} references")));
    }
    let mut refs: Vec<Reference> = Vec::new();
    if view.is_some_and(|v| m.section_geometry(v).is_some()) {
        return given
            .iter()
            .map(|v| {
                let r: Reference = serde_json::from_value(v.clone())
                    .map_err(|_| bad(c, "a section/elevation dimension needs explicit {id, face?, point?} references"))?;
                let r = resolved_reference(m, r);
                crate::drawing_plane::reference(m, view, &r).map_err(|e| bad(c, e))?;
                Ok(r)
            })
            .collect();
    }
    // What the plan draws, the links' elements with the project's: a point finds a linked wall as it finds one of its own.
    let seen = views.of(m);
    for v in given {
        let near = |q: P2, what: &str| bad(c, format!("no {what} at [{}, {}] on {}", q.0, q.1, level_name(m, level)));
        let endpoint = v.get("endpoint").filter(|_| v.as_object().is_some_and(|o| o.len() == 1));
        if let Some(e) = endpoint {
            let q = point(e).ok_or_else(|| bad(c, format!("`endpoint` is a point [x, y], not {e}")))?;
            refs.push(
                endpoint_near(&seen, level, view, q)
                    .ok_or_else(|| near(q, "end of a wall, a wall face, a door, a window, a column, a grid or a detail line"))?,
            );
            continue;
        }
        let r = match point(v) {
            Some(q) if matches!(kind, DimKind::Radial | DimKind::Diameter) => {
                arc_near(m, level, view, q).ok_or_else(|| near(q, "round column's, curved wall's, circle's or arc's edge"))?
            }
            Some(q) if kind == DimKind::ArcLength => sweep_near(m, level, view, q).ok_or_else(|| near(q, "curved wall or arc"))?,
            Some(q) => {
                // After the first: one parallel to it, or for an angle, one across it.
                let first = refs.first().and_then(|r| seen.reference_line(r).ok());
                let keep = |l: Line| first.is_none_or(|(a, b)| geom::parallel(a, b, l.0, l.1) == (kind == DimKind::Aligned));
                reference_near(&seen, level, q, keep)
                    .ok_or_else(|| near(q, "wall face, wall centre line, wall end, door, window, column, grid line or component's plane"))?
            }
            None => serde_json::from_value::<Reference>(v.clone())
                .map_err(|e| bad(c, format!("{v} is not a reference {{id, face?}} or a point [x, y]: {e}")))?,
        };
        refs.push(r);
    }
    Ok(refs.into_iter().map(|r| resolved_reference(m, kept_reference(m, views, &seen, r))).collect())
}

/// Reference `r` as this project keeps it: to an element the views bring in from a link (by its id there, from
/// [`crate::ids::LINKED`] up, or by its GUID there), it names the link and the element's GUID in the linked file, which never
/// change ([`crate::link::origin_of`]); to the project's own, as it is.
pub(super) fn kept_reference(m: &Arc<Model>, views: &crate::link::Views, seen: &Model, mut r: Reference) -> Reference {
    if r.link.is_some() {
        return r;
    }
    let shown = match r.id.pending() {
        Some(id) => Some(id),
        None if m.elements.id(r.id).is_none() => seen.elements.id(r.id),
        None => None,
    };
    if let Some(id) = shown.filter(|id| crate::link::is_linked(*id))
        && let Some((link, g)) = views.origin_of(m, id)
    {
        r.id = g;
        r.link = Some(m.guid(link));
    }
    r
}

/// Whether two stations' references are one segment's two ends, in either order.
pub(super) fn segment_pair_is(a: &Reference, b: &Reference, c: &Reference, d: &Reference) -> bool {
    (same_reference(a, c) && same_reference(b, d)) || (same_reference(a, d) && same_reference(b, c))
}

/// Where the segment between references `a` and `b` lies in `stations`: its index, when they are two neighbours there.
pub(super) fn segment_of(stations: &[(f64, Line, Reference)], a: &Reference, b: &Reference) -> Option<usize> {
    stations.windows(2).position(|w| segment_pair_is(a, b, &w[0].2, &w[1].2))
}

/// Edits dimension `g`: its references, line, kind, orientation, type, text and equality; its locks and segment texts
/// follow the pairs of references they were on.
pub(super) fn dimension_edit(s: &mut Session, p: &Value, g: Guid) -> R {
    let c = "dimension";
    let m = &s.model;
    let id = m.elements.id(g).ok_or_else(|| bad(c, format!("no element {g}")))?;
    let Some(Element::Dimension(old)) = m.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", m.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    if old.alignment {
        return Err(bad(c, "an alignment lock's dimension can't be edited: unlock it first"));
    }
    let old = old.clone();
    let mut d = old.clone();
    if let Some(k) = string(c, p, "kind")? {
        d.kind = serde_json::from_value(json!(k))
            .map_err(|_| bad(c, format!("`kind` is aligned, linear, angular, radial, diameter or arc_length, not `{k}`")))?;
    }
    if let Some(o) = string(c, p, "orient")? {
        d.orient = Some(serde_json::from_value(json!(o)).map_err(|_| bad(c, format!("`orient` is horizontal or vertical, not `{o}`")))?);
    }
    if let Some(t) = name_param(c, p, "type")? {
        d.type_name = t;
    }
    if let Some(at) = point_opt(c, p, "at")? {
        d.at = at;
    }
    for (key, slot) in [
        ("prefix", &mut d.prefix),
        ("suffix", &mut d.suffix),
        ("above", &mut d.above),
        ("below", &mut d.below),
        ("replace", &mut d.replace),
    ] {
        if let Some(t) = string(c, p, key)? {
            *slot = t;
        }
    }
    if !absent(p.get("equality")) {
        d.equality = flag(c, p, "equality")?;
    }
    let mut remap = false;
    if let Some(given) = p.get("refs").filter(|v| !v.is_null()) {
        let given = given.as_array().ok_or_else(|| bad(c, format!("`refs` is [ref, …], not {given}")))?;
        let refs = dimension_refs(c, m, &s.views, old.level, old.view, d.kind, given)?;
        if refs.len() < 2 {
            return Err(bad(c, "`refs` is at least two references"));
        }
        if let Some((i, j)) =
            (0..refs.len()).find_map(|i| (i + 1..refs.len()).find(|&j| same_reference(&refs[i], &refs[j])).map(|j| (i, j)))
        {
            return Err(bad(c, format!("`refs` has a duplicate: {} at {i} and {j}", reference_way(&refs[i]))));
        }
        d.refs = refs;
        remap = true;
    }
    if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) {
        d.equal = false;
        d.locked.clear();
    }
    let old_st = m.stations(&old).1;
    if remap {
        let new_st = m.stations(&d).1;
        if d.equal && new_st.len() < 3 {
            return Err(bad(c, "an equal dimension needs two segments at least"));
        }
        d.locked = old
            .locked
            .iter()
            .filter_map(|l| {
                let (a, b) = (old_st.get(l.segment)?.2, old_st.get(l.segment + 1)?.2);
                Some(crate::model::Lock { segment: segment_of(&new_st, &a, &b)?, length: l.length })
            })
            .collect();
        let numbers = m.dimension_labels(&old).len();
        d.texts = old
            .texts
            .iter()
            .filter_map(|t| {
                let segment = if t.segment + 1 < old_st.len() {
                    let (a, b) = (old_st.get(t.segment)?.2, old_st.get(t.segment + 1)?.2);
                    segment_of(&new_st, &a, &b)?
                } else if t.segment < numbers {
                    t.segment.min(new_st.len().saturating_sub(1))
                } else {
                    return None;
                };
                Some(crate::model::SegmentText { segment, ..t.clone() })
            })
            .collect();
        d.texts.sort_by_key(|t| t.segment);
    }
    let values: Vec<f64> = s.model.dimension_values(&d).into_iter().map(hundredth).collect();
    let refs = d.refs.clone();
    s.model_mut().elements.insert(id, Element::Dimension(d));
    Ok(json!({"id": id, "values": values, "refs": refs}))
}

pub(super) fn tag(s: &mut Session, p: &Value) -> R {
    let c = "tag";
    let m = &s.model;
    let offset = point_opt(c, p, "offset")?;
    let leader = flag(c, p, "leader")?;
    let label = string(c, p, "label")?.filter(|l| !l.trim().is_empty());
    let (level, view) = annotation_plan_param(c, m, p, "level")?;
    let ceiling = ceiling_param(c, m, p, view.unwrap_or(level))?;
    let hosts = if absent(p.get("ids")) && absent(p.get("id")) {
        // Tag All: the plan's doors and windows, or its `category`, that have no tag in it.
        let of = string(c, p, "category")?.map(|s| category(&s));
        let kind = of.clone().unwrap_or_else(|| "door and window".into());
        let plan = view.unwrap_or(level);
        let tagged: BTreeSet<Guid> = m
            .elements
            .values()
            .filter_map(|e| match e {
                Element::Tag(t) if m.annotation_in(e, plan, ceiling) => Some(t.host),
                _ => None,
            })
            .collect();
        // What the plan hides isn't tagged: its tag would hang there on nothing.
        let look = Look::of(m, level);
        let open: Vec<Id> = m
            .elements
            .iter()
            .filter(|(id, e)| {
                of.as_deref().map_or(matches!(e, Element::Door(_) | Element::Window(_)), |cat| e.category() == cat)
                    && !tagged.contains(&m.guid(*id))
                    && m.level_of(e) == Some(level)
                    && look.shows(**id)
            })
            .map(|(id, _)| *id)
            .collect();
        if open.is_empty() {
            return Err(bad(c, format!("nothing to tag: {} has no {kind} without a tag", level_name(m, level))));
        }
        open
    } else {
        ids_param(c, m, p)?
    };
    let tags: Vec<Tag> = hosts
        .iter()
        .map(|&host| Tag {
            host: m.guid(host),
            view,
            ceiling,
            offset: offset.unwrap_or_else(|| m.tag_offset(host)),
            leader,
            label: label.clone(),
        })
        .collect();
    let m = s.model_mut();
    let ids: Vec<Id> = tags.into_iter().map(|t| m.insert(Element::Tag(t))).collect();
    Ok(json!({"ids": ids}))
}

pub(super) fn text_note(s: &mut Session, p: &Value) -> R {
    let c = "text";
    if p.get("size").is_some() {
        return Err(bad(c, "a note's size is its text type's: give `type` (`text_type` lists them, and makes one of a size)"));
    }
    only(c, p, &["text", "at", "view", "ceiling", "type", "angle", "leader", "leader_kind", "override_format", "runs"])?;
    let m = &s.model;
    let text = note_text(c, p)?.ok_or_else(|| bad(c, "`text` is required"))?;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, m, p, true)?;
    let type_name = match name_param(c, p, "type")? {
        Some(n) => n,
        None => crate::text::default_type(&m.text_types).cloned().ok_or_else(|| bad(c, "the project has no text type; make one first"))?,
    };
    let leader_kind = match name_param(c, p, "leader_kind")? {
        None => LeaderKind::Straight,
        Some(n) => serde_json::from_value(Value::String(n.clone()))
            .map_err(|_| bad(c, format!("`leader_kind` is straight, two_segment or curved, not `{n}`")))?,
    };
    let runs = match p.get("runs") {
        v if absent(v) => Vec::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`runs`: {e}")))?,
        None => Vec::new(),
    };
    let n = Note {
        view: m.guid(view),
        ceiling: ceiling_param(c, m, p, view)?,
        at,
        text,
        type_name,
        size: None,
        angle: num(c, p, "angle")?.unwrap_or(0.0),
        leader: point_opt(c, p, "leader")?,
        leader_kind,
        override_format: flag(c, p, "override_format")?,
        runs,
    };
    let id = s.model_mut().insert(Element::Text(n));
    Ok(json!({"id": id}))
}

pub(super) fn annotation(s: &mut Session, p: &Value) -> R {
    let c = "annotation";
    only(c, p, &["family", "type", "sheet", "view", "at", "angle", "mirrored", "params"])?;
    let m = &s.model;
    let family = string(c, p, "family")?.ok_or_else(|| bad(c, "`family` is required; `inspect` lists the families"))?;
    let f = m.families.get(&family).ok_or_else(|| {
        let names: Vec<&str> = m.families.keys().map(String::as_str).collect();
        bad(c, format!("family `{family}` doesn't exist (there are: {})", names.join(", ")))
    })?;
    if !f.is_annotation() {
        return Err(bad(
            c,
            format!(
                "family `{family}` is a component's, not an annotation family: place it with `component`, or make its category `annotation`"
            ),
        ));
    }
    let type_name = match string(c, p, "type")? {
        Some(t) => t,
        None => f.types.keys().next().cloned().ok_or_else(|| bad(c, format!("family `{family}` has no type")))?,
    };
    let sheet = match p.get("sheet").filter(|v| !v.is_null()) {
        None => None,
        Some(Value::String(n)) => Some(m.sheet_numbered(n).ok_or_else(|| bad(c, format!("no sheet numbered `{n}`")))?),
        Some(v) => Some(v.as_u64().filter(|id| m.sheet(*id).is_some()).ok_or_else(|| bad(c, format!("`sheet`: {v} is not a sheet")))?),
    };
    let view = match p.get("view").filter(|v| !v.is_null()) {
        None => None,
        Some(_) if sheet.is_some() => return Err(bad(c, "`sheet` or `view`, not both: where the symbol goes")),
        Some(_) => Some(view_param(c, m, p, false)?),
    };
    let (view, sheet_number) = match (sheet, view) {
        (Some(sh), None) => (sh, Some(m.sheet(sh).map_or_else(String::new, |s| s.number.clone()))),
        (None, Some(v)) => {
            if !matches!(m.elements.get(v), Some(Element::Level(_) | Element::PlanView(_) | Element::Section(_) | Element::Elevation(_))) {
                return Err(bad(c, "`view` is a sheet, a plan, a ceiling plan, a section, an elevation or a detail view"));
            }
            (v, None)
        }
        (None, None) => return Err(bad(c, "`sheet` or `view` is required: where the symbol goes")),
        (Some(_), Some(_)) => return Err(bad(c, "`sheet` or `view`, not both: where the symbol goes")),
    };
    let view_guid = m.guid(view);
    let at = point_req(c, p, "at")?;
    let params: BTreeMap<String, Value> = match p.get("params") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(o)) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(v) => return Err(bad(c, format!("`params` is {{parameter: value}}, not {v}"))),
    };
    if let Some(k) = params.keys().find(|k| !f.parameters.iter().any(|p| p.name == **k)) {
        let names: Vec<&str> = f.parameters.iter().map(|p| p.name.as_str()).collect();
        return Err(bad(c, format!("`params`: `{k}` isn't a parameter of `{family}` (there are: {})", names.join(", "))));
    }
    let values = f.values(&type_name, &params).map_err(|e| bad(c, e))?;
    crate::family::annotation::marks(f, &values).map_err(|e| bad(c, e))?;
    let size = crate::family::annotation::bounds(f, &values)
        .map_err(|e| bad(c, e))?
        .map_or(json!([0.0, 0.0]), |[lo, hi]| json!([hi.0 - lo.0, hi.1 - lo.1]));
    let scale = f.scale_with_view;
    let upright = f.text_upright;
    let rotates = f.text_rotates;
    let id = s.model_mut().insert(Element::Annotation(Annotation {
        view: view_guid,
        family: family.clone(),
        type_name: type_name.clone(),
        at,
        angle: num(c, p, "angle")?.unwrap_or(0.0),
        mirrored: flag(c, p, "mirrored")?,
        params,
    }));
    let mut out = json!({"id": id, "family": family, "type": type_name, "view": view_guid, "at": at, "size": size,
        "scale_with_view": scale, "text_upright": upright, "text_rotates": rotates});
    if let Some(n) = sheet_number {
        out["sheet"] = json!(n);
    }
    Ok(out)
}

/// A note's `text`: up to [`crate::text::MAX_NOTE`] characters.
pub(super) fn note_text(c: &str, p: &Value) -> Result<Option<String>, String> {
    match p.get("text") {
        v if absent(v) => Ok(None),
        Some(Value::String(t)) if t.chars().count() <= crate::text::MAX_NOTE => Ok(Some(t.clone())),
        Some(v) => Err(bad(c, format!("`text` must be text of at most {} characters, got {v}", crate::text::MAX_NOTE))),
        None => Ok(None),
    }
}

/// The sheet or view a table annotation is in: `sheet` by number, name or id, else `view`.
pub(super) fn table_view(c: &str, m: &Model, p: &Value) -> Result<Guid, String> {
    if let Some(v) = p.get("sheet").filter(|v| !absent(Some(v))) {
        let id = match v {
            Value::String(n) if Guid::parse(n).is_none() => m.sheet_numbered(n).ok_or_else(|| bad(c, format!("there's no sheet `{n}`")))?,
            _ => element_id(c, m, v)?,
        };
        if m.sheet(id).is_none() {
            return Err(bad(c, format!("{id} isn't a sheet")));
        }
        return Ok(m.guid(id));
    }
    let view = view_param(c, m, p, true)?;
    Ok(m.guid(view))
}

/// The table a table command edits, when it gives an `id`.
pub(super) fn table_edit(c: &str, m: &Model, p: &Value) -> Result<Option<TableAnnotation>, String> {
    match p.get("id") {
        v if absent(v) => Ok(None),
        Some(v) => {
            let id = element_id(c, m, v)?;
            match m.elements.get(id) {
                Some(Element::Table(t)) => Ok(Some(t.clone())),
                Some(e) => Err(bad(c, format!("{id} is a {}, not a table", e.category()))),
                None => Err(bad(c, format!("there's no element {id}"))),
            }
        }
        None => Ok(None),
    }
}

/// The columns a table command gives: names alone, or in full.
pub(super) fn table_columns(c: &str, p: &Value) -> Result<Option<Vec<TableColumn>>, String> {
    match p.get("columns") {
        v if absent(v) => Ok(None),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| match v {
                Value::String(s) => Ok(TableColumn { heading: s.clone(), ..TableColumn::default() }),
                v => serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`columns`: {e}"))),
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(v) => Err(bad(c, format!("`columns` is a list, not {v}"))),
        None => Ok(None),
    }
}

/// A table command's rows: literal text, or `{value, source}`.
pub(super) fn table_rows(c: &str, p: &Value) -> Result<Option<Vec<Vec<Cell>>>, String> {
    match p.get("rows") {
        v if absent(v) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| bad(c, format!("`rows`: {e}"))),
        None => Ok(None),
    }
}

pub(super) fn table_merges(c: &str, p: &Value) -> Result<Option<Vec<Merge>>, String> {
    match p.get("merges") {
        v if absent(v) => Ok(None),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| bad(c, format!("`merges`: {e}"))),
        None => Ok(None),
    }
}

pub(super) fn table_style(c: &str, p: &Value) -> Result<Option<TableStyle>, String> {
    match p.get("style") {
        v if absent(v) => Ok(None),
        Some(Value::String(name)) if name == "KD" => Ok(Some(TableStyle { heading_fill: true, row_height: 6.0, ..TableStyle::default() })),
        Some(v) => serde_json::from_value(v.clone()).map(Some).map_err(|e| bad(c, format!("`style`: {e}"))),
        None => Ok(None),
    }
}

/// Text items of a note block.
pub(super) fn table_items(c: &str, p: &Value) -> Result<Option<Vec<String>>, String> {
    match p.get("items") {
        v if absent(v) => Ok(None),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| v.as_str().map(String::from).ok_or_else(|| bad(c, format!("`items` is a list of text, not {v}"))))
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(v) => Err(bad(c, format!("`items` is a list of text, not {v}"))),
        None => Ok(None),
    }
}

/// Apply what a table command gives to `t`.
pub(super) fn table_apply(c: &str, p: &Value, t: &mut TableAnnotation) -> Result<(), String> {
    if let Some(at) = point_opt(c, p, "at")? {
        t.at = at;
    }
    if let Some(columns) = table_columns(c, p)? {
        t.columns = columns;
    }
    if let Some(rows) = table_rows(c, p)? {
        t.rows = rows;
    }
    if let Some(merges) = table_merges(c, p)? {
        t.merges = merges;
    }
    if let Some(style) = table_style(c, p)? {
        t.style = style;
    }
    if let Some(title) = string(c, p, "title")? {
        t.title = title;
    }
    if let Some(width) = num(c, p, "width")? {
        t.width = width;
    }
    if let Some(category) = string(c, p, "category")? {
        t.category = category;
    }
    if let Some(types) = p.get("types").filter(|v| !absent(Some(v))) {
        t.types = serde_json::from_value(types.clone()).map_err(|e| bad(c, format!("`types`: {e}")))?;
    }
    if let Some(items) = table_items(c, p)? {
        t.items = items;
    }
    Ok(())
}

pub(super) fn table_note(s: &mut Session, p: &Value) -> R {
    let c = "table";
    only(c, p, &["id", "sheet", "view", "at", "columns", "rows", "merges", "style", "title", "width"])?;
    let m = &s.model;
    let edit_id = p.get("id").filter(|v| !absent(Some(v))).map(|v| element_id(c, m, v)).transpose()?;
    let mut t = match table_edit(c, m, p)? {
        Some(t) => t,
        None => TableAnnotation {
            view: table_view(c, m, p)?,
            at: point_req(c, p, "at")?,
            kind: TableKind::Table,
            columns: vec![
                TableColumn { heading: String::new(), ..TableColumn::default() },
                TableColumn { heading: String::new(), ..TableColumn::default() },
            ],
            rows: vec![vec![Cell::literal(""), Cell::literal("")]],
            ..TableAnnotation::default()
        },
    };
    table_apply(c, p, &mut t)?;
    if p.get("sheet").is_some() || p.get("view").is_some() {
        t.view = table_view(c, m, p)?;
    }
    if t.columns.is_empty() {
        t.columns = vec![TableColumn { heading: String::new(), ..TableColumn::default() }];
    }
    if t.rows.is_empty() {
        t.rows = vec![vec![Cell::literal(""); t.columns.len()]];
    }
    crate::table::check(m, &t).map_err(|e| bad(c, e))?;
    let (w, h) = crate::table::size(m, &t);
    let id = match edit_id {
        Some(id) => {
            s.model_mut().elements.insert(id, Element::Table(t));
            id
        }
        None => s.model_mut().insert(Element::Table(t)),
    };
    Ok(json!({"id": id, "kind": "table", "size": [w, h]}))
}

pub(super) fn legend_note(s: &mut Session, p: &Value) -> R {
    let c = "legend";
    only(c, p, &["id", "sheet", "view", "at", "category", "types", "columns", "title", "width", "style", "merges"])?;
    let m = &s.model;
    let edit_id = p.get("id").filter(|v| !absent(Some(v))).map(|v| element_id(c, m, v)).transpose()?;
    let edited = table_edit(c, m, p)?;
    let mut t = match edited.clone() {
        Some(t) => t,
        None => TableAnnotation {
            view: table_view(c, m, p)?,
            at: point_req(c, p, "at")?,
            kind: TableKind::Legend,
            columns: vec![
                TableColumn { heading: "Type".into(), ..TableColumn::default() },
                TableColumn { heading: "Thickness".into(), ..TableColumn::default() },
            ],
            ..TableAnnotation::default()
        },
    };
    t.kind = TableKind::Legend;
    table_apply(c, p, &mut t)?;
    if p.get("sheet").is_some() || p.get("view").is_some() {
        t.view = table_view(c, m, p)?;
    }
    if t.category.trim().is_empty() {
        return Err(bad(c, "`category` is required: a legend shows one category's types"));
    }
    // A new legend, or one whose category, types or columns changed, reads its types again.
    if edited.is_none() || p.get("category").is_some() || p.get("types").is_some() || p.get("columns").is_some() {
        t.rows = crate::table::legend_rows(m, &t.category, &t.types, &t.columns);
    }
    crate::table::check(m, &t).map_err(|e| bad(c, e))?;
    let (w, h) = crate::table::size(m, &t);
    let id = match edit_id {
        Some(id) => {
            s.model_mut().elements.insert(id, Element::Table(t));
            id
        }
        None => s.model_mut().insert(Element::Table(t)),
    };
    Ok(json!({"id": id, "kind": "legend", "size": [w, h]}))
}

pub(super) fn note_block(s: &mut Session, p: &Value) -> R {
    let c = "note_block";
    only(c, p, &["id", "sheet", "view", "at", "width", "items", "title", "style", "columns", "rows"])?;
    let m = &s.model;
    let edit_id = p.get("id").filter(|v| !absent(Some(v))).map(|v| element_id(c, m, v)).transpose()?;
    let edited = table_edit(c, m, p)?;
    let mut t = match edited.clone() {
        Some(t) => t,
        None => TableAnnotation {
            view: table_view(c, m, p)?,
            at: point_req(c, p, "at")?,
            kind: TableKind::Notes,
            columns: vec![TableColumn { heading: String::new(), ..TableColumn::default() }],
            ..TableAnnotation::default()
        },
    };
    t.kind = TableKind::Notes;
    table_apply(c, p, &mut t)?;
    if p.get("sheet").is_some() || p.get("view").is_some() {
        t.view = table_view(c, m, p)?;
    }
    if t.columns.is_empty() {
        t.columns = vec![TableColumn { heading: String::new(), ..TableColumn::default() }];
    }
    t.rows = t.items.iter().enumerate().map(|(i, item)| vec![Cell::literal(format!("{}. {item}", i + 1))]).collect();
    if t.rows.is_empty() {
        return Err(bad(c, "`items` is required: a note block needs at least one item"));
    }
    crate::table::check(m, &t).map_err(|e| bad(c, e))?;
    let (w, h) = crate::table::size(m, &t);
    let id = match edit_id {
        Some(id) => {
            s.model_mut().elements.insert(id, Element::Table(t));
            id
        }
        None => s.model_mut().insert(Element::Table(t)),
    };
    Ok(json!({"id": id, "kind": "notes", "size": [w, h]}))
}

pub(super) fn refresh_table(s: &mut Session, p: &Value) -> R {
    let c = "refresh_table";
    only(c, p, &["id", "ids"])?;
    let ids = ids_param(c, &s.model, p)?;
    let mut kept: Vec<(Id, TableAnnotation)> = Vec::new();
    for id in ids {
        let Some(Element::Table(t)) = s.model.elements.get(id) else {
            return Err(bad(c, format!("{id} isn't a table")));
        };
        let mut t = t.clone();
        crate::table::refresh(&s.model, &mut t).map_err(|e| bad(c, e))?;
        kept.push((id, t));
    }
    let mut out = Vec::new();
    for (id, t) in kept {
        let (w, h) = crate::table::size(&s.model, &t);
        let shown = crate::table::shown(&s.model, &t);
        out.push(json!({"id": id, "kind": t.kind.category(), "columns": shown.headings, "rows": shown.rows, "size": [w, h]}));
        s.model_mut().elements.insert(id, Element::Table(t));
    }
    Ok(json!({"tables": out}))
}

pub(super) fn text_type(s: &mut Session, p: &Value) -> R {
    let c = "text_type";
    let keys = ["font", "size", "bold", "italic", "underline", "width_factor", "color", "border", "border_offset", "border_pen"];
    only(c, p, &[&["name", "like", "rename", "delete"][..], &keys[..]].concat())?;
    let Some(name) = name_param(c, p, "name")? else {
        // What letters each type here: its font, or what stands in for it.
        let drawn: serde_json::Map<String, Value> =
            s.model.text_types.iter().map(|(n, t)| (n.clone(), json!(crate::text::resolve(&t.font, false, false).family()))).collect();
        let definition = s.model.standard_definition();
        let owned: Vec<&String> = definition.text_types.keys().filter(|n| s.model.text_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": s.model.text_types, "fonts": crate::text::families(), "drawn_with": drawn, "owned": owned
        }));
    };
    let exists = s.model.text_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.text_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no text type `{name}`")));
        }
        m.standard_text_type_changed(&name, None);
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::Text(n) if n.type_name == name)) {
            return Err(bad(c, format!("note {id} is of `{name}`; give it another type first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let mut t = match (m.text_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.text_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no text type `{like}` to start from")))?
        }
        (None, None) => crate::text::TextType::default(),
    };
    if let Some(f) = name_param(c, p, "font")? {
        // A font the type has already stays, though this system hasn't it (a project from another).
        if !f.trim().eq_ignore_ascii_case(t.font.trim()) {
            t.font = crate::text::known(&f).ok_or_else(|| {
                let all = crate::text::families();
                let word = f.split_whitespace().next().unwrap_or_default().to_lowercase();
                let like: Vec<&str> = all.iter().map(String::as_str).filter(|n| n.to_lowercase().contains(&word)).take(12).collect();
                let some: Vec<&str> = if like.is_empty() { all.iter().map(String::as_str).take(12).collect() } else { like };
                let n = all.len();
                bad(
                    c,
                    format!(
                        "this system has no font `{f}` (it has {n}, such as: {}); `text_type` without `name` lists them",
                        some.join(", ")
                    ),
                )
            })?;
        }
    }
    for (key, slot) in [("size", &mut t.size), ("width_factor", &mut t.width_factor), ("border_offset", &mut t.border_offset)] {
        if let Some(x) = num(c, p, key)? {
            *slot = x;
        }
    }
    for (key, slot) in [("bold", &mut t.bold), ("italic", &mut t.italic), ("underline", &mut t.underline), ("border", &mut t.border)] {
        if !absent(p.get(key)) {
            *slot = flag(c, p, key)?;
        }
    }
    if let Some(v) = p.get("color").filter(|v| !v.is_null()) {
        t.color = colour(v).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
    }
    if let Some(v) = p.get("border_pen").filter(|v| !v.is_null()) {
        t.border_pen = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`border_pen`: {e}")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.text_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a text type `{to}`")));
            }
            m.text_types.remove(&name);
            rename_entry(m, &LibKind::TextType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.text_types.get(&name) != Some(&t) {
        m.text_types.insert(name.clone(), t.clone());
    }
    m.standard_text_type_changed(&name, Some(&t));
    let owned = m.standard_definition().text_types.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

pub(super) fn dimension_constraint(s: &mut Session, p: &Value) -> R {
    use crate::model::Lock;
    let c = "dimension_constraint";
    only(c, p, &["id", "equal", "locked"])?;
    let before = Arc::clone(&s.model);
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let Some(Element::Dimension(d)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    let mut d = d.clone();
    if d.view.is_some_and(|v| s.model.section_geometry(v).is_some()) {
        return Err(bad(c, "section/elevation dimension constraints are not supported yet"));
    }
    let before_equal = d.equal;
    let values = s.model.dimension_values(&d);
    if !absent(p.get("equal")) {
        d.equal = flag(c, p, "equal")?;
        // As Revit's EQ shows its segments as EQ.
        d.equality = d.equal;
    }
    if let Some(v) = p.get("locked").filter(|v| !v.is_null()) {
        let list = v.as_array().ok_or_else(|| bad(c, format!("`locked` is a list of segments, not {v}")))?;
        let mut locked = Vec::new();
        for x in list {
            let i = x
                .as_u64()
                .map(|i| i as usize)
                .filter(|&i| i < values.len())
                .ok_or_else(|| bad(c, format!("dimension {id} has segments 0 to {}, not {x}", values.len().saturating_sub(1))))?;
            // A segment locked already keeps its length; a new one, the length it has now.
            let length = d.locked.iter().find(|l| l.segment == i).map_or(values.get(i).copied().unwrap_or_default(), |l| l.length);
            if !locked.iter().any(|l: &Lock| l.segment == i) {
                locked.push(Lock { segment: i, length });
            }
        }
        locked.sort_by_key(|l| l.segment);
        d.locked = locked;
    }
    let spread = d.equal && !before_equal && matches!(d.kind, DimKind::Aligned | DimKind::Linear) && !d.alignment;
    s.model_mut().elements.insert(id, Element::Dimension(d.clone()));
    if spread {
        // Its ends stay where they are and what lies between spreads evenly; a lock of another length can't hold.
        let (_, st) = s.model.stations(&d);
        let k = st.len().saturating_sub(1);
        if k >= 2 {
            let even = (st[k].0 - st[0].0) / k as f64;
            if d.locked.iter().any(|l| (l.length - even).abs() > 0.01) {
                return Err(bad(c, format!("dimension {id}'s locked segment keeps a length its equal segments can't all have")));
            }
            crate::constraints::keep_more(s, &before, &[st[0].2.id, st[k].2.id])
                .map_err(|e| bad(c, format!("dimension {id} can't be equal: {e}")))?;
            let now = current_dimension(s, c, id)?;
            let (_, after) = s.model.stations(&now);
            if before_station_moved(&after, &st, 0) || before_station_moved(&after, &st, k) {
                return Err(bad(c, format!("dimension {id}'s ends can't stay while its segments are equal")));
            }
            if s.model.dimension_values(&now).iter().any(|v| (v - even).abs() > 0.01) {
                return Err(bad(c, format!("dimension {id}'s segments can't all be {even}")));
            }
        }
    }
    Ok(json!({"id": id, "equal": d.equal, "locked": d.locked.iter().map(|l| l.segment).collect::<Vec<_>>()}))
}

pub(super) fn dimension_text(s: &mut Session, p: &Value) -> R {
    use crate::model::SegmentText;
    let c = "dimension_text";
    only(c, p, &["id", "segment", "prefix", "suffix", "above", "below", "replace"])?;
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let Some(Element::Dimension(d)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    let mut d = d.clone();
    let count = s.model.dimension_labels(&d).len();
    let given = |key: &str| string(c, p, key);
    match num(c, p, "segment")? {
        None => {
            for (key, slot) in [
                ("prefix", &mut d.prefix),
                ("suffix", &mut d.suffix),
                ("above", &mut d.above),
                ("below", &mut d.below),
                ("replace", &mut d.replace),
            ] {
                if let Some(t) = given(key)? {
                    *slot = t;
                }
            }
        }
        Some(i) if i.fract() == 0.0 && i >= 0.0 && (i as usize) < count => {
            let i = i as usize;
            let mut st = d.texts.iter().find(|t| t.segment == i).cloned().unwrap_or(SegmentText { segment: i, ..SegmentText::default() });
            for (key, slot) in [
                ("prefix", &mut st.prefix),
                ("suffix", &mut st.suffix),
                ("above", &mut st.above),
                ("below", &mut st.below),
                ("replace", &mut st.replace),
            ] {
                if let Some(t) = given(key)? {
                    *slot = t;
                }
            }
            d.texts.retain(|t| t.segment != i);
            if !st.is_empty() {
                d.texts.push(st);
                d.texts.sort_by_key(|t| t.segment);
            }
        }
        Some(i) => return Err(bad(c, format!("dimension {id} has segments 0 to {}, not {i}", count.saturating_sub(1)))),
    }
    let labels = s.model.dimension_labels(&d);
    s.model_mut().elements.insert(id, Element::Dimension(d));
    Ok(json!({"id": id, "labels": labels}))
}

pub(super) fn dimension_type(s: &mut Session, p: &Value) -> R {
    use crate::dims::DimensionType;
    let c = "dimension_type";
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"types": s.model.dimension_types, "fonts": crate::text::families()}));
    };
    let exists = s.model.dimension_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.standard_locked() && !s.model.adopt_dimension_types {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    if writes && s.model.adopt_dimension_types {
        let standard = s.model.standard_dimension_type_name();
        return Err(bad(
            c,
            format!(
                "the project adopts the dimension type of the technical standard `{}` (`{standard}`): a dimension type can't be \
                 changed while Adopt Dimensions & Annotations is on. Change the standard (`custom_standard` for one of the \
                 project's), or turn it off: `standard {{\"adopt_dimension_types\": false}}`",
                s.model.standard().short_name()
            ),
        ));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::Dimension(d) if d.type_name == name)) {
            return Err(bad(c, format!("dimension {id} is of `{name}`; give it another type first")));
        }
        if m.dimension_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no dimension type `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.dimension_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.dimension_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no dimension type `{like}` to start from")))?
        }
        (None, None) => DimensionType::default(),
    };
    // What it is, with the values given over it, read as a file reads one: a key it hasn't is an error.
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: DimensionType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `dimension_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.dimension_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a dimension type `{to}`")));
            }
            m.dimension_types.remove(&name);
            rename_entry(m, &LibKind::DimensionType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.dimension_types.get(&name) != Some(&t) {
        m.dimension_types.insert(name.clone(), t.clone());
    }
    Ok(json!({"name": name, "type": t}))
}

pub(super) fn grid_type(s: &mut Session, p: &Value) -> R {
    use crate::grids::GridType;
    let c = "grid_type";
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({
            "types": s.model.grid_types,
            "patterns": s.model.line_patterns,
            "fonts": crate::text::families(),
        }));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::Grid(g) if g.type_name == name)) {
            return Err(bad(c, format!("grid {id} is of `{name}`; give it another type first")));
        }
        if !m.grid_types.contains_key(&name) {
            return Err(bad(c, format!("there's no grid type `{name}`")));
        }
        if m.grid_types.len() <= 1 {
            return Err(bad(c, "it's the last grid type: a grid needs one; make another first"));
        }
        m.grid_types.remove(&name);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.grid_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.grid_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no grid type `{like}` to start from")))?
        }
        (None, None) => GridType::default(),
    };
    // What it is, with the values given over it, read as a file reads one: a key it hasn't is an error.
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: GridType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `grid_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.grid_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a grid type `{to}`")));
            }
            m.grid_types.remove(&name);
            rename_entry(m, &LibKind::GridType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name, &m.line_patterns).map_err(|e| bad(c, e))?;
    if m.grid_types.get(&name) != Some(&t) {
        m.grid_types.insert(name.clone(), t.clone());
    }
    Ok(json!({"name": name, "type": t}))
}

/// The annotation families a heading may name, with their types and parameters.
pub(super) fn heading_families(m: &Model) -> Value {
    json!(
        m.families
            .iter()
            .filter(|(_, f)| f.is_annotation())
            .map(|(name, f)| json!({
                "name": name,
                "types": f.types.keys().collect::<Vec<_>>(),
                "parameters": f.parameters.iter().map(|p| json!({
                    "name": p.name,
                    "text": p.kind.text(),
                    "instance": p.instance,
                })).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>()
    )
}

pub(super) fn section_type(s: &mut Session, p: &Value) -> R {
    use crate::headings::SectionType;
    let c = "section_type";
    let Some(name) = name_param(c, p, "name")? else {
        let definition = s.model.standard_definition();
        let owned: Vec<&String> = definition.section_types.keys().filter(|n| s.model.section_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": s.model.section_types, "fonts": crate::text::families(),
            "families": heading_families(&s.model), "owned": owned
        }));
    };
    let exists = s.model.section_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.adopt_dimension_types {
        let wanted = s.model.adopted_section_type_name().unwrap_or_default();
        return Err(bad(c, adopted_type_lock(&s.model, "section type", &wanted)));
    }
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| matches!(e, Element::Section(v) if v.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("section {id} is of `{name}`; give it another type first")));
        }
        if !m.section_types.contains_key(&name) {
            return Err(bad(c, format!("there's no section type `{name}`")));
        }
        if m.section_types.len() <= 1 {
            return Err(bad(c, "it's the last section type: a section needs one; make another first"));
        }
        m.section_types.remove(&name);
        m.standard_section_type_changed(&name, None);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.section_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.section_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no section type `{like}` to start from")))?
        }
        (None, None) => SectionType::default(),
    };
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: SectionType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `section_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.section_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a section type `{to}`")));
            }
            m.section_types.remove(&name);
            rename_entry(m, &LibKind::SectionType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.section_types.get(&name) != Some(&t) {
        m.section_types.insert(name.clone(), t.clone());
    }
    m.standard_section_type_changed(&name, Some(&t));
    let owned = m.standard_definition().section_types.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

pub(super) fn elevation_type(s: &mut Session, p: &Value) -> R {
    use crate::headings::ElevationType;
    let c = "elevation_type";
    let Some(name) = name_param(c, p, "name")? else {
        let definition = s.model.standard_definition();
        let owned: Vec<&String> = definition.elevation_types.keys().filter(|n| s.model.elevation_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": s.model.elevation_types, "fonts": crate::text::families(),
            "families": heading_families(&s.model), "owned": owned
        }));
    };
    let exists = s.model.elevation_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.adopt_dimension_types {
        let wanted = s.model.adopted_elevation_type_name().unwrap_or_default();
        return Err(bad(c, adopted_type_lock(&s.model, "elevation type", &wanted)));
    }
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| matches!(e, Element::Elevation(v) if v.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("elevation {id} is of `{name}`; give it another type first")));
        }
        if !m.elevation_types.contains_key(&name) {
            return Err(bad(c, format!("there's no elevation type `{name}`")));
        }
        if m.elevation_types.len() <= 1 {
            return Err(bad(c, "it's the last elevation type: an elevation needs one; make another first"));
        }
        m.elevation_types.remove(&name);
        m.standard_elevation_type_changed(&name, None);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.elevation_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.elevation_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no elevation type `{like}` to start from")))?
        }
        (None, None) => ElevationType::default(),
    };
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: ElevationType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `elevation_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.elevation_types.contains_key(&to) {
                return Err(bad(c, format!("there's already an elevation type `{to}`")));
            }
            m.elevation_types.remove(&name);
            rename_entry(m, &LibKind::ElevationType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.elevation_types.get(&name) != Some(&t) {
        m.elevation_types.insert(name.clone(), t.clone());
    }
    m.standard_elevation_type_changed(&name, Some(&t));
    let owned = m.standard_definition().elevation_types.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

pub(super) fn spot(s: &mut Session, p: &Value) -> R {
    let c = "spot";
    let m = &s.model;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, m, p, false)?;
    let host = match (id_opt(c, p, "host")?, m.plan_level(view)) {
        (Some(h), _) => Some(h),
        (None, Some(level)) => Some(m.guid(m.spot_host(level, at).ok_or_else(|| {
            let place = format!("[{}, {}] on {}", at.0, at.1, level_name(m, level));
            bad(c, format!("nothing to read at {place}; place it on a floor, a roof, a stair, a wall or a column"))
        })?)),
        (None, None) => None,
    };
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.spot_elevation_types.contains_key(&t) => Some(t),
        Some(t) => {
            return Err(bad(c, format!("there's no spot elevation type `{t}`; `spot_elevation_type` lists them")));
        }
        None if m.adopt_dimension_types => m.adopted_spot_type_name(),
        None => None,
    };
    let sp = Spot { host, origin: origin_param(c, p)?, type_name, ceiling: ceiling_param(c, m, p, view)?, ..Spot::new(m.guid(view), at) };
    let elevation = m.spot_reads(&sp).map(hundredth);
    let text = m.elevation_text(&sp);
    let heading_text = m.spot_heading_text(&sp);
    let type_name = sp.type_name.clone().or_else(|| crate::elevation_types::default_spot_type(&m.spot_elevation_types).cloned());
    let host = host.and_then(|h| m.elements.id(h));
    let id = s.model_mut().insert(Element::Spot(sp));
    Ok(json!({"id": id, "elevation": elevation, "text": text, "heading_text": heading_text, "type": type_name, "host": host}))
}

/// Where point `at`, at height `z`, stands in the active location's shared coordinates, as `shared_east`, `shared_north` and
/// `shared_elevation`.
pub(super) fn shared_at(m: &Model, extra: &mut Map<String, Value>, at: P2, z: f64) {
    let q = m.frames().to_shared([at.0, at.1, z]);
    for (k, v) in ["shared_east", "shared_north", "shared_elevation"].into_iter().zip(q) {
        extra.insert(k.into(), json!(hundredth(v)));
    }
}

/// Whether a drawing whose file says it is drawn at `scale` mm to its unit, its middle at `middle` in that unit, looks like map
/// coordinates in a unit its file gets wrong: its file says inches or feet, and its middle is more than 50 000 units off its
/// origin (a civil drawing in metres whose header was left at AutoCAD's imperial default). Some(true) for inches, which
/// map coordinates never are; Some(false) for feet, which US State Plane coordinates are.
pub(super) fn looks_like_map(scale: Option<f64>, middle: P2) -> Option<bool> {
    let far = middle.0.abs().max(middle.1.abs()) > 50_000.0;
    match scale {
        Some(k) if far && (k - 25.4).abs() < 1e-6 => Some(true),
        Some(k) if far && (k - 304.8).abs() < 0.01 => Some(false),
        _ => None,
    }
}

/// The scale an import whose units are auto reads a drawing at, and a note when it isn't its file's: a file that says inches
/// for map coordinates (`looks_like_map`) is read in the unit of the active site's map system, else in metres; one that says
/// feet, in the map system's unit when that is metric. Else its file's.
pub(super) fn auto_scale(m: &Model, scale: Option<f64>, unit: &str, middle: P2) -> (f64, Option<String>) {
    let file = scale.unwrap_or(1.0);
    let unit = spelled(unit);
    let info = m.site().map();
    let (k, why) = match (looks_like_map(scale, middle), &info) {
        // Inches, or feet where the map system is metric: the map system's unit.
        (Some(inches), Some(i)) if inches || i.mm() >= 1000.0 => {
            (i.mm(), format!("{}s, the unit of the project's map system ({})", i.unit, i.name))
        }
        (Some(true), _) => (1000.0, "metres, as map coordinates are".to_string()),
        _ => return (file, None),
    };
    if (k - file).abs() < 1e-9 {
        return (file, None);
    }
    let note = format!(
        "its file says its units are {unit}, but its coordinates are map coordinates: read in {why}; give `units` to read it otherwise"
    );
    (k, Some(note))
}

/// A unit's short name (`in`, `ft`) as a sentence says it.
pub(super) fn spelled(unit: &str) -> &str {
    match unit {
        "in" => "inches",
        "ft" => "feet",
        "mm" => "millimetres",
        "cm" => "centimetres",
        "m" => "metres",
        u => u,
    }
}

/// Why something far off can't come in where its coordinates put it, and what to do.
pub(super) fn far_message(here: [f64; 3]) -> String {
    format!(
        "where its coordinates put it, by the active location, is {:.0}, {:.0} mm from the internal origin, past the {MAX_COORD} mm \
         a model reaches: set the location (`location`, `specify_coordinates`) or give `acquire: true`, which sets it from the \
         file so it lands at the origin",
        here[0], here[1]
    )
}

/// What `origin` names: the Project Base Point unless it says the Survey Point.
pub(super) fn origin_param(c: &str, p: &Value) -> Result<crate::coordinates::Origin, String> {
    use crate::coordinates::Origin;
    let key = if p.get("elevation_base").is_some() { "elevation_base" } else { "origin" };
    match string(c, p, key)? {
        None => Ok(Origin::Base),
        Some(t) => Origin::parse(&t).ok_or_else(|| bad(c, format!("`{key}` is {}, not `{t}`", Origin::NAMES))),
    }
}

/// A spot coordinate: in a plan, the north and east of a point, and its elevation, as its type says.
pub(super) fn spot_coordinate(s: &mut Session, p: &Value) -> R {
    let c = "spot_coordinate";
    only(c, p, &["at", "view", "ceiling", "origin", "type", "host", "end", "leader", "shoulder"])?;
    let m = &s.model;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, m, p, false)?;
    let Some(level) = m.plan_level(view) else {
        return Err(bad(c, "a spot coordinate reads north and east: place it in a plan"));
    };
    // Without `origin`, the shared coordinates: what a spot coordinate is for once the project stands somewhere.
    let origin = if absent(p.get("origin")) { crate::coordinates::Origin::Survey } else { origin_param(c, p)? };
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.spot_coordinate_types.contains_key(&t) => t,
        Some(t) => return Err(bad(c, format!("there's no spot coordinate type `{t}`; `spot_coordinate_type` lists them"))),
        None => crate::spots::default_type(&m.spot_coordinate_types, origin)
            .cloned()
            .ok_or_else(|| bad(c, "the project has no spot coordinate type; make one with `spot_coordinate_type`"))?,
    };
    // What it stands on, for its elevation: the element given, else what is at its point, else nothing (the level's).
    let host = match id_opt(c, p, "host")? {
        Some(h) => Some(m.guid(h)),
        None => m.spot_host(level, at).map(|h| m.guid(h)),
    };
    let sp = Spot {
        host,
        coordinate: true,
        type_name: Some(type_name.clone()),
        leader: flag_or(c, p, "leader", true)?,
        shoulder: flag_or(c, p, "shoulder", true)?,
        end: point_opt(c, p, "end")?,
        ceiling: ceiling_param(c, m, p, view)?,
        ..Spot::new(m.guid(view), at)
    };
    let read = m.spot_coordinate(&sp);
    let text = m.spot_coordinate_text(&sp);
    let host = host.and_then(|h| m.elements.id(h));
    let id = s.model_mut().insert(Element::Spot(sp));
    Ok(json!({"id": id, "type": type_name, "east": read.map(|(e, _)| hundredth(e)), "north": read.map(|(_, n)| hundredth(n)),
        "text": text, "host": host}))
}

pub(super) fn north_arrow(s: &mut Session, p: &Value) -> R {
    let c = "north_arrow";
    only(c, p, &["at", "view"])?;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, &s.model, p, false)?;
    let arrow = crate::model::NorthArrow { view: s.model.guid(view), at };
    let id = s.model_mut().insert(Element::NorthArrow(arrow));
    Ok(json!({"id": id}))
}

pub(super) fn spot_coordinate_type(s: &mut Session, p: &Value) -> R {
    use crate::spots::SpotCoordinateType;
    let c = "spot_coordinate_type";
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"types": s.model.spot_coordinate_types, "fonts": crate::text::families()}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| matches!(e, Element::Spot(sp) if sp.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("spot coordinate {id} is of `{name}`; give it another type first")));
        }
        if m.spot_coordinate_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no spot coordinate type `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.spot_coordinate_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => m
            .spot_coordinate_types
            .get(&like)
            .cloned()
            .ok_or_else(|| bad(c, format!("there's no spot coordinate type `{like}` to start from")))?,
        (None, None) => SpotCoordinateType::default(),
    };
    // What it is, with the values given over it, read as a file reads one: a key it hasn't is an error.
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "leader_color" | "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                "origin" if value.is_string() => {
                    let t = value.as_str().unwrap_or_default();
                    let origin = crate::coordinates::Origin::parse(t)
                        .ok_or_else(|| bad(c, format!("`origin` is {}, not `{t}`", crate::coordinates::Origin::NAMES)))?;
                    o.insert(key.clone(), json!(origin));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: SpotCoordinateType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `spot_coordinate_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.spot_coordinate_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a spot coordinate type `{to}`")));
            }
            m.spot_coordinate_types.remove(&name);
            rename_entry(m, &LibKind::SpotCoordinateType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.spot_coordinate_types.get(&name) != Some(&t) {
        m.spot_coordinate_types.insert(name.clone(), t.clone());
    }
    Ok(json!({"name": name, "type": t}))
}

pub(super) fn spot_elevation_type(s: &mut Session, p: &Value) -> R {
    use crate::elevation_types::SpotElevationType;
    let c = "spot_elevation_type";
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        let definition = m.standard_definition();
        let owned: Vec<&String> = definition.spot_elevations.keys().filter(|n| m.spot_elevation_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": m.spot_elevation_types, "fonts": crate::text::families(),
            "families": heading_families(m), "owned": owned
        }));
    };
    let exists = s.model.spot_elevation_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.adopt_dimension_types {
        let wanted = s.model.adopted_spot_type_name().unwrap_or_default();
        return Err(bad(c, adopted_type_lock(&s.model, "spot elevation type", &wanted)));
    }
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) = m
            .elements
            .iter()
            .find(|(_, e)| matches!(e, Element::Spot(sp) if !sp.coordinate && sp.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("spot elevation {id} is of `{name}`; give it another type first")));
        }
        if m.spot_elevation_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no spot elevation type `{name}`")));
        }
        m.standard_spot_type_changed(&name, None);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.spot_elevation_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => m
            .spot_elevation_types
            .get(&like)
            .cloned()
            .ok_or_else(|| bad(c, format!("there's no spot elevation type `{like}` to start from")))?,
        (None, None) => SpotElevationType::default(),
    };
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: SpotElevationType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `spot_elevation_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.spot_elevation_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a spot elevation type `{to}`")));
            }
            m.spot_elevation_types.remove(&name);
            rename_entry(m, &LibKind::SpotElevationType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.spot_elevation_types.get(&name) != Some(&t) {
        m.spot_elevation_types.insert(name.clone(), t.clone());
    }
    m.standard_spot_type_changed(&name, Some(&t));
    let owned = m.standard_definition().spot_elevations.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

pub(super) fn level_type(s: &mut Session, p: &Value) -> R {
    use crate::elevation_types::LevelType;
    let c = "level_type";
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        let definition = m.standard_definition();
        let owned: Vec<&String> = definition.level_heads.keys().filter(|n| m.level_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": m.level_types, "fonts": crate::text::families(),
            "families": heading_families(m), "owned": owned
        }));
    };
    let exists = s.model.level_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.adopt_dimension_types {
        let wanted = s.model.adopted_level_type_name().unwrap_or_default();
        return Err(bad(c, adopted_type_lock(&s.model, "level type", &wanted)));
    }
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| matches!(e, Element::Level(l) if l.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("level {id} is of `{name}`; give it another type first")));
        }
        if m.level_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no level type `{name}`")));
        }
        m.standard_level_type_changed(&name, None);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.level_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.level_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no level type `{like}` to start from")))?
        }
        (None, None) => LevelType::default(),
    };
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: LevelType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `level_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.level_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a level type `{to}`")));
            }
            m.level_types.remove(&name);
            rename_entry(m, &LibKind::LevelType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.level_types.get(&name) != Some(&t) {
        m.level_types.insert(name.clone(), t.clone());
    }
    m.standard_level_type_changed(&name, Some(&t));
    let owned = m.standard_definition().level_heads.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

/// A spot slope: in a plan, how steeply the top of the floor or roof at `at` (or `host`) falls there, and which way.
pub(super) fn spot_slope(s: &mut Session, p: &Value) -> R {
    let c = "spot_slope";
    let m = &s.model;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, m, p, false)?;
    let level = m.plan_level(view).ok_or_else(|| bad(c, "a spot slope reads a floor's or a roof's top: place it in a plan"))?;
    let tops = |id: &Id| matches!(m.elements.get(*id), Some(Element::Floor(_) | Element::Roof(_)));
    let host = match id_opt(c, p, "host")? {
        Some(h) => m.elements.id(h),
        None => m.spot_host(level, at),
    };
    let host = host.filter(tops).ok_or_else(|| {
        let place = format!("[{}, {}] on {}", at.0, at.1, level_name(m, level));
        bad(c, format!("no slope to read at {place}; place it on a floor or a roof"))
    })?;
    let sp = Spot { host: Some(m.guid(host)), slope: true, ceiling: ceiling_param(c, m, p, view)?, ..Spot::new(m.guid(view), at) };
    let read = m.spot_slope(&sp);
    let id = s.model_mut().insert(Element::Spot(sp));
    Ok(
        json!({"id": id, "host": host, "slope": read.map(|(f, _)| hundredth(f)), "toward": read.and_then(|(_, d)| d).map(|d| [hundredth(d.0), hundredth(d.1)])}),
    )
}

/// The top of something standing on `level`: up to the next level, or `height` mm tall, or up to
/// `top_level`; and that height.
pub(super) fn top_param(c: &str, m: &Model, p: &Value, level: impl Key) -> Result<(Option<Guid>, f64), String> {
    let height = num(c, p, "height")?;
    let top_level = match p.get("top_level") {
        v if absent(v) => height.is_none().then(|| m.level_above(level)).flatten(),
        _ => Some(level_param(c, m, p, "top_level")?),
    };
    Ok((top_level, height.unwrap_or(DEFAULT_HEIGHT)))
}

/// Degrees to a billionth, so a quarter turn reads 90.
pub(crate) fn degrees(a: f64) -> f64 {
    (a * 1e9).round() / 1e9
}

pub(super) fn column(s: &mut Session, p: &Value) -> R {
    let e = stood_of(&s.model, p, "column")?;
    Ok(json!({"id": s.model_mut().insert(e)}))
}

pub(super) fn structural_column(s: &mut Session, p: &Value) -> R {
    from_catalogue(s, p, "structuralcolumn");
    let e = stood_of(&s.model, p, "structuralcolumn")?;
    Ok(json!({"id": s.model_mut().insert(e)}))
}

pub(super) fn footing(s: &mut Session, p: &Value) -> R {
    let e = stood_of(&s.model, p, "footing")?;
    Ok(json!({"id": s.model_mut().insert(e)}))
}

/// The column, structural column or footing (`category`) that `p` asks for, as its command makes it, not yet in the model:
/// a tool previews what a click would make.
pub fn stood_of(m: &Model, p: &Value, category: &str) -> Result<Element, String> {
    let c = command_of(category);
    let at = point_req(c, p, "at")?;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, category)?;
    let angle = num(c, p, "angle")?.unwrap_or(0.0);
    // An isolated footing is a column laid flat: as thick as `thickness`, its top `offset` over the level.
    if category == "footing" {
        let thickness = num(c, p, "thickness")?.unwrap_or(400.0);
        if thickness <= 0.0 {
            return Err(bad(c, format!("`thickness` must be above zero, got {thickness}")));
        }
        let top = num(c, p, "offset")?.unwrap_or(0.0);
        let col = Column {
            imported: None,
            params: Default::default(),
            type_name,
            level,
            at,
            angle,
            top_level: None,
            height: thickness,
            base_offset: top - thickness,
            top_offset: 0.0,
            attach_top: None,
            attach_base: None,
            room_bounding: true,
        };
        return Ok(Element::Footing(col));
    }
    let (top_level, height) = top_param(c, m, p, level)?;
    let col = Column {
        imported: None,
        room_bounding: true,
        params: Default::default(),
        type_name,
        level,
        at,
        angle,
        top_level,
        height,
        base_offset: num(c, p, "base_offset")?.unwrap_or(0.0),
        top_offset: num(c, p, "top_offset")?.unwrap_or(0.0),
        attach_top: id_opt(c, p, "attach_top")?,
        attach_base: id_opt(c, p, "attach_base")?,
    };
    Ok(if category == "column" { Element::Column(col) } else { Element::StructuralColumn(col) })
}

pub(super) fn beam(s: &mut Session, p: &Value) -> R {
    chain(s, p, "beam")
}

/// A vector's length, and the same vector as a unit one; none for a zero vector.
pub(crate) fn unit3(v: [f64; 3]) -> Option<([f64; 3], f64)> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len > 1e-9).then(|| ([v[0] / len, v[1] / len, v[2] / len], len))
}

pub(super) fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(super) fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A framing member's width and depth axes, where a spec gives none: its depth up (or, for a vertical member, along y) and its
/// width square to both.
pub(super) fn framing_axes(axis: [f64; 3]) -> Result<([f64; 3], [f64; 3]), String> {
    let Some((a, _)) = unit3(axis) else { return Err("its start and end are in one place".into()) };
    let up = [0.0, 0.0, 1.0];
    let d = if dot3(a, up).abs() > 1.0 - 1e-6 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let depth = {
        let v = [d[0] - a[0] * dot3(a, d), d[1] - a[1] * dot3(a, d), d[2] - a[2] * dot3(a, d)];
        unit3(v).map(|(u, _)| u).ok_or("its axis has no depth direction")?
    };
    let width = cross3(depth, a);
    let (width, _) = unit3(width).ok_or("its axis has no width direction")?;
    Ok((width, depth))
}

/// `key` as three lengths in mm.
pub(super) fn vec3(c: &str, p: &Value, key: &str) -> Result<[f64; 3], String> {
    let v = p.get(key).ok_or_else(|| bad(c, format!("`{key}` is required")))?;
    let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| bad(c, format!("`{key}` is [x, y, z] in mm, got {v}")))?;
    let mut out = [0.0; 3];
    for (i, x) in a.iter().enumerate() {
        out[i] = x
            .as_f64()
            .filter(|x| x.is_finite() && x.abs() <= MAX_COORD)
            .ok_or_else(|| bad(c, format!("`{key}` is [x, y, z] in mm, got {v}")))?;
    }
    Ok(out)
}

/// `key` as three lengths in mm, if given.
pub(super) fn vec3_opt(c: &str, p: &Value, key: &str) -> Result<Option<[f64; 3]>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        _ => vec3(c, p, key).map(Some),
    }
}

/// `key` as two points in plan, if given; `null` says none.
pub(super) fn path_param(c: &str, p: &Value, key: &str) -> Result<Option<[P2; 2]>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::Array(a)) if a.len() == 2 => match (point(&a[0]), point(&a[1])) {
            (Some(x), Some(y)) => Ok(Some([x, y])),
            _ => Err(bad(c, format!("`{key}` is [[x, y], [x, y]] in mm"))),
        },
        Some(v) => Err(bad(c, format!("`{key}` is [[x, y], [x, y]] in mm, got {v}"))),
        None => Ok(None),
    }
}

/// The framing system `key` names, by id, GUID or name, if given.
pub(super) fn framing_system_of(c: &str, m: &Model, p: &Value, key: &str) -> Result<Option<Id>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::String(n)) if Guid::parse(n).is_none() => m
            .elements
            .iter()
            .find(|(_, e)| matches!(e, Element::FramingSystem(s) if s.name == *n))
            .map(|(id, _)| *id)
            .map(Some)
            .ok_or_else(|| bad(c, format!("there's no framing system named `{n}`"))),
        Some(v) => element_id(c, m, v).map(Some),
        None => Ok(None),
    }
}

/// A framing system's members, in id order, as the system's `members` says.
pub(super) fn framing_system_members(m: &Model, system: Guid) -> Vec<Id> {
    m.elements
        .iter()
        .filter_map(|(id, e)| match e {
            Element::FramingMember(mb) if mb.system == Some(system) => Some(*id),
            _ => None,
        })
        .collect()
}

/// A framing member's spec, read as `framing_members` gives it.
pub(super) fn framing_member_spec(c: &str, spec: &Value, host: Option<Guid>, system: Option<Guid>) -> Result<FramingMember, String> {
    let key = spec
        .get("key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|k| !k.is_empty() && k.chars().count() <= 128)
        .ok_or_else(|| bad(c, "each member needs a `key` of 1 to 128 characters"))?
        .to_string();
    let role = spec.get("role").and_then(Value::as_str).and_then(crate::framing::Role::parse).ok_or_else(|| {
        let roles: Vec<&str> = crate::framing::Role::ALL.iter().map(|r| r.name()).collect();
        bad(c, format!("`{key}`: `role` is one of {}", roles.join(", ")))
    })?;
    let start = vec3(c, spec, "start").map_err(|e| format!("{key}: {e}"))?;
    let end = vec3(c, spec, "end").map_err(|e| format!("{key}: {e}"))?;
    let Some((axis, _length)) = unit3([end[0] - start[0], end[1] - start[1], end[2] - start[2]]) else {
        return Err(bad(c, format!("`{key}`: its start and end are in one place")));
    };
    let width = spec
        .get("width")
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite() && *x > 0.0)
        .ok_or_else(|| bad(c, format!("`{key}`: `width` is a length above zero, in mm")))?;
    let depth = spec
        .get("depth")
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite() && *x > 0.0)
        .ok_or_else(|| bad(c, format!("`{key}`: `depth` is a length above zero, in mm")))?;
    let plies = match spec.get("plies") {
        v if absent(v) => 1,
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (1..=8).contains(n))
            .ok_or_else(|| bad(c, format!("`{key}`: `plies` is a whole number from 1 to 8, got {v}")))?,
        None => 1,
    };
    let plies_axis = match spec.get("plies_axis") {
        v if absent(v) => PliesAxis::Width,
        Some(Value::String(s)) if s.eq_ignore_ascii_case("width") => PliesAxis::Width,
        Some(Value::String(s)) if s.eq_ignore_ascii_case("depth") => PliesAxis::Depth,
        Some(v) => return Err(bad(c, format!("`{key}`: `plies_axis` is `width` or `depth`, got {v}"))),
        None => PliesAxis::Width,
    };
    let (default_width, default_depth) = framing_axes(axis).map_err(|e| bad(c, format!("`{key}`: {e}")))?;
    let normalize = |what: &str, v: [f64; 3]| -> Result<[f64; 3], String> {
        unit3(v).map(|(u, _)| u).ok_or_else(|| bad(c, format!("`{key}`: `{what}` is a direction, not a zero vector")))
    };
    let width_axis = match vec3_opt(c, spec, "width_axis").map_err(|e| format!("{key}: {e}"))? {
        Some(v) => normalize("width_axis", v)?,
        None => default_width,
    };
    let depth_axis = match vec3_opt(c, spec, "depth_axis").map_err(|e| format!("{key}: {e}"))? {
        Some(v) => normalize("depth_axis", v)?,
        None => default_depth,
    };
    let material = spec.get("material").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let density = match spec.get("density") {
        v if absent(v) => None,
        Some(v) => Some(
            v.as_f64()
                .filter(|x| x.is_finite() && *x >= 0.0)
                .ok_or_else(|| bad(c, format!("`{key}`: `density` is kg/m³ at or above zero, got {v}")))?,
        ),
        None => None,
    };
    let params = match spec.get("params") {
        v if absent(v) => BTreeMap::new(),
        Some(Value::Object(o)) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(v) => return Err(bad(c, format!("`{key}`: `params` is an object of parameter values, got {v}"))),
        None => BTreeMap::new(),
    };
    if width_axis.iter().chain(depth_axis.iter()).any(|x| !x.is_finite())
        || (dot3(width_axis, depth_axis).abs() > 1e-6)
        || dot3(width_axis, axis).abs() > 1e-6
        || dot3(depth_axis, axis).abs() > 1e-6
    {
        return Err(bad(c, format!("`{key}`: `width_axis` and `depth_axis` must be square to its axis and to each other")));
    }
    Ok(FramingMember {
        key,
        role,
        host,
        system,
        start,
        end,
        width,
        depth,
        plies,
        plies_axis,
        width_axis,
        depth_axis,
        material,
        density,
        params,
    })
}

pub(super) fn framing_system(s: &mut Session, p: &Value) -> R {
    let c = "framing_system";
    let generate = flag(c, p, "generate")?;
    let m = &s.model;
    let given_name = string(c, p, "name")?;
    let id = match framing_system_of(c, m, p, "id")? {
        Some(id) => Some(id),
        None => given_name
            .as_deref()
            .and_then(|n| m.elements.iter().find(|(_, e)| matches!(e, Element::FramingSystem(s) if s.name == n)).map(|(id, _)| *id)),
    };
    let (id, mut sys) = match id {
        Some(id) => match m.elements.get(id) {
            Some(Element::FramingSystem(sys)) => (Some(id), sys.clone()),
            Some(other) => return Err(bad(c, format!("{id} is a {}, not a framing system", other.category()))),
            None => return Err(bad(c, format!("no element {id}"))),
        },
        None => (
            None,
            FramingSystem {
                name: String::new(),
                type_name: String::new(),
                host: None,
                path: None,
                at: None,
                envelope: None,
                outline: None,
                holes: Vec::new(),
                kind: SystemKind::Manual,
                rule: FramingRule::default(),
                members: Vec::new(),
            },
        ),
    };
    if let Some(type_name) = string(c, p, "type")? {
        let Some(t) = m.types.framing_system.get(&type_name) else {
            let there: Vec<&str> = m.types.framing_system.keys().map(String::as_str).collect();
            return Err(bad(c, format!("there's no Framing System type `{type_name}` (there are: {})", there.join(", "))));
        };
        if t.framing_type.as_deref().unwrap_or("").trim().is_empty() {
            return Err(bad(c, format!("the Framing System type `{type_name}` has no Framing Rule; edit it and choose one first")));
        }
        sys.type_name = type_name;
        // Its kind is the instance's own: a type carries no settings beside its Framing Rule.
        sys.rule = t.rule(m);
    }
    if let Some(name) = given_name {
        if name.chars().count() > MAX_TEXT {
            return Err(bad(c, format!("`name` is longer than {MAX_TEXT} characters")));
        }
        sys.name = name;
    } else if id.is_none() {
        // A system with no name still needs one to be found by.
        sys.name = "Framing System".to_string();
    }
    if let Some(kind) = string(c, p, "kind")? {
        sys.kind = SystemKind::parse(&kind).ok_or_else(|| {
            let names: Vec<&str> = SystemKind::ALL.iter().map(|k| k.name()).collect();
            bad(c, format!("`kind` is one of {}, got `{kind}`", names.join(", ")))
        })?;
    } else if id.is_none() {
        return Err(bad(c, "`kind` is required when a system is made: wall, joists, rafters or manual"));
    }
    if let Some(v) = p.get("host") {
        if v.is_null() {
            sys.host = None;
        } else {
            sys.host = Some(m.guid(element_id(c, m, v)?));
        }
    }
    if let Some(v) = p.get("path") {
        sys.path = if v.is_null() { None } else { path_param(c, p, "path")? };
    }
    if p.get("at").is_some() {
        sys.at = point_opt(c, p, "at")?.map(|q| [q.0, q.1]);
    }
    if let Some(v) = p.get("envelope").filter(|v| !v.is_null()) {
        sys.envelope = Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`envelope`: {e}")))?);
    }
    if p.get("outline").is_some() {
        sys.outline = match p.get("outline") {
            Some(Value::Null) => None,
            Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`outline`: {e}")))?),
            None => None,
        };
        if sys.outline.is_none() && p.get("holes").is_none() {
            sys.holes.clear();
        }
    }
    if p.get("holes").is_some() {
        sys.holes = rings(c, p, "holes")?.unwrap_or_default();
    }
    if sys.host.is_some() && sys.path.is_some() {
        return Err(bad(c, "`host` and `path` are never both given"));
    }
    if let Some(v) = p.get("rule").filter(|v| !v.is_null()) {
        sys.rule = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`rule`: {e}")))?;
    }
    // Listed members are joined to it; those not listed are let go, as the recomputed list below says.
    let listed: Option<Vec<Id>> = match p.get("members").filter(|v| !v.is_null()) {
        None => None,
        Some(Value::Array(a)) if a.len() <= 5000 => Some(a.iter().map(|v| element_id(c, m, v)).collect::<Result<Vec<_>, _>>()?),
        Some(Value::Array(_)) => return Err(bad(c, "`members` lists more than 5000 members")),
        Some(v) => return Err(bad(c, format!("`members` is a list of members, not {v}"))),
    };
    if let Some(ids) = &listed {
        let mut seen = BTreeSet::new();
        for id in ids {
            if !seen.insert(*id) {
                return Err(bad(c, format!("`members` names {id} twice")));
            }
            if !matches!(m.elements.get(*id), Some(Element::FramingMember(_))) {
                return Err(bad(c, format!("{id} is not a framing member")));
            }
        }
    }
    let m = s.model_mut();
    let id = match id {
        Some(id) => {
            m.elements.insert(id, Element::FramingSystem(sys.clone()));
            id
        }
        None => m.insert(Element::FramingSystem(sys.clone())),
    };
    let system_guid = m.guid(id);
    if let Some(ids) = listed {
        for member in m
            .elements
            .iter()
            .filter_map(|(mid, e)| match e {
                Element::FramingMember(mb) if mb.system == Some(system_guid) && !ids.contains(mid) => Some(*mid),
                _ => None,
            })
            .collect::<Vec<_>>()
        {
            if let Some(Element::FramingMember(mb)) = m.elements.get_mut(member) {
                mb.system = None;
            }
        }
        for member in ids {
            let member_guid = m.guid(member);
            let old = match m.elements.get(member) {
                Some(Element::FramingMember(mb)) => mb.system,
                _ => None,
            };
            // Leaving another system's list, if it was in one.
            if let Some(old) = old.filter(|old| *old != system_guid)
                && let Some(old_id) = m.elements.id(old)
                && let Some(Element::FramingSystem(os)) = m.elements.get_mut(old_id)
            {
                os.members.retain(|g| *g != member_guid);
            }
            if let Some(Element::FramingMember(mb)) = m.elements.get_mut(member) {
                mb.system = Some(system_guid);
                if mb.host.is_none() {
                    mb.host = sys.host;
                }
            }
        }
    }
    let members = framing_system_members(m, system_guid);
    let guids: Vec<Guid> = members.iter().map(|id| m.guid(*id)).collect();
    if let Some(Element::FramingSystem(written)) = m.elements.get_mut(id) {
        written.members = guids;
    }
    // Its rule and contour made into real members: the ones it had that the rule no longer makes go. A contour change made
    // by its grips or its sketch moves them too, without a `generate`: they follow the outline that was just drawn.
    let contour = p.get("envelope").is_some_and(|v| !v.is_null()) || p.get("outline").is_some() || p.get("holes").is_some();
    let generated = regenerate_auto(s, id, generate || contour);
    let m = &s.model;
    let sys = match m.elements.get(id) {
        Some(Element::FramingSystem(sys)) => sys,
        _ => return Err(bad(c, "the framing system went missing")),
    };
    let mut out = json!({
        "id": id, "guid": m.guid(id), "name": sys.name, "type": sys.type_name, "kind": sys.kind.name(), "host": sys.host,
        "path": sys.path, "at": sys.at, "envelope": sys.envelope, "outline": sys.outline, "holes": sys.holes, "rule": sys.rule, "members": sys.members
    });
    if let Some(generated) = generated {
        out["generated"] = generated;
    }
    Ok(out)
}

/// A system's own (`auto/…`) members remade from its current contour and rule: `Some` with what was made, kept and removed,
/// or `None` when it has none and none were forced. Members placed by hand (`manual/…`) are never touched.
pub(super) fn regenerate_auto(s: &mut Session, system: Id, force: bool) -> Option<Value> {
    let guid = s.model.guid(system);
    let has_auto = s
        .model
        .elements
        .iter()
        .any(|(_, e)| matches!(e, Element::FramingMember(mb) if mb.system == Some(guid) && mb.key.starts_with("auto/")));
    if !force && !has_auto {
        return None;
    }
    let (specs, warnings) = match s.model.elements.get(system) {
        Some(Element::FramingSystem(sys)) => auto_members(&s.model, sys, guid),
        _ => (Vec::new(), vec!["the framing system went missing".to_string()]),
    };
    let (created, updated, removed) = apply_auto_members(s.model_mut(), system, specs);
    Some(json!({"created": created, "updated": updated, "removed": removed, "warnings": warnings}))
}

/// The members a system's kind, contour and rule lay, and what couldn't be laid: its host's computed framing where it has one
/// (a wall's studs and plates, a floor's joists, a roof's rafters), else a grid across its contour.
pub(super) fn auto_members(m: &Model, sys: &FramingSystem, system: Guid) -> (Vec<FramingMember>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut out = Vec::new();
    let role = match sys.kind {
        SystemKind::Wall => crate::framing::Role::Stud,
        SystemKind::Rafters => crate::framing::Role::Rafter,
        SystemKind::Joists | SystemKind::Manual => crate::framing::Role::Joist,
    };
    // A host that is framed already has exact members: its own framing type knows the openings, plates and headers.
    if sys.kind != SystemKind::Manual
        && let Some(host) = sys.host.and_then(|g| m.elements.id(g))
    {
        match crate::framing::of(m, host) {
            Ok(Some(f)) => {
                for mb in &f.members {
                    if let Some(spec) = auto_from_member(m, sys, &f, mb, system) {
                        out.push(spec);
                    }
                }
                if out.is_empty() {
                    warnings.push("its host is framed but laid no members".to_string());
                }
                return (out, warnings);
            }
            // Its host isn't framed: the grid below lays it from the system's own contour and rule.
            Ok(None) => {}
            Err(e) => warnings.push(e),
        }
    }
    let Some((poly, holes)) = auto_contour(m, sys) else {
        warnings.push("it has no contour: drag its grips, edit its boundary, or give it a host".to_string());
        return (out, warnings);
    };
    if poly.len() < 3 {
        warnings.push("its contour has fewer than three points".to_string());
        return (out, warnings);
    }
    let (width, depth, plies, plies_axis, material, density, spacing) = auto_section(m, sys, role);
    if !(spacing.is_finite() && spacing > 0.0) {
        warnings.push("its spacing is not a length above zero".to_string());
        return (out, warnings);
    }
    let z_top = auto_z_top(sys, depth);
    let along_x = sys.rule.direction.as_deref() != Some("y");
    let (lo, hi) = poly.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
        let v = if along_x { p.1 } else { p.0 };
        (lo.min(v), hi.max(v))
    });
    if !(lo.is_finite() && hi.is_finite()) {
        warnings.push("its contour has no finite extent".to_string());
        return (out, warnings);
    }
    // At least the first and last members, wherever the contour is and however its spacing falls: they sit half a member
    // inside its edges, and the grid between them is every `spacing`. A contour narrower than one member gets one in its middle.
    let inset = (width / 2.0).min((hi - lo) / 2.0);
    // The rule's Offset sets the first and last members back from the contour's edges, over the half a section they keep.
    let set_back = sys.rule.offset.unwrap_or(0.0).max(0.0);
    let middle = (lo + hi) / 2.0;
    let (first_station, last_station) = ((lo + inset + set_back).min(middle), (hi - inset - set_back).max(middle));
    let mut stations = vec![first_station];
    if last_station - first_station > 0.01 {
        let between = ((last_station - first_station) / spacing).floor().max(0.0) as usize;
        for k in 1..=between {
            let station = first_station + k as f64 * spacing;
            if station < last_station - 0.01 {
                stations.push(station);
            }
        }
        stations.push(last_station);
    }
    stations.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut count = 0usize;
    for station in stations {
        for (seg, (a, b)) in auto_spans(&poly, &holes, along_x, station).into_iter().enumerate() {
            if b - a < 1.0 {
                continue;
            }
            let key = format!("auto/{}/{station:.1}/{seg}", if along_x { "x" } else { "y" });
            let (start, end) = if along_x {
                ([a, station, z_top - depth / 2.0], [b, station, z_top - depth / 2.0])
            } else {
                ([station, a, z_top - depth / 2.0], [station, b, z_top - depth / 2.0])
            };
            let Some((width_axis, depth_axis)) = framing_axes([end[0] - start[0], end[1] - start[1], end[2] - start[2]]).ok() else {
                continue;
            };
            out.push(FramingMember {
                key,
                role,
                host: sys.host,
                system: Some(system),
                start,
                end,
                width,
                depth,
                plies,
                plies_axis,
                width_axis,
                depth_axis,
                material: material.clone(),
                density,
                params: BTreeMap::new(),
            });
            count += 1;
            if count >= 5000 {
                warnings.push("its contour needs more than 5000 members: use a wider spacing".to_string());
                return (out, warnings);
            }
        }
    }
    if out.is_empty() {
        warnings.push("its contour left no room for a member".to_string());
    }
    (out, warnings)
}

/// A computed framing member as a `FramingMember`, in its host's or its slope's frame.
pub(super) fn auto_from_member(
    m: &Model,
    sys: &FramingSystem,
    f: &crate::framing::Framing,
    mb: &crate::framing::Member,
    system: Guid,
) -> Option<FramingMember> {
    use crate::framing::Grain;
    let [origin, x] = f.frame_of(mb);
    let perp = x.perp();
    let at = |s: f64, a: f64| origin + x * s + perp * a;
    let (start, end) = match mb.grain {
        Grain::Up => {
            let p = at((mb.s[0] + mb.s[1]) / 2.0, (mb.across[0] + mb.across[1]) / 2.0);
            ([p.0, p.1, mb.bottom[0]], [p.0, p.1, mb.top[0]])
        }
        Grain::Along => {
            let a = (mb.across[0] + mb.across[1]) / 2.0;
            let (p, q) = (at(mb.s[0], a), at(mb.s[1], a));
            ([p.0, p.1, (mb.bottom[0] + mb.top[0]) / 2.0], [q.0, q.1, (mb.bottom[1] + mb.top[1]) / 2.0])
        }
        Grain::Across => {
            let s = (mb.s[0] + mb.s[1]) / 2.0;
            let (p, q) = (at(s, mb.across[0]), at(s, mb.across[1]));
            let z = (mb.bottom[0] + mb.top[0]) / 2.0;
            ([p.0, p.1, z], [q.0, q.1, z])
        }
    };
    let (width_axis, depth_axis) = framing_axes([end[0] - start[0], end[1] - start[1], end[2] - start[2]]).ok()?;
    let (mut width, mut depth, mut plies, mut plies_axis) = (mb.section[0], mb.section[1], mb.plies, PliesAxis::Width);
    let mut material = f.material.clone();
    let mut density = None;
    if let Some(section) = f_section(m, sys, mb.role) {
        width = section.width;
        depth = section.depth;
        plies = section.plies;
        plies_axis = section.plies_axis;
        if !section.material.is_empty() {
            material = section.material.clone();
        }
        density = section.density;
    }
    if let Some(w) = sys.rule.thickness {
        width = w;
    }
    if let Some(d) = sys.rule.depth {
        depth = d;
    }
    if let Some(m) = &sys.rule.material
        && !m.is_empty()
    {
        material = m.clone();
    }
    if let Some(d) = sys.rule.density {
        density = Some(d);
    }
    Some(FramingMember {
        key: format!("auto/{}", mb.key),
        role: mb.role,
        host: sys.host,
        system: Some(system),
        start,
        end,
        width,
        depth,
        plies,
        plies_axis,
        width_axis,
        depth_axis,
        material,
        density,
        params: BTreeMap::new(),
    })
}

/// A Framing System type's section for `role`, if the system names one.
pub(super) fn f_section<'a>(m: &'a Model, sys: &FramingSystem, role: crate::framing::Role) -> Option<&'a MemberSection> {
    m.types.framing.get(sys.rule.framing_type.as_deref()?)?.sections.get(role.name())
}

/// A system's contour in plan: its `outline`, else its `envelope`, else its host's outline, with the holes no member is laid in.
pub(super) fn auto_contour(m: &Model, sys: &FramingSystem) -> Option<(Vec<P2>, Vec<Vec<P2>>)> {
    // The box its grips gave it wins, as it does in a plan; Edit Boundary clears it, leaving `outline`.
    if let Some([lo, hi]) = sys.envelope {
        return Some((vec![P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])], Vec::new()));
    }
    if let Some(outline) = &sys.outline
        && outline.len() >= 3
    {
        return Some((outline.clone(), sys.holes.clone()));
    }
    let host = sys.host.and_then(|g| m.elements.id(g))?;
    match m.elements.get(host) {
        Some(Element::Wall(_)) => Some((walls::outline_in(m, host, None), Vec::new())),
        Some(Element::Floor(f)) => Some((f.boundary.clone(), f.openings.clone())),
        Some(Element::Roof(r)) => Some((m.roof_outline(r), r.courtyards.iter().chain(&r.openings).cloned().collect())),
        Some(Element::Ceiling(c)) => Some((c.boundary.clone(), c.openings.clone())),
        _ => None,
    }
}

/// The width, depth, plies, the way they lie, material, density and spacing a system's rule and type give its members.
pub(super) fn auto_section(
    m: &Model,
    sys: &FramingSystem,
    role: crate::framing::Role,
) -> (f64, f64, u32, PliesAxis, String, Option<f64>, f64) {
    // The Framing Rule is the source of the sizes; a rule's own fields only fill in where a system names no rule.
    let ft = sys.rule.framing_type.as_deref().and_then(|n| m.types.framing.get(n));
    let mut width = ft.map(|t| t.thickness).or(sys.rule.thickness);
    let mut depth = sys.rule.depth;
    let mut plies = 1;
    let mut plies_axis = PliesAxis::Width;
    let mut material = ft.and_then(|t| t.material.clone()).or_else(|| sys.rule.material.clone()).unwrap_or_default();
    let mut density = sys.rule.density;
    if let Some(section) = ft.and_then(|t| t.sections.get(role.name())) {
        width = Some(section.width);
        depth = Some(section.depth);
        plies = section.plies;
        plies_axis = section.plies_axis;
        if material.is_empty() {
            material = section.material.clone();
        }
        if density.is_none() {
            density = section.density;
        }
    }
    if let Some(ft) = ft {
        if width.is_none() {
            width = Some(ft.thickness);
        }
        if material.is_empty() {
            material = ft.material.clone().unwrap_or_default();
        }
    }
    let spacing = ft.map(|t| t.spacing).or(sys.rule.spacing).unwrap_or(406.4);
    (width.unwrap_or(38.0), depth.unwrap_or(89.0), plies, plies_axis, material, density, spacing)
}

/// The top of a system's plane: its `envelope`'s top, else its members sit on the level (bottom at 0).
pub(super) fn auto_z_top(sys: &FramingSystem, depth: f64) -> f64 {
    match sys.envelope {
        Some([_, hi]) if hi[2] > 0.0 => hi[2],
        _ => depth,
    }
}

/// The stretches of `poly` a line crosses, less those inside any of `holes`: `(from, to)` in the line's own coordinate,
/// paired across the polygon so a concave contour leaves its gaps, and split where a hole cuts them.
pub(super) fn auto_spans(poly: &[P2], holes: &[Vec<P2>], along_x: bool, c: f64) -> Vec<(f64, f64)> {
    let coord = |p: &P2| if along_x { p.1 } else { p.0 };
    let run = |p: &P2| if along_x { p.0 } else { p.1 };
    let crossings = |ring: &[P2]| {
        let mut hits: Vec<f64> = Vec::new();
        for i in 0..ring.len() {
            let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
            let (a, b) = (coord(&p), coord(&q));
            if (a <= c) == (b <= c) || (a - b).abs() < 1e-9 {
                continue;
            }
            let t = (c - a) / (b - a);
            hits.push(run(&p) + t * (run(&q) - run(&p)));
        }
        hits.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        hits.iter().step_by(2).zip(hits.iter().skip(1).step_by(2)).map(|(&a, &b)| (a, b)).filter(|(a, b)| b > a).collect::<Vec<_>>()
    };
    let mut spans = crossings(poly);
    for hole in holes {
        for (a, b) in crossings(hole) {
            spans = spans
                .into_iter()
                .flat_map(|(s, e)| {
                    if b <= s || a >= e {
                        vec![(s, e)]
                    } else {
                        let mut left = Vec::with_capacity(2);
                        if s < a {
                            left.push((s, a.min(e)));
                        }
                        if b < e {
                            left.push((b.max(s), e));
                        }
                        left
                    }
                })
                .filter(|(s, e)| e - s > 1e-9)
                .collect();
        }
    }
    spans
}

/// Makes `specs` the system's auto members: those by key updated, new ones made, its old auto members the specs no longer
/// name removed. Manual members are left alone.
pub(super) fn apply_auto_members(m: &mut Model, system: Id, specs: Vec<FramingMember>) -> (usize, usize, usize) {
    let guid = m.guid(system);
    let mut existing: BTreeMap<String, Id> = BTreeMap::new();
    for (id, e) in m.elements.iter() {
        if let Element::FramingMember(mb) = e
            && mb.system == Some(guid)
            && mb.key.starts_with("auto/")
        {
            existing.insert(mb.key.clone(), *id);
        }
    }
    let keys: BTreeSet<String> = specs.iter().map(|s| s.key.clone()).collect();
    let (mut created, mut updated) = (0usize, 0usize);
    for spec in specs {
        match existing.get(&spec.key).copied() {
            Some(id) => {
                m.elements.insert(id, Element::FramingMember(spec));
                updated += 1;
            }
            None => {
                m.insert(Element::FramingMember(spec));
                created += 1;
            }
        }
    }
    let mut removed = 0usize;
    for (key, id) in existing {
        if !keys.contains(&key) {
            let guid = m.guid(id);
            m.pinned.remove(&guid);
            m.elements.remove(id);
            removed += 1;
        }
    }
    let members = framing_system_members(m, guid);
    let guids: Vec<Guid> = members.iter().map(|id| m.guid(*id)).collect();
    if let Some(Element::FramingSystem(written)) = m.elements.get_mut(system) {
        written.members = guids;
    }
    (created, updated, removed)
}

pub(super) fn framing_members(s: &mut Session, p: &Value) -> R {
    let c = "framing_members";
    let m = &s.model;
    let system = framing_system_of(c, m, p, "system")?;
    let system_guid = match system {
        Some(id) => match m.elements.get(id) {
            Some(Element::FramingSystem(s)) => Some((m.guid(id), s.host)),
            _ => None,
        },
        None => None,
    };
    if system.is_some() && system_guid.is_none() {
        return Err(bad(c, "`system` must name a framing system"));
    }
    let host = match p.get("host").filter(|v| !v.is_null()) {
        Some(v) => Some(m.guid(element_id(c, m, v)?)),
        None => system_guid.and_then(|(_, h)| h),
    };
    let host = host.and_then(|g| m.elements.id(g));
    if let Some(h) = host
        && !matches!(m.elements.get(h), Some(Element::Wall(_) | Element::Floor(_) | Element::Roof(_)))
    {
        return Err(bad(c, format!("`host` must be a wall, a floor or a roof, and {h} is not")));
    }
    let prune = flag(c, p, "prune")?;
    if prune && system.is_none() {
        return Err(bad(c, "`prune` needs a `system`: a package of manual members is never removed"));
    }
    let specs = p.get("members").and_then(Value::as_array).ok_or_else(|| bad(c, "`members` is required: a list of member specs"))?;
    if specs.len() > 5000 {
        return Err(bad(c, format!("`members` lists {} members; up to 5000 in one call", specs.len())));
    }
    // The members in its scope: its system's, or the manual group of its host.
    let mut existing: BTreeMap<String, Id> = BTreeMap::new();
    for (id, e) in m.elements.iter() {
        if let Element::FramingMember(mb) = e {
            let inside = match system {
                Some(sys) => mb.system == Some(m.guid(sys)),
                None => mb.system.is_none() && mb.host == host.map(|h| m.guid(h)),
            };
            if inside && existing.insert(mb.key.clone(), *id).is_some() {
                return Err(bad(c, format!("two of its members have the key `{}`; rename one with `modify`", mb.key)));
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut made = Vec::new();
    for spec in specs {
        let mut member = framing_member_spec(c, spec, host.map(|h| m.guid(h)), system.map(|sys| m.guid(sys)))?;
        if !seen.insert(member.key.clone()) {
            return Err(bad(c, format!("`{}` is in the list twice", member.key)));
        }
        // A field its spec leaves out keeps what the member had, so an update of its geometry alone loses neither its plies,
        // its material, its density, its parameters nor the way its plies lie.
        if let Some(Element::FramingMember(old)) = existing.get(&member.key).and_then(|id| m.elements.get(*id)) {
            let absent = |key: &str| spec.get(key).is_none_or(Value::is_null);
            if absent("plies") {
                member.plies = old.plies;
            }
            if absent("plies_axis") {
                member.plies_axis = old.plies_axis;
            }
            if absent("material") {
                member.material = old.material.clone();
            }
            if absent("density") {
                member.density = old.density;
            }
            if absent("params") {
                member.params = old.params.clone();
            }
        }
        made.push(member);
    }
    let removed_keys: Vec<String> = if prune { existing.keys().filter(|k| !seen.contains(*k)).cloned().collect() } else { Vec::new() };
    // What is pinned is refused before anything changes.
    for key in &removed_keys {
        if let Some(id) = existing.get(key)
            && m.pinned.contains(&m.guid(*id))
        {
            return Err(bad(c, format!("the member `{key}` is pinned; unpin it before pruning it")));
        }
    }
    let m = s.model_mut();
    let (mut created, mut updated) = (0usize, 0usize);
    let mut result = Vec::new();
    for member in made {
        let id = match existing.get(&member.key).copied() {
            Some(id) => {
                m.elements.insert(id, Element::FramingMember(member.clone()));
                updated += 1;
                id
            }
            None => {
                created += 1;
                m.insert(Element::FramingMember(member.clone()))
            }
        };
        result.push(json!({"key": member.key, "id": id, "guid": m.guid(id)}));
    }
    let mut removed = 0usize;
    for key in removed_keys {
        if let Some(id) = existing.get(&key) {
            let guid = m.guid(*id);
            m.pinned.remove(&guid);
            m.elements.remove(id);
            removed += 1;
        }
    }
    if let Some(sys) = system {
        let members = framing_system_members(m, m.guid(sys));
        let guids: Vec<Guid> = members.iter().map(|id| m.guid(*id)).collect();
        if let Some(Element::FramingSystem(written)) = m.elements.get_mut(sys) {
            written.members = guids;
        }
    }
    Ok(json!({
        "system": system, "created": created, "updated": updated, "removed": removed, "members": result
    }))
}
