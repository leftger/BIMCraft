#[allow(unused_imports)]
use super::*;

/// The corner a rounded `q` stands for: itself, or the first corner already met within the weld, which a cell's edge may
/// have put next door. `p` is `q` before it was rounded: a corner within a micron of another can land either side of a
/// cell's edge, and the two are one point.
pub(super) fn welded(canon: &mut HashMap<[i64; 3], [i64; 3]>, q: [i64; 3], p: P3) -> [i64; 3] {
    if let Some(c) = canon.get(&q) {
        return *c;
    }
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                // Saturated: a corner of 1e300 (or an infinity) rounds to the key's end, where `+` would overflow.
                let next = [q[0].saturating_add(dx), q[1].saturating_add(dy), q[2].saturating_add(dz)];
                if let Some(&c) = canon.get(&next) {
                    // The weld, and the half micron the cell's own rounding may add.
                    let at = c.map(|v| v as f64 * 1e-3);
                    if sub(p, at).iter().all(|v| v.abs() <= 1.5e-3) {
                        canon.insert(q, c);
                        return c;
                    }
                }
            }
        }
    }
    canon.insert(q, q);
    q
}

/// The corner normals of each triangle of a curved surface, for it to shade smoothly across its
/// facets: the unit normals of that surface's triangles that meet at a corner, averaged by the angle
/// each makes there (so a quad cut into two triangles weighs the same at every corner). A crease keeps
/// its step: only a surface's own triangles are averaged. None for the rest, flat faces among them.
pub(super) fn corner_normals(tris: &[Tri]) -> Vec<Option<Arc<[P3; 3]>>> {
    corner_normal_values(tris).into_iter().map(|n| n.map(Arc::new)).collect()
}

/// [`corner_normals`], as values.
pub(super) fn corner_normal_values(tris: &[Tri]) -> Vec<Option<[P3; 3]>> {
    let face = |t: &Tri| unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
    // A corner of a surface, to a micron: its triangles' own corners are a file's roundings of it.
    let at = |key: (Id, usize), p: P3| (key, p.map(|x| (x * 1e3).round() as i64));
    let mut sums: HashMap<((Id, usize), [i64; 3]), P3> = HashMap::new();
    for t in tris {
        let Some(key) = t.curve else { continue };
        let n = face(t);
        if dot(n, n) > 0.5 {
            for k in 0..3 {
                let (p, q, r) = (t.p[k], t.p[(k + 1) % 3], t.p[(k + 2) % 3]);
                let angle = dot(unit(sub(q, p)), unit(sub(r, p))).clamp(-1.0, 1.0).acos();
                let sum = sums.entry(at(key, p)).or_default();
                *sum = add(*sum, mul(n, angle));
            }
        }
    }
    tris.iter()
        .map(|t| {
            let (key, n) = (t.curve?, face(t));
            // Never turned from its own face; where nothing averages, its face's.
            let corner = |p: P3| {
                let m = sums.get(&at(key, p)).map_or([0.0; 3], |s| unit(*s));
                if dot(m, n) > 0.0 { m } else { n }
            };
            (dot(n, n) > 0.5).then(|| t.p.map(corner))
        })
        .collect()
}

/// The stretches of the line from `p` along unit `u` that lie over `ring`, as distances from `p`:
/// where it crosses the ring's edges, paired off, in and out.
pub(crate) fn crossings(ring: &[P2], p: P2, u: P2) -> Vec<(f64, f64)> {
    // ponytail: a line through a corner it only touches unpairs the rest; nudge it if slabs show gaps.
    let mut cross: Vec<f64> = geom::ring_edges(ring)
        .filter_map(|(a, b)| {
            let (e, den) = (b - a, u.cross(b - a));
            (den.abs() > 1e-12 && (0.0..1.0).contains(&((a - p).cross(u) / den))).then(|| (a - p).cross(e) / den)
        })
        .collect();
    cross.sort_by(f64::total_cmp);
    cross.as_chunks::<2>().0.iter().map(|[s0, s1]| (*s0, *s1)).collect()
}

