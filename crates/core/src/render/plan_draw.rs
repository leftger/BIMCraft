#[allow(unused_imports)]
use super::*;

pub(super) fn drawn_near(p: P2, (at, width, height): ((f32, f32), u32, u32), rgba: &[u8], tol: f32) -> f64 {
    let (x, y) = (p.0 - f64::from(at.0), p.1 - f64::from(at.1));
    let r = f64::from(tol).ceil() + 1.0;
    let span = |v: f64, n: u32| ((v - r).floor().max(0.0) as u32, (v + r).ceil().clamp(0.0, f64::from(n)) as u32);
    let ((x0, x1), (y0, y1)) = (span(x, width), span(y, height));
    let mut best = f64::INFINITY;
    for py in y0..y1 {
        for px in x0..x1 {
            let alpha = (py as usize * width as usize + px as usize) * 4 + 3;
            if rgba.get(alpha).is_none_or(|a| *a == 0) {
                continue;
            }
            let (dx, dy) = ((x - f64::from(px) - 0.5).abs() - 0.5, (y - f64::from(py) - 0.5).abs() - 0.5);
            if dx <= 0.0 && dy <= 0.0 {
                return -1.0;
            }
            best = best.min(dx.max(0.0).hypot(dy.max(0.0)));
        }
    }
    best
}

/// The outlines of the walls and columns a plan cutting at height `z` cuts, but for those `look` hides.
pub(super) fn cut_outlines(
    m: &Model,
    elements: &[(Id, &Element)],
    z: f64,
    look: &Look,
    index: Option<&walls::Index>,
) -> Vec<(Id, Vec<P2>)> {
    use rayon::prelude::*;
    // Each joined on its own, on every core, in the order of the elements: a tower's storey joins thousands of walls.
    elements
        .par_iter()
        .filter(|(id, _)| look.shows(*id))
        .flat_map_iter(|&(id, e)| match e {
            // A curtain wall is drawn part by part: nothing fills it as a whole.
            Element::Wall(w) if crate::curtain::pattern(m, w).is_some() => Vec::new(),
            // Its outline at the cut plane: its ends as what it joins there has them, a slanted one where it has leant to, an
            // edited profile's only where that reaches the plane.
            Element::Wall(w) if m.spans(w, z) => walls::plan_cut(m, id, index, z).into_iter().map(|o| (id, o)).collect(),
            _ => stands(m, id, e, index)
                .filter(|(_, bottom, top)| *bottom <= z && z < *top)
                .map(|(outline, ..)| (id, outline))
                .into_iter()
                .collect(),
        })
        .collect()
}

/// Where a framing system starts: the corner its grips gave it, else its outline's first point, else its plan point. Drawn as
/// the small faint cross that marks its own origin, as the project's origins are marked.
pub(super) fn system_origin(sys: &crate::model::FramingSystem) -> Option<P2> {
    sys.envelope
        .map(|[lo, _]| P2(lo[0], lo[1]))
        .or_else(|| sys.outline.as_ref().and_then(|o| o.first().copied()))
        .or_else(|| sys.at.map(|[x, y]| P2(x, y)))
}

/// A framing system's plan contour and whether it closes: its `envelope`, its `outline`, its host's outline, its path or the
/// box round its members. A system with none of these has no contour yet and is not drawn.
pub(super) fn system_outline(m: &Model, sys: &crate::model::FramingSystem, index: Option<&walls::Index>) -> (Vec<P2>, bool) {
    if let Some([lo, hi]) = sys.envelope {
        let (x0, y0) = (lo[0], lo[1]);
        let (x1, y1) = (hi[0], hi[1]);
        return (vec![P2(x0, y0), P2(x1, y0), P2(x1, y1), P2(x0, y1)], true);
    }
    if let Some(outline) = &sys.outline
        && outline.len() >= 3
    {
        return (outline.clone(), true);
    }
    if let Some(host) = sys.host.and_then(|g| m.elements.id(g)) {
        match m.elements.get(host) {
            Some(Element::Wall(_)) => return (walls::outline_in(m, host, index), true),
            Some(Element::Floor(f)) => return (f.boundary.clone(), true),
            Some(Element::Roof(r)) => return (m.roof_outline(r), true),
            Some(Element::Ceiling(c)) => return (c.boundary.clone(), true),
            _ => {}
        }
    }
    if let Some([a, b]) = sys.path {
        return (vec![a, b], false);
    }
    let mut pts = Vec::new();
    for g in &sys.members {
        if let Some(Element::FramingMember(mb)) = m.elements.get(*g) {
            pts.extend(mb.corners().iter().map(|p| P2(p[0], p[1])));
        }
    }
    if pts.len() >= 3 {
        let hull = geom::hull(pts);
        if hull.len() >= 3 {
            return (hull, true);
        }
    }
    // A system with no contour yet — none drawn, no host, no members — has no dashed box to show: its contour is still to be
    // drawn, as when it is made. Its Properties and the Project Browser still select it.
    (Vec::new(), false)
}

/// What a column (a structural one, a footing) or a run (a beam, a strip footing) `id` of `e` takes in plan, and the
/// heights it reaches: its outline, its bottom and its top. A run's outline is its joined one, through `index`, as a
/// wall's is in a plan.
pub(super) fn stands(m: &Model, id: Id, e: &Element, index: Option<&walls::Index>) -> Option<(Vec<P2>, f64, f64)> {
    if e.column().is_some() {
        let (bottom, top) = m.column_span(e);
        return Some((m.column_outline(e), bottom, top));
    }
    let g = m.run_geom(e)?;
    let (bottom, top) = g.z_span();
    Some((crate::runs::outline_in(m, id, index), bottom, top))
}

/// The walls and columns a plan sees below its cut plane, down to its view depth: their outlines,
/// and their tops; but for those `look` hides.
pub(super) fn seen_below(
    m: &Model,
    elements: &[(Id, &Element)],
    r: &PlanRange,
    look: &Look,
    index: Option<&walls::Index>,
) -> Vec<(Id, Vec<P2>, f64)> {
    use rayon::prelude::*;
    // Each joined on its own, on every core, in the order of the elements.
    elements
        .par_iter()
        .filter(|(id, _)| look.shows(*id))
        .filter_map(|&(id, e)| {
            // A footing or a run hangs under the level it is drawn on, its top flush with the view's bottom: that is seen.
            let flush = if matches!(e, Element::Footing(_) | crate::model::run_arm!(_)) { TOL } else { 0.0 };
            let (outline, top) = match e {
                Element::Wall(w) if crate::curtain::pattern(m, w).is_some() => return None,
                Element::Wall(w) => {
                    let top = m.top_z(w);
                    // Joining a wall scans its neighbours. Reject other storeys before
                    // building their outlines; a plan only needs walls in its depth range.
                    if !(r.depth < top && top <= r.cut) {
                        return None;
                    }
                    (walls::outline_in(m, id, index), top)
                }
                _ if e.run().is_some() => {
                    let top = m.run_geom(e)?.z_span().1;
                    // Joining a run scans its neighbours too: reject what the plan doesn't see first.
                    if !(r.depth - flush < top && top <= r.cut) {
                        return None;
                    }
                    let (outline, _, top) = stands(m, id, e, index)?;
                    (outline, top)
                }
                _ => {
                    let (outline, _, top) = stands(m, id, e, index)?;
                    (outline, top)
                }
            };
            (r.depth - flush < top && top <= r.cut).then_some((id, outline, top))
        })
        .collect()
}

/// What a floor plan's passes look at, in order of id: every element but those of the kinds below that can't show in it,
/// by what each pass asks of them (a superset of what the passes draw, which is all their filters need): walls, columns
/// and runs that don't reach from its view depth up to its cut plane (runs: its top), doors and windows in walls it doesn't
/// cut, components it doesn't see, rooms, room separators and bars of other levels, ceilings, and other views' annotation.
/// A ceiling plan (`up`) looks at every element.
pub(super) fn plan_elements<'a>(
    m: &'a Model,
    key: Guid,
    level: Guid,
    r: &PlanRange,
    up: bool,
    components: &mut crate::component_geometry::Components<'a>,
    near: Option<[f64; 4]>,
) -> Vec<(Id, &'a Element)> {
    if up {
        return near_only(m, m.elements.iter().map(|(id, e)| (*id, e)).collect(), near);
    }
    let found = plan_candidates(m, key, level, r, components, near);
    let candidates = near_only(m, found.iter().filter_map(|id| Some((*id, m.elements.get(*id)?))).collect(), near);
    let shown: Vec<(Id, &Element)> = plan_filter(m, key, level, r, components, candidates.into_iter());
    // Its twin, which tests hold it to: every element of the model, each asked the same.
    #[cfg(test)]
    {
        let all = near_only(m, m.elements.iter().map(|(id, e)| (*id, e)).collect(), near);
        let every = plan_filter(m, key, level, r, components, all.into_iter());
        assert!(
            every.iter().map(|(id, _)| id).eq(shown.iter().map(|(id, _)| id)),
            "a plan's elements found from the lookup aren't every element that shows in it"
        );
    }
    shown
}

/// The elements that may show in plan `key` of `level`, range `r`, by id: every one that does, and others. From the
/// lookup: the walls whose heights reach the range, the doors and windows in them, the components and runs whose own
/// heights reach it once their group's geometry is added, the annotation in the plan (and in its parent's), the level's
/// rooms, the columns whose heights reach it, and the rest of the kinds a plan finds among all of them.
pub(super) fn plan_candidates<'a>(
    m: &'a Model,
    key: Guid,
    level: Guid,
    r: &PlanRange,
    components: &mut crate::component_geometry::Components<'a>,
    near: Option<[f64; 4]>,
) -> std::collections::BTreeSet<Id> {
    let lookup = m.lookup();
    // Every height a plan asks of an element, a hair over and under.
    let lo = r.depth.min(r.cut).min(r.top) - TOL - 1.0;
    let hi = r.cut.max(r.top).max(r.depth) + 1.0;
    let mut out: std::collections::BTreeSet<Id> = lookup.other().collect();
    // Near a view, the walls of the tiles there: a wall's tiles are its location line's, which its box ([`plan_box`]) grows
    // by its thickness.
    let walls = match near {
        Some(b) => {
            let thickest = m.types.wall.values().map(|t| t.thickness.abs()).filter(|t| t.is_finite()).fold(0.0, f64::max);
            // A band either way, as `walls_between` takes.
            let band = crate::derived::BAND;
            lookup.walls_near_at(&[(b, lo - band, hi + band)], thickest + 1.0)
        }
        None => lookup.walls_between(lo, hi),
    };
    for wall in walls {
        out.insert(wall);
        let g = m.guid(wall);
        out.extend(lookup.referrers(&g).filter(|id| matches!(m.elements.get(*id), Some(Element::Door(_) | Element::Window(_)))));
    }
    for (group, one) in lookup.groups() {
        let found = match (group, m.elements.get(one)) {
            (crate::derived::Group::Component { .. }, Some(Element::Component(c))) => {
                let (under, over) = components.local_heights(c);
                if under > over {
                    // No geometry: none of them shows.
                    continue;
                }
                lookup.group_between(group, lo - over - 1.0, hi - under + 1.0)
            }
            // Those of the storey: below, with the rest of what the lookup finds.
            (crate::derived::Group::Column { .. }, _) => continue,
            (crate::derived::Group::Run { .. }, Some(e)) => match m.run_type(e) {
                Some(t) => {
                    let grow = 2.0 * t.width.abs().max(t.depth.abs()) + 1.0;
                    lookup.group_between(group, lo - grow, hi + grow)
                }
                None => lookup.group_between(group, f64::NAN, f64::NAN),
            },
            _ => lookup.group_between(group, f64::NAN, f64::NAN),
        };
        out.extend(found);
    }
    out.extend(lookup.referrers(&key));
    if let Some(Element::PlanView(crate::model::PlanView { parent: Some(p), .. })) = m.elements.get(key) {
        out.extend(lookup.referrers(p));
    }
    out.extend(lookup.referrers(&level));
    out.extend(tags_of_level(m, &lookup, level));
    out.extend(lookup.columns_between(lo, hi));
    out.extend(lookup.rare("framingsystem"));
    out
}

/// The tags that may be in plan `key` of `level` with no view of their own, by id: those of what is of the level
/// (`Model::level_of`), what points at it, the doors and windows in its walls, the railings on its stairs and ramps, and
/// the annotation in its plan views.
pub(crate) fn tags_of_level(m: &Model, lookup: &crate::derived::Lookup, level: Guid) -> std::collections::BTreeSet<Id> {
    // Kept with the model for the state of its elements: a plan asks at each draw, a snap at each move of the pointer.
    let kept = m.derived.level_tags(&m.elements, level, || find_tags_of_level(m, lookup, level));
    #[cfg(test)]
    assert_eq!(*kept, find_tags_of_level(m, lookup, level), "the kept tags of a level aren't those found again");
    (*kept).clone()
}

