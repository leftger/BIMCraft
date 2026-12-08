#[allow(unused_imports)]
use super::*;

/// Section or elevation `id` as `section` draws it, its annotation `k` times the size it is laid out at: a sheet's, at
/// paper size. Its pens are the line weights' at the scale `k` and `view` make, a viewport's.
pub fn section_at(m: &Model, id: impl Key, view: View, k: f32) -> Drawing {
    section_in(m, &SectionWork::new(m), id, view, k, f64::from(k) * sheet::DENSITY / view.scale, None)
}

/// [`section_at`], over `picture` as [`section_over`] is.
pub fn section_at_over(m: &Model, id: impl Key, view: View, k: f32, picture: &Image) -> Drawing {
    section_at_over_in(m, &SectionWork::new(m), id, view, k, picture)
}

/// [`section_at_over`], of `w`'s solids and points.
pub(crate) fn section_at_over_in(m: &Model, w: &SectionWork, id: impl Key, view: View, k: f32, picture: &Image) -> Drawing {
    section_in(m, w, id, view, k, f64::from(k) * sheet::DENSITY / view.scale, Some(picture))
}

/// The model cut and datums for one immutable snapshot and framing. Repainting
/// view annotations/region ink reads this base without constructing or cutting solids.
/// Keep it with the exact model snapshot supplied to `new`.
pub struct SectionOverlay {
    pub(super) id: Id,
    pub(super) base: Drawing,
    pub(super) levels: std::collections::BTreeMap<Id, (f64, f64)>,
}

impl SectionOverlay {
    pub fn new(m: &Model, work: &SectionWork, id: Id, view: View) -> Self {
        if !work.is_of(m) {
            return Self::new(m, &SectionWork::new(m), id, view);
        }
        Self {
            id,
            base: section_base(m, work, id, view, annotation(m, id, view), scale_of(m, id)),
            levels: section_level_ends(m, work, id, &|| false).unwrap_or_default(),
        }
    }

    /// Cached datum endpoints for lightweight grips; never rebuild geometry on hover/selection.
    pub fn levels(&self) -> &std::collections::BTreeMap<Id, (f64, f64)> {
        &self.levels
    }

    pub fn new_cancellable(m: &Model, work: &SectionWork, id: Id, view: View, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        if !work.is_of(m) {
            let fresh = SectionWork::new_cancellable(m, cancelled)?;
            return Self::new_cancellable(m, &fresh, id, view, cancelled);
        }
        let base = section_base_cancellable(m, work, id, view, annotation(m, id, view), scale_of(m, id), cancelled)?;
        if cancelled() {
            return None;
        }
        let levels = section_level_ends(m, work, id, cancelled)?;
        (!cancelled()).then_some(Self { id, base, levels })
    }

    pub fn draw(&self, m: &Model, picture: Option<&Image>) -> Drawing {
        self.draw_cancellable(m, picture, &|| false).unwrap_or_else(|| Drawing::new(self.base.view))
    }

    pub fn draw_cancellable(&self, m: &Model, picture: Option<&Image>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Drawing> {
        if cancelled() {
            return None;
        }
        let b = &self.base;
        let mut d = Drawing {
            view: b.view,
            prims: b.prims.clone(),
            owners: b.owners.clone(),
            parts: b.parts.clone(),
            pens: b.pens.clone(),
            subs: b.subs.clone(),
            regions: regions::Layers::new(b.regions.end(), Some(self.id)),
            notes: b.notes.clone(),
            weights: b.weights,
            owner: None,
            part: b.part,
            sub: None,
            k: b.k,
            paper: b.paper,
            detail: b.detail,
            pattern_styles: b.pattern_styles.clone(),
            on_top: b.on_top.clone(),
            pictured: b.pictured,
            grid: std::sync::OnceLock::new(),
            stages: Vec::new(),
            drawers: Vec::new(),
            stage: 0,
            drawer: None,
        };
        if let Some(image) = picture {
            d.picture(m, self.id, image);
        }
        section_finish_cancellable(m, self.id, d, cancelled)
    }
}

/// [`section_at`], its pens the line weights' at 1 : `n`.
/// Whether `look` hides some of the layers of element `id`, a wall: then it is drawn as the others.
pub(super) fn hides_layers_of(m: &Model, look: &Look, id: Id) -> bool {
    look.hides_layers() && m.wall(id).is_some_and(|w| m.type_layers("wall", &w.type_name).iter().any(|l| look.hides_layer(l.function)))
}

/// The lines between a wall's layers `look` draws: those between two layers it shows, and a butt's seam where it shows them all.
pub(super) fn shown_interfaces<'a>(
    geometry: &'a walls::LayerGeometry,
    layers: &'a [Layer],
    look: &'a Look,
) -> impl Iterator<Item = &'a [P2]> + 'a {
    let shown = move |k: usize| layers.get(k).is_none_or(|l| !look.hides_layer(l.function));
    let all = (0..layers.len()).all(shown);
    geometry
        .interfaces()
        .enumerate()
        .filter(move |(i, _)| if *i + 1 < layers.len() { shown(*i) && shown(i + 1) } else { all })
        .map(|(_, l)| l)
}

pub(super) fn section_in(m: &Model, work: &SectionWork, id: impl Key, view: View, k: f32, n: f64, picture: Option<&Image>) -> Drawing {
    let mut d = section_base(m, work, id, view, k, n);
    let Some(id) = m.elements.id(id) else { return d };
    if let Some(image) = picture {
        d.picture(m, id, image);
    }
    section_finish(m, id, d)
}

pub(super) fn section_base(m: &Model, work: &SectionWork, id: impl Key, view: View, k: f32, n: f64) -> Drawing {
    section_base_cancellable(m, work, id, view, k, n, &|| false).unwrap_or_else(|| Drawing::new(view))
}

