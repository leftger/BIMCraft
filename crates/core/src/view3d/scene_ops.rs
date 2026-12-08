#[allow(unused_imports)]
use super::*;

/// A framed floor's solids ([`crate::framing::floor`]): its `body` cut at its structure layer's underside and top, that layer's
/// piece marked `FRAMED` (drawn only where a view hides Floors > Framing), and each member a prism in the framing's material
/// (`MEMBER`), all the floor's, so they pick it. A floor that isn't framed, or can't be, is its body.
pub(super) fn framed_floor(m: &Model, id: Id, body: Vec<Solid>) -> Vec<Solid> {
    use crate::family::visibility::{FLOOR, FRAMED, MEMBER};
    let Some(Element::Floor(fl)) = m.elements.get(id) else { return body };
    let (Some((_, [lo, hi])), Ok(Some(f))) = (crate::framing::floor::framed(m, fl), crate::framing::floor::floor(m, id)) else {
        return body;
    };
    let mut out = Vec::new();
    let mut meter = crate::csg::Meter::default();
    for s in body {
        match s {
            // Level: under the layer, the layer, over it.
            Solid::Slab { owner, color, tex, face, rise } => {
                let ring: Vec<P2> = face.iter().map(|p| P2(p[0], p[1])).collect();
                let bottom = face.first().map_or(lo, |p| p[2]);
                for (z0, z1, vis) in [(bottom, lo, 0), (lo, hi, FRAMED | FLOOR), (hi, bottom + rise, 0)] {
                    if z1 - z0 > 1e-6 {
                        let (bottom, top) = (Plane::flat(z0), Plane::flat(z1));
                        out.push(Solid::Prism { owner, color, tex, ring: ring.clone(), bottom, top, curve: None, part: 0, vis });
                    }
                }
            }
            // Cut by the voids of what is on its faces: the layer's part of it, as a framed wall's is found ([`framed`]).
            Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, part, .. } => {
                let (lo3, hi3) = tri_box(&tris);
                let ring = vec![
                    P2(lo3[0] - 1.0, lo3[1] - 1.0),
                    P2(hi3[0] + 1.0, lo3[1] - 1.0),
                    P2(hi3[0] + 1.0, hi3[1] + 1.0),
                    P2(lo3[0] - 1.0, hi3[1] + 1.0),
                ];
                let mut band = Vec::new();
                Solid::Prism { owner, color, tex, ring, bottom: Plane::flat(lo), top: Plane::flat(hi), curve: None, part: 0, vis: 0 }
                    .tris(&mut band);
                let band: Vec<[P3; 3]> = band.into_iter().map(|t| t.p).collect();
                let parts = crate::csg::subtract(&tris, &band, &mut meter).and_then(|outside| {
                    let inside = if outside.is_empty() { tris.clone() } else { crate::csg::subtract(&tris, &outside, &mut meter)? };
                    Ok((inside, outside))
                });
                let Ok((inside, outside)) = parts else {
                    out.push(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis: 0, part: 0 });
                    continue;
                };
                for (tris, vis) in [(outside, 0), (inside, FRAMED | FLOOR)] {
                    if !tris.is_empty() {
                        out.push(Solid::Mesh { owner, color, tex, tris, caps: 0, round: false, shared, cut, vis, part });
                    }
                }
            }
            other => out.push(other),
        }
    }
    let color = m.materials.get(&f.material).map_or(SLAB, |x| Rgb(x.color[0], x.color[1], x.color[2]));
    let tex = skin(m, &f.material);
    out.extend(f.members.iter().map(|member| {
        let p = f.prism(member);
        Solid::Prism { owner: id, color, tex, ring: p.ring, bottom: p.bottom, top: p.top, curve: None, part: 0, vis: MEMBER | FLOOR }
    }));
    out
}