/// [`tags_of_level`] found.
pub(super) fn find_tags_of_level(m: &Model, lookup: &crate::derived::Lookup, level: Guid) -> std::collections::BTreeSet<Id> {
    let mut hosts: Vec<Id> = lookup.referrers(&level).collect();
    let mut more = Vec::new();
    for &id in &hosts {
        if matches!(m.elements.get(id), Some(Element::Wall(_) | Element::Stair(_) | Element::Ramp(_) | Element::PlanView(_))) {
            more.extend(lookup.referrers(&m.guid(id)));
        }
    }
    hosts.extend(more);
    hosts
        .into_iter()
        .flat_map(|h| lookup.referrers(&m.guid(h)).collect::<Vec<_>>())
        .filter(|id| matches!(m.elements.get(*id), Some(Element::Tag(t)) if t.view.is_none()))
        .collect()
}

/// Of `candidates`, those that may show in plan `key` of `level`, range `r`.
pub(super) fn plan_filter<'a>(
    m: &'a Model,
    key: Guid,
    level: Guid,
    r: &PlanRange,
    components: &mut crate::component_geometry::Components<'a>,
    candidates: impl Iterator<Item = (Id, &'a Element)>,
) -> Vec<(Id, &'a Element)> {
    // What reaches from the view depth (and a hair under it: a footing's or a run's top flush with it) to the range's top.
    let reaches = |bottom: f64, top: f64| bottom <= r.top && top > r.depth - TOL;
    candidates
        .filter(|(id, e)| match e {
            Element::Wall(w) => m.base_z(w) <= r.cut && m.top_z(w) > r.depth - TOL,
            Element::Door(o) | Element::Window(o) => m.wall(o.host).is_some_and(|w| m.spans(w, r.cut)),
            Element::Component(c) => {
                let (bottom, top) = components.heights_of(c);
                // Its plan symbols are annotation of its level, whatever height its forms reach.
                bottom < r.cut && top > r.depth
                    || over_cut(m, e, r, bottom)
                    || c.level == level && m.families.get(&c.family).is_some_and(|f| !f.symbols.is_empty())
            }
            Element::Room(x) => x.level == level,
            Element::RoomSeparator(x) => x.level == level,
            Element::PropertyLine(pl) => pl.level == level,
            Element::Rebar(_) => m.level_of(e) == Some(level),
            Element::Ceiling(_) => false,
            // A 3D view's own dimension shows in no plan.
            Element::Dimension3D(_) => false,
            Element::Text(_)
            | Element::Annotation(_)
            | Element::Table(_)
            | Element::DetailLine(_)
            | Element::FilledRegion(_)
            | Element::Dimension(_)
            | Element::Tag(_)
            | Element::Spot(_)
            | Element::NorthArrow(_)
            | Element::DetailGroup(_)
            | Element::RepeatingDetail(_) => m.annotation_in(e, key, false),
            // A model group draws nothing of its own: its members are drawn as themselves.
            Element::ModelGroup(_) => false,
            Element::FramingMember(mb) => reaches(mb.start[2].min(mb.end[2]), mb.start[2].max(mb.end[2])),
            _ if e.column().is_some() => stands(m, *id, e, None).is_none_or(|(_, bottom, top)| reaches(bottom, top)),
            _ if e.run().is_some() => m.run_geom(e).is_none_or(|g| {
                let (bottom, top) = g.z_span();
                reaches(bottom, top)
            }),
            _ => true,
        })
        .collect()
}

/// The cut outlines `look` fills in the same colour, together, so no seam shows where two fills
/// meet: each colour, and the outlines it fills.
pub(super) fn cut_unions(look: &Look, outlines: impl Iterator<Item = (Id, Vec<P2>)>) -> Vec<(Rgb, Vec<Vec<P2>>)> {
    let mut unions: Vec<(Rgb, Vec<Vec<P2>>)> = Vec::new();
    for (id, o) in outlines {
        let color = look.cut_fill(id, POCHE);
        match unions.iter_mut().find(|(c, _)| *c == color) {
            Some((_, rings)) => rings.push(o),
            None => unions.push((color, vec![o])),
        }
    }
    unions
}

/// A curtain wall a plan draws, with its layout.
pub(super) type CurtainInPlan<'a> = (Id, &'a crate::model::Wall, crate::curtain::Layout);

/// The curtain walls among `elements` (those that may show in the plan) and `shown` the view's range reaches.
pub(super) fn curtains_in_plan<'a>(
    m: &'a Model,
    elements: &[(Id, &'a Element)],
    range: &PlanRange,
    shown: impl Fn(Id) -> bool,
) -> Vec<CurtainInPlan<'a>> {
    let reached = |w: &crate::model::Wall| range.depth < m.own_top(w) && m.own_base(w) <= range.cut;
    elements
        .iter()
        .filter_map(|&(id, e)| match e {
            Element::Wall(w) if shown(id) && crate::curtain::pattern(m, w).is_some() && reached(w) => {
                Some((id, w, crate::curtain::layout(m, w)))
            }
            _ => None,
        })
        .collect()
}

/// A curtain wall in a plan, in two passes, as the rest of a plan is. With `seen`, what stands under the cut plane as seen from
/// above, each place once however many parts stand there: every wall's goes before any wall's cut, so what the plan cuts hides it,
/// whichever wall holds either (a corner mullion stands on one of its two walls, over the mitre of both). Without, the mullions the
/// cut plane passes through filled and inked, and the panels it passes through thin (at coarse detail, a line down their middle).
pub(super) fn curtain_plan(d: &mut Drawing, m: &Model, look: &Look, wall: &CurtainInPlan, range: &PlanRange, seen: bool) {
    use crate::curtain::{self, PartKind};
    let (id, l) = (wall.0, &wall.2);
    // Its parts stand on its grid's surface: a curved wall's chords, a slanted wall's slope.
    let f = &l.surface;
    // A part's corners in the model, `[along, across, up]` from its centre in its own axes.
    let corners = |p: &curtain::Part, size: [f64; 3]| -> [[f64; 3]; 8] {
        let [along, up, across] = p.centre;
        let [da, dz, dc] = size.map(|x| x / 2.0);
        let (ax, o) = (f.axes(along, p.turn), f.at(along, up, across));
        let at = |x: f64, y: f64, z: f64| std::array::from_fn(|k| o[k] + ax[0][k] * x + ax[1][k] * y + ax[2][k] * z);
        [
            at(-da, -dc, -dz),
            at(da, -dc, -dz),
            at(da, dc, -dz),
            at(-da, dc, -dz),
            at(-da, -dc, dz),
            at(da, -dc, dz),
            at(da, dc, dz),
            at(-da, dc, dz),
        ]
    };
    // How high a part reaches in the model, from its lowest corner to its highest.
    let span = |p: &curtain::Part, size: [f64; 3]| {
        corners(p, size).iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(c[2]), hi.max(c[2])))
    };
    let ring = |p: &curtain::Part, s: &curtain::Shape| -> Vec<P2> {
        if s.plan.is_some() {
            return p.corners(s).iter().map(|q| f.at(q[0], 0.0, q[1])).map(|c| P2(c[0], c[1])).collect();
        }
        if s.face.is_some() {
            // A shaped wall's cut part: where the cut plane passes through its own faces, or seen below it, its middle.
            let [along, up, across] = p.centre;
            let (ax, o) = (f.axes(along, p.turn), f.at(along, up, across));
            let world = |c: [f64; 3]| std::array::from_fn(|k| o[k] + ax[0][k] * c[0] + ax[1][k] * c[1] + ax[2][k] * c[2]);
            let tris: Vec<[[f64; 3]; 3]> = s.tris().into_iter().map(|t| t.map(world)).collect();
            let (lo, hi) = tris.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q[2]), hi.max(q[2])));
            let z = if lo <= range.cut && range.cut < hi { range.cut } else { (lo + hi) / 2.0 };
            return view3d::level_slice(&tris, z).into_iter().max_by_key(Vec::len).unwrap_or_default();
        }
        let c = corners(p, s.size);
        if f.leans() {
            // Tilted: where the cut plane passes through it, or seen below the plane, its middle.
            let (lo, hi) = span(p, s.size);
            let z = if lo <= range.cut && range.cut < hi { range.cut } else { (lo + hi) / 2.0 };
            let faces: [[usize; 4]; 6] = [[0, 1, 2, 3], [4, 7, 6, 5], [0, 4, 5, 1], [1, 5, 6, 2], [2, 6, 7, 3], [3, 7, 4, 0]];
            let tris: Vec<[[f64; 3]; 3]> = faces.iter().flat_map(|q| [[c[q[0]], c[q[1]], c[q[2]]], [c[q[0]], c[q[2]], c[q[3]]]]).collect();
            return view3d::level_slice(&tris, z).into_iter().max_by_key(Vec::len).unwrap_or_default();
        }
        c[..4].iter().map(|q| P2(q[0], q[1])).collect()
    };
    let coarse = d.detail == Detail::Coarse;
    let style = |kind: PartKind| m.object_style(crate::graphics::part_row(kind));
    // A line in the part's row's pen, colour and dash, where the view's row gives them.
    let ink = |d: &mut Drawing, pts: &[P2], kind: PartKind, cut: bool, closed: bool| {
        // A cut part the plane misses, though its box reaches it, has nothing to draw.
        if pts.len() < 2 {
            return;
        }
        let row = look.part(kind);
        let (own, pen) = if cut { (&row.cut, style(kind).cut) } else { (&row.projection, style(kind).projection) };
        let color = own.color.map_or(INK, |[r, g, b]| Rgb(r, g, b));
        d.line(pts, own.weight.unwrap_or(pen), if row.halftone { look.fade().apply(color) } else { color }, closed);
        let paper = d.paper();
        if let (Some(k), Some(Prim::Line { dash, .. })) = (own.dash, d.prims.last_mut()) {
            *dash = k.pattern(paper);
        }
    };
    d.owner = Some(id);
    if seen {
        let mut places = std::collections::HashSet::new();
        d.part(Part::Projection);
        for piece in l.pieces() {
            let Some(p) = l.parts.get(piece.first) else { continue };
            let Some(s) = l.shapes.get(p.shape as usize).filter(|s| look.shows_curtain_part(s.kind)) else { continue };
            let whole_part = curtain::Part { centre: piece.centre, ..*p };
            if span(&whole_part, piece.size).1 <= range.cut {
                // One piece, however many parts: no joint where a mullion runs on.
                let whole = curtain::Part { centre: piece.centre, ..*p };
                let r = if s.plan.is_some() { ring(p, s) } else { ring(&whole, &curtain::Shape { size: piece.size, ..s.clone() }) };
                let key = (s.kind, r.iter().map(|q| ((q.0 * 10.0) as i64, (q.1 * 10.0) as i64)).collect::<Vec<_>>());
                if places.insert(key) {
                    ink(d, &r, s.kind, false, true);
                }
            }
        }
        return;
    }
    d.part(Part::Cut);
    let crossing = |p: &curtain::Part, s: &curtain::Shape| {
        let (lo, hi) = span(p, s.size);
        lo <= range.cut && range.cut < hi
    };
    // The panels first, for the mullions to stand over where they touch.
    for p in &l.parts {
        let Some(s) =
            l.shapes.get(p.shape as usize).filter(|s| s.kind == PartKind::Panel && look.shows_curtain_part(s.kind) && crossing(p, s))
        else {
            continue;
        };
        if coarse && !f.leans() {
            // Its middle line, along it.
            let c = corners(p, [s.size[0], s.size[1], 0.0]);
            ink(d, &[P2(c[0][0], c[0][1]), P2(c[1][0], c[1][1])], PartKind::Panel, true, false);
        } else {
            ink(d, &ring(p, s), PartKind::Panel, true, true);
        }
    }
    for p in &l.parts {
        let Some(s) =
            l.shapes.get(p.shape as usize).filter(|s| s.kind == PartKind::Mullion && look.shows_curtain_part(s.kind) && crossing(p, s))
        else {
            continue;
        };
        let r = ring(p, s);
        if r.len() < 3 {
            continue;
        }
        let own = look.part(PartKind::Mullion);
        if !own.cut.no_fill.unwrap_or_else(|| look.no_fill(id, true)) {
            let filled = own.cut.fill.map_or_else(|| look.cut_fill(id, POCHE), |[r, g, b]| Rgb(r, g, b));
            d.fill(std::slice::from_ref(&r), if own.halftone { look.fade().apply(filled) } else { filled });
        }
        ink(d, &r, PartKind::Mullion, true, true);
    }
}