pub(super) fn section_base_cancellable(
    m: &Model,
    work: &SectionWork,
    id: impl Key,
    view: View,
    k: f32,
    n: f64,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Drawing> {
    if cancelled() {
        return None;
    }
    let mut d = Drawing::new(view);
    (d.k, d.paper, d.detail, d.weights) = (k, paper_of(n, view.scale), detail_of(m, id), m.line_weights().at(n));
    let Some(v) = m.section_geometry(id) else { return Some(d) };
    let look = Look::of(m, id);
    d.pattern_styles = look.pattern_styles();
    // With a near clip the plane on the line is cut away too: nothing is cut at it, in poché or otherwise (the price of
    // seeing a band past it, ТЗ-029.1).
    let cut_at_line = v.near.unwrap_or(0.0) <= TOL;
    let u = (v.end - v.start).unit();
    let (first, last) = span(m, work, &v, &look, cancelled)?;
    // Each element's cut pieces, filled as one so where they meet (a roof's slopes at its ridge)
    // leaves no seam.
    let mut cuts: std::collections::BTreeMap<Id, Vec<Vec<P2>>> = std::collections::BTreeMap::new();
    // A framed floor's or roof's members where the line cuts them: filled with the rest, patterned in their own material.
    let mut joists: std::collections::BTreeMap<Id, Vec<Vec<P2>>> = std::collections::BTreeMap::new();
    #[cfg(test)]
    let solids: Vec<&view3d::Solid> = work.shown(&look).collect();
    d.part(Part::Cut);
    // A bar lies inside the concrete it reinforces, so its cuts are dots over that poché, not pieces of it.
    let mut dots: Vec<(Id, Vec<P2>)> = Vec::new();
    // Each framing member cut, outlined on its own: members of one material never run together into one piece.
    let mut members: Vec<(Id, Vec<P2>)> = Vec::new();
    // A mass is outlined where the line cuts it, below, not filled.
    // What lies all on one side of the line's upright plane is cut by none of it, whatever it is made of.
    let side = |q: P2| (q - v.start).dot(u.perp());
    #[cfg(test)]
    let one_side = |id: Id| {
        work.box_of(id).is_some_and(|[lo, hi]| {
            let s = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])].map(side);
            s.iter().all(|x| *x > 1e-3) || s.iter().all(|x| *x < -1e-3)
        })
    };
    // Its twin, which tests hold it to: what is left out cuts nothing.
    #[cfg(test)]
    for s in solids.iter().filter(|s| one_side(s.owner())) {
        if cancelled() {
            return None;
        }
        assert!(s.cuts(v.start + u * first, u, last - first).is_empty(), "{} is cut by a line it lies all on one side of", s.owner());
    }
    // The solids of what the line's plane may cross, element by element, as they are in the work: the box asked first, then
    // what it is.
    let all_one_side = |lo: &[f64; 3], hi: &[f64; 3]| {
        let s = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])].map(side);
        s.iter().all(|x| *x > 1e-3) || s.iter().all(|x| *x < -1e-3)
    };
    let crossed = |at: usize| work.boxes.get(at).copied().flatten().is_none_or(|[lo, hi]| !all_one_side(&lo, &hi));
    let mut near: Vec<&view3d::Solid> = Vec::new();
    for (at, (id, _)) in work.placed.iter().enumerate() {
        if !crossed(at) {
            continue;
        }
        near.extend(work.ranges.get(id).into_iter().flat_map(|r| work.solids.in_range(r.clone())).filter(|s| s.seen_in(&look)));
    }
    // A wall with layers of a function the view hides (Walls > Finish) is cut as its other layers: its solids split into theirs.
    let split: Vec<view3d::Solid> = near
        .iter()
        .filter(|s| hides_layers_of(m, &look, s.owner()))
        .flat_map(|s| view3d::layered_with(m, (*s).clone()))
        .map(|(s, _)| s)
        .collect();
    let near: Vec<&view3d::Solid> = near.into_iter().filter(|s| !hides_layers_of(m, &look, s.owner())).chain(split.iter()).collect();
    // A family's form whose Visibility Settings keep it out of this view's cut isn't cut (F8).
    for s in near
        .iter()
        .filter(|s| cut_at_line && !matches!(m.elements.get(s.owner()), Some(Element::Mass(_))) && look.forms_show(s.vis(), true))
    {
        if cancelled() {
            return None;
        }
        let bar = matches!(m.elements.get(s.owner()), Some(Element::Rebar(_)));
        let member = crate::family::visibility::framing(s.vis()) == Some(true);
        let joist = member && matches!(m.elements.get(s.owner()), Some(Element::Floor(_) | Element::Roof(_)));
        // Cut from where the view begins, then back along the line from its start.
        for ring in s.cuts(v.start + u * first, u, last - first) {
            let ring: Vec<P2> = ring.into_iter().map(|q| P2(q.0 + first, q.1)).collect();
            if joist {
                joists.entry(s.owner()).or_default().push(ring.clone());
            }
            if member {
                members.push((s.owner(), ring.clone()));
            }
            if bar { dots.push((s.owner(), ring)) } else { cuts.entry(s.owner()).or_default().push(ring) }
        }
    }
    // The round runs not made yet, and the components a section cuts (the work holds none of theirs): only those whose
    // boxes the line's plane crosses.
    let mut lazy = crate::component_geometry::Components::new(m);
    let cut_component = |e: &Element| match e {
        Element::Component(c) => m.families.get(&c.family).is_some_and(crate::family::Family::cuts_in_views),
        _ => false,
    };
    for (at, (id, _)) in work.placed.iter().enumerate() {
        if cfg!(not(test)) && !crossed(at) {
            continue;
        }
        if !look.shows(*id) {
            continue;
        }
        let Some(e) = m.elements.get(*id).filter(|e| (e.run().is_some() && work.cell(at).is_some()) || cut_component(e)) else {
            continue;
        };
        if !cut_at_line {
            continue;
        }
        if cancelled() {
            return None;
        }
        for s in view3d::lazy_solids(m, *id, e, &mut lazy).into_iter().filter(|s| look.forms_show(s.vis(), true)) {
            let rings = s.cuts(v.start + u * first, u, last - first);
            // Its twin, which tests hold it to: what is left out cuts nothing.
            #[cfg(test)]
            assert!(!one_side(*id) || rings.is_empty(), "{id} is cut by a line it lies all on one side of");
            for ring in rings {
                cuts.entry(*id).or_default().push(ring.into_iter().map(|q| P2(q.0 + first, q.1)).collect());
            }
        }
    }
    // Poché, then the edge of what is cut over it: joined walls show their union, as in plan, filled
    // as one first so no seam shows where pieces meet.
    d.owner = None;
    let mut unions: Vec<(Rgb, Vec<Vec<P2>>)> = Vec::new();
    for (owner, rings) in &cuts {
        if cancelled() {
            return None;
        }
        let color = look.cut_fill(*owner, POCHE);
        match unions.iter_mut().find(|(c, _)| *c == color) {
            Some((_, all)) => all.extend(rings.iter().cloned()),
            None => unions.push((color, rings.clone())),
        }
    }
    for (color, rings) in unions {
        if cancelled() {
            return None;
        }
        d.fill(&rings, color);
    }
    for (owner, rings) in &cuts {
        if cancelled() {
            return None;
        }
        d.owner = Some(*owner);
        if pattern_style(&d, true).is_some() {
            d.fill(rings, PAPER);
            override_patterns(&mut d, m, rings, true, (P2(0.0, 0.0), 0.0));
        } else {
            d.fill(rings, POCHE);
        }
    }
    let pieces: Vec<(Id, Vec<P2>)> = cuts.iter().flat_map(|(owner, rings)| rings.iter().map(|r| (*owner, r.clone()))).collect();
    for (owner, runs) in cut_edges(&pieces, 1.0 / d.view.scale, &|_| true) {
        if cancelled() {
            return None;
        }
        d.owner = Some(owner);
        for run in runs {
            ink_cut(&mut d, &run);
        }
    }
    for (owner, ring) in dots {
        if cancelled() {
            return None;
        }
        d.owner = Some(owner);
        d.fill(std::slice::from_ref(&ring), INK);
        ink_cut(&mut d, &ring);
    }
    // A compound wall's layers where the line cuts it: each its material's cut pattern, between where
    // the line crosses its boundaries; a thin line up each boundary between two, as high as the wall
    // stands there, around its openings.
    let lookup = m.lookup();
    for (wall, w) in section_walls(m, &lookup, &v, first, last) {
        if cancelled() {
            return None;
        }
        if !cut_at_line {
            continue;
        }
        let layers = m.type_layers("wall", &w.type_name);
        if layers.is_empty() || !look.shows(wall) || d.detail == Detail::Coarse {
            continue;
        }
        d.owner = Some(wall);
        // A slanted wall's layers lean across the section with it.
        if w.slant != 0.0 && w.slant.is_finite() {
            let cut = cuts.get(&wall).map_or(&[][..], Vec::as_slice);
            leaning_layers(&mut d, m, (wall, w), layers, (v.start, u), cut);
            continue;
        }
        let geometry = walls::layer_geometry(m, wall, None);
        let intervals = if geometry.joined() {
            // At a butt the core and its neighbouring finish can end at different stations.
            // A section can also run lengthwise into the return and cross only its cap.
            (0..layers.len()).map(|k| view3d::crossings(&geometry.band(k), v.start, u)).collect::<Vec<_>>()
        } else {
            let crossings: Vec<Vec<f64>> = geometry
                .lines
                .iter()
                .map(|line| {
                    let mut xs: Vec<f64> = line
                        .windows(2)
                        .filter_map(|seg| {
                            let &[p, q] = seg else { return None };
                            let x = geom::line_intersection(v.start, v.end, p, q).filter(|x| geom::dist_to_segment(*x, p, q) < 1e-6)?;
                            Some((x - v.start).dot(u))
                        })
                        .collect();
                    xs.sort_by(f64::total_cmp);
                    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
                    xs
                })
                .collect();
            crossings
                .windows(2)
                .map(|pair| {
                    let (a, b) = (&pair[0], &pair[1]);
                    if a.len() == b.len() { a.iter().copied().zip(b.iter().copied()).collect() } else { Vec::new() }
                })
                .collect()
        };
        // A framed wall's members are cut in the framing type's material, where it names one.
        let framed = m.wall_framing(w).filter(|_| !look.unframed()).and_then(|_| crate::framing::structure(m, w)).map(|(k, _)| k);
        let timber = framed.and(crate::framing::material(m, w));
        for (k, (layer, spans)) in layers.iter().zip(intervals).enumerate() {
            if look.hides_layer(layer.function) {
                continue;
            }
            let own;
            let layer = match timber.filter(|_| framed == Some(k)) {
                Some(material) => {
                    own = Layer { material: material.to_string(), ..layer.clone() };
                    &own
                }
                None => layer,
            };
            for (s0, s1) in spans {
                let (s0, s1) = (s0.min(s1).max(first), s0.max(s1).min(last));
                for r in cuts.get(&wall).into_iter().flatten() {
                    let part = geom::clip(&geom::clip(r, |q| q.0 - s0), |q| s1 - q.0);
                    if part.len() >= 3 {
                        let room = (s1 - s0) * d.view.scale;
                        cut_layer(&mut d, m, layer, &part, P2(1.0, 0.0), room);
                    }
                }
            }
        }
        for line in shown_interfaces(&geometry, layers, &look) {
            for seg in line.windows(2) {
                let &[p, q] = seg else { continue };
                let Some(x) = geom::line_intersection(v.start, v.end, p, q).filter(|x| geom::dist_to_segment(*x, p, q) < 1e-6) else {
                    continue;
                };
                let along = (x - v.start).dot(u);
                if !(first..=last).contains(&along) {
                    continue;
                }
                // A butt interface can lie on the body edge; test either side of that edge.
                let n = (q - p).unit().perp() * 1e-6;
                let own: Vec<&view3d::Solid> = work
                    .solids
                    .in_range(work.ranges.get(&wall).cloned().unwrap_or(0..0))
                    .filter(|s| s.owner() == wall && (s.over(x) || geometry.joined() && (s.over(x + n) || s.over(x - n))))
                    .collect();
                // Where a door's or a window's voids cut the wall there, up the wall's cut alone, round their shape.
                let spans: Vec<(f64, f64)> = if own.iter().any(|s| matches!(s, view3d::Solid::Mesh { .. })) {
                    let rings = cuts.get(&wall).into_iter().flatten();
                    rings.flat_map(|r| view3d::crossings(r, P2(along, 0.0), P2(0.0, 1.0))).collect()
                } else {
                    own.iter().map(|s| s.z_at(x)).collect()
                };
                for (z0, z1) in spans {
                    d.part(Part::Pattern);
                    d.line(&[P2(along, z0), P2(along, z1)], Pen::PROJECTION, INK, false);
                    d.part(Part::Cut);
                }
            }
        }
    }
    // Each layer of a compound floor, roof or ceiling it cuts: its material's cut pattern, a thin
    // line between each two, parallel to its faces.
    let coarse = d.detail == Detail::Coarse;
    for (&owner, rings) in cuts.iter().filter(|_| !coarse) {
        if cancelled() {
            return None;
        }
        // A framed floor's: its members in their material, and its other pieces' layers where they lie.
        if let Some(Element::Floor(f)) = m.elements.get(owner)
            && m.floor_framing(f).is_some()
            && let Some((k, _)) = crate::framing::floor::framed(m, f)
        {
            let layers = m.type_layers("floor", &f.type_name);
            let z = crate::framing::floor::heights(m, f);
            let members = joists.get(&owner).map_or(&[][..], Vec::as_slice);
            d.owner = Some(owner);
            for r in rings {
                let Some([a0, b0, _, _]) = quad(r) else { continue };
                let joist = members.contains(r);
                let (lo, hi) = r.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q.1), hi.max(q.1)));
                // A thin line along a member's top where layers lie over it, as between two layers.
                if joist && z.first().is_some_and(|top| hi < top - 1e-6) {
                    d.part(Part::Pattern);
                    d.line(&[P2(a0.0, hi), P2(b0.0, hi)], Pen::PROJECTION, INK, false);
                    d.part(Part::Cut);
                }
                for (j, layer) in layers.iter().enumerate() {
                    let (Some(&top), Some(&bottom)) = (z.get(j), z.get(j + 1)) else { continue };
                    let (z0, z1) = (bottom.max(lo), top.min(hi));
                    if (joist && j != k) || z1 - z0 <= 1e-6 {
                        continue;
                    }
                    let own;
                    let layer = match crate::framing::floor::material(m, f).filter(|_| joist) {
                        Some(material) => {
                            own = Layer { material: material.to_string(), ..layer.clone() };
                            &own
                        }
                        None => layer,
                    };
                    let (x0, x1) = (a0.0, b0.0);
                    let room = (z1 - z0).min(x1 - x0) * d.view.scale;
                    cut_layer(&mut d, m, layer, &[P2(x0, z0), P2(x1, z0), P2(x1, z1), P2(x0, z1)], P2(1.0, 0.0), room);
                    // A thin line over each layer under the piece's top.
                    if !joist && z1 < hi - 1e-6 {
                        d.part(Part::Pattern);
                        d.line(&[P2(x0, z1), P2(x1, z1)], Pen::PROJECTION, INK, false);
                        d.part(Part::Cut);
                    }
                }
            }
            continue;
        }
        // A framed roof's: its members in their material, and its other pieces' layers between the planes they lie between
        // over the slope each piece is of.
        if let Some(Element::Roof(r)) = m.elements.get(owner)
            && m.roof_framing(r).is_some()
            && let Some((k, _)) = crate::framing::roof::framed(m, r)
        {
            let layers = m.type_layers("roof", &r.type_name);
            let shares = crate::framing::roof::shares(m, r);
            let members = joists.get(&owner).map_or(&[][..], Vec::as_slice);
            let pieces = m.roof_prisms(r);
            let plan = |along: f64| v.start + u * along;
            d.owner = Some(owner);
            for ring in rings {
                let member = members.contains(ring);
                let (lo, hi) = ring.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q.0), hi.max(q.0)));
                if hi - lo <= 1e-6 {
                    continue;
                }
                let c = geom::centroid(ring);
                // The slab piece it is cut from: over its middle, its height between that one's underside and top.
                let Some((_, under, top)) = pieces.iter().find(|(p, under, top)| {
                    let q = plan(c.0);
                    geom::contains(p, q) && c.1 >= under.at(q) - 1e-3 && c.1 <= top.at(q) + 1e-3
                }) else {
                    continue;
                };
                let rise = top.at(plan(c.0)) - under.at(plan(c.0));
                let dir = P2(1.0, under.g.dot(u)).unit();
                for (j, layer) in layers.iter().enumerate() {
                    if member && j != k {
                        continue;
                    }
                    let (Some(&t), Some(&b)) = (shares.get(j), shares.get(j + 1)) else { continue };
                    let part = if member {
                        ring.clone()
                    } else {
                        let low = geom::clip(ring, |q| q.1 - (under.at(plan(q.0)) + rise * b));
                        geom::clip(&low, |q| under.at(plan(q.0)) + rise * t - q.1)
                    };
                    if part.len() < 3 || geom::area(&part).abs() < 1e-6 {
                        continue;
                    }
                    let own;
                    let layer = match crate::framing::roof::material(m, r).filter(|_| member) {
                        Some(material) => {
                            own = Layer { material: material.to_string(), ..layer.clone() };
                            &own
                        }
                        None => layer,
                    };
                    let room = (rise * (t - b) * dir.0).min(hi - lo) * d.view.scale;
                    cut_layer(&mut d, m, layer, &part, dir, room);
                    // A thin line along the top of each piece under the roof's top, as between two layers.
                    let line_top = if member {
                        let (a0, a1) = (lo, hi);
                        let z = |a: f64| part.iter().filter(|q| (q.0 - a).abs() < 1e-6).map(|q| q.1).fold(f64::NEG_INFINITY, f64::max);
                        (j > 0).then(|| [P2(a0, z(a0)), P2(a1, z(a1))])
                    } else {
                        let edge = part.iter().filter(|q| (q.1 - (under.at(plan(q.0)) + rise * t)).abs() < 1e-6).map(|q| q.0);
                        let (a0, a1) = edge.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), a| (lo.min(a), hi.max(a)));
                        let at = |a: f64| P2(a, under.at(plan(a)) + rise * t);
                        (j > 0 && a1 - a0 > 1e-6).then(|| [at(a0), at(a1)])
                    };
                    if let Some(line) = line_top.filter(|l| l.iter().all(|q| q.1.is_finite())) {
                        d.part(Part::Pattern);
                        d.line(&line, Pen::PROJECTION, INK, false);
                        d.part(Part::Cut);
                    }
                }
            }
            continue;
        }
        let layers = match m.elements.get(owner) {
            Some(Element::Floor(f)) => m.type_layers("floor", &f.type_name),
            Some(Element::Roof(r)) => m.type_layers("roof", &r.type_name),
            Some(Element::Ceiling(c)) => m.type_layers("ceiling", &c.type_name),
            _ => continue,
        };
        let total: f64 = layers.iter().map(|l| l.thickness).sum();
        if total <= 0.0 {
            continue;
        }
        // A shaped floor's or roof's over a level underside: the layers above its variable one from the top, those below it
        // from the bottom, the variable one between; any other's in proportion to their thicknesses.
        let variable = m.variable_under(owner);
        d.owner = Some(owner);
        for r in rings {
            let Some([a0, b0, b1, a1]) = quad(r) else { continue };
            // Where each layer starts down from the top at each end.
            let down = |top: P2, bottom: P2| {
                let depth = top.1 - bottom.1;
                crate::model::Variable::bounds(variable, layers, depth)
                    .into_iter()
                    .map(|x| if depth.abs() > 1e-9 { top + (bottom - top) * (x / depth) } else { top })
                    .collect::<Vec<P2>>()
            };
            let (at_a, at_b) = (down(a1, a0), down(b1, b0));
            for (k, layer) in layers.iter().enumerate() {
                let (Some(&p), Some(&q), Some(&p2), Some(&q2)) = (at_a.get(k), at_b.get(k), at_a.get(k + 1), at_b.get(k + 1)) else {
                    continue;
                };
                let room = (p.1 - p2.1).abs().min((q.1 - q2.1).abs()) * d.view.scale;
                cut_layer(&mut d, m, layer, &[p2, q2, q, p], (q - p).unit(), room);
                if k > 0 {
                    d.part(Part::Pattern);
                    d.line(&[p, q], Pen::PROJECTION, INK, false);
                    d.part(Part::Cut);
                }
            }
        }
    }
    for (mid, e) in lookup.rare("mass").filter(|id| look.shows(*id)).filter_map(|id| Some((id, m.elements.get(id)?))) {
        if cancelled() {
            return None;
        }
        if !cut_at_line {
            continue;
        }
        let Element::Mass(ms) = e else { continue };
        let (z0, z1) = m.span(ms.level, ms.base_offset, ms.top_level, ms.height);
        d.owner = Some(mid);
        // Lofted, where the line cuts its skin.
        if ms.lofted() {
            for line in
                massing::section_lines(&massing::tris(&ms.footprint(), &ms.top_ring(), (z0, z1)), v.start + u * first, u, last - first)
            {
                let line: Vec<P2> = line.into_iter().map(|q| P2(q.0 + first, q.1)).collect();
                d.dashed(&line, BY_CATEGORY, MASS, false);
            }
            continue;
        }
        for (s0, s1) in view3d::crossings(&ms.boundary, v.start, u) {
            let (a, b) = (s0.max(first), s1.min(last));
            if b - a > 1e-6 {
                d.dashed(&[P2(a, z0), P2(b, z0), P2(b, z1), P2(a, z1)], BY_CATEGORY, MASS, true);
            }
        }
    }
    // Each framing member cut, outlined over the layers' patterns: members of one material never run together.
    for (owner, ring) in &members {
        if cancelled() {
            return None;
        }
        d.owner = Some(*owner);
        d.sub(Some("framing"));
        d.line(ring, Pen::PROJECTION, INK, true);
        d.sub(None);
    }
    d.owner = None;
    d.part(Part::Projection);
    let (lo, hi) = shown_heights(m, work, &v, &look, cancelled)?;
    if v.crop.is_some() {
        let (a, b) = (d.view.px(P2(first, hi)), d.view.px(P2(last, lo)));
        d.crop(a, b, |_| false);
    }
    d.model_under_regions(m.elements.id(id));
    // Each level over as much of its extent as the view sees, named past its end.
    for (level, from, to) in level_spans(m, work, &v, &look, cancelled)? {
        if cancelled() {
            return None;
        }
        let (from, to) = (from.max(first), to.min(last));
        let Some(l) = m.level(level).filter(|l| from < to && ((lo..=hi).contains(&l.elevation) || v.crop.is_none())) else { continue };
        d.owner = Some(level);
        let (a, b) = (d.view.px(P2(from, l.elevation)), d.view.px(P2(to, l.elevation)));
        let dash = d.note_dash(&[12.0, 4.0]);
        d.stroke(vec![a, b], Pen::PROJECTION, INK, dash, false);
        let t = m.level_type(l);
        if t.symbol == crate::elevation_types::LevelSymbol::AnnotationFamily && t.heading.family.is_some() {
            let view = Some(m.guid(id));
            let owner = level_values(m, l, scale_of(m, id));
            if heading_family(&mut d, m, &t.heading, &owner, &m.level_heading_text(l), P2(to, l.elevation), 0.0, view, false) {
                continue;
            }
        }
        level_marker(&mut d, b, &t);
        let past = 8.0 + if t.symbol == crate::elevation_types::LevelSymbol::None { 0.0 } else { t.symbol_size as f32 };
        let k = d.px(sheet::DENSITY as f32);
        let gap = d.px(0.6 * sheet::DENSITY as f32);
        let tt = crate::elevation_types::ElevationLettering::lettering(&t);
        let (ox, oy) = (d.px(t.heading.text_offset[0] as f32), d.px(t.heading.text_offset[1] as f32));
        let mut label = |text: &str, above: bool| {
            let layout = crate::text::layout(&tt, text, &crate::text::styles(&tt, text, false, &[]));
            let w = label_width(&layout, text, k);
            let h = layout.size as f32 * k;
            // The lines stand clear of the level line by their own height, so a bigger type never reaches the other line.
            let y = if above { b.1 - gap - h / 2.0 } else { b.1 + gap + h / 2.0 };
            let at = (b.0 + d.px(past) + w / 2.0 + ox, y + oy);
            draw_label(&mut d, &layout, text, at, tt.color, k);
        };
        if t.heading.label.is_some() {
            label(&m.level_heading_text(l), false);
        } else {
            if t.show_name {
                label(&l.name, true);
            }
            let elevation = m.level_elevation_text(l);
            label(&elevation, false);
        }
        drop(label);
    }
    // Grids running into what it sees: across its line, reaching into its band (past its near clip, within its depth).
    let past = |q: P2| (q - v.start).dot(v.looking());
    for (grid_id, e) in lookup.grids().filter(|id| look.shows(*id)).filter_map(|id| Some((id, m.elements.get(id)?))) {
        if cancelled() {
            return None;
        }
        if let Element::Grid(g) = e
            && let Some(x) = geom::line_intersection(v.start, v.end, g.start, g.end)
            && past(g.start).max(past(g.end)) >= v.near.unwrap_or(0.0) - TOL
            && v.depth.is_none_or(|far| past(g.start).min(past(g.end)) <= far)
            && (first..=last).contains(&(x - v.start).dot(u))
        {
            let along = (x - v.start).dot(u);
            d.owner = Some(grid_id);
            grid(&mut d, m, g, P2(along, lo - GRID_PAST), P2(along, hi + GRID_PAST), Some(m.guid(id)));
        }
    }
    // Reference planes square to it (Revit's rule: their normal across the way it looks), their trace dashed green over
    // the whole frame and named at its end; one it looks straight at, or askew, has none.
    let look3 = v.looking();
    let mut lettered = Lettered::default();
    let (corner_a, corner_b) = (d.view.mm((0.0, 0.0)), d.view.mm((d.view.width as f32, d.view.height as f32)));
    let (lo_v, hi_v) =
        (P2(corner_a.0.min(corner_b.0), corner_a.1.min(corner_b.1)), P2(corner_a.0.max(corner_b.0), corner_a.1.max(corner_b.1)));
    for plane_id in m.rare("refplane") {
        if cancelled() {
            return None;
        }
        let Some(Element::RefPlane(rp)) = m.elements.get(plane_id).filter(|_| look.shows(plane_id)) else { continue };
        let n = rp.frame().z;
        if (n[0] * look3.0 + n[1] * look3.1).abs() > 1e-6 {
            continue;
        }
        // n·p = n·start over the view's (along, up): a·s + b·z = c.
        let (a, b) = (n[0] * u.0 + n[1] * u.1, n[2]);
        let c = n[0] * (rp.start[0] - v.start.0) + n[1] * (rp.start[1] - v.start.1) + n[2] * rp.start[2];
        let k = a * a + b * b;
        if k < 1e-12 {
            continue;
        }
        let foot = P2(a * c / k, b * c / k);
        let along = P2(-b, a) * (1.0 / k.sqrt());
        let far = 1e7;
        if let Some((p, q)) = clip(foot - along * far, foot + along * far, lo_v, hi_v) {
            // Drawn from its lower or left end, so the name sits at the top or the right.
            let (p, q) = if (q.1 - p.1).abs() > (q.0 - p.0).abs() {
                if q.1 < p.1 { (q, p) } else { (p, q) }
            } else if q.0 < p.0 {
                (q, p)
            } else {
                (p, q)
            };
            d.owner = Some(plane_id);
            let (pa, pb) = (d.view.px(p), d.view.px(q));
            d.stroke(vec![pa, pb], Pen::FINE, REFERENCE_PLANE, Some(vec![10.0, 5.0]), false);
            lettered.traces.push((plane_id, pa, pb));
        }
    }
    // Their names once every trace is known, in the order they were drawn: each inside the frame, by the end it reaches
    // (the trace runs to the frame's edge); crowded there, by the other end, inside the frame too, or beside the trace.
    for (plane_id, pa, pb) in lettered.traces.clone() {
        let Some(Element::RefPlane(rp)) = m.elements.get(plane_id) else { continue };
        d.owner = Some(plane_id);
        let len = (pb.0 - pa.0).hypot(pb.1 - pa.1).max(1e-3);
        let dir = ((pb.0 - pa.0) / len, (pb.1 - pa.1) / len);
        let h = d.px(10.0);
        let room = ((font::width(&rp.name, h) + d.px(16.0)) * dir.0.abs() + (h + d.px(16.0)) * dir.1.abs()).min(len / 2.0);
        let short = (pb.0 - dir.0 * room, pb.1 - dir.1 * room);
        let short_a = (pa.0 + dir.0 * room, pa.1 + dir.1 * room);
        plane_name_px(&mut d, [(pa, short), (pb, short_a)], &rp.name, &mut lettered);
    }
    d.owner = None;
    cut_traces(&mut d, &lettered);
    if cancelled() {
        return None;
    }
    Some(d)
}