/// A framed roof's solids ([`crate::framing::roof`]): each piece of its `body` cut at its structure layer's underside and top,
/// parallel to its slope, that layer's piece marked `FRAMED` (drawn only where a view hides Roofs > Framing), and each member a
/// prism in the framing's material (`MEMBER`), all the roof's, so they pick it. A roof that isn't framed, or can't be, is its
/// body.
pub(super) fn framed_roof(m: &Model, id: Id, body: Vec<Solid>) -> Vec<Solid> {
    use crate::family::visibility::{FRAMED, MEMBER, ROOF as PIECE};
    let Some(Element::Roof(r)) = m.elements.get(id) else { return body };
    let (Some((_, [f0, f1])), Ok(Some(f))) = (crate::framing::roof::framed(m, r), crate::framing::roof::roof(m, id)) else {
        return body;
    };
    let mut out = Vec::new();
    let mut meter = crate::csg::Meter::default();
    // A piece from `under` up `rise`, plumb: under the layer, the layer, over it.
    let bands = |under: Plane, rise: f64| {
        let at = |share: f64| Plane { z: under.z + rise * share, g: under.g };
        [(at(0.0), at(f0), 0), (at(f0), at(f1), FRAMED | PIECE), (at(f1), at(1.0), 0)]
    };
    for s in body {
        match s {
            Solid::Slab { owner, color, tex, face, rise } => {
                let Some(under) = Plane::of(&face) else {
                    out.push(Solid::Slab { owner, color, tex, face, rise });
                    continue;
                };
                let ring: Vec<P2> = face.iter().map(|p| P2(p[0], p[1])).collect();
                for (bottom, top, vis) in bands(under, rise) {
                    if top.z - bottom.z > 1e-6 {
                        out.push(Solid::Prism { owner, color, tex, ring: ring.clone(), bottom, top, curve: None, part: 0, vis });
                    }
                }
            }
            // Cut by the voids of what is on its faces: the layer's part of it, in the slope its middle lies over, as a framed
            // floor's is found ([`framed_floor`]).
            Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, part, .. } => {
                let (lo3, hi3) = tri_box(&tris);
                let mid = P2((lo3[0] + hi3[0]) / 2.0, (lo3[1] + hi3[1]) / 2.0);
                let piece = m.roof_prisms(r).into_iter().find(|(ring, ..)| geom::contains(ring, mid));
                let Some((_, under, top)) = piece else {
                    out.push(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis: 0, part: 0 });
                    continue;
                };
                let [_, (bottom, up, _), _] = bands(under, top.at(mid) - under.at(mid));
                let ring = vec![
                    P2(lo3[0] - 1.0, lo3[1] - 1.0),
                    P2(hi3[0] + 1.0, lo3[1] - 1.0),
                    P2(hi3[0] + 1.0, hi3[1] + 1.0),
                    P2(lo3[0] - 1.0, hi3[1] + 1.0),
                ];
                let mut band = Vec::new();
                Solid::Prism { owner, color, tex, ring, bottom, top: up, curve: None, part: 0, vis: 0 }.tris(&mut band);
                let band: Vec<[P3; 3]> = band.into_iter().map(|t| t.p).collect();
                let parts = crate::csg::subtract(&tris, &band, &mut meter).and_then(|outside| {
                    let inside = if outside.is_empty() { tris.clone() } else { crate::csg::subtract(&tris, &outside, &mut meter)? };
                    Ok((inside, outside))
                });
                let Ok((inside, outside)) = parts else {
                    out.push(Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis: 0, part: 0 });
                    continue;
                };
                for (tris, vis) in [(outside, 0), (inside, FRAMED | PIECE)] {
                    if !tris.is_empty() {
                        out.push(Solid::Mesh { owner, color, tex, tris, caps: 0, round: false, shared, cut, vis, part });
                    }
                }
            }
            other => out.push(other),
        }
    }
    let color = m.materials.get(&f.material).map_or(ROOF, |x| Rgb(x.color[0], x.color[1], x.color[2]));
    let tex = skin(m, &f.material);
    out.extend(f.members.iter().map(|member| {
        let p = f.prism(member);
        Solid::Prism { owner: id, color, tex, ring: p.ring, bottom: p.bottom, top: p.top, curve: None, part: 0, vis: MEMBER | PIECE }
    }));
    out
}

/// A lofted curved wall's piece, its triangles on the wall's faces (cones round its arc, leaning as it leans) put last and
/// `shared`, so its strips' faces are one smooth surface, shaded across and drawn with no edge between them, as an upright
/// curved wall's are, though each strip is a piece of its own. A straight wall's, which are flat and one plane already, and any
/// other solid, as they are.
pub(super) fn shared_faces(m: &Model, solid: Solid) -> Solid {
    let Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part } = solid else { return solid };
    let as_it_was = |tris| Solid::Mesh { owner, color, tex, tris, caps, round, shared, cut, vis, part };
    let Some(w) = m.wall(owner) else { return as_it_was(tris) };
    let axis = Axis::of(w);
    if axis.centre().is_none() {
        return as_it_was(tris);
    }
    let base = m.own_base(w);
    let rate = walls::lean(m, w, base + 1.0) - walls::lean(m, w, base);
    let limit = 10f64.to_radians().cos();
    let on_face = |t: &[P3; 3]| {
        let n = unit(cross(sub(t[1], t[0]), sub(t[2], t[0])));
        if dot(n, n) < 0.5 {
            return false;
        }
        let (s, _) = axis.project(P2((t[0][0] + t[1][0] + t[2][0]) / 3.0, (t[0][1] + t[1][1] + t[2][1]) / 3.0));
        // The face there runs along the wall and up it, leaning `rate` across for each mm it rises.
        let (along, across) = (axis.tangent(s), axis.at(s, 1.0) - axis.at(s, 0.0));
        let face = unit(cross([along.0, along.1, 0.0], [across.0 * rate, across.1 * rate, 1.0]));
        dot(n, face).abs() > limit
    };
    let (faces, rest): (Vec<[P3; 3]>, Vec<[P3; 3]>) = tris.into_iter().partition(on_face);
    if faces.is_empty() {
        return as_it_was(rest);
    }
    let caps = rest.len();
    Solid::Mesh { owner, color, tex, tris: rest.into_iter().chain(faces).collect(), caps, round: true, shared: true, cut, vis, part }
}

/// `solids`, element `owner`'s, less `voids`: each solid a void's box reaches as its triangles less them, a mesh in `color`
/// a section cuts in its own shape; the others as they are, so a host nothing reaches is drawn as before. None where cutting
/// fails (too many faces).
pub(super) fn cut_by_voids(owner: Id, color: Rgb, solids: Vec<Solid>, voids: &[Vec<[P3; 3]>]) -> Option<Vec<Solid>> {
    let boxes: Vec<(P3, P3)> = voids.iter().map(|v| tri_box(v)).collect();
    let mut meter = crate::csg::Meter::default();
    let mut out = Vec::new();
    for solid in solids {
        let mut made = Vec::new();
        solid.tris(&mut made);
        let mut tris: Vec<[P3; 3]> = made.into_iter().map(|t| t.p).collect();
        let (lo, hi) = tri_box(&tris);
        let reached: Vec<usize> = (0..voids.len()).filter(|&k| (0..3).all(|c| boxes[k].0[c] < hi[c] && lo[c] < boxes[k].1[c])).collect();
        if reached.is_empty() {
            out.push(solid);
            continue;
        }
        for k in reached {
            tris = crate::csg::subtract(&tris, &voids[k], &mut meter).ok()?;
        }
        if !tris.is_empty() {
            out.push(Solid::Mesh { owner, color, tex: 0, caps: 0, round: false, shared: false, cut: true, tris, vis: 0, part: 0 });
        }
    }
    Some(out)
}