/// What an object style is asked by: a primitive's owner and its subcategory.
pub(super) type StyleKey = (Option<Id>, Option<&'static str>);

/// The object style of `owner`'s category; with no owner, what a project's categories start with.
pub(super) fn style_of(m: &Model, owner: Option<Id>, sub: Option<&'static str>) -> ObjectStyle {
    if let Some(sub) = sub {
        return m.object_style(sub);
    }
    owner.and_then(|id| m.elements.get(id)).map_or_else(|| m.object_style(""), |e| m.object_style_of(e))
}

/// Whether what `owner` is draws in the annotation's pens: a dimension, a tag, text, a spot elevation, a grid, a level, a
/// room's tag, the mark of a section or an elevation. The rest is the model's.
pub(super) fn annotates(m: &Model, owner: Option<Id>) -> bool {
    // An annotation family that doesn't grow with the view is drawn in the model's line weights, as its size is the
    // model's too; on a sheet every symbol is annotation, which the sheet's own draw says.
    if let Some(Element::Annotation(a)) = owner.and_then(|id| m.elements.get(id)) {
        return m.families.get(&a.family).is_none_or(|f| f.scale_with_view);
    }
    matches!(
        owner.and_then(|id| m.elements.get(id)),
        Some(
            Element::Dimension(_)
                | Element::Tag(_)
                | Element::Text(_)
                | Element::Table(_)
                | Element::Spot(_)
                | Element::NorthArrow(_)
                | Element::Grid(_)
                | Element::Level(_)
                | Element::Room(_)
                | Element::Section(_)
                | Element::Elevation(_)
        )
    )
}

/// Boxes `(lo, hi)` by cells of a grid, to find those within `past` of one another without asking each of every other.
pub(super) struct BoxGrid<'a> {
    pub(super) boxes: &'a [(P2, P2)],
    pub(super) past: f64,
    pub(super) side: f64,
    pub(super) cells: std::collections::HashMap<(i64, i64), Vec<usize>>,
    /// The boxes too big (or not finite) for cells: near anything.
    pub(super) big: Vec<usize>,
}

impl<'a> BoxGrid<'a> {
    /// The most cells one box goes in.
    const MAX_CELLS: i64 = 256;

    pub(super) fn new(boxes: &'a [(P2, P2)], past: f64) -> BoxGrid<'a> {
        // Cells about as big as a box is, by the median of their larger sides.
        let mut sides: Vec<f64> =
            boxes.iter().map(|(lo, hi)| (hi.0 - lo.0).max(hi.1 - lo.1)).filter(|s| s.is_finite() && *s >= 0.0).collect();
        sides.sort_by(f64::total_cmp);
        let side = sides.get(sides.len() / 2).copied().unwrap_or(1.0).max(1.0) + 2.0 * past;
        let mut grid = BoxGrid { boxes, past, side, cells: std::collections::HashMap::new(), big: Vec::new() };
        for (i, b) in boxes.iter().enumerate() {
            match grid.cells_of(b) {
                Some([x0, y0, x1, y1]) => {
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            grid.cells.entry((x, y)).or_default().push(i);
                        }
                    }
                }
                None => grid.big.push(i),
            }
        }
        grid
    }

    /// The cells box `b`, grown by `past`, reaches; none when it is too big for them.
    pub(super) fn cells_of(&self, (lo, hi): &(P2, P2)) -> Option<[i64; 4]> {
        let cell = |v: f64| (v / self.side).floor();
        let c = [cell(lo.0 - self.past), cell(lo.1 - self.past), cell(hi.0 + self.past), cell(hi.1 + self.past)];
        if !c.iter().all(|v| v.is_finite() && v.abs() < 1e15) {
            return None;
        }
        let [x0, y0, x1, y1] = c.map(|v| v as i64);
        ((x1 - x0 + 1).saturating_mul(y1 - y0 + 1) <= Self::MAX_CELLS).then_some([x0, y0, x1, y1])
    }

    /// The boxes but `i` within `past` of box `i`, and perhaps others near, in order: those in a cell it reaches, and the
    /// big ones (with box `i` big, every one).
    pub(super) fn near(&self, i: usize) -> Vec<usize> {
        let Some(b) = self.boxes.get(i) else { return Vec::new() };
        let mut found: Vec<usize> = match self.cells_of(b) {
            Some([x0, y0, x1, y1]) => {
                let mut v: Vec<usize> = self.big.clone();
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        v.extend(self.cells.get(&(x, y)).into_iter().flatten().copied());
                    }
                }
                v
            }
            None => (0..self.boxes.len()).collect(),
        };
        found.sort_unstable();
        found.dedup();
        let ((a, b), past) = (*b, self.past);
        found
            .into_iter()
            .filter(|&j| {
                j != i
                    && self
                        .boxes
                        .get(j)
                        .is_some_and(|(c, d)| a.0 <= d.0 + past && c.0 <= b.0 + past && a.1 <= d.1 + past && c.1 <= b.1 + past)
            })
            .collect()
    }
}

/// What of each cut outline is the edge of what the view cuts, as runs of points: its edges, but for the stretches
/// another outline lies against on their outer side, where two walls meet at a join or one runs into another; where two
/// runs meet, each carried on `reach` mm round the corner ([`turn_corners`]). Of the outlines `of` takes and those next to them:
/// a run carried on round a corner reads the runs of what meets it there, and so what lies next to that.
pub(super) fn cut_edges(outlines: &[(Id, Vec<P2>)], reach: f64, of: &dyn Fn(Id) -> bool) -> Vec<(Id, Vec<Vec<P2>>)> {
    // How far past an edge, outward, a point is looked for in another outline: mm.
    const PAST: f64 = 1.0;
    let boxes: Vec<(P2, P2)> = outlines
        .iter()
        .map(|(_, o)| {
            o.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), p| {
                (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1)))
            })
        })
        .collect();
    let near = |i: usize, j: usize| {
        let ((a, b), (c, d)) = (boxes[i], boxes[j]);
        i != j && a.0 <= d.0 + PAST && c.0 <= b.0 + PAST && a.1 <= d.1 + PAST && c.1 <= b.1 + PAST
    };
    let grid = BoxGrid::new(&boxes, PAST);
    // Those asked for, those next to them, whose runs are given too, and those next to those, whose runs' ends theirs may carry
    // on along: all, where all are asked for.
    let asked: Vec<bool> = outlines.iter().map(|(id, _)| of(*id)).collect();
    let (given, made) = if asked.iter().all(|a| *a) {
        (asked.clone(), asked)
    } else {
        let grow = |set: &[bool]| {
            let mut out = set.to_vec();
            for (i, _) in set.iter().enumerate().filter(|(_, s)| **s) {
                for j in grid.near(i).into_iter().filter(|&j| near(i, j)) {
                    out[j] = true;
                }
            }
            out
        };
        let given = grow(&asked);
        let made = grow(&given);
        (given, made)
    };
    let mut out = Vec::with_capacity(outlines.len());
    let mut kept = Vec::with_capacity(outlines.len());
    for (i, (id, o)) in outlines.iter().enumerate() {
        if !made[i] {
            continue;
        }
        kept.push(given[i]);
        let found = grid.near(i);
        // Its twin, which tests hold it to: every outline asked.
        #[cfg(test)]
        assert_eq!(found, (0..outlines.len()).filter(|&j| near(i, j)).collect::<Vec<_>>(), "the outlines near outline {i}");
        let others: Vec<&[P2]> = found.into_iter().filter(|&j| near(i, j)).map(|j| outlines[j].1.as_slice()).collect();
        if others.is_empty() {
            let mut ring = o.clone();
            ring.extend(o.first().copied());
            out.push((*id, vec![ring]));
            continue;
        }
        // Outward is to the right of a counter-clockwise ring.
        let ccw = geom::area(o) > 0.0;
        let mut runs: Vec<Vec<P2>> = Vec::new();
        for (a, b) in geom::ring_edges(o) {
            let len = a.dist(b);
            if len <= 0.0 {
                continue;
            }
            // Cut where another outline's edge crosses it, or starts or ends on it.
            let mut ts = vec![0.0, 1.0];
            for (c, e) in others.iter().flat_map(|r| geom::ring_edges(r)) {
                ts.extend(geom::crossing(a, b, c, e));
                for p in [c, e] {
                    if geom::dist_to_segment(p, a, b) < 1e-6 * len.max(1.0) {
                        ts.push(geom::param_on_segment(p, a, b));
                    }
                }
            }
            ts.sort_by(f64::total_cmp);
            ts.dedup_by(|x, y| (*x - *y) * len < 1e-6);
            let out_of = ((b - a).perp() * if ccw { -1.0 } else { 1.0 }).unit() * PAST;
            for w in ts.windows(2) {
                let (p, q) = (a + (b - a) * w[0], a + (b - a) * w[1]);
                let probe = (p + q) * 0.5 + out_of;
                if others.iter().any(|r| geom::contains(r, probe)) {
                    continue;
                }
                match runs.last_mut() {
                    Some(run) if run.last().is_some_and(|l| l.dist(p) < 1e-9) => run.push(q),
                    _ => runs.push(vec![p, q]),
                }
            }
        }
        // A run that ends where the first starts goes on round.
        if runs.len() > 1
            && let (Some(first), Some(last)) = (runs.first().and_then(|r| r.first().copied()), runs.last().and_then(|r| r.last().copied()))
            && first.dist(last) < 1e-9
        {
            let mut last = runs.pop().unwrap_or_default();
            last.extend(runs[0].iter().skip(1));
            runs[0] = last;
        }
        out.push((*id, runs));
    }
    turn_corners(&mut out, reach);
    out.into_iter().zip(kept).filter_map(|(run, kept)| kept.then_some(run)).collect()
}

/// A run of [`cut_edges`] in its category's pen: one that comes back to where it starts (an outline nothing lies against)
/// closed, so none of its corners is a line's round end.
pub(super) fn ink_cut(d: &mut Drawing, run: &[P2]) {
    match run.split_last() {
        Some((last, ring)) if ring.len() > 2 && ring[0].dist(*last) < 1e-9 => d.line(ring, BY_CATEGORY, INK, true),
        _ => d.line(run, BY_CATEGORY, INK, false),
    }
}

/// Each run that ends where another ends (two walls' outlines meeting at a corner) carried on `reach` mm (or the other's
/// first edge, if shorter) along the other: so the corner is a join inside a line, mitred square, not two ends meeting with
/// a notch between them. What's carried on draws over the other's line, in its place.
pub(super) fn turn_corners(runs: &mut [(Id, Vec<Vec<P2>>)], reach: f64) {
    // Every end: its point, and the way its run goes from it.
    let ends: Vec<(P2, P2)> = runs
        .iter()
        .flat_map(|(_, rs)| rs)
        .filter(|r| r.len() >= 2 && r.first().zip(r.last()).is_some_and(|(a, b)| a.dist(*b) > 1e-9))
        .flat_map(|r| {
            let n = r.len();
            [(r[0], r[1]), (r[n - 1], r[n - 2])]
        })
        .collect();
    // The ends by cell of a micron (a match is within a millionth of a millimetre, in its cell or the next); the ends
    // that aren't finite numbers are asked every time.
    const CELL: f64 = 1e-3;
    let key = |p: P2| ((p.0 / CELL).floor(), (p.1 / CELL).floor());
    let fits = |(x, y): (f64, f64)| x.is_finite() && y.is_finite() && x.abs() < 1e15 && y.abs() < 1e15;
    let mut cells: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    let mut loose = Vec::new();
    for (i, (p, _)) in ends.iter().enumerate() {
        match key(*p) {
            k if fits(k) => cells.entry((k.0 as i64, k.1 as i64)).or_default().push(i),
            _ => loose.push(i),
        }
    }
    let on = |at: P2, from: P2| {
        let matches = |i: &usize| ends.get(*i).is_some_and(|(p, q)| p.dist(at) < 1e-6 && q.dist(from) > 1e-9);
        // The first that matches, as a search of every end in order would find.
        let first = match key(at) {
            k if fits(k) => {
                let (x, y) = (k.0 as i64, k.1 as i64);
                let near = (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)));
                near.filter_map(|c| cells.get(&c)).flatten().chain(&loose).copied().filter(matches).min()
            }
            _ => (0..ends.len()).find(matches),
        };
        #[cfg(test)]
        assert_eq!(first, (0..ends.len()).find(|i| matches(i)), "the end a run carries on along");
        first.and_then(|i| ends.get(i)).map(|(p, q)| {
            let len = p.dist(*q);
            *p + (*q - *p) * (reach.min(len) / len)
        })
    };
    for r in runs.iter_mut().flat_map(|(_, rs)| rs.iter_mut()) {
        let n = r.len();
        if n < 2 || r[0].dist(r[n - 1]) <= 1e-9 {
            continue;
        }
        let (head, tail) = (on(r[0], r[1]), on(r[n - 1], r[n - 2]));
        if let Some(q) = tail {
            r.push(q);
        }
        if let Some(q) = head {
            r.insert(0, q);
        }
    }
}