/// A reference plane's name, lettered beyond its end `b` (from `a`), in model points; by its other end, or beside its line,
/// where a name lettered before is in the way ([`plane_name_px`]).
pub(super) fn plane_name(d: &mut Drawing, a: P2, b: P2, name: &str, lettered: &mut Lettered) {
    let (pa, pb) = (d.view.px(a), d.view.px(b));
    plane_name_px(d, [(pa, pb), (pb, pa)], name, lettered);
}

/// A family's reference lines over a drawing of one of its views (F4), each from one end to the other in the view's
/// millimetres: solid, in the reference planes' green and the thinnest pen, thinner than a plane's dashed trace, as Revit
/// draws them. One seen end on (shorter than a pixel) has nothing to draw. They are owned by nothing: not picked.
pub(crate) fn reference_lines(d: &mut Drawing, lines: &[(P2, P2)]) {
    d.own(None);
    d.part(Part::Projection);
    for &(a, b) in lines {
        let (pa, pb) = (d.view.px(a), d.view.px(b));
        if (pb.0 - pa.0).hypot(pb.1 - pa.1) >= 1.0 {
            d.stroke(vec![pa, pb], Pen::HAIRLINE, REFERENCE_PLANE, None, false);
        }
    }
}

/// What a drawing's reference-plane names are placed among: the boxes the names lettered so far take up, in pixels
/// (`[left, top, right, bottom]`), and every plane's trace it draws, each with its plane, in pixels.
#[derive(Default)]
pub(super) struct Lettered {
    pub(super) boxes: Vec<[f32; 4]>,
    pub(super) traces: Vec<Trace>,
}

/// A reference plane's trace in a drawing: the plane, and its ends in pixels.
pub(super) type Trace = (Id, (f32, f32), (f32, f32));

/// How many steps along its trace a crowded reference plane's name is tried at, beside it, by each end and on each side.
pub(super) const NAME_STEPS: usize = 3;

/// A reference plane's name, in the planes' green, lettered just beyond the end of its trace (pixels): `ends[0]` the end it
/// goes by alone, `ends[1]` the other, each as (from, to), lettered beyond `to`. Where it would overlap a name `lettered`
/// before, as two planes close together would have them, it goes beyond the other end; crowded there too, it goes beside
/// its trace, its box a hair off the line just inside an end: by the first end, on one side then the other, then by the
/// other end, then a name's extent and a gap further in, [`NAME_STEPS`] times. The first place clear of the other names and
/// of the other planes' traces inside the picture is taken (else the first clear of the names inside it, else the first
/// clear of them; else where it goes alone). Where a trace runs on under a name (its own beyond its end, in an elevation
/// whose traces reach the frame), [`cut_traces`] stops it short of the name. So a name always touches its own plane's line, never stands
/// where it could be read as another's, and a plane alone is named as it always was.
pub(super) fn plane_name_px(d: &mut Drawing, ends: [((f32, f32), (f32, f32)); 2], name: &str, lettered: &mut Lettered) {
    if name.is_empty() {
        return;
    }
    let h = d.px(10.0);
    let w = font::width(name, h);
    let (gap, hair) = (d.px(6.0), d.px(2.0));
    let axes = |e: usize| {
        let (a, b) = ends[e];
        let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
        (b, ((b.0 - a.0) / len, (b.1 - a.1) / len))
    };
    let boxed = |at: (f32, f32)| (at, [at.0 - w / 2.0, at.1 - h / 2.0, at.0 + w / 2.0, at.1 + h / 2.0]);
    // Beyond each end, along the trace: for an upright trace, its half height is enough.
    let beyond = |e: usize| {
        let (b, dir) = axes(e);
        let reach = (w / 2.0 + gap) * dir.0.abs() + (h / 2.0 + gap) * dir.1.abs();
        boxed((b.0 + dir.0 * reach, b.1 + dir.1 * reach))
    };
    // Beside the trace by end `e`, on `side` (1 or -1), `n` steps in from it.
    let beside = |e: usize, side: f32, n: usize| {
        let (b, dir) = axes(e);
        let across = (-dir.1 * side, dir.0 * side);
        let along = (w / 2.0) * dir.0.abs() + (h / 2.0) * dir.1.abs();
        let off = (w / 2.0) * across.0.abs() + (h / 2.0) * across.1.abs() + hair;
        let back = along + (2.0 * along + gap) * n as f32;
        boxed((b.0 - dir.0 * back + across.0 * off, b.1 - dir.1 * back + across.1 * off))
    };
    let mut places = vec![beyond(0), beyond(1)];
    for n in 0..NAME_STEPS {
        for e in 0..2 {
            places.extend([beside(e, 1.0, n), beside(e, -1.0, n)]);
        }
    }
    let clear = |r: &[f32; 4]| lettered.boxes.iter().all(|o| r[2] <= o[0] || o[2] <= r[0] || r[3] <= o[1] || o[3] <= r[1]);
    // Moved, a name also keeps off every other plane's trace, so it can't be read as that one's.
    let own = d.owner;
    let apart =
        |r: &[f32; 4]| clear(r) && !lettered.traces.iter().any(|(id, a, b)| Some(*id) != own && clips(*a, *b, (r[0], r[1]), (r[2], r[3])));
    let (width, height) = (d.view.width as f32, d.view.height as f32);
    let inside = |r: &[f32; 4]| r[0] >= 0.0 && r[1] >= 0.0 && r[2] <= width && r[3] <= height;
    let (at, r) = if clear(&places[0].1) {
        places[0]
    } else {
        places
            .iter()
            .find(|(_, r)| apart(r) && inside(r))
            .or_else(|| places.iter().find(|(_, r)| clear(r) && inside(r)))
            .or_else(|| places.iter().find(|(_, r)| clear(r)))
            .copied()
            .unwrap_or(places[0])
    };
    lettered.boxes.push(r);
    d.text(name, at, h, REFERENCE_PLANE);
}

/// Every reference plane's trace of `d` cut where a name `lettered` lies on it, a gap round the name: a trace stops short of
/// its own name, as Revit's runs up to it, and passes under no other plane's.
pub(super) fn cut_traces(d: &mut Drawing, lettered: &Lettered) {
    if lettered.boxes.is_empty() {
        return;
    }
    // A gap round the name, however small the view letters it.
    let gap = d.px(3.0).max(4.0);
    let boxes: Vec<[f32; 4]> = lettered.boxes.iter().map(|r| [r[0] - gap, r[1] - gap, r[2] + gap, r[3] + gap]).collect();
    for i in 0..d.prims.len() {
        let Prim::Line { pts, dash: Some(_), color, .. } = &d.prims[i] else { continue };
        if *color != REFERENCE_PLANE || pts.len() != 2 || d.parts.get(i) == Some(&Part::Text) {
            continue;
        }
        let (a, b) = (pts[0], pts[1]);
        // The parts of the line, 0 to 1 along it, inside each box.
        let mut out: Vec<(f32, f32)> = Vec::new();
        for r in &boxes {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let (mut t0, mut t1) = (0.0f32, 1.0f32);
            let mut hit = true;
            for (p, q) in [(-dx, a.0 - r[0]), (dx, r[2] - a.0), (-dy, a.1 - r[1]), (dy, r[3] - a.1)] {
                if p == 0.0 {
                    if q < 0.0 {
                        hit = false;
                    }
                } else if p < 0.0 {
                    t0 = t0.max(q / p);
                } else {
                    t1 = t1.min(q / p);
                }
            }
            if hit && t0 < t1 {
                out.push((t0, t1));
            }
        }
        if out.is_empty() {
            continue;
        }
        out.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut keep: Vec<(f32, f32)> = Vec::new();
        let mut from = 0.0f32;
        for (t0, t1) in out {
            if t0 > from {
                keep.push((from, t0));
            }
            from = from.max(t1);
        }
        if from < 1.0 {
            keep.push((from, 1.0));
        }
        let at = |t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        // A stub left between a name and the frame's edge goes too: the trace ends at its name.
        let least = d.px(16.0).max(12.0);
        let mut pieces =
            keep.into_iter().filter(|(t0, t1)| (t1 - t0) * (b.0 - a.0).hypot(b.1 - a.1) > least).map(|(t0, t1)| vec![at(t0), at(t1)]);
        let Some(first) = pieces.next() else { continue };
        let rest: Vec<Vec<(f32, f32)>> = pieces.collect();
        let template = d.prims[i].clone();
        if let Prim::Line { pts, .. } = &mut d.prims[i] {
            *pts = first;
        }
        let (owner, part, pen, sub) = (d.owners[i], d.parts[i], d.pens.get(i).copied().flatten(), d.subs.get(i).copied().flatten());
        for piece in rest {
            let Prim::Line { width, color, dash, closed, .. } = template.clone() else { continue };
            d.subs.resize(d.prims.len(), None);
            d.subs.push(sub);
            d.prims.push(Prim::Line { pts: piece, width, color, dash, closed });
            d.owners.push(owner);
            d.parts.push(part);
            d.pens.push(pen);
        }
    }
}

pub(super) fn section_finish(m: &Model, id: Id, d: Drawing) -> Drawing {
    let view = d.view;
    section_finish_cancellable(m, id, d, &|| false).unwrap_or_else(|| Drawing::new(view))
}

