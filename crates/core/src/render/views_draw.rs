#[allow(unused_imports)]
use super::*;

/// The range plan `key` of `level` shows, or `up`, its ceiling plan: which looks up from its own cut, whatever box its floor plan
/// follows.
pub(super) fn plan_range_of(m: &Model, key: Guid, level: Guid, up: bool) -> PlanRange {
    let mut range = if up { m.plan_range(key) } else { m.shown_range(key) };
    if up {
        range.cut = m.elevation(level) + CEILING_CUT;
        range.top = range.top.max(range.cut);
    }
    range
}

/// A plan's draw finished: cropped, its pens and overrides set, its underlay lightened, and titled where it says.
pub(crate) fn plan_finish(
    m: &Model,
    key: Guid,
    up: bool,
    titled: bool,
    mut d: Drawing,
    underlay: &std::collections::BTreeSet<Id>,
) -> Drawing {
    let view = d.view;
    let look = Look::of(m, key);
    let crop = m.shown_crop(key).filter(|_| !up);
    // Grids stop at the crop's edge on their own, and annotation is whole or not there: the rest is cut.
    if let Some([lo, hi]) = crop {
        let (a, b) = (d.view.px(lo), d.view.px(hi));
        d.crop((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)), |o| {
            o.and_then(|id| m.elements.get(id)).is_some_and(|e| {
                matches!(
                    e,
                    Element::Grid(_)
                        | Element::Room(_)
                        | Element::Dimension(_)
                        | Element::Tag(_)
                        | Element::Circuit(_)
                        | Element::Text(_)
                        | Element::Annotation(_)
                        | Element::Table(_)
                        | Element::Spot(_)
                        | Element::NorthArrow(_)
                        | Element::Elevation(_)
                )
            })
        });
    }
    d.owner = None;
    d.by_category(|o, sub| style_of(m, o, sub));
    look.dress(&mut d);
    if let Some(g) = crate::graphics::graphics_of(m, key) {
        linework(&mut d, m, &g.linework);
    }
    d.fade_owned(underlay, look.fade());
    d.weigh(|o| annotates(m, o));
    if titled {
        let mut title = m.view_name(key).map_or_else(String::new, str::to_string);
        if up {
            title = format!("{title} ({})", m.language.word("Ceiling Plan"));
        }
        let at = (24.0 + font::width(&title, 16.0) / 2.0, view.height as f32 - 26.0);
        d.text_turned(&title, at, 16.0, 0.0, INK);
    }
    // What a plan drawn again needs is kept with the draw before it is finished.
    d.stages = Vec::new();
    d.drawers = Vec::new();
    d
}

/// Whether element `e`, its lowest point at `bottom`, is one a plan of range `r` shows over its cut plane: of a category it
/// shows there (casework, generic models), all of it over the cut and some under the top.
pub(super) fn over_cut(m: &Model, e: &Element, r: &PlanRange, bottom: f64) -> bool {
    r.cut < bottom && bottom <= r.top && crate::view_range::shown_over_cut(crate::graphics::category_of(m, e))
}

/// A door or a window all of it over a plan's cut plane and under its top, in a wall the plane cuts: seen from below, its
/// jambs across the wall and a line along it between them, in projection; the wall isn't opened.
pub(super) fn opening_over(d: &mut Drawing, m: &Model, e: &Element, o: &Opening, w: &Wall, r: &PlanRange) {
    let Some(h) = walls::hole(m, w, e, o) else { return };
    if !(r.cut < h.bottom && h.bottom <= r.top) {
        return;
    }
    let (axis, (ext, int)) = (Axis::of(w), walls::faces(m, w));
    let part = d.part;
    d.part(Part::Projection);
    for s in [h.s0, h.s1] {
        d.line(&[axis.at(s, int), axis.at(s, ext)], BY_CATEGORY, INK, false);
    }
    d.line(&axis.points(h.s0, h.s1, (ext + int) / 2.0), BY_CATEGORY, INK, false);
    d.part(part);
}

/// Whether a plan of range `r` sees toposolid `t` of another level from above: none, where it doesn't; else whether it is in
/// the underlay.
pub(super) fn toposolid_seen(m: &Model, t: &crate::model::Toposolid, r: &PlanRange) -> Option<bool> {
    let (lo, hi) = m
        .toposolid_faces(t)
        .into_iter()
        .flat_map(|(ring, p)| ring.into_iter().map(move |q| p.at(q)))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
    match r.zone(lo, hi)? {
        Zone::Projection => Some(false),
        Zone::Underlay => Some(true),
        Zone::Above | Zone::Cut => None,
    }
}

/// A family's plan marks, in the model's axes: its lines and lettering in the category's pen, its dots solid ink.
pub(super) fn marks(d: &mut Drawing, marks: &[crate::family::Mark]) {
    use crate::family::Mark;
    for mark in marks {
        match mark {
            Mark::Line(pts) => d.line(pts, BY_CATEGORY, INK, false),
            Mark::Label { at, height, text, align } => {
                for line in crate::family::lettering(text, *at, *height, *align) {
                    d.line(&line, BY_CATEGORY, INK, false);
                }
            }
            Mark::Dot { centre, radius } => {
                const SIDES: usize = 24;
                let ring = (0..SIDES)
                    .map(|k| {
                        let (s, c) = (std::f64::consts::TAU * k as f64 / SIDES as f64).sin_cos();
                        P2(centre.0 + radius * c, centre.1 + radius * s)
                    })
                    .collect::<Vec<_>>();
                d.fill(&[ring], INK);
            }
        }
    }
}

/// Whether a plan at `detail` cutting at height `cut` draws `p`, as its form's Visibility Settings say (F8): where it has
/// none, always.
pub(super) fn plan_draws(p: &crate::family::Piece, detail: Detail, cut: f64) -> bool {
    p.vis.is_none_or(|v| v.in_plan(detail, p.bottom < cut && cut < p.top))
}

/// A component seen from above: each of its forms' outlines, but where a higher form covers it (a
/// table's top over its legs).
pub(super) fn component(d: &mut Drawing, m: &Model, pieces: &[crate::family::Piece], no_fill: bool) {
    if !no_fill && pattern_style(d, false).is_some() {
        for p in pieces {
            let own = p.holes.iter().fold(vec![p.outline.clone()], |rings, h| walls::minus(&rings, h));
            let visible = pieces.iter().filter(|q| q.top > p.top + 1e-6).fold(own, |rings, q| walls::minus(&rings, &q.outline));
            override_patterns(d, m, &visible, false, (P2(0.0, 0.0), 0.0));
        }
    }
    for (i, p) in pieces.iter().enumerate() {
        // Its outline and the holes in it (a sweep round a closed path).
        for (a, b) in std::iter::once(&p.outline).chain(&p.holes).flat_map(|r| geom::ring_edges(r)) {
            let len = a.dist(b);
            if len < 1e-9 {
                continue;
            }
            let u = (b - a) * (1.0 / len);
            let mut hidden: Vec<(f64, f64)> = pieces
                .iter()
                .enumerate()
                .filter(|(j, q)| *j != i && q.top > p.top + 1e-6)
                .flat_map(|(_, q)| view3d::crossings(&q.outline, a, u))
                .map(|(s0, s1)| (s0.max(0.0), s1.min(len)))
                .filter(|(s0, s1)| s1 > s0)
                .collect();
            hidden.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut at = 0.0;
            for (s0, s1) in hidden {
                if s0 > at {
                    d.line(&[a + u * at, a + u * s0], BY_CATEGORY, INK, false);
                }
                at = f64::max(at, s1);
            }
            if at < len {
                d.line(&[a + u * at, b], BY_CATEGORY, INK, false);
            }
        }
    }
}

/// The outlines of the holes shafts cut in a floor's or a ceiling's slabs.
/// The holes in plan that the voids of the components on face `seen` of floor, ceiling or roof `id` cut it with
/// ([`Model::hosted_voids`]): each void's slice a millimetre inside that face, under its middle, which is what a plan looking
/// at that face sees of it. None where nothing on its faces has voids that reach that far.
pub(super) fn slab_holes(m: &Model, id: Id, seen: crate::hosting::FaceRole) -> Vec<Vec<P2>> {
    let Some(g) = m.elements.guid(id) else { return Vec::new() };
    let inward = if seen == crate::hosting::FaceRole::Top { -1.0 } else { 1.0 };
    view3d::host_holes(m, id, |q| m.face_at(g, seen, [q.0, q.1]).filter(|a| a.on).map(|a| a.point[2] + inward))
}

/// `pieces` less each of `holes`: convex pieces where there are any, else as they are.
pub(super) fn less_holes(pieces: Vec<Vec<P2>>, holes: &[Vec<P2>]) -> Vec<Vec<P2>> {
    holes.iter().fold(pieces, |left, hole| walls::minus(&left, hole))
}

pub(super) fn holes(d: &mut Drawing, m: &Model, slabs: &[(Vec<[f64; 3]>, f64)]) {
    let cut: std::collections::BTreeSet<Id> = slabs.iter().flat_map(|(face, rise)| m.less_shafts(face, *rise).1).collect();
    for id in cut {
        if let Some(Element::Shaft(sh)) = m.elements.get(id) {
            d.line(&sh.boundary, Pen::PROJECTION, FAINT, true);
            for hole in &sh.openings {
                d.line(hole, Pen::PROJECTION, FAINT, true);
            }
        }
    }
}

/// A slope arrow from `tail` up to `head`, and its slope beside its middle.
pub(super) fn slope_arrow(d: &mut Drawing, tail: P2, head: P2, slope: f64) {
    d.line(&[tail, head], Pen::PROJECTION, INK, false);
    let (a, b) = (d.view.px(tail), d.view.px(head));
    let (x, y) = arrow(d, a, b);
    let text = format!("{}°", figure(slope));
    // Beside it, to its left on screen.
    let clear = font::width(&text, d.px(10.0)) / 2.0 * y.abs() + d.px(6.0) * x.abs() + d.px(4.0);
    d.text(&text, ((a.0 + b.0) / 2.0 + y * clear, (a.1 + b.1) / 2.0 - x * clear), d.px(10.0), INK);
}

/// A shaft cut in plan: its outline, and the diagonals of its box across it.
pub(super) fn shaft(d: &mut Drawing, ring: &[P2], openings: &[Vec<P2>]) {
    d.line(ring, BY_CATEGORY, INK, true);
    for hole in openings {
        d.line(hole, BY_CATEGORY, INK, true);
    }
    let Some((lo, hi)) = bounds(ring) else { return };
    for (from, to) in [(lo, hi), (P2(lo.0, hi.1), P2(hi.0, lo.1))] {
        let u = (to - from).unit();
        // Off the box's corners by a hair: a diagonal through them touches two edges at a point the crossings' pairing
        // loses, leaving one of the two diagonals out.
        let nudge = u.perp() * 0.01;
        let from = from + nudge;
        for (s0, s1) in view3d::crossings(ring, from - u, u) {
            d.line(&[from - u + u * s0, from - u + u * s1], Pen::PROJECTION, INK, false);
        }
    }
}

/// How far apart a cut pattern's lines are, px of a sheet's drawing: a drafting pattern, 1.2 mm on the paper whatever the
/// scale, and zoomed as the paper is.
pub(super) const GAP: f64 = 6.0;
/// How far apart a surface pattern's lines are, mm: a model pattern, its tiles and courses their
/// size in the building (a tile 200 mm square, a brick 250 by 100).
pub(super) const MODULE: f64 = 100.0;
/// How wide a layer is to be, px of a sheet's drawing, to show its pattern: 0.8 mm on the paper (an 80 mm layer at 1 : 100),
/// whatever the zoom; narrower, it's filled instead.
pub(super) const PATTERN_ROOM: f64 = 4.0;