/// How far plan `key` is turned on screen, degrees counter-clockwise: oriented to true north, the active site's rotation (the
/// angle to true north, clockwise from project north), so true north is up; else 0.
pub fn view_angle(m: &Model, key: impl Key) -> f64 {
    match crate::graphics::graphics_of(m, key) {
        Some(g) if g.orientation == crate::graphics::Orientation::TrueNorth => {
            let a = m.site().rotation;
            if a.is_finite() { a } else { 0.0 }
        }
        _ => 0.0,
    }
}

/// `p` turned `angle` degrees counter-clockwise about the origin.
pub(super) fn turn(p: P2, angle: f64) -> P2 {
    let (sin, cos) = angle.to_radians().sin_cos();
    P2(p.0 * cos - p.1 * sin, p.0 * sin + p.1 * cos)
}

/// `degrees`' sine and cosine, exact at the quarter turns: a 90° turn leaves no 6.1e-17 in a coordinate.
pub(crate) fn sin_cos_degrees(degrees: f64) -> (f32, f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let snap = |v: f64| {
        if v.abs() < 1e-12 {
            0.0
        } else if (v.abs() - 1.0).abs() < 1e-12 {
            v.signum()
        } else {
            v
        }
    };
    (snap(sin) as f32, snap(cos) as f32)
}

/// A sine/cosine pair with values within `1e-6` of `0`, `1` or `-1` snapped exactly: a quarter turn
/// must not leave `6e-8` in a coordinate.
pub(super) fn snap_sin_cos((sin, cos): (f32, f32)) -> (f32, f32) {
    let snap = |v: f32| {
        if v.abs() < 1e-6 {
            0.0
        } else if (v.abs() - 1.0).abs() < 1e-6 {
            v.signum()
        } else {
            v
        }
    };
    (snap(sin), snap(cos))
}

/// [`fit`] for a view turned `angle`: the points fitted as they lie on screen, the middle taken back to the model's.
pub(crate) fn fit_turned(pts: &[P2], width: u32, height: u32, n: f64, angle: f64) -> View {
    if angle == 0.0 {
        return fit(pts, width, height, n);
    }
    let on_screen: Vec<P2> = pts.iter().map(|p| turn(*p, angle)).collect();
    let v = fit(&on_screen, width, height, n);
    let c = turn(P2(v.cx, v.cy), -angle);
    View { cx: c.0, cy: c.1, angle, ..v }
}

/// Where [`plan`] and [`ceiling_plan`] stand the view of `level` to fit it into `width` x `height` px, without drawing it: what
/// a window asks of a plan it fits, a tower's storey being a drawing of a hundred thousand primitives.
pub fn plan_fit(m: &Model, level: impl Key, width: u32, height: u32, ceiling: bool) -> View {
    let level = m.guid(level);
    let shows = if ceiling { plan_shows(m, level) } else { plan_extent(m, level) };
    fit_turned(&shows, width, height, scale_of(m, level), view_angle(m, level))
}

/// The plan of `level` fitted into `width` x `height` px, as an image of it is made: with its name lettered at its bottom left.
pub fn plan(m: &Model, level: impl Key, width: u32, height: u32) -> Drawing {
    let level = m.guid(level);
    let view = fit_turned(&plan_extent(m, level), width, height, scale_of(m, level), view_angle(m, level));
    draw_plan(m, level, view, false, annotation(m, level, view), scale_of(m, level), true)
}

/// What a plan of `level` takes on paper: all it shows, or cropped, its crop region and the grids'
/// ends at its edges.
pub(crate) fn plan_extent(m: &Model, level: impl Key) -> Vec<P2> {
    match m.shown_crop(level) {
        None => plan_shows(m, level),
        Some([lo, hi]) => {
            let lookup = m.lookup();
            let grids = lookup.grids().filter_map(|id| match m.elements.get(id) {
                Some(Element::Grid(g)) => clip(g.start, g.end, lo, hi),
                _ => None,
            });
            [lo, hi].into_iter().chain(grids.flat_map(|(a, b)| [a, b])).collect()
        }
    }
}

/// Everything a plan of `level` shows, uncropped: its walls, floors, rooms, dimensions, tags,
/// notes and spot elevations, the grids, the marks of the sections and elevations, and its CAD imports.
pub(crate) fn plan_shows(m: &Model, plan: impl Key) -> Vec<P2> {
    let key = m.guid(plan);
    let shows = plan_shows_among(m, key, true);
    // Its twin, which tests hold it to, as [`draw_plan`]'s.
    #[cfg(test)]
    assert!(
        shows == regions::uncounted(|| plan_shows_among(m, key, false)),
        "a plan shows other things among the elements that may show in it"
    );
    shows
}

pub(super) fn plan_shows_among(m: &Model, key: Guid, among: bool) -> Vec<P2> {
    // The plan's own guid says what it is: its graphics, range and annotation; its level is what it shows of the model.
    let level = m.plan_level(key).map_or(key, |l| m.guid(l));
    let r = m.shown_range(key);
    let look = Look::of(m, key);
    let index = match m.derived.made(&m.elements) {
        Some(_) if among => None,
        _ => Some(walls::Index::new(m)),
    };
    let index = index.as_ref();
    let mut components = crate::component_geometry::Components::new(m);
    let elements: Vec<(Id, &Element)> = if among {
        plan_elements(m, key, level, &r, false, &mut components, None)
    } else {
        m.elements.iter().map(|(id, e)| (*id, e)).collect()
    };
    let mut extent: Vec<P2> = cut_outlines(m, &elements, r.cut, &look, index).into_iter().flat_map(|(_, o)| o).collect();
    extent.extend(seen_below(m, &elements, &r, &look, index).into_iter().flat_map(|(_, o, _)| o));
    // Industrial doors include equipment above and off the opening: Zoom to Fit must retain those dashed outlines too.
    for (_, e) in elements.iter().filter(|(id, _)| look.shows(*id)) {
        if let Element::Door(o) = e
            && let (Some(t), Some(w)) = (m.opening_type(e), m.wall(o.host))
            && t.operation.is_some_and(crate::model::Operation::industrial)
            && o.family.is_none()
            && m.spans(w, r.cut)
            && m.own_base(w) + o.sill <= r.cut
            && r.cut < m.own_base(w) + o.sill + t.height
        {
            extent.extend(m.opening_pieces(e).into_iter().flat_map(|p| p.outline));
        }
    }
    // A curtain wall is drawn part by part, so neither pass above has it.
    for &(id, e) in elements.iter().filter(|(id, _)| look.shows(*id)) {
        if let Element::Wall(w) = e
            && crate::curtain::pattern(m, w).is_some()
            && r.depth < m.top_z(w)
            && m.base_z(w) <= r.cut
        {
            extent.extend(walls::outline_in(m, id, index));
        }
    }
    // What it shows besides what is cut and seen: of its level, in it, or of the kinds a plan looks for among all.
    let rest: Vec<(Id, &Element)> = if among {
        let lookup = m.lookup();
        let mut ids: std::collections::BTreeSet<Id> = lookup.other().collect();
        ids.extend(lookup.referrers(&level));
        ids.extend(tags_of_level(m, &lookup, level));
        ids.extend(lookup.referrers(&key));
        if let Some(Element::PlanView(crate::model::PlanView { parent: Some(p), .. })) = m.elements.get(key) {
            ids.extend(lookup.referrers(p));
        }
        ids.into_iter().filter_map(|id| Some((id, m.elements.get(id)?))).collect()
    } else {
        m.elements.iter().map(|(id, e)| (*id, e)).collect()
    };
    for (id, e) in rest.iter().filter(|(id, _)| look.shows(*id)) {
        match e {
            Element::CadImport(ci) if ci.level == level && ci.view.is_none_or(|v| v == key) => {
                extent.extend(m.cad_box(*id).into_iter().flatten())
            }
            Element::Floor(Floor { level: l, boundary, .. })
            | Element::Ceiling(Ceiling { level: l, boundary, .. })
            | Element::Shaft(Shaft { level: l, boundary, .. })
            | Element::Toposolid(crate::model::Toposolid { level: l, boundary, .. })
                if *l == level =>
            {
                extent.extend(boundary)
            }
            Element::Room(r) if r.level == level => extent.push(r.point),
            Element::Mass(ms) if m.mass_cut_by(ms, r.cut) => extent.extend(m.mass_outline(ms, r.cut)),
            Element::Component(c) if c.level == level => {
                extent.extend(components.outlines(c));
                for mark in m.component_marks(c) {
                    match mark {
                        crate::family::Mark::Line(pts) => extent.extend(pts),
                        crate::family::Mark::Dot { centre, .. } => extent.push(centre),
                        crate::family::Mark::Label { at, .. } => extent.push(at),
                    }
                }
            }
            Element::Grid(g) => extent.extend([g.start, g.end]),
            Element::RoomSeparator(rs) if rs.level == level => extent.extend([rs.start, rs.end]),
            Element::PropertyLine(pl) if pl.level == level => extent.extend(&pl.points),
            Element::Dimension(dm) if m.annotation_in(e, key, false) => extent.push(dm.at),
            Element::Section(v) | Element::Elevation(v) => extent.extend([v.start, v.end].into_iter().chain(v.mark)),
            Element::Tag(t) if m.annotation_in(e, key, false) => extent.extend(m.anchor(t.host).map(|a| a + t.offset)),
            // A multistorey stair is on the plan of every level it passes.
            Element::Stair(st) if st.multistorey && m.storeys(st).iter().any(|s| s.0 == level) => {
                if let Some(l) = stairs::layout(m, e) {
                    extent.extend(l.runs.iter().flat_map(|r| r.ring()).chain(l.pads.into_iter().flat_map(|p| p.ring)));
                }
            }
            Element::Stair(Stair { level: l, top_level: t, .. }) | Element::Ramp(Ramp { level: l, top_level: t, .. })
                if *l == level || *t == Some(level) =>
            {
                if let Some(l) = stairs::layout(m, e) {
                    extent.extend(l.runs.iter().flat_map(|r| r.ring()).chain(l.pads.into_iter().flat_map(|p| p.ring)));
                }
            }
            Element::Railing(rl) if m.level_of(e) == Some(level) => extent.extend(stairs::railing(m, rl).into_iter().map(|(p, _)| p)),
            crate::model::run_arm!(_) if m.level_of(e) == Some(level) => extent.extend(crate::runs::outline_in(m, *id, index)),
            Element::Roof(r) if r.level == level || m.level_above(level) == Some(r.level) => extent.extend(m.roof_outline(r)),
            Element::Text(n) if m.annotation_in(e, key, false) => extent.extend([Some(n.at), n.leader].into_iter().flatten()),
            Element::Annotation(a) if m.annotation_in(e, key, false) => {
                extent.push(a.at);
                extent.extend(annotation_corners(m, a));
            }
            Element::Table(t) if m.annotation_in(e, key, false) => extent.push(t.at),
            Element::DetailLine(l) if m.annotation_in(e, key, false) => extent.extend(l.curve.points()),
            Element::FilledRegion(r) if m.annotation_in(e, key, false) => extent.extend(r.sketch.iter().flat_map(|l| l.points())),
            Element::DetailGroup(g) if m.annotation_in(e, key, false) => extent.push(g.at),
            Element::RepeatingDetail(r) if m.annotation_in(e, key, false) => extent.extend([r.start, r.end]),
            Element::Spot(sp) if m.annotation_in(e, key, false) => extent.push(sp.at),
            Element::NorthArrow(n) if m.annotation_in(e, key, false) => extent.push(n.at),
            _ => {}
        }
    }
    extent
}