pub(super) fn section_finish_cancellable(m: &Model, id: Id, mut d: Drawing, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Drawing> {
    if cancelled() {
        return None;
    }
    let Some(v) = m.section_geometry(id) else { return Some(d) };
    let (lookup, look, view) = (m.lookup(), Look::of(m, id), d.view);
    // A detail of a section keeps its annotation in its parent's coordinates: its own view starts where its region does,
    // so what is drawn in it moves back by that much.
    let shift = match m.elements.get(id) {
        Some(Element::DetailView(dv)) => dv.region[0].0,
        _ => 0.0,
    };
    d.view.cx += shift;
    // What is drawn in it, from what points at it: its regions, notes, details and spot elevations.
    let own: Vec<(Id, &Element)> =
        lookup.referrers(&m.guid(id)).filter(|id| look.shows(*id)).filter_map(|id| Some((id, m.elements.get(id)?))).collect();
    // Filled regions over the model, under the annotation.
    for &(nid, e) in &own {
        if cancelled() {
            return None;
        }
        if let Element::FilledRegion(r) = e
            && m.same(r.view, id)
        {
            d.owner = Some(nid);
            filled_region(&mut d, m, r);
        }
    }
    for &(nid, e) in &own {
        if cancelled() {
            return None;
        }
        d.owner = Some(nid);
        match e {
            Element::Text(n) if m.same(n.view, id) => note(&mut d, m, n),
            Element::Annotation(a) if m.same(a.view, id) => annotation_symbol(&mut d, m, a, false),
            Element::Table(t) if m.same(t.view, id) => table::draw(&mut d, m, t),
            Element::Dimension(dm) if dm.view.is_some_and(|v| m.same(v, id)) => dimension(&mut d, m, dm),
            Element::DetailLine(l) if m.same(l.view, id) => detail_line(&mut d, m, l),
            Element::RepeatingDetail(r) if m.same(r.view, id) => detail_members(&mut d, m, &r.members(m)),
            // Its callouts' boundaries and marks, in the section or elevation they are fragments of.
            Element::DetailView(dv) if m.same(dv.parent, id) => {
                detail_boundary(&mut d, dv);
                detail_mark(&mut d, dv);
            }
            // A spot slope reads a plan's floor or roof; a section has none to show.
            Element::Spot(sp) if m.same(sp.view, id) && !sp.slope => {
                let z = m.spot_value(sp).unwrap_or(sp.at.1);
                let anchor = P2(sp.at.0, z);
                let at = d.view.px(anchor);
                spot_mark(&mut d, m, sp, at, anchor);
            }
            _ => {}
        }
    }
    // The model's own marks are in the detail's coordinates, not its parent's.
    d.view.cx -= shift;
    // Site's three points, where the view's graphics show them: along the line from its start, and up.
    let graphics = crate::graphics::graphics_of(m, id).map_or_else(Default::default, |g| g.resolved(m).into_owned());
    let u = (v.end - v.start).unit();
    origin_marks(&mut d, m, |c| !graphics.hides(c), |q: [f64; 3]| Some(P2((P2(q[0], q[1]) - v.start).dot(u), q[2])));
    d.owner = None;
    d.by_category(|o, sub| style_of(m, o, sub));
    look.dress(&mut d);
    d.weigh(|o| annotates(m, o));
    let at = (24.0 + font::width(&v.name, 16.0) / 2.0, view.height as f32 - 26.0);
    d.text_turned(&v.name, at, 16.0, 0.0, INK);
    (!cancelled()).then_some(d)
}

/// Section or elevation `id` through `view`, as a PNG: its picture, and its drawing over it.
pub fn section_png(m: &Model, id: impl Key, view: View) -> Result<Vec<u8>, String> {
    section_png_noted(m, id, view).map(|(png, _)| png)
}

/// [`section_png`], and what its drawing could not draw as asked ([`Drawing::notes`]).
pub fn section_png_noted(m: &Model, id: impl Key, view: View) -> Result<(Vec<u8>, Vec<String>), String> {
    let w = SectionWork::new(m);
    let image = section_picture_in(m, &w, id, view, &[]).ok_or_else(|| format!("{id} is not a section or an elevation"))?;
    let size = tiny_skia::IntSize::from_wh(image.width, image.height).ok_or("the image size is out of range")?;
    let drawing = section_in(m, &w, id, view, annotation(m, id, view), scale_of(m, id), Some(&image));
    let mut pm = Pixmap::from_vec(image.rgba, size).ok_or("the image size is out of range")?;
    paint(&mut pm, &drawing, Transform::identity(), None);
    Ok((pm.encode_png().map_err(|e| e.to_string())?, drawing.notes))
}

/// The plan of `level` as `view` shows it: what a canvas that pans and zooms draws.
pub fn draw(m: &Model, level: impl Key, view: View) -> Drawing {
    draw_plan(m, level, view, false, annotation(m, level, view), scale_of(m, level), false)
}

/// [`draw`] of what may show near `view`: the elements whose boxes in plan meet what it shows grown by its own size each way
/// (and [`NEAR_SLACK`]), and every one of no box (rooms, annotation, the kinds a project has few of). Within that the drawing
/// is the whole plan's, so a view moved by less than its size still shows the plan; farther, nothing. The window draws this:
/// a tower's storey zoomed in on a room drew every one of its ten thousand elements at each edit.
pub fn draw_near(m: &Model, level: impl Key, view: View) -> Drawing {
    draw_plan_near(m, level, view, false, annotation(m, level, view), scale_of(m, level), false, near_box(&view))
}

/// [`draw_near`], or [`draw_ceiling_near`] where `ceiling`, drawn again from `kept`, the draw of the same view before, where it can:
/// what an edit changed drawn again, and what is near it or points at it, the rest kept. The same drawing either makes, primitive
/// for primitive; and what to draw the next from. A tower's storey edited where all of it shows drew its seventy thousand
/// primitives again at each edit.
pub fn draw_near_kept(
    m: &std::sync::Arc<Model>,
    level: impl Key,
    view: View,
    ceiling: bool,
    kept: Option<PlanKept>,
) -> (Drawing, PlanKept) {
    let how = again::How {
        key: m.guid(level),
        view,
        up: ceiling,
        k: annotation(m, level, view),
        n: scale_of(m, level),
        titled: false,
        near: near_box(&view),
    };
    again::draw_kept(m, how, kept)
}

/// [`draw_ceiling`] of what may show near `view`, as [`draw_near`].
pub fn draw_ceiling_near(m: &Model, level: impl Key, view: View) -> Drawing {
    draw_plan_near(m, level, view, true, annotation(m, level, view), scale_of(m, level), false, near_box(&view))
}

/// How far past its box an element may draw in a plan, mm: a door's swing, a mitre, a symbol past its form.
pub(super) const NEAR_SLACK: f64 = 3000.0;

/// What `view` shows in plan, grown by its own size each way and [`NEAR_SLACK`]; none where it isn't finite.
pub(super) fn near_box(view: &View) -> Option<[f64; 4]> {
    let (w, h) = (view.width as f32, view.height as f32);
    let corners = [view.mm((0.0, 0.0)), view.mm((w, 0.0)), view.mm((0.0, h)), view.mm((w, h))];
    let lo = corners.iter().fold(P2(f64::INFINITY, f64::INFINITY), |a, p| P2(a.0.min(p.0), a.1.min(p.1)));
    let hi = corners.iter().fold(P2(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| P2(a.0.max(p.0), a.1.max(p.1)));
    let (gx, gy) = (hi.0 - lo.0 + NEAR_SLACK, hi.1 - lo.1 + NEAR_SLACK);
    let b = [lo.0 - gx, lo.1 - gy, hi.0 + gx, hi.1 + gy];
    b.iter().all(|v| v.is_finite()).then_some(b)
}

/// Those of `elements` whose boxes in plan meet `near` ([`plan_box`]), and those of no box, in order; all of them, none.
/// Each asked on its own, on every core.
pub(super) fn near_only<'a>(m: &Model, elements: Vec<(Id, &'a Element)>, near: Option<[f64; 4]>) -> Vec<(Id, &'a Element)> {
    use rayon::prelude::*;
    let Some(b) = near else { return elements };
    let meets = |x: [f64; 4]| x[0] <= b[2] && b[0] <= x[2] && x[1] <= b[3] && b[1] <= x[3];
    // A component of no parameters of its own has its type's box, placed: found once for each type, not for each one.
    let mut types: Vec<(&str, &str)> = elements
        .iter()
        .filter_map(|(_, e)| match e {
            Element::Component(c) if c.params.is_empty() && c.adaptive.is_none() => Some((c.family.as_str(), c.type_name.as_str())),
            _ => None,
        })
        .collect();
    types.sort_unstable();
    types.dedup();
    let local: std::collections::HashMap<(&str, &str), Option<[crate::view3d::P3; 2]>> = types
        .into_par_iter()
        .map(|(family, type_name)| {
            let found = m.families.get(family).filter(|f| f.adaptive.is_none()).and_then(|f| {
                let values = f.values(type_name, &std::collections::BTreeMap::new()).ok()?;
                f.conservative_bounds(&values)
            });
            ((family, type_name), found)
        })
        .collect();
    let of = |id: Id, e: &Element| match e {
        Element::Component(c) if c.params.is_empty() && c.adaptive.is_none() => {
            match local.get(&(c.family.as_str(), c.type_name.as_str())).copied().flatten().map(|b| crate::bounds::place_component(m, c, b))
            {
                Some(crate::bounds::Bounds::Box([lo, hi])) => {
                    Some([lo[0], lo[1], hi[0], hi[1]]).filter(|b| b.iter().all(|v| v.is_finite()))
                }
                _ => None,
            }
        }
        _ => plan_box(m, id, e),
    };
    elements.into_par_iter().filter(|(id, e)| of(*id, e).is_none_or(meets)).collect()
}

/// The box an element takes in plan, `[x0, y0, x1, y1]`, before what [`NEAR_SLACK`] allows: a wall's location line and
/// thickness, a door's or window's wall's, a floor's, ceiling's or roof's outline, a column's, run's or component's box;
/// none for the rest, which a plan near a view draws whatever it is.
pub(super) fn plan_box(m: &Model, id: Id, e: &Element) -> Option<[f64; 4]> {
    let of_wall = |w: &crate::model::Wall| {
        let [lo, hi] = walls::Axis::of(w).extent();
        let t = m.thickness(w).abs();
        [lo.0.min(hi.0) - t, lo.1.min(hi.1) - t, lo.0.max(hi.0) + t, lo.1.max(hi.1) + t]
    };
    let of_ring = |ring: &[P2]| {
        let first = ring.first()?;
        Some(ring.iter().fold([first.0, first.1, first.0, first.1], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]))
    };
    let b = match e {
        Element::Wall(w) => Some(of_wall(w)),
        Element::Door(o) | Element::Window(o) => m.wall(o.host).map(of_wall),
        Element::Floor(f) => of_ring(&f.boundary),
        Element::Ceiling(c) => of_ring(&c.boundary),
        Element::Roof(r) => of_ring(&r.boundary),
        // A tag stands at its host's anchor and its own offset from it; its lettering past that is the slack's.
        Element::Tag(t) => m.anchor(t.host).map(|at| {
            let to = at + t.offset;
            [at.0.min(to.0), at.1.min(to.1), at.0.max(to.0), at.1.max(to.1)]
        }),
        _ if e.column().is_some() || e.run().is_some() || matches!(e, Element::Component(_)) => match crate::bounds::primitive(m, id) {
            crate::bounds::Bounds::Box([lo, hi]) => Some([lo[0], lo[1], hi[0], hi[1]]),
            _ => None,
        },
        _ => None,
    };
    b.filter(|b| b.iter().all(|v| v.is_finite()))
}

/// The reflected ceiling plan of `level` fitted into `width` x `height` px.
pub fn ceiling_plan(m: &Model, level: impl Key, width: u32, height: u32) -> Drawing {
    let level = m.guid(level);
    let view = fit_turned(&plan_shows(m, level), width, height, scale_of(m, level), view_angle(m, level));
    draw_plan(m, level, view, true, annotation(m, level, view), scale_of(m, level), true)
}

/// The reflected ceiling plan of `level` as `view` shows it: cut [`CEILING_CUT`] above the level
/// (over the doors) and looking up, at the ceilings up to the level above, as a floor plan lies
/// (not mirrored). Its grids and its sections' marks; no annotation of the floor plan's.
pub fn draw_ceiling(m: &Model, level: impl Key, view: View) -> Drawing {
    draw_plan(m, level, view, true, annotation(m, level, view), scale_of(m, level), false)
}

/// How big the annotation of view `id` is drawn through `view`, times the size it is laid out at. A view with a scale
/// holds it as paper at that scale would: its lettering and marks a fixed size on paper, which `scale` mm of the model per
/// mm of paper and `view` showing `view.scale` pixels to the mm make of it ([`sheet::DENSITY`] pixels to a mm of paper); on
/// a sheet, where the viewport sets the scale, it is 1. A view with no scale of its own is at the units' default
/// ([`crate::units::Units::default_scale`]). A shortcut: clamped to a tenth and ten times, so a hostile scale or zoom
/// can't draw lettering a screen tall; widen it if a plan at 1 : 10000 on screen wants more. The pens aren't clamped
/// ([`paper_of`], [`Drawing::width`]): a line is as wide as on the paper the view stands for, however far in or out.
pub fn annotation(m: &Model, id: impl Key, view: View) -> f32 {
    annotation_of(scale_of(m, id), view.scale)
}

/// [`annotation`] for a view at scale 1 : `n` shown at `scale` pixels to the mm.
pub(super) fn annotation_of(n: f64, scale: f64) -> f32 {
    (n * scale / sheet::DENSITY).clamp(0.1, 10.0) as f32
}

/// A dash, 2 mm on and 1 mm off on the paper.
pub(crate) const DASHED: [f32; 2] = [10.0, 5.0];

/// `pattern`'s on and off lengths, pixels of a sheet's drawing, at `k` times them: none, so a solid line, where a repeat would be
/// under two pixels or isn't a number, as a line pattern's is.
pub(crate) fn on_paper(pattern: &[f32], k: f32) -> Option<Vec<f32>> {
    let dash: Vec<f32> = pattern.iter().map(|x| x * k).collect();
    let repeat: f32 = dash.iter().sum();
    (repeat.is_finite() && repeat >= 2.0 && dash.iter().all(|x| *x >= 0.0)).then_some(dash)
}

/// [`annotation_of`] unclamped, what sizes the pens: but for a hostile scale or zoom, 0 (a hairline) when it isn't a
/// number and no more than a million.
pub(super) fn paper_of(n: f64, scale: f64) -> f32 {
    let k = n * scale / sheet::DENSITY;
    if k.is_finite() && k > 0.0 { k.min(1e6) as f32 } else { 0.0 }
}

/// The level of detail view `id` draws at: its own, or its template's where that controls it.
pub(super) fn detail_of(m: &Model, id: impl Key) -> Detail {
    crate::graphics::graphics_of(m, id).map_or_else(Detail::default, |g| g.resolved(m).detail)
}

/// Plan `level` as `draw` draws it, its annotation `k` times the size it is laid out at: a sheet's, at paper size.
pub fn draw_at(m: &Model, level: impl Key, view: View, k: f32) -> Drawing {
    draw_plan(m, level, view, false, k, f64::from(k) * sheet::DENSITY / view.scale, false)
}

/// What detail view `id` shows of its parent: its region.
pub(crate) fn detail_extent(m: &Model, id: impl Key) -> Option<[P2; 2]> {
    match m.elements.get(id)? {
        Element::DetailView(v) => Some(v.region),
        _ => None,
    }
}

/// Detail view `id` fitted into `width` x `height` px: a fragment of a plan, cropped to its region, or of a section or an
/// elevation, from its region along the parent line and its heights.
pub fn detail_fit(m: &Model, id: impl Key, width: u32, height: u32) -> View {
    if m.plan_level(id).is_some() {
        let pts: Vec<P2> = detail_extent(m, id).map(|[lo, hi]| vec![lo, hi]).unwrap_or_else(|| plan_extent(m, id));
        fit(&pts, width, height, scale_of(m, id))
    } else {
        section_fit(m, id, width, height)
    }
}

/// Detail view `id` through `view`: a fragment of a plan at the view's crop, annotated in the parent's coordinates, or the
/// section or elevation it is a fragment of.
pub fn detail(m: &Model, id: impl Key, view: View) -> Drawing {
    if m.plan_level(id).is_some() {
        draw_plan(m, id, view, false, annotation(m, id, view), scale_of(m, id), true)
    } else {
        section(m, id, view)
    }
}

/// Detail view `id` as a sheet draws it, its annotation `k` times the size it is laid out at.
pub fn detail_at(m: &Model, id: impl Key, view: View, k: f32) -> Drawing {
    if m.plan_level(id).is_some() {
        draw_plan(m, id, view, false, k, f64::from(k) * sheet::DENSITY / view.scale, false)
    } else {
        section_at(m, id, view, k)
    }
}