/// Whether the boxes round two sets of points overlap: the quick test before the exact one.
pub(super) fn boxes_meet(a: &[P2], b: &[P2]) -> bool {
    let bounds = |pts: &[P2]| {
        pts.iter().fold((P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), q| {
            (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
        })
    };
    let ((alo, ahi), (blo, bhi)) = (bounds(a), bounds(b));
    alo.0 <= bhi.0 && blo.0 <= ahi.0 && alo.1 <= bhi.1 && blo.1 <= ahi.1
}

/// Framing `f`'s members in plan, in its structure layer `layer` (whose band the caller has cleared): each the cut plane at
/// `cut` passes through filled, in its material's cut pattern where it holds one, and outlined.
pub(super) fn members_cut(d: &mut Drawing, m: &Model, f: &crate::framing::Framing, layer: &Layer, cut: f64, columns: &[&[P2]]) {
    let layer = Layer { material: f.material.clone(), ..layer.clone() };
    d.sub(Some("framing"));
    // Each ply cut on its own, outlined: a doubled stud shows as two.
    for member in f.members.iter().flat_map(crate::framing::edit::plies) {
        let Some([s0, s1]) = member.cut_at(cut) else { continue };
        let [a0, a1] = member.across;
        let ring = vec![f.at(s0, a0), f.at(s1, a0), f.at(s1, a1), f.at(s0, a1)];
        let room = (s1 - s0).min(a1 - a0) * d.view.scale;
        for piece in outside_columns(vec![ring], columns) {
            if pattern_style(d, true).is_some() {
                d.fill(std::slice::from_ref(&piece), PAPER);
                override_patterns(d, m, std::slice::from_ref(&piece), true, (P2(0.0, 0.0), 0.0));
            } else {
                d.fill(std::slice::from_ref(&piece), POCHE);
            }
            cut_layer(d, m, &layer, &piece, f.x_axis, room);
            d.line(&piece, Pen::PROJECTION, INK, true);
        }
    }
    d.sub(None);
}

/// `rings` less the outlines of the columns the plan cuts (convex, a rectangle or a round one's polygon): what of a wall's layer
/// is not inside one.
pub(super) fn outside_columns(rings: Vec<Vec<P2>>, columns: &[&[P2]]) -> Vec<Vec<P2>> {
    columns.iter().fold(rings, |rings, hole| {
        rings.into_iter().flat_map(|r| if boxes_meet(&r, hole) { geom::subtract_convex(&r, hole) } else { vec![r] }).collect()
    })
}

/// The parts of `line` outside the columns' outlines.
pub(super) fn lines_outside_columns(line: &[P2], columns: &[&[P2]]) -> Vec<Vec<P2>> {
    columns.iter().fold(vec![line.to_vec()], |lines, hole| {
        lines.into_iter().flat_map(|l| if boxes_meet(&l, hole) { geom::line_outside_convex(&l, hole) } else { vec![l] }).collect()
    })
}

/// A slanted compound wall's layers where a section's line (from `start`, running `u`) cuts it, `cut` its pieces there in the
/// section's `[along, up]`: each layer the part of them between where the line crosses the layer's two boundaries, which lean
/// across the section with it; a thin line up each boundary between two, within the cut. A straight wall's boundaries are
/// planes, crossed as whole lines from its foot to its top, so a cut of its leaning top alone is layered too; a curved one's are
/// cones, crossed along its length in bands of height, each joined straight. Where the line runs along a straight one's, or
/// crosses a curved one's a different number of times at a band's bottom and top, that part stays in poché.
pub(super) fn leaning_layers(
    d: &mut Drawing,
    m: &Model,
    (wall, w): (Id, &crate::model::Wall),
    layers: &[Layer],
    (start, u): (P2, P2),
    cut: &[Vec<P2>],
) {
    let (foot, head) = (m.base_z(w), m.top_z(w));
    if !(head - foot).is_finite() || head - foot <= 1e-6 {
        return;
    }
    let axis = walls::Axis::of(w);
    let wide = 1.0 / w.slant.clamp(-walls::MAX_SLANT, walls::MAX_SLANT).to_radians().cos();
    // How far along the line it crosses each boundary at height `z`.
    let crossings = |z: f64| -> Vec<Vec<f64>> {
        if axis.arc().is_none() {
            let (a, b) = (axis.start, axis.end);
            return walls::boundaries(m, w)
                .into_iter()
                .map(|off| {
                    let off = off * wide + walls::lean(m, w, z);
                    let (p, q) = (axis.at(0.0, off), axis.at(0.0, off) + (b - a).unit());
                    geom::line_intersection(start, start + u, p, q).map(|x| (x - start).dot(u)).into_iter().collect()
                })
                .collect();
        }
        walls::layer_geometry_at(m, wall, None, Some(z))
            .lines
            .iter()
            .map(|line| {
                let mut xs: Vec<f64> = line
                    .windows(2)
                    .filter_map(|seg| {
                        let &[p, q] = seg else { return None };
                        let x = geom::line_intersection(start, start + u, p, q).filter(|x| geom::dist_to_segment(*x, p, q) < 1e-6)?;
                        Some((x - start).dot(u))
                    })
                    .collect();
                xs.sort_by(f64::total_cmp);
                xs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
                xs
            })
            .collect()
    };
    // A straight wall's in one band, its top and foot run on to take in all it is cut; a curved one's in twelve, each halved
    // (up to four times) where the line crosses its boundaries unlike at its bottom and top, as it does by the wall's end.
    let (bands, splits) = if axis.arc().is_none() { (1, 0) } else { (12, 4) };
    let height = |i: usize| if i >= bands { head } else { foot + (head - foot) * i as f64 / bands as f64 };
    let mut todo: Vec<(f64, f64, u32)> = (0..bands).rev().map(|i| (height(i), height(i + 1), 0)).collect();
    // What lies on the side of the line from `p0` to `p1` that `toward` does.
    let side = |(p0, p1): (P2, P2), toward: P2| {
        let s = (p1 - p0).cross(toward - p0).signum();
        move |q: P2| s * (p1 - p0).cross(q - p0)
    };
    let mid = |(p0, p1): (P2, P2)| (p0 + p1) * 0.5;
    while let Some((z0, z1, split)) = todo.pop() {
        let (low, high) = (crossings(z0), crossings(z1));
        let n = low.first().map_or(0, Vec::len);
        if n == 0 || low.iter().chain(&high).any(|xs| xs.len() != n) {
            if split < splits {
                let half = (z0 + z1) / 2.0;
                todo.extend([(half, z1, split + 1), (z0, half, split + 1)]);
            }
            continue;
        }
        // Each boundary, once for each time the line crosses it: from the band's bottom to its top.
        let bounds: Vec<Vec<(P2, P2)>> =
            low.iter().zip(&high).map(|(a, b)| a.iter().zip(b).map(|(x0, x1)| (P2(*x0, z0), P2(*x1, z1))).collect()).collect();
        // The band of the cut: all of it in one band, else from its bottom to its top (the lowest and highest running on).
        let within = |r: &Vec<P2>| -> Vec<P2> {
            let r = if z0 > foot { geom::clip(r, |q| q.1 - z0) } else { r.clone() };
            if z1 < head { geom::clip(&r, |q| z1 - q.1) } else { r }
        };
        let pieces: Vec<Vec<P2>> = cut.iter().map(within).filter(|r| r.len() >= 3).collect();
        for (k, layer) in layers.iter().enumerate() {
            let (Some(a), Some(b)) = (bounds.get(k), bounds.get(k + 1)) else { continue };
            for (&outer, &inner) in a.iter().zip(b) {
                let (within_outer, within_inner) = (side(outer, mid(inner)), side(inner, mid(outer)));
                // As thick as it is, in every band alike.
                let room = layer.thickness * d.view.scale;
                for r in &pieces {
                    let part = geom::clip(&geom::clip(r, within_outer), within_inner);
                    if part.len() >= 3 && geom::area(&part).abs() > 1e-6 {
                        cut_layer(d, m, layer, &part, P2(1.0, 0.0), room);
                    }
                }
            }
        }
        for line in bounds.iter().skip(1).take(bounds.len().saturating_sub(2)) {
            for &(p0, p1) in line {
                let way = (p1 - p0).unit();
                for r in &pieces {
                    for (t0, t1) in view3d::crossings(r, p0, way) {
                        d.part(Part::Pattern);
                        d.line(&[p0 + way * t0, p0 + way * t1], Pen::PROJECTION, INK, false);
                        d.part(Part::Cut);
                    }
                }
            }
        }
    }
}

/// A layer where it's cut, along `ring`: where it's `room` px wide or more, its material's cut
/// pattern over the paper, its courses along unit `u`; else, unless it's its element's structure
/// (which stays poché), lighter.
pub(super) fn cut_layer(d: &mut Drawing, m: &Model, layer: &Layer, ring: &[P2], u: P2, room: f64) {
    let over = pattern_style(d, true);
    // The paper's pixels: the layer as wide on it, and the pattern's lines as far apart, however near the view is.
    let paper = f64::from(d.paper);
    let room = if paper > 0.0 { room / paper } else { 0.0 };
    let gap = GAP * paper;
    if over.as_ref().is_some_and(|s| s.foreground.is_some()) {
        return;
    }
    let material = m.materials.get(&layer.material);
    let pattern = material.map_or(Pattern::None, |x| x.cut);
    let fill = material.and_then(|x| x.cut_pattern.as_ref()).and_then(|n| m.fill_patterns.get(n));
    let back = material
        .and_then(|x| x.cut_background.as_ref())
        .filter(|b| b.shows() && (gap >= 2.0 || b.fill.is_some() || b.pattern == Pattern::Solid));
    let ink = material.and_then(|x| x.cut_color).map_or(INK, |[r, g, b]| Rgb(r, g, b));
    let along = (P2(0.0, 0.0), u.1.atan2(u.0).to_degrees());
    let lines = pattern != Pattern::None && gap >= 2.0;
    // A picture in place of its patterns.
    let picture = material.and_then(|x| x.cut_image.as_ref()).and_then(|t| Sampler::new(t, [128; 3], &m.images));
    if let Some(s) = picture.filter(|_| room >= PATTERN_ROOM && d.detail == Detail::Fine) {
        image_fill(d, &s, ring, along);
        return;
    }
    if room >= PATTERN_ROOM && d.detail == Detail::Fine && (fill.is_some() || lines || back.is_some()) {
        if over.is_none() {
            d.fill(&[ring.to_vec()], PAPER);
        }
        if let Some(b) = back {
            let tint = b.color.map_or(INK, |[r, g, b]| Rgb(r, g, b));
            match b.fill.as_ref().and_then(|n| m.fill_patterns.get(n)) {
                Some(p) => fill_pattern(d, p, &[ring.to_vec()], &[ring.to_vec()], tint, along),
                None => hatch(d, ring, b.pattern, u, tint, gap / d.view.scale, P2(0.0, 0.0)),
            }
        }
        // A fill pattern of the project's, its courses along the layer; else one drawn in code.
        if let Some(p) = fill {
            fill_pattern(d, p, &[ring.to_vec()], &[ring.to_vec()], ink, along);
        } else if lines {
            hatch(d, ring, pattern, u, ink, gap / d.view.scale, P2(0.0, 0.0));
        }
    } else if layer.function != Function::Structure && over.is_none() {
        d.fill(&[ring.to_vec()], LIGHT_POCHE);
    }
}

/// What a 3D view's section box shows where it cuts element `owner` (one of its layers, where `layer` is one), over `ring` (mm,
/// in the box face's plane), as a section at 1 : `n` and `detail` shows it: the view's cut pattern override where it gives one,
/// else the layer's material's cut pattern, its courses along unit `u`. The colour a solid pattern fills it with, if one does,
/// and the strokes of the rest in their colours, mm in the same plane.
pub(crate) fn cap_fill(
    m: &Model,
    look: &Look,
    (owner, layer): (Id, Option<&Layer>),
    ring: &[P2],
    u: P2,
    (n, detail): (f64, Detail),
) -> (Option<Rgb>, Vec<([P2; 2], Rgb)>) {
    let (lo, hi) = ring.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), q| {
        (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
    });
    let over = look.pattern_style(owner, true).cloned();
    if ring.len() < 3 || lo.0 > hi.0 || !(n.is_finite() && n > 0.0) || (over.is_none() && layer.is_none()) {
        return (None, Vec::new());
    }
    // A drawing as dense as a sheet's, of the paper the view stands for: its patterns spaced as they print.
    let scale = sheet::DENSITY / n;
    let side = |a: f64| ((a * scale).ceil() + 4.0).clamp(1.0, f64::from(u16::MAX)) as u32;
    let view =
        View { angle: 0.0, scale, cx: (lo.0 + hi.0) / 2.0, cy: (lo.1 + hi.1) / 2.0, width: side(hi.0 - lo.0), height: side(hi.1 - lo.1) };
    let mut d = Drawing::new(view);
    (d.paper, d.detail, d.owner) = (paper_of(n, scale), detail, Some(owner));
    if let Some(s) = over {
        d.pattern_styles.insert(owner, [Default::default(), s]);
        override_patterns(&mut d, m, &[ring.to_vec()], true, (P2(0.0, 0.0), 0.0));
    } else if let Some(layer) = layer {
        // How wide the layer is: a strip's area over half its length round.
        let round: f64 = geom::ring_edges(ring).map(|(a, b)| a.dist(b)).sum();
        let room = if round > 0.0 { 2.0 * geom::area(ring).abs() / round * scale } else { 0.0 };
        cut_layer(&mut d, m, layer, ring, u, room);
    }
    let (mut base, mut strokes) = (None, Vec::new());
    for (prim, part) in d.prims.iter().zip(&d.parts) {
        match prim {
            Prim::Fill { color, .. } if *part == Part::Pattern => base = Some(*color),
            // An image fill: its colour on average, a section box's cap being of one colour.
            Prim::Image { rgba, .. } if *part == Part::Pattern => base = average(rgba).or(base),
            Prim::Line { pts, color, .. } => {
                strokes.extend(pts.windows(2).filter_map(|w| Some(([view.mm(*w.first()?), view.mm(*w.get(1)?)], *color))))
            }
            _ => {}
        }
    }
    (base, strokes)
}

/// The average colour of the pixels of `rgba` that show.
pub(super) fn average(rgba: &[u8]) -> Option<Rgb> {
    let (sum, n) = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 0)
        .fold(([0_u64; 3], 0_u64), |(s, n), p| ([s[0] + u64::from(p[0]), s[1] + u64::from(p[1]), s[2] + u64::from(p[2])], n + 1));
    (n > 0).then(|| Rgb((sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8))
}