/// An element that isn't in the model yet, drawn as a plan would draw it, its primitives owned
/// by `id`: what a tool previews. Annotation, doors, windows, columns, components, stairs, ramps, railings, roofs and masses only.
pub fn sketch(m: &Model, view: View, id: Id, e: &Element) -> Drawing {
    let mut d = Drawing::new(view);
    d.owner = Some(id);
    // Annotation as big as the view it will be in draws it.
    let on = m.annotation_plan(e);
    d.k = on.map_or(1.0, |v| annotation(m, v, view));
    // Its pens as the view it will be in draws them: annotation's, or the plan of its level's.
    let n = on.or_else(|| m.level_of(e)).map_or_else(|| m.units.default_scale(), |v| scale_of(m, v));
    (d.weights, d.paper) = (m.line_weights().at(n), paper_of(n, view.scale));
    match e {
        Element::Dimension(dm) => dimension(&mut d, m, dm),
        Element::Tag(t) => tag(&mut d, m, t, &crate::rooms::Rooms::new(m)),
        Element::Text(n) => note(&mut d, m, n),
        Element::Annotation(a) => annotation_symbol(&mut d, m, a, false),
        Element::Table(t) => table::draw(&mut d, m, t),
        Element::DetailLine(l) => detail_line(&mut d, m, l),
        Element::FilledRegion(r) => filled_region(&mut d, m, r),
        Element::RepeatingDetail(r) => detail_members(&mut d, m, &r.members(m)),
        Element::Spot(sp) if sp.slope => slope_mark(&mut d, sp.at, m.spot_slope(sp)),
        Element::Spot(sp) if sp.coordinate => spots::spot_coordinate(&mut d, m, sp),
        Element::Spot(sp) => spot_mark(&mut d, m, sp, view.px(sp.at), sp.at),
        Element::NorthArrow(n) => north_arrow(&mut d, m, n.at),
        Element::Section(v) => section_mark(&mut d, m, id, v, on),
        Element::Elevation(v) => elevation_mark(&mut d, m, v, on),
        Element::Column(_) | Element::StructuralColumn(_) | Element::Footing(_) => {
            for ring in std::iter::once(m.column_outline(e)).chain(m.column_holes(e)) {
                d.line(&ring, Pen::HEAVY, INK, true);
            }
        }
        crate::model::run_arm!(_) => {
            if let Some(g) = m.run_geom(e) {
                // What is already in the model joins as the plan draws it; an element a tool previews before
                // creating it has no neighbours yet and takes its plain rectangle.
                let ring = if m.elements.get(id) == Some(e) { crate::runs::outline(m, id) } else { g.footprint() };
                d.line(&ring, Pen::HEAVY, INK, true)
            }
        }
        Element::Component(c) => {
            component(&mut d, m, &m.component_pieces(c), false);
            if d.detail != Detail::Coarse {
                marks(&mut d, &m.component_marks(c));
            }
        }
        // Drawn at its sill, where the cut plane would pass through it whatever the plan's cut is.
        Element::Door(o) | Element::Window(o) => {
            if let Some(w) = m.wall(o.host) {
                opening(&mut d, m, e, o, w, m.own_base(w) + o.sill, true, &|_| false, true);
            }
        }
        Element::Stair(st) => stair(&mut d, m, st, st.level, &StairSubs::default(), false),
        Element::Ramp(r) => {
            ramp(&mut d, m, r, r.level, false);
        }
        Element::Railing(rl) => d.line(&stairs::railing(m, rl).into_iter().map(|(p, _)| p).collect::<Vec<_>>(), Pen::MEDIUM, INK, false),
        Element::RoomSeparator(rs) => d.line(&[rs.start, rs.end], Pen::PROJECTION, INK, false),
        Element::PropertyLine(pl) => {
            property_outline(&mut d, pl);
            property_label(&mut d, m, pl, &[]);
        }
        Element::Roof(r) => roof(&mut d, m, id, r, false),
        Element::Mass(ms) => d.dashed(&ms.boundary, Pen::MEDIUM, MASS, true),
        _ => {}
    }
    let annotation = on.is_some() || matches!(e, Element::Section(_) | Element::Elevation(_));
    let style = m.object_style_of(e);
    d.by_category(|_, _| style);
    d.weigh(|_| annotation);
    d
}

/// A bounded dash-dot outline.
pub(super) fn property_outline(d: &mut Drawing, pl: &crate::model::PropertyLine) {
    let px: Vec<(f32, f32)> = pl.points.iter().chain(pl.points.first()).map(|p| d.view.px(*p)).collect();
    let length: f32 = px.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
    let pattern = [(24.0_f32, true), (5.0, false), (2.0, true), (5.0, false)];
    if !length.is_finite() || length > 360_000.0 {
        d.line(&pl.points, BY_CATEGORY, INK, true);
    } else {
        let (mut part, mut left) = (0, pattern[0].0);
        for w in px.windows(2) {
            let (a, b) = (w[0], w[1]);
            let len = (b.0 - a.0).hypot(b.1 - a.1);
            if len <= 0.0 {
                continue;
            }
            let mut at = 0.0;
            while at < len {
                let next = (at + left).min(len);
                if pattern[part].1 {
                    let p = |t: f32| (a.0 + (b.0 - a.0) * t / len, a.1 + (b.1 - a.1) * t / len);
                    d.stroke(vec![p(at), p(next)], BY_CATEGORY, INK, None, false);
                }
                left -= next - at;
                at = next;
                if left <= 0.05 {
                    part = (part + 1) % pattern.len();
                    left = pattern[part].0;
                }
            }
        }
    }
}

/// Actual lettering bounds, including round stroke caps and accents.
pub(super) fn text_bounds(prims: &[Prim]) -> Option<[f32; 4]> {
    let mut bounds: Option<[f32; 4]> = None;
    for p in prims {
        if let Prim::Line { pts, width, .. } = p {
            for &(x, y) in pts {
                let r = width / 2.0;
                bounds = Some(match bounds {
                    None => [x - r, y - r, x + r, y + r],
                    Some(b) => [b[0].min(x - r), b[1].min(y - r), b[2].max(x + r), b[3].max(y + r)],
                });
            }
        }
    }
    bounds
}

/// Keep the centroid label unless it conflicts with a visible room tag. Move only the property
/// lettering above conflicting tags, with a paper-sized gap; no model or room anchor is edited.
/// Room bounds run from bottom to top, so one pass also clears rooms met on the way up.
pub(super) fn property_label(d: &mut Drawing, m: &Model, pl: &crate::model::PropertyLine, rooms: &[[f32; 4]]) {
    let from = d.prims.len();
    let (x, y) = d.view.px(geom::centroid(&pl.points));
    let height = d.px(10.0);
    d.text(&pl.name, (x, y - height), height, INK);
    let (area, unit) = m.area(geom::area(&pl.points).abs());
    d.text(&format!("{area:.2} {unit}"), (x, y + height), height, INK);
    let Some(mut b) = text_bounds(&d.prims[from..]) else { return };
    let gap = d.px(4.0).max(2.0);
    let mut dy = 0.0;
    for r in rooms {
        if b[0] < r[2] + gap && r[0] < b[2] + gap && b[1] < r[3] + gap && r[1] < b[3] + gap {
            let shift = r[1] - gap - b[3];
            b[1] += shift;
            b[3] += shift;
            dy += shift;
        }
    }
    if dy != 0.0 {
        for p in &mut d.prims[from..] {
            *p = p.clone().moved(0.0, dy);
        }
    }
}

/// A reinforcing bar seen from above: its line, with each point once after another, thin; a bar that stands, a dot as thick as it
/// is. `seen` keeps what was drawn, so what lies on it is not drawn again.
pub(super) fn bar_in_plan(d: &mut Drawing, rb: &crate::model::Rebar, dashed: bool, seen: &mut std::collections::HashSet<Vec<(i64, i64)>>) {
    let mut pts: Vec<P2> = Vec::new();
    for p in &rb.path {
        let q = P2(p[0], p[1]);
        if pts.last().is_none_or(|last| last.dist(q) > TOL) {
            pts.push(q);
        }
    }
    let px: Vec<(f32, f32)> = pts.iter().map(|p| d.view.px(*p)).collect();
    if !seen.insert(px.iter().map(|(x, y)| ((x * 10.0).round() as i64, (y * 10.0).round() as i64)).collect()) {
        return;
    }
    match pts.as_slice() {
        [] => {}
        [at] => {
            // At least a pixel across, so a thin bar seen end on is there.
            let r = (rb.diameter / 2.0).max(1.0 / d.view.scale);
            let ring: Vec<P2> = (0..12).map(|i| *at + crate::model::heading(f64::from(i) * 30.0) * r).collect();
            d.fill(&[ring], INK);
        }
        _ => {
            let dash = if dashed { d.dash(&DASHED) } else { None };
            d.stroke(px, BY_CATEGORY, INK, dash, false)
        }
    }
}

/// How far past the lowest and highest heights a section's grids run, mm.
pub(super) const GRID_PAST: f64 = 600.0;

/// From the lowest level or solid `look` shows to the highest.
/// The walls whose layers section or elevation `v` may cut between `first` and `last` along its line, by id: those near
/// the line in the lookup's tiles, by as much as a wall is thick, twice (its joins carry its layers past its ends).
pub(super) fn section_walls<'a>(
    m: &'a Model,
    lookup: &crate::derived::Lookup,
    v: &Section,
    first: f64,
    last: f64,
) -> Vec<(Id, &'a crate::model::Wall)> {
    let u = (v.end - v.start).unit();
    let (a, b) = (v.start + u * first, v.start + u * last);
    let grow = 2.0 * m.types.wall.values().map(|t| t.thickness.abs()).fold(0.0, f64::max) + 10.0;
    let near = lookup.walls_near([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)], grow);
    let walls: Vec<(Id, &crate::model::Wall)> = near.into_iter().filter_map(|id| Some((id, m.wall(id)?))).collect();
    // Its twin, which tests hold it to: no other wall's layer lines cross the line there.
    #[cfg(test)]
    for (&id, e) in &m.elements {
        if let Element::Wall(_) = e
            && !walls.iter().any(|(w, _)| *w == id)
        {
            for line in walls::layer_lines(m, id) {
                for seg in line.windows(2) {
                    let &[p, q] = seg else { continue };
                    let crosses = geom::line_intersection(v.start, v.end, p, q)
                        .filter(|x| geom::dist_to_segment(*x, p, q) < 1e-6)
                        .is_some_and(|x| (first - 1e-6..=last + 1e-6).contains(&(x - v.start).dot(u)));
                    assert!(!crosses, "wall {id}'s layers cross the section's line, and it isn't among the walls near it");
                }
            }
        }
    }
    walls
}

/// Bounds of external data used by cached level/model extents. Names and floating
/// point bits suffice: no scan points, drawing entities or old models are retained.
pub(super) struct ExtentSources {
    pub(super) clouds: Vec<(String, [[u64; 3]; 2])>,
    pub(super) cads: Vec<(String, Option<[[u64; 2]; 2]>)>,
}

impl ExtentSources {
    pub(super) fn cloud(cloud: &crate::cloud::Cloud) -> [[u64; 3]; 2] {
        let (lo, hi) = cloud.bounds();
        [lo.map(f64::to_bits), hi.map(f64::to_bits)]
    }

    pub(super) fn cad(cad: &crate::cad::Cad) -> Option<[[u64; 2]; 2]> {
        cad.bulk().map(|bounds| bounds.map(|p| [p.0.to_bits(), p.1.to_bits()]))
    }

    pub(super) fn of(m: &Model) -> Self {
        Self {
            clouds: m.clouds.iter().map(|(name, cloud)| (name.clone(), Self::cloud(cloud))).collect(),
            cads: m.cads.iter().map(|(name, cad)| (name.clone(), Self::cad(cad))).collect(),
        }
    }

    pub(super) fn is_of(&self, m: &Model) -> bool {
        self.clouds.len() == m.clouds.len()
            && self.cads.len() == m.cads.len()
            && self.clouds.iter().zip(&m.clouds).all(|((name, bounds), (current, cloud))| name == current && *bounds == Self::cloud(cloud))
            && self.cads.iter().zip(&m.cads).all(|((name, bounds), (current, cad))| name == current && *bounds == Self::cad(cad))
    }
}

/// Geometry inputs, without holding a model snapshot or old library data.
/// Weak allocation identities also detach on in-place library edits.
pub(super) struct GeometryKey {
    pub(super) elements: (u64, u64),
    pub(super) types: crate::shared::Identity<crate::model::Types>,
    pub(super) materials: crate::shared::Identity<std::collections::BTreeMap<String, crate::model::Material>>,
    pub(super) families: crate::shared::Identity<std::collections::BTreeMap<String, crate::family::Family>>,
    pub(super) language: crate::language::Language,
    pub(super) extents: ExtentSources,
}

