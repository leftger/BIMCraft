#[allow(unused_imports)]
use super::*;

/// A slab: `face`, its copy `rise` above, and the sides between them.
pub(super) fn prism(out: &mut Vec<Tri>, owner: Id, (color, tex): (Rgb, u32), face: &[P3], rise: f64) {
    // Counter-clockwise seen from above, so every face is turned out.
    let turned: Vec<P3>;
    let face = if geom::area(&plan(face)) < 0.0 {
        turned = face.iter().rev().copied().collect();
        &turned
    } else {
        face
    };
    let up = |p: P3| [p[0], p[1], p[2] + rise];
    let pt = |i: usize| face.get(i).copied().unwrap_or_default();
    for [a, b, c] in geom::triangulate(&plan(face)) {
        out.push(Tri { p: [up(pt(a)), up(pt(b)), up(pt(c))], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
        out.push(Tri { p: [pt(a), pt(c), pt(b)], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
    }
    for (a, b) in face.iter().zip(face.iter().cycle().skip(1)) {
        out.push(Tri { p: [*a, *b, up(*b)], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
        out.push(Tri { p: [*a, up(*b), up(*a)], owner, color, tex, curve: None, face: None, vis: 0, part: 0 });
    }
}

/// Each triangle's plane, as an index the triangles lying in it (within half a millimetre) share;
/// the facets of one curved surface (a curved wall's face, a mesh's curve) share one too.
pub(super) fn planes(tris: &[Tri]) -> Vec<usize> {
    let mut table = PlaneTable::default();
    tris.iter().map(|t| table.assign(t)).collect()
}

/// A map the scene's making looks up a few times a triangle: hashed in a few instructions a word, as SipHash's guard against
/// keys chosen to collide buys nothing there (a scene's keys are its own geometry's) and costs most of the lookup.
pub(crate) type QuickMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Quick>>;

/// [`QuickMap`]'s hasher: each word mixed in by a multiply, folded.
#[derive(Clone, Copy, Default)]
pub(crate) struct Quick(u64);

impl std::hash::Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.write_u64(u64::from_le_bytes(*w));
        }
        for b in rest {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_u64(&mut self, i: u64) {
        let m = u128::from(self.0 ^ i) * 0x9e37_79b9_7f4a_7c15;
        self.0 = (m as u64) ^ ((m >> 64) as u64);
    }

    fn write_u8(&mut self, i: u8) {
        self.write_u64(u64::from(i));
    }

    fn write_u32(&mut self, i: u32) {
        self.write_u64(u64::from(i));
    }

    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }

    fn write_i64(&mut self, i: i64) {
        self.write_u64(i as u64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// What numbers a triangle's surface: the flat face of its element's mesh it belongs to, else the curved surface it is a
/// facet of, else its plane. Kept with a scene so the triangles an edit makes are numbered among those it keeps.
#[derive(Clone, Default)]
pub(super) struct PlaneTable {
    /// Planes by their normal, in cells wider than the tolerance, and a millimetre's slab of distance: each plane's normal,
    /// distance and number.
    found: QuickMap<[i64; 4], Vec<(P3, f64, usize)>>,
    curves: QuickMap<(Id, usize), usize>,
    /// The flat faces a mesh's triangles were grouped into, by the face [`Tri::face`] names.
    faces: QuickMap<(Id, u32), usize>,
    /// The next number to give.
    pub(super) next: usize,
    /// The last few triangles of a curtain wall's part or a framing member, each with its plane's number: a prism's top and
    /// bottom come in turn, so a face's next triangle is two back.
    part: Vec<([P3; 3], usize)>,
}

impl PlaneTable {
    /// The number of `t`'s surface: a curtain wall part's own, else its face's, else its curve's, else that of a plane found before within the tolerance,
    /// else a new one.
    pub(super) fn assign(&mut self, t: &Tri) -> usize {
        // A curtain wall's pieces are each their own: the joint between two in one plane shows, as a mitre from a butt. So is
        // each framing member: a king and its jack, a stud on its plate, never run together. A curtain piece cut to its own face
        // (a shaped wall's, a turned pattern's) is a mesh, whose faces are its own already. A piece's triangles come together,
        // so a triangle goes with one of the few before it if it lies on it and shares an edge: a prism's top and bottom
        // triangles come in turn, and a top's next is two back.
        if (t.curtain_part().is_some() && t.face.is_none()) || crate::family::visibility::framing(t.vis) == Some(true) {
            let same = self.part.iter().rev().find(|(before, _)| {
                let n = cross(sub(before[1], before[0]), sub(before[2], before[0]));
                let shared = t.p.iter().filter(|p| before.contains(p)).count() >= 2;
                let length = dot(n, n).sqrt();
                // Facing the same way: a thin piece's top and bottom share no edge, but its sides' ends might.
                let m = cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]));
                shared && length > 0.0 && dot(n, m) > 0.0 && t.p.iter().all(|p| (dot(n, sub(*p, before[0])) / length).abs() <= 1e-6)
            });
            let number = same.map_or_else(
                || {
                    self.next += 1;
                    self.next - 1
                },
                |(_, number)| *number,
            );
            if self.part.len() >= 4 {
                self.part.remove(0);
            }
            self.part.push((t.p, number));
            return number;
        }
        // A mesh's own face next: two faces in one plane are two.
        if let Some(f) = t.face {
            let next = &mut self.next;
            return *self.faces.entry((t.owner, f)).or_insert_with(|| {
                *next += 1;
                *next - 1
            });
        }
        if let Some(c) = t.curve {
            let next = &mut self.next;
            return *self.curves.entry(c).or_insert_with(|| {
                *next += 1;
                *next - 1
            });
        }
        let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
        self.next += 1;
        let made = self.next - 1;
        // No area, no plane to share: its own.
        if dot(n, n) < 0.5 {
            return made;
        }
        let d = dot(n, t.p[0]);
        // A plane and its flip are one: each faces where its first ratio that isn't zero is positive.
        let (n, d) = if n.iter().find(|x| x.abs() > 1e-9).is_some_and(|x| *x < 0.0) { (mul(n, -1.0), -d) } else { (n, d) };
        // A match is looked for in the nearer neighbouring cell on each axis and the slabs either side, so the tolerance
        // holds across a cell's edge.
        let cell = n.map(|x| x * 1e4);
        let q = cell.map(|x| x.round() as i64);
        let near = |k: usize| [q[k], q[k] + if cell[k] < q[k] as f64 { -1 } else { 1 }];
        let slab = d.floor() as i64;
        for a in near(0) {
            for b in near(1) {
                for c in near(2) {
                    for s in slab - 1..=slab + 1 {
                        let same = self
                            .found
                            .get(&[a, b, c, s])
                            .and_then(|v| v.iter().find(|(m, e, _)| dot(*m, n) > 1.0 - 1e-9 && (e - d).abs() < 0.5));
                        if let Some(&(_, _, id)) = same {
                            self.next -= 1;
                            return id;
                        }
                    }
                }
            }
        }
        self.found.entry([q[0], q[1], q[2], slab]).or_default().push((n, d, made));
        made
    }
}

/// Each element's curved surfaces and flat faces numbered in the order its triangles meet them, so what names one depends
/// on the element alone, never on where its triangles are in the scene: `tris` is one element's.
pub(super) fn local_surfaces(tris: &mut [Tri]) {
    let mut curves: HashMap<usize, usize> = HashMap::new();
    let mut faces: HashMap<usize, usize> = HashMap::new();
    for t in tris {
        if let Some((owner, k)) = t.curve {
            let n = curves.len();
            t.curve = Some((owner, *curves.entry(k).or_insert(n)));
        }
        if let Some(k) = t.face {
            let n = faces.len();
            t.face = u32::try_from(*faces.entry(k as usize).or_insert(n)).ok();
        }
    }
}

/// What a library material gives what is made of it: in the low 24 bits the texture id, one more than where it is in the
/// library's order (0 for none), and in the high 8 how see-through it is, percent.
pub(super) fn skin(m: &Model, name: &str) -> u32 {
    let Some((i, x)) = m.materials.iter().enumerate().find_map(|(i, (k, x))| (k == name).then_some((i, x))) else { return 0 };
    let texture = if x.texture.is_some() { i as u32 + 1 } else { 0 };
    (texture & TEXTURE) | u32::from(x.transparency.min(100)) << 24
}

/// A layer's skin, or its element's where the layer has none.
pub(super) fn over(layer: u32, outer: u32) -> u32 {
    if layer == 0 { outer } else { layer }
}