/// What material `x` shows on a surface over `piece`: its background, then its foreground over it, each in its colour, else in
/// `ink`, placed as `placed` says.
pub(super) fn material_surface(d: &mut Drawing, m: &Model, x: &Material, piece: &[P2], ink: Rgb, placed: (P2, f64)) {
    if let Some(s) = x.surface_image.as_ref().and_then(|t| Sampler::new(t, x.color, &m.images)) {
        image_fill(d, &s, piece, placed);
        return;
    }
    let tint = |c: Option<[u8; 3]>| c.map_or(ink, |[r, g, b]| Rgb(r, g, b));
    let one = std::slice::from_ref;
    let piece = piece.to_vec();
    if let Some(b) = x.surface_background.as_ref().filter(|b| b.shows()) {
        match b.fill.as_ref().and_then(|n| m.fill_patterns.get(n)) {
            Some(p) => fill_pattern(d, p, one(&piece), one(&piece), tint(b.color), placed),
            None => surface(d, &piece, b.pattern, tint(b.color), placed),
        }
    }
    match x.surface_pattern.as_ref().and_then(|n| m.fill_patterns.get(n)) {
        Some(p) => fill_pattern(d, p, one(&piece), one(&piece), tint(x.surface_color), placed),
        None => surface(d, &piece, x.surface, tint(x.surface_color), placed),
    }
}

/// The most pixels a drawing's image fills cover between them; past it, the rest are filled in their pictures' average colour.
pub const MAX_IMAGE_FILL: usize = 8_000_000;

/// A picture laid over `ring` (mm), as image fill `s` says, placed as `placed` says (an origin, and degrees turned): the pixels
/// of the drawing inside the ring, each the colour of the picture there, as one picture over the ring's box on the view.
pub(super) fn image_fill(d: &mut Drawing, s: &Sampler, ring: &[P2], placed: (P2, f64)) {
    if ring.len() < 3 {
        return;
    }
    let part = std::mem::replace(&mut d.part, Part::Pattern);
    let pts: Vec<(f64, f64)> = ring.iter().map(|q| d.view.px(*q)).map(|(x, y)| (f64::from(x), f64::from(y))).collect();
    let (lo, hi) = pts
        .iter()
        .fold(((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)), |(lo, hi), q| ((lo.0.min(q.0), lo.1.min(q.1)), (hi.0.max(q.0), hi.1.max(q.1))));
    // What of its box the view shows, whole pixels.
    let (x0, y0) = (lo.0.floor().max(0.0), lo.1.floor().max(0.0));
    let (x1, y1) = (hi.0.ceil().min(f64::from(d.view.width)), hi.1.ceil().min(f64::from(d.view.height)));
    if !(x0 < x1 && y0 < y1) {
        d.part = part;
        return;
    }
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if d.pictured.saturating_add(w * h) > MAX_IMAGE_FILL {
        d.fill(&[ring.to_vec()], s.average());
        let note = "a view holds more image fills than it draws at once, so some show their picture's average colour: zoom in".to_string();
        if d.notes.len() < 32 && !d.notes.contains(&note) {
            d.notes.push(note);
        }
        d.part = part;
        return;
    }
    d.pictured += w * h;
    let foot = 1.0 / d.view.scale.max(f64::MIN_POSITIVE);
    let (sin, cos) = placed.1.to_radians().sin_cos();
    let mut rgba = vec![0_u8; w * h * 4];
    let mut crossings = Vec::new();
    for (row, line) in rgba.chunks_exact_mut(w * 4).enumerate() {
        // Where the ring crosses the middle of this row of pixels, left to right: inside between each pair.
        let y = y0 + row as f64 + 0.5;
        crossings.clear();
        for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
            if (a.1 <= y) != (b.1 <= y) {
                crossings.push(a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0));
            }
        }
        crossings.sort_by(f64::total_cmp);
        for [a, b] in crossings.as_chunks::<2>().0 {
            let (from, to) = ((a - x0 - 0.5).ceil().max(0.0) as usize, ((b - x0 - 0.5).floor() + 1.0).max(0.0) as usize);
            for col in from..to.min(w) {
                let q = d.view.mm(((x0 + col as f64 + 0.5) as f32, y as f32));
                let (dx, dy) = (q.0 - placed.0.0, q.1 - placed.0.1);
                let Rgb(r, g, b) = s.at(dx * cos + dy * sin, dy * cos - dx * sin, foot);
                if let Some(px) = line.get_mut(col * 4..col * 4 + 4) {
                    px.copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    }
    d.push(Prim::Image { at: (x0 as f32, y0 as f32), width: w as u32, height: h as u32, rgba, ink: false, angle: 0.0 });
    d.part = part;
}

/// A pattern drawn small, to show in a list: whether it fills, and its lines, in a box `w` by `h`, y down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swatch {
    pub solid: bool,
    pub lines: Vec<[P2; 2]>,
}

/// `pattern` as a [`Swatch`] `w` by `h` across.
pub fn pattern_swatch(pattern: Pattern, w: f64, h: f64) -> Swatch {
    if pattern == Pattern::Solid {
        return Swatch { solid: true, lines: Vec::new() };
    }
    if !(w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0 && w <= 4096.0 && h <= 4096.0) {
        return Swatch::default();
    }
    let view = View { angle: 0.0, scale: 1.0, cx: w / 2.0, cy: h / 2.0, width: w.ceil() as u32, height: h.ceil() as u32 };
    let mut d = Drawing::new(view);
    let ring = [P2(0.0, 0.0), P2(w, 0.0), P2(w, h), P2(0.0, h)];
    hatch(&mut d, &ring, pattern, P2(1.0, 0.0), INK, SWATCH_GAP, P2(0.0, 0.0));
    let mut lines = Vec::new();
    for prim in &d.prims {
        if let Prim::Line { pts, .. } = prim {
            let at = |q: &(f32, f32)| P2(f64::from(q.0), f64::from(q.1));
            lines.extend(pts.windows(2).filter_map(|s| in_box([at(s.first()?), at(s.get(1)?)], w, h)));
        }
    }
    Swatch { solid: false, lines }
}

/// What of a line lies in the box `w` by `h`: a pattern's dashes start inside and may run past its edge.
pub(super) fn in_box([a, b]: [P2; 2], w: f64, h: f64) -> Option<[P2; 2]> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut from, mut to) = (0.0_f64, 1.0_f64);
    for (d, room) in [(-dx, a.0), (dx, w - a.0), (-dy, a.1), (dy, h - a.1)] {
        if d == 0.0 {
            if room < 0.0 {
                return None;
            }
        } else if d < 0.0 {
            from = from.max(room / d);
        } else {
            to = to.min(room / d);
        }
    }
    (from < to).then_some([P2(a.0 + dx * from, a.1 + dy * from), P2(a.0 + dx * to, a.1 + dy * to)])
}

/// A surface pattern over `ring`, where its lines are far enough apart to read: its courses turned by `placed`'s angle
/// and its lines started at its origin, as a named fill pattern's are — one paving over every piece of a shaped slab.
pub(super) fn surface(d: &mut Drawing, ring: &[P2], pattern: Pattern, color: Rgb, (origin, angle): (P2, f64)) {
    // A solid one has no lines to run together.
    if pattern == Pattern::Solid || MODULE * d.view.scale >= GAP / 2.0 {
        let (sin, cos) = angle.to_radians().sin_cos();
        hatch(d, ring, pattern, P2(cos, sin), color, MODULE, origin);
    }
}

/// `pattern` over `ring` (model mm), as far as the view shows it: its lines `gap` mm apart, thin,
/// its courses along unit `u`; an insulation's zigzag along the ring's length, side to side.
pub(super) fn hatch(d: &mut Drawing, ring: &[P2], pattern: Pattern, u: P2, color: Rgb, gap: f64, origin: P2) {
    let part = std::mem::replace(&mut d.part, Part::Pattern);
    hatching(d, ring, pattern, u, color, gap, origin);
    d.part = part;
}

pub(super) fn hatching(d: &mut Drawing, ring: &[P2], pattern: Pattern, u: P2, color: Rgb, gap: f64, origin: P2) {
    // The box the view shows, whole however it is turned.
    let [lo, hi] = d.view.shown();
    let ring = [(P2(1.0, 0.0), lo.0), (P2(-1.0, 0.0), -hi.0), (P2(0.0, 1.0), lo.1), (P2(0.0, -1.0), -hi.1)]
        .into_iter()
        .fold(ring.to_vec(), |r, (n, k)| geom::clip(&r, |q| q.dot(n) - k));
    if ring.len() < 3 || pattern == Pattern::None {
        return;
    }
    if pattern == Pattern::Solid {
        d.fill(&[ring], color);
        return;
    }
    let span = |dir: P2| ring.iter().map(|q| q.dot(dir)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
    let n = u.perp();
    let mut segment = |d: &mut Drawing, from: P2, dir: P2, s0: f64, s1: f64| {
        for (a, b) in view3d::crossings(&ring, from, dir) {
            let (a, b) = (a.max(s0), b.min(s1));
            if b > a {
                d.line(&[from + dir * a, from + dir * b], Pen::FINE, color, false);
            }
        }
    };
    // Lines along `dir`, `step` apart across it, `shift` along it from line to line.
    let lines = |d: &mut Drawing, dir: P2, step: f64, seg: &mut dyn FnMut(&mut Drawing, P2, P2, f64, f64)| {
        let ((a0, _), (c0, c1)) = (span(dir), span(dir.perp()));
        if (c1 - c0) / step > 2000.0 {
            return;
        }
        // Its lines lie where the pattern puts them all over the model, not at this ring's own extent: one paving over
        // every piece of a shaped slab, and turned as the view's origin and angle say.
        let on = origin.dot(dir.perp());
        let mut k = ((c0 - on) / step).ceil();
        while on + k * step <= c1 {
            seg(d, dir.perp() * (on + k * step) + dir * (a0 - 1.0), dir, f64::NEG_INFINITY, f64::INFINITY);
            k += 1.0;
        }
    };
    let turned = |deg: f64| {
        let (sin, cos) = deg.to_radians().sin_cos();
        P2(u.0 * cos - u.1 * sin, u.0 * sin + u.1 * cos)
    };
    match pattern {
        Pattern::None | Pattern::Solid => {}
        Pattern::Diagonal => lines(d, turned(45.0), gap, &mut segment),
        Pattern::Crosshatch => {
            lines(d, turned(45.0), gap * 1.4, &mut segment);
            lines(d, turned(-45.0), gap * 1.4, &mut segment);
        }
        Pattern::Horizontal => lines(d, u, gap, &mut segment),
        Pattern::Vertical => lines(d, n, gap, &mut segment),
        Pattern::Grid => {
            lines(d, u, gap * 2.0, &mut segment);
            lines(d, n, gap * 2.0, &mut segment);
        }
        // Courses along `u`, their joints staggered half a brick from course to course.
        Pattern::Brick => {
            lines(d, u, gap, &mut segment);
            let ((a0, a1), (c0, c1)) = (span(u), span(n));
            if (a1 - a0) / gap * (c1 - c0) / gap > 40_000.0 {
                return;
            }
            let mut k = (c0 / gap).floor();
            while k * gap <= c1 {
                let stagger = if (k as i64).rem_euclid(2) == 0 { 0.0 } else { gap * 1.25 };
                let mut j = ((a0 - stagger) / (gap * 2.5)).floor();
                while j * gap * 2.5 + stagger <= a1 {
                    let from = u * (j * gap * 2.5 + stagger) + n * (k * gap);
                    segment(d, from, n, 0.0, gap);
                    j += 1.0;
                }
                k += 1.0;
            }
        }
        // Stipple: a dot every so often, each nudged its own way.
        Pattern::Concrete => {
            let ((a0, a1), (c0, c1)) = (span(u), span(n));
            let step = gap * 1.3;
            if (a1 - a0) / step * (c1 - c0) / step > 40_000.0 {
                return;
            }
            let dot = 0.8 / d.view.scale;
            let mut k = (c0 / step).floor();
            while k * step <= c1 {
                let mut j = (a0 / step).floor();
                while j * step <= a1 {
                    let h = crate::model::mix((j as i64 as u64).wrapping_mul(0x9E37) ^ (k as i64 as u64));
                    let (x, y) = ((h & 0xffff) as f64 / 65535.0, ((h >> 16) & 0xffff) as f64 / 65535.0);
                    let at = u * ((j + x) * step) + n * ((k + y) * step);
                    if geom::contains(&ring, at) {
                        d.line(&[at, at + u * dot], Pen::STIPPLE, color, false);
                    }
                    j += 1.0;
                }
                k += 1.0;
            }
        }
        // A batt's zigzag along the ring's longer way, touching its sides.
        Pattern::Insulation => {
            let (along, across) = if span(u).1 - span(u).0 >= span(n).1 - span(n).0 { (u, n) } else { (n, u) };
            let ((a0, a1), (c0, c1)) = (span(along), span(across));
            let wave = (c1 - c0).max(gap);
            if (a1 - a0) / wave > 5000.0 {
                return;
            }
            let mut i = 0.0;
            while a0 + i * wave / 2.0 <= a1 {
                let side = |i: f64| if (i as i64).rem_euclid(2) == 0 { c0 } else { c1 };
                let (p, q) =
                    (along * (a0 + i * wave / 2.0) + across * side(i), along * (a0 + (i + 1.0) * wave / 2.0) + across * side(i + 1.0));
                let len = p.dist(q);
                if len > 0.0 {
                    segment(d, p, (q - p).unit(), 0.0, len);
                }
                i += 1.0;
            }
        }
    }
}

/// A ceiling in its reflected ceiling plan: its outline and its openings', the holes shafts cut in
/// it, and with a grid, its tiles: lines through its middle, a tile apart, stopping at the holes.
pub(super) fn ceiling(d: &mut Drawing, m: &Model, id: Id, c: &Ceiling, no_fill: bool) {
    let slabs = m.ceiling_slabs(c);
    // Its bottom layer's surface pattern, or the view's foreground and background.
    let material = m.type_layers("ceiling", &c.type_name).last().and_then(|l| m.materials.get(&l.material));
    // The holes the voids of what is on its faces cut it with, where they are just over its underside (T16b).
    let cut_by = slab_holes(m, id, crate::hosting::FaceRole::Bottom);
    if !no_fill {
        for (face, rise) in &slabs {
            for piece in less_holes(m.less_shafts(face, *rise).0, &cut_by) {
                let replaced = override_patterns(d, m, std::slice::from_ref(&piece), false, (P2(0.0, 0.0), 0.0));
                if !replaced && let Some(x) = material {
                    material_surface(d, m, x, &piece, INK, (P2(0.0, 0.0), 0.0));
                }
            }
        }
    }
    for ring in std::iter::once(&c.boundary).chain(&c.openings).chain(&cut_by) {
        d.line(ring, BY_CATEGORY, INK, true);
    }
    holes(d, m, &slabs);
    if no_fill || pattern_style(d, false).is_some_and(|s| s.foreground.is_some()) {
        return;
    }
    let (Some(t), Some((lo, hi))) = (m.types.ceiling.get(&c.type_name), bounds(&c.boundary)) else { return };
    // ponytail: tiles square to the axes; a ceiling's own grid angle when rooms turn.
    if t.grid <= 0.0 || (hi.0 - lo.0).max(hi.1 - lo.1) / t.grid > 2000.0 {
        return;
    }
    let pieces: Vec<Vec<P2>> = slabs.iter().flat_map(|(face, rise)| less_holes(m.less_shafts(face, *rise).0, &cut_by)).collect();
    let mid = (lo + hi) * 0.5;
    for (u, across, (a, b)) in
        [(P2(0.0, 1.0), P2(1.0, 0.0), (lo.0 - mid.0, hi.0 - mid.0)), (P2(1.0, 0.0), P2(0.0, 1.0), (lo.1 - mid.1, hi.1 - mid.1))]
    {
        let n = ((a / t.grid).ceil() as i64, (b / t.grid).floor() as i64);
        for k in n.0..=n.1 {
            // A micron off the grid: a line along an edge between two pieces (where a hole cuts the
            // ceiling up) pairs with neither and would vanish.
            let from = mid + across * (k as f64 * t.grid + 1e-3) - u * (hi - lo).length();
            for piece in &pieces {
                for (s0, s1) in view3d::crossings(piece, from, u) {
                    d.line(&[from + u * s0, from + u * s1], Pen::PROJECTION, INK, false);
                }
            }
        }
    }
}

/// The corners of the box around `ring`.
pub(super) fn bounds(ring: &[P2]) -> Option<(P2, P2)> {
    let first = *ring.first()?;
    Some(ring.iter().fold((first, first), |(lo, hi), p| (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1)))))
}