/// The points of the scans a plan sees, from its cut plane down to its view depth, as Revit draws a point cloud in plan: from
/// above, each a dot [`view3d::DOT`] pixels wide in its colour (or the view's), the highest at each pixel on top, no more than
/// [`view3d::DRAWN`] of them among the scans. Each scan is one picture, no bigger than its dots and clear where it has none, so
/// it picks where its points are.
pub(super) fn scans(d: &mut Drawing, m: &Model, range: &PlanRange, look: &Look) {
    let placed: Vec<(Id, &crate::model::PointCloud, &crate::cloud::Cloud)> = m
        .rare("pointcloud")
        .into_iter()
        .filter_map(|id| Some((id, m.elements.get(id)?)))
        .filter_map(|(id, e)| match e {
            Element::PointCloud(pc) if look.shows(id) => Some((id, pc, m.clouds.get(&pc.cloud)?)),
            _ => None,
        })
        .collect();
    let step = view3d::every(placed.iter().map(|(_, _, c)| c.len()).sum());
    let (w, h) = (i64::from(d.view.width), i64::from(d.view.height));
    let (dot, half) = (view3d::DOT as i64, view3d::DOT as f64 / 2.0);
    let grey = Rgb(crate::cloud::GREY, crate::cloud::GREY, crate::cloud::GREY);
    for (id, pc, cloud) in placed {
        let place = m.cloud_place(pc);
        let colours = cloud.colours();
        // Each point it sees: its dot's corner, px, its height and its colour.
        let mut seen: Vec<(i64, i64, f64, Rgb)> = Vec::new();
        for (i, p) in cloud.points().iter().enumerate().step_by(step) {
            let [x, y, z] = place(*p);
            if !(range.depth - TOL..=range.cut).contains(&z) {
                continue;
            }
            let (px, py) = d.view.px(P2(x, y));
            let (x0, y0) = ((f64::from(px) - half).round(), (f64::from(py) - half).round());
            if !(x0 > -(dot as f64) && y0 > -(dot as f64) && x0 < w as f64 && y0 < h as f64) {
                continue;
            }
            let base = colours.and_then(|c| c.get(i)).map_or(grey, |c| Rgb(c[0], c[1], c[2]));
            seen.push((x0 as i64, y0 as i64, z, look.surface(id, base)));
        }
        let Some((lo, hi)) = seen.iter().fold(None, |b: Option<((i64, i64), (i64, i64))>, &(x, y, ..)| {
            let ((x0, y0), (x1, y1)) = b.unwrap_or(((x, y), (x, y)));
            Some(((x0.min(x), y0.min(y)), (x1.max(x), y1.max(y))))
        }) else {
            continue;
        };
        let (lo, hi) = ((lo.0.max(0), lo.1.max(0)), ((hi.0 + dot).min(w), (hi.1 + dot).min(h)));
        let (pw, ph) = ((hi.0 - lo.0).max(0) as usize, (hi.1 - lo.1).max(0) as usize);
        let mut top = vec![f64::NEG_INFINITY; pw * ph];
        let mut rgba = vec![0; pw * ph * 4];
        for (x0, y0, z, c) in seen {
            for py in y0.max(lo.1)..(y0 + dot).min(hi.1) {
                for px in x0.max(lo.0)..(x0 + dot).min(hi.0) {
                    let k = (py - lo.1) as usize * pw + (px - lo.0) as usize;
                    if let (Some(t), Some(out)) = (top.get_mut(k), rgba.get_mut(4 * k..4 * k + 4))
                        && z > *t
                    {
                        *t = z;
                        out.copy_from_slice(&[c.0, c.1, c.2, 255]);
                    }
                }
            }
        }
        d.own(Some(id));
        d.push(Prim::Image { at: (lo.0 as f32, lo.1 as f32), width: pw as u32, height: ph as u32, rgba, ink: look.filled(id), angle: 0.0 });
    }
    d.own(None);
}

/// The images a plan shows, under its CAD drawings and the model, or with `front` those drawn over the model: those placed on
/// its level, in each of its plans or in this one only. A PDF's page the project holds as a drawing is drawn as its lines,
/// fills and pictures; any other image is its picture's pixels, the nearest to each of the view's. Each stands upright
/// whatever way the view is turned, mirrored as it says.
pub(super) fn images(d: &mut Drawing, m: &Model, key: crate::ids::Guid, level: crate::ids::Guid, look: &Look, front: bool) {
    for (id, e) in m.rare("image").into_iter().filter_map(|id| Some((id, m.elements.get(id)?))) {
        let Element::Image(im) = e else { continue };
        if im.front != front || im.level != level || im.view.is_some_and(|v| v != key) || !look.shows(id) {
            continue;
        }
        let Some(h) = im.height(m) else { continue };
        d.own(Some(id));
        let part = std::mem::replace(&mut d.part, Part::Picture);
        match m.pdfs.get(&im.picture) {
            Some(doc) if !doc.drawing().items.is_empty() => pdf_page(d, im, h, doc.drawing()),
            _ => picture_image(d, m, im, h),
        }
        d.part = part;
    }
    d.own(None);
}

/// Where a point of a placed image is in the view, px, from where it is across and down its picture, 0 to 1.
pub(super) fn image_px(view: View, im: &crate::model::PlacedImage, h: f64) -> impl Fn(f64, f64) -> (f32, f32) + use<> {
    let (left, top, w) = (im.at.0 - im.width / 2.0, im.at.1 + h / 2.0, im.width);
    let (fx, fy) = (im.flip_x, im.flip_y);
    move |u: f64, v: f64| {
        let (u, v) = (if fx { 1.0 - u } else { u }, if fy { 1.0 - v } else { v });
        view.px(P2(left + u * w, top - v * h))
    }
}

/// A placed image's picture, its pixels nearest to each of the view's.
pub(super) fn picture_image(d: &mut Drawing, m: &Model, im: &crate::model::PlacedImage, h: f64) {
    let Some(picture) = m.images.get(&im.picture) else { return };
    let (pw, ph, rgb) = picture.pixels();
    let (vw, vh) = (f64::from(d.view.width), f64::from(d.view.height));
    let (cx, cy) = d.view.px(im.at);
    let (w_px, h_px) = (im.width * d.view.scale, h * d.view.scale);
    let (x0, y0) = (f64::from(cx) - w_px / 2.0, f64::from(cy) - h_px / 2.0);
    // The part of it in the view, whole pixels.
    let (a, b) = (x0.max(0.0).floor(), y0.max(0.0).floor());
    let (c, dd) = ((x0 + w_px).min(vw).ceil(), (y0 + h_px).min(vh).ceil());
    if !(c > a && dd > b) || pw == 0 || ph == 0 {
        return;
    }
    let (cols, rows) = ((c - a) as usize, (dd - b) as usize);
    let mut rgba = Vec::with_capacity(cols * rows * 4);
    for y in 0..rows {
        let mut v = (b + y as f64 + 0.5 - y0) / h_px;
        if im.flip_y {
            v = 1.0 - v;
        }
        let v = (v * ph as f64).floor();
        for x in 0..cols {
            let mut u = (a + x as f64 + 0.5 - x0) / w_px;
            if im.flip_x {
                u = 1.0 - u;
            }
            let u = (u * pw as f64).floor();
            if u < 0.0 || v < 0.0 || u >= pw as f64 || v >= ph as f64 {
                rgba.extend([0, 0, 0, 0]);
                continue;
            }
            let i = (v as usize * pw + u as usize) * 3;
            rgba.extend([rgb[i], rgb[i + 1], rgb[i + 2], 255]);
        }
    }
    d.push(Prim::Image { at: (a as f32, b as f32), width: cols as u32, height: rows as u32, rgba, ink: false, angle: 0.0 });
}

/// A PDF's page placed: its fills, its lines (as wide as they print, scaled with the page, a pixel at least) and the pictures
/// in it, each left out where it lies outside the view.
pub(super) fn pdf_page(d: &mut Drawing, im: &crate::model::PlacedImage, h: f64, page: &crate::pdf_in::Drawing) {
    use crate::pdf_in::Item;
    let [pw, ph] = page.size;
    if pw <= 0.0 || ph <= 0.0 {
        return;
    }
    let px = image_px(d.view, im, h);
    let at = |p: &[f32; 2]| px(f64::from(p[0]) / pw, f64::from(p[1]) / ph);
    // Pixels for each of the page's points.
    let k = (im.width * d.view.scale / pw) as f32;
    let (vw, vh) = (d.view.width as f32, d.view.height as f32);
    let seen = |b: [f32; 4]| {
        let (p, q) = (at(&[b[0], b[1]]), at(&[b[2], b[3]]));
        let (x0, x1, y0, y1) = (p.0.min(q.0), p.0.max(q.0), p.1.min(q.1), p.1.max(q.1));
        x1 >= 0.0 && x0 <= vw && y1 >= 0.0 && y0 <= vh && (x1 - x0 >= 0.25 || y1 - y0 >= 0.25)
    };
    // Over white where it lets the paper through.
    let rgb = |c: [u8; 4]| {
        let a = u16::from(c[3]);
        let over = |v: u8| ((u16::from(v) * a + 255 * (255 - a)) / 255) as u8;
        Rgb(over(c[0]), over(c[1]), over(c[2]))
    };
    for item in &page.items {
        if !seen(item.bounds()) {
            continue;
        }
        match item {
            Item::Fill { rings, rgba, .. } => {
                let rings: Vec<Vec<(f32, f32)>> = rings.iter().map(|r| r.iter().map(at).collect()).collect();
                d.push(Prim::Fill { rings, color: rgb(*rgba) });
            }
            Item::Stroke { lines, rgba, width, dash, .. } => {
                let width = (width * k).max(1.0);
                let dash = dash.as_ref().map(|ds| ds.iter().map(|x| (x * k).max(0.5)).collect::<Vec<f32>>());
                for (pts, closed) in lines {
                    let pts: Vec<(f32, f32)> = pts.iter().map(at).collect();
                    d.push(Prim::Line { pts, width, color: rgb(*rgba), dash: dash.clone(), closed: *closed });
                }
            }
            Item::Image { w, h: ih, rgba, m: mm, local, .. } => pdf_picture(d, &at, *w, *ih, rgba, mm, *local),
        }
    }
}

/// A picture inside a PDF's page, at `mm` (its pixels' space to the page's points), drawn into the view by `at`, the view's
/// pixel nearest each of its own.
pub(super) fn pdf_picture(
    d: &mut Drawing,
    at: &dyn Fn(&[f32; 2]) -> (f32, f32),
    w: u32,
    h: u32,
    rgba: &[u8],
    mm: &[f64; 6],
    local: [f64; 2],
) {
    // Its corners in the view, and the way back from the view to its pixels.
    let page = |x: f64, y: f64| [(mm[0] * x + mm[2] * y + mm[4]) as f32, (mm[1] * x + mm[3] * y + mm[5]) as f32];
    let o = at(&page(0.0, 0.0));
    let ex = at(&page(local[0], 0.0));
    let ey = at(&page(0.0, local[1]));
    let (ax, ay, bx, by) = (f64::from(ex.0 - o.0), f64::from(ex.1 - o.1), f64::from(ey.0 - o.0), f64::from(ey.1 - o.1));
    let det = ax * by - ay * bx;
    if det.abs() < 1e-9 || w == 0 || h == 0 {
        return;
    }
    let far = (f64::from(ex.0 + ey.0 - o.0), f64::from(ex.1 + ey.1 - o.1));
    let xs = [f64::from(o.0), f64::from(ex.0), f64::from(ey.0), far.0];
    let ys = [f64::from(o.1), f64::from(ex.1), f64::from(ey.1), far.1];
    let (vw, vh) = (f64::from(d.view.width), f64::from(d.view.height));
    let x0 = xs.iter().copied().fold(f64::MAX, f64::min).max(0.0).floor();
    let x1 = xs.iter().copied().fold(f64::MIN, f64::max).min(vw).ceil();
    let y0 = ys.iter().copied().fold(f64::MAX, f64::min).max(0.0).floor();
    let y1 = ys.iter().copied().fold(f64::MIN, f64::max).min(vh).ceil();
    if !(x1 > x0 && y1 > y0) {
        return;
    }
    let (cols, rows) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut out = vec![0u8; cols * rows * 4];
    for r in 0..rows {
        for c in 0..cols {
            let (px, py) = (x0 + c as f64 + 0.5 - f64::from(o.0), y0 + r as f64 + 0.5 - f64::from(o.1));
            let s = (px * by - py * bx) / det;
            let t = (ax * py - ay * px) / det;
            if !(0.0..1.0).contains(&s) || !(0.0..1.0).contains(&t) {
                continue;
            }
            let (u, v) = ((s * f64::from(w)) as usize, (t * f64::from(h)) as usize);
            let i = (v * w as usize + u) * 4;
            let Some(p) = rgba.get(i..i + 4) else { continue };
            out[(r * cols + c) * 4..(r * cols + c) * 4 + 4].copy_from_slice(p);
        }
    }
    d.push(Prim::Image { at: (x0 as f32, y0 as f32), width: cols as u32, height: rows as u32, rgba: out, ink: false, angle: 0.0 });
}

/// The CAD drawings a plan shows, under all the rest but its scans, as Revit draws an import in the background: those placed on
/// its level, in each of its plans or in this one only, of the layers the import and the view show. Each entity is drawn in its
/// colour (the view's ink where it has none, or the import draws in black), its pen and its linetype; a solid hatch filled, a
/// patterned one as a pale fill of its colour; text lettered at its height, turned and aligned as the drawing has it.
pub(super) fn cad_imports(d: &mut Drawing, m: &Model, key: crate::ids::Guid, level: crate::ids::Guid, look: &Look) {
    use crate::dxf::{Horizontal, Shape, Vertical};
    // The view in model mm, to leave out what lies outside it.
    let (w, h) = (d.view.width as f32, d.view.height as f32);
    let view = [d.view.mm((0.0, 0.0)), d.view.mm((w, 0.0)), d.view.mm((w, h)), d.view.mm((0.0, h))];
    for (id, e) in m.rare("cadimport").into_iter().filter_map(|id| Some((id, m.elements.get(id)?))) {
        let Element::CadImport(ci) = e else { continue };
        if ci.level != level || ci.view.is_some_and(|v| v != key) || !look.shows(id) {
            continue;
        }
        let Some(cad) = m.cads.get(&ci.cad) else { continue };
        let place = crate::model::cad_place(ci);
        let Some([lo, hi]) = crate::dxf::union(view.map(|q| {
            let p = crate::model::cad_unplace(ci, q);
            [p, p]
        })) else {
            continue;
        };
        let seen = |b: [P2; 2]| b[0].0 <= hi.0 && b[1].0 >= lo.0 && b[0].1 <= hi.1 && b[1].1 >= lo.1;
        // Pixels to each of the drawing's units.
        let k = ci.scale * d.view.scale;
        let in_view = look.hidden_layers(&ci.cad);
        d.own(Some(id));
        for ent in &cad.dxf().entities {
            if !cad.shows(ent, &ci.hidden) || in_view.is_some_and(|l| l.contains(&ent.layer)) || !seen(ent.shape.bounds()) {
                continue;
            }
            let color = cad.color(ent, ci.colors).unwrap_or(INK);
            match &ent.shape {
                Shape::Text { at, height, angle, text, align, .. } => {
                    let px = (height * k) as f32;
                    if px < 1.0 {
                        continue;
                    }
                    let wide = f64::from(font::width(text, px)) / k;
                    let (u, v) =
                        (P2(angle.to_radians().cos(), angle.to_radians().sin()), P2(-angle.to_radians().sin(), angle.to_radians().cos()));
                    let left = match align.h {
                        Horizontal::Left => *at,
                        Horizontal::Center => *at - u * (wide / 2.0),
                        Horizontal::Right => *at - u * wide,
                    };
                    let base = match align.v {
                        Vertical::Baseline | Vertical::Bottom => left,
                        Vertical::Middle => left - v * (height / 2.0),
                        Vertical::Top => left - v * *height,
                    };
                    let middle = d.view.px(place(base + u * (wide / 2.0) + v * (height / 2.0)));
                    d.text_turned(text, middle, px, -((angle + ci.angle + d.view.angle).to_radians()) as f32, color);
                }
                Shape::Point(_) => {}
                Shape::Fill { rings, solid } => {
                    let rings: Vec<Vec<P2>> = rings.iter().map(|r| r.iter().map(|p| place(*p)).collect()).collect();
                    let fill = if *solid { color } else { Rgb(pale(color.0), pale(color.1), pale(color.2)) };
                    d.fill(&rings, fill);
                }
                shape => {
                    let dash = cad.dash(ent).map(|[a, b]| [(a * k) as f32, (b * k) as f32]).filter(|[a, b]| *a >= 1.0 && *b >= 1.0);
                    for (pts, closed) in crate::cad::paths(shape) {
                        let px = pts.iter().map(|p| d.view.px(place(*p))).collect();
                        d.stroke(px, cad.pen(ent), color, dash.map(|d| d.to_vec()), closed);
                    }
                }
            }
        }
    }
    d.own(None);
}

/// A channel of a colour most of the way to the paper: a patterned hatch's fill.
pub(super) fn pale(v: u8) -> u8 {
    v + (255 - v) / 4 * 3
}