impl GeometryKey {
    pub(super) fn of(m: &Model) -> Self {
        Self {
            elements: m.elements.state(),
            types: m.types.identity(),
            materials: m.materials.identity(),
            families: m.families.identity(),
            language: m.language,
            extents: ExtentSources::of(m),
        }
    }
    pub(super) fn is_of(&self, m: &Model) -> bool {
        self.elements == m.elements.state()
            && self.types.is_of(&m.types)
            && self.materials.is_of(&m.materials)
            && self.families.is_of(&m.families)
            && self.language == m.language
            && self.extents.is_of(m)
    }
}

/// Structural counts for opt-in component-extrema preparation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparationStats {
    pub deferred_components: usize,
    /// Round runs whose tubes are made only for a view that needs them.
    pub deferred_runs: usize,
    pub resolved_components: usize,
}

/// A snapshot's section/elevation geometry, component extrema or deferred envelopes,
/// and exact model extent. `new` prepares the full oracle; `new_deferred` can resolve
/// supported component extrema lazily when fitting or datum queries need them.
pub struct SectionWork {
    /// Elements and geometry-definition identities; stale work is rebuilt even after a library-only edit.
    pub(super) of: GeometryKey,
    pub(super) solids: view3d::PreparedSolids,
    pub(super) ranges: std::collections::HashMap<Id, std::ops::Range<usize>>,
    pub(super) placed: Vec<(Id, Vec<[f64; 3]>)>,
    /// Each element's box (as `placed` lists them, by id).
    pub(super) boxes: Vec<Option<[[f64; 3]; 2]>>,
    pub(super) extent: std::sync::OnceLock<[P2; 2]>,
    /// Beside `placed`, by place, not by id: a framing query asks of every element, and a hash each would cost more than
    /// the components' points it saves. Empty when nothing is deferred.
    pub(super) deferred: Vec<Option<std::sync::OnceLock<Vec<[f64; 3]>>>>,
    pub(super) deferred_components: usize,
    pub(super) deferred_runs: usize,
    pub(super) resolved: std::sync::atomic::AtomicUsize,
    /// Where its elements are, to find what an edit reaches: made for the first edit it is brought up to date by, and kept.
    pub(super) near: Option<section_again::Near>,
    /// Which state of the work this is: one of its own, given anew by each edit it is brought up to date by.
    pub(super) generation: u64,
    /// The last edit it was brought up to date by: from which state, and what it made again.
    pub(super) edit: Option<section_again::Edit>,
}

/// A work's next state's number ([`SectionWork::generation`]).
pub(super) fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl SectionWork {
    pub fn new(m: &Model) -> Self {
        let (solids, placed, boxes) = view3d::solids_and_extremes(m);
        let solids = view3d::PreparedSolids::Owned(solids);
        // Each element's solids lie together, in the order of the elements.
        let mut ranges: std::collections::HashMap<Id, std::ops::Range<usize>> = std::collections::HashMap::new();
        for (i, s) in solids.iter().enumerate() {
            ranges.entry(s.owner()).and_modify(|r| r.end = i + 1).or_insert(i..i + 1);
        }
        SectionWork {
            of: GeometryKey::of(m),
            solids,
            ranges,
            placed,
            boxes,
            extent: std::sync::OnceLock::new(),
            deferred: Default::default(),
            deferred_components: 0,
            deferred_runs: 0,
            resolved: Default::default(),
            near: None,
            generation: next_generation(),
            edit: None,
        }
    }

    /// Cooperative geometry preparation. No partial work is returned.
    pub fn new_cancellable(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        let (solids, placed, boxes) = view3d::solids_and_extremes_cancellable(m, cancelled)?;
        Self::assembled_cancellable(m, view3d::PreparedSolids::Owned(solids), placed, boxes, cancelled)
    }

    /// Opt-in envelope preparation. Exact extrema are resolved only when a fitting
    /// or datum query needs them; `new` remains the full-computation oracle.
    pub fn new_deferred(m: &Model) -> Self {
        Self::new_deferred_cancellable(m, &|| false).unwrap_or_else(|| Self::new(m))
    }

    /// Cooperative [`Self::new_deferred`]. The lazy queries are cancellable too
    /// ([`section_fit_cancellable`], [`SectionOverlay::new_cancellable`]): a cancelled one
    /// leaves each component's extrema whole or unresolved, and the model's extent unset.
    pub fn new_deferred_cancellable(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        let ((solids, placed, boxes), deferred) = view3d::solids_and_extremes_deferred(m, cancelled)?;
        let mut work = Self::assembled_cancellable(m, view3d::PreparedSolids::Owned(solids), placed, boxes, cancelled)?;
        for ((id, _), d) in work.placed.iter().zip(&deferred) {
            match m.elements.get(*id) {
                Some(Element::Component(_)) if *d => work.deferred_components += 1,
                _ if *d => work.deferred_runs += 1,
                _ => {}
            }
        }
        if work.deferred_components + work.deferred_runs > 0 {
            work.deferred = deferred.into_iter().map(|d| d.then(std::sync::OnceLock::new)).collect();
        }
        (!cancelled()).then_some(work)
    }

    pub fn preparation_stats(&self) -> PreparationStats {
        PreparationStats {
            deferred_components: self.deferred_components,
            deferred_runs: self.deferred_runs,
            resolved_components: self.resolved.load(std::sync::atomic::Ordering::Relaxed),
        }
    }

    pub(crate) fn from_prepared_cancellable(
        m: &Model,
        (solids, placed, boxes): view3d::PreparedMade,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Self> {
        Self::assembled_cancellable(m, view3d::PreparedSolids::Cached(solids), placed, boxes, cancelled)
    }

    pub(super) fn assembled_cancellable(
        m: &Model,
        solids: view3d::PreparedSolids,
        placed: Vec<(Id, Vec<[f64; 3]>)>,
        boxes: Vec<Option<[[f64; 3]; 2]>>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Self> {
        if cancelled() {
            return None;
        }
        let mut ranges: std::collections::HashMap<Id, std::ops::Range<usize>> = std::collections::HashMap::new();
        for (i, s) in solids.iter().enumerate() {
            if i % 256 == 0 && cancelled() {
                return None;
            }
            ranges.entry(s.owner()).and_modify(|r| r.end = i + 1).or_insert(i..i + 1);
        }
        Some(SectionWork {
            of: GeometryKey::of(m),
            solids,
            ranges,
            placed,
            boxes,
            extent: std::sync::OnceLock::new(),
            deferred: Default::default(),
            deferred_components: 0,
            deferred_runs: 0,
            resolved: Default::default(),
            near: None,
            generation: next_generation(),
            edit: None,
        })
    }

    /// The box of element `id`: `placed` lists elements as the model does, by id. None tells a caller nothing of where it is.
    pub(super) fn box_of(&self, id: Id) -> Option<&[[f64; 3]; 2]> {
        let at = self.placed.binary_search_by_key(&id, |(id, _)| *id).ok()?;
        self.boxes.get(at)?.as_ref()
    }

    /// The cell of what `placed` holds at `at`, if its points are deferred.
    pub(super) fn cell(&self, at: usize) -> Option<&std::sync::OnceLock<Vec<[f64; 3]>>> {
        self.deferred.get(at)?.as_ref()
    }

    pub(super) fn known_points<'s>(&'s self, at: usize, points: &'s Vec<[f64; 3]>) -> Option<&'s Vec<[f64; 3]>> {
        match self.cell(at) {
            Some(cell) => cell.get(),
            None => Some(points),
        }
    }

    pub(super) fn points<'s, 'm>(
        &'s self,
        m: &'m Model,
        (at, id): (usize, Id),
        points: &'s Vec<[f64; 3]>,
        components: &mut crate::component_geometry::Components<'m>,
    ) -> &'s Vec<[f64; 3]> {
        let Some(cell) = self.cell(at) else { return points };
        cell.get_or_init(|| {
            let points = m.elements.get(id).map_or_else(Vec::new, |e| view3d::lazy_points(m, id, e, components));
            self.resolved.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            points
        })
    }

    pub(super) fn deferred_heights(&self, m: &Model, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(f64, f64)> {
        let mut out = m.levels().iter().map(|(_, level)| level.elevation).fold((f64::MAX, f64::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)));
        for (i, ((id, _), bounds)) in self.placed.iter().zip(&self.boxes).enumerate() {
            if i % 256 == 0 && cancelled() {
                return None;
            }
            if self.cell(i).is_none()
                && look.shows(*id)
                && let Some([lo, hi]) = bounds
            {
                out = (out.0.min(lo[2]), out.1.max(hi[2]));
            }
        }
        let mut components = crate::component_geometry::Components::new(m);
        for (at, ((id, points), bounds)) in self.placed.iter().zip(&self.boxes).enumerate() {
            if self.cell(at).is_some() && bounds.is_none_or(|[lo, hi]| lo[2] < out.0 || hi[2] > out.1) && look.shows(*id) {
                if cancelled() {
                    return None;
                }
                for p in self.points(m, (at, *id), points, &mut components) {
                    out = (out.0.min(p[2]), out.1.max(p[2]));
                }
            }
        }
        Some(if out.0 <= out.1 { out } else { (0.0, 3000.0) })
    }

    /// Whether every geometry source still belongs to the same immutable definitions.
    pub(super) fn is_of(&self, m: &Model) -> bool {
        self.of.is_of(m)
    }

    /// The solids `look` shows, but the components'.
    #[cfg(test)]
    pub(super) fn shown<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = &'a view3d::Solid> + 'a {
        self.solids.iter().filter(|s| s.seen_in(look))
    }

    /// The lowest and highest of each element `look` shows: its box's, which are its points'.
    pub(super) fn heights<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = (f64, f64)> + 'a {
        self.placed.iter().zip(&self.boxes).filter(|((id, _), _)| look.shows(*id)).filter_map(|(_, b)| b.map(|[lo, hi]| (lo[2], hi[2])))
    }

    /// The least and the most of `along` (a measure linear in plan, as far along a line) over the points of every element
    /// `look` shows: of the elements whose boxes reach past what another surely reaches, their points. Of a box, `along` is
    /// the most at one of its corners, which no point inside it passes, its sums rounded as they are.
    pub(super) fn along_range(
        &self,
        m: &Model,
        look: &Look,
        along: impl Fn(P2) -> f64 + Sync,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<(f64, f64)> {
        use rayon::prelude::*;
        // Each element the look shows, with how far along its box reaches; on every core, the same list.
        #[allow(clippy::type_complexity)]
        let shown: Vec<(usize, Id, &Vec<[f64; 3]>, (f64, f64))> = self
            .placed
            .par_iter()
            .zip(self.boxes.par_iter())
            .enumerate()
            .with_min_len(4096)
            .filter(|(_, ((id, _), _))| look.shows(*id))
            .map(|(i, ((id, p), b))| {
                let reach = b.map_or((f64::NEG_INFINITY, f64::INFINITY), |[lo, hi]| {
                    let xs = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])].map(&along);
                    let (a, z) = xs.iter().fold((f64::MAX, f64::MIN), |(a, z), x| (a.min(*x), z.max(*x)));
                    // Not finite numbers: asked of its points.
                    if a.is_finite() && z.is_finite() { (a, z) } else { (f64::NEG_INFINITY, f64::INFINITY) }
                });
                (i, *id, p, reach)
            })
            .collect();
        if cancelled() {
            return None;
        }
        // What some point surely reaches: each element's first point.
        let first = |at, p| self.known_points(at, p).and_then(|p| p.first()).map(|q| along(P2(q[0], q[1]))).filter(|x| !x.is_nan());
        let (least, most) = shown
            .par_iter()
            .with_min_len(4096)
            .filter_map(|(at, _, p, _)| first(*at, p))
            .fold(|| (f64::MAX, f64::MIN), |(a, z), x| (a.min(x), z.max(x)))
            .reduce(|| (f64::MAX, f64::MIN), |(a, z), (b, y)| (a.min(b), z.max(y)));
        let mut out = (f64::MAX, f64::MIN);
        let mut components = crate::component_geometry::Components::new(m);
        for (at, id, p, (a, z)) in &shown {
            if *a <= least || *z >= most {
                if cancelled() {
                    return None;
                }
                for q in self.points(m, (*at, *id), p, &mut components) {
                    let x = along(P2(q[0], q[1]));
                    out = (out.0.min(x), out.1.max(x));
                }
            }
        }
        Some(out)
    }

    /// [`Model::model_extent`] of `m`, the model it was made of.
    /// Kept only when it is whole: a query cancelled part of the way sets nothing.
    pub(super) fn extent(&self, m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<[P2; 2]> {
        if let Some(extent) = self.extent.get() {
            return Some(*extent);
        }
        // Each box's lowest and highest corners in plan: the least and most of its points either way.
        let extent = if self.deferred.is_empty() {
            m.model_extent_of(self.boxes.iter().flatten().flat_map(|[lo, hi]| [P2(lo[0], lo[1]), P2(hi[0], hi[1])]))
        } else {
            let look = Look::default();
            let (x0, x1) = self.along_range(m, &look, |p| p.0, cancelled)?;
            let (y0, y1) = self.along_range(m, &look, |p| p.1, cancelled)?;
            m.model_extent_of([P2(x0, y0), P2(x1, y1)].into_iter().filter(|_| x0 <= x1 && y0 <= y1))
        };
        // Its twin, which tests hold it to: of every solid's corners.
        #[cfg(test)]
        assert_eq!(extent, m.model_extent(), "the model's extent from the components' farthest points");
        Some(*self.extent.get_or_init(|| extent))
    }
}