/// The part of the segment from `p` to `q` inside the box from `lo` to `hi` (Liang-Barsky); its
/// ends as they were where they're inside.
pub(crate) fn clip(p: P2, q: P2, lo: P2, hi: P2) -> Option<(P2, P2)> {
    let d = q - p;
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (pk, qk) in [(-d.0, p.0 - lo.0), (d.0, hi.0 - p.0), (-d.1, p.1 - lo.1), (d.1, hi.1 - p.1)] {
        if pk == 0.0 {
            if qk < 0.0 {
                return None;
            }
        } else if pk < 0.0 {
            t0 = t0.max(qk / pk);
        } else {
            t1 = t1.min(qk / pk);
        }
    }
    (t0 <= t1).then(|| (if t0 > 0.0 { p + d * t0 } else { p }, if t1 < 1.0 { p + d * t1 } else { q }))
}

/// Whether the segment from `p` to `q` passes through the box from `lo` to `hi`.
pub(super) fn clips(p: (f32, f32), q: (f32, f32), lo: (f32, f32), hi: (f32, f32)) -> bool {
    let mm = |p: (f32, f32)| P2(f64::from(p.0), f64::from(p.1));
    clip(mm(p), mm(q), mm(lo), mm(hi)).is_some()
}

/// The part of a ring inside the box from `lo` to `hi`, side by side (Sutherland-Hodgman): exact
/// for the convex rings plans fill.
pub(super) fn clip_ring(ring: &[(f32, f32)], lo: (f32, f32), hi: (f32, f32)) -> Vec<(f32, f32)> {
    let mut pts = ring.to_vec();
    // Each side of the box: which coordinate, where, and whether inside lies above it.
    for (x, bound, above) in [(true, lo.0, true), (true, hi.0, false), (false, lo.1, true), (false, hi.1, false)] {
        let at = |p: (f32, f32)| if x { p.0 } else { p.1 };
        let inside = |p: (f32, f32)| if above { at(p) >= bound } else { at(p) <= bound };
        let cross = |a: (f32, f32), b: (f32, f32)| {
            let t = (bound - at(a)) / (at(b) - at(a));
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let n = pts.len();
        let mut kept = Vec::with_capacity(n + 4);
        for i in 0..n {
            let (a, b) = (pts[(i + n - 1) % n], pts[i]);
            match (inside(a), inside(b)) {
                (true, true) => kept.push(b),
                (true, false) => kept.push(cross(a, b)),
                (false, true) => kept.extend([cross(a, b), b]),
                (false, false) => {}
            }
        }
        pts = kept;
    }
    pts
}

/// A view fitting `pts` into the image, leaving the margin free: see [`fit_by`].
pub(super) fn fit(pts: &[P2], width: u32, height: u32, n: f64) -> View {
    let lo = pts.iter().fold(P2(f64::MAX, f64::MAX), |a, p| P2(a.0.min(p.0), a.1.min(p.1)));
    let hi = pts.iter().fold(P2(f64::MIN, f64::MIN), |a, p| P2(a.0.max(p.0), a.1.max(p.1)));
    let (lo, hi) = if pts.is_empty() { (P2(-5000.0, -5000.0), P2(5000.0, 5000.0)) } else { (lo, hi) };
    fit_by(|_| [lo, hi], width, height, n)
}

/// A view fitting what `extent` says is shown at a scale (px per mm) into the image, leaving the margin free: `MARGIN` px
/// round it, and as many times that as the annotation of a view at 1 : `n` is bigger than on screen ([`annotation_of`]), which
/// would otherwise outgrow it. The annotation's size and so the margin follow the scale the view comes out at, so that is
/// found by halving: the largest scale at which the view and its margin fit.
pub(super) fn fit_by(extent: impl Fn(f64) -> [P2; 2], width: u32, height: u32, n: f64) -> View {
    let fits = |scale: f64| {
        let [lo, hi] = extent(scale);
        let room = |px: u32| (f64::from(px) - 2.0 * MARGIN * f64::from(annotation_of(n, scale)).max(1.0)).max(1.0);
        (hi.0 - lo.0).max(1000.0) * scale <= room(width) && (hi.1 - lo.1).max(1000.0) * scale <= room(height)
    };
    // A view is at least a metre across, so no scale is past a pixel to the mm of the image's smaller side.
    let (mut fits_at, mut too_big) = (0.0, f64::from(width.min(height).max(1)) / 1000.0);
    for _ in 0..48 {
        let mid = (fits_at + too_big) / 2.0;
        *(if fits(mid) { &mut fits_at } else { &mut too_big }) = mid;
    }
    let [lo, hi] = extent(fits_at);
    View { angle: 0.0, scale: fits_at, cx: (lo.0 + hi.0) / 2.0, cy: (lo.1 + hi.1) / 2.0, width, height }
}

/// A slab's cut piece in a section as its four corners, `[a0, b0, b1, a1]`: its bottom from left to right, then its top from
/// right to left, as an uncut slab's comes. One a void cut (a mesh's slice, its points in any order, with points along its
/// edges) is taken to its corners when it has two upright sides; a recess's or any other shape has none, and its layers are
/// not drawn.
pub(super) fn quad(r: &[P2]) -> Option<[P2; 4]> {
    if let &[a0, b0, b1, a1] = r
        && a0.0 < b0.0
        && (a0.0 - a1.0).abs() < 1e-6
        && (b0.0 - b1.0).abs() < 1e-6
    {
        return Some([a0, b0, b1, a1]);
    }
    let n = r.len();
    let corners: Vec<P2> = (0..n)
        .filter(|&i| {
            let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
            (b - a).cross(c - b).abs() > 1e-6 * (b - a).length().max(1.0) * (c - b).length().max(1.0)
        })
        .map(|i| r[i])
        .collect();
    // As it was before any void: four points in the order an uncut slab's come.
    let as_given = || if let &[a0, b0, b1, a1] = r { Some([a0, b0, b1, a1]) } else { None };
    let &[_, _, _, _] = corners.as_slice() else { return as_given() };
    let mut by_x = corners;
    by_x.sort_by(|p, q| p.0.total_cmp(&q.0));
    let (l, h) = (by_x[0..2].to_vec(), by_x[2..4].to_vec());
    if (l[0].0 - l[1].0).abs() > 1e-3 || (h[0].0 - h[1].0).abs() > 1e-3 || h[0].0 - l[0].0 < 1e-6 {
        return as_given();
    }
    let low = |v: &[P2]| if v[0].1 < v[1].1 { (v[0], v[1]) } else { (v[1], v[0]) };
    let ((a0, a1), (b0, b1)) = (low(&l), low(&h));
    Some([a0, b0, b1, a1])
}

/// Where the cut plane at height `cut` passes through `voids` in a wall along `axis` with faces `ext` and `int` off it: the
/// wall cleared there, inside its faces (and `past` beyond them, where the outlines' outer halves are), so a void deeper than
/// the wall clears no more than the wall; its edges across the wall, the jambs.
pub(super) fn wall_voids(
    d: &mut Drawing,
    axis: &Axis,
    (ext, int): (f64, f64),
    past: f64,
    voids: &[Vec<[view3d::P3; 3]>],
    cut: f64,
    paint_gap: bool,
) {
    let off = |q: P2| axis.project(q).1;
    for ring in voids.iter().flat_map(|v| view3d::level_slice(v, cut)) {
        if paint_gap {
            let clear = void_gap(axis, (ext, int), past, &ring);
            if clear.len() >= 3 {
                d.fill(&[clear], PAPER);
            }
        }
        let inside = void_gap(axis, (ext, int), 0.0, &ring);
        // An edge along a face is the face's; one across the wall, from face to face, is a jamb (F10: a ring whose jambs
        // ran straight from one face to the other lost them).
        let on = |q: P2, face: f64| (off(q) - face).abs() < 1e-6;
        for (a, b) in geom::ring_edges(&inside) {
            let along = (on(a, ext) && on(b, ext)) || (on(a, int) && on(b, int));
            if inside.len() >= 3 && !along {
                d.line(&[a, b], Pen::HEAVY, INK, false);
            }
        }
    }
}

/// What covers a point besides the cut, for [`below_cut`], and the edges where that cover starts and stops.
pub(super) type Cover<'a> = (&'a dyn Fn(P2) -> bool, &'a [(P2, P2)]);

/// The most triangles [`below_cut`] looks at in all: past them, each form's outline stands for what is below the cut.
pub(super) const MAX_BELOW: usize = 600;

/// What `pieces` (each with a part below height `cut`) show below it, seen from above (F10b): for each, the edges of what it
/// covers in plan below the cut (its triangles clipped there and laid flat), but where the cut (`cut_rings`, and what `over`
/// says covers a point: the wall cut round the opening) or the part below the cut of a piece reaching higher covers both
/// sides of it. An edge is the shadow's where one side of it is in the
/// shadow and the other not, so the triangles a cut leaves split along a face draw nothing between them.
pub(super) fn below_cut(pieces: &[&crate::family::Piece], cut_rings: &[Vec<P2>], (over, over_edges): Cover, cut: f64) -> Vec<(P2, P2)> {
    let shadows: Vec<(Vec<[P2; 3]>, f64)> = pieces
        .iter()
        .map(|p| {
            let tris = below_tris(&p.tris, cut);
            let top = tris.iter().flatten().map(|q| q[2]).fold(f64::NEG_INFINITY, f64::max);
            let flat = tris.iter().map(|t| t.map(|q| P2(q[0], q[1]))).filter(|t| (t[1] - t[0]).cross(t[2] - t[0]).abs() > 1e-6).collect();
            (flat, top)
        })
        .collect();
    let mut out = Vec::new();
    if shadows.iter().map(|(t, _)| t.len()).sum::<usize>() > MAX_BELOW {
        // Too many to sort out: each one's outline, as a component's is drawn.
        for p in pieces {
            out.extend(geom::ring_edges(&p.outline));
        }
        return out;
    }
    let inside = |tris: &[[P2; 3]], q: P2| {
        tris.iter().any(|t| {
            let (d0, d1, d2) = ((t[1] - t[0]).cross(q - t[0]), (t[2] - t[1]).cross(q - t[1]), (t[0] - t[2]).cross(q - t[2]));
            (d0 > 0.0 && d1 > 0.0 && d2 > 0.0) || (d0 < 0.0 && d1 < 0.0 && d2 < 0.0)
        })
    };
    let mut seen: std::collections::HashSet<[i64; 4]> = std::collections::HashSet::new();
    // What an edge is split at, where it meets or crosses one: every piece's edges, the cut's and what `over` covers from.
    let splits: Vec<(P2, P2)> = shadows
        .iter()
        .flat_map(|(t, _)| t.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]))
        .chain(cut_rings.iter().flat_map(|r| geom::ring_edges(r)))
        .chain(over_edges.iter().copied())
        .collect();
    for (i, (tris, top)) in shadows.iter().enumerate() {
        let covered = |q: P2| {
            over(q)
                || cut_rings.iter().any(|r| r.len() >= 3 && geom::contains(r, q))
                || shadows.iter().enumerate().any(|(j, (other, t))| j != i && *t > top + 1e-6 && inside(other, q))
        };
        let edges: Vec<(P2, P2)> = tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).collect();
        for &(a, b) in &edges {
            let len = a.dist(b);
            if len < 1e-6 {
                continue;
            }
            let u = (b - a) * (1.0 / len);
            // Split where another edge meets it or crosses it, so each piece of it is the shadow's edge or not along it.
            let mut at = vec![0.0, len];
            for &(c, e) in &splits {
                for q in [c, e] {
                    let s = (q - a).dot(u);
                    if s > 1e-6 && s < len - 1e-6 && (q - a).cross(u).abs() < 1e-6 {
                        at.push(s);
                    }
                }
                let v = e - c;
                let den = u.cross(v);
                if den.abs() > 1e-12 {
                    let s = (c - a).cross(v) / den;
                    let r = (c - a).cross(u) / den;
                    if s > 1e-6 && s < len - 1e-6 && (-1e-9..=1.0 + 1e-9).contains(&r) {
                        at.push(s);
                    }
                }
            }
            at.sort_by(f64::total_cmp);
            at.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
            let n = u.perp() * 0.05;
            for w in at.windows(2) {
                let (p, q) = (a + u * w[0], a + u * w[1]);
                let mid = (p + q) * 0.5;
                let (left, right) = (mid + n, mid - n);
                // Not the shadow's edge, covered on both sides, or where the cut's line is drawn already.
                let on_cut = cut_rings.iter().any(|r| geom::ring_edges(r).any(|(c, e)| geom::dist_to_segment(mid, c, e) < 0.1));
                if inside(tris, left) == inside(tris, right) || (covered(left) && covered(right)) || on_cut {
                    continue;
                }
                let key = |x: P2| [(x.0 * 1e3).round() as i64, (x.1 * 1e3).round() as i64];
                let (kp, kq) = (key(p), key(q));
                let k = if kp < kq { [kp[0], kp[1], kq[0], kq[1]] } else { [kq[0], kq[1], kp[0], kp[1]] };
                if seen.insert(k) {
                    out.push((p, q));
                }
            }
        }
    }
    out
}