/// A floor's, a ceiling's or a roof's solids, as its type and shape make them, before anything placed on its faces cuts it.
pub(super) fn slab_solids(m: &Model, id: Id, e: &Element) -> Vec<Solid> {
    let mut out = Vec::new();
    match e {
        // Under a variable layer, a shaped floor's underside is level: each piece a prism from it up to its top.
        Element::Floor(f) if m.floor_under(f).is_some() => {
            for (ring, bottom, top) in m.floor_prisms(f) {
                let rise = ring.iter().map(|q| top.at(*q) - bottom.at(*q)).fold(0.0, f64::max);
                for piece in m.less_shafts(&bottom.lift(&ring), rise).0 {
                    out.push(Solid::Prism {
                        owner: id,
                        color: SLAB,
                        tex: slab_tex(m, "floor", &f.type_name),
                        ring: piece,
                        bottom,
                        top,
                        curve: None,
                        part: 0,
                        vis: 0,
                    });
                }
            }
        }
        Element::Floor(f) => {
            for (face, rise) in m.floor_slabs(f) {
                slabs(&mut out, m, id, SLAB, face, rise, slab_tex(m, "floor", &f.type_name));
            }
        }
        // The site's ground: its top's pieces, each a slab down to the plane under it.
        Element::Toposolid(t) => {
            for (face, rise) in m.toposolid_slabs(t) {
                slabs(&mut out, m, id, SLAB, face, rise, slab_tex(m, "toposolid", &t.type_name));
            }
        }
        Element::Ceiling(c) => {
            for (face, rise) in m.ceiling_slabs(c) {
                slabs(&mut out, m, id, CEILING, face, rise, slab_tex(m, "ceiling", &c.type_name));
            }
        }
        // Under a variable layer, a shaped roof's underside is level: each piece a prism from it up to its top.
        Element::Roof(r) if m.roof_under(r).is_some() => {
            for (ring, bottom, top) in m.roof_prisms(r) {
                let rise = ring.iter().map(|q| top.at(*q) - bottom.at(*q)).fold(0.0, f64::max);
                for piece in m.less_shafts(&bottom.lift(&ring), rise).0 {
                    out.push(Solid::Prism {
                        owner: id,
                        color: ROOF,
                        tex: slab_tex(m, "roof", &r.type_name),
                        ring: piece,
                        bottom,
                        top,
                        curve: None,
                        part: 0,
                        vis: 0,
                    });
                }
            }
        }
        Element::Roof(r) => {
            for (face, rise) in m.roof_slabs(r) {
                slabs(&mut out, m, id, ROOF, face, rise, slab_tex(m, "roof", &r.type_name));
            }
        }
        _ => {}
    }
    out
}

/// Floor, ceiling or roof `id`'s solids: [`slab_solids`], less the voids of the components on its faces that reach it
/// ([`Model::hosted_voids`]); should cutting fail, uncut.
/// The solids of floor, roof or toposolid `id` that reach over the box from `lo` to `hi` in plan (a mesh's triangles
/// there only): what a railing on it stands on.
pub(crate) fn top_solids(m: &Model, id: Id, (lo, hi): (P2, P2)) -> Vec<Solid> {
    let Some(e) = m.elements.get(id) else { return Vec::new() };
    let pad = 10.0;
    let near = |q: &[P3]| {
        let (a, b) = q.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(a, b), p| {
            (P2(a.0.min(p[0]), a.1.min(p[1])), P2(b.0.max(p[0]), b.1.max(p[1])))
        });
        a.0 <= hi.0 + pad && b.0 >= lo.0 - pad && a.1 <= hi.1 + pad && b.1 >= lo.1 - pad
    };
    host_slab_solids(m, id, e)
        .into_iter()
        .filter_map(|s| match s {
            Solid::Mesh { owner, color, tex, tris, caps: _, round, shared, cut, vis, part } => {
                let tris: Vec<[P3; 3]> = tris.into_iter().filter(|t| near(t)).collect();
                (!tris.is_empty()).then_some(Solid::Mesh { owner, color, tex, tris, caps: 0, round, shared, cut, vis, part })
            }
            other => Some(other),
        })
        .collect()
}

pub(super) fn host_slab_solids(m: &Model, id: Id, e: &Element) -> Vec<Solid> {
    let solids = slab_solids(m, id, e);
    let voids: Vec<Vec<[P3; 3]>> = m.hosted_voids(id).into_iter().flat_map(|(_, v)| v).collect();
    if voids.is_empty() {
        return solids;
    }
    let color = match e {
        Element::Ceiling(_) => CEILING,
        Element::Roof(_) => ROOF,
        _ => SLAB,
    };
    cut_by_voids(id, color, solids.clone(), &voids).unwrap_or(solids)
}