/// A floor plan of `plan`, or `up`, its reflected ceiling plan; `titled`, with its name lettered at its bottom left (an image of
/// it has it; a window letters it itself over the canvas, and shows it in the view's tab, and a sheet has it under its viewport). Its annotation `k` times the size it
/// is laid out at, its pens the line weights' at 1 : `n`.
pub(super) fn draw_plan(m: &Model, plan: impl Key, view: View, up: bool, k: f32, n: f64, titled: bool) -> Drawing {
    draw_plan_near(m, plan, view, up, k, n, titled, None)
}

/// [`draw_plan`] of the elements whose boxes in plan meet `near` (mm, `[x0, y0, x1, y1]`) and those of no box; all, none.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_plan_near(
    m: &Model,
    plan: impl Key,
    view: View,
    up: bool,
    k: f32,
    n: f64,
    titled: bool,
    near: Option<[f64; 4]>,
) -> Drawing {
    let key = m.guid(plan);
    let d = draw_plan_among(m, key, view, up, k, n, titled, true, near);
    // Its twin, which tests hold it to: every element looked at, the walls joined through an index of every wall.
    #[cfg(test)]
    {
        let every = regions::uncounted(|| draw_plan_among(m, key, view, up, k, n, titled, false, near));
        let same = d.prims.len() == every.prims.len()
            && d.owners == every.owners
            && d.parts == every.parts
            && d.prims.iter().zip(&every.prims).all(|(a, b)| a.points() == b.points());
        assert!(same, "a plan drawn among the elements that may show in it isn't the plan drawn among every element");
    }
    d
}

/// [`draw_plan`] of plan `key`: with `among`, its passes look only at the elements that may show in it
/// ([`plan_elements`]), its walls joined through the model's lookup when it is made; else at every element, through an
/// index of every wall.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_plan_among(
    m: &Model,
    key: Guid,
    view: View,
    up: bool,
    k: f32,
    n: f64,
    titled: bool,
    among: bool,
    near: Option<[f64; 4]>,
) -> Drawing {
    let raw = plan_raw(m, key, view, up, k, n, among, near, None);
    plan_finish(m, key, up, titled, raw.d, &raw.underlay)
}

/// The passes of a plan's draw, in the order they draw: a primitive's pass is where a plan drawn again puts it ([`Drawing::stage`]).
pub(crate) mod stage {
    /// Its scans, pictures and CAD drawings, under all the rest: none of them an element a pass draws for.
    pub(crate) const BEHIND: u16 = 1;
    /// A floor's solid fills, under the rooms' colours ([`super::Drawing::solid_fills_under`]).
    pub(crate) const FLOOR_SOLID: u16 = 2;
    pub(crate) const ROOM_FILL: u16 = 3;
    pub(crate) const FLOOR: u16 = 4;
    pub(crate) const COMPONENT: u16 = 5;
    pub(crate) const SEEN: u16 = 6;
    pub(crate) const SLANT: u16 = 7;
    pub(crate) const RUN_LINE: u16 = 8;
    pub(crate) const OVERHEAD: u16 = 9;
    pub(crate) const CURTAIN_SEEN: u16 = 10;
    /// The walls' and columns' poché as one: of them all.
    pub(crate) const UNION: u16 = 11;
    pub(crate) const CUT_FILL: u16 = 12;
    pub(crate) const CUT_EDGE: u16 = 13;
    pub(crate) const HOLE: u16 = 14;
    pub(crate) const CURTAIN_CUT: u16 = 15;
    pub(crate) const LAYER: u16 = 16;
    pub(crate) const OPENING: u16 = 17;
    pub(crate) const PROJECTION: u16 = 18;
    pub(crate) const PROPERTY: u16 = 19;
    /// Pictures in front of the model.
    pub(crate) const FRONT: u16 = 20;
    /// The first pass over the model's layer ([`super::Drawing::model_under_regions`]).
    pub(crate) const REGION: u16 = 21;
    /// Site's origins: of no element a pass draws for.
    pub(crate) const ORIGIN: u16 = 22;
    pub(crate) const ANNOTATION: u16 = 23;
}

/// What a plan's draw makes before it is finished ([`plan_finish`]): its primitives, each of its pass and the element that pass
/// drew, and what drawing it again after an edit needs of it (`again.rs`).
pub(crate) struct Raw {
    pub(crate) d: Drawing,
    /// What it draws in its underlay, to be lightened.
    pub(crate) underlay: std::collections::BTreeSet<Id>,
    /// The elements its passes looked at, in order.
    pub(crate) elements: Vec<Id>,
    /// Its walls' and columns' cut outlines, in the order of `elements`.
    pub(crate) outlines: Vec<(Id, Vec<P2>)>,
    /// Their inked edges ([`cut_edges`]): of all, or of those drawn again and those next to them.
    pub(crate) edges: Vec<(Id, Vec<Vec<P2>>)>,
    /// Each room it drew, and the box of its region (none, unbounded or redundant).
    pub(crate) rooms: std::collections::BTreeMap<Id, Option<[f64; 4]>>,
    /// The rooms it filled with their colour.
    pub(crate) coloured: std::collections::BTreeSet<Id>,
    /// Whether it drew what only a whole draw draws as it should: a property line (clear of every room's label), or a note of
    /// lettering it couldn't draw; or a region drawn again whose model layer it couldn't put together.
    pub(crate) whole: bool,
}