/// The slabs `face`, and what lies `rise` over it, make: less the shafts through it, each piece of
/// it on the face's plane.
pub(super) fn slabs(out: &mut Vec<Solid>, m: &Model, owner: Id, color: Rgb, face: Vec<P3>, rise: f64, tex: u32) {
    let (pieces, shafts) = m.less_shafts(&face, rise);
    match (shafts.is_empty(), Plane::of(&face)) {
        (false, Some(plane)) => out.extend(pieces.into_iter().map(|ring| Solid::Slab {
            owner,
            color,
            tex,
            face: ring.iter().map(|q| [q.0, q.1, plane.at(*q)]).collect(),
            rise,
        })),
        _ => out.push(Solid::Slab { owner, color, tex, face, rise }),
    }
}

/// A slab's texture: its type's first layer's material's, where it has one — the material whose surface a plan draws
/// over the slab's top.
pub(super) fn slab_tex(m: &Model, category: &str, type_name: &str) -> u32 {
    m.type_layers(category, type_name).first().map_or(0, |l| skin(m, &l.material)) & TEXTURE
}

/// The model's solids: walls cut around their openings, door leaves and glass, floor slabs and
/// ceilings, columns, stairs' steps and roofs' slopes.
pub(crate) fn solids(m: &Model) -> Vec<Solid> {
    solids_cancellable(m, &|| false).unwrap_or_default()
}