/// The voids of what is on host `id`'s faces that reach it, as [`Model::hosted_voids`] gives them: those whose boxes reach
/// into one of its solids' before anything cuts it (a wall's prisms, a floor's, a ceiling's or a roof's slabs), so an IFC
/// opening is written for a hole there is.
pub(crate) fn reaching_voids(m: &Model, id: Id) -> Vec<(Id, Vec<Vec<[P3; 3]>>)> {
    let found = m.hosted_voids(id);
    if found.is_empty() {
        return found;
    }
    let solids = match m.elements.get(id) {
        Some(Element::Wall(_)) => walls::prisms(m, id, true)
            .into_iter()
            .map(|p| Solid::Prism {
                owner: id,
                color: WALL,
                tex: 0,
                ring: p.ring,
                bottom: p.bottom,
                top: p.top,
                curve: p.curve,
                part: 0,
                vis: 0,
            })
            .collect(),
        Some(e) => slab_solids(m, id, e),
        None => Vec::new(),
    };
    let boxes: Vec<(P3, P3)> = solids
        .iter()
        .map(|s| {
            let mut made = Vec::new();
            s.tris(&mut made);
            tri_box(&made.into_iter().map(|t| t.p).collect::<Vec<_>>())
        })
        .collect();
    found
        .into_iter()
        .filter_map(|(c, voids)| {
            let voids: Vec<_> = voids
                .into_iter()
                .filter(|v| {
                    let (lo, hi) = tri_box(v);
                    boxes.iter().any(|(a, b)| (0..3).all(|k| lo[k] < b[k] && a[k] < hi[k]))
                })
                .collect();
            (!voids.is_empty()).then_some((c, voids))
        })
        .collect()
}

/// The rings in plan where the level plane at height `z_at(centre)` cuts each void that a component on a face of `host`
/// cuts it with: `z_at` given the middle of the void's box in plan, so a plan finds the hole just inside the face it sees.
pub(crate) fn host_holes(m: &Model, host: Id, z_at: impl Fn(P2) -> Option<f64>) -> Vec<Vec<P2>> {
    let mut out = Vec::new();
    for (_, voids) in m.hosted_voids(host) {
        for v in voids {
            let (lo, hi) = tri_box(&v);
            let Some(z) = z_at(P2((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0)) else { continue };
            if z <= lo[2] || z >= hi[2] {
                continue;
            }
            out.extend(level_slice(&v, z).into_iter().filter(|r| r.len() >= 3));
        }
    }
    out
}

/// Where the level plane at height `z` cuts closed mesh `tris`, as rings in plan: [`slice`] of the mesh turned on its side,
/// so its upright plane is the level one.
pub(crate) fn level_slice(tris: &[[P3; 3]], z: f64) -> Vec<Vec<P2>> {
    const FAR: f64 = 1.0e6;
    let turned: Vec<[P3; 3]> = tris.iter().map(|t| t.map(|p| [p[0], p[2] - z, p[1]])).collect();
    let rings = slice(&turned, P2(-FAR, 0.0), P2(1.0, 0.0), 2.0 * FAR).unwrap_or_default();
    rings.into_iter().map(|r| r.into_iter().map(|q| P2(q.0 - FAR, q.1)).collect()).collect()
}

/// The corners of the box round `tris`.
pub(super) fn tri_box(tris: &[[P3; 3]]) -> (P3, P3) {
    tris.iter().flatten().fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), p| {
        (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
    })
}

/// A curtain wall as its panels and mullions, each in its type's material.
pub(super) fn curtain_solids(out: &mut Vec<Solid>, m: &Model, id: Id, w: &crate::model::Wall) {
    use crate::curtain;
    let l = curtain::layout(m, w);
    let looks: Vec<(Rgb, u32)> = l
        .shapes
        .iter()
        .map(|s| {
            let material = curtain_material(m, s);
            let color = m.materials.get(material).map_or(WALL, |x| Rgb(x.color[0], x.color[1], x.color[2]));
            let part = if s.kind == curtain::PartKind::Panel { PANEL } else { MULLION };
            (color, skin(m, material) | part)
        })
        .collect();
    // Its grid's surface: a straight upright wall's line, a curved wall's chords, a slanted wall's slope.
    let f = &l.surface;
    for piece in l.pieces() {
        let Some(p) = l.parts.get(piece.first) else { continue };
        let (Some(s), Some(&(color, tex))) = (l.shapes.get(p.shape as usize), looks.get(p.shape as usize)) else { continue };
        let [along, up, across] = piece.centre;
        let [da, dz, dc] = piece.size.map(|x| x / 2.0);
        let ax = f.axes(along, p.turn);
        let o3 = f.at(along, up, across);
        // A part in its own axes, `[along, across, up]` from its centre, in the model.
        let world = |c: [f64; 3]| std::array::from_fn(|k| o3[k] + ax[0][k] * c[0] + ax[1][k] * c[1] + ax[2][k] * c[2]);
        if s.is_cut() {
            let tris = s.tris().into_iter().map(|t| t.map(world)).collect();
            out.push(Solid::Mesh { owner: id, color, tex, tris, caps: 0, round: false, shared: false, cut: true, vis: 0, part: 0 });
            continue;
        }
        if f.leans() {
            // Tilted with its face: a box can't lean, so its twelve triangles.
            let mut made = Vec::with_capacity(12);
            Frame { o: P2(0.0, 0.0), u: P2(1.0, 0.0), n: P2(0.0, 1.0) }.cuboid(
                &mut made,
                id,
                (color, tex),
                (-da, da),
                (-dc, dc),
                (-dz, dz),
            );
            let tris = made.into_iter().map(|t| t.p.map(world)).collect();
            out.push(Solid::Mesh { owner: id, color, tex, tris, caps: 0, round: false, shared: false, cut: true, vis: 0, part: 0 });
            continue;
        }
        // Round its own centre, which is what makes its triangles a shape placed, to the last bit: see `curtain_copies`.
        let (base, o) = (o3[2] - up, P2(o3[0], o3[1]));
        let (ux, nx) = (P2(ax[0][0], ax[0][1]), P2(ax[1][0], ax[1][1]));
        out.push(Solid::Box {
            owner: id,
            color,
            tex,
            frame: Frame { o, u: ux, n: nx },
            a: (-da, da),
            c: (-dc, dc),
            z: (base + up - dz, base + up + dz),
        });
    }
}