pub(super) fn heights(m: &Model, w: &SectionWork, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(f64, f64)> {
    let of = |solids: &mut dyn Iterator<Item = (f64, f64)>| {
        let zs = m.levels().into_iter().map(|(_, l)| l.elevation).chain(solids.flat_map(|(a, b)| [a, b]));
        let (lo, hi) = zs.fold((f64::MAX, f64::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)));
        if lo <= hi { (lo, hi) } else { (0.0, 3000.0) }
    };
    let found = if w.deferred.is_empty() { of(&mut w.heights(look)) } else { w.deferred_heights(m, look, cancelled)? };
    // Its twin, which tests hold it to: of every solid the look shows.
    #[cfg(test)]
    assert_eq!(found, of(&mut view3d::solids(m).iter().filter(|s| look.shows(s.owner())).map(|s| s.heights())), "a view's heights");
    Some(found)
}

/// The crop region of view `id` as it shows: a cropped plan's corners; a cropped section's or
/// elevation's line, along it, and its crop's heights. None for a view that isn't cropped, or
/// another element.
pub fn crop_region(m: &Model, id: impl Key) -> Option<[P2; 2]> {
    match m.elements.get(id)? {
        Element::Level(l) => l.crop,
        Element::PlanView(v) => v.crop,
        Element::Section(v) | Element::Elevation(v) => v.crop.map(|[bottom, top]| [P2(0.0, bottom), P2(v.start.dist(v.end), top)]),
        Element::DetailView(v) => Some(v.region),
        _ => None,
    }
}

/// The heights section or elevation `id` would crop to: all of the model's, as far as its grids
/// reach past them.
pub(crate) fn section_heights(m: &Model, id: impl Key) -> [f64; 2] {
    let (lo, hi) = heights(m, &SectionWork::new(m), &Look::of(m, id), &|| false).unwrap_or((0.0, 3000.0));
    [lo - GRID_PAST, hi + GRID_PAST]
}

/// How far along its line, from its start, section or elevation `v` shows: cropped, from its start
/// to its end; else as far as anything it shows reaches (what lies beyond its line, its levels and
/// its grids), and its line.
pub(super) fn span(m: &Model, w: &SectionWork, v: &Section, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(f64, f64)> {
    let len = v.start.dist(v.end);
    if v.crop.is_some() {
        return Some((0.0, len));
    }
    let u = (v.end - v.start).unit();
    let along = |q: P2| (q - v.start).dot(u);
    let (least, most) = w.along_range(m, look, along, cancelled)?;
    // Nothing shown, nothing found: no reach of its own.
    let solids = [least, most].into_iter().filter(|_| least <= most);
    // Its twin, which tests hold it to: every corner of every solid the look shows, as far along the line.
    #[cfg(test)]
    {
        let fold = |xs: &mut dyn Iterator<Item = f64>| xs.fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
        let every = view3d::solids(m);
        let all = fold(&mut every.iter().filter(|s| look.shows(s.owner())).flat_map(|s| s.corners()).map(|p| along(P2(p[0], p[1]))));
        assert_eq!((least, most), all, "how far along its line a view's solids reach");
    }
    let levels = level_spans(m, w, v, look, cancelled)?.into_iter().flat_map(|(_, a, b)| [a, b]);
    let lookup = m.lookup();
    let grids = lookup.grids().filter(|id| look.shows(*id)).filter_map(|id| match m.elements.get(id) {
        Some(Element::Grid(g)) => geom::line_intersection(v.start, v.end, g.start, g.end).map(along),
        _ => None,
    });
    Some(solids.chain(levels).chain(grids).fold((0.0, len), |(lo, hi), x| (lo.min(x), hi.max(x))))
}

/// Where level `level` ends in section or elevation `view`, along its line from its start: its near
/// end and its far one, as far as the view shows. None where it doesn't show it.
pub fn level_ends(m: &Model, level: impl Key, view: impl Key) -> Option<(f64, f64)> {
    let v = m.section_geometry(view)?;
    let look = Look::of(m, view);
    let w = SectionWork::new(m);
    let (first, last) = span(m, &w, &v, &look, &|| false)?;
    let level = m.elements.id(level)?;
    let (_, a, b) = level_spans(m, &w, &v, &look, &|| false)?.into_iter().find(|(id, ..)| *id == level)?;
    let (a, b) = (a.max(first), b.min(last));
    (a < b).then_some((a, b))
}

pub(super) fn section_level_ends(
    m: &Model,
    work: &SectionWork,
    id: Id,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<std::collections::BTreeMap<Id, (f64, f64)>> {
    let Some(v) = m.section_geometry(id) else { return Some(Default::default()) };
    let look = Look::of(m, id);
    let (first, last) = span(m, work, &v, &look, cancelled)?;
    let spans = level_spans(m, work, &v, &look, cancelled)?;
    Some(
        spans
            .into_iter()
            .filter_map(|(level, a, b)| {
                let (a, b) = (a.max(first), b.min(last));
                (a < b).then_some((level, (a, b)))
            })
            .collect(),
    )
}

/// The levels section or elevation `v` sees, each from how far along its line to how far: where
/// its extent lies, past its line (within its depth).
pub(super) fn level_spans(
    m: &Model,
    w: &SectionWork,
    v: &Section,
    look: &Look,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Vec<(Id, f64, f64)>> {
    let u = (v.end - v.start).unit();
    let past = |q: P2| (q - v.start).dot(v.looking());
    let mut spans = Vec::new();
    for (id, l) in m.levels().into_iter().filter(|(id, _)| look.shows(*id)) {
        let [lo, hi] = match l.extent {
            Some(extent) => extent,
            None => w.extent(m, cancelled)?,
        };
        let corners = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)];
        let (first_past, last_past) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), q| (a.min(past(*q)), b.max(past(*q))));
        // It shows where the level reaches into the band: past the near clip and before the far one.
        if last_past < v.near.unwrap_or(0.0) - TOL || v.depth.is_some_and(|d| first_past > d) {
            continue;
        }
        let (a, b) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), q| (a.min((*q - v.start).dot(u)), b.max((*q - v.start).dot(u))));
        spans.push((id, a, b));
    }
    Some(spans)
}