/// The part of the triangles `tris` below height `cut`: each clipped there, cut into triangles again.
pub(super) fn below_tris(tris: &[[view3d::P3; 3]], cut: f64) -> Vec<[view3d::P3; 3]> {
    let mut out = Vec::new();
    for t in tris {
        let mut poly: Vec<view3d::P3> = Vec::with_capacity(4);
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a[2] <= cut {
                poly.push(a);
            }
            if (a[2] < cut) != (b[2] < cut) && (a[2] - b[2]).abs() > 1e-12 {
                let s = (cut - a[2]) / (b[2] - a[2]);
                poly.push(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * s));
            }
        }
        for k in 1..poly.len().saturating_sub(1) {
            out.push([poly[0], poly[k], poly[k + 1]]);
        }
    }
    out
}

pub(super) fn void_gap(axis: &Axis, (ext, int): (f64, f64), past: f64, ring: &[P2]) -> Vec<P2> {
    let off = |q: P2| axis.project(q).1;
    geom::clip(&geom::clip(ring, |q| ext + past - off(q)), |q| off(q) - (int - past))
}

/// Clear a little past the faces, where the outlines' outer halves are; along an arc, an arc.
pub(super) fn opening_gap(axis: &Axis, (s0, s1): (f64, f64), (ext, int): (f64, f64), past: f64) -> Vec<P2> {
    axis.points(s0, s1, int - past).into_iter().chain(axis.points(s1, s0, ext + past)).collect()
}

/// The gaps that must be cut out of their host's ink instead of painted over paper.
pub(super) fn outline_gaps(
    m: &Model,
    elements: &[(Id, &Element)],
    look: &Look,
    cut: f64,
    past: f64,
) -> std::collections::BTreeMap<Id, Vec<Vec<P2>>> {
    let mut gaps = std::collections::BTreeMap::<Id, Vec<Vec<P2>>>::new();
    for &(id, e) in elements {
        let (host, wall, voids) = match e {
            Element::Door(o) | Element::Window(o) => {
                let Some(host) = m.elements.id(o.host).filter(|id| look.no_fill(*id, true)) else { continue };
                let Some(w) = m.wall(o.host).filter(|w| m.spans(w, cut)) else { continue };
                let Some(h) = m.opening_hole(e, cut) else { continue };
                let voids = if o.family.is_some() { m.opening_voids(e) } else { Vec::new() };
                if voids.is_empty() {
                    let gap = opening_gap(&Axis::of(w), (h.s0, h.s1), walls::faces_at(m, w, Some(cut)), past);
                    gaps.entry(host).or_default().extend(walls::convex_pieces(&gap));
                }
                (host, w, voids)
            }
            Element::Wall(w) if look.no_fill(id, true) && look.shows(id) && m.spans(w, cut) => {
                (id, w, m.hosted_voids(id).into_iter().flat_map(|(_, voids)| voids).collect())
            }
            _ => continue,
        };
        let axis = Axis::of(wall);
        let faces = walls::faces_at(m, wall, Some(cut));
        for ring in voids.iter().flat_map(|v| view3d::level_slice(v, cut)) {
            gaps.entry(host).or_default().extend(walls::convex_pieces(&void_gap(&axis, faces, past, &ring)));
        }
    }
    gaps
}

/// A door or window the cut plane at height `cut` passes through: a gap in the wall, jambs, and
/// a leaf with its swing, or glass.
#[allow(clippy::too_many_arguments)]
pub(super) fn opening(
    d: &mut Drawing,
    m: &Model,
    e: &Element,
    o: &Opening,
    w: &Wall,
    cut: f64,
    shown: bool,
    hides: &dyn Fn(&str) -> bool,
    paint_gap: bool,
) {
    let Some(h) = m.opening_hole(e, cut) else { return };
    // A slanted wall's faces where the plane cuts it.
    let (axis, (ext, int)) = (Axis::of(w), walls::faces_at(m, w, Some(cut)));
    let (s0, s1) = (h.s0, h.s1);
    let past = 3.0 / d.view.scale;
    // The opening is the wall's: a hidden door or window leaves it, outlined, owned by no one.
    let owner = d.owner;
    if !shown {
        d.own(None);
    }
    // Of a family whose voids cut the wall: where the cut plane passes through them, inside the wall's faces (a void deeper
    // than the wall clears no more than the wall), its edges across the wall the jambs.
    let voids = if o.family.is_some() { m.opening_voids(e) } else { Vec::new() };
    if voids.is_empty() {
        if paint_gap {
            d.fill(&[opening_gap(&axis, (s0, s1), (ext, int), past)], PAPER);
        }
        for s in [s0, s1] {
            d.line(&[axis.at(s, int), axis.at(s, ext)], Pen::HEAVY, INK, false);
        }
    } else {
        wall_voids(d, &axis, (ext, int), past, &voids, cut, paint_gap);
    }
    d.own(owner);
    if !shown {
        return;
    }
    // Of a family: the forms the cut plane passes through, outlined, and the lines of its symbols (a door's swing). A form
    // with Visibility Settings is drawn where they say (F8); one without, as before, at Medium and Fine.
    if o.family.is_some() {
        let detail = d.detail;
        let drawn = |p: &crate::family::Piece| match p.vis {
            Some(v) => v.in_plan(detail, true),
            None => detail != Detail::Coarse,
        };
        // Where it is cut, as the plane cuts it (F10: a frame extruded across the wall is cut as its two jambs, not
        // outlined whole); its outline where the cut finds no ring.
        let pieces = m.opening_pieces(e);
        let mut cut_rings: Vec<Vec<P2>> = Vec::new();
        for piece in pieces.iter().filter(|p| p.bottom <= cut && cut < p.top && drawn(p)) {
            let rings = view3d::level_slice(&piece.tris, cut);
            if rings.is_empty() {
                d.line(&piece.outline, BY_CATEGORY, INK, true);
                cut_rings.push(piece.outline.clone());
            }
            for ring in rings {
                d.line(&ring, BY_CATEGORY, INK, true);
                cut_rings.push(ring);
            }
        }
        d.part(Part::Projection);
        // What lies below the cut plane (F10b: a sill member, the frame's lower rail between its jambs), seen from it in
        // projection, as walls below the cut are: each form's outline there, but where the cut or a higher form covers it.
        // Nothing above the cut is drawn.
        let seen = |p: &crate::family::Piece| match p.vis {
            Some(v) => v.in_plan(detail, p.bottom <= cut && cut < p.top),
            None => detail != Detail::Coarse,
        };
        let below: Vec<&crate::family::Piece> = pieces.iter().filter(|p| p.bottom < cut - 1e-6 && seen(p)).collect();
        // The wall cut round the opening covers what lies under it: within its faces, but where the opening clears it.
        let void_rings: Vec<Vec<P2>> = voids.iter().flat_map(|v| view3d::level_slice(v, cut)).collect();
        let (lo, hi) = (ext.min(int), ext.max(int));
        let wall_covers = |q: P2| {
            let (s, off) = axis.project(q);
            let cleared = if voids.is_empty() { s0 < s && s < s1 } else { void_rings.iter().any(|r| r.len() >= 3 && geom::contains(r, q)) };
            lo < off && off < hi && !cleared
        };
        // Where the wall's cover starts and stops: its faces, and the opening's sides or its voids' slices.
        let mut edges: Vec<(P2, P2)> = Vec::new();
        for off in [ext, int] {
            let face = axis.points(0.0, axis.length(), off);
            edges.extend(face.windows(2).map(|w| (w[0], w[1])));
        }
        if voids.is_empty() {
            edges.extend([s0, s1].map(|s| (axis.at(s, int), axis.at(s, ext))));
        } else {
            edges.extend(void_rings.iter().flat_map(|r| geom::ring_edges(r)));
        }
        for (a, b) in below_cut(&below, &cut_rings, (&wall_covers, &edges), cut) {
            d.line(&[a, b], BY_CATEGORY, INK, false);
        }
        // Each in its subcategory, which the view may hide (Doors > Opening: the swing) or draw its own way.
        for (mark, sub) in m.opening_marks_in(e, detail) {
            if sub.is_some_and(hides) {
                continue;
            }
            d.sub(sub);
            marks(d, std::slice::from_ref(&mark));
        }
        d.sub(None);
        d.part(Part::Cut);
        return;
    }
    if d.detail == Detail::Coarse {
        return;
    }
    if matches!(e, Element::Door(_)) {
        if m.opening_type(e).and_then(|t| t.operation).is_some_and(crate::model::Operation::industrial) {
            // Identical panel footprints are drawn once, cut in preference to seen or overhead equipment.
            let mut outlines: Vec<(Vec<P2>, u8)> = Vec::new();
            for piece in m.opening_pieces(e) {
                let how = if piece.bottom <= cut && cut < piece.top {
                    0
                } else if piece.top <= cut {
                    1
                } else {
                    2
                };
                if let Some((_, previous)) = outlines.iter_mut().find(|(ring, _)| *ring == piece.outline) {
                    *previous = (*previous).min(how);
                } else {
                    outlines.push((piece.outline, how));
                }
            }
            for (ring, how) in outlines {
                if how > 0 {
                    d.part(Part::Projection);
                }
                if how == 2 {
                    d.dashed(&ring, BY_CATEGORY, INK, true);
                } else {
                    d.line(&ring, BY_CATEGORY, INK, true);
                }
                d.part(Part::Cut);
            }
            return;
        }
        // Swinging to the wall's left (its exterior side), or flipped, its right; hung on the jamb
        // toward its start, or flipped, its end.
        let side = if o.flip_facing { int } else { ext };
        let (hinge, free) = if o.flip_hand { (s1, s0) } else { (s0, s1) };
        let pivot = axis.at(hinge, side);
        let out = axis.tangent(hinge).perp() * if o.flip_facing { -1.0 } else { 1.0 };
        let shut = axis.at(free, side);
        let open = pivot + out * pivot.dist(shut);
        // The leaf open and what it sweeps: Doors > Opening, as a family door's swing.
        if !hides("dooropening") {
            d.sub(Some("dooropening"));
            d.line(&[pivot, open], BY_CATEGORY, INK, false);
            // What the leaf sweeps is seen, not cut.
            d.part(Part::Projection);
            d.line(&arc(pivot, open, shut, 24), BY_CATEGORY, INK, false);
            d.part(Part::Cut);
            d.sub(None);
        }
    } else {
        for across in [int, (ext + int) / 2.0, ext] {
            d.line(&axis.points(s0, s1, across), Pen::PROJECTION, INK, false);
        }
    }
}