/// The material of a curtain wall's part of this shape; none is empty.
pub(super) fn curtain_material<'a>(m: &'a Model, s: &crate::curtain::Shape) -> &'a str {
    s.material_in(m).unwrap_or("")
}

/// A curtain wall's box parts as copies of shapes shared by every wall, each with where its first triangle is among the wall's:
/// a box of one size in one material is one shape, whichever way its wall runs. A mitred bar is drawn from its own triangles.
pub(super) fn curtain_copies(
    m: &Model,
    id: Id,
    w: &crate::model::Wall,
    keys: &mut HashMap<ShapeKey, usize>,
    shapes: &mut Vec<Vec<[P3; 3]>>,
) -> Vec<(usize, crate::component_geometry::ComponentInstance)> {
    use crate::curtain;
    let l = curtain::layout(m, w);
    let f = &l.surface;
    let mut out = Vec::with_capacity(l.parts.len());
    let mut first = 0;
    for piece in l.pieces() {
        let Some(p) = l.parts.get(piece.first) else { continue };
        let Some(s) = l.shapes.get(p.shape as usize) else { continue };
        if s.is_cut() {
            first += s.tris().len();
            continue;
        }
        let key = ShapeKey::Part(curtain_material(m, s).to_string(), piece.size.map(f64::to_bits));
        let shape = *keys.entry(key).or_insert_with(|| {
            let [da, dz, dc] = piece.size.map(|x| x / 2.0);
            let mut tris = Vec::with_capacity(12);
            let local = Frame { o: P2(0.0, 0.0), u: P2(1.0, 0.0), n: P2(0.0, 1.0) };
            local.cuboid(&mut tris, id, (WALL, 0), (-da, da), (-dc, dc), (-dz, dz));
            shapes.push(tris.into_iter().map(|t| t.p).collect());
            shapes.len() - 1
        });
        let [along, up, across] = piece.centre;
        // Along its run, across its face and up it: a slanted wall's parts tilt with it.
        let copy =
            crate::component_geometry::ComponentInstance { owner: id, shape, at: f.at(along, up, across), axes: f.axes(along, p.turn) };
        if copy.solid() {
            out.push((first, copy));
        }
        first += 12;
    }
    out
}

pub(super) fn solids_in(m: &Model, elements: &[(Id, &Element)], index: Option<&walls::Index>) -> Vec<Solid> {
    solids_in_with(m, elements, index, &mut crate::component_geometry::Components::new(m))
}