/// What a plan drawn again draws again: its elements, those of them it draws again, and what it keeps of the draw before.
pub(crate) struct Redraw<'a, 'b> {
    pub(crate) elements: Vec<(Id, &'a Element)>,
    pub(crate) only: std::collections::HashSet<Id>,
    /// The cut outlines of the draw before but for those of `only`.
    pub(crate) outlines: Vec<(Id, Vec<P2>)>,
    /// Whether rooms it doesn't draw again have their colour.
    pub(crate) coloured: bool,
    /// Whether its scans, pictures and CAD drawings are drawn again.
    pub(crate) under: bool,
    /// The draw before, whose model layer is put together with what is drawn again before a filled region drawn again keeps its ink.
    pub(crate) base: Option<&'b mut again::Old>,
}

/// [`draw_plan_among`] before it is finished; with `redraw`, of only the elements it says, and the passes of no one element whose
/// elements may have changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_raw(
    m: &Model,
    key: Guid,
    view: View,
    up: bool,
    k: f32,
    n: f64,
    among: bool,
    near: Option<[f64; 4]>,
    redraw: Option<Redraw<'_, '_>>,
) -> Raw {
    // The plan's own guid says what it is: its graphics, range, crop and annotation; its level is what it shows of the model.
    let level = m.plan_level(key).map_or(key, |l| m.guid(l));
    let index = match m.derived.made(&m.elements) {
        Some(_) if among => None,
        _ => Some(walls::Index::new(m)),
    };
    let index = index.as_ref();
    let mut d = Drawing::new(view);
    (d.k, d.paper, d.detail, d.weights) = (k, paper_of(n, view.scale), detail_of(m, key), m.line_weights().at(n));
    let look = Look::of(m, key);
    let shown = |id: Id| look.shows(id);
    d.pattern_styles = look.pattern_styles();
    let range = plan_range_of(m, key, level, up);
    let mut components = crate::component_geometry::Components::new(m);
    let (elements, only, kept, coloured_others, under_again, base) = match redraw {
        Some(r) => (r.elements, Some(r.only), Some(r.outlines), r.coloured, r.under, r.base),
        // Near the view only, where it asks: what lies farther draws nothing it shows.
        None if among => (plan_elements(m, key, level, &range, up, &mut components, near), None, None, false, true, None),
        None => (near_only(m, m.elements.iter().map(|(id, e)| (*id, e)).collect(), near), None, None, false, true, None),
    };
    let drawn = |id: Id| only.as_ref().is_none_or(|o| o.contains(&id));
    // What its passes draw for: all its elements, or those drawn again.
    let mine: Vec<(Id, &Element)> = match &only {
        Some(o) => elements.iter().filter(|(id, _)| o.contains(id)).copied().collect(),
        None => Vec::new(),
    };
    let mine: &[(Id, &Element)] = if only.is_some() { &mine } else { &elements };
    let all = || mine.iter().map(|(id, e)| (id, *e));
    // What it sees between its bottom and its view depth: drawn as the rest is, then lightened (its underlay).
    let mut underlay: std::collections::BTreeSet<Id> = std::collections::BTreeSet::new();
    let mut whole = false;
    // The scans it sees, under all the rest; then its CAD drawings.
    d.stage(stage::BEHIND);
    if !up && under_again {
        scans(&mut d, m, &range, &look);
        images(&mut d, m, key, level, &look, false);
        cad_imports(&mut d, m, key, level, &look);
    }
    // A ceiling plan isn't cropped: the crop region is the floor plan's.
    let crop = m.shown_crop(key).filter(|_| !up);
    // Cropped, annotation shows whole while its anchor is inside the crop, and not at all outside it.
    let inside = |p: P2| crop.is_none_or(|[lo, hi]| (lo.0..=hi.0).contains(&p.0) && (lo.1..=hi.1).contains(&p.1));
    // Every room of the level is found among the same lines, which take each wall's joins and heights to find: once.
    let rooms = crate::rooms::Rooms::new(m);
    // Each room it shows: its region, or that it is redundant. Its colour is a fill of that region behind the model, as
    // Revit's colour fill is: under whatever stands in the room and under a floor's lines, and over a floor's solid fill.
    let mut bounded: std::collections::BTreeMap<Id, (Option<geom::Region>, bool)> = std::collections::BTreeMap::new();
    let mut coloured_rooms = std::collections::BTreeSet::new();
    d.stage(stage::ROOM_FILL);
    let under = d.prims.len();
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        let Element::Room(r) = e else { continue };
        d.drawing(Some(id));
        if r.level != level || !inside(r.point) {
            continue;
        }
        // A frozen room has its boundary: the level's lines are found only for those that don't.
        let (region, redundant) = match &r.kept {
            Some(k) => (k.at(m.room_area).cloned(), false),
            // Two rooms can't share a space: the one placed later is left unbounded, Revit's redundant room.
            None => match rooms.loop_at(r.level, m.room_area, r.point) {
                Some(g) if rooms.before(r, &g).is_some() => (None, true),
                g => (g, false),
            },
        };
        if let (Some([red, green, blue]), Some(g)) = (m.room_colour(r), &region) {
            let rings: Vec<Vec<P2>> = std::iter::once(g.outer.clone()).chain(g.holes.iter().cloned()).collect();
            d.owner = Some(id);
            d.fill(&rings, Rgb(red, green, blue));
            coloured_rooms.insert(id);
        }
        bounded.insert(id, (region, redundant));
    }
    let coloured = coloured_others || !coloured_rooms.is_empty();
    let room_boxes: std::collections::BTreeMap<Id, Option<[f64; 4]>> =
        bounded.iter().map(|(id, (g, _))| (*id, g.as_ref().map(|g| geom::ring_box(&g.outer, 0.0)))).collect();
    // Floors whose tops it sees, from the cut plane down to the view depth: their outlines and their
    // openings', the holes shafts cut in them, and a sloped one's slope arrow; a framed one's members under its top, in hidden
    // line, where the plan shows Floors > Framing Lines (a framed roof's, below, where it shows Roofs > Framing Lines).
    let resolved = crate::graphics::graphics_of(m, key).map_or_else(Default::default, |g| g.resolved(m).into_owned());
    let (joist_lines, rafter_lines) = (!resolved.hides("floorframingline"), !resolved.hides("roofframingline"));
    d.stage(stage::FLOOR);
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        let Element::Floor(f) = e else { continue };
        d.drawing(Some(id));
        let top = m.floor_top(f);
        let (lo, hi) = f.boundary.iter().map(|q| top.at(*q)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
        if hi < range.depth - TOL || lo > range.cut {
            continue;
        }
        if range.under(hi) {
            underlay.insert(id);
        }
        d.owner = Some(id);
        // Surface overrides also work on an unpatterned material and at coarse detail.
        let material = m.type_layers("floor", &f.type_name).first().and_then(|l| m.materials.get(&l.material));
        // The holes the voids of what is on its faces cut it with, where they are just under its top (T16b).
        let cut_by = slab_holes(m, id, crate::hosting::FaceRole::Top);
        if !look.no_fill(id, false) {
            for (face, rise) in m.floor_slabs(f) {
                for piece in less_holes(m.less_shafts(&face, rise).0, &cut_by) {
                    let replaced = override_patterns(&mut d, m, std::slice::from_ref(&piece), false, (f.pattern_origin, f.pattern_angle));
                    if !replaced
                        && d.detail == Detail::Fine
                        && let Some(x) = material
                    {
                        material_surface(&mut d, m, x, &piece, FAINT, (f.pattern_origin, f.pattern_angle));
                    }
                }
            }
        }
        for ring in std::iter::once(&f.boundary).chain(&f.openings).chain(&cut_by) {
            d.line(ring, BY_CATEGORY, FAINT, true);
        }
        // A shaped one's creases: the edges of each of its planes, as thin as its outline.
        if !f.shape.is_empty() {
            for (loops, _) in m.shape_planes(f).unwrap_or_default() {
                for ring in &loops {
                    d.line(ring, BY_CATEGORY, FAINT, true);
                }
            }
        }
        holes(&mut d, m, &m.floor_slabs(f));
        if joist_lines
            && m.floor_framing(f).is_some()
            && let Ok(Some(framing)) = crate::framing::floor::floor(m, id)
        {
            d.sub(Some("floorframingline"));
            for member in &framing.members {
                d.line(&framing.ring(member), BY_CATEGORY, INK, true);
            }
            d.sub(None);
        }
        if let Some([tail, head]) = f.arrow.filter(|_| f.slope != 0.0) {
            slope_arrow(&mut d, tail, head, f.slope);
        }
    }
    if coloured {
        d.solid_fills_under(under, stage::FLOOR_SOLID);
    }
    // Components it sees, in projection, as Revit draws furniture: whole while any of one is under
    // the cut plane and over the view depth, or over the cut and under the top where a plan shows its category there
    // (casework, generic models); and the symbols of those on its level.
    d.stage(stage::COMPONENT);
    for (&id, e) in all().filter(|(id, _)| shown(**id)) {
        let Element::Component(c) = e else { continue };
        d.drawing(Some(id));
        let mut pieces = components.pieces(c);
        d.owner = Some(id);
        if !up && !pieces.is_empty() {
            let (bottom, top) = components.heights(c);
            if bottom < range.cut && top > range.depth || over_cut(m, e, &range, bottom) {
                if range.under(top) {
                    underlay.insert(id);
                }
                // Its forms the plan's Visibility Settings leave out (F8) aren't drawn, nor hide what is under them.
                pieces.retain(|p| plan_draws(p, d.detail, range.cut));
                component(&mut d, m, &pieces, look.no_fill(id, false));
            }
        }
        // Its symbols are annotation of its level: in that level's plan and ceiling plan, whatever height its forms reach, at
        // the detail levels their Visibility Settings say (Medium and Fine, unless they say).
        if c.level == level {
            let shown = m.component_marks_in(c, d.detail);
            marks(&mut d, &shown);
        }
    }
    // Walls and columns below the cut plane, as seen from it; past the bottom, faint.
    d.stage(stage::SEEN);
    for (id, o, top) in seen_below(m, mine, &range, &look, index).into_iter().filter(|_| !up) {
        d.drawing(Some(id));
        d.owner = Some(id);
        if !look.no_fill(id, false) {
            override_patterns(&mut d, m, std::slice::from_ref(&o), false, (P2(0.0, 0.0), 0.0));
        }
        // Past the bottom, in the underlay: lightened with the rest of it.
        if range.under(top) {
            underlay.insert(id);
        }
        let ink = INK;
        d.line(&o, BY_CATEGORY, ink, true);
        // A door or window rising past a wall's top notches it: the notch's sides, seen from above.
        if matches!(m.elements.get(id), Some(Element::Wall(_))) {
            for side in walls::notches(m, id) {
                d.line(&side, BY_CATEGORY, ink, false);
            }
        }
    }
    // A slanted wall leans across the plan: below the cut plane the plan sees its foot, and the top of one that stops under the
    // plane, in projection, but where what is cut covers them.
    d.stage(stage::SLANT);
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        let Element::Wall(w) = e else { continue };
        d.drawing(Some(id));
        if w.slant == 0.0 || crate::curtain::pattern(m, w).is_some() {
            continue;
        }
        let (lo, hi) = (m.base_z(w), m.top_z(w));
        if !(range.depth - TOL < hi && lo <= range.cut) {
            continue;
        }
        let cut = if m.spans(w, range.cut) { walls::plan_cut(m, id, index, range.cut) } else { Vec::new() };
        let covers: Vec<Vec<P2>> = cut.iter().flat_map(|r| walls::convex_pieces(r)).collect();
        let covers: Vec<&[P2]> = covers.iter().map(Vec::as_slice).collect();
        // Its foot, unless seen below whole already (`seen_below` outlines it); its top when it stops under the plane.
        let mut seen = Vec::new();
        if m.spans(w, range.cut) {
            seen.push(walls::outline_at_in(m, id, index, lo + 1e-3));
        }
        if hi <= range.cut {
            seen.push(walls::outline_at_in(m, id, index, hi - 1e-3));
        }
        d.owner = Some(id);
        for ring in seen {
            let mut closed = ring.clone();
            closed.extend(ring.first().copied());
            for part in lines_outside_columns(&closed, &covers) {
                d.line(&part, BY_CATEGORY, INK, false);
            }
        }
    }
    // A run's centre line, faint and dashed, where it is seen but not cut: Revit's mark of a beam, and where to pick it.
    d.stage(stage::RUN_LINE);
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        let Some(g) = m.run_geom(e).filter(|g| !g.vertical()) else { continue };
        d.drawing(Some(id));
        let (lo, hi) = g.z_span();
        let seen = range.depth - TOL < hi && hi <= range.cut;
        let over = range.cut < lo && lo <= range.top;
        if seen || over {
            if seen && range.under(hi) {
                underlay.insert(id);
            }
            d.owner = Some(id);
            let pts = [P2(g.a[0], g.a[1]), P2(g.b[0], g.b[1])].iter().map(|p| d.view.px(*p)).collect();
            let dash = d.dash(&[14.0, 5.0]);
            d.stroke(pts, BY_CATEGORY, FAINT, dash, false);
        }
    }
    // Looking up from its cut, a reflected ceiling plan sees the beams and columns over it, up to the ceilings: their outlines,
    // in projection. One over a ceiling it lies above is hidden by that ceiling.
    d.stage(stage::OVERHEAD);
    if up {
        // Of every element: one not drawn again may hide one that is.
        let ceilings: Vec<(f64, &Ceiling)> = elements
            .iter()
            .map(|(id, e)| (id, *e))
            .filter(|(id, _)| shown(**id))
            .filter_map(|(_, e)| match e {
                Element::Ceiling(c) => Some((m.elevation(c.level) + c.offset, c)),
                _ => None,
            })
            .filter(|(z, _)| range.cut < *z && *z <= range.top)
            .collect();
        for (&id, e) in all().filter(|(id, _)| shown(**id)) {
            if !matches!(e, Element::Beam(_)) && e.column().is_none() {
                continue;
            }
            d.drawing(Some(id));
            let Some((outline, bottom, _)) = stands(m, id, e, index) else { continue };
            if !(range.cut < bottom && bottom <= range.top) || outline.is_empty() {
                continue;
            }
            let mid = outline.iter().fold(P2(0.0, 0.0), |s, p| s + *p) * (1.0 / outline.len() as f64);
            let hidden = ceilings
                .iter()
                .any(|(z, c)| *z <= bottom + TOL && geom::contains(&c.boundary, mid) && !c.openings.iter().any(|o| geom::contains(o, mid)));
            if !hidden {
                d.owner = Some(id);
                d.line(&outline, BY_CATEGORY, INK, true);
            }
        }
    }
    let curtains = curtains_in_plan(m, mine, &range, shown);
    d.stage(stage::CURTAIN_SEEN);
    for wall in curtains.iter().filter(|_| !up) {
        d.drawing(Some(wall.0));
        if range.under(m.own_top(wall.1)) {
            underlay.insert(wall.0);
        }
        curtain_plan(&mut d, m, &look, wall, &range, true);
    }
    d.part(Part::Cut);
    // A wall with layers of a function the view hides (Walls > Finish) is cut as its other layers: their bands, where the
    // whole wall's outline was.
    let layered = |outlines: Vec<(Id, Vec<P2>)>| -> Vec<(Id, Vec<P2>)> {
        outlines
            .into_iter()
            .flat_map(|(id, o)| match m.wall(id).filter(|_| hides_layers_of(m, &look, id)) {
                Some(w) => {
                    let geometry = walls::layer_geometry_at(m, id, index, Some(range.cut));
                    let layers = m.type_layers("wall", &w.type_name);
                    layers
                        .iter()
                        .enumerate()
                        .filter(|(_, l)| !look.hides_layer(l.function))
                        .flat_map(|(k, _)| walls::profile::clip(w, range.cut - m.own_base(w), &geometry.band(k)))
                        .filter(|r| r.len() >= 3 && geom::area(r).abs() > 1e-6)
                        .map(|r| (id, r))
                        .collect::<Vec<_>>()
                }
                None => vec![(id, o)],
            })
            .collect()
    };
    let outlines = match kept {
        // Those not drawn again are as they were (their layers already apart): what an outline joins is near it, and drawn
        // again with it.
        Some(mut kept) => {
            kept.extend(layered(cut_outlines(m, mine, range.cut, &look, index)));
            kept.sort_by_key(|(id, _)| *id);
            kept
        }
        None => layered(cut_outlines(m, &elements, range.cut, &look, index)),
    };
    d.stage(stage::UNION);
    // Poché first, then the outlines over it, but for where walls meet at their joins: only the edge
    // of their union is inked (`cut_edges`). The union is filled first, as one for each colour the
    // view fills them in, so no seam shows where two fills meet.
    // What a link builds is filled apart, for [`Drawing::linked_under`] to put under the project's.
    let (under, own): (Vec<_>, Vec<_>) = outlines.iter().partition(|(id, _)| crate::link::is_linked(*id));
    for (group, owner) in [(under, Some(crate::link::UNION)), (own, None)] {
        d.owner = owner;
        for (color, rings) in cut_unions(
            &look,
            group
                .into_iter()
                .filter(|(id, _)| !look.no_fill(*id, true) && m.elements.get(*id).is_none_or(|e| m.column_holes(e).is_empty()))
                .map(|(id, o)| (*id, o.clone())),
        ) {
            d.fill(&rings, color);
        }
    }
    // One fill per wall or column: in one even-odd fill, overlapping walls would cancel out.
    d.stage(stage::CUT_FILL);
    for (id, o) in outlines.iter().filter(|(id, _)| drawn(*id) && !look.no_fill(*id, true)) {
        d.drawing(Some(*id));
        d.owner = Some(*id);
        let rings: Vec<_> = std::iter::once(o.clone()).chain(m.elements.get(*id).map(|e| m.column_holes(e)).unwrap_or_default()).collect();
        // `fill` unions same-winding pieces. Subtract holes before filling so the
        // visible material and the pickable material remain the same.
        let pieces = rings.iter().skip(1).fold(vec![o.clone()], |pieces, hole| walls::minus(&pieces, hole));
        if pattern_style(&d, true).is_some() {
            d.fill(&pieces, PAPER);
            override_patterns(&mut d, m, &rings, true, (P2(0.0, 0.0), 0.0));
        } else {
            d.fill(&pieces, POCHE);
        }
    }
    let mut edges = cut_edges(&outlines, 1.0 / d.view.scale, &drawn);
    let past = 3.0 / d.view.scale;
    let gaps = outlines.iter().any(|(id, _)| look.no_fill(*id, true)).then(|| outline_gaps(m, &elements, &look, range.cut, past));
    d.stage(stage::CUT_EDGE);
    for (id, runs) in edges.iter_mut().filter(|(id, _)| drawn(*id)) {
        d.drawing(Some(*id));
        if let Some(gaps) = gaps.as_ref().and_then(|gaps| gaps.get(id)) {
            let holes: Vec<_> = gaps.iter().map(Vec::as_slice).collect();
            *runs = runs.iter().flat_map(|run| lines_outside_columns(run, &holes)).collect();
        }
        d.owner = Some(*id);
        for run in runs {
            ink_cut(&mut d, run);
        }
    }
    d.stage(stage::HOLE);
    for (id, _) in outlines.iter().filter(|(id, _)| drawn(*id)) {
        let holes = m.elements.get(*id).map(|e| m.column_holes(e)).unwrap_or_default();
        d.drawing(Some(*id));
        if !holes.is_empty() {
            d.owner = Some(*id);
            for hole in &holes {
                d.line(hole, Pen::HEAVY, INK, true);
            }
        }
    }
    d.stage(stage::CURTAIN_CUT);
    for wall in &curtains {
        d.drawing(Some(wall.0));
        curtain_plan(&mut d, m, &look, wall, &range, false);
    }
    // A compound wall's layers: each its material's cut pattern where it's wide enough to hold it,
    // else lighter where it isn't the wall's structure; a thin line between each two. A column the plan cuts stands in the wall's
    // way: its poche is solid, so the layers stop at its outline.
    let columns: Vec<&[P2]> =
        outlines.iter().filter(|(id, _)| m.elements.get(*id).is_some_and(|e| e.column().is_some())).map(|(_, o)| o.as_slice()).collect();
    d.stage(stage::LAYER);
    // Framed walls' members, drawn once every wall's layers are: a wall that mitres with a framed one would otherwise clear
    // its own structure band over the end of the other's members.
    let mut framed_walls: Vec<(Id, std::sync::Arc<crate::framing::Framing>, Layer)> = Vec::new();
    for (&id, e) in all() {
        let Element::Wall(w) = e else { continue };
        d.drawing(Some(id));
        let layers = m.type_layers("wall", &w.type_name);
        if layers.is_empty() || !m.spans(w, range.cut) || !shown(id) || d.detail == Detail::Coarse || look.no_fill(id, true) {
            continue;
        }
        d.owner = Some(id);
        let geometry = walls::layer_geometry_at(m, id, index, Some(range.cut));
        // The material's pattern lies on the project's axes from its origin, not along the wall: walls of one material
        // show one hatch, running on through their corners.
        let along = P2(1.0, 0.0);
        // A framed wall's structure layer is its members: those the cut plane passes through, and nothing between them.
        let framing = m.wall_framing(w).filter(|_| !look.unframed()).and_then(|_| crate::framing::wall(m, id).ok().flatten());
        let framed = framing.as_ref().and_then(|_| crate::framing::structure(m, w)).map(|(k, _)| k);
        for (k, layer) in layers.iter().enumerate() {
            let rings = walls::profile::clip(w, range.cut - m.own_base(w), &geometry.band(k));
            let room = layer.thickness * d.view.scale;
            let hidden = look.hides_layer(layer.function);
            if let (Some(f), true) = (&framing, framed == Some(k)) {
                // Its members are Walls > Framing's, whether or not the view shows the layer they stand in.
                if !hidden {
                    d.fill(&outside_columns(rings, &columns), PAPER);
                }
                framed_walls.push((id, std::sync::Arc::clone(f), layer.clone()));
                continue;
            }
            if hidden {
                continue;
            }
            for piece in outside_columns(rings, &columns) {
                cut_layer(&mut d, m, layer, &piece, along, room);
            }
        }
        // The lines between the layers are detail, as the hatching is: a cut's weight is its outline's.
        d.part(Part::Pattern);
        for line in shown_interfaces(&geometry, layers, &look) {
            for part in lines_outside_columns(line, &columns) {
                d.line(&part, Pen::PROJECTION, INK, false);
            }
        }
        d.part(Part::Cut);
    }
    for (id, f, layer) in &framed_walls {
        d.owner = Some(*id);
        members_cut(&mut d, m, f, layer, range.cut, &columns);
        if let Some((_, runs)) = edges.iter().find(|(e, _)| e == id) {
            for run in runs {
                ink_cut(&mut d, run);
            }
        }
    }
    // What the view's Visibility/Graphics says, as its template has it: the subcategories it hides.
    let graphics = crate::graphics::graphics_of(m, key).map_or_else(Default::default, |g| g.resolved(m).into_owned());
    d.stage(stage::OPENING);
    for (&id, e) in all() {
        d.drawing(Some(id));
        // The opening is the wall's: with neither the wall nor the opening shown, there is nothing to leave a gap in.
        if let Element::Door(o) | Element::Window(o) = e
            && let Some(w) = m.wall(o.host)
            && m.spans(w, range.cut)
            && (shown(id) || m.elements.id(o.host).is_some_and(shown))
        {
            d.owner = Some(id);
            let paint_gap = m.elements.id(o.host).is_none_or(|id| !look.no_fill(id, true));
            opening(&mut d, m, e, o, w, range.cut, shown(id), &|sub| graphics.hides(sub), paint_gap);
            if shown(id) && !up {
                opening_over(&mut d, m, e, o, w, &range);
            }
        }
        // A component on one of a wall's faces whose voids cut it (T16b): the wall cleared where the cut plane passes through
        // them, as a door's voids clear it. The hole is the wall's: the component hidden, it is still there.
        if let Element::Wall(w) = e
            && shown(id)
            && m.spans(w, range.cut)
        {
            for (by, voids) in m.hosted_voids(id) {
                d.owner = Some(by).filter(|c| shown(*c));
                wall_voids(&mut d, &Axis::of(w), walls::faces_at(m, w, Some(range.cut)), past, &voids, range.cut, !look.no_fill(id, true));
            }
        }
    }
    d.part(Part::Projection);
    // How the view shows a stair's parts: its subcategories, each hidden or overridden, and the plan display it may set.
    let stair_subs = StairSubs::of(m, key);
    // Rooms > Reference and Site's three origins: off unless the view shows them.
    let reference = !graphics.hides("roomreference");
    // Bars seen from above that lie where another was drawn (a column's stirrups, up its height) are drawn once.
    let mut bars_seen: std::collections::HashSet<Vec<(i64, i64)>> = std::collections::HashSet::new();
    // The reference planes' names lettered so far, among every upright plane's trace: one crowded goes elsewhere.
    let mut lettered = Lettered::default();
    for (&id, e) in all().filter(|(id, _)| shown(**id)) {
        if let Element::RefPlane(rp) = e
            && rp.upright()
        {
            let (a, b) = (P2(rp.start[0], rp.start[1]), P2(rp.end[0], rp.end[1]));
            if let Some((a, b)) = crop.map_or(Some((a, b)), |[lo, hi]| clip(a, b, lo, hi)) {
                lettered.traces.push((id, d.view.px(a), d.view.px(b)));
            }
        }
    }
    let mut room_labels = Vec::new();
    d.stage(stage::PROJECTION);
    for (&id, e) in all().filter(|(id, _)| shown(**id)) {
        d.drawing(Some(id));
        d.owner = Some(id);
        match e {
            // An upright reference plane, in every plan, a dashed line along it (cropped as a grid is); one that isn't upright
            // has no line in plan.
            Element::RefPlane(rp) if rp.upright() => {
                let (a, b) = (P2(rp.start[0], rp.start[1]), P2(rp.end[0], rp.end[1]));
                if let Some((a, b)) = crop.map_or(Some((a, b)), |[lo, hi]| clip(a, b, lo, hi)) {
                    d.dashed(&[a, b], Pen::FINE, REFERENCE_PLANE, false);
                    plane_name(&mut d, a, b, &rp.name, &mut lettered);
                }
            }
            // Cropped, a grid stops at the crop's edge, with its bubbles there.
            Element::Grid(g) => {
                if let Some((a, b)) = crop.map_or(Some((g.start, g.end)), |[lo, hi]| clip(g.start, g.end, lo, hi)) {
                    grid(&mut d, m, g, a, b, Some(key));
                }
            }
            Element::Room(r) if r.level == level && inside(r.point) && !up => {
                // Its region was found for its colour, which is drawn behind the model.
                let (region, redundant) = bounded.remove(&id).unwrap_or_default();
                let area = region.as_ref().map_or_else(
                    || m.language.word(if redundant { msg!("REDUNDANT") } else { msg!("NOT ENCLOSED") }).to_string(),
                    |g| {
                        let (area, unit) = m.area(g.area());
                        format!("{area:.2} {unit}")
                    },
                );
                // Its reference, as Revit's: a cross from the point it was placed at, out along the diagonals to its boundary
                // (the square an unbounded room covers), the room's own lines, so a click on it picks the room.
                if reference {
                    let square;
                    let (outer, holes): (&[P2], &[Vec<P2>]) = match &region {
                        Some(g) => (&g.outer, &g.holes),
                        None => {
                            square = crate::model::unbounded_square(r.point);
                            (&square, &[])
                        }
                    };
                    let edges = || geom::ring_edges(outer).chain(holes.iter().flat_map(|h| geom::ring_edges(h)));
                    for dir in [P2(1.0, 1.0), P2(-1.0, 1.0), P2(-1.0, -1.0), P2(1.0, -1.0)] {
                        if let Some(end) = geom::ray_hit(r.point, dir, edges()) {
                            d.stroke(vec![d.view.px(r.point), d.view.px(end)], BY_CATEGORY, INK, None, false);
                        }
                    }
                }
                let (x, y) = d.view.px(r.point);
                let from = d.prims.len();
                d.text(&r.name, (x, y - 16.0), 13.0, INK);
                d.text(&r.number, (x, y), 10.0, INK);
                d.text(&area, (x, y + 14.0), 10.0, INK);
                d.grow(from, (x, y));
                if let Some(bounds) = text_bounds(&d.prims[from..]) {
                    room_labels.push(bounds);
                }
            }
            // A shaft the plane cuts: its outline, and a cross.
            Element::Shaft(sh) => {
                let (bottom, top) = m.span(sh.level, sh.base_offset, sh.top_level, sh.height);
                if bottom <= range.cut && range.cut < top {
                    shaft(&mut d, &sh.boundary, &sh.openings);
                }
            }
            // Over the cut plane, under the view range's top: its outline, and its tiles.
            Element::Ceiling(c) if up => {
                let z = m.elevation(c.level) + c.offset;
                if range.cut < z && z <= range.top {
                    ceiling(&mut d, m, id, c, look.no_fill(id, false));
                }
            }
            _ if up => {}
            // A mass the plane passes through: its outline, dashed.
            Element::Mass(ms) if m.mass_cut_by(ms, range.cut) => d.dashed(&m.mass_outline(ms, range.cut), BY_CATEGORY, MASS, true),
            Element::Stair(st) => stair(&mut d, m, st, level, &stair_subs, look.no_fill(id, false)),
            Element::Ramp(r) => {
                if !ramp(&mut d, m, r, level, look.no_fill(id, false)) && ramp_below(&mut d, m, r, &range) {
                    let l = stairs::ramp(m, r);
                    let top =
                        l.runs.iter().map(|run| run.z.0.max(run.z.1)).chain(l.pads.iter().map(|p| p.z)).fold(f64::NEG_INFINITY, f64::max);
                    if range.under(top) {
                        underlay.insert(id);
                    }
                }
            }
            // A railing of this level, the one below or the one above, as its type's plan says; another level's the plan
            // sees from above, in projection or in its underlay, as its plan below says.
            Element::Railing(rl) => {
                if !railing(&mut d, m, rl, m.level_of(e), level, range.cut, &stair_subs.railing, false) {
                    let z = stairs::railing(m, rl)
                        .into_iter()
                        .map(|(_, z)| z)
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
                    if matches!(range.zone(z.0, z.1), Some(Zone::Projection | Zone::Underlay)) {
                        if range.under(z.1) {
                            underlay.insert(id);
                        }
                        railing(&mut d, m, rl, m.level_of(e), level, range.cut, &stair_subs.railing, true);
                    }
                }
            }
            Element::PropertyLine(pl) if pl.level == level => property_outline(&mut d, pl),
            // A framing member: its section where the cut plane passes through it, else what it covers in plan. A materialized
            // member is a real beam, so its outline is solid: the dashed line in a plan is a framing system's contour, not its
            // members.
            Element::FramingMember(mb) => {
                let cut = mb.cut_at(range.cut);
                if cut.len() >= 3 {
                    // A light fill makes its section pickable inside a wall's poché, which a line alone would not.
                    d.fill(std::slice::from_ref(&cut), PAPER);
                    d.line(&cut, BY_CATEGORY, INK, true);
                } else {
                    let hull = geom::hull(mb.corners().iter().map(|p| P2(p[0], p[1])).collect());
                    if hull.len() >= 3 {
                        // Whatever a plan shows of a member is a solid line: the dashed line is a framing system's contour, not
                        // its members.
                        d.line(&hull, BY_CATEGORY, INK, true);
                    }
                }
            }
            // A framing system has no body of its own: its dashed contour says where it is, even when it is empty.
            Element::FramingSystem(sys) => {
                let (ring, closed) = system_outline(m, sys, index);
                if ring.len() >= 2 {
                    d.dashed(&ring, Pen::MEDIUM, INK, closed);
                }
                for hole in &sys.holes {
                    if hole.len() >= 2 {
                        d.dashed(hole, Pen::MEDIUM, INK, true);
                    }
                }
                // Its own origin, a small faint cross: annotation-sized, not a line of its contour, and picked with it.
                if let Some(origin) = system_origin(sys) {
                    let (x, y) = d.view.px(origin);
                    let from = d.prims.len();
                    let arm = 4.0;
                    d.stroke(vec![(x - arm, y), (x + arm, y)], Pen::HAIRLINE, FAINT, None, false);
                    d.stroke(vec![(x, y - arm), (x, y + arm)], Pen::HAIRLINE, FAINT, None, false);
                    d.grow(from, (x, y));
                }
            }
            // A toposolid: its boundary, the lines where its top crosses each contour height, and its type's surface.
            Element::Toposolid(t) if t.level == level || toposolid_seen(m, t, &range).is_some() => {
                d.owner = Some(id);
                if t.level != level && toposolid_seen(m, t, &range) == Some(true) {
                    underlay.insert(id);
                }
                let material = m.type_layers("toposolid", &t.type_name).first().and_then(|l| m.materials.get(&l.material));
                if d.detail == Detail::Fine
                    && !look.no_fill(id, false)
                    && let Some(x) = material
                {
                    for (face, rise) in m.toposolid_slabs(t) {
                        for piece in m.less_shafts(&face, rise).0 {
                            material_surface(&mut d, m, x, &piece, FAINT, (t.pattern_origin, t.pattern_angle));
                        }
                    }
                }
                d.line(&t.boundary, BY_CATEGORY, FAINT, true);
                for (_, lines) in m.toposolid_contours(t) {
                    for (a, b) in lines {
                        d.line(&[a, b], Pen::PROJECTION, FAINT, false);
                    }
                }
            }
            // A room separation line: a thin line, on its own level's plan only.
            Element::RoomSeparator(rs) if rs.level == level => {
                let pts = vec![d.view.px(rs.start), d.view.px(rs.end)];
                d.stroke(pts, BY_CATEGORY, INK, None, false);
            }
            Element::Roof(r) if r.level == level => {
                roof(&mut d, m, id, r, look.no_fill(id, false));
                // Framed, its members' outlines, dashed, where the plan shows Roofs > Framing Lines.
                if rafter_lines
                    && m.roof_framing(r).is_some()
                    && let Ok(Some(framing)) = crate::framing::roof::roof(m, id)
                {
                    d.sub(Some("roofframingline"));
                    for member in &framing.members {
                        d.line(&framing.ring(member), BY_CATEGORY, INK, true);
                    }
                    d.sub(None);
                }
            }
            // Overhead, from below: its edges, round its courtyards too, dashed, while its eaves are under
            // the view range's top. Under the cut plane, another level's roof is seen from above, as a roof is on its own
            // level's plan: in projection down to the bottom, past it in the underlay.
            Element::Roof(r) => {
                let (eave, ridge) = m
                    .roof_faces(r)
                    .into_iter()
                    .flatten()
                    .flat_map(|(loops, p)| loops.into_iter().flatten().map(move |q| p.at(q)))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
                if matches!(range.zone(eave, ridge), Some(Zone::Projection | Zone::Underlay)) {
                    if range.under(ridge) {
                        underlay.insert(id);
                    }
                    roof(&mut d, m, id, r, look.no_fill(id, false));
                } else if range.cut < eave && eave <= range.top {
                    for ring in std::iter::once(&m.roof_outline(r)).chain(&r.courtyards) {
                        let pts = ring.iter().map(|p| d.view.px(*p)).collect();
                        let dash = d.dash(&DASHED);
                        d.stroke(pts, BY_CATEGORY, INK, dash, true);
                    }
                }
            }
            // A reinforcing bar of this level: solid where the cut plane is over its lowest point, dashed over the plane and under
            // the view range's top.
            Element::Rebar(rb) if m.level_of(e) == Some(level) => {
                let base = m.elevation(level);
                let lo = rb.path.iter().map(|p| base + p[2]).fold(f64::INFINITY, f64::min);
                if lo <= range.cut {
                    bar_in_plan(&mut d, rb, false, &mut bars_seen);
                } else if lo <= range.top {
                    bar_in_plan(&mut d, rb, true, &mut bars_seen);
                }
            }
            // Overhead too: a run over the cut plane and under the view range's top, dashed.
            crate::model::run_arm!(_) => {
                if m.run_geom(e).is_some_and(|g| range.cut < g.z_span().0 && g.z_span().0 <= range.top) {
                    let pts = crate::runs::outline_in(m, id, index).iter().map(|p| d.view.px(*p)).collect();
                    let dash = d.dash(&DASHED);
                    d.stroke(pts, BY_CATEGORY, INK, dash, true);
                }
            }
            _ => {}
        }
    }
    // Property text waits for room bounds, independent of element creation order. Hidden,
    // other-level and cropped-out room tags never take space here.
    room_labels.sort_by(|a, b| b[3].total_cmp(&a[3]));
    d.stage(stage::PROPERTY);
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        if let Element::PropertyLine(pl) = e
            && pl.level == level
        {
            whole = true;
            d.drawing(Some(id));
            d.owner = Some(id);
            property_label(&mut d, m, pl, &room_labels);
        }
    }
    // The images drawn in front of the model.
    d.stage(stage::FRONT);
    if !up && under_again {
        images(&mut d, m, key, level, &look, true);
    }
    // Drawn again, a filled region keeps the ink of the model's whole layer under it: the layer put together first.
    let region_again =
        only.is_some() && !up && all().any(|(id, e)| matches!(e, Element::FilledRegion(_)) && shown(*id) && m.annotation_in(e, key, up));
    if region_again {
        match base {
            Some(base) => whole |= again::splice(base, &mut d, stage::REGION, true).is_none(),
            None => whole = true,
        }
    }
    d.model_under_regions(None);
    // Regions replace model backgrounds; non-masking ones retain the visible model foreground.
    d.stage(stage::REGION);
    for (&id, e) in all().filter(|(id, _)| shown(**id)) {
        if let Element::FilledRegion(r) = e
            && m.annotation_in(e, key, up)
        {
            d.drawing(Some(id));
            d.owner = Some(id);
            filled_region(&mut d, m, r);
        }
    }
    // Site's three origins, where the view shows them.
    d.stage(stage::ORIGIN);
    origin_marks(&mut d, m, |c| !graphics.hides(c), |q: [f64; 3]| Some(P2(q[0], q[1])).filter(|p| inside(*p)));
    // Annotation last, over the model; sections and elevations show on every plan. A floor plan's annotation is its own,
    // and its ceiling plan's is the ceiling plan's.
    d.stage(stage::ANNOTATION);
    for (&id, e) in all().filter(|(id, _)| shown(**id)) {
        d.drawing(Some(id));
        d.owner = Some(id);
        match e {
            Element::Dimension(dm) if m.annotation_in(e, key, up) && inside(dm.at) => dimension(&mut d, m, dm),
            Element::Tag(t)
                if m.annotation_in(e, key, up)
                    && m.elements.id(t.host).is_some_and(shown)
                    && m.anchor(t.host).is_some_and(|a| inside(a + t.offset)) =>
            {
                tag(&mut d, m, t, &rooms)
            }
            // A circuit, on the plan of its board's level, which is none of an annotation's own views.
            Element::Circuit(c) if !up && m.level_of(e) == Some(level) => circuit_mark(&mut d, m, c),
            Element::Text(n) if m.annotation_in(e, key, up) && inside(n.at) => note(&mut d, m, n),
            Element::Annotation(a) if m.annotation_in(e, key, up) && inside(a.at) => annotation_symbol(&mut d, m, a, false),
            Element::Table(t) if m.annotation_in(e, key, up) && inside(t.at) => table::draw(&mut d, m, t),
            Element::DetailLine(l) if m.annotation_in(e, key, up) => detail_line(&mut d, m, l),
            Element::RepeatingDetail(r) if m.annotation_in(e, key, up) => detail_members(&mut d, m, &r.members(m)),
            Element::Spot(sp) if sp.slope && m.annotation_in(e, key, up) && inside(sp.at) => slope_mark(&mut d, sp.at, m.spot_slope(sp)),
            Element::Spot(sp) if sp.coordinate && m.annotation_in(e, key, up) && inside(sp.at) => spots::spot_coordinate(&mut d, m, sp),
            Element::Spot(sp) if m.annotation_in(e, key, up) && inside(sp.at) => spot_mark(&mut d, m, sp, view.px(sp.at), sp.at),
            Element::NorthArrow(n) if m.annotation_in(e, key, up) && inside(n.at) => north_arrow(&mut d, m, n.at),
            // A section's line is cropped as a line is.
            Element::Section(v) => section_mark(&mut d, m, id, v, Some(key)),
            Element::Elevation(v) if inside(crate::elevation::mark(v)) => elevation_mark(&mut d, m, v, Some(key)),
            // A callout's boundary and mark, in the plan they are fragments of.
            Element::DetailView(v) if m.same(v.parent, key) => {
                detail_boundary(&mut d, v);
                if inside(v.middle()) {
                    detail_mark(&mut d, v);
                }
            }
            // A camera stands on its level's plan: a symbol at its eye, and a line to what it looks at.
            Element::View3D(v) if !up && v.camera.is_some_and(|c| m.camera_level(c.eye[2]) == m.elements.id(level)) => {
                camera_mark(&mut d, v)
            }
            _ => {}
        }
    }
    d.stage(0);
    d.owner = None;
    whole |= !d.notes.is_empty();
    Raw {
        d,
        underlay,
        elements: elements.iter().map(|(id, _)| *id).collect(),
        outlines,
        edges,
        rooms: room_boxes,
        coloured: coloured_rooms,
        whole,
    }
}