/// The heights a section or elevation shows: its crop's, else all of the model's.
pub(super) fn shown_heights(
    m: &Model,
    w: &SectionWork,
    v: &Section,
    look: &Look,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<(f64, f64)> {
    match v.crop {
        Some([bottom, top]) => Some((bottom, top)),
        None => heights(m, w, look, cancelled),
    }
}

/// The view section or elevation `id` fits into `width` x `height` px: along its line from its
/// start, and up, with room for its levels' names and its grids' bubbles, which are as big as its
/// scale makes them.
pub fn section_fit(m: &Model, id: impl Key, width: u32, height: u32) -> View {
    section_fit_with(m, &SectionWork::new(m), id, width, height)
}

/// Fit a section using work retained with the same immutable model snapshot.
pub fn section_fit_with(m: &Model, work: &SectionWork, id: impl Key, width: u32, height: u32) -> View {
    section_fit_cancellable(m, work, id, width, height, &|| false).unwrap_or_else(|| fit(&[], width, height, m.units.default_scale()))
}

/// [`section_fit_with`] on a worker: None only when cancelled, between components' extrema. What isn't a section still has
/// its empty frame.
pub fn section_fit_cancellable(
    m: &Model,
    work: &SectionWork,
    id: impl Key,
    width: u32,
    height: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<View> {
    if cancelled() {
        return None;
    }
    if !work.is_of(m) {
        let fresh = SectionWork::new_cancellable(m, cancelled)?;
        return section_fit_cancellable(m, &fresh, id, width, height, cancelled);
    }
    if m.section_geometry(id).is_none() {
        return Some(fit(&[], width, height, m.units.default_scale()));
    }
    let [lo, hi] = section_bare(m, work, id, cancelled)?;
    let (n, names) = (scale_of(m, id), level_names(m, id));
    Some(fit_by(|scale| [lo, P2(hi.0 + f64::from(annotation_of(n, scale) * names) / scale, hi.1)], width, height, n))
}

/// What section or elevation `id` shows, along its line and up, at `scale` px per mm, its annotation `k` times the size it is
/// laid out at: from its start to its end, past its lowest and highest heights, with room past the end for the widest
/// level name.
pub(crate) fn section_extent(m: &Model, w: &SectionWork, id: impl Key, scale: f64, k: f32) -> Option<[P2; 2]> {
    let [lo, hi] = section_bare(m, w, id, &|| false)?;
    Some([lo, P2(hi.0 + f64::from(k * level_names(m, id)) / scale, hi.1)])
}

/// Section or elevation `id` along its line, past its lowest and highest heights: all it shows but the names of its levels.
/// Cropped, from its start to its end; else as far as anything it shows reaches.
pub(super) fn section_bare(m: &Model, w: &SectionWork, id: impl Key, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<[P2; 2]> {
    let v = m.section_geometry(id)?;
    let look = Look::of(m, id);
    let ((lo, hi), (first, last)) = (shown_heights(m, w, &v, &look, cancelled)?, span(m, w, &v, &look, cancelled)?);
    Some([P2(first, lo - GRID_PAST), P2(last, hi + GRID_PAST)])
}

/// The room, px, the widest level name or height takes past the end of a section's line, drawn at the size it is laid out at.
pub(super) fn level_names(m: &Model, id: impl Key) -> f32 {
    let scale = scale_of(m, id);
    m.levels()
        .iter()
        .map(|(_, l)| {
            let t = m.level_type(l);
            if t.symbol == crate::elevation_types::LevelSymbol::AnnotationFamily
                && t.heading.family.is_some()
                && let Some(family) = m.heading_family(&t.heading)
                && let Ok(values) = m.heading_values(&t.heading, &level_values(m, l, scale), &m.level_heading_text(l))
                && let Ok(Some([lo, hi])) = crate::family::annotation::bounds(family, &values)
            {
                let width = (hi.0 - lo.0) as f32;
                let width = if family.scale_with_view { width } else { width / scale as f32 };
                let offset = t.heading.family.as_ref().map_or(0.0, |f| f.offset[0].abs()) as f32;
                return width * sheet::DENSITY as f32 + offset;
            }
            let tt = crate::elevation_types::ElevationLettering::lettering(&t);
            let width = |text: &str| {
                let layout = crate::text::layout(&tt, text, &crate::text::styles(&tt, text, false, &[]));
                label_width(&layout, text, sheet::DENSITY as f32)
            };
            let marker =
                if matches!(t.symbol, crate::elevation_types::LevelSymbol::None | crate::elevation_types::LevelSymbol::AnnotationFamily) {
                    0.0
                } else {
                    t.symbol_size as f32
                };
            let text = if t.heading.label.is_some() {
                width(&m.level_heading_text(l))
            } else {
                let name = if t.show_name { width(&l.name) } else { 0.0 };
                name.max(width(&m.level_elevation_text(l)))
            };
            text + marker + t.heading.text_offset[0].abs() as f32
        })
        .fold(0.0, f32::max)
        + 12.0
}

/// The camera, and what it keeps, that show what section or elevation `id` sees through `view`.
pub fn section_camera(m: &Model, id: impl Key, view: View) -> Option<(Camera, Clip)> {
    let v = m.section_geometry(id)?;
    let (u, back) = ((v.end - v.start).unit(), v.looking() * -1.0);
    let at = v.start + u * view.cx;
    let cam = Camera {
        azimuth: back.1.atan2(back.0).to_degrees(),
        elevation: 0.0,
        scale: view.scale,
        target: [at.0, at.1, view.cy],
        width: view.width,
        height: view.height,
        lens: None,
    };
    let column = |s: f64| f64::from(view.width) / 2.0 + (s - view.cx) * view.scale;
    let row = |z: f64| f64::from(view.height) / 2.0 - (z - view.cy) * view.scale;
    let rows = v.crop.map_or((f64::NEG_INFINITY, f64::INFINITY), |[bottom, top]| (row(top), row(bottom)));
    let columns = match v.crop {
        Some(_) => (column(0.0), column(v.start.dist(v.end))),
        None => (f64::NEG_INFINITY, f64::INFINITY),
    };
    // Its band starts `near` mm past its line, the way it looks, while a clip's depth is toward the camera: `far` is measured
    // from `near`, not from the line.
    let near = v.near.unwrap_or(0.0);
    let far = v.depth.map(|d| d - near);
    Some((cam, Clip { near: -near, far, x: columns, y: rows }))
}

/// What section or elevation `id` sees past its line through `view`, in hidden line: the
/// picture its cut, levels and grids ([`section`]) go over.
pub fn section_image(m: &Model, scene: &Scene, id: impl Key, view: View, tints: &[(Id, Rgb)]) -> Option<Image> {
    let (cam, clip) = section_camera(m, id, view)?;
    Some(scene.cut_in(&cam, &clip, tints, &Look::of(m, id)))
}

/// What section or elevation `id` sees past its line through `view`, in hidden line, as [`section_image`] draws it from
/// the whole scene: drawn from a scene of only what can show in it ([`Scene::section`]), the same to the pixel.
pub fn section_picture(m: &Model, id: impl Key, view: View, tints: &[(Id, Rgb)]) -> Option<Image> {
    section_picture_in(m, &SectionWork::new(m), id, view, tints)
}

/// [`section_picture`] and the drawing over it, [`section_over`], through `view`, the picture `pixels` (its view at the
/// screen's pixels): the whole model's work done once for both.
pub fn section_picture_and_over(m: &Model, id: Id, view: View, pixels: View, tints: &[(Id, Rgb)]) -> (Option<Image>, Drawing) {
    section_picture_and_over_with(m, &SectionWork::new(m), id, view, pixels, tints)
}

/// [`section_picture_and_over`] of `work`, which a front end keeps with model `m` (made again here if it is of another).
pub fn section_picture_and_over_with(
    m: &Model,
    work: &SectionWork,
    id: Id,
    view: View,
    pixels: View,
    tints: &[(Id, Rgb)],
) -> (Option<Image>, Drawing) {
    let fresh;
    let w = if work.is_of(m) {
        work
    } else {
        fresh = SectionWork::new(m);
        &fresh
    };
    let picture = section_picture_in(m, w, id, pixels, tints);
    let drawing = section_in(m, w, id, view, annotation(m, id, view), scale_of(m, id), picture.as_ref());
    (picture, drawing)
}

/// A section picture using work retained with the supplied model snapshot.
pub fn section_picture_with(m: &Model, work: &SectionWork, id: Id, view: View, tints: &[(Id, Rgb)]) -> Option<Image> {
    if work.is_of(m) { section_picture_in(m, work, id, view, tints) } else { section_picture(m, id, view, tints) }
}

/// What a section's picture was made of, kept to make the same picture again after an edit from it: the triangles of its scene,
/// and of which view, framing and state of the work.
pub struct SectionKept {
    pub(super) tris: Vec<view3d::Tri>,
    pub(super) id: Id,
    pub(super) view: View,
    pub(super) generation: u64,
    pub(super) again: bool,
}

impl SectionKept {
    /// Whether its picture was made from the one before.
    pub fn again(&self) -> bool {
        self.again
    }

    /// How many triangles it holds.
    pub fn len(&self) -> usize {
        self.tris.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }
}

/// [`section_picture_cancellable`], from `kept`, what the picture before was made of, where it is of the same view and framing
/// and `work` was brought up to date from that picture's state by one edit: of what may show where on the screen the edit is,
/// the scene made again, and the rest kept ([`view3d::SectionAgain`]). With what this picture is made of, to keep.
pub fn section_picture_kept_cancellable(
    m: &Model,
    work: &SectionWork,
    (id, view): (Id, View),
    tints: &[(Id, Rgb)],
    kept: Option<SectionKept>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<(Image, SectionKept)> {
    if cancelled() {
        return None;
    }
    if !work.is_of(m) {
        return Some((
            section_picture_cancellable(m, work, id, view, tints, cancelled)?,
            SectionKept { tris: Vec::new(), id, view, generation: 0, again: false },
        ));
    }
    let SceneKept { scene, cam, clip, look, again } = section_scene_kept(m, work, (id, view), kept, cancelled)?;
    let image = scene.picture_cancellable(&cam, Some(&clip), tints, &look, cancelled);
    if cancelled() {
        return None;
    }
    // Its twin, which tests hold it to: the picture of the scene made whole.
    #[cfg(test)]
    {
        let solids = (&work.solids, &work.ranges, &work.placed[..], &work.boxes[..]);
        if let Err(e) =
            image.same_as(&Scene::section(m, solids, &cam, &clip, &look).picture_cancellable(&cam, Some(&clip), tints, &look, &|| false))
        {
            panic!("a section's picture from the one before an edit isn't the picture made whole: {e}");
        }
    }
    Some((image, SectionKept { tris: scene.into_tris(), id, view, generation: work.generation, again }))
}

/// What a section's or an elevation's picture is drawn from: its scene, the camera and clip it is seen through, its look, and
/// whether the scene was made from the one before.
pub(super) struct SceneKept {
    pub(super) scene: Scene,
    pub(super) cam: Camera,
    pub(super) clip: view3d::Clip,
    pub(super) look: Look,
    pub(super) again: bool,
}

/// The scene of section `id` through `view`, from `kept` where that is of the same view and `work` was brought up to date from
/// its state by one edit ([`section_picture_kept_cancellable`]). `work` is of `m`.
pub(super) fn section_scene_kept(
    m: &Model,
    work: &SectionWork,
    (id, view): (Id, View),
    kept: Option<SectionKept>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<SceneKept> {
    let (cam, clip) = section_camera(m, id, view)?;
    let look = Look::of(m, id);
    let solids = (&work.solids, &work.ranges, &work.placed[..], &work.boxes[..]);
    let kept = kept.filter(|k| k.id == id && k.view == view);
    let (tris, again) = match (kept, &work.edit) {
        // The same state: the same scene.
        (Some(k), _) if k.generation == work.generation => (k.tris, true),
        (Some(k), Some(edit)) if edit.from == k.generation && !edit.made.contains(&id) && cam.eye().is_none() => {
            // What may show where the edit is: what lies before or behind it, looking along the camera, a pixel's room to spare.
            let (back, ..) = cam.axes();
            let room = 2.0 / view.scale.max(1e-9) + 1.0;
            match work.along(&edit.regions, back, room) {
                Some(candidates) => {
                    let again = view3d::SectionAgain { old: k.tris, regions: &edit.regions, made: &edit.made, candidates: &candidates };
                    (Scene::section_tris(m, solids, (&cam, &clip, &look), Some(again), cancelled)?, true)
                }
                None => (Scene::section_tris(m, solids, (&cam, &clip, &look), None, cancelled)?, false),
            }
        }
        _ => (Scene::section_tris(m, solids, (&cam, &clip, &look), None, cancelled)?, false),
    };
    let scene = Scene::section_of(m, tris, cancelled)?;
    Some(SceneKept { scene, cam, clip, look, again })
}

/// A section or an elevation as a card draws it, at every framing: its scene through the section's fitted view, turned about
/// that view's target to look along the model's x axis ([`view3d::card_view`]), as the card's mesh; the scene, and each
/// element's faces, which a picture read back from the card picks and selects by. Made once for a state of the model; a pan
/// or a zoom draws it again through [`SectionCard::through`].
pub struct SectionCard {
    pub mesh: std::sync::Arc<view3d::gpu::Mesh>,
    pub scene: std::sync::Arc<Scene>,
    pub faces: std::sync::Arc<view3d::CardFaces>,
    pub look: Look,
    pub(super) pivot: view3d::P3,
}

impl SectionCard {
    /// The camera and the box the card draws section `id` through at `view`: the same picture as the processor's there.
    pub fn through(&self, m: &Model, id: Id, view: View) -> Option<(Camera, (view3d::P3, view3d::P3))> {
        let (cam, clip) = section_camera(m, id, view)?;
        Some(view3d::card_view(&cam, &clip, self.pivot))
    }
}

/// The side, px, of the view a section's card is made through: its fitted view, which shows all it does.
pub(super) const CARD_FIT: u32 = 1024;

/// What a card draws section `id`'s pictures from, at every framing ([`SectionCard`]); none when cancelled.
pub fn section_card_cancellable(m: &Model, work: &SectionWork, id: Id, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<SectionCard> {
    if cancelled() {
        return None;
    }
    if !work.is_of(m) {
        let fresh = SectionWork::new_cancellable(m, cancelled)?;
        return section_card_cancellable(m, &fresh, id, cancelled);
    }
    let fit = section_fit_cancellable(m, work, id, CARD_FIT, CARD_FIT, cancelled)?;
    let SceneKept { scene, cam, look, .. } = section_scene_kept(m, work, (id, fit), None, cancelled)?;
    let pivot = cam.target;
    let scene = scene.turned(pivot, -cam.azimuth);
    if cancelled() {
        return None;
    }
    let look = look.in_hidden_line();
    let mut mesh = view3d::gpu::Mesh::new_cancellable(&scene, &look, cancelled).ok()??;
    // A section's picture draws its edges and nothing else of what a 3D view's display adds.
    mesh.display = view3d::DisplayOptions::default();
    let faces = view3d::CardFaces::of(&scene);
    Some(SectionCard { mesh: std::sync::Arc::new(mesh), scene: std::sync::Arc::new(scene), faces: std::sync::Arc::new(faces), look, pivot })
}

/// Render on a worker, checking cancellation between geometry/raster chunks.
/// `work` must belong to this exact immutable model snapshot.
pub fn section_picture_cancellable(
    m: &Model,
    work: &SectionWork,
    id: Id,
    view: View,
    tints: &[(Id, Rgb)],
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Image> {
    if cancelled() {
        return None;
    }
    if !work.is_of(m) {
        let fresh = SectionWork::new_cancellable(m, cancelled)?;
        return section_picture_cancellable(m, &fresh, id, view, tints, cancelled);
    }
    let (cam, clip) = section_camera(m, id, view)?;
    let look = Look::of(m, id);
    let scene = Scene::section_cancellable(m, (&work.solids, &work.ranges, &work.placed, &work.boxes), &cam, &clip, &look, cancelled)?;
    let image = scene.picture_cancellable(&cam, Some(&clip), tints, &look, cancelled);
    (!cancelled()).then_some(image)
}

/// [`section_picture`], of `w`'s solids and points.
pub(crate) fn section_picture_in(m: &Model, w: &SectionWork, id: impl Key, view: View, tints: &[(Id, Rgb)]) -> Option<Image> {
    let (cam, clip) = section_camera(m, id, view)?;
    let look = Look::of(m, id);
    let picture = Scene::section(m, (&w.solids, &w.ranges, &w.placed, &w.boxes), &cam, &clip, &look).cut_in(&cam, &clip, tints, &look);
    // Its twin, which tests hold it to: the picture of the whole scene.
    #[cfg(test)]
    if let Err(e) = picture.same_as(&Scene::new(m).cut_in(&cam, &clip, tints, &look)) {
        panic!("a section's picture from what can show in it isn't the whole scene's: {e}");
    }
    Some(picture)
}

/// What section or elevation `id` draws over its picture through `view`: where its line cuts
/// the solids, in poché; its levels, named past its end; the grids it crosses; its notes and spot
/// elevations; and its name. Cropped, only what lies between its crop's heights.
pub fn section(m: &Model, id: impl Key, view: View) -> Drawing {
    section_in(m, &SectionWork::new(m), id, view, annotation(m, id, view), scale_of(m, id), None)
}

/// [`section`], over `picture`, which [`section_image`] drew (at `view`'s size or a multiple of it): what its regions keep of
/// the picture's ink comes from there, instead of from a picture drawn again, which costs as much as the picture does.
pub fn section_over(m: &Model, id: impl Key, view: View, picture: &Image) -> Drawing {
    section_in(m, &SectionWork::new(m), id, view, annotation(m, id, view), scale_of(m, id), Some(picture))
}