/// [`solids_in`], its families' geometry from `components`.
pub(super) fn solids_in_with(
    m: &Model,
    elements: &[(Id, &Element)],
    index: Option<&walls::Index>,
    components: &mut crate::component_geometry::Components,
) -> Vec<Solid> {
    let mut out = Vec::new();
    for &(id, e) in elements {
        // Drawn as another program drew it, while it is the element it was drawn for.
        if e.imported().is_some()
            && let Some(solids) = imported_solids(m, id, imported_color(e))
        {
            out.extend(solids);
            continue;
        }
        match e {
            Element::Wall(w) if crate::curtain::pattern(m, w).is_some() => curtain_solids(&mut out, m, id, w),
            Element::Wall(_) => out.extend(wall_solids(m, id, index)),
            Element::Floor(_) => out.extend(framed_floor(m, id, host_slab_solids(m, id, e))),
            Element::Roof(_) => out.extend(framed_roof(m, id, host_slab_solids(m, id, e))),
            Element::Ceiling(_) => out.extend(host_slab_solids(m, id, e)),
            Element::Toposolid(_) => out.extend(host_slab_solids(m, id, e)),
            Element::Column(_) | Element::StructuralColumn(_) | Element::Footing(_) => {
                let color = if matches!(e, Element::Column(_)) { WALL } else { STRUCTURE };
                // Attached, its top follows what's over it, however that slopes: prisms, as a wall's.
                let parts = walls::column_prisms(m, e);
                if parts.is_empty() {
                    let span = m.column_span(e);
                    // A steel section's: its outline up its height, or a tube's pieces round its hole.
                    match e {
                        Element::Column(_) => out.push(slab(id, color, &m.column_outline(e), span)),
                        _ => out.extend(m.column_pieces(e).iter().map(|ring| slab(id, color, ring, span))),
                    }
                }
                out.extend(parts.into_iter().map(|p| Solid::Prism {
                    owner: id,
                    color,
                    tex: 0,
                    ring: p.ring,
                    bottom: p.bottom,
                    top: p.top,
                    curve: None,
                    part: 0,
                    vis: 0,
                }));
            }
            // A rectangular run is a prism of its outline — mitred where it joins, as the plan fills it — which a
            // section cuts; a round one a tube, its ends cut by the same planes, shown beyond its line; a steel
            // section, its pieces swept along it and cut by those planes too, which a section cuts.
            crate::model::run_arm!(_) => {
                if let (Some(t), Some(g)) = (m.run_type(e), m.run_geom(e)) {
                    let color = m.materials.get(&t.material).map_or(STRUCTURE, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                    let tex = skin(m, &t.material);
                    // A steel section's pieces end where its outline does: cut by the planes of its joints.
                    let swept = t.profile.as_ref().map_or_else(Vec::new, |p| {
                        let [start, end] = [false, true].map(|at_end| crate::runs::joined_cap(m, id, at_end, &g, index));
                        g.swept(&p.pieces(t.width, t.depth), [start.as_deref(), end.as_deref()])
                    });
                    if !swept.is_empty() {
                        for piece in swept {
                            out.push(match piece {
                                crate::runs::Swept::Prism(ring, bottom, top) => {
                                    Solid::Prism { owner: id, color, tex, ring, bottom, top, curve: None, part: 0, vis: 0 }
                                }
                                crate::runs::Swept::Mesh(tris, caps) => Solid::Mesh {
                                    owner: id,
                                    color,
                                    tex,
                                    tris,
                                    caps,
                                    round: false,
                                    shared: false,
                                    cut: true,
                                    vis: 0,
                                    part: 0,
                                },
                            });
                        }
                    } else if g.round {
                        let (tris, caps) = g.tube();
                        let cuts: Vec<_> = [false, true]
                            .into_iter()
                            .filter_map(|at_end| crate::runs::end_cuts(m, id, at_end, &g, index))
                            .flatten()
                            .collect();
                        let (tris, caps) = if cuts.is_empty() { (tris, caps) } else { crate::runs::clip_tube(tris, caps, &cuts) };
                        out.push(Solid::Mesh { owner: id, color, tex, tris, caps, round: true, shared: false, cut: true, vis: 0, part: 0 });
                    } else {
                        let (_, bottom, top) = g.prism();
                        let ring = crate::runs::outline_in(m, id, index);
                        out.push(Solid::Prism { owner: id, color, tex, ring, bottom, top, curve: None, part: 0, vis: 0 });
                    }
                }
            }
            // A bar: a tube along each straight piece of its path, cut by a section as a round run is.
            // A framing system: its dashed contour in 3D, as a thin wire box round what it owns.
            Element::FramingSystem(sys) => out.extend(system_solids(m, id, sys)),
            Element::Rebar(rb) => {
                let base = m.elevation(rb.level);
                let path: Vec<P3> = rb.path.iter().map(|q| [q[0], q[1], q[2] + base]).collect();
                for (tris, caps) in crate::rebar::tubes(&path, rb.diameter) {
                    out.push(Solid::Mesh {
                        owner: id,
                        color: REBAR,
                        tex: 0,
                        tris,
                        caps,
                        round: true,
                        shared: false,
                        cut: true,
                        vis: 0,
                        part: 0,
                    });
                }
            }
            // A framing member: its box, from the axis and its section's two directions.
            Element::FramingMember(mb) => {
                let color = m.materials.get(&mb.material).map_or(STRUCTURE, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                out.push(Solid::Mesh {
                    owner: id,
                    color,
                    tex: skin(m, &mb.material),
                    tris: box_triangles(&mb.corners()),
                    caps: 0,
                    round: false,
                    shared: false,
                    cut: true,
                    vis: 0,
                    part: 0,
                });
            }
            // Lofted, a skin of triangles from the footprint to the top outline.
            Element::Mass(ms) if ms.lofted() => {
                let tris = crate::massing::tris(&ms.footprint(), &ms.top_ring(), m.span(ms.level, ms.base_offset, ms.top_level, ms.height));
                out.push(Solid::Mesh {
                    owner: id,
                    color: MASS,
                    tex: 0,
                    tris,
                    caps: 0,
                    round: false,
                    shared: false,
                    cut: false,
                    vis: 0,
                    part: 0,
                });
            }
            Element::Mass(ms) => out.push(slab(id, MASS, &ms.footprint(), m.span(ms.level, ms.base_offset, ms.top_level, ms.height))),
            // Each form in its material's colour; a curved one's facets one surface, as a curved wall's are.
            Element::Component(c) => {
                let cut = m.families.get(&c.family).is_some_and(crate::family::Family::cuts_in_views);
                let x = m.component_placement(c).axes[0];
                for piece in components.solids(c) {
                    let color = m.materials.get(&piece.material).map_or(COMPONENT, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                    out.push(Solid::Mesh {
                        owner: id,
                        color,
                        tex: skin(m, &piece.material),
                        tris: piece.tris,
                        caps: piece.caps,
                        round: piece.round,
                        shared: false,
                        cut,
                        vis: crate::family::visibility::packed(piece.vis, P2(x[0], x[1])),
                        part: 0,
                    });
                }
            }
            // Each tread a block from the floor up to it, each landing a slab up to its top; the last
            // riser of a run climbs onto a landing, or the floor above.
            // A stair of a type, built as the type says.
            // Its structure in its material, the finishes over it in theirs.
            Element::Stair(st) if m.types.stair.contains_key(&st.type_name) => {
                let t = m.types.stair.get(&st.type_name);
                let paint = |name: &str| (m.materials.get(name).map_or(SLAB, |x| Rgb(x.color[0], x.color[1], x.color[2])), skin(m, name));
                let structure = t.map_or(String::new(), |t| t.material.clone());
                let finish =
                    t.map_or(String::new(), |t| if t.cover_material.is_empty() { t.material.clone() } else { t.cover_material.clone() });
                let finishes = stairs::covers(m, st).into_iter().map(|(r, b, t)| (stairs::PartKind::Finishes, r, b, t)).collect();
                for (name, solids) in [(structure, stairs::parts_tagged(m, st).unwrap_or_default()), (finish, finishes)] {
                    let solids: Vec<(stairs::PartKind, Vec<P2>, Plane, Plane)> = solids;
                    let (color, tex) = paint(&name);
                    // A triangle under a sloping plane is a piece of a curved flight's underside: the pieces' undersides
                    // are one smooth surface, and the sides two of them share are inside the stair, left out.
                    let piece = |ring: &[P2], bottom: &Plane| ring.len() == 3 && bottom.g.length() > 1e-9;
                    let key = |a: P2, b: P2| {
                        let k = |q: P2| ((q.0 * 100.0).round() as i64, (q.1 * 100.0).round() as i64);
                        if k(a) < k(b) { (k(a), k(b)) } else { (k(b), k(a)) }
                    };
                    type Edge = ((i64, i64), (i64, i64));
                    let mut shared: HashMap<Edge, u32> = HashMap::new();
                    for (_, ring, _, _) in solids.iter().filter(|(_, r, b, _)| piece(r, b)) {
                        for (a, b) in geom::ring_edges(ring) {
                            *shared.entry(key(a, b)).or_default() += 1;
                        }
                    }
                    out.extend(solids.into_iter().map(|(kind, ring, bottom, top)| {
                        let curve = piece(&ring, &bottom).then(|| {
                            let inside = geom::ring_edges(&ring)
                                .enumerate()
                                .filter(|(_, (a, b))| shared.get(&key(*a, *b)).is_some_and(|n| *n > 1))
                                .fold(0u32, |m, (i, _)| m | (1 << i));
                            (P2(f64::from(inside), 0.0), -1.0)
                        });
                        Solid::Prism { owner: id, color, tex, ring, bottom, top, curve, part: kind.tag(), vis: 0 }
                    }));
                }
                // Its headroom, the room clear over its treads and landings: hidden unless a view shows it.
                let headroom = stairs::clearance(m, st);
                out.extend(headroom.into_iter().map(|(ring, bottom, top)| Solid::Prism {
                    owner: id,
                    color: HEADROOM,
                    tex: 60 << 24,
                    ring,
                    bottom,
                    top,
                    curve: None,
                    part: stairs::PartKind::Headroom.tag(),
                    vis: 0,
                }));
            }
            Element::Stair(st) => {
                let (base, l) = (m.stair_span(st).0, stairs::stair(m, st));
                for run in &l.runs {
                    // Each riser of this run: a storey of its own height has its own.
                    let each = if run.risers > 0 { (run.z.1 - run.z.0) / f64::from(run.risers) } else { 0.0 };
                    let frame = Frame { o: run.start, u: run.u, n: run.u.perp() };
                    for k in 1..run.risers {
                        let k = f64::from(k);
                        let (a, c) = (((k - 1.0) * run.going(), k * run.going()), (-run.width / 2.0, run.width / 2.0));
                        out.push(Solid::Box { owner: id, color: SLAB, tex: 0, frame, a, c, z: (base, run.z.0 + k * each) });
                    }
                }
                out.extend(l.pads.iter().map(|p| slab(id, SLAB, &p.ring, (base, p.z))));
            }
            // Each run solid from its level up to its slope, each landing up to its top.
            Element::Ramp(r) => {
                let base = m.elevation(r.level);
                let kind = m.types.ramp.get(&r.type_name);
                let colour = |name: &str| m.materials.get(name).map(|x| Rgb(x.color[0], x.color[1], x.color[2]));
                // A type that isn't solid: its layers from the top down under the slope, each of its material's colour.
                let bands: Vec<(f64, Rgb)> = match kind {
                    Some(t) if !t.solid && !t.layers.is_empty() => {
                        t.layers.iter().map(|l| (l.thickness, colour(&l.material).unwrap_or(SLAB))).collect()
                    }
                    Some(t) if !t.solid => vec![(t.thickness, colour(&t.material).unwrap_or(SLAB))],
                    _ => Vec::new(),
                };
                let whole =
                    kind.and_then(|t| colour(&t.material).or_else(|| t.layers.first().and_then(|l| colour(&l.material)))).unwrap_or(SLAB);
                // Its top in tiles, each flat or a plane: a landing whole, a flight a strip of quads between its sides, each
                // flat where it can be, else two triangles.
                let mut tiles: Vec<(Vec<P2>, Plane)> = Vec::new();
                for p in crate::ramps::pieces(m, r) {
                    if p.landing || (p.z.1 - p.z.0).abs() < 1e-9 {
                        tiles.push((p.ring.clone(), Plane::flat(p.z.0)));
                        continue;
                    }
                    let (zl, zr) = (p.heights(&p.left), p.heights(&p.right));
                    for k in 0..p.left.len().saturating_sub(1) {
                        let (Some(&l0), Some(&l1), Some(&r0), Some(&r1)) =
                            (p.left.get(k), p.left.get(k + 1), p.right.get(k), p.right.get(k + 1))
                        else {
                            continue;
                        };
                        let (Some(&a), Some(&b), Some(&c), Some(&d)) = (zl.get(k), zl.get(k + 1), zr.get(k), zr.get(k + 1)) else {
                            continue;
                        };
                        let quad = [(l0, a), (l1, b), (r1, d), (r0, c)];
                        let whole = plane3(quad[0], quad[1], quad[2]).filter(|pl| (pl.at(r0) - c).abs() < 0.5);
                        let parts: Vec<Vec<(P2, f64)>> = match whole {
                            Some(_) => vec![quad.to_vec()],
                            None => vec![vec![quad[0], quad[1], quad[2]], vec![quad[0], quad[2], quad[3]]],
                        };
                        for tri in parts {
                            let (Some(&q0), Some(&q1), Some(&q2)) = (tri.first(), tri.get(1), tri.get(2)) else { continue };
                            let Some(top) = plane3(q0, q1, q2) else { continue };
                            let mut ring: Vec<P2> = tri.iter().map(|q| q.0).collect();
                            ring.dedup_by(|b, a| a.dist(*b) < 1e-6);
                            if ring.len() < 3 || crate::geom::area(&ring).abs() < 1e-3 {
                                continue;
                            }
                            if crate::geom::area(&ring) < 0.0 {
                                ring.reverse();
                            }
                            tiles.push((ring, top));
                        }
                    }
                }
                for (ring, top) in tiles {
                    if bands.is_empty() {
                        out.push(Solid::Prism {
                            owner: id,
                            color: whole,
                            tex: 0,
                            ring,
                            bottom: Plane::flat(base),
                            top,
                            curve: None,
                            part: 0,
                            vis: 0,
                        });
                        continue;
                    }
                    // Each layer as thick square to the slope: deeper, measured straight down, the steeper it is.
                    let k = (1.0 + top.g.dot(top.g)).sqrt();
                    let mut down = 0.0;
                    for (t, color) in &bands {
                        let upper = Plane { z: top.z - down * k, g: top.g };
                        let lower = Plane { z: top.z - (down + t) * k, g: top.g };
                        out.push(Solid::Prism {
                            owner: id,
                            color: *color,
                            tex: 0,
                            ring: ring.clone(),
                            bottom: lower,
                            top: upper,
                            curve: None,
                            part: 0,
                            vis: 0,
                        });
                        down += t;
                    }
                }
            }
            // Each rail, post, baluster and panel in its material's colour; a round one a tube.
            Element::Railing(rl) => {
                for part in crate::railings::parts(m, rl) {
                    let color = m.materials.get(&part.material).map_or(RAIL, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                    let tex = skin(m, &part.material);
                    // Its category's tag, so a view hides and shows rails, posts, balusters and panels apart.
                    let tag = crate::graphics::railing_tag(part.at.kind);
                    out.push(match part.piece {
                        crate::railings::Piece::Prism(ring, bottom, top) => {
                            Solid::Prism { owner: id, color, tex, ring, bottom, top, curve: None, part: tag, vis: 0 }
                        }
                        crate::railings::Piece::Tube(g) => {
                            let (tris, caps) = g.tube();
                            Solid::Mesh { owner: id, color, tex, tris, caps, round: true, shared: false, cut: true, vis: 0, part: tag }
                        }
                        crate::railings::Piece::Sweep { path, profile, round, .. } => {
                            let (tris, caps) = crate::railings::sweep(&path, &profile);
                            Solid::Mesh { owner: id, color, tex, tris, caps, round, shared: false, cut: true, vis: 0, part: tag }
                        }
                    });
                }
            }
            // Of a family: each form in its material's colour, cut where a section's line passes through it. Else a door's leaf or a window's glass: a 50 mm panel in the middle of the wall, square to it.
            Element::Door(o) | Element::Window(o) => {
                let pieces = m.opening_pieces(e);
                if o.family.is_some() || !pieces.is_empty() {
                    let fallback = if matches!(e, Element::Door(_)) { DOOR } else { GLASS };
                    let cut = o.family.as_ref().and_then(|f| m.families.get(f)).is_none_or(crate::family::Family::cuts_in_views);
                    let x = m.opening_frame(o).map_or(P2(1.0, 0.0), |(_, u, _)| u);
                    for piece in pieces {
                        let color = m.materials.get(&piece.material).map_or(fallback, |x| Rgb(x.color[0], x.color[1], x.color[2]));
                        out.push(Solid::Mesh {
                            owner: id,
                            color,
                            tex: skin(m, &piece.material),
                            tris: piece.tris,
                            caps: piece.caps,
                            round: piece.round,
                            shared: false,
                            cut,
                            vis: crate::family::visibility::packed(piece.vis, x),
                            part: 0,
                        });
                    }
                } else if let Some(w) = m.wall(o.host)
                    && let Some(h) = walls::hole(m, w, e, o)
                {
                    let color = if matches!(e, Element::Door(_)) { DOOR } else { GLASS };
                    let tex = if matches!(e, Element::Door(_)) { 0 } else { skin(m, m.language.word("Glass")) & !TEXTURE };
                    let axis = Axis::of(w);
                    let u = axis.tangent(o.offset);
                    let at = m.opening_frame(o).map_or_else(|| axis.at(o.offset, walls::centre(m, w)), |f| f.0);
                    let frame = Frame { o: at, u, n: u.perp() };
                    let a = (h.s0 - o.offset, h.s1 - o.offset);
                    if o.slanted && w.slant != 0.0 {
                        // Slanted in a slanted wall, it leans with it, staying in the wall all the way up.
                        let frame = Frame { o: axis.at(o.offset, walls::centre(m, w)), ..frame };
                        let at = |x: f64, c: f64, z: f64| {
                            let q = frame.o + frame.u * x + frame.n * (c + walls::lean(m, w, z));
                            [q.0, q.1, z]
                        };
                        let ring = |z: f64| vec![at(a.0, -25.0, z), at(a.1, -25.0, z), at(a.1, 25.0, z), at(a.0, 25.0, z)];
                        let tris = walls::slant::closed(ring(h.bottom), ring(h.top));
                        out.push(Solid::Mesh {
                            owner: id,
                            color,
                            tex,
                            tris,
                            caps: 0,
                            round: false,
                            shared: false,
                            cut: true,
                            vis: 0,
                            part: 0,
                        });
                    } else {
                        out.push(Solid::Box { owner: id, color, tex, frame, a, c: (-25.0, 25.0), z: (h.bottom, h.top) });
                    }
                }
            }
            _ => {}
        }
    }
    out
}