use crate::model::PlanPart as Shown;

/// How a storey of a stair is drawn in a plan: what is under the break mark and what is over it, whether the mark is
/// drawn, the dashes of a full line (none: unbroken) and of a hidden one, and the fill of what is in full lines.
pub(super) struct StairLook<'a> {
    pub(super) below: Shown,
    pub(super) above: Shown,
    pub(super) mark: bool,
    pub(super) full: Option<&'a crate::lines::LineStyle>,
    pub(super) hidden: Option<&'a crate::lines::LineStyle>,
    pub(super) fill: Option<&'a crate::fills::FillPattern>,
    /// Whether its treads are numbered.
    pub(super) numbers: bool,
    /// What the view does with each of its parts.
    pub(super) subs: &'a StairSubs,
}

/// What a view does with a stair's subcategories ([`crate::graphics::STAIR_SUBS`]): each hidden, or drawn as its override
/// says; and how stairs show in its plan, where it sets that over their types.
#[derive(Default)]
pub(crate) struct StairSubs {
    pub(super) hidden: [bool; 9],
    pub(super) paint: [Option<crate::graphics::Override>; 9],
    pub(super) ways: Option<crate::model::PlanShows>,
    /// Which of a railing's parts' subcategories ([`crate::graphics::RAILING_SUBS`]) it hides.
    pub(super) railing: [bool; 4],
    pub(super) fade: crate::graphics::Fade,
}

impl StairSubs {
    /// As view `key` has them.
    pub(crate) fn of(m: &Model, key: impl Key) -> StairSubs {
        let fade = crate::graphics::Fade::of(m);
        let Some(own) = crate::graphics::graphics_of(m, key) else { return StairSubs { fade, ..StairSubs::default() } };
        let g = own.resolved(m);
        let mut out = StairSubs { ways: g.stairs, fade, ..StairSubs::default() };
        for (i, sub) in crate::graphics::STAIR_SUBS.iter().enumerate() {
            out.hidden[i] = g.hides(sub);
            out.paint[i] = g.categories.get(*sub).filter(|o| !o.projection.is_empty() || o.halftone).cloned();
        }
        out.railing = crate::graphics::RAILING_SUBS.map(|sub| g.hides(sub));
        out
    }

    /// Whether part `p` is hidden.
    pub(super) fn hides(&self, p: crate::graphics::StairPart) -> bool {
        self.hidden.get(p as usize).copied().unwrap_or(false)
    }