pub(super) fn solids_cancellable(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Vec<Solid>> {
    solids_among_cancellable(m, None, cancelled)
}

/// [`solids_cancellable`] of the elements `among` names (none: all), each made against the whole model, so each is what it
/// is in the whole scene.
pub(crate) fn solids_among_cancellable(
    m: &Model,
    among: Option<&BTreeSet<Id>>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Vec<Solid>> {
    let mut out = Vec::new();
    solids_by_batch(m, among, cancelled, |batch| out.extend(batch))?;
    Some(out)
}

/// How many elements' solids [`solids_by_batch`] makes at a time: enough for every render thread, few enough that a big
/// model's solids are never all made at once.
pub(super) const SOLID_BATCH: usize = 128 * 64;

/// The solids of the elements `among` names (none: every one), in the order [`solids`] makes them, handed to `put` a batch of
/// elements at a time, so what one batch takes is let go before the next is made; none when cancelled.
pub(super) fn solids_by_batch(
    m: &Model,
    among: Option<&BTreeSet<Id>>,
    cancelled: &(dyn Fn() -> bool + Sync),
    mut put: impl FnMut(Vec<Solid>),
) -> Option<()> {
    if cancelled() {
        return None;
    }
    // What is on each host's faces is found through it: made once, not by every job.
    m.lookup();
    let elements = solid_candidates(m, among);
    let index = walls::Index::new(m);
    if cancelled() {
        return None;
    }
    let Some(pool) = (elements.len() >= 1000).then(render_pool).flatten() else {
        put(solids_in(m, &elements, Some(&index)));
        return Some(());
    };
    use rayon::prelude::*;
    for batch in elements.chunks(SOLID_BATCH) {
        // Collect indexed chunks before flattening: triangle order, depth ties and
        // picking are identical to the serial path. Each job owns its family cache.
        let parts = pool
            .install(|| batch.par_chunks(128).map(|chunk| (!cancelled()).then(|| solids_in(m, chunk, Some(&index)))).collect::<Vec<_>>());
        put(parts.into_iter().collect::<Option<Vec<_>>>()?.into_iter().flatten().collect());
    }
    Some(())
}

pub(super) fn solid_candidates<'a>(m: &'a Model, among: Option<&BTreeSet<Id>>) -> Vec<(Id, &'a Element)> {
    match among {
        None => m.elements.iter().map(|(&id, e)| (id, e)).collect(),
        Some(ids) => ids.iter().filter_map(|&id| Some((id, m.elements.get(id)?))).collect(),
    }
}

/// What [`solids_and_extremes`] makes: the solids, each element's farthest points and its box.
pub(crate) type Made = (Vec<Solid>, Vec<(Id, Vec<P3>)>, Vec<Option<[P3; 2]>>);

/// Of `points`, those that may be the farthest any way across or up: each place in plan once, and the lowest and highest
/// (of those that aren't NaN, as `f64::min` and `f64::max` leave it out). The farthest of them any way is the farthest of
/// all, to the bit.
pub(crate) fn extremes(points: impl Iterator<Item = P3>) -> Vec<P3> {
    let mut seen = std::collections::HashSet::new();
    let (mut low, mut high): (Option<P3>, Option<P3>) = (None, None);
    let mut out = Vec::new();
    for p in points {
        if !p[2].is_nan() {
            if low.is_none_or(|l| p[2] < l[2]) {
                low = Some(p);
            }
            if high.is_none_or(|h| p[2] > h[2]) {
                high = Some(p);
            }
        }
        if seen.insert((p[0].to_bits(), p[1].to_bits())) {
            out.push(p);
        }
    }
    out.extend(low);
    out.extend(high);
    out
}

/// [`solids`] but the components', and each element's [`extremes`] (a component's from
/// [`crate::component_geometry::Components::extremes`], placed): the points that may be farthest any way. What a section's
/// frame and cut ask of the model, without the components' triangles (a section that cuts one makes its pieces then).
pub(crate) fn solids_and_extremes(m: &Model) -> Made {
    solids_and_extremes_cancellable(m, &|| false).unwrap_or_default()
}

pub(crate) fn solids_and_extremes_cancellable(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Made> {
    solids_and_extremes_among(m, None, cancelled)
}

/// The internal-coordinate boxes of the named elements' 3D geometry. Elements without geometry have no entry.
pub(crate) fn bounds_among(m: &Model, among: &BTreeSet<Id>) -> BTreeMap<Id, [P3; 2]> {
    if among.is_empty() {
        return BTreeMap::new();
    }
    let (_, placed, boxes) = solids_and_extremes_among(m, Some(among), &|| false).unwrap_or_default();
    placed
        .into_iter()
        .zip(boxes)
        .filter_map(|((id, _), bounds)| Some((id, bounds.filter(|b| b.iter().flatten().all(|v| v.is_finite()))?)))
        .collect()
}

pub(super) fn solids_and_extremes_among(m: &Model, among: Option<&BTreeSet<Id>>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Made> {
    if cancelled() {
        return None;
    }
    // Without it, each element's levels and hosts are found by going through every element.
    m.lookup();
    let elements = solid_candidates(m, among);
    let index = walls::Index::new(m);
    if cancelled() {
        return None;
    }
    let part = |chunk: &[(Id, &Element)]| -> Option<Made> {
        let mut components = crate::component_geometry::Components::new(m);
        let (mut solids, mut placed) = (Vec::new(), Vec::new());
        for &(id, e) in chunk {
            if cancelled() {
                return None;
            }
            match e {
                Element::Component(c) => placed.push((id, components.extremes(c))),
                _ => {
                    let own = solids_in_with(m, &[(id, e)], Some(&index), &mut components);
                    if !own.is_empty() {
                        placed.push((id, extremes(own.iter().flat_map(Solid::corners))));
                    }
                    solids.extend(own);
                }
            }
        }
        let boxes: Vec<Option<[P3; 2]>> = placed.iter().map(|(_, p): &(Id, Vec<P3>)| bounds(p.iter().copied())).collect();
        Some((solids, placed, boxes))
    };
    let parts = match (elements.len() >= 1000).then(render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| elements.par_chunks(256).map(part).collect::<Vec<_>>())
        }
        None => vec![part(&elements)],
    };
    let (mut solids, mut placed, mut boxes) = (Vec::new(), Vec::new(), Vec::new());
    for part in parts {
        if cancelled() {
            return None;
        }
        let (s, p, b) = part?;
        solids.extend(s);
        placed.extend(p);
        boxes.extend(b);
    }
    Some((solids, placed, boxes))
}

/// The solids of `elements`, each element's with its points that may be its farthest, as [`solids_and_extremes`] makes them: a
/// component's points and no solids, another's points only where it has solids.
pub(crate) fn element_solids(m: &Model, elements: &[(Id, &Element)], index: &walls::Index) -> HashMap<Id, (Vec<Solid>, Option<Vec<P3>>)> {
    let part = |chunk: &[(Id, &Element)]| {
        let mut components = crate::component_geometry::Components::new(m);
        let mut out = Vec::with_capacity(chunk.len());
        for &(id, e) in chunk {
            match e {
                Element::Component(c) => out.push((id, (Vec::new(), Some(components.extremes(c))))),
                _ => {
                    let own = solids_in_with(m, &[(id, e)], Some(index), &mut components);
                    let points = (!own.is_empty()).then(|| extremes(own.iter().flat_map(Solid::corners)));
                    out.push((id, (own, points)));
                }
            }
        }
        out
    };
    match (elements.len() >= 256).then(render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| elements.par_chunks(32).map(part).collect::<Vec<_>>()).into_iter().flatten().collect()
        }
        None => part(elements).into_iter().collect(),
    }
}