    /// What was drawn from primitive `from` on, as part `p`'s override says: its colour, weight and dashes, halftone.
    pub(super) fn dress(&self, d: &mut Drawing, p: crate::graphics::StairPart, from: usize) {
        let Some(Some(o)) = self.paint.get(p as usize) else { return };
        let style = &o.projection;
        let paper = d.paper();
        for i in from..d.prims.len() {
            if let Some(prim) = d.prims.get_mut(i) {
                match prim {
                    Prim::Line { color, dash, .. } => {
                        if let Some([r, g, b]) = style.color {
                            *color = Rgb(r, g, b);
                        }
                        if let Some(k) = style.dash {
                            *dash = k.pattern(paper);
                        }
                        if o.halftone {
                            *color = self.fade.apply(*color);
                        }
                    }
                    Prim::Fill { color, .. } => {
                        if let Some([r, g, b]) = style.color {
                            *color = Rgb(r, g, b);
                        }
                        if o.halftone {
                            *color = self.fade.apply(*color);
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(w), Some(pen)) = (style.weight, d.pens.get_mut(i)) {
                *pen = Some(w);
            }
        }
    }
}

/// A stair in the plan of `level`, as its type says it shows there (a stair of no type as stairs always did). On its
/// own level: its risers up to the cut plane in full lines, a break mark across the run there, the rest hidden, and
/// its walk line marked UP. On the level it climbs to: all of it, the walk line marked DN. On the level below it:
/// nothing, unless its type shows it there. On a level a multistorey stair passes, both the storey that climbs from it
/// and the one that comes up to it from below.
pub(super) fn stair(d: &mut Drawing, m: &Model, st: &Stair, level: impl Key, subs: &StairSubs, no_fill: bool) {
    use crate::graphics::StairPart as P;
    let level = m.guid(level);
    let storeys = stairs::storeys(m, st);
    let kind = m.types.stair.get(&st.type_name);
    let ways = subs.ways.unwrap_or_else(|| kind.map(|t| t.plan).unwrap_or_default());
    let here = storeys.iter().position(|(on, _)| *on == level);
    // The storey that ends on this level, seen from above; the one that stands on it; and the one over it, standing
    // on the level above.
    let under = match here {
        Some(i) => i.checked_sub(1).and_then(|j| storeys.get(j)),
        None if st.top_level == Some(level) => storeys.last(),
        None => None,
    };
    let over = here.and_then(|i| storeys.get(i));
    let overhead = m.level_above(level).and_then(|up| storeys.iter().find(|(on, _)| *on == up));
    if under.is_none() && over.is_none() && overhead.is_none() {
        return;
    }
    // The plane's height over the floor of its own level: where every storey's break mark is.
    let high = m.shown_range(level).cut - m.elevation(level);
    // A type's line style, else the project's style of that name in its language or in English.
    let style = |name: Option<&String>, usual: &str| {
        name.and_then(|n| m.line_styles.get(n)).or_else(|| m.line_styles.get(m.language.word(usual))).or_else(|| m.line_styles.get(usual))
    };
    let look = |way: crate::model::PlanShow| {
        let (below, above, mark) = way.look()?;
        Some(StairLook {
            below,
            above,
            mark,
            full: kind.and_then(|t| style(Some(&t.line_visible), crate::lines::MEDIUM)),
            hidden: style(kind.map(|t| &t.line_hidden), crate::lines::HIDDEN),
            fill: kind.filter(|_| !no_fill).and_then(|t| m.fill_patterns.get(&t.fill)),
            numbers: kind.is_some_and(|t| t.numbers),
            subs,
        })
    };
    let floor = |l: &stairs::Layout| l.walk.first().map_or(0.0, |w| w.1);
    if let Some(look) = overhead.and_then(|_| look(ways.below))
        && let Some((_, l)) = overhead
    {
        flights(d, m, st, l, floor(l) + high, &look);
    }
    let seen = under.and_then(|_| look(ways.above));
    if let (Some(look), Some((_, l))) = (&seen, under) {
        flights(d, m, st, l, floor(l) + high, look);
    }
    let mut up = over.and_then(|_| look(ways.same));
    // Where the storey below is drawn, what is hidden over the mark is under it: left out.
    if let (Some(look), true) = (&mut up, seen.is_some())
        && look.above == Shown::Hidden
    {
        look.above = Shown::Out;
    }
    if let (Some(look), Some((_, l))) = (&up, over) {
        flights(d, m, st, l, floor(l) + high, look);
    }
    if subs.hides(P::Path) {
        return;
    }
    let from = d.prims.len();
    let marks = kind.map_or((crate::model::ArrowHead::default(), crate::model::WalkStart::default()), |t| (t.arrow, t.walk_start));
    let rounded = kind.is_some_and(|t| t.walk_rounded);
    let walk_marked = |d: &mut Drawing, m: &Model, line: &[(P2, f64)], up: bool, marks| {
        if rounded {
            walk_marked(d, m, &round_corners(line, kind.map_or(0.0, |_| st.width / 2.0)), up, marks)
        } else {
            walk_marked(d, m, line, up, marks)
        }
    };
    match (over.filter(|_| up.is_some()), under.filter(|_| seen.is_some())) {
        (Some((_, l)), None) => walk_marked(d, m, &l.walk, true, marks),
        (None, Some((_, l))) => walk_marked(d, m, &l.walk, false, marks),
        // Up to the break mark; and down from the far end to it, along the storey below.
        (Some((_, l)), Some((_, below))) => {
            let (foot, top) = (floor(l), l.walk.last().map_or(0.0, |w| w.1));
            let share = if top > foot { (high / (top - foot)).clamp(0.0, 1.0) } else { 1.0 };
            walk_marked(d, m, &part(&l.walk, 0.0, share), true, marks);
            walk_marked(d, m, &part(&below.walk, share, 1.0), false, marks);
        }
        (None, None) => {}
    }
    subs.dress(d, P::Path, from);
}

/// `line` with each corner it turns rounded off, `r` from it at most along each side (half a side at most).
pub(super) fn round_corners(line: &[(P2, f64)], r: f64) -> Vec<(P2, f64)> {
    let mut out: Vec<(P2, f64)> = line.first().copied().into_iter().collect();
    for w in line.windows(3) {
        let &[(a, _), (b, zb), (c, _)] = w else { continue };
        let (u, v) = ((b - a), (c - b));
        if u.length() < 1e-6 || v.length() < 1e-6 || u.unit().dot(v.unit()) > 0.999 {
            out.push((b, zb));
            continue;
        }
        let k = r.min(u.length() / 2.0).min(v.length() / 2.0);
        let (p, q) = (b - u.unit() * k, b + v.unit() * k);
        for i in 0..=8 {
            let t = f64::from(i) / 8.0;
            let pt = p * ((1.0 - t) * (1.0 - t)) + b * (2.0 * t * (1.0 - t)) + q * (t * t);
            out.push((pt, zb));
        }
    }
    if line.len() > 1 {
        out.extend(line.last().copied());
    }
    out
}

/// A stair's walk line with the marks its type gives it: the head at its top, the mark at its foot, and UP or DN.
pub(super) fn walk_marked(
    d: &mut Drawing,
    m: &Model,
    line: &[(P2, f64)],
    up: bool,
    (head, foot): (crate::model::ArrowHead, crate::model::WalkStart),
) {
    use crate::model::{ArrowHead, WalkStart};
    let mut pts: Vec<P2> = line.iter().map(|(p, _)| *p).collect();
    pts.dedup_by(|a, b| a.dist(*b) < 1e-6);
    if !up {
        pts.reverse();
    }
    let (Some(&first), Some(&second), [.., before, last]) = (pts.first(), pts.get(1), pts.as_slice()) else { return };
    let label = m.language.word(if up { msg!("UP") } else { msg!("DN") });
    d.line(&pts, Pen::PROJECTION, INK, false);
    let (a, b) = (d.view.px(*before), d.view.px(*last));
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (x, y) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let (long, wide) = (d.px(10.0), d.px(4.0));
    let (l, r) = ((b.0 - x * long - y * wide, b.1 - y * long + x * wide), (b.0 - x * long + y * wide, b.1 - y * long - x * wide));
    let width = d.width(Pen::PROJECTION);
    match head {
        ArrowHead::Filled => d.push(Prim::Fill { rings: vec![vec![b, l, r]], color: INK }),
        ArrowHead::Open => d.stroke(vec![l, b, r], Pen::PROJECTION, INK, None, false),
        ArrowHead::Hollow => d.stroke(vec![b, l, r], Pen::PROJECTION, INK, None, true),
        ArrowHead::Tick => {
            let (p, q) = ((b.0 - y * wide * 1.5, b.1 + x * wide * 1.5), (b.0 + y * wide * 1.5, b.1 - x * wide * 1.5));
            d.stroke(vec![p, q], Pen::PROJECTION, INK, None, false);
        }
        ArrowHead::None => {}
    }
    let _ = width;
    let s = d.view.px(first);
    let ring = |k: f32| -> Vec<(f32, f32)> {
        (0..16)
            .map(|i| {
                let t = i as f32 / 16.0 * std::f32::consts::TAU;
                (s.0 + k * t.cos(), s.1 + k * t.sin())
            })
            .collect()
    };
    match foot {
        WalkStart::Dot => d.push(Prim::Fill { rings: vec![ring(d.px(2.5))], color: INK }),
        WalkStart::Circle => d.stroke(ring(d.px(3.5)), Pen::PROJECTION, INK, None, true),
        WalkStart::None => {}
    }
    let (a, b) = (d.view.px(first), d.view.px(second));
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (x, y) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    // Before the walk line's start, clear of it however long the word is.
    let back = font::width(label, d.px(9.0)) / 2.0 * x.abs() + d.px(5.0) * y.abs() + d.px(8.0);
    d.text(label, (a.0 - x * back, a.1 - y * back), d.px(9.0), INK);
}

/// The stretch of `line` between two shares of its length, `from` and `to`.
pub(super) fn part(line: &[(P2, f64)], from: f64, to: f64) -> Vec<(P2, f64)> {
    let total: f64 = line.windows(2).map(|w| w.first().zip(w.get(1)).map_or(0.0, |(a, b)| a.0.dist(b.0))).sum();
    let (from, to) = (from * total, to * total);
    let mut out = Vec::new();
    let mut d = 0.0;
    for w in line.windows(2) {
        let &[(a, za), (b, zb)] = w else { continue };
        let len = a.dist(b);
        let at = |x: f64| {
            let f = if len > 0.0 { (x - d) / len } else { 0.0 };
            (a + (b - a) * f, za + (zb - za) * f)
        };
        if d + len >= from && d <= to {
            if out.is_empty() {
                out.push(at(from.max(d)));
            }
            out.push(at(to.min(d + len)));
        }
        d += len;
    }
    out
}

/// The runs and landings of one storey of stair `st`, as `look` draws what is under the plane at height `cut` and what
/// is over it, with a break mark across the run the plane passes through where the look has one.
pub(super) fn flights(d: &mut Drawing, m: &Model, st: &Stair, l: &stairs::Layout, cut: f64, look: &StairLook) {
    use crate::graphics::StairPart as P;
    let subs = look.subs;
    let line = |d: &mut Drawing, a: P2, b: P2, over: bool, part: P| {
        if subs.hides(part) {
            return;
        }
        let (style, dash) = match if over { look.above } else { look.below } {
            Shown::Full => (look.full, None),
            Shown::Hidden => (look.hidden, Some(vec![6.0, 4.0])),
            Shown::Out => return,
        };
        let from = d.prims.len();
        let pts = vec![d.view.px(a), d.view.px(b)];
        match style {
            Some(s) => d.styled(m, s, pts, false),
            None => d.stroke(pts, BY_CATEGORY, INK, dash, false),
        }
        subs.dress(d, part, from);
    };
    // The fill of what is drawn in full lines, under the lines.
    let filled = |d: &mut Drawing, ring: Vec<P2>, over: bool, part: P| {
        if subs.hides(part) {
            return;
        }
        if let (Some(p), Shown::Full) = (look.fill, if over { look.above } else { look.below }) {
            fill_pattern(d, p, std::slice::from_ref(&ring), std::slice::from_ref(&ring), INK, (P2(0.0, 0.0), 0.0));
        }
    };
    let kind = m.types.stair.get(&st.type_name);
    let mark = kind.map_or(crate::model::CutMark::default(), |t| t.cut_mark);
    // Seen from above, a tread's front edge stands out past its riser by its nosing; and a stringer's inner edge runs
    // inside each side.
    let nosing = kind.map_or(0.0, stairs::reach);
    let stringer = kind.and_then(|t| t.side_stringers()).map_or(0.0, |(w, _)| w);
    for run in &l.runs {
        let half = run.width / 2.0;
        let at = |along: f64, across: f64| run.start + run.u * along + run.u.perp() * across;
        let each = if run.risers > 0 { (run.z.1 - run.z.0) / f64::from(run.risers) } else { 0.0 };
        // How deep its treads are: a flight drawn along a path has its own.
        let tread = if run.risers > 1 { run.going() } else { st.tread };
        // Where the plane passes: half a tread past the last riser under it.
        let split = if each > 0.0 && cut.is_finite() {
            ((((cut - run.z.0) / each).floor() + 0.5) * tread).clamp(0.0, run.length)
        } else {
            run.length
        };
        if split > 0.0 {
            filled(d, vec![at(0.0, -half), at(split, -half), at(split, half), at(0.0, half)], false, P::Runs);
        }
        if split < run.length {
            filled(d, vec![at(split, -half), at(run.length, -half), at(run.length, half), at(split, half)], true, P::Runs);
        }
        for k in 0..run.risers {
            let k = f64::from(k);
            let edge = if k > 0.0 { (k * tread - nosing).max(0.0) } else { 0.0 };
            line(d, at(edge, -half + stringer), at(edge, half - stringer), run.z.0 + k * each > cut + 1e-6, P::Runs);
        }
        if stringer > 0.0 && stringer < half {
            for side in [-half + stringer, half - stringer] {
                if split > 0.0 {
                    line(d, at(0.0, side), at(split, side), false, P::Supports);
                }
                if split < run.length {
                    line(d, at(split, side), at(run.length, side), true, P::Supports);
                }
            }
        }
        for side in [-half, half] {
            let part = if stringer > 0.0 { P::Supports } else { P::Runs };
            if split > 0.0 {
                line(d, at(0.0, side), at(split, side), false, part);
            }
            if split < run.length {
                line(d, at(split, side), at(run.length, side), true, part);
            }
        }
        // The break mark: across the run on the slant, as the type draws it.
        if look.mark && cut >= run.z.0 && split < run.length && !subs.hides(P::CutMark) {
            let (a, b) = (at(split - 0.4 * tread, -half), at(split + 0.4 * tread, half));
            let from = d.prims.len();
            cut_mark(d, a, b, run.u * (0.22 * tread), mark);
            subs.dress(d, P::CutMark, from);
        }
    }
    // Where a run climbs onto a landing, its last riser is drawn at the nosing: the landing's edge on the riser is left out.
    let near = |q: P2, a: P2, b: P2| {
        let d = b - a;
        let f = if d.dot(d) > 0.0 { ((q - a).dot(d) / d.dot(d)).clamp(0.0, 1.0) } else { 0.0 };
        q.dist(a + d * f) < 1.0
    };
    let on_riser = |a: P2, b: P2| {
        nosing > 0.0
            && l.runs.iter().filter(|r| r.risers > 1).any(|r| {
                let n = r.u.perp() * (r.width / 2.0);
                near(a, r.end() - n, r.end() + n) && near(b, r.end() - n, r.end() + n)
            })
    };
    // A stringed stair's stringers round its landings, where its type has them: their inner edges.
    let round = kind.filter(|t| t.landing_stringers && !t.monolithic()).and_then(|t| t.side_stringers().or_else(|| t.centre_stringer()));
    for pad in &l.pads {
        let over = pad.z > cut + 1e-6;
        let part = if pad.tread { P::Runs } else { P::Landings };
        filled(d, pad.ring.clone(), over, part);
        for (a, b) in geom::ring_edges(&pad.ring) {
            if !on_riser(a, b) {
                line(d, a, b, over, part);
            }
        }
        if let (Some((w, _)), false) = (round, pad.tread) {
            for ((_, a), (_, b)) in stairs::landing_stringers(l, pad, w) {
                line(d, a, b, over, P::Supports);
            }
        }
    }
    if look.numbers && !subs.hides(P::Numbers) {
        let from = d.prims.len();
        numbers(d, m, st, l, cut, look);
        subs.dress(d, P::Numbers, from);
    }
    if !look.mark {
        return;
    }
    // The plane passing through a winder, a spiral's tread or one drawn by hand: the break mark across the lowest of them
    // over it, square to the walk line there, when no run is cut.
    let in_run = l.runs.iter().any(|run| cut >= run.z.0 && cut < run.z.1);
    let lowest = l.pads.iter().filter(|p| p.tread && p.z > cut + 1e-6).min_by(|a, b| a.z.total_cmp(&b.z));
    let under = l.walk.first().is_some_and(|w| w.1 <= cut);
    if let (false, true, true, Some(pad)) = (in_run, under, cut.is_finite(), lowest) {
        let c = geom::centroid(&pad.ring);
        // The way the stair goes there: along the stretch of the walk line nearest the tread's middle.
        let way = l.walk.windows(2).filter_map(|w| Some((w.first()?.0, w.get(1)?.0))).filter(|(a, b)| a.dist(*b) > 1e-6).min_by(|x, y| {
            let far = |(a, b): &(P2, P2)| ((*a + *b) * 0.5).dist(c);
            far(x).total_cmp(&far(y))
        });
        if let Some((a, b)) = way {
            let u = (b - a).unit();
            let n = u.perp();
            // Where the line across the tread through its middle leaves it, on each side.
            let reach: Vec<f64> = geom::ring_edges(&pad.ring)
                .filter_map(|(p, q)| {
                    let (e, den) = (q - p, n.0 * (q - p).1 - n.1 * (q - p).0);
                    if den.abs() < 1e-9 {
                        return None;
                    }
                    let t = ((p - c).0 * e.1 - (p - c).1 * e.0) / den;
                    let k = ((p - c).0 * n.1 - (p - c).1 * n.0) / den;
                    (-1e-9..=1.0 + 1e-9).contains(&k).then_some(t)
                })
                .collect();
            let (lo, hi) = reach.iter().fold((0.0f64, 0.0f64), |(lo, hi), t| (lo.min(*t), hi.max(*t)));
            if hi - lo > 1.0 && !subs.hides(P::CutMark) {
                let start = d.prims.len();
                cut_mark(d, c + n * lo, c + n * hi, u * (0.2 * st.tread), mark);
                subs.dress(d, P::CutMark, start);
            }
        }
    }
}

/// A stair's break mark from `a` to `b` across it, `jog` the way the stair goes, in the type's style.
pub(super) fn cut_mark(d: &mut Drawing, a: P2, b: P2, jog: P2, style: crate::model::CutMark) {
    use crate::model::CutMark;
    let mid = |f: f64| a + (b - a) * f;
    match style {
        CutMark::Zigzag => d.line(&[a, mid(0.44) + jog, mid(0.56) - jog, b], Pen::PROJECTION, INK, false),
        CutMark::Straight => d.line(&[a, b], Pen::PROJECTION, INK, false),
        CutMark::Double => {
            let k = jog * 0.35;
            d.line(&[a - k, b - k], Pen::PROJECTION, INK, false);
            d.line(&[a + k, b + k], Pen::PROJECTION, INK, false);
        }
        CutMark::Wave => {
            let mut pts = vec![a];
            for i in 0..=16 {
                let f = 0.35 + 0.3 * f64::from(i) / 16.0;
                let w = (std::f64::consts::TAU * (f - 0.35) / 0.3).sin();
                pts.push(mid(f) + jog * (0.6 * w));
            }
            pts.push(b);
            d.line(&pts, Pen::PROJECTION, INK, false);
        }
    }
}

/// Each tread of one storey of a stair numbered from its foot up, the number on the tread's middle a little to the
/// right of the walk line; where the tread is left out, so is its number.
pub(super) fn numbers(d: &mut Drawing, m: &Model, st: &Stair, l: &stairs::Layout, cut: f64, look: &StairLook) {
    let foot = l.walk.first().map_or(0.0, |w| w.1);
    let each = l.runs.iter().find(|r| r.risers > 0).map_or_else(|| m.flight(st).1, |r| (r.z.1 - r.z.0) / f64::from(r.risers));
    if each <= 0.0 {
        return;
    }
    let mut treads: Vec<(P2, f64)> = Vec::new();
    for run in &l.runs {
        let step = if run.risers > 0 { (run.z.1 - run.z.0) / f64::from(run.risers) } else { 0.0 };
        let tread = if run.risers > 1 { run.going() } else { st.tread };
        for k in 1..run.risers {
            let k = f64::from(k);
            treads.push((run.start + run.u * ((k - 0.5) * tread) - run.u.perp() * (run.width / 4.0), run.z.0 + k * step));
        }
    }
    // A winder or a spiral's tread: to the right of the stretch of walk line nearest its middle.
    let aside = |c: P2| {
        let way = l.walk.windows(2).filter_map(|w| Some((w.first()?.0, w.get(1)?.0))).filter(|(a, b)| a.dist(*b) > 1e-6).min_by(|x, y| {
            let far = |(a, b): &(P2, P2)| geom::dist_to_segment(c, *a, *b);
            far(x).total_cmp(&far(y))
        });
        way.map_or(c, |(a, b)| c - (b - a).unit().perp() * (l.width / 4.0))
    };
    treads.extend(l.pads.iter().filter(|p| p.tread).map(|p| (aside(geom::centroid(&p.ring)), p.z)));
    treads.retain(|(_, z)| *z > foot + each / 2.0);
    treads.sort_by(|a, b| a.1.total_cmp(&b.1));
    let size = d.px(7.0);
    for (i, (at, z)) in treads.into_iter().enumerate() {
        let shown = if z > cut + 1e-6 { look.above } else { look.below };
        if shown == Shown::Out {
            continue;
        }
        let label = (i + 1).to_string();
        let p = d.view.px(at);
        d.text(&label, p, size, INK);
    }
}

/// A ramp in the plan of `level`, as its type says it shows there, as a stair's does (a ramp of no type as ramps always
/// were: on its own level, in full under the cut plane and dashed over it, its walk line marked UP; on the level it climbs
/// to, all of it, marked DN). Each flight the plane passes is split there, with the type's break mark across it.
pub(super) fn ramp(d: &mut Drawing, m: &Model, r: &Ramp, level: impl Key, no_fill: bool) -> bool {
    let level = m.guid(level);
    let kind = m.types.ramp.get(&r.type_name);
    let own = r.level == level;
    let topped = r.top_level == Some(level) && !own;
    let under = !own && !topped && m.level_above(level) == Some(r.level);
    let ways = kind.map(|t| t.plan).unwrap_or_default();
    let way = match (own, topped, under) {
        (true, ..) => ways.same,
        (_, true, _) => ways.above,
        (.., true) => ways.below,
        _ => return false,
    };
    // A ramp of no type: under the plane in full and over it hidden, with no break mark; from above, all of it.
    let (below, above, mark) = match (kind, own) {
        (None, true) => (Shown::Full, Shown::Hidden, false),
        (None, false) if topped => (Shown::Full, Shown::Full, false),
        (None, false) => return false,
        // The type says it isn't shown there: that is drawn, as far as the View Range's own say (below) goes.
        (Some(_), _) => match way.look() {
            Some(l) => l,
            None => return true,
        },
    };
    let style = |name: Option<&String>, usual: &str| {
        name.filter(|n| !n.is_empty())
            .and_then(|n| m.line_styles.get(n))
            .or_else(|| m.line_styles.get(m.language.word(usual)))
            .or_else(|| m.line_styles.get(usual))
    };
    let full = kind.and_then(|t| style(Some(&t.line_visible), crate::lines::MEDIUM));
    let hidden = kind.and_then(|t| style(Some(&t.line_hidden), crate::lines::HIDDEN));
    let fill = kind.filter(|_| !no_fill).and_then(|t| m.fill_patterns.get(&t.fill));
    let cut_style = kind.map_or(crate::model::CutMark::default(), |t| t.cut_mark);
    let cut = m.plan_range(level).cut;
    let line = |d: &mut Drawing, pts: &[P2], over: bool| {
        if pts.len() < 2 {
            return;
        }
        let (st, dash) = match if over { above } else { below } {
            Shown::Full => (full, None),
            Shown::Hidden => (hidden, Some(vec![6.0, 4.0])),
            Shown::Out => return,
        };
        let px: Vec<(f32, f32)> = pts.iter().map(|q| d.view.px(*q)).collect();
        match st {
            Some(s) => d.styled(m, s, px, false),
            None => d.stroke(px, BY_CATEGORY, INK, dash, false),
        }
    };
    for p in crate::ramps::pieces(m, r) {
        // The plane passing through a flight: the part under it and the part over it, the mark between.
        let (parts, split) = match p.split(cut) {
            Some((a, b)) => {
                let at = (a.end_cut.first().copied(), a.end_cut.last().copied());
                (vec![a, b], Some(at))
            }
            None => (vec![p], None),
        };
        let n = parts.len();
        for (k, part) in parts.iter().enumerate() {
            let over = (part.z.0 + part.z.1) / 2.0 > cut + 1e-6;
            if let (Some(f), Shown::Full) = (fill, if over { above } else { below }) {
                fill_pattern(d, f, std::slice::from_ref(&part.ring), std::slice::from_ref(&part.ring), INK, (P2(0.0, 0.0), 0.0));
            }
            if part.landing || part.left.len() < 2 {
                for (a, b) in geom::ring_edges(&part.ring) {
                    line(d, &[a, b], over);
                }
                continue;
            }
            line(d, &part.left, over);
            line(d, &part.right, over);
            // Its ends, but not where the plane cuts it: the break mark is there.
            if k == 0 {
                line(d, &part.start_cut, over);
            }
            if k + 1 == n {
                line(d, &part.end_cut, over);
            }
        }
        if let (true, Some((Some(a), Some(b)))) = (mark, split) {
            let way = parts.first().and_then(|x| x.walk.windows(2).last().map(|w| (w[1] - w[0]).unit())).unwrap_or(P2(1.0, 0.0));
            cut_mark(d, a, b, way * 150.0, cut_style);
        }
    }
    if under {
        return true;
    }
    let l = stairs::ramp(m, r);
    match kind {
        Some(t) => {
            let walk = if t.walk_rounded { round_corners(&l.walk, r.width / 2.0) } else { l.walk.clone() };
            walk_marked(d, m, &walk, own, (t.arrow, t.walk_start));
        }
        None => walk(d, m, &l.walk, own),
    }
    true
}

/// A line from `a` to `b`, one pixel wide; dashed, `over`.
pub(super) fn segment(d: &mut Drawing, a: P2, b: P2, over: bool) {
    let pts = vec![d.view.px(a), d.view.px(b)];
    d.stroke(pts, BY_CATEGORY, INK, over.then(|| vec![6.0, 4.0]), false);
}

/// A ramp of neither the plan's level nor ending on it, seen from above where all of it is under the cut plane and its top
/// over the view depth: its runs' and landings' edges, solid. Whether it was drawn.
pub(super) fn ramp_below(d: &mut Drawing, m: &Model, r: &Ramp, range: &PlanRange) -> bool {
    let l = stairs::ramp(m, r);
    let heights = l.runs.iter().flat_map(|run| [run.z.0, run.z.1]).chain(l.pads.iter().map(|p| p.z));
    let (lo, hi) = heights.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
    if !matches!(range.zone(lo, hi), Some(Zone::Projection | Zone::Underlay)) {
        return false;
    }
    let rings = l.runs.iter().map(|run| run.ring()).chain(l.pads.iter().map(|p| p.ring.clone()));
    for ring in rings {
        for (a, b) in geom::ring_edges(&ring) {
            segment(d, a, b, false);
        }
    }
    true
}

/// A railing in the plan of `level`, as its type shows it there (its plan display for the level it stands on, the level
/// above and the level below; a railing of no type as on its own level): what each of its parts covers in plan, its
/// rails by their two sides, those under the cut plane at height `cut` in the type's visible line style and those over it
/// in its hidden one, as the way it is shown says; `far`, a level further down the plan sees, as on the level below.
/// Whether it is one the plan shows by its type (on its level or the next).
#[allow(clippy::too_many_arguments)]
pub(super) fn railing(
    d: &mut Drawing,
    m: &Model,
    rl: &Railing,
    on: Option<Guid>,
    level: Guid,
    cut: f64,
    off: &[bool; 4],
    far: bool,
) -> bool {
    let Some(on) = on else { return false };
    let t = m.types.railing.get(&rl.type_name);
    let ways = t.map(|t| t.plan).unwrap_or_default();
    let way = if on == level {
        ways.same
    } else if m.level_above(on) == Some(level) {
        ways.above
    } else if m.level_above(level) == Some(on) || far {
        ways.below
    } else {
        return false;
    };
    let Some((below, above, _)) = way.look() else { return true };
    let style = |name: Option<&String>, usual: &str| {
        name.and_then(|n| m.line_styles.get(n)).or_else(|| m.line_styles.get(m.language.word(usual))).or_else(|| m.line_styles.get(usual))
    };
    let (full, hidden) = (style(t.map(|t| &t.line_visible), crate::lines::MEDIUM), style(t.map(|t| &t.line_hidden), crate::lines::HIDDEN));
    let draw = |d: &mut Drawing, pts: Vec<P2>, closed: bool, over: bool| {
        let (style, dash) = match if over { above } else { below } {
            Shown::Full => (full, None),
            Shown::Hidden => (hidden, Some(vec![6.0, 4.0])),
            Shown::Out => return,
        };
        let px: Vec<(f32, f32)> = pts.into_iter().map(|q| d.view.px(q)).collect();
        match style {
            Some(s) => d.styled(m, s, px, closed),
            None => d.stroke(px, BY_CATEGORY, INK, dash, closed),
        }
    };
    let mut parts = crate::railings::parts(m, rl);
    // What the view hides of its parts, by their subcategories.
    parts.retain(|p| !off.get(p.at.kind as usize).copied().unwrap_or(false));
    // Posts, balusters and panels first; over the cut plane none of them shows (a railing seen from above is its rails).
    for part in &parts {
        match &part.piece {
            crate::railings::Piece::Prism(ring, bottom, _) => {
                let low = ring.iter().map(|q| bottom.at(*q)).fold(f64::MAX, f64::min);
                if low < cut {
                    draw(d, ring.clone(), true, false);
                }
            }
            crate::railings::Piece::Tube(g) if g.a[2].min(g.b[2]) < cut => draw(d, g.footprint(), true, false),
            _ => {}
        }
    }
    // The rails over them, each stretch filled with the paper's white, hiding what is under it, and its two sides.
    for part in &parts {
        match &part.piece {
            crate::railings::Piece::Prism(..) | crate::railings::Piece::Tube(_) => {}
            crate::railings::Piece::Sweep { path, width, .. } => {
                // Each stretch's two sides, and its ends across.
                let half = width / 2.0;
                let flat: Vec<(P2, f64)> = path.iter().map(|q| (P2(q[0], q[1]), q[2])).collect();
                for w in flat.windows(2) {
                    let (&(a, za), &(b, zb)) = (&w[0], &w[1]);
                    if a.dist(b) < 1e-6 {
                        continue;
                    }
                    let n = (b - a).unit().perp() * half;
                    let over = za.min(zb) >= cut;
                    if !(over && above == Shown::Out) && !(!over && below == Shown::Out) {
                        d.fill(&[vec![a - n, b - n, b + n, a + n]], PAPER);
                    }
                    draw(d, vec![a + n, b + n], false, over);
                    draw(d, vec![a - n, b - n], false, over);
                }
                let ends = [(flat.first(), flat.get(1)), (flat.last(), flat.len().checked_sub(2).and_then(|i| flat.get(i)))];
                for (end, next) in ends {
                    if let (Some(&(a, za)), Some(&(b, _))) = (end, next)
                        && a.dist(b) > 1e-6
                    {
                        let n = (b - a).unit().perp() * half;
                        draw(d, vec![a + n, a - n], false, za >= cut);
                    }
                }
            }
        }
    }
    true
}

/// A stair's or a ramp's walk line, its arrow at the top, marked UP at its foot; from above, the
/// other way, marked DN.
pub(super) fn walk(d: &mut Drawing, m: &Model, line: &[(P2, f64)], up: bool) {
    let mut pts: Vec<P2> = line.iter().map(|(p, _)| *p).collect();
    pts.dedup_by(|a, b| a.dist(*b) < 1e-6);
    if !up {
        pts.reverse();
    }
    let (Some(&first), Some(&second), [.., before, last]) = (pts.first(), pts.get(1), pts.as_slice()) else { return };
    let label = m.language.word(if up { msg!("UP") } else { msg!("DN") });
    d.line(&pts, Pen::PROJECTION, INK, false);
    arrow(d, d.view.px(*before), d.view.px(*last));
    let (a, b) = (d.view.px(first), d.view.px(second));
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (x, y) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    // Before the walk line's start, clear of it however long the word is.
    let back = font::width(label, d.px(9.0)) / 2.0 * x.abs() + d.px(5.0) * y.abs() + d.px(8.0);
    d.text(label, (a.0 - x * back, a.1 - y * back), d.px(9.0), INK);
}

/// An arrowhead at pixel `b`, pointing from `a`; the way it points, on screen.
pub(super) fn arrow(d: &mut Drawing, a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (x, y) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let (long, wide) = (d.px(10.0), d.px(4.0));
    let head = vec![b, (b.0 - x * long - y * wide, b.1 - y * long + x * wide), (b.0 - x * long + y * wide, b.1 - y * long - x * wide)];
    d.push(Prim::Fill { rings: vec![head], color: INK });
    (x, y)
}

/// A roof in the plan of its level: its outline, and where its slopes meet, its ridges, hips and
/// valleys.
// ponytail: openings aren't drawn; a dormer's roof covers its own. Draw them for skylights.
pub(super) fn roof(d: &mut Drawing, m: &Model, id: Id, r: &Roof, no_fill: bool) {
    let faces = m.roof_faces(r).map_or_else(|_| vec![m.roof_outline(r)], |f| f.into_iter().flat_map(|(loops, _)| loops).collect());
    // A shaped one's creases thin, as a shaped floor's are, its outline and courtyards as any roof's.
    let shaped = !r.shape.is_empty();
    for f in faces {
        if !no_fill {
            override_patterns(d, m, std::slice::from_ref(&f), false, (P2(0.0, 0.0), 0.0));
        }
        d.line(&f, BY_CATEGORY, if shaped { FAINT } else { INK }, true);
    }
    if shaped {
        for ring in std::iter::once(&r.boundary).chain(&r.courtyards) {
            d.line(ring, BY_CATEGORY, INK, true);
        }
    }
    // The holes the voids of what is on its faces cut it with, where they are just under its top (T16b).
    for ring in slab_holes(m, id, crate::hosting::FaceRole::Top) {
        d.line(&ring, BY_CATEGORY, INK, true);
    }
}

/// The short arc around `center` from `from` to `to`, as `n` segments.
pub(super) fn arc(center: P2, from: P2, to: P2, n: u32) -> Vec<P2> {
    let (a, b) = (from - center, to - center);
    let start = a.1.atan2(a.0);
    let mut sweep = b.1.atan2(b.0) - start;
    if sweep > PI {
        sweep -= 2.0 * PI;
    } else if sweep < -PI {
        sweep += 2.0 * PI;
    }
    (0..=n)
        .map(|i| {
            let t = start + sweep * f64::from(i) / f64::from(n);
            center + P2(t.cos(), t.sin()) * a.length()
        })
        .collect()
}