/// As the full preparation oracle, but supported components supply conservative
/// boxes and empty point slots, marked in the list beside `placed`. Their exact
/// extrema can be resolved by the work.
pub(crate) fn solids_and_extremes_deferred(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(Made, Vec<bool>)> {
    if cancelled() {
        return None;
    }
    m.lookup();
    let elements: Vec<_> = m.elements.iter().map(|(&id, e)| (id, e)).collect();
    let index = walls::Index::new(m);
    if cancelled() {
        return None;
    }
    let plain = crate::component_geometry::plain_envelopes(
        m,
        elements.iter().filter_map(|(_, e)| match e {
            Element::Component(c) => Some(c),
            _ => None,
        }),
        cancelled,
    )?;
    let part = |chunk: &[(Id, &Element)]| -> Option<(Made, Vec<bool>)> {
        let mut components = crate::component_geometry::Components::new(m);
        let (mut solids, mut placed, mut boxes, mut deferred) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for &(id, e) in chunk {
            if cancelled() {
                return None;
            }
            if let Element::Component(c) = e {
                if let Some(envelope) = components.envelope(c, &plain) {
                    placed.push((id, Vec::new()));
                    boxes.push(Some(envelope));
                    deferred.push(true);
                } else {
                    let points = components.extremes(c);
                    boxes.push(bounds(points.iter().copied()));
                    placed.push((id, points));
                    deferred.push(false);
                }
            } else if let Some(reach) = lazy_run_box(m, id, e) {
                placed.push((id, Vec::new()));
                boxes.push(Some(reach));
                deferred.push(true);
            } else {
                let own = solids_in_with(m, &[(id, e)], Some(&index), &mut components);
                if !own.is_empty() {
                    let points = extremes(own.iter().flat_map(Solid::corners));
                    boxes.push(bounds(points.iter().copied()));
                    placed.push((id, points));
                    deferred.push(false);
                }
                solids.extend(own);
            }
        }
        Some(((solids, placed, boxes), deferred))
    };
    let parts = match (elements.len() >= 1000).then(render_pool).flatten() {
        Some(pool) => {
            use rayon::prelude::*;
            pool.install(|| elements.par_chunks(256).map(part).collect::<Option<Vec<_>>>())?
        }
        None => vec![part(&elements)?],
    };
    let (mut solids, mut placed, mut boxes, mut deferred) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for ((s, p, b), d) in parts {
        if cancelled() {
            return None;
        }
        solids.extend(s);
        placed.extend(p);
        boxes.extend(b);
        deferred.extend(d);
    }
    Some(((solids, placed, boxes), deferred))
}

/// The box of a round run, whose tube is the most a work would hold and whose place alone says where it is: most are hidden,
/// and made only for a view that needs them. None for what isn't one, or has no finite box: made now. A steel tube (a CHS)
/// that may join runs on past its ends to the planes that cut it (`runs::joined_cap`), never farther than the widest arm
/// there is wide: its box takes the widest type of its category in plan round it.
pub(super) fn lazy_run_box(m: &Model, id: Id, e: &Element) -> Option<[P3; 2]> {
    let r = e.run()?;
    let g = m.run_geom(e)?;
    if !g.round {
        return None;
    }
    let crate::bounds::Bounds::Box([lo, hi]) = crate::bounds::primitive(m, id) else { return None };
    let joins = r.join && crate::runs::joinable(&g) && m.run_type(e).is_some_and(|t| t.profile.is_some());
    let past = match m.types.runs.get(e.category()) {
        Some(types) if joins => types.values().map(|t| t.width).filter(|w| w.is_finite()).fold(0.0, f64::max),
        _ => 0.0,
    };
    Some([[lo[0] - past, lo[1] - past, lo[2]], [hi[0] + past, hi[1] + past, hi[2]]])
}

/// The solids of an element whose preparation was deferred: a round run reads no wall, and a component no wall index.
pub(crate) fn lazy_solids(m: &Model, id: Id, e: &Element, components: &mut crate::component_geometry::Components) -> Vec<Solid> {
    solids_in_with(m, &[(id, e)], None, components)
}

/// The points that may be farthest of an element whose preparation was deferred, as preparing it would have found them.
pub(crate) fn lazy_points(m: &Model, id: Id, e: &Element, components: &mut crate::component_geometry::Components) -> Vec<P3> {
    match e {
        Element::Component(c) => components.extremes(c),
        _ => extremes(lazy_solids(m, id, e, components).iter().flat_map(Solid::corners)),
    }
}

/// Wall `id`'s solids: its prisms, round the rectangles of its doors and windows; where the family of one cuts it with voids
/// of its own ([`walls::host_voids_in`]), or a component on one of its faces does ([`Model::hosted_voids`]), each prism they
/// reach as triangles less them, a mesh a section cuts in its own shape. Should cutting fail (too many faces), every opening
/// cuts its rectangle.
/// Element `id`'s imported shape, where it is still the element it was drawn for ([`crate::imported::live`]): each part a mesh in
/// its material's colour, or `color` where it names none.
pub(super) fn imported_solids(m: &Model, id: Id, color: Rgb) -> Option<Vec<Solid>> {
    let shape = crate::imported::live(m, id)?;
    Some(
        shape
            .parts
            .iter()
            .map(|p| {
                let color = m.materials.get(&p.material).map_or(color, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                Solid::Mesh {
                    owner: id,
                    color,
                    tex: 0,
                    tris: p.tris.to_vec(),
                    caps: 0,
                    round: false,
                    shared: false,
                    cut: true,
                    vis: 0,
                    part: 0,
                }
            })
            .collect(),
    )
}

/// The colour an element's imported shape is drawn in where a part names no material: its kind's.
pub(super) fn imported_color(e: &Element) -> Rgb {
    match e {
        Element::Floor(_) => SLAB,
        Element::Ceiling(_) => CEILING,
        Element::Roof(_) => ROOF,
        Element::StructuralColumn(_) => STRUCTURE,
        e if e.run().is_some() => STRUCTURE,
        _ => WALL,
    }
}

pub(super) fn wall_solids(m: &Model, id: Id, index: Option<&walls::Index>) -> Vec<Solid> {
    let prism = |p: walls::Prism| Solid::Prism {
        owner: id,
        color: WALL,
        tex: 0,
        ring: p.ring,
        bottom: p.bottom,
        top: p.top,
        curve: p.curve,
        part: 0,
        vis: 0,
    };
    let voids = walls::host_voids_in(m, id, index);
    // Lofted pieces, cut as a section cuts any mesh.
    let leaning = |voided: bool| -> Vec<Solid> {
        let pieces = if voided { walls::slant::pieces(m, id, true, index) } else { walls::slant::pieces_rect(m, id, index) };
        pieces
            .into_iter()
            .map(|tris| Solid::Mesh {
                owner: id,
                color: WALL,
                tex: 0,
                caps: 0,
                round: false,
                shared: false,
                cut: true,
                tris,
                vis: 0,
                part: 0,
            })
            .collect()
    };
    // Slanted, or joined to a slanted wall at an end: its ends move as it rises.
    if walls::slant::lofted(m, id, index) {
        let solids = leaning(true);
        let solids = if voids.is_empty() { solids } else { cut_by_voids(id, WALL, solids, &voids).unwrap_or_else(|| leaning(false)) };
        return solids.into_iter().map(|s| shared_faces(m, s)).collect();
    }
    let prisms = walls::prisms_in(m, id, true, index).into_iter().map(prism).collect();
    let body = if voids.is_empty() {
        prisms
    } else {
        cut_by_voids(id, WALL, prisms, &voids).unwrap_or_else(|| walls::prisms_rect_in(m, id, index).into_iter().map(prism).collect())
    };
    framed(m, id, body)
}

/// A framed wall's solids ([`crate::framing`]): its `body` with its structure layer split off (`FRAMED`, drawn only where a
/// view hides Walls > Framing), and each member a prism in the framing's material (`MEMBER`), all the wall's, so they pick
/// it ([`crate::family::visibility::framing`]). A wall that isn't framed, or can't be, is its body.
pub(super) fn framed(m: &Model, id: Id, body: Vec<Solid>) -> Vec<Solid> {
    use crate::family::visibility::{FRAMED, MEMBER};
    let Some(w) = m.wall(id).filter(|w| m.wall_framing(w).is_some()) else { return body };
    let (Ok(Some(f)), Some((_, [lo, hi]))) = (crate::framing::wall(m, id), crate::framing::structure(m, w)) else { return body };
    let axis = Axis::of(w);
    let off = |q: P2| axis.project(q).1;
    // Each piece: the side of the band under `lo`, the band, the side over `hi`.
    let sides = |ring: &[P2]| -> [(Vec<P2>, u32); 3] {
        let band = geom::clip(&geom::clip(ring, |q| off(q) - lo), |q| hi - off(q));
        [(geom::clip(ring, |q| lo - off(q)), 0), (band, FRAMED), (geom::clip(ring, |q| off(q) - hi), 0)]
    };
    let mut out = Vec::new();
    let mut meter = crate::csg::Meter::default();
    for s in body {
        match s {
            Solid::Prism { owner, color, tex, ring, bottom, top, curve, part, .. } => {
                for (ring, vis) in sides(&ring) {
                    if ring.len() >= 3 && geom::area(&ring).abs() > 1e-6 {
                        out.push(Solid::Prism { owner, color, tex, ring, bottom, top, curve, part, vis });
                    }
                }
            }
            // Cut by a family's voids: the band's part of it, as a mesh's layers are found ([`layered_with`]).
            Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, part, .. } => {
                let (lo3, hi3) = tri_box(&tris);
                let s = [lo3, hi3, [lo3[0], hi3[1], 0.0], [hi3[0], lo3[1], 0.0]].map(|p| axis.project(P2(p[0], p[1])).0);
                let (s0, s1) =
                    (s.iter().copied().fold(f64::INFINITY, f64::min) - 1.0, s.iter().copied().fold(f64::NEG_INFINITY, f64::max) + 1.0);
                let ring = vec![axis.at(s0, lo), axis.at(s1, lo), axis.at(s1, hi), axis.at(s0, hi)];
                let mut slab = Vec::new();
                let (bottom, top) = (Plane::flat(lo3[2] - 1.0), Plane::flat(hi3[2] + 1.0));
                Solid::Prism { owner, color, tex, ring, bottom, top, curve: None, part: 0, vis: 0 }.tris(&mut slab);
                let slab: Vec<[P3; 3]> = slab.into_iter().map(|t| t.p).collect();
                let parts = crate::csg::subtract(&tris, &slab, &mut meter).and_then(|outside| {
                    let inside = if outside.is_empty() { tris.clone() } else { crate::csg::subtract(&tris, &outside, &mut meter)? };
                    Ok((inside, outside))
                });
                let Ok((inside, outside)) = parts else {
                    out.push(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis: 0, part: 0 });
                    continue;
                };
                for (tris, vis) in [(outside, 0), (inside, FRAMED)] {
                    if !tris.is_empty() {
                        out.push(Solid::Mesh { owner, color, tex, tris, caps: 0, round: false, shared, cut, vis, part });
                    }
                }
            }
            other => out.push(other),
        }
    }
    let color = m.materials.get(&f.material).map_or(WALL, |x| Rgb(x.color[0], x.color[1], x.color[2]));
    let tex = skin(m, &f.material);
    // Each ply its own: a doubled stud is two, the joint between them seen.
    out.extend(f.members.iter().flat_map(crate::framing::edit::plies).map(|ply| {
        let p = f.prism(&ply);
        Solid::Prism { owner: id, color, tex, ring: p.ring, bottom: p.bottom, top: p.top, curve: None, part: 0, vis: MEMBER }
    }));
    out
}
